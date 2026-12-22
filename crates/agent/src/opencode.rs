//! One OpenCode chat: `opencode acp` started in the project, driven over the Agent Client Protocol. Its updates become
//! the same timeline events a Claude Code chat produces, and its permission prompts become the same cards, so the
//! app shows both kinds of chat alike. OpenCode's free models are only served to OpenCode itself, which is why the
//! chat runs OpenCode instead of pointing Claude Code at another model.
//!
//! The project's Claude Code setup comes along: memory files, rules, the output style, plugin agents, commands, skills
//! and MCP servers are translated for OpenCode, and Claude Code hooks run around prompts, tool calls and turns.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use cucicode_core::settings::cucicode::{user_settings_path, write_opencode_models, OpenCodeModel};

use crate::acp::{self, AcpIncoming, AcpTimeline};
use crate::chat::{allowed_plugin_env, Attachment, ChatOpen, ChatSend, Emit, CREDENTIAL_OVERRIDES};
use crate::claude_compat::{self, ClaudeSetup, OutputStyle};
use crate::claude_hooks::{self, HookCommand, HookDecision, HookOutcome, POST_TOOL_USE, PRE_TOOL_USE, SESSION_START, STOP, USER_PROMPT_SUBMIT};
use crate::control::ChatInfo;
use crate::events::{EngineMessage, EventBase, EventCategory, NamedStatus, TimelineEvent};
use crate::session::Launcher;
use crate::stop::{kill_tree, prepare_tree_kill};

/// The `provider` of a `chat.open` that runs the chat in OpenCode.
pub const PROVIDER: &str = "opencode";

/// The output style value that means no style.
pub const DEFAULT_STYLE: &str = "default";

/// How many times hook feedback may send the model back to work after one message.
pub const MAX_HOOK_CONTINUATIONS: u32 = 3;

const ACP_ARGUMENT: &str = "acp";
const CONFIG_VARIABLE: &str = "OPENCODE_CONFIG_CONTENT";
const DISABLE_CLAUDE_PROMPT_VARIABLE: &str = "OPENCODE_DISABLE_CLAUDE_CODE_PROMPT";
const OUTPUT_STYLE_SETTING: &str = "outputStyle";
const PROJECT_RULES: &str = ".claude/rules/*.md";
const USER_RULES: &str = "~/.claude/rules/*.md";
const CONTEXT_FOLDER: &str = "cucicode-opencode";
const CONTEXT_EXTENSION: &str = "md";
const OPEN_TIMEOUT: Duration = Duration::from_secs(120);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
const METHOD_NOT_FOUND: i64 = -32601;
const AUTH_SOURCE: &str = "opencode";
const AGENT_NAME: &str = "OpenCode";
const STDERR_TAIL: usize = 20;
const PERMISSION_METHOD: &str = "session/request_permission";
const UPDATE_METHOD: &str = "session/update";
const STARTUP_SOURCE: &str = "startup";
const RESUME_SOURCE: &str = "resume";
const SETTLED_TOOL_STATUSES: [&str; 2] = ["completed", "failed"];
const SLASH: char = '/';
const BUSY_RESTYLE: &str = "Wait for the turn to end before changing the output style";

/// The keychain entry and environment variable that hold the NVIDIA NIM API key.
pub const NIM_KEY_VARIABLE: &str = "NVIDIA_API_KEY";
const NIM_PROVIDER_ID: &str = "nvidia";
const NIM_PROVIDER_NAME: &str = "NVIDIA NIM";
const NIM_PACKAGE: &str = "@ai-sdk/openai-compatible";
const NIM_BASE_URL: &str = "https://integrate.api.nvidia.com/v1";

/// The NVIDIA NIM models offered in OpenCode chats when a NIM key is stored: model id and display name.
pub const NIM_MODELS: [(&str, &str); 7] = [
    ("nvidia/nemotron-3-ultra-550b-a55b", "Nemotron 3 Ultra"),
    ("nvidia/nemotron-3.5-super-vl-120b-a12b", "Nemotron 3.5 Super VL"),
    ("nvidia/nemotron-3.5-lightning-30b-a3b", "Nemotron 3.5 Lightning"),
    ("moonshotai/kimi-k3.1-pro", "Kimi K3.1 Pro"),
    ("mistralai/mistral-large-4-1t-a52b", "Mistral Large 4"),
    ("minimaxai/minimax-m3.1-flash", "MiniMax M3.1 Flash"),
    ("z-ai/glm-5.3-flash", "GLM 5.3 Flash"),
];

/// The OpenCode model name of a NVIDIA NIM model id, as the session's model picker lists it.
pub fn nim_model_value(id: &str) -> String {
    format!("{NIM_PROVIDER_ID}/{id}")
}

/// Whether an OpenCode model name is one of NVIDIA NIM's.
pub fn is_nim_model(model: &str) -> bool {
    model.strip_prefix(NIM_PROVIDER_ID).is_some_and(|rest| rest.starts_with(SLASH))
}

fn remember_models(shared: &Arc<Shared>, options: &[Value]) {
    let models: Vec<OpenCodeModel> = acp::models(options).into_iter().map(|model| OpenCodeModel { value: model.value, name: model.display_name }).collect();
    if models.is_empty() {
        return;
    }
    let shared = Arc::clone(shared);
    tokio::spawn(async move {
        let saved = tokio::task::spawn_blocking(move || user_settings_path().and_then(|path| write_opencode_models(&path, &models))).await;
        if let Ok(Err(error)) = saved {
            shared.log("warn", format!("cannot keep the OpenCode models: {error}"));
        }
    });
}

fn now_ms() -> Option<f64> {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().map(|elapsed| elapsed.as_millis() as f64)
}

fn system_base() -> EventBase {
    EventBase { id: uuid::Uuid::new_v4().to_string(), ts: now_ms(), category: EventCategory::System, parent_tool_use_id: None }
}

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Whether `chat.open` asks for an OpenCode chat.
pub fn wants_opencode(provider: Option<&str>) -> bool {
    provider == Some(PROVIDER)
}

/// The configuration CuciCode gives OpenCode: every tool asks, so CuciCode applies the chat's permission mode and the
/// Claude Code hooks; the project's and the user's Claude Code rules and CuciCode's instruction file load as
/// instructions; plugin agents, commands and skills are offered as OpenCode's own.
pub fn opencode_config(context_file: Option<&Path>, setup: &ClaudeSetup) -> Value {
    let mut instructions = vec![json!(PROJECT_RULES), json!(USER_RULES)];
    if let Some(file) = context_file {
        instructions.push(json!(file.to_string_lossy()));
    }
    let mut config = json!({ "permissions": [{ "action": "*", "resource": "*", "effect": "ask" }], "instructions": instructions });
    if !setup.agents.is_empty() {
        config["agents"] = Value::Object(setup.agents.clone());
    }
    if !setup.commands.is_empty() {
        config["commands"] = Value::Object(setup.commands.clone());
    }
    if !setup.skill_dirs.is_empty() {
        config["skills"] = setup.skill_dirs.iter().map(|directory| json!(directory.to_string_lossy())).collect();
    }
    config
}

/// The OpenCode provider entry for NVIDIA NIM: its OpenAI-compatible endpoint, the key read from the environment by
/// OpenCode itself, and [`NIM_MODELS`].
pub fn nim_provider() -> Value {
    let models: Map<String, Value> = NIM_MODELS.iter().map(|(id, name)| ((*id).to_owned(), json!({ "name": name }))).collect();
    json!({ "npm": NIM_PACKAGE, "name": NIM_PROVIDER_NAME, "options": { "baseURL": NIM_BASE_URL, "apiKey": format!("{{env:{NIM_KEY_VARIABLE}}}") }, "models": models })
}

/// `host` with the NVIDIA NIM key from the OS keychain added when the environment does not already have one.
pub fn with_nim_key(mut host: Vec<(String, String)>) -> Vec<(String, String)> {
    if host.iter().any(|(name, value)| name == NIM_KEY_VARIABLE && !value.is_empty()) {
        return host;
    }
    if let Some(key) = cucicode_core::secrets::get(NIM_KEY_VARIABLE).ok().flatten().filter(|key| !key.is_empty()) {
        host.push((NIM_KEY_VARIABLE.to_owned(), key));
    }
    host
}

/// The environment of the `opencode` process: the host's variables, the chat's and the team plugin's, without the
/// Anthropic credential overrides, so OpenCode uses its own providers, and with CuciCode's configuration. OpenCode's
/// own reading of CLAUDE.md is turned off because CuciCode gives it the memory files the way Claude Code reads them.
pub fn opencode_env(host: impl IntoIterator<Item = (String, String)>, open: &ChatOpen, context_file: Option<&Path>, setup: &ClaudeSetup) -> HashMap<String, String> {
    let mut env: HashMap<String, String> = host.into_iter().collect();
    env.extend(open.env.clone());
    if let Some(orchestration) = &open.orchestration {
        env.extend(allowed_plugin_env(&orchestration.env));
    }
    for name in CREDENTIAL_OVERRIDES {
        env.remove(name);
    }
    env.remove("NODE_OPTIONS");
    let mut config = opencode_config(context_file, setup);
    if env.get(NIM_KEY_VARIABLE).is_some_and(|key| !key.is_empty()) {
        config["provider"] = json!({ NIM_PROVIDER_ID: nim_provider() });
    }
    env.insert(CONFIG_VARIABLE.into(), config.to_string());
    env.insert(DISABLE_CLAUDE_PROMPT_VARIABLE.into(), "1".into());
    env
}

/// The variables a Claude Code hook of the chat sees besides the process's own.
pub fn hook_env(open: &ChatOpen) -> HashMap<String, String> {
    let mut env = open.env.clone();
    if let Some(orchestration) = &open.orchestration {
        env.extend(allowed_plugin_env(&orchestration.env));
    }
    env
}

/// The parts of CuciCode's instruction file for OpenCode.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Instructions {
    pub memory: String,
    pub team_context: Option<String>,
    pub style: Option<OutputStyle>,
    pub session_context: Vec<String>,
}

impl Instructions {
    /// The instruction file's text; empty when there is nothing to say.
    pub fn text(&self) -> String {
        let mut sections: Vec<String> = Vec::new();
        if !self.memory.trim().is_empty() {
            sections.push(self.memory.trim().to_owned());
        }
        if let Some(context) = self.team_context.as_deref().filter(|context| !context.trim().is_empty()) {
            sections.push(context.trim().to_owned());
        }
        if let Some(style) = &self.style {
            sections.push(claude_compat::style_instructions(style));
        }
        if !self.session_context.is_empty() {
            sections.push(format!("# Session start context\n\n{}", self.session_context.join("\n\n")));
        }
        sections.join("\n\n")
    }
}

/// The ids of the output styles a chat offers, `default` first.
pub fn style_ids(styles: &[OutputStyle]) -> Vec<String> {
    std::iter::once(DEFAULT_STYLE.to_owned()).chain(styles.iter().map(OutputStyle::id)).collect()
}

/// The timeline rows of the hooks that ran for `event`: only those that blocked, failed or said something.
pub fn hook_events(event: &str, outcome: &HookOutcome) -> Vec<TimelineEvent> {
    outcome
        .runs
        .iter()
        .filter(|run| run.blocked || run.exit_code != Some(0) || !run.output.trim().is_empty())
        .map(|run| {
            let hook_id = uuid::Uuid::new_v4().to_string();
            TimelineEvent::Hook {
                base: EventBase { id: hook_id.clone(), ts: now_ms(), category: EventCategory::Hook, parent_tool_use_id: None },
                phase: "finished".into(),
                hook_id,
                hook_name: run.command.clone(),
                hook_event: event.to_owned(),
                outcome: Some(if run.exit_code == Some(0) && !run.blocked { "success" } else { "error" }.to_owned()),
                exit_code: run.exit_code.map(i64::from),
                output: run.output.clone(),
            }
        })
        .collect()
}

/// The message that sends hook feedback back to the model after its turn.
pub fn feedback_prompt(feedback: &[String]) -> String {
    format!("Claude Code hooks of this project reported the following after your last turn. Address it before you finish:\n\n{}", feedback.join("\n\n"))
}

/// The prompt blocks of a message, with the waiting context first; slash commands go to OpenCode untouched.
pub fn message_blocks(text: &str, attachments: &[Attachment], context: &[String]) -> Vec<Value> {
    let mut blocks = acp::prompt_blocks(text, attachments);
    if !context.is_empty() && !text.trim_start().starts_with(SLASH) {
        blocks.insert(0, json!({ "type": "text", "text": context.join("\n\n") }));
    }
    blocks
}

fn context_file(chat_id: &str) -> PathBuf {
    let safe: String = chat_id.chars().map(|letter| if letter.is_ascii_alphanumeric() || letter == '-' || letter == '_' { letter } else { '_' }).collect();
    std::env::temp_dir().join(CONTEXT_FOLDER).join(format!("{safe}.{CONTEXT_EXTENSION}"))
}

fn write_context(chat_id: &str, text: &str) -> Result<Option<PathBuf>, String> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let path = context_file(chat_id);
    path.parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&path, text))
        .map(|()| Some(path))
        .map_err(|error| format!("cannot write the instructions for OpenCode: {error}"))
}

fn text_of(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn tool_label(tool: &Value) -> String {
    text_of(tool, "name").or_else(|| text_of(tool, "kind")).unwrap_or_default()
}

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

/// A permission prompt waiting for the person.
#[derive(Debug, Clone)]
struct PendingPrompt {
    rpc_id: Value,
    options: Vec<Value>,
    tool: String,
}

/// What the reader task shares with the chat.
struct Shared {
    chat_id: String,
    cwd: PathBuf,
    emit: Emit,
    stdin: tokio::sync::Mutex<ChildStdin>,
    pending: Pending,
    next_id: AtomicU64,
    session_id: Mutex<Option<String>>,
    timeline: Mutex<AcpTimeline>,
    config_options: Mutex<Vec<Value>>,
    prompts: Mutex<HashMap<String, PendingPrompt>>,
    permission_mode: Mutex<String>,
    replaying: AtomicBool,
    closed: AtomicBool,
    hooks: Vec<HookCommand>,
    hook_env: HashMap<String, String>,
    remembered: Mutex<HashSet<String>>,
    tool_calls: Mutex<HashMap<String, Map<String, Value>>>,
    hook_tasks: Mutex<Vec<JoinHandle<()>>>,
    feedback: Mutex<Vec<String>>,
    waiting_context: Mutex<Vec<String>>,
    interrupted: AtomicBool,
}

impl Shared {
    fn event(&self, event: TimelineEvent) {
        (self.emit)(EngineMessage::Event { chat_id: self.chat_id.clone(), event: Box::new(event) });
    }

    fn events(&self, events: Vec<TimelineEvent>) {
        for event in events {
            self.event(event);
        }
    }

    fn log(&self, level: &str, message: String) {
        (self.emit)(EngineMessage::Log { level: level.to_owned(), message });
    }

    fn notice(&self, level: &str, text: String) {
        self.event(TimelineEvent::Notice { base: system_base(), level: level.to_owned(), text });
    }

    async fn write(&self, value: &Value) -> Result<(), String> {
        let mut line = value.to_string();
        line.push('\n');
        let mut stdin = self.stdin.lock().await;
        stdin.write_all(line.as_bytes()).await.map_err(|error| format!("cannot write to OpenCode: {error}"))?;
        stdin.flush().await.map_err(|error| format!("cannot write to OpenCode: {error}"))
    }

    fn session_id(&self) -> Result<String, String> {
        locked(&self.session_id).clone().ok_or_else(|| "the OpenCode session has not started".to_owned())
    }

    async fn call(&self, method: &str, params: Value, timeout: Option<Duration>) -> Result<Value, String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = oneshot::channel();
        locked(&self.pending).insert(id, sender);
        if let Err(error) = self.write(&acp::request(id, method, params)).await {
            locked(&self.pending).remove(&id);
            return Err(error);
        }
        let answer = match timeout {
            Some(limit) => tokio::time::timeout(limit, receiver).await.map_err(|_| format!("OpenCode did not answer {method} within {}s", limit.as_secs()))?,
            None => receiver.await,
        };
        answer.map_err(|_| format!("OpenCode closed before answering {method}"))?
    }

    async fn run_hooks(&self, event: &str, target: Option<&str>, fields: Value) -> HookOutcome {
        if claude_hooks::matching(&self.hooks, event, target).is_empty() {
            return HookOutcome::default();
        }
        let session_id = locked(&self.session_id).clone().unwrap_or_default();
        let payload = claude_hooks::payload(event, &session_id, &self.cwd, fields);
        let outcome = claude_hooks::run_event(&self.hooks, event, target, &payload, &self.cwd, &self.hook_env).await;
        self.events(hook_events(event, &outcome));
        outcome
    }

    async fn answer_prompt(&self, rpc_id: &Value, options: &[Value], allow: bool) {
        if let Err(error) = self.write(&acp::response(rpc_id, acp::permission_outcome(acp::chosen_option(options, allow, false)))).await {
            self.log("warn", error);
        }
    }

    async fn permission(self: Arc<Self>, rpc_id: Value, params: Value) {
        let tool = params.get("toolCall").cloned().unwrap_or(Value::Null);
        let options: Vec<Value> = params.get("options").and_then(Value::as_array).cloned().unwrap_or_default();
        let kind = text_of(&tool, "kind");
        let raw_input = tool.get("rawInput").cloned().unwrap_or_else(|| json!({}));
        let (claude_name, claude_input) = claude_hooks::claude_tool(&tool_label(&tool), kind.as_deref(), &raw_input);
        let outcome = self.run_hooks(PRE_TOOL_USE, Some(&claude_name), json!({ "tool_name": claude_name, "tool_input": claude_input })).await;
        if outcome.decision == Some(HookDecision::Deny) {
            let reason = outcome.reason.clone().unwrap_or_else(|| "no reason given".to_owned());
            locked(&self.feedback).push(format!(
                "A PreToolUse hook of the project refused this {claude_name} call, so it did not run: {reason}. Do not repeat the same call; find another way that respects the rule, or ask the user."
            ));
        }
        let decision = match outcome.decision {
            Some(HookDecision::Deny) => Some(false),
            Some(HookDecision::Allow) => Some(true),
            Some(HookDecision::Ask) => None,
            None => {
                let mode = locked(&self.permission_mode).clone();
                acp::automatic_answer(&mode, kind.as_deref()).or_else(|| locked(&self.remembered).contains(&claude_name).then_some(true))
            }
        };
        if let Some(allow) = decision {
            self.answer_prompt(&rpc_id, &options, allow).await;
            return;
        }
        let request_id = uuid::Uuid::new_v4().to_string();
        locked(&self.prompts).insert(request_id.clone(), PendingPrompt { rpc_id, options, tool: claude_name });
        self.event(TimelineEvent::PermissionRequest {
            base: EventBase { id: request_id.clone(), ts: now_ms(), category: EventCategory::Permission, parent_tool_use_id: None },
            request_id,
            tool_name: tool_label(&tool),
            input: raw_input,
            title: text_of(&tool, "title"),
            description: outcome.reason,
            can_remember: true,
        });
    }

    fn resolved(&self, request_id: &str, outcome: &str) {
        self.event(TimelineEvent::PermissionResolved {
            base: EventBase { id: format!("{request_id}:resolved"), ts: now_ms(), category: EventCategory::Permission, parent_tool_use_id: None },
            request_id: request_id.to_owned(),
            outcome: outcome.to_owned(),
        });
    }

    async fn cancel_prompts(&self) {
        let prompts: Vec<(String, PendingPrompt)> = locked(&self.prompts).drain().collect();
        for (request_id, prompt) in prompts {
            if let Err(error) = self.write(&acp::response(&prompt.rpc_id, acp::permission_outcome(None))).await {
                self.log("debug", error);
            }
            self.resolved(&request_id, "cancelled");
        }
    }

    fn track_tool(self: &Arc<Self>, update: &Value) {
        let kind = update.get("sessionUpdate").and_then(Value::as_str);
        if !matches!(kind, Some("tool_call" | "tool_call_update")) {
            return;
        }
        let Some(tool_id) = text_of(update, "toolCallId") else {
            return;
        };
        let merged = {
            let mut calls = locked(&self.tool_calls);
            let entry = calls.entry(tool_id.clone()).or_default();
            if let Some(fields) = update.as_object() {
                entry.extend(fields.iter().filter(|(_, value)| !value.is_null()).map(|(key, value)| (key.clone(), value.clone())));
            }
            Value::Object(entry.clone())
        };
        let settled = merged.get("status").and_then(Value::as_str).is_some_and(|status| SETTLED_TOOL_STATUSES.contains(&status));
        if !settled {
            return;
        }
        locked(&self.tool_calls).remove(&tool_id);
        if self.replaying.load(Ordering::SeqCst) {
            return;
        }
        let raw_input = merged.get("rawInput").cloned().unwrap_or_else(|| json!({}));
        let (claude_name, claude_input) = claude_hooks::claude_tool(&tool_label(&merged), merged.get("kind").and_then(Value::as_str), &raw_input);
        if claude_hooks::matching(&self.hooks, POST_TOOL_USE, Some(&claude_name)).is_empty() {
            return;
        }
        let output = acp::tool_content(merged.get("content"));
        let shared = Arc::clone(self);
        let task = tokio::spawn(async move {
            let fields = json!({ "tool_name": claude_name, "tool_input": claude_input, "tool_response": { "output": output } });
            let outcome = shared.run_hooks(POST_TOOL_USE, Some(&claude_name), fields).await;
            let mut feedback = locked(&shared.feedback);
            feedback.extend(outcome.block.map(|reason| format!("A PostToolUse hook on {claude_name} said: {reason}")));
            feedback.extend(outcome.context);
        });
        locked(&self.hook_tasks).push(task);
    }

    async fn settle_hooks(&self) {
        let tasks: Vec<JoinHandle<()>> = locked(&self.hook_tasks).drain(..).collect();
        for task in tasks {
            let _ = task.await;
        }
    }

    async fn handle(self: &Arc<Self>, incoming: AcpIncoming) {
        match incoming {
            AcpIncoming::Response { id, result } => {
                if let Some(reply) = locked(&self.pending).remove(&id) {
                    let _ = reply.send(result);
                }
            }
            AcpIncoming::Request { id, method, params } => {
                if method == PERMISSION_METHOD {
                    tokio::spawn(Arc::clone(self).permission(id, params));
                    return;
                }
                if let Err(error) = self.write(&acp::error_response(&id, METHOD_NOT_FOUND, &format!("CuciCode does not handle {method}"))).await {
                    self.log("warn", error);
                }
            }
            AcpIncoming::Notification { method, params } => {
                if method == acp::CHILD_UPDATE_METHOD {
                    if let Some(update) = params.get("update") {
                        self.track_tool(update);
                    }
                    let events = locked(&self.timeline).child_update(&params);
                    if !self.replaying.load(Ordering::SeqCst) {
                        self.events(events);
                    }
                    return;
                }
                if method != UPDATE_METHOD {
                    return;
                }
                let Some(update) = params.get("update") else {
                    return;
                };
                if update.get("sessionUpdate").and_then(Value::as_str) == Some("config_option_update") {
                    if let Some(options) = update.get("configOptions").and_then(Value::as_array) {
                        *locked(&self.config_options) = options.clone();
                    }
                }
                self.track_tool(update);
                let events = locked(&self.timeline).update(update);
                if !self.replaying.load(Ordering::SeqCst) {
                    self.events(events);
                }
            }
            AcpIncoming::Unparsed(line) => self.log("debug", format!("[{}] {line}", self.chat_id)),
        }
    }

    async fn prepare(&self, message: &ChatSend) -> Option<Vec<Value>> {
        let outcome = self.run_hooks(USER_PROMPT_SUBMIT, None, json!({ "prompt": message.text })).await;
        if let Some(reason) = outcome.block {
            self.notice("error", format!("A UserPromptSubmit hook blocked this message: {reason}"));
            return None;
        }
        let slash = message.text.trim_start().starts_with(SLASH);
        let mut context: Vec<String> = if slash { Vec::new() } else { std::mem::take(&mut *locked(&self.waiting_context)) };
        context.extend(outcome.context);
        Some(message_blocks(&message.text, &message.attachments, &context))
    }

    async fn turn(&self, session_id: &str, message: &ChatSend) {
        self.event(TimelineEvent::SessionState { base: system_base(), state: "running".into() });
        self.interrupted.store(false, Ordering::SeqCst);
        let Some(mut blocks) = self.prepare(message).await else {
            self.event(TimelineEvent::SessionState { base: system_base(), state: "idle".into() });
            return;
        };
        for round in 0..=MAX_HOOK_CONTINUATIONS {
            locked(&self.timeline).start_turn();
            let started = Instant::now();
            let answer = self.call("session/prompt", json!({ "sessionId": session_id, "prompt": blocks }), None).await;
            let model = acp::option_current(&locked(&self.config_options), acp::MODEL_OPTION);
            let duration_ms = started.elapsed().as_millis() as f64;
            let events = locked(&self.timeline).finish(answer.as_ref().map_err(String::as_str), model.as_deref(), duration_ms);
            self.events(events);
            self.settle_hooks().await;
            if self.interrupted.load(Ordering::SeqCst) || self.closed.load(Ordering::SeqCst) {
                locked(&self.feedback).clear();
                return;
            }
            let stop = self.run_hooks(STOP, None, json!({ "stop_hook_active": round > 0 })).await;
            locked(&self.feedback).extend(stop.block);
            let feedback = std::mem::take(&mut *locked(&self.feedback));
            if feedback.is_empty() {
                return;
            }
            if round == MAX_HOOK_CONTINUATIONS {
                self.notice("warning", format!("Hooks still had feedback after {MAX_HOOK_CONTINUATIONS} rounds; it was not sent: {}", feedback.join(" | ")));
                return;
            }
            self.notice("info", "Hook feedback went back to the model.".to_owned());
            self.event(TimelineEvent::SessionState { base: system_base(), state: "running".into() });
            blocks = vec![json!({ "type": "text", "text": feedback_prompt(&feedback) })];
        }
    }
}

/// A running OpenCode chat.
pub struct OpenCodeChat {
    shared: Arc<Shared>,
    child: tokio::sync::Mutex<Child>,
    turn: Arc<tokio::sync::Mutex<()>>,
    context_file: Option<PathBuf>,
    agent_version: String,
    open: ChatOpen,
    styles: Vec<String>,
    style: String,
}

impl OpenCodeChat {
    /// Starts `opencode acp` for `open`, opens or loads its session and announces it with a `system_init` event.
    /// `extra_mcp_servers` are offered besides the project's own, such as CuciCode's pipeline tools.
    pub async fn start(launcher: &Launcher, open: &ChatOpen, host_env: impl IntoIterator<Item = (String, String)>, emit: Emit, extra_mcp_servers: Vec<Value>) -> Result<Self, String> {
        let host_env: Vec<(String, String)> = host_env.into_iter().collect();
        let host_env = tokio::task::spawn_blocking(move || with_nim_key(host_env)).await.map_err(|error| format!("cannot read the stored keys: {error}"))?;
        let project = open.cwd.clone();
        let hooks_env = hook_env(open);
        let lookup_env = hooks_env.clone();
        let setup = tokio::task::spawn_blocking(move || claude_compat::load_setup(&project, &lookup_env)).await.map_err(|error| format!("cannot read the Claude Code setup: {error}"))?;
        for problem in &setup.problems {
            emit(EngineMessage::Log { level: "debug".into(), message: format!("[{}] {problem}", open.chat_id) });
        }
        let chosen_style = open.settings.as_ref().and_then(|settings| settings.get(OUTPUT_STYLE_SETTING)).and_then(Value::as_str).or(setup.default_output_style.as_deref());
        let style = chosen_style.and_then(|wanted| claude_compat::find_style(&setup.output_styles, wanted)).cloned();
        let source = if open.resume.as_deref().is_some_and(|id| !id.is_empty()) { RESUME_SOURCE } else { STARTUP_SOURCE };
        let session_hint = open.resume.clone().unwrap_or_else(|| open.chat_id.clone());
        let start_payload = claude_hooks::payload(SESSION_START, &session_hint, &open.cwd, json!({ "source": source }));
        let started = claude_hooks::run_event(&setup.hooks, SESSION_START, Some(source), &start_payload, &open.cwd, &hooks_env).await;
        for event in hook_events(SESSION_START, &started) {
            emit(EngineMessage::Event { chat_id: open.chat_id.clone(), event: Box::new(event) });
        }
        let instructions = Instructions {
            memory: setup.memory.clone(),
            team_context: open.orchestration.as_ref().and_then(|orchestration| orchestration.context.clone()).filter(|_| !open.lean),
            style: style.clone(),
            session_context: started.context,
        };
        let context_file = match write_context(&open.chat_id, &instructions.text()) {
            Ok(file) => file,
            Err(error) => {
                emit(EngineMessage::Log { level: "warn".into(), message: error });
                None
            }
        };
        let mut command = Command::new(&launcher.program);
        command
            .args(&launcher.args)
            .arg(ACP_ARGUMENT)
            .current_dir(&open.cwd)
            .env_clear()
            .envs(opencode_env(host_env, open, context_file.as_deref(), &setup))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        prepare_tree_kill(&mut command);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn().map_err(|error| format!("cannot start OpenCode ({}): {error}. Install it with `npm install -g opencode-ai`.", launcher.program.to_string_lossy()))?;
        let stdin = child.stdin.take().ok_or("OpenCode has no stdin")?;
        let stdout = child.stdout.take().ok_or("OpenCode has no stdout")?;
        let stderr = child.stderr.take().ok_or("OpenCode has no stderr")?;
        let shared = Arc::new(Shared {
            chat_id: open.chat_id.clone(),
            cwd: open.cwd.clone(),
            emit,
            stdin: tokio::sync::Mutex::new(stdin),
            pending: Arc::default(),
            next_id: AtomicU64::new(1),
            session_id: Mutex::default(),
            timeline: Mutex::default(),
            config_options: Mutex::default(),
            prompts: Mutex::default(),
            permission_mode: Mutex::new(open.permission_mode.clone().unwrap_or_default()),
            replaying: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            hooks: setup.hooks.clone(),
            hook_env: hooks_env,
            remembered: Mutex::default(),
            tool_calls: Mutex::default(),
            hook_tasks: Mutex::default(),
            feedback: Mutex::default(),
            waiting_context: Mutex::new(open.handoff.clone().filter(|handoff| !handoff.trim().is_empty()).into_iter().collect()),
            interrupted: AtomicBool::new(false),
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
                    reader.handle(acp::parse_incoming(&line)).await;
                }
            }
            for (_, reply) in locked(&reader.pending).drain() {
                let _ = reply.send(Err("OpenCode exited".into()));
            }
            if !reader.closed.load(Ordering::SeqCst) {
                let detail = locked(&tail).iter().cloned().collect::<Vec<_>>().join("\n");
                let text = if detail.trim().is_empty() { "OpenCode exited".to_owned() } else { format!("OpenCode exited: {detail}") };
                reader.notice("error", text);
            }
            let stopped = locked(&reader.timeline).stop_children();
            reader.events(stopped);
            reader.event(TimelineEvent::SessionState { base: system_base(), state: "idle".into() });
        });
        let mut mcp_servers = setup.mcp_servers.clone();
        mcp_servers.extend(extra_mcp_servers);
        let chat = Self {
            shared,
            child: tokio::sync::Mutex::new(child),
            turn: Arc::default(),
            context_file,
            agent_version: String::new(),
            open: open.clone(),
            styles: style_ids(&setup.output_styles),
            style: style.as_ref().map_or_else(|| DEFAULT_STYLE.to_owned(), OutputStyle::id),
        };
        match chat.handshake(open, &mcp_servers).await {
            Ok(version) => Ok(Self { agent_version: version, ..chat }),
            Err(error) => {
                chat.close().await;
                Err(error)
            }
        }
    }

    async fn handshake(&self, open: &ChatOpen, mcp_servers: &[Value]) -> Result<String, String> {
        let shared = &self.shared;
        let initialized = shared.call("initialize", acp::initialize_params(env!("CARGO_PKG_VERSION")), Some(OPEN_TIMEOUT)).await?;
        let version = initialized.get("agentInfo").and_then(|info| info.get("version")).and_then(Value::as_str).unwrap_or_default().to_owned();
        let cwd = open.cwd.to_string_lossy().into_owned();
        let session = match open.resume.as_deref().filter(|id| !id.is_empty()) {
            Some(session_id) => {
                shared.replaying.store(true, Ordering::SeqCst);
                let loaded = shared.call("session/load", json!({ "sessionId": session_id, "cwd": cwd, "mcpServers": mcp_servers }), Some(OPEN_TIMEOUT)).await;
                shared.replaying.store(false, Ordering::SeqCst);
                locked(&shared.timeline).forget_replay();
                let mut loaded = loaded?;
                if let Some(fields) = loaded.as_object_mut() {
                    fields.insert("sessionId".into(), json!(session_id));
                }
                loaded
            }
            None => shared.call("session/new", json!({ "cwd": cwd, "mcpServers": mcp_servers }), Some(OPEN_TIMEOUT)).await?,
        };
        let session_id = session.get("sessionId").and_then(Value::as_str).ok_or("OpenCode did not start a session")?.to_owned();
        locked(&shared.session_id).replace(session_id.clone());
        if let Some(options) = session.get("configOptions").and_then(Value::as_array) {
            *locked(&shared.config_options) = options.clone();
            remember_models(shared, options);
        }
        if let Some(model) = open.model.as_deref().filter(|model| !model.is_empty()) {
            if let Err(error) = self.set_model(model).await {
                shared.log("warn", format!("[{}] {error}", shared.chat_id));
            }
        }
        let mode = open.permission_mode.clone().unwrap_or_default();
        if acp::mode_for(&mode) != acp::BUILD_MODE {
            self.set_option(acp::MODE_OPTION, acp::mode_for(&mode)).await?;
        }
        let options = locked(&shared.config_options).clone();
        shared.event(TimelineEvent::SystemInit {
            base: system_base(),
            session_id,
            model: acp::option_current(&options, acp::MODEL_OPTION).unwrap_or_default(),
            permission_mode: mode,
            cwd,
            claude_code_version: format!("{AGENT_NAME} {version}"),
            auth_source: AUTH_SOURCE.to_owned(),
            output_style: self.style.clone(),
            effort: None,
            tools: Vec::new(),
            slash_commands: locked(&shared.timeline).commands().iter().map(|command| command.name.clone()).collect(),
            terminal_slash_commands: Vec::new(),
            skills: Vec::new(),
            agents: Vec::new(),
            mcp_servers: mcp_servers.iter().filter_map(|server| text_of(server, "name")).map(|name| NamedStatus { name, status: "connected".into() }).collect(),
            plugins: Vec::new(),
        });
        Ok(version)
    }

    async fn set_option(&self, option_id: &str, value: &str) -> Result<(), String> {
        let session_id = self.shared.session_id()?;
        let answer = self.shared.call("session/set_config_option", json!({ "sessionId": session_id, "configId": option_id, "value": value }), Some(REQUEST_TIMEOUT)).await?;
        if let Some(options) = answer.get("configOptions").and_then(Value::as_array) {
            *locked(&self.shared.config_options) = options.clone();
        }
        Ok(())
    }

    /// Switches the model; only the models this session lists are accepted.
    pub async fn set_model(&self, model: &str) -> Result<(), String> {
        let known = acp::option_values(&locked(&self.shared.config_options), acp::MODEL_OPTION).iter().any(|(value, _)| value == model);
        if !known {
            return Err(format!("OpenCode does not offer the model {model}"));
        }
        self.set_option(acp::MODEL_OPTION, model).await
    }

    /// Makes `agent` answer the next messages; only the agents this session lists are accepted.
    pub async fn set_agent(&self, agent: &str) -> Result<(), String> {
        let known = acp::option_values(&locked(&self.shared.config_options), acp::MODE_OPTION).iter().any(|(value, _)| value == agent);
        if !known {
            return Err(format!("OpenCode does not offer the agent {agent}"));
        }
        self.set_option(acp::MODE_OPTION, agent).await
    }

    /// Switches the permission mode: plan is OpenCode's read-only mode, the others decide which prompts answer themselves.
    pub async fn set_permission_mode(&self, mode: &str) -> Result<(), String> {
        let previous = std::mem::replace(&mut *locked(&self.shared.permission_mode), mode.to_owned());
        if acp::mode_for(&previous) != acp::mode_for(mode) {
            self.set_option(acp::MODE_OPTION, acp::mode_for(mode)).await?;
        }
        Ok(())
    }

    /// Sends a user message; a message sent while a turn runs waits for it to end. Hooks run around the turn, and
    /// their feedback sends the model back to work, a few times at most.
    pub async fn send(&self, message: &ChatSend) -> Result<(), String> {
        let session_id = self.shared.session_id()?;
        self.shared.event(TimelineEvent::UserMessage {
            base: EventBase { id: uuid::Uuid::new_v4().to_string(), ts: now_ms(), category: EventCategory::Message, parent_tool_use_id: None },
            text: message.text.clone(),
            attachment_count: u32::try_from(message.attachments.len()).unwrap_or(u32::MAX),
        });
        let shared = Arc::clone(&self.shared);
        let turn = Arc::clone(&self.turn);
        let message = message.clone();
        tokio::spawn(async move {
            let _running = turn.lock().await;
            if shared.closed.load(Ordering::SeqCst) {
                return;
            }
            shared.turn(&session_id, &message).await;
        });
        Ok(())
    }

    /// Adds text the model reads with the next message, such as the pipeline tools' context.
    pub fn add_context(&self, text: String) {
        if !text.trim().is_empty() {
            locked(&self.shared.waiting_context).push(text);
        }
    }

    /// Stops the running turn; OpenCode answers the open prompt with `cancelled`.
    pub async fn interrupt(&self) -> Result<(), String> {
        let session_id = self.shared.session_id()?;
        self.shared.interrupted.store(true, Ordering::SeqCst);
        self.shared.cancel_prompts().await;
        self.shared.write(&acp::notification("session/cancel", json!({ "sessionId": session_id }))).await
    }

    /// Whether `request_id` is a prompt of this chat that waits for the person.
    pub fn has_permission(&self, request_id: &str) -> bool {
        locked(&self.shared.prompts).contains_key(request_id)
    }

    /// Answers a permission prompt and closes its card. "Remember" is kept by CuciCode, not OpenCode, so every later
    /// call of the tool still passes the hooks.
    pub async fn respond(&self, request_id: &str, allow: bool, remember: bool) -> Result<(), String> {
        let prompt = locked(&self.shared.prompts).remove(request_id).ok_or_else(|| format!("no pending permission request {request_id}"))?;
        if allow && remember {
            locked(&self.shared.remembered).insert(prompt.tool.clone());
        }
        self.shared.answer_prompt(&prompt.rpc_id, &prompt.options, allow).await;
        self.shared.resolved(request_id, if allow { "allowed" } else { "denied" });
        Ok(())
    }

    /// Whether a turn is running or waiting.
    pub fn is_busy(&self) -> bool {
        self.turn.try_lock().is_err()
    }

    /// The parameters that open this chat again on the same session, with the model and permission mode in use now.
    pub fn reopen_params(&self) -> Result<ChatOpen, String> {
        let mut open = self.open.clone();
        open.resume = Some(self.shared.session_id()?);
        open.handoff = None;
        open.model = acp::option_current(&locked(&self.shared.config_options), acp::MODEL_OPTION).or(open.model);
        open.permission_mode = Some(locked(&self.shared.permission_mode).clone());
        Ok(open)
    }

    /// Stores `style` as the project's output style, in the same personal settings file Claude Code writes, so both
    /// providers answer in it; the chat must be opened again to use it.
    pub async fn save_style(&self, style: &str) -> Result<(), String> {
        if self.is_busy() {
            return Err(BUSY_RESTYLE.to_owned());
        }
        let project = self.open.cwd.clone();
        let value = (style != DEFAULT_STYLE).then(|| json!(style));
        tokio::task::spawn_blocking(move || {
            use cucicode_core::settings::claude::{set_value, Scope, SettingsLocations};
            let locations = SettingsLocations::system().map_err(|error| error.to_string())?;
            set_value(&locations, Scope::Local, Some(&project), OUTPUT_STYLE_SETTING, value).map_err(|error| error.to_string())
        })
        .await
        .map_err(|error| format!("cannot save the output style: {error}"))?
    }

    /// The models, commands, styles and context use the chat header and menus show.
    pub fn info(&self) -> ChatInfo {
        let options = locked(&self.shared.config_options).clone();
        let timeline = locked(&self.shared.timeline);
        let usage = timeline.usage();
        ChatInfo {
            models: acp::models(&options),
            commands: timeline.commands().to_vec(),
            subscription_type: None,
            auth_source: Some(AUTH_SOURCE.to_owned()),
            context: (usage.size > 0.0).then(|| acp::context_usage(usage.used, usage.size)),
            mcp_servers: Vec::new(),
            output_style: Some(self.style.clone()),
            output_styles: self.styles.clone(),
        }
    }

    /// The OpenCode version that runs the chat.
    pub fn agent_version(&self) -> &str {
        &self.agent_version
    }

    /// Ends the chat: cancels its open prompts and stops OpenCode with every process it started.
    pub async fn close(&self) {
        if self.shared.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        for (request_id, _) in locked(&self.shared.prompts).drain().collect::<Vec<_>>() {
            self.shared.resolved(&request_id, "cancelled");
        }
        let _ = self.shared.stdin.lock().await.shutdown().await;
        kill_tree(&mut *self.child.lock().await).await;
        if let Some(file) = &self.context_file {
            let _ = std::fs::remove_file(file);
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/opencode.rs"]
mod tests;
