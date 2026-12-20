//! What the engine keeps of a run, in the JSON shape the run store files have always had.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use cucicode_core::settings::cucicode::ModelPick;

use crate::definition::PipelineDef;
use crate::ordered::OrderedMap;
use crate::protocol::{RunStatus, RunWaiting, StageItem, StageStatus};

/// One stage of a run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StageState {
    pub status: StageStatus,
    pub report: String,
    pub result: Option<Map<String, Value>>,
    pub note: Option<String>,
    pub items: Vec<StageItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answers: Option<OrderedMap<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turns: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
    /// Each component's agent session in this stage, so a fix round or a retry can continue it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sessions: Option<BTreeMap<String, String>>,
}

impl StageState {
    /// A stage that has not started.
    pub fn blank() -> Self {
        Self {
            status: StageStatus::Pending,
            report: String::new(),
            result: None,
            note: None,
            items: Vec::new(),
            approved: None,
            confirmed: None,
            answers: None,
            ms: None,
            turns: None,
            cost: None,
            sessions: None,
        }
    }
}

/// The branch a run works on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BranchState {
    pub name: String,
    pub hotfix: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

/// A run: saved after every change, so it survives a restart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunState {
    pub id: String,
    pub pipeline: String,
    pub title: String,
    pub project_path: String,
    pub chat_id: String,
    pub inputs: Map<String, Value>,
    pub scope: Vec<String>,
    pub mode: String,
    pub status: RunStatus,
    pub index: usize,
    pub stages: HashMap<String, StageState>,
    pub branch: Option<BranchState>,
    pub branched: Vec<String>,
    /// The pipeline as it was when the run started or resumed; missing on runs saved before it was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub def: Option<PipelineDef>,
    pub waiting: Option<RunWaiting>,
    pub error: Option<String>,
    /// Instructions from the chat for the next agent stage or fix round; cleared once used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
    /// The provider and model every agent stage of the run uses; `None`: each stage's own, on the project's chat provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelPick>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// What `pipeline.start` asks of the engine.
#[derive(Debug, Clone, PartialEq)]
pub struct StartRequest {
    pub pipeline: String,
    pub project_path: String,
    pub chat_id: String,
    pub inputs: Map<String, Value>,
    pub scope: Vec<String>,
    pub mode: String,
}
