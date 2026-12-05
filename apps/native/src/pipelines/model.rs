//! What the screens know about pipelines: per project the team plugin, its runs, script output, repo chips and tracker
//! tasks, and across projects the chat proposals and the questions waiting for an answer. Plain data with no GPUI.

use std::collections::{BTreeMap, HashMap};

use cucicode_agent::events::TimelineEvent;
use cucicode_orchestration::manifest::Manifest;
use cucicode_orchestration::orchestrator::UserQuestion;
use cucicode_orchestration::protocol::{OrchestrationContext, PipelineCatalog, PipelineProposal, RunStatus, RunView, ScriptResult};
use cucicode_orchestration::{RepoState, RepoStatus};
use serde_json::Value;
use tokio::sync::oneshot;

use super::logic::{is_active, BranchPr, TrackerTask};

const PIPELINE_RUN_KIND: &str = "pipeline_run";
const PIPELINE_PROPOSAL_KIND: &str = "pipeline_proposal";
const TOOL_SUMMARY_CHARS: usize = 160;

/// The team plugin of a project as the screens show it: what it declares, the repos it works in and the context its runs get.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginOverview {
    pub plugin_name: String,
    pub plugin_version: Option<String>,
    pub plugin_path: String,
    pub mode: String,
    pub manifest: Manifest,
    pub repos: Vec<RepoState>,
    pub missing_keys: Vec<String>,
    pub catalog: PipelineCatalog,
    pub context: OrchestrationContext,
}

/// What a script that is read, not run for its effect, answered and when.
#[derive(Debug, Clone, PartialEq)]
pub struct Loaded<T> {
    pub items: T,
    pub error: Option<String>,
    pub loading: bool,
    pub at: Option<i64>,
}

impl<T> Loaded<T> {
    /// Nothing read yet.
    pub fn idle(items: T) -> Self {
        Self { items, error: None, loading: false, at: None }
    }
}

/// What a plugin script command printed, with the command's name.
#[derive(Debug, Clone, PartialEq)]
pub struct ScriptOutput {
    pub command_label: String,
    pub result: ScriptResult,
}

/// Everything known about one project's pipelines.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectPipelines {
    pub overview: Option<PluginOverview>,
    pub loaded: bool,
    pub runs: BTreeMap<String, RunView>,
    pub output: Option<ScriptOutput>,
    pub busy: Option<String>,
    pub repo_status: Vec<RepoStatus>,
    pub prs: Loaded<HashMap<String, Option<BranchPr>>>,
    pub tasks: Loaded<Vec<TrackerTask>>,
}

impl Default for ProjectPipelines {
    fn default() -> Self {
        Self { overview: None, loaded: false, runs: BTreeMap::new(), output: None, busy: None, repo_status: Vec::new(), prs: Loaded::idle(HashMap::new()), tasks: Loaded::idle(Vec::new()) }
    }
}

/// How a pipeline a chat proposed stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProposalOutcome {
    Pending,
    Started,
    Declined,
}

/// A pipeline a chat's agent proposed through `run_pipeline`.
#[derive(Debug, Clone, PartialEq)]
pub struct ProposalState {
    pub chat_id: String,
    pub proposal: PipelineProposal,
    pub outcome: ProposalOutcome,
}

/// A permission request of a pipeline stage that waits for the user.
#[derive(Debug)]
pub struct PermissionPrompt {
    pub id: String,
    pub chat_id: String,
    pub label: String,
    pub owner: String,
    pub tool_name: String,
    pub summary: String,
    pub description: Option<String>,
    pub input: Value,
    pub reply: Option<oneshot::Sender<Result<Value, String>>>,
}

/// A question the pipeline tools ask in a chat, such as "Resume this run?".
#[derive(Debug)]
pub struct AskPrompt {
    pub id: String,
    pub chat_id: String,
    pub question: UserQuestion,
    pub reply: Option<oneshot::Sender<bool>>,
}

/// What the orchestrator and the stages tell the screens.
#[derive(Debug)]
pub enum PipelineMessage {
    Run(Box<RunView>),
    Proposal { chat_id: String, proposal: PipelineProposal, outcome: ProposalOutcome },
    Notice { chat_id: String, event: Box<TimelineEvent> },
    Permission(PermissionPrompt),
    Ask(AskPrompt),
    CancelPermissions { owner: String },
}

fn outcome_of(text: &str) -> ProposalOutcome {
    match text {
        "started" => ProposalOutcome::Started,
        "declined" => ProposalOutcome::Declined,
        _ => ProposalOutcome::Pending,
    }
}

/// Reads one event the orchestrator emitted for a chat: a run's new view, a proposal's new state, or a plain timeline event.
pub fn parse_event(chat_id: &str, event: &Value) -> Option<PipelineMessage> {
    match event.get("kind").and_then(Value::as_str)? {
        PIPELINE_RUN_KIND => serde_json::from_value(event.get("run")?.clone()).ok().map(|run: RunView| PipelineMessage::Run(Box::new(run))),
        PIPELINE_PROPOSAL_KIND => {
            let proposal = serde_json::from_value(event.get("proposal")?.clone()).ok()?;
            let outcome = outcome_of(event.get("outcome").and_then(Value::as_str).unwrap_or_default());
            Some(PipelineMessage::Proposal { chat_id: chat_id.to_owned(), proposal, outcome })
        }
        _ => serde_json::from_value(event.clone()).ok().map(|parsed: TimelineEvent| PipelineMessage::Notice { chat_id: chat_id.to_owned(), event: Box::new(parsed) }),
    }
}

/// A one-line description of a tool call, for a permission card.
pub fn tool_summary(tool_name: &str, input: &Value) -> String {
    let detail =
        ["command", "file_path", "path", "pattern", "url", "description"].iter().find_map(|key| input.get(*key).and_then(Value::as_str)).map(str::to_owned).unwrap_or_else(|| input.to_string());
    let shown: String = detail.chars().take(TOOL_SUMMARY_CHARS).collect();
    format!("{tool_name}: {shown}")
}

/// What changed when a run's new view arrived.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunChange {
    pub is_new: bool,
    pub ended: bool,
}

/// The pipeline data of every project, the proposals of every chat and the questions waiting for the user.
#[derive(Debug, Default)]
pub struct PipelineState {
    pub projects: BTreeMap<String, ProjectPipelines>,
    pub proposals: BTreeMap<String, ProposalState>,
    pub permissions: Vec<PermissionPrompt>,
    pub asks: Vec<AskPrompt>,
}

impl PipelineState {
    /// A project's data, empty before anything was loaded.
    pub fn project(&self, project_id: &str) -> Option<&ProjectPipelines> {
        self.projects.get(project_id)
    }

    /// A project's data for changing; created empty when new.
    pub fn project_mut(&mut self, project_id: &str) -> &mut ProjectPipelines {
        self.projects.entry(project_id.to_owned()).or_default()
    }

    /// Records a run's new view and tells whether the run is new or has just ended.
    pub fn put_run(&mut self, project_id: &str, run: RunView) -> RunChange {
        let project = self.project_mut(project_id);
        let before = project.runs.get(&run.id).map(is_active);
        let ended = before == Some(true) && !is_active(&run);
        let is_new = before.is_none();
        project.runs.insert(run.id.clone(), run);
        RunChange { is_new, ended }
    }

    /// Records the view a request answered with, unless the event stream has already brought a newer one.
    pub fn put_run_reply(&mut self, project_id: &str, run: RunView) -> RunChange {
        let newer = self.project(project_id).and_then(|project| project.runs.get(&run.id)).is_none_or(|known| run.updated_at > known.updated_at);
        if newer {
            return self.put_run(project_id, run);
        }
        RunChange { is_new: false, ended: false }
    }

    /// Forgets a run that has ended.
    pub fn remove_run(&mut self, project_id: &str, run_id: &str) {
        self.project_mut(project_id).runs.remove(run_id);
    }

    /// Records a proposal's new state.
    pub fn put_proposal(&mut self, chat_id: &str, proposal: PipelineProposal, outcome: ProposalOutcome) {
        self.proposals.insert(proposal.proposal_id.clone(), ProposalState { chat_id: chat_id.to_owned(), proposal, outcome });
    }

    /// The proposals of a chat that wait for the user.
    pub fn open_proposals(&self, chat_id: &str) -> Vec<&ProposalState> {
        self.proposals.values().filter(|entry| entry.chat_id == chat_id && entry.outcome == ProposalOutcome::Pending).collect()
    }

    /// Takes the open permission request `id` out, to answer it.
    pub fn take_permission(&mut self, id: &str) -> Option<PermissionPrompt> {
        let at = self.permissions.iter().position(|prompt| prompt.id == id)?;
        Some(self.permissions.remove(at))
    }

    /// Takes the open question `id` out, to answer it.
    pub fn take_ask(&mut self, id: &str) -> Option<AskPrompt> {
        let at = self.asks.iter().position(|prompt| prompt.id == id)?;
        Some(self.asks.remove(at))
    }

    /// Drops the open permission requests of an owner, whose run ended; their stages read that as a refusal.
    pub fn cancel_permissions(&mut self, owner: &str) {
        self.permissions.retain(|prompt| prompt.owner != owner);
    }

    /// The runs of a project that wait for the user.
    pub fn waiting_runs(&self, project_id: &str) -> Vec<&RunView> {
        self.project(project_id).map(|project| project.runs.values().filter(|run| run.status == RunStatus::Waiting).collect()).unwrap_or_default()
    }

    /// How many runs of a project are running or waiting.
    pub fn active_count(&self, project_id: &str) -> usize {
        self.project(project_id).map(|project| project.runs.values().filter(|run| is_active(run)).count()).unwrap_or(0)
    }
}
