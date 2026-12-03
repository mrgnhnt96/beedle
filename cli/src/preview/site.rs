//! Turns a built site into one ultrahand canvas screen: each page becomes a `data-screen`
//! section, its CSS is rewritten for the shadow root, and local files become `data:` URIs,
//! since an artifact can't load anything else.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use url::Url;

use super::css::{BODY_CLASS, ROOT_CLASS, Rewriter};
use crate::audit::html::{attr, head, link};
use crate::js::{self, re};
use crate::review::serve::content_type;

const BASE: &str = "https://beedle.invalid/";
const GOOGLE_FONTS: &str = "https://fonts.googleapis.com/";

/// Stands in for the browser's defaults and makes the wrappers fill the frame. The canvas's
/// Light / Dark toggle sets `color-scheme` on the viewport, so the page must inherit it.
const BASE_CSS: &str = "\
.beedle-root { display: flex; flex-direction: column; min-height: 100%; font: 1rem/normal serif; }
.beedle-body { flex: 1 0 auto; margin: 8px; }
.beedle-root, .beedle-body { color-scheme: inherit !important; }
";

const SETUP: &str = r#"<script>
window.ultrahandSetup = function (canvas) {
  canvas.root.addEventListener('click', function (e) {
    var a = e.target.closest('a[href]');
    if (!a || a.hasAttribute('data-nav') || a.getAttribute('href').charAt(0) === '#') return;
    e.preventDefault();
    canvas.toast('On the live site this opens ' + a.getAttribute('href'));
  }, true);
  canvas.root.addEventListener('submit', function (e) {
    e.preventDefault();
    canvas.toast('On the live site this form sends');
  }, true);
};
</script>
"#;

pub struct Preview {
    pub screen: String,
    pub head: String,
    pub title: String,
    pub screens: Vec<String>,
    pub notes: BTreeSet<String>,
}

struct Page {
    path: String,
    id: String,
    label: String,
    html: String,
}

enum Target {
    Local(PathBuf),
    Remote(String),
    Keep,
}

struct Files {
    root: PathBuf,
    own_hosts: Vec<String>,
    cache: HashMap<PathBuf, String>,
    notes: BTreeSet<String>,
}

impl Files {
    fn base(&self, relative: &str) -> Url {
        Url::parse(BASE)
            .and_then(|base| base.join(relative))
            .expect("the base URL is valid")
    }

    fn target(&self, base: &Url, href: &str) -> Target {
        let href = href.trim().replace("&amp;", "&");
        if href.is_empty() || href.starts_with('#') || href.starts_with("data:") {
            return Target::Keep;
        }
        let Ok(url) = base.join(&href) else {
            return Target::Keep;
        };
        let host = url.host_str().unwrap_or("");
        let own = host == "beedle.invalid" || self.own_hosts.iter().any(|own| own == host);
        if !own {
            return match url.scheme() {
                "http" | "https" => Target::Remote(url.to_string()),
                _ => Target::Keep,
            };
        }
        let Some(path) = js::decode_uri_component(url.path()) else {
            return Target::Keep;
        };
        let mut file = js::join(&self.root, &path);
        if file.is_dir() {
            file = file.join("index.html");
        } else if !file.is_file() && file.with_extension("html").is_file() {
            file = file.with_extension("html");
        }
        if file.is_file() && file.starts_with(&self.root) {
            Target::Local(file)
        } else {
            Target::Keep
        }
    }

    fn data_uri(&mut self, file: &Path) -> Option<String> {
        if let Some(found) = self.cache.get(file) {
            return Some(found.clone());
        }
        let bytes = fs::read(file).ok()?;
        let kind = content_type(file).split(';').next().unwrap_or_default();
        let uri = format!("data:{kind};base64,{}", STANDARD.encode(bytes));
        self.cache.insert(file.to_path_buf(), uri.clone());
        Some(uri)
    }

    /// The `data:` URI for a local file, or None to leave the reference as it is.
    fn inline(&mut self, base: &Url, href: &str) -> Option<String> {
        match self.target(base, href) {
            Target::Local(file) => self.data_uri(&file),
            Target::Remote(url) => {
                if !url.starts_with("https://fonts.gstatic.com/") {
                    self.notes.insert(format!(
                        "Can't load in an artifact, so it won't show: {url}"
                    ));
                }
                None
            }
            Target::Keep => None,
        }
    }

    fn relative(&self, file: &Path) -> String {
        file.strip_prefix(&self.root)
            .unwrap_or(file)
            .to_string_lossy()
            .replace('\\', "/")
    }
}

struct Sheet {
    css: String,
    base: Url,
    pages: Vec<String>,
}

pub fn convert(root: &Path, pages: Vec<(String, String)>, title: Option<String>) -> Preview {
    let pages = order(pages);
    let own_hosts = pages
        .iter()
        .filter_map(|page| link(head(&page.html), "canonical"))
        .filter_map(|canonical| Url::parse(canonical).ok())
        .filter_map(|url| url.host_str().map(str::to_string))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut files = Files {
        root: root.to_path_buf(),
        own_hosts,
        cache: HashMap::new(),
        notes: BTreeSet::new(),
    };
    let ids: HashMap<String, String> = pages
        .iter()
        .map(|page| (page.path.clone(), page.id.clone()))
        .collect();

    let mut sheets: Vec<Sheet> = Vec::new();
    let mut head_links = Vec::new();
    let mut sections = String::new();
    for page in &pages {
        let base = files.base(&page.path);
        for (css, sheet_base) in page_css(&page.html, &base, &mut files, &mut head_links) {
            match sheets.iter_mut().find(|sheet| sheet.css == css) {
                Some(sheet) => sheet.pages.push(page.id.clone()),
                None => sheets.push(Sheet {
                    css,
                    base: sheet_base,
                    pages: vec![page.id.clone()],
                }),
            }
        }
        sections.push_str(&section(page, &base, &ids, &mut files));
    }

    let mut font_faces = Vec::new();
    let mut styles = BASE_CSS.to_string();
    for sheet in &sheets {
        let base = sheet.base.clone();
        let mut inline = |href: &str| files.inline(&base, href);
        let mut rewriter = Rewriter::new(&mut inline);
        if sheet.pages.len() < pages.len() {
            let screens: Vec<_> = sheet
                .pages
                .iter()
                .map(|id| format!("[data-screen=\"{id}\"]"))
                .collect();
            rewriter.scope = Some(format!(":where({})", screens.join(", ")));
        }
        styles.push_str(&rewriter.sheet(&sheet.css));
        let (faces, links, notes) = (rewriter.font_faces, rewriter.head_links, rewriter.notes);
        font_faces.extend(faces);
        head_links.extend(links);
        files.notes.extend(notes);
    }

    let mut head_html = String::new();
    for href in head_links.iter().collect::<BTreeSet<_>>() {
        head_html.push_str(&format!(
            "<link rel=\"stylesheet\" href=\"{}\">\n",
            escape(href)
        ));
    }
    if !font_faces.is_empty() {
        head_html.push_str(&format!("<style>\n{}</style>\n", font_faces.concat()));
    }

    let title = title.unwrap_or_else(|| site_name(&pages));
    Preview {
        screen: format!(
            "<template id=\"uh-screen\">\n<style>\n{}</style>\n{}</template>\n{SETUP}",
            styles.replace("</style", "<\\/style"),
            sections
        ),
        head: head_html,
        title,
        screens: pages.iter().map(|page| page.id.clone()).collect(),
        notes: files.notes,
    }
}

/// The home page first and error pages last, so the canvas opens on the page people land on.
fn order(pages: Vec<(String, String)>) -> Vec<Page> {
    let mut pages: Vec<_> = pages
        .into_iter()
        .map(|(path, html)| {
            let id = screen_id(&path);
            let label = label(&id, &html);
            Page {
                path,
                id,
                label,
                html,
            }
        })
        .collect();
    let rank = |page: &Page| match page.path.as_str() {
        "index.html" => 0,
        path if re(r"^(404|500)(/index)?\.html$", "").is_match(path) => 2,
        _ => 1,
    };
    pages.sort_by_key(rank);
    let mut seen = BTreeSet::new();
    for page in &mut pages {
        let mut id = page.id.clone();
        let mut n = 2;
        while !seen.insert(id.clone()) {
            id = format!("{}-{n}", page.id);
            n += 1;
        }
        page.id = id;
    }
    pages
}

pub fn screen_id(path: &str) -> String {
    let path = path.strip_suffix(".html").unwrap_or(path);
    let path = path.strip_suffix("index").unwrap_or(path);
    let id = re(r"[^a-z0-9]+", "")
        .replace_all(&path.to_ascii_lowercase(), "-")
        .trim_matches('-')
        .to_string();
    if id.is_empty() {
        "home".to_string()
    } else {
        id
    }
}

fn title_text(html: &str) -> Option<String> {
    let caps = re(r"<title\b[^>]*>([\s\S]*?)</title>", "i").captures(html)?;
    let text = js::trim(&caps[1]).to_string();
    (!text.is_empty()).then_some(text)
}

fn label(id: &str, html: &str) -> String {
    if id == "home" {
        return "Home".to_string();
    }
    title_text(html)
        .and_then(|title| {
            re(r"\s+[|–—·]\s+", "")
                .split(&title)
                .next()
                .map(str::to_string)
        })
        .unwrap_or_else(|| id.to_string())
}

fn site_name(pages: &[Page]) -> String {
    let home = pages
        .iter()
        .find(|page| page.id == "home")
        .or(pages.first());
    home.and_then(|page| title_text(&page.html))
        .and_then(|title| {
            re(r"\s+[|–—·]\s+", "")
                .split(&title)
                .last()
                .map(str::to_string)
        })
        .unwrap_or_else(|| "Site".to_string())
}

/// The page's stylesheets and `<style>` blocks in order, each with the URL its own url()s resolve against.
fn page_css(
    html: &str,
    base: &Url,
    files: &mut Files,
    head_links: &mut Vec<String>,
) -> Vec<(String, Url)> {
    let mut found = Vec::new();
    let pattern = re(r"<link\b[^>]*>|<style\b[^>]*>([\s\S]*?)</style>", "i");
    for caps in pattern.captures_iter(html) {
        if let Some(body) = caps.get(1) {
            found.push((body.as_str().to_string(), base.clone()));
            continue;
        }
        let tag = &caps[0];
        let is_sheet = attr(tag, "rel").is_some_and(|rel| {
            rel.to_ascii_lowercase()
                .split_whitespace()
                .any(|name| name == "stylesheet")
        });
        let Some(href) = attr(tag, "href").filter(|_| is_sheet) else {
            continue;
        };
        match files.target(base, href) {
            Target::Local(file) => {
                let css = fs::read(&file)
                    .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                    .unwrap_or_default();
                let sheet_base = files.base(&files.relative(&file));
                found.push((css, sheet_base));
            }
            Target::Remote(url) if url.starts_with(GOOGLE_FONTS) => head_links.push(url),
            Target::Remote(url) => {
                files
                    .notes
                    .insert(format!("Remote stylesheet left out: {url}"));
            }
            Target::Keep => {}
        }
    }
    found
}

fn section(page: &Page, base: &Url, ids: &HashMap<String, String>, files: &mut Files) -> String {
    let html_attrs = re(r"<html\b([^>]*)>", "i")
        .captures(&page.html)
        .map(|caps| caps[1].to_string())
        .unwrap_or_default();
    let body = re(r"<body\b([^>]*)>([\s\S]*?)(?:</body>|$)", "i").captures(&page.html);
    let (body_attrs, inner) = match &body {
        Some(caps) => (caps[1].to_string(), caps[2].to_string()),
        None => (String::new(), page.html.clone()),
    };
    let inner = body_content(&inner, base, ids, files);
    let root = wrapper(ROOT_CLASS, &html_attrs, base, files);
    let body = wrapper(BODY_CLASS, &body_attrs, base, files);
    format!(
        "<section data-screen=\"{id}\" data-title=\"{title}\" data-uh=\"{id}\">\n{root}{body}\n{inner}\n</div></div>\n</section>\n",
        id = page.id,
        title = escape(&page.label),
    )
}

/// The opening tag of a wrapper div, keeping the `<html>` or `<body>` tag's class, lang, style and data attributes.
fn wrapper(class: &str, attrs: &str, base: &Url, files: &mut Files) -> String {
    let tag = format!("<x {attrs}>");
    let mut out = format!("<div class=\"{class}");
    if let Some(extra) = attr(&tag, "class").filter(|extra| !extra.is_empty()) {
        out.push(' ');
        out.push_str(extra);
    }
    out.push('"');
    if let Some(lang) = attr(&tag, "lang") {
        out.push_str(&format!(" lang=\"{lang}\""));
    }
    if let Some(style) = attr(&tag, "style") {
        out.push_str(&format!(" style=\"{}\"", inline_style(style, base, files)));
    }
    for caps in re(r#"\s(data-[\w-]+)\s*=\s*("[^"]*"|'[^']*')"#, "i").captures_iter(attrs) {
        out.push_str(&format!(" {}={}", &caps[1], &caps[2]));
    }
    out.push('>');
    out
}

fn body_content(
    html: &str,
    base: &Url,
    ids: &HashMap<String, String>,
    files: &mut Files,
) -> String {
    let scripts = re(r"<script\b([^>]*)>[\s\S]*?</script>", "i");
    let run = scripts
        .captures_iter(html)
        .filter(|caps| !caps[1].to_ascii_lowercase().contains("ld+json"))
        .count();
    if run > 0 {
        files.notes.insert(
            "Scripts don't run in the preview, so it shows each page as it is before its JavaScript runs"
                .to_string(),
        );
    }
    let html = scripts.replace_all(html, "");
    let html = re(r"<style\b[^>]*>[\s\S]*?</style>", "i").replace_all(&html, "");
    let html = re(r"<!--[\s\S]*?-->", "").replace_all(&html, "");
    re(r"<[a-zA-Z][\w-]*\b[^>]*>", "")
        .replace_all(&html, |caps: &regex::Captures| {
            open_tag(&caps[0], base, ids, files)
        })
        .into_owned()
}

fn open_tag(tag: &str, base: &Url, ids: &HashMap<String, String>, files: &mut Files) -> String {
    let name = re(r"^<([\w-]+)", "")
        .captures(tag)
        .map(|caps| caps[1].to_ascii_lowercase())
        .unwrap_or_default();
    let mut tag = tag.to_string();
    if let Some(style) = attr(&tag, "style").map(str::to_string) {
        tag = set_attr(&tag, "style", &inline_style(&style, base, files));
    }
    match name.as_str() {
        "link"
            if attr(&tag, "rel")
                .is_some_and(|rel| rel.to_ascii_lowercase().contains("stylesheet")) =>
        {
            String::new()
        }
        "a" => {
            let page = attr(&tag, "href").and_then(|href| match files.target(base, href) {
                Target::Local(file) => ids.get(&files.relative(&file)).cloned(),
                _ => None,
            });
            match page {
                Some(id) => set_attr(&tag, "data-nav", &id),
                None => tag,
            }
        }
        "source" if attr(&tag, "srcset").is_some() => String::new(),
        "img" | "source" | "video" | "audio" | "input" | "track" => {
            for key in ["src", "poster"] {
                if let Some(href) = attr(&tag, key).map(str::to_string)
                    && let Some(uri) = files.inline(base, &href)
                {
                    tag = set_attr(&tag, key, &uri);
                }
            }
            remove_attr(&remove_attr(&tag, "srcset"), "sizes")
        }
        "iframe" => {
            let src = attr(&tag, "src").unwrap_or("");
            files.notes.insert(format!(
                "An embedded frame won't load in an artifact: {src}"
            ));
            tag
        }
        _ => tag,
    }
}

fn inline_style(style: &str, base: &Url, files: &mut Files) -> String {
    let style = style.replace("&quot;", "\"").replace("&#39;", "'");
    let mut inline = |href: &str| files.inline(base, href);
    let mut rewriter = Rewriter::new(&mut inline);
    rewriter.values(&style).replace('"', "'")
}

fn attr_pattern(name: &str) -> String {
    format!(r#"\s+{name}\b(?:\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+))?"#)
}

pub fn remove_attr(tag: &str, name: &str) -> String {
    re(&attr_pattern(name), "i").replace(tag, "").into_owned()
}

pub fn set_attr(tag: &str, name: &str, value: &str) -> String {
    let value = format!(" {name}=\"{}\"", escape(value));
    let found = re(&attr_pattern(name), "i");
    if found.is_match(tag) {
        return found.replace(tag, regex::NoExpand(&value)).into_owned();
    }
    let end = if tag.ends_with("/>") {
        tag.len() - 2
    } else {
        tag.len() - 1
    };
    format!("{}{value}{}", &tag[..end], &tag[end..])
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
