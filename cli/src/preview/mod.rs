mod contract;
mod css;
mod site;
#[cfg(test)]
mod tests;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use clap::Args as ClapArgs;
use serde_json::{Value, json};

use crate::audit::read_pages;
use crate::js;

const USAGE: &str = "usage: beedle preview --dir <built site> [--out <folder>] [--title <name>] [--exclude <prefix>]... [--ultrahand <plugin folder>]";
const BUILD: &str = "shared/canvas/build.mjs";
/// An artifact holds at most 16 MiB.
const MAX_BYTES: u64 = 16 * 1024 * 1024;

#[derive(ClapArgs)]
#[command(args_override_self = true)]
pub struct Args {
    /// The built site to preview
    #[arg(long, allow_hyphen_values = true)]
    dir: Option<PathBuf>,
    /// Where to write the canvas page and its parts. Defaults to a new temporary folder
    #[arg(long, allow_hyphen_values = true)]
    out: Option<PathBuf>,
    /// The name in the canvas toolbar. Defaults to the site name from the home page's title
    #[arg(long, allow_hyphen_values = true)]
    title: Option<String>,
    /// A path prefix to leave out. Repeat for more
    #[arg(long, allow_hyphen_values = true)]
    exclude: Vec<String>,
    /// The ultrahand plugin folder. Defaults to the installed ultrahand plugin
    #[arg(long, allow_hyphen_values = true)]
    ultrahand: Option<PathBuf>,
}

/// Browser sizes for a marketing page, from a small phone to a wide desktop.
fn config(title: &str) -> Value {
    let preset = |id: &str, label: &str, width: u32, height: u32, group: &str, frame: &str| {
        let mut preset = json!({
            "id": id, "label": label, "width": width, "height": height,
            "group": group, "frame": frame, "platform": "web",
        });
        if frame == "window" {
            preset["window"] = json!("plain");
        }
        preset
    };
    json!({
        "title": title,
        "platform": "Web page",
        "device": "web",
        "minTarget": 24,
        "presets": [
            preset("phone", "Phone · 390 × 844", 390, 844, "Phone", "phone"),
            preset("tablet", "Tablet · 820 × 1180", 820, 1180, "Tablet", "tablet"),
            preset("laptop", "Laptop · 1280 × 720", 1280, 720, "Desktop", "window"),
            preset("desktop", "Desktop · 1440 × 900", 1440, 900, "Desktop", "window"),
            preset("wide", "Wide · 1920 × 1080", 1920, 1080, "Desktop", "window"),
        ],
        "extraChecks": [
            preset("reflow", "Reflow · 320 × 568", 320, 568, "Checks", "none"),
        ],
        "initialPreset": "laptop",
        "limits": { "minWidth": 320, "minHeight": 256, "maxWidth": 2560, "maxHeight": 1600 },
    })
}

/// The installed ultrahand plugin, from the plugin list in Claude Code's config folder.
pub fn find_ultrahand(config: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(config.join("plugins/installed_plugins.json")).ok()?;
    let list: Value = serde_json::from_str(&text).ok()?;
    let plugins = list.get("plugins")?.as_object()?;
    plugins
        .iter()
        .filter(|(name, _)| name.split('@').next() == Some("ultrahand"))
        .flat_map(|(_, installs)| installs.as_array().cloned().unwrap_or_default())
        .filter_map(|install| install.get("installPath")?.as_str().map(PathBuf::from))
        .find(|path| path.join(BUILD).is_file())
}

pub fn run(args: Args) -> u8 {
    let Some(dir) = args.dir.filter(|dir| dir.is_dir()) else {
        eprintln!("{USAGE}");
        return 2;
    };
    let dir = js::resolve(&dir);
    let config = env::var_os("CLAUDE_CONFIG_DIR").map_or_else(
        || {
            env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default()
                .join(".claude")
        },
        PathBuf::from,
    );
    let Some(ultrahand) = args.ultrahand.or_else(|| find_ultrahand(&config)) else {
        eprintln!(
            "ultrahand isn't installed, and the preview is built with its canvas. Install the ultrahand plugin, or pass --ultrahand <plugin folder>"
        );
        return 2;
    };
    let build = ultrahand.join(BUILD);
    if !build.is_file() {
        eprintln!("{} has no {BUILD}", ultrahand.display());
        return 2;
    }
    if let Err(error) = contract::check_canvas(&ultrahand) {
        eprintln!("{error}");
        return 3;
    }
    let pages = match read_pages(&dir, &args.exclude) {
        Ok(pages) if !pages.is_empty() => pages,
        Ok(_) => {
            eprintln!("No HTML pages in {}", dir.display());
            return 1;
        }
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    };
    let out = match args.out {
        Some(out) => js::resolve(&out),
        None => match tempfile::Builder::new().prefix("beedle-preview-").tempdir() {
            Ok(folder) => folder.keep(),
            Err(error) => {
                eprintln!("can't make a temporary folder: {error}");
                return 1;
            }
        },
    };
    match write_preview(&dir, pages, args.title, &out, &build) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error}");
            if error.starts_with(contract::BROKEN) {
                3
            } else {
                1
            }
        }
    }
}

fn write_preview(
    dir: &Path,
    pages: Vec<(String, String)>,
    title: Option<String>,
    out: &Path,
    build: &Path,
) -> Result<(), String> {
    let preview = site::convert(dir, pages, title);
    let write = |name: &str, text: &str| {
        let path = out.join(name);
        fs::write(&path, text)
            .map_err(|error| format!("can't write {}: {error}", path.display()))?;
        Ok::<PathBuf, String>(path)
    };
    fs::create_dir_all(out).map_err(|error| format!("can't make {}: {error}", out.display()))?;
    let screen = write("screen.html", &preview.screen)?;
    let head = write("head.html", &preview.head)?;
    let config_value = config(&preview.title);
    let config_text = serde_json::to_string_pretty(&config_value).unwrap_or_default();
    let config = write("config.json", &config_text)?;
    let index = out.join("index.html");
    let _ = fs::remove_file(&index);
    let ultrahand = build
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .unwrap_or(build);
    let output = Command::new("node")
        .arg(build)
        .arg("--config")
        .arg(&config)
        .arg("--screen")
        .arg(&screen)
        .arg("--head")
        .arg(&head)
        .arg("--title")
        .arg(&preview.title)
        .arg("--out")
        .arg(&index)
        .output()
        .map_err(|error| format!("can't run node, which builds the canvas: {error}"))?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    let checked = if output.status.success() {
        let page = fs::read_to_string(&index).unwrap_or_default();
        contract::check_warnings(ultrahand, &stderr)
            .and_then(|()| contract::check_page(ultrahand, &page, &config_value, &preview.screens))
    } else {
        Err(format!(
            "{}: ultrahand {}'s canvas build failed:\n{}No preview was published.",
            contract::BROKEN,
            contract::version(ultrahand),
            stderr
        ))
    };
    if let Err(error) = checked {
        let _ = fs::remove_file(&index);
        return Err(error);
    }
    let bytes = fs::metadata(&index).map(|meta| meta.len()).unwrap_or(0);
    for note in &preview.notes {
        println!("note: {note}");
    }
    println!(
        "{} pages in {} ({:.1} MiB), built with ultrahand {}",
        preview.screens.len(),
        index.display(),
        bytes as f64 / 1024.0 / 1024.0,
        contract::version(ultrahand)
    );
    if bytes > MAX_BYTES {
        let _ = fs::remove_file(&index);
        return Err(
            "That's over the 16 MiB an artifact can hold. Use smaller images, or leave sections out with --exclude".to_string(),
        );
    }
    Ok(())
}
