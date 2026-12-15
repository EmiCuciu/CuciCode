//! The open story tabs of a project that are not published yet, kept in the user's CuciCode folder (never in the
//! repository) so Write Stories brings them back after a restart. Both apps read and write the same file.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::error::AppResult;
use crate::jsonfile::{read_optional, write_atomic};
use crate::paths::{claude_config_dir, encode_project_path, CUCICODE_DIR};

const DRAFTS_DIR: &str = "story-drafts";
const SECTIONS_KEY: &str = "sections";

/// Where the unpublished stories of `project` are kept.
pub fn drafts_file(project: &Path) -> AppResult<PathBuf> {
    Ok(claude_config_dir()?.join(CUCICODE_DIR).join(DRAFTS_DIR).join(format!("{}.json", encode_project_path(project))))
}

/// The saved story sections in `file`, one per tab; empty when nothing is saved.
pub fn load(file: &Path) -> AppResult<Vec<String>> {
    let saved = read_optional(file)?;
    let sections = saved.as_ref().and_then(|value| value.get(SECTIONS_KEY)).and_then(Value::as_array);
    Ok(sections.map(|sections| sections.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default())
}

/// Keeps `sections` in `file`; tabs with only blank text are left out, and nothing left removes the file.
pub fn save(file: &Path, sections: &[String]) -> AppResult<()> {
    let kept: Vec<&String> = sections.iter().filter(|section| !section.trim().is_empty()).collect();
    if kept.is_empty() {
        return match fs::remove_file(file) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        };
    }
    write_atomic(file, &json!({ SECTIONS_KEY: kept }))
}

#[cfg(test)]
#[path = "../../tests/unit/tracker/saved_drafts.rs"]
mod tests;
