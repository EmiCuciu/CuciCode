//! Where runs and the stage sessions are kept between restarts, in the files the sidecar's run store writes.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use cucicode_core::error::AppResult;
use cucicode_core::paths::{claude_config_dir, CUCICODE_DIR};

use crate::state::RunState;

/// How many runs a project keeps, newest first.
pub const KEPT_RUNS: usize = 300;
/// How many stage sessions are remembered.
pub const KEPT_STAGE_SESSIONS: usize = 5000;

const RUNS_DIR: &str = "runs";
const STAGE_SESSIONS_FILE: &str = "stage-sessions.json";
const PROJECT_KEY_HEX_CHARS: usize = 16;
const TEMPORARY_SUFFIX: &str = ".tmp";

/// Where CuciCode keeps pipeline runs and their files: outside every repo, next to Claude Code's own data.
pub fn runs_root() -> AppResult<PathBuf> {
    Ok(claude_config_dir()?.join(CUCICODE_DIR).join(RUNS_DIR))
}

fn write_atomically(file: &Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = PathBuf::from(format!("{}{TEMPORARY_SUFFIX}", file.display()));
    std::fs::write(&temporary, text)?;
    std::fs::rename(&temporary, file)
}

/// The SDK sessions pipeline stages ran in, kept so the project's session list can leave them out.
#[derive(Debug)]
pub struct StageSessions {
    root: PathBuf,
    file: PathBuf,
    kept: usize,
    ids: Mutex<Option<Vec<String>>>,
}

impl StageSessions {
    /// The sessions kept under `root`, remembering at most `kept`.
    pub fn new(root: &Path, kept: usize) -> Self {
        Self { root: root.to_path_buf(), file: root.join(STAGE_SESSIONS_FILE), kept, ids: Mutex::new(None) }
    }

    fn loaded(&self) -> Vec<String> {
        let mut guard = self.ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .get_or_insert_with(|| {
                let value = std::fs::read_to_string(&self.file).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok());
                value.and_then(|value| value.get("sessions").and_then(Value::as_array).map(|ids| ids.iter().filter_map(|id| id.as_str().map(str::to_owned)).collect())).unwrap_or_default()
            })
            .clone()
    }

    /// Whether a session is one a stage ran in.
    pub fn has(&self, session_id: &str) -> bool {
        self.loaded().iter().any(|id| id == session_id)
    }

    /// Remembers a stage's session.
    pub fn add(&self, session_id: &str) -> std::io::Result<()> {
        let mut ids = self.loaded();
        if ids.iter().any(|id| id == session_id) {
            return Ok(());
        }
        ids.push(session_id.to_owned());
        let skip = ids.len().saturating_sub(self.kept);
        let kept: Vec<String> = ids.into_iter().skip(skip).collect();
        *self.ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(kept.clone());
        std::fs::create_dir_all(&self.root)?;
        write_atomically(&self.file, &json!({ "sessions": kept }).to_string())
    }
}

/// Saves and loads one project's runs, keeping the newest [`KEPT_RUNS`]; runs saved by older versions load as they are.
#[derive(Debug)]
pub struct RunStore {
    file: PathBuf,
}

impl RunStore {
    /// The store of a project under `root`; the file name hashes the project path, ignoring slash style and case.
    pub fn new(root: &Path, project_path: &str) -> Self {
        let normalized = project_path.replace('\\', "/").to_lowercase();
        let digest = Sha256::digest(normalized.as_bytes());
        let key: String = digest.iter().map(|byte| format!("{byte:02x}")).collect::<String>().chars().take(PROJECT_KEY_HEX_CHARS).collect();
        Self { file: root.join(format!("project-{key}.json")) }
    }

    /// Where the runs are written.
    pub fn file(&self) -> &Path {
        &self.file
    }

    /// The saved runs; a run that cannot be read is left out, a missing or broken file is no runs.
    pub fn load(&self) -> Vec<RunState> {
        let Some(Value::Object(file)) = std::fs::read_to_string(&self.file).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()) else {
            return Vec::new();
        };
        file.get("runs")
            .and_then(Value::as_array)
            .map(|runs| {
                runs.iter()
                    .filter_map(|run| match serde_json::from_value::<RunState>(run.clone()) {
                        Ok(run) => Some(run),
                        Err(error) => {
                            log::warn!("a saved pipeline run could not be read: {error}");
                            None
                        }
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Saves the newest [`KEPT_RUNS`] runs.
    pub fn save(&self, runs: &[RunState]) -> std::io::Result<()> {
        let mut kept: Vec<&RunState> = runs.iter().collect();
        kept.sort_by_key(|run| std::cmp::Reverse(run.created_at));
        kept.truncate(KEPT_RUNS);
        let text = serde_json::to_string(&json!({ "runs": kept })).map_err(std::io::Error::other)?;
        write_atomically(&self.file, &text)
    }
}
