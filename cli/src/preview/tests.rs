use std::fs;
use std::path::Path;

use super::css::{Media, Rewriter, media_to_container, replace_roots, viewport_units};
use super::site::{convert, remove_attr, screen_id, set_attr};
use super::{contract, find_ultrahand};
use crate::audit::read_pages;

const SPOTTER: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../tests/fixtures/spotter/site"
);

fn container(list: &str) -> Option<String> {
    match media_to_container(list) {
        Media::Container(query) => Some(query),
        Media::Keep(_) => None,
    }
}

fn rewrite(css: &str) -> (String, Vec<String>) {
    let mut keep = |_: &str| None;
    let mut rewriter = Rewriter::new(&mut keep);
    let out = rewriter.sheet(css);
    (out, rewriter.font_faces)
}

#[test]
fn root_selectors_point_at_the_wrappers() {
    assert_eq!(replace_roots(":root"), ".beedle-root");
    assert_eq!(replace_roots("html"), ".beedle-root");
    assert_eq!(replace_roots("body"), ".beedle-body");
    assert_eq!(
        replace_roots("html.dark body > main"),
        ".beedle-root.dark .beedle-body > main"
    );
    assert_eq!(replace_roots(":is(body, .x) a"), ":is(.beedle-body, .x) a");
}

#[test]
fn names_that_only_start_like_a_root_stay() {
    assert_eq!(replace_roots(".body-copy"), ".body-copy");
    assert_eq!(replace_roots("bodyguard"), "bodyguard");
    assert_eq!(replace_roots("[data-x=\"html\"]"), "[data-x=\"html\"]");
    assert_eq!(replace_roots(".html"), ".html");
}

#[test]
fn size_media_queries_become_container_queries() {
    assert_eq!(
        container("(max-width: 48rem)").as_deref(),
        Some("(max-width: 48rem)")
    );
    assert_eq!(
        container("only screen and (min-width: 600px) and (max-width: 900px)").as_deref(),
        Some("(min-width: 600px) and (max-width: 900px)")
    );
    assert_eq!(
        container("(width >= 40em)").as_deref(),
        Some("(width >= 40em)")
    );
    assert_eq!(
        container("(max-width: 30em), (orientation: portrait)").as_deref(),
        Some("((max-width: 30em)) or ((orientation: portrait))")
    );
}

#[test]
fn other_media_queries_stay() {
    assert!(container("(prefers-reduced-motion: reduce)").is_none());
    assert!(container("print").is_none());
    assert!(container("screen").is_none());
    assert!(container("(min-width: 600px) and (hover: hover)").is_none());
    assert!(matches!(
        media_to_container("(prefers-color-scheme: dark)"),
        Media::Keep(Some(_))
    ));
}

#[test]
fn viewport_units_become_container_units() {
    assert_eq!(viewport_units("min-height: 100vh"), "min-height: 100cqh");
    assert_eq!(
        viewport_units("height: 50dvh; width: 80vw"),
        "height: 50cqh; width: 80cqw"
    );
    assert_eq!(
        viewport_units("font-size: calc(1rem + .5vmin)"),
        "font-size: calc(1rem + .5cqmin)"
    );
    assert_eq!(viewport_units("margin: 2rem"), "margin: 2rem");
}

#[test]
fn a_sheet_moves_font_faces_out_and_keeps_keyframes() {
    let (out, faces) = rewrite(
        "/* c */ @font-face { font-family: X; src: url(x.woff2); }\n\
         @keyframes spin { from { opacity: 0 } to { opacity: 1 } }\n\
         body { margin: 0 } @media (max-width: 600px) { html { font-size: 90% } }",
    );
    assert_eq!(faces.len(), 1);
    assert!(!out.contains("@font-face"));
    assert!(out.contains("@keyframes spin {"));
    assert!(out.contains("from { opacity: 0 }"));
    assert!(out.contains(".beedle-body { margin: 0 }"));
    assert!(out.contains("@container screen (max-width: 600px) {"));
    assert!(out.contains(".beedle-root { font-size: 90% }"));
}

#[test]
fn urls_are_handed_to_the_inliner() {
    let mut inline = |href: &str| (href == "a.png").then(|| "data:image/png;base64,AA".to_string());
    let mut rewriter = Rewriter::new(&mut inline);
    let out = rewriter.sheet(".x { background: url('a.png'), url(b.png); }");
    assert!(out.contains("url(\"data:image/png;base64,AA\")"));
    assert!(out.contains("url(b.png)"));
}

#[test]
fn a_scope_prefixes_every_selector() {
    let mut keep = |_: &str| None;
    let mut rewriter = Rewriter::new(&mut keep);
    rewriter.scope = Some(":where([data-screen=\"a\"])".to_string());
    let out = rewriter.sheet("h1, body p { color: red }");
    assert!(
        out.contains(
            ":where([data-screen=\"a\"]) h1, :where([data-screen=\"a\"]) .beedle-body p {"
        )
    );
}

#[test]
fn screen_ids_come_from_the_path() {
    assert_eq!(screen_id("index.html"), "home");
    assert_eq!(screen_id("privacy/index.html"), "privacy");
    assert_eq!(screen_id("blog/First Post.html"), "blog-first-post");
    assert_eq!(screen_id("404.html"), "404");
}

#[test]
fn attributes_are_set_and_removed() {
    assert_eq!(
        set_attr("<a href=\"/x\">", "data-nav", "x"),
        "<a href=\"/x\" data-nav=\"x\">"
    );
    assert_eq!(
        set_attr("<img src=\"a.png\" />", "src", "b"),
        "<img src=\"b\" />"
    );
    assert_eq!(
        remove_attr("<img srcset=\"a 1x\" src=\"a\">", "srcset"),
        "<img src=\"a\">"
    );
    assert_eq!(
        remove_attr("<img data-src=\"a\" src=\"a\">", "src"),
        "<img data-src=\"a\">"
    );
}

#[test]
fn the_spotter_site_becomes_one_screen_per_page() {
    let root = Path::new(SPOTTER);
    let preview = convert(root, read_pages(root, &[]).unwrap(), None);
    let screen = &preview.screen;
    assert_eq!(preview.title, "Spotter");
    assert_eq!(preview.screens, ["home", "privacy", "404"]);
    let home = screen.find("data-screen=\"home\"").unwrap();
    let privacy = screen.find("data-screen=\"privacy\"").unwrap();
    let missing = screen.find("data-screen=\"404\"").unwrap();
    assert!(home < privacy && privacy < missing);
    assert!(screen.contains("href=\"/privacy/\" data-nav=\"privacy\""));
    assert!(screen.contains("src=\"data:image/webp;base64,"));
    assert!(!screen.contains("srcset="));
    assert!(!screen.contains("application/ld+json"));
    assert!(screen.contains("@container screen (max-width: 48rem)"));
    assert!(screen.contains(".beedle-root {\n  --color-surface"));
    assert!(!screen.contains(":root"));
    assert!(screen.contains("window.ultrahandSetup"));
}

#[test]
fn a_stylesheet_only_some_pages_load_is_scoped_to_them() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("index.html"),
        "<html><head><style>h1{color:red}</style></head><body><h1>A</h1></body></html>",
    )
    .unwrap();
    fs::write(
        dir.path().join("about.html"),
        "<html><head></head><body><h1>B</h1></body></html>",
    )
    .unwrap();
    let preview = convert(
        dir.path(),
        read_pages(dir.path(), &[]).unwrap(),
        Some("T".into()),
    );
    assert!(
        preview
            .screen
            .contains(":where([data-screen=\"home\"]) h1 {")
    );
}

#[test]
fn ultrahand_is_found_in_the_plugin_list() {
    let home = tempfile::tempdir().unwrap();
    let plugin = home.path().join("cache/ultrahand/1.0.0");
    fs::create_dir_all(plugin.join("shared/canvas")).unwrap();
    fs::write(plugin.join("shared/canvas/build.mjs"), "").unwrap();
    let list = home.path().join("plugins");
    fs::create_dir_all(&list).unwrap();
    let json = format!(
        r#"{{"version":2,"plugins":{{"other@x":[{{"installPath":"/nope"}}],"ultrahand@someone":[{{"installPath":"{}"}}]}}}}"#,
        plugin.display()
    );
    fs::write(list.join("installed_plugins.json"), json).unwrap();
    assert_eq!(find_ultrahand(home.path()), Some(plugin));
    assert_eq!(find_ultrahand(Path::new("/nonexistent")), None);
}

fn fake_canvas(dir: &Path, drop: &str) {
    let canvas = dir.join("shared/canvas");
    fs::create_dir_all(&canvas).unwrap();
    let runtime = "'uh-screen' uh-config ultrahandSetup [data-screen] [data-nav] container: screen \
                   data-scheme toast: minTarget extraChecks initialPreset limits cfg.device p.window \
                   cfg.title cfg.platform cfg.presets p.frame";
    let build = "opt.head opt.screen opt.config opt.out opt.title";
    fs::write(canvas.join("canvas.html"), runtime.replace(drop, "")).unwrap();
    fs::write(canvas.join("build.mjs"), build.replace(drop, "")).unwrap();
    fs::create_dir_all(dir.join(".claude-plugin")).unwrap();
    fs::write(
        dir.join(".claude-plugin/plugin.json"),
        r#"{"version":"9.9.9"}"#,
    )
    .unwrap();
}

#[test]
fn a_canvas_with_every_part_passes() {
    let dir = tempfile::tempdir().unwrap();
    fake_canvas(dir.path(), "@nothing@");
    assert!(contract::check_canvas(dir.path()).is_ok());
}

#[test]
fn a_canvas_missing_a_part_fails_loudly_and_names_it() {
    let dir = tempfile::tempdir().unwrap();
    fake_canvas(dir.path(), "ultrahandSetup");
    let error = contract::check_canvas(dir.path()).unwrap_err();
    assert!(
        error.starts_with("PREVIEW BROKEN: ultrahand 9.9.9"),
        "{error}"
    );
    assert!(error.contains("window.ultrahandSetup is missing from shared/canvas/canvas.html"));
}

#[test]
fn each_config_name_the_preview_sets_is_checked() {
    for (name, what) in [
        ("cfg.title", "the config's title"),
        ("cfg.platform", "the config's platform"),
        ("cfg.presets", "the config's presets"),
        ("p.frame", "a preset's frame"),
        ("opt.title", "the build's --title option"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        fake_canvas(dir.path(), name);
        let error = contract::check_canvas(dir.path()).unwrap_err();
        assert!(
            error.contains(&format!("{what} is missing")),
            "{name}: {error}"
        );
    }
}

#[test]
fn a_renamed_build_option_fails() {
    let dir = tempfile::tempdir().unwrap();
    fake_canvas(dir.path(), "opt.head");
    let error = contract::check_canvas(dir.path()).unwrap_err();
    assert!(error.contains("--head option is missing from shared/canvas/build.mjs"));
}

fn page(config: &str, screens: &str) -> String {
    format!(
        "<script type=\"application/json\" id=\"uh-config\">\n{config}\n</script>{screens}\
         <script>window.ultrahandSetup = function (canvas) {{}}</script>"
    )
}

#[test]
fn a_page_that_kept_everything_passes() {
    let config = serde_json::json!({ "title": "T", "minTarget": 24 });
    let built = page(&config.to_string(), "<section data-screen=\"home\">");
    assert!(contract::check_page(Path::new("/x"), &built, &config, &["home".into()]).is_ok());
}

#[test]
fn a_page_that_dropped_config_or_screens_fails() {
    let config = serde_json::json!({ "title": "T", "minTarget": 24 });
    let built = page(r#"{"title":"T"}"#, "<section data-screen=\"home\">");
    let ids = ["home".to_string(), "privacy".to_string()];
    let error = contract::check_page(Path::new("/x"), &built, &config, &ids).unwrap_err();
    assert!(error.starts_with("PREVIEW BROKEN"));
    assert!(error.contains("dropped \"minTarget\""));
    assert!(error.contains("lost the screen \"privacy\""));
    let error = contract::check_page(Path::new("/x"), "<html>", &config, &[]).unwrap_err();
    assert!(error.contains("no readable uh-config block"));
}

#[test]
fn any_build_warning_fails() {
    assert!(contract::check_warnings(Path::new("/x"), "\n").is_ok());
    let error =
        contract::check_warnings(Path::new("/x"), "warning: fetch() won't work\n").unwrap_err();
    assert!(error.contains("the build said: warning: fetch() won't work"));
}
