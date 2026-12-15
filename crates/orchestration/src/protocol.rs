//! The pipeline engine's wire types: the same JSON the sidecar's `@cucicode/protocol` schemas describe.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::ordered::OrderedMap;

/// A plugin script and the ARG_* values it gets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScriptRef {
    pub script: String,
    pub args: BTreeMap<String, String>,
}

/// How a pipeline input is entered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InputType {
    Line,
    Text,
    Component,
    Toggle,
    Pick,
}

/// A field a pipeline asks for when it starts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PipelineInput {
    pub name: String,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: InputType,
    pub placeholder: String,
    pub required: bool,
    pub default: Value,
    pub pick: Option<ScriptRef>,
}

/// A pipeline as the start dialog and the chat's run_pipeline tool see it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PipelineSummary {
    pub name: String,
    pub title: String,
    pub description: String,
    pub inputs: Vec<PipelineInput>,
    pub stages: Vec<String>,
}

/// The pipelines a plugin lists and the files that could not be read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PipelineCatalog {
    pub pipelines: Vec<PipelineSummary>,
    pub problems: Vec<String>,
}

/// Where a stage or an item stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StageStatus {
    Pending,
    Running,
    Done,
    Skipped,
    Failed,
    Waiting,
}

impl StageStatus {
    /// The status as its JSON names it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Done => "done",
            Self::Skipped => "skipped",
            Self::Failed => "failed",
            Self::Waiting => "waiting",
        }
    }
}

/// One line of a unified diff, with its number in the old and the new file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiffLine {
    pub kind: String,
    pub old: Option<i64>,
    pub new: Option<i64>,
    pub text: String,
}

/// The hunk around a comment's line; `in_diff` false: the line is not part of the change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffExcerpt {
    pub lines: Vec<DiffLine>,
    pub focus: i64,
    pub in_diff: bool,
}

/// A comment as its card shows it before it is sent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewDraft {
    pub id: String,
    pub repo_name: String,
    pub pr: Option<String>,
    pub file: String,
    pub line: i64,
    pub text: String,
    pub blocking: bool,
    pub reviewer: String,
    pub excerpt: Option<DiffExcerpt>,
}

/// What the posting script reported for one comment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PostedComment {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub duplicate: Option<String>,
}

/// A comment sent for posting and what became of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PostedEntry {
    pub draft: ReviewDraft,
    pub result: Option<PostedComment>,
}

/// A field an ask stage shows, with its prefilled value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AskFieldView {
    pub name: String,
    pub label: String,
    pub required: bool,
    pub value: String,
}

/// What a run is waiting for from the user.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum RunWaiting {
    Gate {
        stage_id: String,
        report: String,
    },
    Ask {
        stage_id: String,
        title: String,
        fields: Vec<AskFieldView>,
    },
    Confirm {
        stage_id: String,
        text: String,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        report: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        skippable: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        again: Option<String>,
    },
    Edit {
        stage_id: String,
        text: String,
        comments: Vec<ReviewDraft>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        report: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        skippable: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        purpose: Option<String>,
    },
    Failed {
        stage_id: String,
        text: String,
    },
}

impl RunWaiting {
    /// The stage the run waits on.
    pub fn stage_id(&self) -> &str {
        match self {
            Self::Gate { stage_id, .. } | Self::Ask { stage_id, .. } | Self::Confirm { stage_id, .. } | Self::Edit { stage_id, .. } | Self::Failed { stage_id, .. } => stage_id,
        }
    }

    /// The answer kind that satisfies it, as `RunAnswer` names it.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Gate { .. } => "gate",
            Self::Ask { .. } => "ask",
            Self::Confirm { .. } => "confirm",
            Self::Edit { .. } => "edit",
            Self::Failed { .. } => "failed",
        }
    }
}

/// How a run as a whole stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunStatus {
    Running,
    Waiting,
    Done,
    Failed,
    Stopped,
}

impl RunStatus {
    /// The status as its JSON names it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Waiting => "waiting",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
        }
    }

    /// Whether the run has ended for good.
    pub fn is_ended(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Stopped)
    }
}

/// One item of a stage: a component, a repo or a review target.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StageItem {
    pub key: String,
    pub status: StageStatus,
}

/// One stage of a run as the run card shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StageView {
    pub id: String,
    pub status: StageStatus,
    pub note: Option<String>,
    pub report: String,
    pub items: Vec<StageItem>,
    pub quiet: bool,
    pub ms: u64,
    pub turns: u64,
    pub cost: f64,
    pub activity: Option<String>,
    pub steps: u64,
}

/// A run as the UI shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunView {
    pub id: String,
    pub pipeline: String,
    pub title: String,
    pub project_path: String,
    pub chat_id: String,
    pub scope: Vec<String>,
    pub repos: Vec<String>,
    pub chat_title: String,
    pub ended_at: Option<i64>,
    pub inputs: Map<String, Value>,
    pub status: RunStatus,
    pub stages: Vec<StageView>,
    pub waiting: Option<RunWaiting>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub posted: Option<Vec<PostedEntry>>,
    pub branch: Option<String>,
    pub target: Option<String>,
    pub error: Option<String>,
    pub steer: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A comment the user kept, with its edits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommentEdit {
    pub id: String,
    pub text: String,
    pub blocking: bool,
}

/// What a failed stage's card can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FailedAction {
    Retry,
    Skip,
    Stop,
}

/// The user's answer to what a run waits for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum RunAnswer {
    Gate { approve: bool },
    Ask { values: OrderedMap<String> },
    Confirm { yes: bool },
    Edit { comments: Option<Vec<CommentEdit>> },
    Failed { action: FailedAction },
}

impl RunAnswer {
    /// The kind of waiting this answers.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Gate { .. } => "gate",
            Self::Ask { .. } => "ask",
            Self::Confirm { .. } => "confirm",
            Self::Edit { .. } => "edit",
            Self::Failed { .. } => "failed",
        }
    }
}

/// A pipeline the chat agent proposed through run_pipeline; starting it always waits for the user.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PipelineProposal {
    pub proposal_id: String,
    pub pipeline: String,
    pub inputs: Map<String, Value>,
    pub repo: Option<String>,
}

/// What a plugin script printed and how it ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptResult {
    pub output: String,
    pub exit_code: Option<i32>,
    pub stdout: String,
}

/// What a script that answers with one JSON object returned.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonScriptResult {
    pub data: Option<Map<String, Value>>,
    pub error: Option<String>,
}

/// One pipeline file the plugin names, as parsed YAML or the reason it could not be read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PipelineFile {
    pub file: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub definition: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub error: Option<String>,
}

/// What the core adds to a pipeline request for a project that uses an orchestration plugin.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OrchestrationContext {
    pub plugin_name: String,
    pub plugin_path: String,
    pub load_explicitly: bool,
    pub env: BTreeMap<String, String>,
    pub context: String,
    pub repos: Vec<String>,
    pub mode: String,
    pub pipelines: Vec<PipelineFile>,
}
