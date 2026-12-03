//! What `beedle preview` relies on in ultrahand's canvas, checked before every build and in the
//! page it builds. ultrahand changes independently, so a change that breaks the preview has to
//! stop it with a message naming the part that moved, never ship a page that half works.

use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::js::re;

/// Each part of the canvas the preview depends on, the text that shows it's still there, and the file it's in.
const NEEDS: &[(&str, &str, &str)] = &[
    (
        "the screen template <template id=\"uh-screen\">",
        "'uh-screen'",
        "canvas.html",
    ),
    (
        "the config block id=\"uh-config\"",
        "uh-config",
        "canvas.html",
    ),
    (
        "the setup hook window.ultrahandSetup",
        "ultrahandSetup",
        "canvas.html",
    ),
    ("screens marked data-screen", "[data-screen]", "canvas.html"),
    (
        "links between screens with data-nav",
        "[data-nav]",
        "canvas.html",
    ),
    (
        "the frame as a size container named screen",
        "container: screen",
        "canvas.html",
    ),
    (
        "the Light / Dark toggle on data-scheme",
        "data-scheme",
        "canvas.html",
    ),
    ("canvas.toast", "toast:", "canvas.html"),
    ("the config's minTarget", "minTarget", "canvas.html"),
    ("the config's extraChecks", "extraChecks", "canvas.html"),
    ("the config's initialPreset", "initialPreset", "canvas.html"),
    ("the config's limits", "limits", "canvas.html"),
    ("the config's device", "cfg.device", "canvas.html"),
    ("the config's title", "cfg.title", "canvas.html"),
    ("the config's platform", "cfg.platform", "canvas.html"),
    ("the config's presets", "cfg.presets", "canvas.html"),
    ("a preset's frame", "p.frame", "canvas.html"),
    ("a preset's window", "p.window", "canvas.html"),
    ("the build's --head option", "opt.head", "build.mjs"),
    ("the build's --screen option", "opt.screen", "build.mjs"),
    ("the build's --config option", "opt.config", "build.mjs"),
    ("the build's --out option", "opt.out", "build.mjs"),
    ("the build's --title option", "opt.title", "build.mjs"),
];

/// How every contract failure starts, so the skill and a reader can't miss it. Exit code 3.
pub const BROKEN: &str = "PREVIEW BROKEN";

pub fn version(ultrahand: &Path) -> String {
    fs::read_to_string(ultrahand.join(".claude-plugin/plugin.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|plugin| plugin["version"].as_str().map(str::to_string))
        .unwrap_or_else(|| "of unknown version".to_string())
}

fn broke(ultrahand: &Path, what: &[String]) -> String {
    let mut text = format!(
        "{BROKEN}: ultrahand {} at {} no longer matches what beedle preview expects.\n",
        version(ultrahand),
        ultrahand.display()
    );
    for item in what {
        text.push_str(&format!("  - {item}\n"));
    }
    text.push_str("Update cli/src/preview to match the canvas (shared/canvas/README.md), or install an ultrahand version that matches. No preview was published.");
    text
}

/// Checks the canvas before building. Lists every missing part at once.
pub fn check_canvas(ultrahand: &Path) -> Result<(), String> {
    let canvas = ultrahand.join("shared/canvas");
    let mut missing = Vec::new();
    for (what, needle, file) in NEEDS {
        let text = fs::read_to_string(canvas.join(file)).unwrap_or_default();
        if !text.contains(needle) {
            missing.push(format!("{what} is missing from shared/canvas/{file}"));
        }
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(broke(ultrahand, &missing))
    }
}

/// Checks the built page holds what was put in: the config as written, every screen and the setup hook.
pub fn check_page(
    ultrahand: &Path,
    page: &str,
    config: &Value,
    screens: &[String],
) -> Result<(), String> {
    let mut wrong = Vec::new();
    let block = re(
        r#"<script type="application/json" id="uh-config">([\s\S]*?)</script>"#,
        "",
    )
    .captures(page)
    .and_then(|caps| serde_json::from_str::<Value>(&caps[1]).ok());
    match block {
        None => wrong.push("the built page has no readable uh-config block".to_string()),
        Some(built) => {
            for key in config.as_object().into_iter().flatten().map(|(key, _)| key) {
                if built.get(key) != config.get(key) {
                    wrong.push(format!("the built config changed or dropped \"{key}\""));
                }
            }
        }
    }
    for id in screens {
        if !page.contains(&format!("data-screen=\"{id}\"")) {
            wrong.push(format!("the built page lost the screen \"{id}\""));
        }
    }
    if !page.contains("window.ultrahandSetup = function") {
        wrong.push("the built page lost the setup script".to_string());
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(broke(ultrahand, &wrong))
    }
}

/// ultrahand's build warnings are about screen code that won't work in the canvas, and the screen
/// is beedle's, so any warning means the two have drifted.
pub fn check_warnings(ultrahand: &Path, stderr: &str) -> Result<(), String> {
    let warnings: Vec<String> = stderr
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| format!("the build said: {}", line.trim()))
        .collect();
    if warnings.is_empty() {
        Ok(())
    } else {
        Err(broke(ultrahand, &warnings))
    }
}
