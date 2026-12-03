//! Rewrites a site's CSS so it works inside the canvas's shadow root: `html`, `body` and `:root`
//! become the wrapper divs, size `@media` queries become `@container screen` queries, viewport
//! units become container units, and `@font-face` rules move out to the document head.

use std::collections::BTreeSet;

use crate::js::re;

pub const ROOT_CLASS: &str = "beedle-root";
pub const BODY_CLASS: &str = "beedle-body";

const NESTING_AT_RULES: &[&str] = &[
    "media",
    "supports",
    "layer",
    "container",
    "scope",
    "document",
    "starting-style",
];
const SIZE_FEATURES: &[&str] = &["width", "height", "aspect-ratio", "orientation"];

pub const NOTE_MIXED_MEDIA: &str = "A @media query mixes the window size with other features, so it stays a media query and follows the browser window, not the frame";
pub const NOTE_COLOR_SCHEME: &str = "prefers-color-scheme rules follow the viewer's system setting, not the canvas's Light / Dark toggle";
pub const NOTE_IMPORT: &str =
    "A local @import was left out: link the stylesheet from the page instead";

pub struct Rewriter<'a> {
    /// A selector every rule is prefixed with, for CSS that only some pages load.
    pub scope: Option<String>,
    /// Turns a url() target into the one to use, or None to keep it.
    pub url: &'a mut dyn FnMut(&str) -> Option<String>,
    /// `@font-face` rules, which don't load inside a shadow root.
    pub font_faces: Vec<String>,
    /// Remote stylesheets imported with `@import`, to link from the head.
    pub head_links: Vec<String>,
    pub notes: BTreeSet<String>,
}

enum Item<'t> {
    Statement(&'t str),
    Block { prelude: &'t str, body: &'t str },
}

impl<'a> Rewriter<'a> {
    pub fn new(url: &'a mut dyn FnMut(&str) -> Option<String>) -> Self {
        Rewriter {
            scope: None,
            url,
            font_faces: Vec::new(),
            head_links: Vec::new(),
            notes: BTreeSet::new(),
        }
    }

    pub fn sheet(&mut self, css: &str) -> String {
        let css = re(r"/\*[\s\S]*?\*/", "").replace_all(css, "");
        self.block(&css)
    }

    fn block(&mut self, text: &str) -> String {
        let mut out = String::new();
        for item in items(text) {
            match item {
                Item::Statement(statement) => out.push_str(&self.statement(statement)),
                Item::Block { prelude, body } => out.push_str(&self.rule(prelude, body)),
            }
        }
        out
    }

    fn statement(&mut self, statement: &str) -> String {
        let trimmed = statement.trim();
        if !re(r"^@import\b", "i").is_match(trimmed) {
            return format!("{};\n", self.values(trimmed));
        }
        let target = url_target(trimmed).unwrap_or_default();
        if target.starts_with("https://") || target.starts_with("//") {
            self.head_links.push(target);
        } else {
            self.notes.insert(NOTE_IMPORT.to_string());
        }
        String::new()
    }

    fn rule(&mut self, prelude: &str, body: &str) -> String {
        let prelude = prelude.trim();
        let Some(at) = prelude.strip_prefix('@') else {
            let selectors = self.selectors(prelude);
            return format!("{selectors} {{{}}}\n", self.values(body));
        };
        let name = at
            .split(|c: char| c.is_whitespace() || c == '(')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if name == "font-face" {
            let face = format!("@font-face {{{}}}\n", self.values(body));
            self.font_faces.push(face);
            return String::new();
        }
        if name == "media" {
            let query = at[name.len()..].trim();
            let prelude = match media_to_container(query) {
                Media::Container(query) => format!("@container screen {query}"),
                Media::Keep(note) => {
                    if let Some(note) = note {
                        self.notes.insert(note.to_string());
                    }
                    prelude.to_string()
                }
            };
            return format!("{prelude} {{\n{}}}\n", self.block(body));
        }
        if NESTING_AT_RULES.contains(&name.as_str()) {
            return format!("{prelude} {{\n{}}}\n", self.block(body));
        }
        format!("{prelude} {{{}}}\n", self.values(body))
    }

    fn selectors(&self, prelude: &str) -> String {
        split_top(prelude, ',')
            .into_iter()
            .map(|part| {
                let part = replace_roots(part.trim());
                match &self.scope {
                    Some(scope) => format!("{scope} {part}"),
                    None => part,
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Rewrites url() targets and viewport units in declarations.
    pub fn values(&mut self, text: &str) -> String {
        let urls = re(r#"url\(\s*(?:"([^"]*)"|'([^']*)'|([^)\s]*))\s*\)"#, "i");
        let mut out = String::new();
        let mut last = 0;
        for caps in urls.captures_iter(text) {
            let whole = caps.get(0).unwrap();
            let target = (1..=3)
                .find_map(|group| caps.get(group))
                .map_or("", |found| found.as_str());
            out.push_str(&text[last..whole.start()]);
            match (self.url)(target) {
                Some(replacement) => out.push_str(&format!("url(\"{replacement}\")")),
                None => out.push_str(whole.as_str()),
            }
            last = whole.end();
        }
        out.push_str(&text[last..]);
        viewport_units(&out)
    }
}

fn url_target(statement: &str) -> Option<String> {
    re(r#"^@import\s+(?:url\(\s*)?["']?([^"')\s;]+)"#, "i")
        .captures(statement)
        .map(|caps| caps[1].to_string())
}

/// Splits CSS into statements and blocks, keeping strings, parentheses and nested braces whole.
fn items(text: &str) -> Vec<Item<'_>> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut start = 0;
    let mut at = 0;
    let mut parens = 0usize;
    while at < bytes.len() {
        match bytes[at] {
            quote @ (b'"' | b'\'') => at = skip_string(bytes, at, quote),
            b'\\' => at += 1,
            b'(' => parens += 1,
            b')' => parens = parens.saturating_sub(1),
            b';' if parens == 0 => {
                if !text[start..at].trim().is_empty() {
                    found.push(Item::Statement(&text[start..at]));
                }
                start = at + 1;
            }
            b'{' if parens == 0 => {
                let close = matching_brace(bytes, at);
                found.push(Item::Block {
                    prelude: &text[start..at],
                    body: &text[at + 1..close.min(bytes.len())],
                });
                at = close;
                start = at + 1;
            }
            _ => {}
        }
        at += 1;
    }
    if !text.get(start..).unwrap_or("").trim().is_empty() {
        found.push(Item::Statement(&text[start..]));
    }
    found
}

fn skip_string(bytes: &[u8], open: usize, quote: u8) -> usize {
    let mut at = open + 1;
    while at < bytes.len() && bytes[at] != quote {
        if bytes[at] == b'\\' {
            at += 1;
        }
        at += 1;
    }
    at
}

fn matching_brace(bytes: &[u8], open: usize) -> usize {
    let mut depth = 0;
    let mut at = open;
    while at < bytes.len() {
        match bytes[at] {
            quote @ (b'"' | b'\'') => at = skip_string(bytes, at, quote),
            b'\\' => at += 1,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return at;
                }
            }
            _ => {}
        }
        at += 1;
    }
    bytes.len()
}

/// Splits on `separator` outside parentheses, brackets and strings.
fn split_top(text: &str, separator: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut quote = None;
    let mut start = 0;
    for (at, c) in text.char_indices() {
        match (quote, c) {
            (Some(open), _) if c == open => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '[') => depth += 1,
            (None, ')' | ']') => depth -= 1,
            (None, _) if c == separator && depth == 0 => {
                parts.push(&text[start..at]);
                start = at + c.len_utf8();
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    parts
}

/// Points `html`, `:root` and `body` selectors at the wrapper divs the preview puts round each page.
pub fn replace_roots(selector: &str) -> String {
    let is_start = |c: Option<char>| c.is_none_or(|c| c.is_whitespace() || ">+~,(".contains(c));
    let is_end = |c: Option<char>| c.is_none_or(|c| c.is_whitespace() || ">+~,.:#[)".contains(c));
    let mut out = String::new();
    let mut rest = selector;
    let mut previous = None;
    let mut brackets = 0;
    while let Some(c) = rest.chars().next() {
        if c == '[' {
            brackets += 1;
        } else if c == ']' {
            brackets -= 1;
        }
        if brackets == 0 && is_start(previous) {
            let lower = rest.to_ascii_lowercase();
            let swap = [
                ("html", ROOT_CLASS),
                (":root", ROOT_CLASS),
                ("body", BODY_CLASS),
            ]
            .into_iter()
            .find(|(name, _)| lower.starts_with(name) && is_end(rest[name.len()..].chars().next()));
            if let Some((name, class)) = swap {
                out.push('.');
                out.push_str(class);
                rest = &rest[name.len()..];
                previous = Some('x');
                continue;
            }
        }
        out.push(c);
        previous = Some(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

pub enum Media {
    Container(String),
    Keep(Option<&'static str>),
}

/// Turns a media query list that only tests the window size into a container query on the frame.
pub fn media_to_container(list: &str) -> Media {
    let mut queries = Vec::new();
    for query in split_top(list, ',') {
        let query = query.trim();
        let query = re(r"^only\s+", "i").replace(query, "");
        let bare = re(r"^(?:screen|all)\s+and\s+", "i").replace(&query, "");
        if !bare.starts_with('(') && !re(r"^not\s*\(", "i").is_match(&bare) {
            return Media::Keep(None);
        }
        match features(&bare) {
            Features::Size => queries.push(bare.trim().to_string()),
            Features::Mixed => return Media::Keep(Some(NOTE_MIXED_MEDIA)),
            Features::Other(color) => return Media::Keep(color.then_some(NOTE_COLOR_SCHEME)),
        }
    }
    match queries.as_slice() {
        [one] => Media::Container(one.clone()),
        many => Media::Container(
            many.iter()
                .map(|query| format!("({query})"))
                .collect::<Vec<_>>()
                .join(" or "),
        ),
    }
}

enum Features {
    Size,
    Mixed,
    /// No size feature; true if one is prefers-color-scheme.
    Other(bool),
}

fn features(query: &str) -> Features {
    let innermost = re(r"\(([^()]*)\)", "");
    let mut text = query.to_string();
    let (mut size, mut other, mut color) = (false, false, false);
    while let Some(caps) = innermost.captures(&text) {
        let inner = caps[1].trim().to_ascii_lowercase();
        if !re(r"^(?:\s|x|and|or|not)*$", "").is_match(&inner) {
            if is_size_feature(&inner) {
                size = true;
            } else {
                other = true;
                color |= inner.contains("prefers-color-scheme");
            }
        }
        let range = caps.get(0).unwrap().range();
        text.replace_range(range, " x ");
    }
    let rest = text.to_ascii_lowercase();
    if !re(r"^(?:\s|x|and|or|not)*$", "").is_match(&rest) {
        return Features::Other(false);
    }
    match (size, other) {
        (true, false) => Features::Size,
        (true, true) => Features::Mixed,
        _ => Features::Other(color),
    }
}

fn is_size_feature(inner: &str) -> bool {
    if let Some((name, _)) = inner.split_once(':') {
        let name = name.trim();
        let name = name
            .strip_prefix("min-")
            .or_else(|| name.strip_prefix("max-"))
            .unwrap_or(name);
        return SIZE_FEATURES.contains(&name);
    }
    let without_numbers = re(r"[0-9]*\.?[0-9]+[a-z%]*", "i").replace_all(inner, " ");
    let names: Vec<_> = re(r"[a-z][a-z-]*", "")
        .find_iter(&without_numbers)
        .map(|found| found.as_str())
        .collect();
    !names.is_empty() && names.iter().all(|name| SIZE_FEATURES.contains(name))
}

/// Viewport units measure the artifact's window; container units measure the frame.
pub fn viewport_units(text: &str) -> String {
    re(
        r"([0-9]*\.?[0-9]+)(dvh|svh|lvh|vh|dvw|svw|lvw|vw|vmin|vmax|vi|vb)\b",
        "i",
    )
    .replace_all(text, |caps: &regex::Captures| {
        let unit = match caps[2].to_ascii_lowercase().as_str() {
            "vmin" => "cqmin",
            "vmax" => "cqmax",
            "vi" => "cqi",
            "vb" => "cqb",
            unit if unit.ends_with('h') => "cqh",
            _ => "cqw",
        };
        format!("{}{unit}", &caps[1])
    })
    .into_owned()
}
