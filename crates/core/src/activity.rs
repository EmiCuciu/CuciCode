use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};

/// Lines kept when the log is trimmed; the file is cut back once it is twice this long.
const KEEP: usize = 2000;

/// What an activity entry records, so Activity can be filtered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ActivityKind {
    Run,
    Stage,
    Approval,
    Merge,
    Error,
    Permission,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ActivityEntry {
    pub ts: u64,
    pub project_id: Option<String>,
    pub project_name: Option<String>,
    pub kind: ActivityKind,
    pub text: String,
    #[serde(default)]
    pub needs_user: bool,
}

/// Appends one entry. The log is CuciCode's own record; Claude Code never reads it.
pub fn append(file: &Path, entry: &ActivityEntry) -> AppResult<()> {
    if entry.text.trim().is_empty() {
        return Err(AppError::Invalid("an activity entry needs a text".into()));
    }
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    let line = serde_json::to_string(entry).map_err(|error| AppError::Invalid(error.to_string()))?;
    let mut handle = OpenOptions::new().create(true).append(true).open(file)?;
    writeln!(handle, "{line}")?;
    drop(handle);
    trim(file)
}

fn trim(file: &Path) -> AppResult<()> {
    let content = fs::read_to_string(file)?;
    let lines: Vec<&str> = content.lines().collect();
    if lines.len() <= KEEP * 2 {
        return Ok(());
    }
    let kept = lines[lines.len() - KEEP..].join("\n");
    let temporary = file.with_extension("jsonl.tmp");
    fs::write(&temporary, format!("{kept}\n"))?;
    fs::rename(&temporary, file)?;
    Ok(())
}

/// The newest entries first. Lines that do not parse are skipped.
pub fn list(file: &Path, limit: usize) -> AppResult<Vec<ActivityEntry>> {
    let content = match fs::read_to_string(file) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    Ok(content.lines().rev().filter_map(|line| serde_json::from_str(line).ok()).take(limit).collect())
}

#[cfg(test)]
#[path = "../tests/unit/activity.rs"]
mod tests;
