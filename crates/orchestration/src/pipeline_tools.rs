//! The chat's pipeline tools (`run_pipeline`, `pipeline_status`, `resume_pipeline`) served in-process to the Rust chat
//! engine over the [`Orchestrator`], and the pipeline context that reaches the model with a chat's next message.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::{json, Map, Value};

use cucicode_agent::stage::BoxFuture;
use cucicode_agent::stop::StopSignal;
use cucicode_agent::tools::{ChatToolServer, ToolOutput, ToolProvider, ToolSpec};

use crate::definition::catalog;
use crate::orchestrator::{ChatContextFn, Orchestrator};
use crate::pipeline_tool::{pipeline_tool_description, PIPELINE_SERVER, PIPELINE_STATUS_DESCRIPTION, RESUME_PIPELINE_DESCRIPTION};
use crate::protocol::{OrchestrationContext, PipelineSummary};

const RUN_PIPELINE: &str = "run_pipeline";
const PIPELINE_STATUS: &str = "pipeline_status";
const RESUME_PIPELINE: &str = "resume_pipeline";
const SERVER_VERSION: &str = "1.0.0";
const CONTEXT_SEPARATOR: &str = "\n\n";
const RUN_BRIEF_INTRO: &str = "(This chat belongs to a pipeline run. Its current state and the reports of its finished stages follow; use them to answer about the run. When an answer depends on what the ticket asks for, read the ticket named in the run's inputs from the project's tracker first, with the tools you have for it, instead of relying on the reports alone.)";

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What pipelines tell a chat's model, kept until the user's next message: "(A pipeline ran beside this chat.) ...".
#[derive(Default)]
pub struct ChatContexts {
    pending: Mutex<HashMap<String, Vec<String>>>,
}

impl ChatContexts {
    /// An empty store, shared by the orchestrator that fills it and the tools that hand it out.
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Keeps `text` for the chat's next message.
    pub fn add(&self, chat_id: &str, text: &str) {
        locked(&self.pending).entry(chat_id.to_owned()).or_default().push(text.to_owned());
    }

    /// Everything waiting for the chat, once.
    pub fn take(&self, chat_id: &str) -> Option<String> {
        locked(&self.pending).remove(chat_id).map(|texts| texts.join(CONTEXT_SEPARATOR))
    }

    /// The function the orchestrator calls when a run ends, for its `add_chat_context`.
    pub fn adder(self: &Arc<Self>) -> ChatContextFn {
        let contexts = Arc::clone(self);
        Arc::new(move |chat_id, text| contexts.add(chat_id, text))
    }
}

struct Inner {
    orchestrator: Arc<Orchestrator>,
    contexts: Arc<ChatContexts>,
    chat_id: String,
    project_path: String,
    context: OrchestrationContext,
    pipelines: Vec<PipelineSummary>,
    briefed: Mutex<Option<String>>,
}

/// The pipeline tools of one chat.
pub struct PipelineTools {
    inner: Arc<Inner>,
}

fn text_of(input: &Value, key: &str) -> Option<String> {
    input.get(key).and_then(Value::as_str).map(str::to_owned).filter(|text| !text.is_empty())
}

fn run_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "name": { "type": "string", "description": "The pipeline name" },
            "inputs": { "type": "object", "additionalProperties": { "anyOf": [{ "type": "string" }, { "type": "boolean" }] }, "description": "The pipeline's inputs by name" },
            "repo": { "type": "string", "description": "Only for onboarding: the absolute path of the one repo to onboard" }
        },
        "required": ["name", "inputs"],
        "additionalProperties": false
    })
}

fn status_schema() -> Value {
    json!({
        "type": "object",
        "properties": { "run": { "type": "string", "description": "A run id; omitted: this chat's latest run" } },
        "additionalProperties": false
    })
}

fn resume_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "instructions": { "type": "string", "description": "What the user wants done differently, for the next agent" },
            "run": { "type": "string", "description": "A run id; omitted: this chat's latest run that can go on" }
        },
        "additionalProperties": false
    })
}

impl PipelineTools {
    /// The tools of a chat in `project_path`, for a plugin context that declares pipelines.
    pub fn new(orchestrator: Arc<Orchestrator>, contexts: Arc<ChatContexts>, chat_id: &str, project_path: &str, context: OrchestrationContext) -> Self {
        let pipelines = catalog(&context).pipelines;
        Self { inner: Arc::new(Inner { orchestrator, contexts, chat_id: chat_id.to_owned(), project_path: project_path.to_owned(), context, pipelines, briefed: Mutex::default() }) }
    }

    /// Offers the pipeline tools to every chat that opens with an orchestration context declaring pipelines, except lean chats.
    pub fn provider(orchestrator: Arc<Orchestrator>, contexts: Arc<ChatContexts>) -> ToolProvider {
        Arc::new(move |open, raw| {
            if open.lean {
                return None;
            }
            let context: OrchestrationContext = serde_json::from_value(raw.get("orchestration").filter(|value| !value.is_null())?.clone()).ok()?;
            let tools = Self::new(Arc::clone(&orchestrator), Arc::clone(&contexts), &open.chat_id, &open.cwd.to_string_lossy(), context);
            if tools.inner.pipelines.is_empty() {
                return None;
            }
            Some(Arc::new(tools) as Arc<dyn ChatToolServer>)
        })
    }
}

impl Inner {
    fn fresh_brief(&self) -> Option<String> {
        let brief = self.orchestrator.chat_brief(&self.chat_id, &self.project_path, &self.context)?;
        let mut last = locked(&self.briefed);
        if last.as_deref() == Some(brief.as_str()) {
            return None;
        }
        *last = Some(brief.clone());
        Some(format!("{RUN_BRIEF_INTRO}\n{brief}"))
    }

    async fn run_pipeline(&self, input: &Value) -> ToolOutput {
        let Some(name) = text_of(input, "name") else {
            return ToolOutput::error("Not started: name is required");
        };
        let inputs: Map<String, Value> = match input.get("inputs") {
            Some(Value::Object(fields)) if fields.values().all(|value| value.is_string() || value.is_boolean()) => fields.clone(),
            _ => return ToolOutput::error("Not started: inputs must map each input name to text or true/false"),
        };
        match self.orchestrator.propose(&self.chat_id, &self.project_path, &self.context, &name, inputs, text_of(input, "repo")) {
            Ok(proposed) => ToolOutput::text(proposed.answer().await),
            Err(error) => ToolOutput::error(format!("Not started: {error}")),
        }
    }

    fn pipeline_status(&self, input: &Value) -> ToolOutput {
        match self.orchestrator.chat_status(&self.chat_id, &self.project_path, &self.context, text_of(input, "run").as_deref()) {
            Ok(text) => ToolOutput::text(text),
            Err(error) => ToolOutput::error(error.to_string()),
        }
    }

    async fn resume_pipeline(&self, input: &Value, stop: StopSignal) -> ToolOutput {
        let instructions = text_of(input, "instructions").unwrap_or_default();
        match self.orchestrator.chat_resume(&self.chat_id, &self.project_path, &self.context, &instructions, text_of(input, "run").as_deref(), stop).await {
            Ok(text) => ToolOutput::text(text),
            Err(error) => ToolOutput::error(format!("Not resumed: {error}")),
        }
    }
}

impl ChatToolServer for PipelineTools {
    fn name(&self) -> String {
        PIPELINE_SERVER.to_owned()
    }

    fn version(&self) -> String {
        SERVER_VERSION.to_owned()
    }

    fn tools(&self) -> Vec<ToolSpec> {
        vec![
            ToolSpec { name: RUN_PIPELINE.to_owned(), description: pipeline_tool_description(&self.inner.pipelines), input_schema: run_schema() },
            ToolSpec { name: PIPELINE_STATUS.to_owned(), description: PIPELINE_STATUS_DESCRIPTION.to_owned(), input_schema: status_schema() },
            ToolSpec { name: RESUME_PIPELINE.to_owned(), description: RESUME_PIPELINE_DESCRIPTION.to_owned(), input_schema: resume_schema() },
        ]
    }

    fn call(&self, tool: &str, input: Value, stop: StopSignal) -> BoxFuture<ToolOutput> {
        let this = Arc::clone(&self.inner);
        let tool = tool.to_owned();
        Box::pin(async move {
            match tool.as_str() {
                RUN_PIPELINE => this.run_pipeline(&input).await,
                PIPELINE_STATUS => this.pipeline_status(&input),
                RESUME_PIPELINE => this.resume_pipeline(&input, stop).await,
                other => ToolOutput::error(format!("unknown tool {other}")),
            }
        })
    }

    fn take_context(&self) -> Option<String> {
        let parts: Vec<String> = self.inner.contexts.take(&self.inner.chat_id).into_iter().chain(self.inner.fresh_brief()).collect();
        (!parts.is_empty()).then(|| parts.join(CONTEXT_SEPARATOR))
    }
}
