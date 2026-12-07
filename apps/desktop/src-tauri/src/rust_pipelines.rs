//! Pipelines of projects whose chats use OpenCode, run by the orchestrator of `crates/orchestration` so their agent
//! stages run in OpenCode instead of the Node sidecar's Claude Code sessions. Its permission prompts and questions are
//! shown in the chat as permission cards, and OpenCode chats get its pipeline tools.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use cucicode_agent::events::{EventBase, EventCategory, TimelineEvent};
use cucicode_agent::opencode::wants_opencode;
use cucicode_agent::session::Launcher;
use cucicode_agent::stage::{BoxFuture, PermissionHandler};
use cucicode_agent::tools::ToolProvider;
use cucicode_core::error::{AppError, AppResult};
use cucicode_core::settings::cucicode::read_chat_provider;
use cucicode_orchestration::orchestrator::{AskUserFn, Orchestrator, OrchestratorDeps, UserQuestion, METHODS, PROPOSAL_METHOD};
use cucicode_orchestration::pipeline_tools::{ChatContexts, PipelineTools};
use cucicode_orchestration::real_executors::PermissionFactory;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};
use tokio::sync::oneshot;

use crate::sidecar::SIDECAR_EVENT;

const PIPELINE_PREFIX: &str = "pipeline.";
const PROJECT_PATH: &str = "projectPath";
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

/// The Rust pipeline engine of the Tauri app, for projects whose chats use OpenCode.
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

    /// The pipeline tools OpenCode chats get; Claude Code chats keep the sidecar's.
    pub fn tool_provider(&self) -> ToolProvider {
        let tools = PipelineTools::provider(Arc::clone(&self.orchestrator), Arc::clone(&self.contexts));
        Arc::new(move |open, raw| if wants_opencode(open.provider.as_deref()) { tools(open, raw) } else { None })
    }

    /// Whether this engine answers a `pipeline.*` request: its project's chats use OpenCode.
    pub fn takes(method: &str, params: &Value) -> bool {
        let pipeline_method = (METHODS.contains(&method) && method.starts_with(PIPELINE_PREFIX)) || method == PROPOSAL_METHOD;
        pipeline_method && params.get(PROJECT_PATH).and_then(Value::as_str).is_some_and(|project| uses_opencode(Path::new(project)))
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

/// Whether the project's chats use OpenCode, as its personal settings remember.
pub fn uses_opencode(project: &Path) -> bool {
    read_chat_provider(project).ok().is_some_and(|choice| wants_opencode(choice.provider.as_deref()))
}
