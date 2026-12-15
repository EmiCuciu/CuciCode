//! One chat: a `claude` process started with the same flags and environment the Agent SDK uses, its output
//! turned into timeline events, its permission prompts sent to the broker and its control requests answered.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::oneshot;

use crate::events::{EngineMessage, EventBase, EventCategory, TimelineEvent};
use crate::normalize::{normalize_message, NormalizeContext, NormalizeSource};
use crate::permissions::PermissionBroker;
use crate::protocol::{control_request, parse_line, Incoming};
use crate::session::Launcher;
use crate::stop::StopHandle;
use crate::tools::{answer_message, mcp_config, ChatToolServer};

/// Where the engine's messages go: the Tauri shell forwards them to the UI, a native UI applies them directly.
pub type Emit = Arc<dyn Fn(EngineMessage) + Send + Sync>;

/// The orchestration context the core adds to `chat.open` for a project with a team plugin.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChatOrchestration {
    pub context: Option<String>,
    pub plugin_path: Option<PathBuf>,
    pub load_explicitly: bool,
    pub env: HashMap<String, String>,
}

/// The tag that closes the conversation a chat hands to the other provider at the start of its first message.
pub const HANDOFF_END: &str = "</previous-conversation>";

/// A user message without the handed-over conversation in front of it, as the person wrote it.
pub fn without_handoff(text: &str) -> &str {
    text.split_once(HANDOFF_END).map_or(text, |(_, rest)| rest.trim_start())
}

/// The `chat.open` parameters, as the UI sends them.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChatOpen {
    pub chat_id: String,
    pub cwd: PathBuf,
    pub resume: Option<String>,
    pub fork_session: bool,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission_mode: Option<String>,
    pub env: HashMap<String, String>,
    pub allowed_tools: Vec<String>,
    pub max_turns: Option<u32>,
    pub lean: bool,
    pub orchestration: Option<ChatOrchestration>,
    /// `opencode` runs the chat in OpenCode; anything else runs it in Claude Code.
    pub provider: Option<String>,
    /// The conversation so far with the other provider, given to the model with the first message so it keeps the context.
    pub handoff: Option<String>,
    /// Settings for this chat only, above the user's and the project's, such as `{ "outputStyle": "default" }`.
    pub settings: Option<Value>,
}

/// A file attached to a message.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub name: String,
    pub media_type: String,
    pub data_base64: String,
}

/// The `chat.send` parameters.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChatSend {
    pub chat_id: String,
    pub text: String,
    pub attachments: Vec<Attachment>,
    pub priority: Option<String>,
}

pub(crate) const CREDENTIAL_OVERRIDES: [&str; 3] = ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "CLAUDE_CODE_OAUTH_TOKEN"];
const RESERVED_NAMES: [&str; 10] = ["PATH", "HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "SHELL", "COMSPEC", "SYSTEMROOT", "TEMP", "TMP"];
const RESERVED_PREFIXES: [&str; 5] = ["ANTHROPIC_", "CLAUDE_", "NODE_", "ELECTRON_", "CUCICODE_"];
const TEAM_AGENTS_KEEP_THEIR_VOICE: &str = "^(?!nexttech-toolkit:|cucicode:|cucicode-extras:)";
const CLIENT_APP: &str = "cucicode/0.1.0";
const ENTRYPOINT: &str = "sdk-ts";
const SETTING_SOURCES: &str = "user,project,local";
const ALLOW_BYPASS_FLAG: &str = "--allow-dangerously-skip-permissions";
const IMAGE_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];
const PDF_TYPE: &str = "application/pdf";
const CONTROL_TIMEOUT: Duration = Duration::from_secs(60);
const STDERR_TAIL: usize = 20;

fn now_ms() -> Option<f64> {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().map(|elapsed| elapsed.as_millis() as f64)
}

fn system_base() -> EventBase {
    EventBase { id: uuid::Uuid::new_v4().to_string(), ts: now_ms(), category: EventCategory::System, parent_tool_use_id: None }
}

fn reserved(name: &str) -> bool {
    let upper = name.to_uppercase();
    RESERVED_NAMES.contains(&upper.as_str()) || RESERVED_PREFIXES.iter().any(|prefix| upper.starts_with(prefix))
}

/// The plugin context's variables without the names a plugin may not set; PATH stays, for the core's python3 shim.
pub fn allowed_plugin_env(env: &HashMap<String, String>) -> HashMap<String, String> {
    env.iter().filter(|(name, _)| name.eq_ignore_ascii_case("PATH") || !reserved(name)).map(|(name, value)| (name.clone(), value.clone())).collect()
}

/// The environment of a chat's `claude` process: style defaults unless the user set them, the host's variables,
/// the chat's own, then what the SDK always sets; credential overrides are removed so the subscription login applies.
pub fn agent_env(host: impl IntoIterator<Item = (String, String)>, open: &ChatOpen) -> HashMap<String, String> {
    let mut env: HashMap<String, String> =
        [("CAVEMAN_SUBAGENT_MATCHER", TEAM_AGENTS_KEEP_THEIR_VOICE), ("PONYTAIL_SUBAGENT_MATCHER", TEAM_AGENTS_KEEP_THEIR_VOICE), ("CAVEMAN_DEFAULT_MODE", "caveman")]
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect();
    env.extend(host);
    env.extend(open.env.clone());
    if let Some(orchestration) = &open.orchestration {
        env.extend(allowed_plugin_env(&orchestration.env));
    }
    for name in CREDENTIAL_OVERRIDES {
        env.remove(name);
    }
    env.remove("NODE_OPTIONS");
    env.insert("CLAUDE_AGENT_SDK_CLIENT_APP".into(), CLIENT_APP.into());
    env.entry("CLAUDE_CODE_ENTRYPOINT".into()).or_insert_with(|| ENTRYPOINT.into());
    env.insert("CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING".into(), "true".into());
    env
}

/// The CLI arguments for a chat, in the order the SDK writes them.
pub fn chat_args(open: &ChatOpen, sdk_mcp_servers: &[String]) -> Vec<String> {
    let mut args: Vec<String> = ["--output-format", "stream-json", "--verbose", "--input-format", "stream-json", "--permission-prompt-tool", "stdio"].map(str::to_owned).to_vec();
    let mut pair = |flag: &str, value: Option<String>| {
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            args.push(flag.to_owned());
            args.push(value);
        }
    };
    pair("--model", open.model.clone());
    pair("--effort", open.effort.clone());
    pair("--max-turns", open.max_turns.map(|turns| turns.to_string()));
    pair("--resume", open.resume.clone());
    if !open.allowed_tools.is_empty() {
        args.push("--allowedTools".into());
        args.push(open.allowed_tools.join(","));
    }
    if !sdk_mcp_servers.is_empty() {
        args.push("--mcp-config".into());
        args.push(mcp_config(sdk_mcp_servers).to_string());
    }
    if let Some(settings) = open.settings.as_ref().filter(|settings| settings.as_object().is_some_and(|fields| !fields.is_empty())) {
        args.push("--settings".into());
        args.push(settings.to_string());
    }
    args.push("--setting-sources".into());
    args.push(SETTING_SOURCES.into());
    if open.lean {
        args.push("--strict-mcp-config".into());
    }
    args.push(ALLOW_BYPASS_FLAG.into());
    if let Some(mode) = open.permission_mode.clone().filter(|mode| !mode.is_empty()) {
        args.push("--permission-mode".into());
        args.push(mode);
    }
    args.push("--include-hook-events".into());
    args.push("--include-partial-messages".into());
    if let Some(orchestration) = open.orchestration.as_ref().filter(|orchestration| orchestration.load_explicitly) {
        if let Some(path) = &orchestration.plugin_path {
            args.push("--plugin-dir".into());
            args.push(path.to_string_lossy().into_owned());
        }
    }
    if open.fork_session {
        args.push("--fork-session".into());
    }
    args.push("--replay-user-messages".into());
    args
}

/// The content blocks of an attachment, as the SDK sends them.
pub fn attachment_block(attachment: &Attachment) -> Value {
    if IMAGE_TYPES.contains(&attachment.media_type.as_str()) {
        return json!({ "type": "image", "source": { "type": "base64", "media_type": attachment.media_type, "data": attachment.data_base64 } });
    }
    if attachment.media_type == PDF_TYPE {
        return json!({ "type": "document", "title": attachment.name, "source": { "type": "base64", "media_type": attachment.media_type, "data": attachment.data_base64 } });
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(attachment.data_base64.as_bytes()).unwrap_or_default();
    json!({ "type": "document", "title": attachment.name, "source": { "type": "text", "media_type": "text/plain", "data": String::from_utf8_lossy(&bytes) } })
}

type Replies = Arc<Mutex<HashMap<String, oneshot::Sender<Result<Value, String>>>>>;

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What the reader task shares with the session.
struct Shared {
    chat_id: String,
    emit: Emit,
    broker: Arc<PermissionBroker>,
    stdin: tokio::sync::Mutex<ChildStdin>,
    replies: Replies,
    unconfirmed: Mutex<VecDeque<String>>,
    checkpoints: Mutex<HashMap<String, String>>,
    latest_commands: Mutex<Option<Value>>,
    closed: AtomicBool,
    tools: Option<Arc<dyn ChatToolServer>>,
    tool_calls: Mutex<HashMap<String, StopHandle>>,
    first_control_written: tokio::sync::watch::Sender<bool>,
}

impl Shared {
    fn event(&self, event: TimelineEvent) {
        (self.emit)(EngineMessage::Event { chat_id: self.chat_id.clone(), event: Box::new(event) });
    }

    fn log(&self, level: &str, message: String) {
        (self.emit)(EngineMessage::Log { level: level.to_owned(), message });
    }

    async fn write(&self, value: &Value) -> Result<(), String> {
        let mut line = value.to_string();
        line.push('\n');
        let mut stdin = self.stdin.lock().await;
        stdin.write_all(line.as_bytes()).await.map_err(|error| format!("cannot write to Claude Code: {error}"))?;
        stdin.flush().await.map_err(|error| format!("cannot write to Claude Code: {error}"))
    }

    fn serve_tool_message(self: &Arc<Self>, request_id: String, request: Value) {
        let shared = Arc::clone(self);
        tokio::spawn(async move {
            let server_name = request.get("server_name").and_then(Value::as_str).unwrap_or_default();
            let reply = match shared.tools.as_ref().filter(|server| server.name() == server_name) {
                Some(server) => {
                    let handle = StopHandle::new();
                    locked(&shared.tool_calls).insert(request_id.clone(), handle.clone());
                    let message = request.get("message").cloned().unwrap_or(Value::Null);
                    let answer = answer_message(server.as_ref(), &message, handle.signal()).await;
                    locked(&shared.tool_calls).remove(&request_id);
                    json!({ "type": "control_response", "response": { "subtype": "success", "request_id": request_id, "response": { "mcp_response": answer } } })
                }
                None => json!({ "type": "control_response", "response": { "subtype": "error", "request_id": request_id, "error": format!("No SDK MCP server named {server_name}") } }),
            };
            if let Err(error) = shared.write(&reply).await {
                shared.log("warn", error);
            }
        });
    }

    fn note_replay(&self, message: &Value) {
        let is_replay = message.get("type").and_then(Value::as_str) == Some("user")
            && message.get("isReplay").and_then(Value::as_bool) == Some(true)
            && message.get("parent_tool_use_id").is_none_or(Value::is_null)
            && message.get("isSynthetic").and_then(Value::as_bool) != Some(true);
        let Some(uuid) = message.get("uuid").and_then(Value::as_str).filter(|_| is_replay) else {
            return;
        };
        if let Some(local) = locked(&self.unconfirmed).pop_front() {
            locked(&self.checkpoints).insert(local, uuid.to_owned());
        }
    }

    async fn handle(self: &Arc<Self>, incoming: Incoming) {
        match incoming {
            Incoming::ControlResponse { request_id, response } => {
                if let Some(reply) = locked(&self.replies).remove(&request_id) {
                    let _ = reply.send(response);
                }
            }
            Incoming::ControlRequest { request_id, request } => {
                if request.get("subtype").and_then(Value::as_str) == Some("can_use_tool") {
                    self.event(self.broker.request(&self.chat_id, &request_id, &request));
                    return;
                }
                if request.get("subtype").and_then(Value::as_str) == Some("mcp_message") {
                    self.serve_tool_message(request_id, request);
                    return;
                }
                let subtype = request.get("subtype").and_then(Value::as_str).unwrap_or("unknown").to_owned();
                let refusal = json!({ "type": "control_response", "response": { "subtype": "error", "request_id": request_id, "error": format!("CuciCode does not handle {subtype}") } });
                if let Err(error) = self.write(&refusal).await {
                    self.log("warn", error);
                }
            }
            Incoming::Message(message) => match message.get("type").and_then(Value::as_str) {
                Some("control_cancel_request") => {
                    if let Some(handle) = message.get("request_id").and_then(Value::as_str).and_then(|id| locked(&self.tool_calls).remove(id)) {
                        handle.stop();
                    }
                    if let Some(event) = message.get("request_id").and_then(Value::as_str).and_then(|id| self.broker.cancel_cli_request(&self.chat_id, id)) {
                        self.event(event);
                    }
                }
                Some("keep_alive") | Some("transcript_mirror") => {}
                _ => {
                    if message.get("type").and_then(Value::as_str) == Some("system") && message.get("subtype").and_then(Value::as_str) == Some("commands_changed") {
                        locked(&self.latest_commands).replace(message.clone());
                    }
                    self.note_replay(&message);
                    let context = NormalizeContext { source: NormalizeSource::Live, now: now_ms() };
                    for event in normalize_message(&message, &context) {
                        self.event(event);
                    }
                }
            },
            Incoming::Unparsed(line) => self.log("debug", format!("[{}] {line}", self.chat_id)),
        }
    }
}

/// A running chat.
pub struct ChatSession {
    shared: Arc<Shared>,
    child: tokio::sync::Mutex<Child>,
    next_id: AtomicU64,
    initialized: tokio::sync::Mutex<Option<oneshot::Receiver<Result<Value, String>>>>,
    initialize_response: tokio::sync::Mutex<Option<Value>>,
}

impl ChatSession {
    /// Starts `claude` for `open`, sends `initialize` and begins forwarding its output.
    pub fn start(
        launcher: &Launcher,
        open: &ChatOpen,
        host_env: impl IntoIterator<Item = (String, String)>,
        initialize: Value,
        emit: Emit,
        broker: Arc<PermissionBroker>,
        tools: Option<Arc<dyn ChatToolServer>>,
    ) -> Result<Self, String> {
        let tool_servers: Vec<String> = tools.iter().map(|server| server.name()).collect();
        let mut command = Command::new(&launcher.program);
        command
            .args(&launcher.args)
            .args(chat_args(open, &tool_servers))
            .current_dir(&open.cwd)
            .env_clear()
            .envs(agent_env(host_env, open))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn().map_err(|error| format!("cannot start Claude Code ({}): {error}", launcher.program.to_string_lossy()))?;
        let stdin = child.stdin.take().ok_or("Claude Code has no stdin")?;
        let stdout = child.stdout.take().ok_or("Claude Code has no stdout")?;
        let stderr = child.stderr.take().ok_or("Claude Code has no stderr")?;
        let shared = Arc::new(Shared {
            chat_id: open.chat_id.clone(),
            emit,
            broker,
            stdin: tokio::sync::Mutex::new(stdin),
            replies: Arc::default(),
            unconfirmed: Mutex::default(),
            checkpoints: Mutex::default(),
            latest_commands: Mutex::default(),
            closed: AtomicBool::new(false),
            tools,
            tool_calls: Mutex::default(),
            first_control_written: tokio::sync::watch::channel(false).0,
        });
        let tail: Arc<Mutex<VecDeque<String>>> = Arc::default();
        let stderr_shared = Arc::clone(&shared);
        let stderr_tail = Arc::clone(&tail);
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                stderr_shared.log("debug", format!("[{}] {}", stderr_shared.chat_id, line.trim_end()));
                let mut tail = locked(&stderr_tail);
                tail.push_back(line);
                if tail.len() > STDERR_TAIL {
                    tail.pop_front();
                }
            }
        });
        let reader = Arc::clone(&shared);
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if !line.trim().is_empty() {
                    reader.handle(parse_line(&line)).await;
                }
            }
            for (_, reply) in locked(&reader.replies).drain() {
                let _ = reply.send(Err("Claude Code exited".into()));
            }
            if !reader.closed.load(Ordering::SeqCst) {
                let detail = locked(&tail).iter().cloned().collect::<Vec<_>>().join("\n");
                let text = if detail.trim().is_empty() { "Claude Code exited".to_owned() } else { format!("Claude Code exited: {detail}") };
                reader.event(TimelineEvent::Notice { base: system_base(), level: "error".into(), text });
            }
            reader.event(TimelineEvent::SessionState { base: system_base(), state: "idle".into() });
        });
        let session =
            Self { shared, child: tokio::sync::Mutex::new(child), next_id: AtomicU64::new(1), initialized: tokio::sync::Mutex::new(None), initialize_response: tokio::sync::Mutex::new(None) };
        let receiver = session.send_control(initialize);
        session.initialized.try_lock().map_err(|_| "the chat is starting twice")?.replace(receiver);
        Ok(session)
    }

    fn send_control(&self, request: Value) -> oneshot::Receiver<Result<Value, String>> {
        let request_id = format!("cucicode-{}", self.next_id.fetch_add(1, Ordering::Relaxed));
        let (sender, receiver) = oneshot::channel();
        locked(&self.shared.replies).insert(request_id.clone(), sender);
        let shared = Arc::clone(&self.shared);
        let line = control_request(&request_id, request);
        tokio::spawn(async move {
            let written = shared.write(&line).await;
            shared.first_control_written.send_replace(true);
            if let Err(error) = written {
                if let Some(reply) = locked(&shared.replies).remove(&request_id) {
                    let _ = reply.send(Err(error));
                }
            }
        });
        receiver
    }

    /// Sends a control request and waits for its answer.
    pub async fn control(&self, request: Value) -> Result<Value, String> {
        let receiver = self.send_control(request);
        match tokio::time::timeout(CONTROL_TIMEOUT, receiver).await {
            Ok(Ok(answer)) => answer,
            Ok(Err(_)) => Err("Claude Code closed before answering".into()),
            Err(_) => Err(format!("Claude Code did not answer within {}s", CONTROL_TIMEOUT.as_secs())),
        }
    }

    /// The answer to `initialize`: models, commands, account, output styles. Waits for it the first time.
    pub async fn initialization(&self) -> Result<Value, String> {
        if let Some(response) = self.initialize_response.lock().await.clone() {
            return Ok(response);
        }
        let receiver = self.initialized.lock().await.take().ok_or("Claude Code did not answer initialize")?;
        let response = match tokio::time::timeout(CONTROL_TIMEOUT, receiver).await {
            Ok(Ok(answer)) => answer?,
            Ok(Err(_)) => return Err("Claude Code closed before initializing".into()),
            Err(_) => return Err(format!("Claude Code did not initialize within {}s", CONTROL_TIMEOUT.as_secs())),
        };
        self.initialize_response.lock().await.replace(response.clone());
        Ok(response)
    }

    /// Sends a user message; `context` reaches Claude with it but is not shown as part of the message.
    pub async fn send(&self, message: &ChatSend, context: Option<&str>) -> Result<(), String> {
        let _ = self.shared.first_control_written.subscribe().wait_for(|written| *written).await;
        let text = match context {
            Some(context) => format!("{context}\n\n{}", message.text),
            None => message.text.clone(),
        };
        let content = if message.attachments.is_empty() {
            Value::String(text)
        } else {
            let mut blocks: Vec<Value> = message.attachments.iter().map(attachment_block).collect();
            if !text.is_empty() {
                blocks.push(json!({ "type": "text", "text": text }));
            }
            Value::Array(blocks)
        };
        let uuid = uuid::Uuid::new_v4().to_string();
        self.shared.event(TimelineEvent::UserMessage {
            base: EventBase { id: uuid.clone(), ts: now_ms(), category: EventCategory::Message, parent_tool_use_id: None },
            text: message.text.clone(),
            attachment_count: u32::try_from(message.attachments.len()).unwrap_or(u32::MAX),
        });
        locked(&self.shared.unconfirmed).push_back(uuid.clone());
        let mut line = Map::new();
        line.insert("type".into(), json!("user"));
        line.insert("message".into(), json!({ "role": "user", "content": content }));
        line.insert("parent_tool_use_id".into(), Value::Null);
        if let Some(priority) = &message.priority {
            line.insert("priority".into(), json!(priority));
        }
        line.insert("uuid".into(), json!(uuid));
        self.shared.write(&Value::Object(line)).await
    }

    /// Text the chat's tool server wants the model to read with the user's next message; taken once.
    pub fn take_context(&self) -> Option<String> {
        self.shared.tools.as_ref().and_then(|server| server.take_context())
    }

    /// Writes a line the CLI waits for, such as the answer to a permission prompt.
    pub async fn reply(&self, line: &Value) -> Result<(), String> {
        self.shared.write(line).await
    }

    /// The id Claude Code gave the user message the UI knows as `message_id`; file checkpoints are keyed by it.
    pub fn checkpoint_id(&self, message_id: &str) -> String {
        locked(&self.shared.checkpoints).get(message_id).cloned().unwrap_or_else(|| message_id.to_owned())
    }

    /// The newest `commands_changed` message, whose commands replace those of `initialize`.
    pub fn latest_commands(&self) -> Option<Value> {
        locked(&self.shared.latest_commands).clone()
    }

    /// Ends the chat: cancels its open prompts and stops the process.
    pub async fn close(&self) {
        if self.shared.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        for (_, handle) in locked(&self.shared.tool_calls).drain() {
            handle.stop();
        }
        for event in self.shared.broker.cancel_chat(&self.shared.chat_id) {
            self.shared.event(event);
        }
        let _ = self.shared.stdin.lock().await.shutdown().await;
        let _ = self.child.lock().await.start_kill();
    }
}

#[cfg(test)]
#[path = "../tests/unit/chat.rs"]
mod tests;
