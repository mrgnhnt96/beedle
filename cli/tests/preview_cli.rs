//! Builds the Spotter site with the ultrahand plugin installed on this machine, so a change to
//! either side that breaks the preview fails here. Run it after updating ultrahand or beedle:
//! `cargo test --test preview_cli`. Without ultrahand installed it fails; on a machine that
//! has no ultrahand on purpose, such as CI, set `BEEDLE_SKIP_ULTRAHAND=1`.

use std::path::PathBuf;
use std::process::Command;

const SPOTTER: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../tests/fixtures/spotter/site"
);

fn installed_ultrahand() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let list = std::fs::read_to_string(home.join(".claude/plugins/installed_plugins.json")).ok()?;
    let list: serde_json::Value = serde_json::from_str(&list).ok()?;
    list["plugins"]
        .as_object()?
        .iter()
        .find_map(|(name, installs)| {
            let path = installs[0]["installPath"].as_str()?;
            name.starts_with("ultrahand@").then(|| PathBuf::from(path))
        })
}

#[test]
fn spotter_builds_with_the_installed_ultrahand() {
    if std::env::var_os("BEEDLE_SKIP_ULTRAHAND").is_some_and(|value| value == "1") {
        eprintln!("SKIPPED: BEEDLE_SKIP_ULTRAHAND=1, so the preview contract wasn't checked");
        return;
    }
    let Some(ultrahand) = installed_ultrahand() else {
        panic!(
            "No ultrahand plugin is installed, so the preview contract can't be checked. \
             Install ultrahand, or set BEEDLE_SKIP_ULTRAHAND=1 on a machine without it"
        );
    };
    let out = tempfile::tempdir().unwrap();
    let run = Command::new(env!("CARGO_BIN_EXE_beedle"))
        .args(["preview", "--dir", SPOTTER, "--out"])
        .arg(out.path())
        .arg("--ultrahand")
        .arg(&ultrahand)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(0), "{stderr}");
    let page = std::fs::read_to_string(out.path().join("index.html")).unwrap();
    assert!(page.contains("data-screen=\"privacy\""));
}

#[test]
fn a_missing_ultrahand_folder_stops_the_preview() {
    let out = tempfile::tempdir().unwrap();
    let run = Command::new(env!("CARGO_BIN_EXE_beedle"))
        .args(["preview", "--dir", SPOTTER, "--ultrahand"])
        .arg(out.path())
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&run.stderr).contains("has no shared/canvas/build.mjs"));
}
