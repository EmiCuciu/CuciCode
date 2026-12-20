//! Every pipeline of the Tauri app, run by the orchestrator of `crates/orchestration`, so a run's stages can use Claude
//! Code or OpenCode, whichever model the pipeline is set to, whatever the project's chats use. Its permission prompts
//! and questions are shown in the chat as permission cards. Chats of the Rust engine get its pipeline tools in-process;
//! chats of the Node sidecar reach the same tools through a loopback HTTP MCP endpoint.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use cucicode_agent::events::{EventBase, EventCategory, TimelineEvent};
use cucicode_agent::session::Launcher;
use cucicode_agent::stage::{BoxFuture, PermissionHandler};
use cucicode_agent::tools::ChatToolServer;
use cucicode_agent::tools::ToolProvider;
use cucicode_core::error::{AppError, AppResult};
use cucicode_orchestration::definition::catalog;
use cucicode_orchestration::orchestrator::{AskUserFn, Orchestrator, OrchestratorDeps, UserQuestion, METHODS, PROPOSAL_METHOD};
use cucicode_orchestration::pipeline_tools::{ChatContexts, PipelineTools};
use cucicode_orchestration::protocol::OrchestrationContext;
use cucicode_orchestration::real_executors::PermissionFactory;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};
use tokio::sync::oneshot;

use crate::sidecar::SIDECAR_EVENT;

const PIPELINE_PREFIX: &str = "pipeline.";
const CHAT_ID: &str = "chatId";
const CWD: &str = "cwd";
const LEAN: &str = "lean";
const ORCHESTRATION: &str = "orchestration";
const REQUEST_ID: &str = "requestId";
const BEHAVIOR: &str = "behavior";
const ALLOW: &str = "allow";
const ALLOWED: &str = "allowed";
const DENIED: &str = "denied";
const CANCELLED: &str = "cancelled";
const DENIED_BY_USER: &str = "Denied by the user";
const WITHDRAWN: &str = "The request was withdrawn before the user answered.";
const REQUEST_PREFIX: &str = "pipeline-prompt";

struct Prompt {
    chat_id: String,
    owner: Option<String>,
    reply: oneshot::Sender<bool>,
}

/// The permission cards the pipelines opened and nobody answered yet, keyed by the id the UI answers with.
#[derive(Default)]
struct Prompts {
    open: Mutex<HashMap<String, Prompt>>,
    next: AtomicU64,
}

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn now_ms() -> Option<f64> {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().map(|elapsed| elapsed.as_millis() as f64)
}

fn base(id: String) -> EventBase {
    EventBase { id, ts: now_ms(), category: EventCategory::Permission, parent_tool_use_id: None }
}

fn emit_event(app: &AppHandle, chat_id: &str, event: Value) {
    if let Err(error) = app.emit(SIDECAR_EVENT, json!({ "chatId": chat_id, "event": event })) {
        log::warn!("failed to forward a pipeline event: {error}");
    }
}

fn emit_timeline(app: &AppHandle, chat_id: &str, event: TimelineEvent) {
    match serde_json::to_value(event) {
        Ok(value) => emit_event(app, chat_id, value),
        Err(error) => log::warn!("failed to write a pipeline event: {error}"),
    }
}

impl Prompts {
    fn ask(&self, app: &AppHandle, chat_id: &str, owner: Option<&str>, tool_name: &str, input: Value, title: Option<String>, description: Option<String>) -> oneshot::Receiver<bool> {
        let (reply, answer) = oneshot::channel();
        let request_id = format!("{REQUEST_PREFIX}-{}-{}", now_ms().unwrap_or_default(), self.next.fetch_add(1, Ordering::SeqCst));
        locked(&self.open).insert(request_id.clone(), Prompt { chat_id: chat_id.to_owned(), owner: owner.map(str::to_owned), reply });
        emit_timeline(app, chat_id, TimelineEvent::PermissionRequest { base: base(request_id.clone()), request_id, tool_name: tool_name.to_owned(), input, title, description, can_remember: false });
        answer
    }

    fn has(&self, request_id: &str) -> bool {
        locked(&self.open).contains_key(request_id)
    }

    fn answer(&self, app: &AppHandle, request_id: &str, allow: bool) -> bool {
        let Some(prompt) = locked(&self.open).remove(request_id) else {
            return false;
        };
        emit_timeline(app, &prompt.chat_id, resolved(request_id, if allow { ALLOWED } else { DENIED }));
        let _ = prompt.reply.send(allow);
        true
    }

    fn cancel(&self, app: &AppHandle, matches: impl Fn(&Prompt) -> bool) {
        let cancelled: Vec<(String, Prompt)> = {
            let mut open = locked(&self.open);
            let ids: Vec<String> = open.iter().filter(|(_, prompt)| matches(prompt)).map(|(id, _)| id.clone()).collect();
            ids.into_iter().filter_map(|id| open.remove(&id).map(|prompt| (id, prompt))).collect()
        };
        for (request_id, prompt) in cancelled {
            emit_timeline(app, &prompt.chat_id, resolved(&request_id, CANCELLED));
        }
    }
}

fn resolved(request_id: &str, outcome: &str) -> TimelineEvent {
    TimelineEvent::PermissionResolved { base: base(format!("{request_id}:resolved")), request_id: request_id.to_owned(), outcome: outcome.to_owned() }
}

fn stage_permissions(app: AppHandle, prompts: Arc<Prompts>) -> PermissionFactory {
    Arc::new(move |chat_id: &str, label: &str, owner: &str| -> PermissionHandler {
        let (app, prompts, chat_id, label, owner) = (app.clone(), Arc::clone(&prompts), chat_id.to_owned(), label.to_owned(), owner.to_owned());
        Arc::new(move |request: Value| -> BoxFuture<Result<Value, String>> {
            let tool_name = request.get("tool_name").and_then(Value::as_str).unwrap_or_default().to_owned();
            let input = request.get("input").cloned().unwrap_or_else(|| json!({}));
            let description = request.get("description").or_else(|| request.get("decision_reason")).and_then(Value::as_str).map(str::to_owned);
            let answer = prompts.ask(&app, &chat_id, Some(&owner), &tool_name, input.clone(), Some(format!("{label}: {tool_name}")), description);
            Box::pin(async move {
                match answer.await {
                    Ok(true) => Ok(input),
                    Ok(false) => Err(DENIED_BY_USER.to_owned()),
                    Err(_) => Err(WITHDRAWN.to_owned()),
                }
            })
        })
    })
}

fn user_questions(app: AppHandle, prompts: Arc<Prompts>) -> AskUserFn {
    Arc::new(move |chat_id: &str, question: UserQuestion, signal| -> BoxFuture<bool> {
        let answer = prompts.ask(&app, chat_id, None, &question.tool_name, question.input, Some(question.title), question.description);
        Box::pin(async move {
            tokio::select! {
                decided = answer => decided.unwrap_or(false),
                () = signal.stopped() => false,
            }
        })
    })
}

/// The Rust pipeline engine of the Tauri app, for every project.
pub struct RustPipelines {
    app: AppHandle,
    orchestrator: Arc<Orchestrator>,
    contexts: Arc<ChatContexts>,
    prompts: Arc<Prompts>,
}

impl RustPipelines {
    /// An orchestrator over CuciCode's runs folder whose Claude Code stages, if any, start with `launcher`.
    pub fn new(app: AppHandle, launcher: Launcher) -> AppResult<Self> {
        let prompts = Arc::new(Prompts::default());
        let contexts = ChatContexts::new();
        let emit_app = app.clone();
        let cancel_app = app.clone();
        let cancel_prompts = Arc::clone(&prompts);
        let deps = OrchestratorDeps {
            emit: Arc::new(move |chat_id, event| emit_event(&emit_app, chat_id, event)),
            permissions: stage_permissions(app.clone(), Arc::clone(&prompts)),
            cancel_approvals: Arc::new(move |owner| cancel_prompts.cancel(&cancel_app, |prompt| prompt.owner.as_deref() == Some(owner))),
            add_chat_context: contexts.adder(),
            ask_user: user_questions(app.clone(), Arc::clone(&prompts)),
            log: Arc::new(|line| log::debug!("pipelines: {line}")),
            launcher,
            root: None,
            executors: None,
        };
        Ok(Self { app, orchestrator: Arc::new(Orchestrator::new(deps)?), contexts, prompts })
    }

    /// The pipeline tools the Rust engine's chats get, Claude Code and OpenCode alike.
    pub fn tool_provider(&self) -> ToolProvider {
        PipelineTools::provider(Arc::clone(&self.orchestrator), Arc::clone(&self.contexts))
    }

    /// The pipeline tools of a chat the Node sidecar opens with `params` (`chat.open`); `None` for a lean chat or a
    /// plugin without pipelines.
    pub fn node_tools(&self, params: &Value) -> Option<Arc<dyn ChatToolServer>> {
        if params.get(LEAN) == Some(&Value::Bool(true)) {
            return None;
        }
        let chat_id = params.get(CHAT_ID).and_then(Value::as_str)?;
        let cwd = params.get(CWD).and_then(Value::as_str)?;
        let context: OrchestrationContext = serde_json::from_value(params.get(ORCHESTRATION).filter(|value| !value.is_null())?.clone()).ok()?;
        if catalog(&context).pipelines.is_empty() {
            return None;
        }
        Some(Arc::new(PipelineTools::new(Arc::clone(&self.orchestrator), Arc::clone(&self.contexts), chat_id, cwd, context)))
    }

    /// Whether this engine answers a request: every `pipeline.*` method, for every project.
    pub fn takes(method: &str) -> bool {
        (METHODS.contains(&method) && method.starts_with(PIPELINE_PREFIX)) || method == PROPOSAL_METHOD
    }

    /// Answers a `pipeline.*` request with the plugin context already in its parameters.
    pub async fn request(&self, method: &str, params: Value) -> AppResult<Value> {
        self.orchestrator.handle(method, params).await
    }

    /// Answers a permission card a pipeline opened; `None` when the card is not one of them.
    pub fn respond(&self, params: &Value) -> Option<AppResult<Value>> {
        let request_id = params.get(REQUEST_ID).and_then(Value::as_str)?;
        if !self.prompts.has(request_id) {
            return None;
        }
        let allow = params.get(BEHAVIOR).and_then(Value::as_str) == Some(ALLOW);
        Some(if self.prompts.answer(&self.app, request_id, allow) { Ok(Value::Null) } else { Err(AppError::Invalid(format!("no pending permission request {request_id}"))) })
    }

    /// Declines the open proposals and cards of a chat that closes.
    pub fn close_chat(&self, chat_id: &str) {
        self.orchestrator.cancel_chat(chat_id);
        self.prompts.cancel(&self.app, |prompt| prompt.chat_id == chat_id && prompt.owner.is_none());
    }
}
