//! The Rust engine: answers the sidecar's chat, permission and session methods with the same parameters and
//! results, so a host can send them here instead of to the Node sidecar.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::chat::{ChatOpen, ChatSend, ChatSession, Emit};
use crate::control::{self, InitializeOptions};
use crate::events::SessionSummary;
use crate::mcp_http::McpHttpBridge;
use crate::normalize::{normalize_message, recorded_at, NormalizeContext, NormalizeSource};
use crate::opencode::{wants_opencode, OpenCodeChat};
use crate::opencode_sessions::{self, is_opencode_session, OpenCodeSessions};
use crate::permissions::{PermissionAnswer, PermissionBroker};
use crate::session::Launcher;
use crate::sessions;
use crate::tools::{tool_names, ChatToolServer, ToolProvider};

/// The methods this engine answers; everything else (pipelines, orchestration) stays with the sidecar.
pub const METHODS: [&str; 17] = [
    "chat.open",
    "chat.send",
    "chat.interrupt",
    "chat.setModel",
    "chat.setPermissionMode",
    "chat.info",
    "chat.setOutputStyle",
    "chat.toggleMcpServer",
    "chat.rewind",
    "chat.close",
    "permission.respond",
    "sessions.list",
    "sessions.messages",
    "sessions.rename",
    "sessions.delete",
    "sessions.fork",
    "ping",
];

const OPENCODE_NO_MCP_TOGGLE: &str = "OpenCode chats cannot turn MCP servers on or off from CuciCode";
const OPENCODE_NO_REWIND: &str = "OpenCode chats cannot rewind files from CuciCode";
const OPENCODE_NO_RENAME: &str = "OpenCode sessions keep the title OpenCode gives them";
const OPENCODE_NO_FORK: &str = "OpenCode sessions cannot be forked from CuciCode";

/// The only skills a lean pipeline worker loads, as in the sidecar.
const LEAN_SKILLS: [&str; 3] = ["cucicode:build", "cucicode:fix", "cucicode:review"];

/// How the engine starts sessions and where it finds them.
#[derive(Debug, Clone)]
pub struct EngineConfig {
    pub launcher: Launcher,
    /// Variables added to the host's own environment for every chat.
    pub host_env: Vec<(String, String)>,
    /// Claude Code's configuration folder; `None` uses the same one Claude Code uses.
    pub projects_root: Option<PathBuf>,
}

/// Runs every open chat of a host.
pub struct Engine {
    config: EngineConfig,
    emit: Emit,
    broker: Arc<PermissionBroker>,
    chats: Mutex<HashMap<String, Arc<ChatSession>>>,
    handoffs: Mutex<HashMap<String, String>>,
    opencode_chats: Mutex<HashMap<String, Arc<OpenCodeChat>>>,
    opencode_tools: Mutex<HashMap<String, OpenCodeTools>>,
    opencode: Launcher,
    opencode_sessions: Arc<OpenCodeSessions>,
    tools: Option<ToolProvider>,
}

/// The tool server of an OpenCode chat and the HTTP endpoint OpenCode reaches it through.
struct OpenCodeTools {
    server: Arc<dyn ChatToolServer>,
    bridge: Arc<McpHttpBridge>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChatRef {
    chat_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModelParams {
    chat_id: String,
    model: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModeParams {
    chat_id: String,
    mode: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StyleParams {
    chat_id: String,
    style: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct McpParams {
    chat_id: String,
    server: String,
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RewindParams {
    chat_id: String,
    message_id: String,
    dry_run: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RespondParams {
    request_id: String,
    behavior: String,
    #[serde(default)]
    remember: bool,
    message: Option<String>,
    answers: Option<Map<String, Value>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionsParams {
    cwd: PathBuf,
    limit: Option<usize>,
    session_id: Option<String>,
    title: Option<String>,
    chat_id: Option<String>,
    up_to_message_id: Option<String>,
}

fn parse<T: for<'de> Deserialize<'de>>(params: Value) -> Result<T, String> {
    serde_json::from_value(params).map_err(|error| format!("invalid parameters: {error}"))
}

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn io(error: std::io::Error) -> String {
    error.to_string()
}

impl Engine {
    pub fn new(config: EngineConfig, emit: Emit) -> Self {
        Self {
            config,
            emit,
            broker: Arc::default(),
            chats: Mutex::default(),
            handoffs: Mutex::default(),
            opencode_chats: Mutex::default(),
            opencode_tools: Mutex::default(),
            opencode: Launcher::opencode(),
            opencode_sessions: Arc::new(OpenCodeSessions::new(Launcher::opencode())),
            tools: None,
        }
    }

    /// Runs OpenCode chats with `launcher` instead of `opencode` from the PATH, for example a fake agent in tests.
    pub fn with_opencode(mut self, launcher: Launcher) -> Self {
        self.opencode_sessions = Arc::new(OpenCodeSessions::new(launcher.clone()));
        self.opencode = launcher;
        self
    }

    /// Offers each chat the in-process tool server `provider` picks for it, such as the pipeline tools.
    pub fn with_tools(mut self, provider: ToolProvider) -> Self {
        self.tools = Some(provider);
        self
    }

    /// Whether this engine answers `method`.
    pub fn handles(method: &str) -> bool {
        METHODS.contains(&method)
    }

    /// Whether `request_id` is a permission prompt of one of this engine's chats.
    pub fn has_permission(&self, request_id: &str) -> bool {
        self.broker.is_pending(request_id) || self.opencode_prompt_owner(request_id).is_some()
    }

    fn opencode_prompt_owner(&self, request_id: &str) -> Option<Arc<OpenCodeChat>> {
        locked(&self.opencode_chats).values().find(|chat| chat.has_permission(request_id)).cloned()
    }

    fn opencode_chat(&self, chat_id: &str) -> Option<Arc<OpenCodeChat>> {
        locked(&self.opencode_chats).get(chat_id).cloned()
    }

    /// Answers the request when it belongs to an OpenCode chat; `None` leaves it to the Claude Code chats.
    async fn opencode_request(&self, method: &str, params: &Value) -> Option<Result<Value, String>> {
        if method == "chat.open" {
            let open: ChatOpen = match parse(params.clone()) {
                Ok(open) => open,
                Err(error) => return Some(Err(error)),
            };
            let previous = locked(&self.opencode_chats).remove(&open.chat_id);
            if let Some(previous) = previous {
                previous.close().await;
            }
            locked(&self.opencode_tools).remove(&open.chat_id);
            if !wants_opencode(open.provider.as_deref()) {
                return None;
            }
            let claude = locked(&self.chats).remove(&open.chat_id);
            if let Some(claude) = claude {
                claude.close().await;
            }
            locked(&self.handoffs).remove(&open.chat_id);
            return Some(self.open_opencode(open, Some(params)).await);
        }
        if method == "permission.respond" {
            let request_id = params.get("requestId").and_then(Value::as_str)?;
            let chat = self.opencode_prompt_owner(request_id)?;
            return Some(match parse::<RespondParams>(params.clone()) {
                Ok(answer) => chat.respond(&answer.request_id, answer.behavior == "allow", answer.remember).await.map(|()| Value::Null),
                Err(error) => Err(error),
            });
        }
        if !method.starts_with("chat.") {
            return None;
        }
        let chat_id = params.get("chatId").and_then(Value::as_str)?;
        let chat = self.opencode_chat(chat_id)?;
        let answer = match method {
            "chat.send" => match parse::<ChatSend>(params.clone()) {
                Ok(message) => {
                    let context = locked(&self.opencode_tools).get(chat_id).and_then(|tools| tools.server.take_context());
                    if let Some(context) = context.filter(|_| !message.text.trim_start().starts_with('/')) {
                        chat.add_context(context);
                    }
                    chat.send(&message).await.map(|()| Value::Null)
                }
                Err(error) => Err(error),
            },
            "chat.interrupt" => chat.interrupt().await.map(|()| Value::Null),
            "chat.setModel" => match parse::<ModelParams>(params.clone()) {
                Ok(ModelParams { model: Some(model), .. }) => chat.set_model(&model).await.map(|()| Value::Null),
                Ok(_) => Ok(Value::Null),
                Err(error) => Err(error),
            },
            "chat.setPermissionMode" => match parse::<ModeParams>(params.clone()) {
                Ok(target) => chat.set_permission_mode(&target.mode).await.map(|()| Value::Null),
                Err(error) => Err(error),
            },
            "chat.info" => serde_json::to_value(chat.info()).map_err(|error| error.to_string()),
            "chat.close" => {
                let removed = locked(&self.opencode_chats).remove(chat_id);
                if let Some(removed) = removed {
                    removed.close().await;
                }
                locked(&self.opencode_tools).remove(chat_id);
                Ok(Value::Null)
            }
            "chat.setOutputStyle" => match parse::<StyleParams>(params.clone()) {
                Ok(target) => self.restyle_opencode(&chat, &target.style).await,
                Err(error) => Err(error),
            },
            "chat.toggleMcpServer" => Err(OPENCODE_NO_MCP_TOGGLE.to_owned()),
            "chat.rewind" => Err(OPENCODE_NO_REWIND.to_owned()),
            other => Err(format!("unknown method {other}")),
        };
        Some(answer)
    }

    async fn restyle_opencode(&self, chat: &Arc<OpenCodeChat>, style: &str) -> Result<Value, String> {
        chat.save_style(style).await?;
        let open = chat.reopen_params()?;
        let removed = locked(&self.opencode_chats).remove(&open.chat_id);
        if let Some(removed) = removed {
            removed.close().await;
        }
        self.open_opencode(open, None).await
    }

    async fn opencode_tool_servers(&self, open: &ChatOpen, raw: Option<&Value>) -> Result<Vec<Value>, String> {
        let existing = locked(&self.opencode_tools).get(&open.chat_id).map(|tools| (Arc::clone(&tools.server), Arc::clone(&tools.bridge)));
        let (server, bridge) = match (existing, raw) {
            (Some(existing), None) => existing,
            (_, raw) => {
                let Some(server) = raw.and_then(|raw| self.tools.as_ref().and_then(|provider| provider(open, raw))) else {
                    return Ok(Vec::new());
                };
                let bridge = Arc::new(McpHttpBridge::serve(Arc::clone(&server)).await.map_err(|error| format!("cannot offer the pipeline tools to OpenCode: {error}"))?);
                locked(&self.opencode_tools).insert(open.chat_id.clone(), OpenCodeTools { server: Arc::clone(&server), bridge: Arc::clone(&bridge) });
                (server, bridge)
            }
        };
        Ok(vec![bridge.acp_entry(&server.name())])
    }

    async fn open_opencode(&self, open: ChatOpen, raw: Option<&Value>) -> Result<Value, String> {
        let tool_servers = self.opencode_tool_servers(&open, raw).await?;
        let chat = OpenCodeChat::start(&self.opencode, &open, self.host_env(), Arc::clone(&self.emit), tool_servers).await?;
        locked(&self.opencode_chats).insert(open.chat_id.clone(), Arc::new(chat));
        Ok(Value::Null)
    }

    fn chat(&self, chat_id: &str) -> Result<Arc<ChatSession>, String> {
        locked(&self.chats).get(chat_id).cloned().ok_or_else(|| format!("chat {chat_id} is not open"))
    }

    fn root(&self) -> Result<PathBuf, String> {
        self.config.projects_root.clone().or_else(sessions::projects_root).ok_or_else(|| "cannot find the Claude Code configuration folder".to_owned())
    }

    fn host_env(&self) -> Vec<(String, String)> {
        std::env::vars().chain(self.config.host_env.iter().cloned()).collect()
    }

    /// Answers one request; the result is what the sidecar would return for it.
    pub async fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        if let Some(answer) = self.opencode_request(method, &params).await {
            return answer;
        }
        match method {
            "ping" => Ok(json!("pong")),
            "chat.open" => self.open(parse(params.clone())?, &params).await,
            "chat.send" => {
                let message: ChatSend = parse(params)?;
                let chat = self.chat(&message.chat_id)?;
                let context = if message.text.trim_start().starts_with('/') { None } else { self.first_context(&message.chat_id, chat.take_context()) };
                chat.send(&message, context.as_deref()).await?;
                Ok(Value::Null)
            }
            "chat.interrupt" => {
                let target: ChatRef = parse(params)?;
                self.chat(&target.chat_id)?.control(control::interrupt()).await.map(|_| Value::Null)
            }
            "chat.setModel" => {
                let target: ModelParams = parse(params)?;
                self.chat(&target.chat_id)?.control(control::set_model(target.model.as_deref())).await.map(|_| Value::Null)
            }
            "chat.setPermissionMode" => {
                let target: ModeParams = parse(params)?;
                self.chat(&target.chat_id)?.control(control::set_permission_mode(&target.mode)).await.map(|_| Value::Null)
            }
            "chat.setOutputStyle" => {
                let target: StyleParams = parse(params)?;
                self.chat(&target.chat_id)?.control(control::update_local_settings(json!({ "outputStyle": target.style }))).await.map(|_| Value::Null)
            }
            "chat.toggleMcpServer" => {
                let target: McpParams = parse(params)?;
                self.chat(&target.chat_id)?.control(control::mcp_toggle(&target.server, target.enabled)).await.map(|_| Value::Null)
            }
            "chat.rewind" => {
                let target: RewindParams = parse(params)?;
                let chat = self.chat(&target.chat_id)?;
                let answer = chat.control(control::rewind_files(&chat.checkpoint_id(&target.message_id), target.dry_run)).await?;
                serde_json::to_value(control::rewind_result(&answer)).map_err(|error| error.to_string())
            }
            "chat.info" => {
                let target: ChatRef = parse(params)?;
                self.info(&target.chat_id).await
            }
            "chat.close" => {
                let target: ChatRef = parse(params)?;
                let chat = locked(&self.chats).remove(&target.chat_id);
                if let Some(chat) = chat {
                    chat.close().await;
                }
                Ok(Value::Null)
            }
            "permission.respond" => self.respond(parse(params)?).await,
            "sessions.list" | "sessions.messages" | "sessions.rename" | "sessions.delete" | "sessions.fork" => self.sessions(method, parse(params)?).await,
            other => Err(format!("unknown method {other}")),
        }
    }

    fn first_context(&self, chat_id: &str, context: Option<String>) -> Option<String> {
        let handoff = locked(&self.handoffs).remove(chat_id);
        let parts: Vec<String> = handoff.into_iter().chain(context).collect();
        (!parts.is_empty()).then(|| parts.join("\n\n"))
    }

    async fn open(&self, mut open: ChatOpen, raw: &Value) -> Result<Value, String> {
        let previous = locked(&self.chats).remove(&open.chat_id);
        if let Some(previous) = previous {
            previous.close().await;
        }
        match open.handoff.take().filter(|handoff| !handoff.trim().is_empty()) {
            Some(handoff) => locked(&self.handoffs).insert(open.chat_id.clone(), handoff),
            None => locked(&self.handoffs).remove(&open.chat_id),
        };
        let context = open.orchestration.as_ref().and_then(|orchestration| orchestration.context.clone()).filter(|_| !open.lean);
        let server = self.tools.as_ref().and_then(|provider| provider(&open, raw));
        if let Some(server) = &server {
            open.allowed_tools.extend(tool_names(server.as_ref()));
        }
        let initialize = control::initialize(&InitializeOptions {
            append_system_prompt: context,
            skills: open.lean.then(|| LEAN_SKILLS.iter().map(|skill| (*skill).to_owned()).collect()),
            forward_subagent_text: true,
            sdk_mcp_servers: server.iter().map(|server| server.name()).collect(),
        });
        let chat = ChatSession::start(&self.config.launcher, &open, self.host_env(), initialize, Arc::clone(&self.emit), Arc::clone(&self.broker), server)?;
        locked(&self.chats).insert(open.chat_id.clone(), Arc::new(chat));
        Ok(Value::Null)
    }

    async fn info(&self, chat_id: &str) -> Result<Value, String> {
        let chat = self.chat(chat_id)?;
        let init = chat.initialization().await?;
        let (context, mcp) = tokio::join!(chat.control(control::context_usage_request()), chat.control(control::mcp_status()));
        let latest = chat.latest_commands();
        let info = control::chat_info(Some(&init), latest.as_ref(), context.ok().as_ref(), mcp.ok().as_ref());
        serde_json::to_value(info).map_err(|error| error.to_string())
    }

    async fn respond(&self, params: RespondParams) -> Result<Value, String> {
        let answer = PermissionAnswer { allow: params.behavior == "allow", remember: params.remember, message: params.message, answers: params.answers };
        let resolution = self.broker.respond(&params.request_id, &answer)?;
        let chat = self.chat(&resolution.chat_id)?;
        chat.reply(&resolution.reply).await?;
        (self.emit)(crate::events::EngineMessage::Event { chat_id: resolution.chat_id, event: Box::new(resolution.event) });
        Ok(Value::Null)
    }

    async fn opencode_sessions(&self, method: &str, params: &SessionsParams, session_id: &str) -> Result<Value, String> {
        match method {
            "sessions.messages" => serde_json::to_value(self.opencode_sessions.messages(&params.cwd, session_id).await?).map_err(|error| error.to_string()),
            "sessions.delete" => self.opencode_sessions.delete(&params.cwd, session_id).await.map(|()| Value::Null),
            "sessions.rename" => Err(OPENCODE_NO_RENAME.to_owned()),
            _ => Err(OPENCODE_NO_FORK.to_owned()),
        }
    }

    async fn opencode_list(&self, params: &SessionsParams) -> Vec<SessionSummary> {
        match self.opencode_sessions.list(&params.cwd, params.limit).await {
            Ok(list) => list,
            Err(error) => {
                (self.emit)(crate::events::EngineMessage::Log { level: "debug".into(), message: error });
                Vec::new()
            }
        }
    }

    /// Adds the project's OpenCode sessions to a `sessions.list` answer another engine gave, such as the Node sidecar's.
    pub async fn with_opencode_sessions(&self, claude: Value, params: &Value) -> Value {
        let Ok(params) = parse::<SessionsParams>(params.clone()) else {
            return claude;
        };
        let Ok(list) = serde_json::from_value::<Vec<SessionSummary>>(claude.clone()) else {
            return claude;
        };
        let merged = opencode_sessions::merge(list, self.opencode_list(&params).await, params.limit);
        serde_json::to_value(merged).unwrap_or(claude)
    }

    async fn sessions(&self, method: &str, params: SessionsParams) -> Result<Value, String> {
        if let Some(session_id) = params.session_id.clone().filter(|id| is_opencode_session(id)) {
            return self.opencode_sessions(method, &params, &session_id).await;
        }
        if method == "sessions.list" {
            let root = self.root()?;
            let (cwd, limit) = (params.cwd.clone(), params.limit);
            let claude = tokio::task::spawn_blocking(move || sessions::list_sessions(&root, &cwd, limit));
            let (claude, opencode) = tokio::join!(claude, self.opencode_list(&params));
            let claude = claude.map_err(|error| format!("session task failed: {error}"))?.map_err(io)?;
            return serde_json::to_value(opencode_sessions::merge(claude, opencode, params.limit)).map_err(|error| error.to_string());
        }
        let root = self.root()?;
        let method = method.to_owned();
        let up_to_message_id = match (&params.up_to_message_id, &params.chat_id) {
            (Some(message_id), Some(chat_id)) => Some(self.chat(chat_id).map_or_else(|_| message_id.clone(), |chat| chat.checkpoint_id(message_id))),
            (Some(message_id), None) => Some(message_id.clone()),
            _ => None,
        };
        tokio::task::spawn_blocking(move || -> Result<Value, String> {
            let session_id = || params.session_id.clone().ok_or_else(|| "sessionId is required".to_owned());
            match method.as_str() {
                "sessions.list" => serde_json::to_value(sessions::list_sessions(&root, &params.cwd, params.limit).map_err(io)?).map_err(|error| error.to_string()),
                "sessions.messages" => {
                    let messages = sessions::session_messages(&root, &params.cwd, &session_id()?).map_err(io)?;
                    let events: Vec<_> = messages
                        .iter()
                        .flat_map(|message| normalize_message(message, &NormalizeContext { source: NormalizeSource::History, now: recorded_at(message) }))
                        .map(|event| match event {
                            crate::events::TimelineEvent::UserMessage { base, text, attachment_count } => {
                                crate::events::TimelineEvent::UserMessage { base, text: crate::chat::without_handoff(&text).to_owned(), attachment_count }
                            }
                            other => other,
                        })
                        .collect();
                    serde_json::to_value(events).map_err(|error| error.to_string())
                }
                "sessions.rename" => {
                    let title = params.title.clone().ok_or_else(|| "title is required".to_owned())?;
                    sessions::rename_session(&root, &params.cwd, &session_id()?, &title).map_err(io).map(|()| Value::Null)
                }
                "sessions.delete" => sessions::delete_session(&root, &params.cwd, &session_id()?).map_err(io).map(|()| Value::Null),
                _ => sessions::fork_session(&root, &params.cwd, &session_id()?, up_to_message_id.as_deref()).map_err(io).map(|id| json!({ "sessionId": id })),
            }
        })
        .await
        .map_err(|error| format!("session task failed: {error}"))?
    }

    /// Closes every chat, for example when the host exits.
    pub async fn close_all(&self) {
        let chats: Vec<_> = locked(&self.chats).drain().map(|(_, chat)| chat).collect();
        for chat in chats {
            chat.close().await;
        }
        let opencode_chats: Vec<_> = locked(&self.opencode_chats).drain().map(|(_, chat)| chat).collect();
        for chat in opencode_chats {
            chat.close().await;
        }
        locked(&self.opencode_tools).clear();
    }
}
