//! Everything the engine does outside itself, so tests need no git, processes or sessions.

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{Map, Value};

use cucicode_agent::stop::StopSignal;
use cucicode_core::error::AppResult;

use crate::repos::RepoInfo;

/// Told each tool call an agent makes, as a short line ("Read src/a.ts"), for the stage's live activity.
pub type ActivityFn = Arc<dyn Fn(&str) + Send + Sync>;

/// One agent stage session the engine asks for.
#[derive(Clone)]
pub struct AgentRequest {
    pub run_id: String,
    pub chat_id: String,
    pub stage_id: String,
    pub agent: Option<String>,
    pub prompt: String,
    pub cwd: String,
    pub additional: Vec<String>,
    pub read_only: bool,
    pub schema: Option<Value>,
    pub model: Option<String>,
    /// The provider the run was started with; `None`: the project's chat provider.
    pub provider: Option<String>,
    pub resume: Option<String>,
    pub signal: StopSignal,
    pub activity: Option<ActivityFn>,
}

/// How an agent stage session ended.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AgentOutcome {
    pub ok: bool,
    pub report: String,
    pub result: Option<Map<String, Value>>,
    pub session_id: Option<String>,
    pub turns: u64,
    pub cost: f64,
}

impl AgentOutcome {
    /// A failed outcome with the reason as its report.
    pub fn failure(report: impl Into<String>) -> Self {
        Self { ok: false, report: report.into(), ..Self::default() }
    }
}

/// One plugin script the engine asks to run.
#[derive(Clone)]
pub struct ScriptRequest {
    pub repo: String,
    pub script: String,
    pub args: BTreeMap<String, String>,
    pub env: BTreeMap<String, String>,
    pub signal: Option<StopSignal>,
}

/// How a script ended.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScriptOutcome {
    pub output: String,
    pub exit_code: Option<i32>,
    /// The whole standard output when `output` was clipped for showing.
    pub stdout: Option<String>,
}

/// The engine's hands: scripts as processes, agent stages as sessions, git for branches and diffs.
#[async_trait]
pub trait Executors: Send + Sync {
    /// The plugin's name, which prefixes its agents and skills.
    fn plugin_name(&self) -> String;

    /// Where review worktrees for pull requests may live, besides the project's repos.
    fn temp_dir(&self) -> String;

    /// What each repo of the scope says about itself.
    async fn repos(&self, scope: &[String]) -> AppResult<Vec<RepoInfo>>;

    /// Runs a plugin script; a script that cannot start is an outcome with no exit code.
    async fn script(&self, request: ScriptRequest) -> ScriptOutcome;

    /// Runs one agent stage session.
    async fn agent(&self, request: AgentRequest) -> AgentOutcome;

    /// Switches the repo to the run's branch; `strict` fails when `from` exists neither on origin nor locally.
    async fn ensure_branch(&self, repo: &str, name: &str, from: Option<&str>, strict: bool) -> AppResult<()>;

    /// Fetches origin and fast-forwards the base branch (`None`: origin's default branch); returns what was done.
    async fn sync_base(&self, _repo: &str, _base: Option<&str>) -> AppResult<String> {
        Ok(String::new())
    }

    /// Files changed against the base, committed or not.
    async fn changed_files(&self, repo: &str, base: Option<&str>) -> AppResult<Vec<String>>;

    /// One file's change against the base; empty when git can't say.
    async fn file_diff(&self, repo: &str, base: &str, file: &str) -> AppResult<String>;

    /// Whether a path exists.
    fn exists(&self, path: &str) -> bool;

    /// Writes the run's summary for a repo and returns the file.
    fn write_summary(&self, run_id: &str, repo: &str, text: &str) -> AppResult<String>;

    /// Writes a file of the run and returns its path.
    fn write_file(&self, run_id: &str, name: &str, text: &str) -> AppResult<String>;
}
