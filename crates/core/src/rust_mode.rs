use std::fs;
use std::path::Path;

use serde::Serialize;
use serde_json::Value;

use crate::settings::cucicode::{effective_setting, ProjectSettings};

const CARGO_MANIFEST: &str = "Cargo.toml";
const WORKSPACE_TABLE: &str = "[workspace]";
const FORMAT_CHECK: &str = "cargo fmt --all -- --check";
const TEST: &str = "cargo test --workspace";
const LINT: &str = "cargo clippy --workspace --all-targets -- -D warnings";
const STRICT_LINTS: &str = " -W clippy::pedantic";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum RustModeSetting {
    Auto,
    On,
    Off,
}

/// Whether a project works in Rust Mode, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RustMode {
    pub setting: RustModeSetting,
    pub strict: bool,
    pub cargo: bool,
    pub workspace: bool,
    pub active: bool,
}

fn setting(settings: &ProjectSettings) -> RustModeSetting {
    match effective_setting(settings, &["rust", "mode"]).as_ref().and_then(Value::as_str) {
        Some("on") => RustModeSetting::On,
        Some("off") => RustModeSetting::Off,
        _ => RustModeSetting::Auto,
    }
}

/// Rust Mode is on when the project says so, or, on `auto`, when a `Cargo.toml` sits at its root.
pub fn resolve(project: &Path, settings: &ProjectSettings) -> RustMode {
    let manifest = project.join(CARGO_MANIFEST);
    let cargo = manifest.is_file();
    let workspace = cargo && fs::read_to_string(&manifest).is_ok_and(|text| text.lines().any(|line| line.trim() == WORKSPACE_TABLE));
    let setting = setting(settings);
    let strict = effective_setting(settings, &["rust", "strict"]).and_then(|value| value.as_bool()).unwrap_or(false);
    let active = match setting {
        RustModeSetting::On => true,
        RustModeSetting::Off => false,
        RustModeSetting::Auto => cargo,
    };
    RustMode { setting, strict, cargo, workspace, active }
}

/// The checks a Rust project runs in Rust Mode: clippy with warnings as errors, then the tests. Strict mode also
/// requires rustfmt formatting and pedantic lints; they stay out of the normal mode because an existing code base
/// rarely passes them, and passing them means reformatting files the change never touched.
pub fn check_commands(mode: &RustMode) -> Vec<String> {
    if mode.strict {
        vec![FORMAT_CHECK.to_owned(), format!("{LINT}{STRICT_LINTS}"), TEST.to_owned()]
    } else {
        vec![LINT.to_owned(), TEST.to_owned()]
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn project(name: &str, manifest: Option<&str>) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("cucicode-rust-mode-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        if let Some(text) = manifest {
            fs::write(dir.join(CARGO_MANIFEST), text).unwrap();
        }
        dir
    }

    fn settings(shared: Value, local: Value) -> ProjectSettings {
        ProjectSettings { shared: shared.as_object().cloned().unwrap_or_default(), local: local.as_object().cloned().unwrap_or_default() }
    }

    #[test]
    fn auto_follows_the_cargo_manifest_and_spots_a_workspace() {
        let crate_dir = project("crate", Some("[package]\nname = \"x\"\n"));
        let mode = resolve(&crate_dir, &settings(json!({}), json!({})));
        assert_eq!((mode.setting, mode.active, mode.workspace), (RustModeSetting::Auto, true, false));
        let workspace_dir = project("workspace", Some("[workspace]\nmembers = [\"a\"]\n"));
        assert!(resolve(&workspace_dir, &settings(json!({}), json!({}))).workspace);
        let plain = project("plain", None);
        assert!(!resolve(&plain, &settings(json!({}), json!({}))).active);
        for dir in [crate_dir, workspace_dir, plain] {
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn the_personal_setting_wins_and_turns_it_on_or_off() {
        let dir = project("forced", None);
        let on = resolve(&dir, &settings(json!({ "rust": { "mode": "off" } }), json!({ "rust": { "mode": "on", "strict": true } })));
        assert!(on.active && on.strict && !on.cargo);
        fs::write(dir.join(CARGO_MANIFEST), "[package]").unwrap();
        assert!(!resolve(&dir, &settings(json!({ "rust": { "mode": "off" } }), json!({}))).active);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn strict_mode_adds_formatting_and_pedantic_lints() {
        let dir = project("checks", Some("[package]"));
        let normal = resolve(&dir, &settings(json!({}), json!({})));
        assert_eq!(check_commands(&normal), vec![LINT, TEST]);
        let strict = RustMode { strict: true, ..normal };
        assert_eq!(check_commands(&strict)[0], FORMAT_CHECK);
        assert!(check_commands(&strict)[1].ends_with("-D warnings -W clippy::pedantic"));
        fs::remove_dir_all(dir).unwrap();
    }
}
