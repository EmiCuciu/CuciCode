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
#[path = "../tests/unit/rust_mode.rs"]
mod tests;
