use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use cucicode_agent::chat::Emit;
use cucicode_agent::engine::{Engine, EngineConfig};
use cucicode_agent::events::EngineMessage;
use cucicode_agent::mcp_http::McpHttpBridge;
use cucicode_agent::opencode::wants_opencode;
use cucicode_agent::opencode_sessions::is_opencode_session;
use cucicode_agent::session::Launcher;
use cucicode_agent::tools::ChatToolServer;
use cucicode_core::settings;
use cucicode_orchestration::story_tools::{first_provider, StoryDrafts};
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager};

use crate::error::{AppError, AppResult};
use crate::rust_pipelines::RustPipelines;
use crate::sidecar::SIDECAR_EVENT;

const ENGINE_SECTION: &str = "agent";
const ENGINE_KEY: &str = "engine";
const RUST_ENGINE: &str = "rust";
const SESSIONS_LIST: &str = "sessions.list";
const PERMISSION_RESPOND: &str = "permission.respond";
const CHAT_CLOSE: &str = "chat.close";
const CHAT_OPEN: &str = "chat.open";
const CHAT_SEND: &str = "chat.send";
const PIPELINE_TOOLS_URL: &str = "pipelineToolsUrl";
const PIPELINE_CONTEXT: &str = "pipelineContext";
const SET_DRAFT: &str = "stories.setDraft";
const STORY_DRAFT_KIND: &str = "story_draft";
const STORY_DRAFT_CATEGORY: &str = "system";
const VERBATIM_PREFIX: &str = r"\\?\";
const BUNDLED_CLAUDE: &str = if cfg!(windows) { "claude.exe" } else { "claude" };
const BUNDLED_SDK_SCOPE: &str = "sidecar/node_modules/@anthropic-ai";
const REPOSITORY_SDK_SCOPE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../node_modules/@anthropic-ai");

/// Which engine runs a chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Owner {
    Node,
    Rust,
}

/// Runs chats and stored sessions in Rust when Settings → CuciCode app → Agent engine is Rust, so the Node
/// sidecar starts only for pipelines. OpenCode chats always run here, whatever the engine setting. A chat stays with
/// the engine it was opened in until it closes.
pub struct AgentEngine {
    app: AppHandle,
    engine: Mutex<Option<Arc<Engine>>>,
    pipelines: Mutex<Option<Arc<RustPipelines>>>,
    owners: Mutex<HashMap<String, Owner>>,
    drafts: Arc<StoryDrafts>,
    node_tools: Mutex<HashMap<String, NodeTools>>,
}

/// The pipeline tools of a chat the Node sidecar runs, and the endpoint its Claude Code session reaches them through.
struct NodeTools {
    server: Arc<dyn ChatToolServer>,
    _bridge: McpHttpBridge,
}

fn platform_package_dir() -> String {
    let os = match std::env::consts::OS {
        "windows" => "win32",
        "macos" => "darwin",
        other => other,
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };
    format!("claude-agent-sdk-{os}-{arch}")
}

fn strip_verbatim(path: PathBuf) -> PathBuf {
    PathBuf::from(path.to_string_lossy().trim_start_matches(VERBATIM_PREFIX))
}

fn chat_id(params: &Value) -> Option<&str> {
    params.get("chatId").and_then(Value::as_str)
}

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl AgentEngine {
    pub fn new(app: AppHandle) -> Self {
        let events = app.clone();
        let drafts = StoryDrafts::new(Arc::new(move |chat_id: &str, text: &str| {
            let ts = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|elapsed| elapsed.as_millis() as f64).unwrap_or_default();
            let event = serde_json::json!({ "kind": STORY_DRAFT_KIND, "id": format!("story:{ts}"), "ts": ts, "category": STORY_DRAFT_CATEGORY, "parentToolUseId": null, "text": text });
            if let Err(error) = events.emit(SIDECAR_EVENT, serde_json::json!({ "chatId": chat_id, "event": event })) {
                log::warn!("failed to forward a story draft: {error}");
            }
        }));
        Self { app, engine: Mutex::new(None), pipelines: Mutex::new(None), owners: Mutex::new(HashMap::new()), drafts, node_tools: Mutex::new(HashMap::new()) }
    }

    fn pipelines(&self) -> Option<Arc<RustPipelines>> {
        let mut slot = locked(&self.pipelines);
        if let Some(pipelines) = slot.as_ref() {
            return Some(Arc::clone(pipelines));
        }
        match RustPipelines::new(self.app.clone(), self.launcher()) {
            Ok(pipelines) => {
                let pipelines = Arc::new(pipelines);
                slot.replace(Arc::clone(&pipelines));
                Some(pipelines)
            }
            Err(error) => {
                log::error!("the Rust pipeline engine could not start: {error}");
                None
            }
        }
    }

    fn started_pipelines(&self) -> Option<Arc<RustPipelines>> {
        locked(&self.pipelines).clone()
    }

    /// The `claude` binary the Node SDK bundles, so both engines run the same Claude Code version.
    fn launcher(&self) -> Launcher {
        if std::env::var_os("CUCICODE_CLAUDE").is_some() {
            return Launcher::claude();
        }
        let relative = PathBuf::from(platform_package_dir()).join(BUNDLED_CLAUDE);
        let bundled = self.app.path().resource_dir().ok().map(|dir| strip_verbatim(dir.join(BUNDLED_SDK_SCOPE).join(&relative)));
        let repository = PathBuf::from(REPOSITORY_SDK_SCOPE).join(&relative);
        match bundled.filter(|path| path.is_file()).or_else(|| Some(repository).filter(|path| path.is_file())) {
            Some(program) => Launcher { program: program.into_os_string(), args: Vec::new() },
            None => Launcher::claude(),
        }
    }

    fn engine(&self) -> Arc<Engine> {
        let mut slot = locked(&self.engine);
        if let Some(engine) = slot.as_ref() {
            return Arc::clone(engine);
        }
        let app = self.app.clone();
        let emit: Emit = Arc::new(move |message: EngineMessage| match message {
            EngineMessage::Event { chat_id, event } => {
                if let Err(error) = app.emit(SIDECAR_EVENT, serde_json::json!({ "chatId": chat_id, "event": event })) {
                    log::warn!("failed to forward an engine event: {error}");
                }
            }
            EngineMessage::Log { level, message } => match level.as_str() {
                "error" => log::error!("engine: {message}"),
                "warn" => log::warn!("engine: {message}"),
                _ => log::debug!("engine: {message}"),
            },
        });
        let config = EngineConfig { launcher: self.launcher(), host_env: Vec::new(), projects_root: None };
        let mut providers = vec![self.drafts.provider()];
        if let Some(pipelines) = self.pipelines() {
            providers.push(pipelines.tool_provider());
        }
        let engine = Engine::new(config, emit).with_tools(first_provider(providers));
        let engine = Arc::new(engine);
        slot.replace(Arc::clone(&engine));
        engine
    }

    async fn rust_chosen() -> bool {
        tauri::async_runtime::spawn_blocking(|| {
            settings::cucicode::user_settings_path()
                .and_then(|path| settings::cucicode::read_user_settings(&path))
                .ok()
                .and_then(|values| values.get(ENGINE_SECTION).and_then(|section| section.get(ENGINE_KEY)).and_then(Value::as_str).map(|engine| engine == RUST_ENGINE))
                .unwrap_or(false)
        })
        .await
        .unwrap_or(false)
    }

    /// Answers the request in Rust when it belongs to the Rust engine; `None` means the Node sidecar takes it.
    pub async fn route(&self, method: &str, params: &Value) -> Option<AppResult<Value>> {
        if method == PERMISSION_RESPOND {
            if let Some(answer) = self.started_pipelines().and_then(|pipelines| pipelines.respond(params)) {
                return Some(answer);
            }
        }
        if method == SET_DRAFT {
            self.drafts.set(chat_id(params)?, params.get("text").and_then(Value::as_str).unwrap_or_default());
            return Self::rust_chosen().await.then_some(Ok(Value::Null));
        }
        if method == CHAT_CLOSE {
            if let (Some(pipelines), Some(id)) = (self.started_pipelines(), chat_id(params)) {
                pipelines.close_chat(id);
            }
        }
        if RustPipelines::takes(method) {
            return Some(match self.pipelines() {
                Some(pipelines) => pipelines.request(method, params.clone()).await,
                None => Err(AppError::Invalid("the Rust pipeline engine could not start".to_owned())),
            });
        }
        if !Engine::handles(method) {
            return None;
        }
        let owner = match method {
            "chat.open" => {
                let opencode = wants_opencode(params.get("provider").and_then(Value::as_str));
                let owner = if opencode || Self::rust_chosen().await { Owner::Rust } else { Owner::Node };
                if let Some(id) = chat_id(params) {
                    let previous = locked(&self.owners).insert(id.to_owned(), owner);
                    if previous == Some(Owner::Rust) && owner == Owner::Node {
                        let _ = self.engine().request("chat.close", serde_json::json!({ "chatId": id })).await;
                    }
                }
                owner
            }
            "permission.respond" => {
                let request_id = params.get("requestId").and_then(Value::as_str).unwrap_or_default();
                let running = locked(&self.engine).clone();
                if running.is_some_and(|engine| engine.has_permission(request_id)) {
                    Owner::Rust
                } else {
                    Owner::Node
                }
            }
            _ if method.starts_with("chat.") => chat_id(params).and_then(|id| locked(&self.owners).get(id).copied()).unwrap_or(Owner::Node),
            _ if params.get("sessionId").and_then(Value::as_str).is_some_and(is_opencode_session) => Owner::Rust,
            _ => {
                if Self::rust_chosen().await {
                    Owner::Rust
                } else {
                    Owner::Node
                }
            }
        };
        if owner == Owner::Node {
            return None;
        }
        if method == "chat.close" {
            if let Some(id) = chat_id(params) {
                locked(&self.owners).remove(id);
            }
        }
        Some(self.engine().request(method, params.clone()).await.map_err(AppError::Sidecar))
    }

    /// Gives a request the Node sidecar takes what the Rust pipeline engine has for it: the endpoint of the chat's
    /// pipeline tools when it opens, the pipeline context with each message, and nothing more once it closes.
    pub async fn prepare_for_node(&self, method: &str, params: &mut Value) {
        let Some(id) = chat_id(params).map(str::to_owned) else {
            return;
        };
        match method {
            CHAT_OPEN => {
                locked(&self.node_tools).remove(&id);
                let Some(server) = self.pipelines().and_then(|pipelines| pipelines.node_tools(params)) else {
                    return;
                };
                match McpHttpBridge::serve(Arc::clone(&server)).await {
                    Ok(bridge) => {
                        if let Some(object) = params.as_object_mut() {
                            object.insert(PIPELINE_TOOLS_URL.into(), Value::String(bridge.url().to_owned()));
                        }
                        locked(&self.node_tools).insert(id, NodeTools { server, _bridge: bridge });
                    }
                    Err(error) => log::warn!("cannot offer the pipeline tools to chat {id}: {error}"),
                }
            }
            CHAT_SEND => {
                let context = locked(&self.node_tools).get(&id).and_then(|tools| tools.server.take_context());
                if let (Some(context), Some(object)) = (context, params.as_object_mut()) {
                    object.insert(PIPELINE_CONTEXT.into(), Value::String(context));
                }
            }
            CHAT_CLOSE => {
                locked(&self.node_tools).remove(&id);
            }
            _ => {}
        }
    }

    /// Adds the project's OpenCode sessions to the sessions list the Node sidecar answered.
    pub async fn with_opencode_sessions(&self, method: &str, params: &Value, answer: Value) -> Value {
        if method != SESSIONS_LIST {
            return answer;
        }
        self.engine().with_opencode_sessions(answer, params).await
    }
}
