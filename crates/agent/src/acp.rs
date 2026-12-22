//! The Agent Client Protocol (ACP) as OpenCode speaks it over `opencode acp`: JSON-RPC lines, and the folding of
//! its `session/update` notifications into the same timeline events a Claude Code chat produces.

use std::collections::HashMap;

use base64::Engine as _;
use serde_json::{json, Map, Value};

use crate::chat::Attachment;
use crate::control::{CommandOption, ContextUsage, ModelOption};
use crate::events::{EventBase, EventCategory, ModelUsageSummary, SubagentUsage, TimelineEvent};
use crate::normalize::MAX_RESULT_CHARS;

/// The ACP version CuciCode speaks.
pub const PROTOCOL_VERSION: u64 = 1;
/// The id of the session option that picks the model.
pub const MODEL_OPTION: &str = "model";
/// The id of the session option that picks the agent mode.
pub const MODE_OPTION: &str = "mode";
/// OpenCode's read-only mode, used for the plan permission mode.
pub const PLAN_MODE: &str = "plan";
/// OpenCode's default mode, which may change files.
pub const BUILD_MODE: &str = "build";
/// The notification in which OpenCode reports what a subagent's own session does.
pub const CHILD_UPDATE_METHOD: &str = "opencode/session/child_update";

const PLAN_PERMISSION_MODE: &str = "plan";
const BYPASS_PERMISSION_MODE: &str = "bypassPermissions";
const ACCEPT_EDITS_PERMISSION_MODE: &str = "acceptEdits";
const READ_ONLY_KINDS: [&str; 3] = ["read", "search", "think"];
const EDIT_KINDS: [&str; 3] = ["edit", "delete", "move"];
const PROVIDER_PREFIX: &str = "opencode/";
const PLAN_TOOL: &str = "TodoWrite";
const CHILD_UPDATES_CAPABILITY: &str = "opencode/child-session-updates";
const SUBAGENT_TOOL: &str = "subagent";
const AGENT_TASK: &str = "local_agent";
const ACTIVITY_KEYS: [&str; 7] = ["command", "filePath", "path", "pattern", "url", "query", "description"];
const DEFAULT_TOOL_NAME: &str = "tool";
const TEXT_DELTA: &str = "text";
const THINKING_DELTA: &str = "thinking";
const END_TURN: &str = "end_turn";
const CANCELLED: &str = "cancelled";
const IMAGE_PREFIX: &str = "image/";
const ATTACHMENT_URI_PREFIX: &str = "file:///";

fn now_ms() -> Option<f64> {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().map(|elapsed| elapsed.as_millis() as f64)
}

fn base(id: String, category: EventCategory) -> EventBase {
    EventBase { id, ts: now_ms(), category, parent_tool_use_id: None }
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn number(value: &Value, key: &str) -> f64 {
    value.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

fn truncate(text: &str) -> (String, bool) {
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.len() <= MAX_RESULT_CHARS {
        return (text.to_owned(), false);
    }
    (String::from_utf16_lossy(&units[..MAX_RESULT_CHARS]), true)
}

/// A JSON-RPC request line.
pub fn request(id: u64, method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
}

/// A JSON-RPC notification line, which gets no answer.
pub fn notification(method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "method": method, "params": params })
}

/// The answer to a request the agent sent; `id` is echoed as the agent wrote it.
pub fn response(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

/// The refusal of a request the agent sent.
pub fn error_response(id: &Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// The `initialize` parameters: CuciCode reads and writes no files for the agent and offers no terminal.
pub fn initialize_params(client_version: &str) -> Value {
    json!({
        "protocolVersion": PROTOCOL_VERSION,
        "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false, "_meta": { CHILD_UPDATES_CAPABILITY: true } },
        "clientInfo": { "name": "cucicode", "version": client_version },
    })
}

/// What one line from the agent is.
#[derive(Debug, Clone, PartialEq)]
pub enum AcpIncoming {
    /// The answer to one of CuciCode's requests.
    Response { id: u64, result: Result<Value, String> },
    /// A request the agent waits on, such as a permission prompt.
    Request { id: Value, method: String, params: Value },
    /// A notification, such as `session/update`.
    Notification { method: String, params: Value },
    /// A line that is not JSON-RPC.
    Unparsed(String),
}

/// Reads one line the agent wrote.
pub fn parse_incoming(line: &str) -> AcpIncoming {
    let Ok(message) = serde_json::from_str::<Value>(line) else {
        return AcpIncoming::Unparsed(line.to_owned());
    };
    let method = text(&message, "method");
    let id = message.get("id").filter(|id| !id.is_null()).cloned();
    match (method, id) {
        (Some(method), Some(id)) => AcpIncoming::Request { id, method, params: message.get("params").cloned().unwrap_or(Value::Null) },
        (Some(method), None) => AcpIncoming::Notification { method, params: message.get("params").cloned().unwrap_or(Value::Null) },
        (None, Some(id)) => match id.as_u64() {
            Some(id) => {
                let result = match message.get("error") {
                    Some(error) => Err(text(error, "message").unwrap_or_else(|| error.to_string())),
                    None => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
                };
                AcpIncoming::Response { id, result }
            }
            None => AcpIncoming::Unparsed(line.to_owned()),
        },
        (None, None) => AcpIncoming::Unparsed(line.to_owned()),
    }
}

/// The prompt blocks of a message: attachments first, as the Claude engine sends them, then the text.
pub fn prompt_blocks(text: &str, attachments: &[Attachment]) -> Vec<Value> {
    let mut blocks: Vec<Value> = attachments.iter().map(attachment_block).collect();
    if !text.is_empty() || blocks.is_empty() {
        blocks.push(json!({ "type": "text", "text": text }));
    }
    blocks
}

fn attachment_block(attachment: &Attachment) -> Value {
    if attachment.media_type.starts_with(IMAGE_PREFIX) {
        return json!({ "type": "image", "mimeType": attachment.media_type, "data": attachment.data_base64 });
    }
    let uri = format!("{ATTACHMENT_URI_PREFIX}{}", attachment.name);
    match base64::engine::general_purpose::STANDARD.decode(attachment.data_base64.as_bytes()).ok().and_then(|bytes| String::from_utf8(bytes).ok()) {
        Some(contents) => json!({ "type": "resource", "resource": { "uri": uri, "mimeType": attachment.media_type, "text": contents } }),
        None => json!({ "type": "resource", "resource": { "uri": uri, "mimeType": attachment.media_type, "blob": attachment.data_base64 } }),
    }
}

/// Whether a tool of `kind` runs without asking under `permission_mode`; `None` means the person decides.
pub fn automatic_answer(permission_mode: &str, kind: Option<&str>) -> Option<bool> {
    if permission_mode == BYPASS_PERMISSION_MODE {
        return Some(true);
    }
    let kind = kind?;
    if READ_ONLY_KINDS.contains(&kind) {
        return Some(true);
    }
    if permission_mode == ACCEPT_EDITS_PERMISSION_MODE && EDIT_KINDS.contains(&kind) {
        return Some(true);
    }
    None
}

/// The OpenCode mode a permission mode maps to.
pub fn mode_for(permission_mode: &str) -> &'static str {
    if permission_mode == PLAN_PERMISSION_MODE {
        PLAN_MODE
    } else {
        BUILD_MODE
    }
}

/// The option of a permission prompt that answers it: `allow_always` when remembering, `allow_once`, or `reject_once`.
pub fn chosen_option(options: &[Value], allow: bool, remember: bool) -> Option<String> {
    let kinds: &[&str] = match (allow, remember) {
        (true, true) => &["allow_always", "allow_once"],
        (true, false) => &["allow_once", "allow_always"],
        (false, _) => &["reject_once", "reject_always"],
    };
    kinds.iter().find_map(|kind| options.iter().find(|option| option.get("kind").and_then(Value::as_str) == Some(kind)).and_then(|option| text(option, "optionId")))
}

/// Whether a permission prompt can be answered for good, not just once.
pub fn offers_always(options: &[Value]) -> bool {
    options.iter().any(|option| option.get("kind").and_then(Value::as_str) == Some("allow_always"))
}

/// The answer to `session/request_permission`: a chosen option, or cancelled when none fits.
pub fn permission_outcome(option: Option<String>) -> Value {
    match option {
        Some(option_id) => json!({ "outcome": { "outcome": "selected", "optionId": option_id } }),
        None => json!({ "outcome": { "outcome": CANCELLED } }),
    }
}

/// The values of one select option of a session (`model` or `mode`).
pub fn option_values(config_options: &[Value], option_id: &str) -> Vec<(String, String)> {
    config_options
        .iter()
        .find(|option| option.get("id").and_then(Value::as_str) == Some(option_id))
        .and_then(|option| option.get("options"))
        .and_then(Value::as_array)
        .map(|values| values.iter().filter_map(|value| Some((text(value, "value")?, text(value, "name").unwrap_or_default()))).collect())
        .unwrap_or_default()
}

/// The current value of one select option of a session.
pub fn option_current(config_options: &[Value], option_id: &str) -> Option<String> {
    config_options.iter().find(|option| option.get("id").and_then(Value::as_str) == Some(option_id)).and_then(|option| text(option, "currentValue"))
}

/// The models a session offers, as the model picker lists them.
pub fn models(config_options: &[Value]) -> Vec<ModelOption> {
    option_values(config_options, MODEL_OPTION)
        .into_iter()
        .map(|(value, name)| ModelOption {
            display_name: name.strip_prefix(PROVIDER_PREFIX).map(str::to_owned).unwrap_or(name),
            value,
            description: String::new(),
            effort_levels: Vec::new(),
            resolved_model: None,
        })
        .collect()
}

/// The slash commands of an `available_commands_update`.
pub fn commands(update: &Value) -> Vec<CommandOption> {
    update
        .get("availableCommands")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|command| CommandOption {
                    name: text(command, "name").unwrap_or_default(),
                    description: text(command, "description").unwrap_or_default(),
                    argument_hint: command.get("input").and_then(|input| text(input, "hint")).unwrap_or_default(),
                    builtin: true,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The context use reported by `usage_update`.
pub fn context_usage(used: f64, size: f64) -> ContextUsage {
    let percentage = if size > 0.0 { used / size * 100.0 } else { 0.0 };
    ContextUsage {
        used_tokens: used.max(0.0).round() as u64,
        max_tokens: size.max(0.0).round() as u64,
        percentage,
        categories: Vec::new(),
        mcp_servers: Vec::new(),
        memory_files: Vec::new(),
        skills: Vec::new(),
        agents: Vec::new(),
    }
}

/// The text of a tool call's `content` items.
pub fn tool_content(content: Option<&Value>) -> String {
    let Some(items) = content.and_then(Value::as_array) else {
        return String::new();
    };
    items
        .iter()
        .filter_map(|item| match item.get("type").and_then(Value::as_str) {
            Some("content") => item.get("content").and_then(|block| text(block, "text")),
            Some("diff") => text(item, "path").map(|path| format!("Changed {path}")),
            Some("terminal") => text(item, "terminalId").map(|terminal| format!("Terminal {terminal}")),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn tool_name(tool: &Value) -> String {
    let name = text(tool, "name").or_else(|| text(tool, "kind")).unwrap_or_else(|| DEFAULT_TOOL_NAME.to_owned());
    let mut letters = name.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => name,
    }
}

/// The agent an OpenCode tool call starts, when the call is a subagent.
pub(crate) fn subagent_type(name: &str, input: &Value) -> Option<String> {
    name.eq_ignore_ascii_case(SUBAGENT_TOOL).then(|| text(input, "agent")).flatten()
}

fn activity(name: &str, input: &Value) -> String {
    let target = ACTIVITY_KEYS.iter().find_map(|key| text(input, key)).unwrap_or_default();
    format!("{name} {}", target.lines().next().unwrap_or_default()).trim_end().to_owned()
}

fn nested_under(parent: &str, mut event: TimelineEvent) -> TimelineEvent {
    if let TimelineEvent::StreamDelta { base, .. }
    | TimelineEvent::AssistantText { base, .. }
    | TimelineEvent::Thinking { base, .. }
    | TimelineEvent::ToolCall { base, .. }
    | TimelineEvent::ToolResult { base, .. } = &mut event
    {
        base.parent_tool_use_id = Some(parent.to_owned());
    }
    event
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stream {
    Text,
    Thought,
}

#[derive(Debug, Clone)]
struct OpenMessage {
    id: String,
    stream: Stream,
    text: String,
    chunks: u32,
}

#[derive(Debug, Clone, Default)]
struct ToolState {
    fields: Map<String, Value>,
    shown: bool,
    finished: bool,
    claimed: bool,
}

/// A subagent's own session: its timeline, the tool call that started it and what it used so far.
#[derive(Debug, Default)]
struct ChildSession {
    timeline: AcpTimeline,
    tool_id: Option<String>,
    agent: Option<String>,
    title: String,
    tool_uses: u32,
    started_at: Option<f64>,
    running: bool,
}

impl ChildSession {
    fn event(&self, id: &str, phase: &str, status: &str, description: &str) -> TimelineEvent {
        let duration_ms = self.started_at.zip(now_ms()).map_or(0.0, |(started, now)| (now - started).max(0.0));
        TimelineEvent::Subagent {
            base: base(uuid::Uuid::new_v4().to_string(), EventCategory::Subagent),
            phase: phase.to_owned(),
            task_id: id.to_owned(),
            tool_use_id: self.tool_id.clone(),
            description: description.to_owned(),
            subagent_type: self.agent.clone(),
            task_type: Some(AGENT_TASK.to_owned()),
            status: status.to_owned(),
            summary: None,
            usage: Some(SubagentUsage { total_tokens: self.timeline.usage.used, tool_uses: f64::from(self.tool_uses), duration_ms }),
        }
    }

    fn start(&mut self, id: &str) -> Vec<TimelineEvent> {
        if self.running {
            return Vec::new();
        }
        self.running = true;
        self.started_at = now_ms();
        vec![self.event(id, "started", "running", &self.title)]
    }

    fn nested(&self, id: &str, events: Vec<TimelineEvent>) -> Vec<TimelineEvent> {
        let parent = self.tool_id.as_deref().unwrap_or(id);
        events.into_iter().map(|event| nested_under(parent, event)).collect()
    }

    fn fold(&mut self, id: &str, update: &Value) -> Vec<TimelineEvent> {
        let folded = self.timeline.update(update);
        let mut progress = Vec::new();
        for event in &folded {
            if let TimelineEvent::ToolCall { tool_name, input, .. } = event {
                self.tool_uses += 1;
                progress.push(self.event(id, "progress", "running", &activity(tool_name, input)));
            }
        }
        let mut events = self.nested(id, folded);
        events.extend(progress);
        events
    }

    fn finish(&mut self, id: &str, status: &str) -> Vec<TimelineEvent> {
        if !self.running {
            return Vec::new();
        }
        self.running = false;
        let last = self.timeline.flush();
        let mut events = self.nested(id, last);
        events.push(self.event(id, "finished", status, &self.title));
        events
    }
}

/// What a turn used, from the last `usage_update` and the `session/prompt` answer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TurnUsage {
    pub used: f64,
    pub size: f64,
    pub cost_usd: f64,
}

/// Folds one session's `session/update` notifications into timeline events, keeping the open message and tools.
#[derive(Debug, Default)]
pub struct AcpTimeline {
    message: Option<OpenMessage>,
    tools: HashMap<String, ToolState>,
    plans: u32,
    turn_cost: f64,
    usage: TurnUsage,
    commands: Vec<CommandOption>,
    children: HashMap<String, ChildSession>,
}

impl AcpTimeline {
    /// The context and cost reported last.
    pub fn usage(&self) -> &TurnUsage {
        &self.usage
    }

    /// The slash commands reported last.
    pub fn commands(&self) -> &[CommandOption] {
        &self.commands
    }

    /// Drops the message and tools of a replayed history, keeping the commands and the context use it reported.
    pub fn forget_replay(&mut self) {
        self.message = None;
        self.tools.clear();
        self.children.clear();
    }

    fn claim_subagent_call(&mut self, child_id: &str, title: &str) -> Option<(String, String)> {
        self.tools.iter_mut().filter(|(_, state)| !state.claimed && !state.finished).find_map(|(tool_id, state)| {
            let input = state.fields.get("rawInput")?;
            let agent = subagent_type(state.fields.get("name")?.as_str()?, input)?;
            let wanted = match text(input, "sessionID") {
                Some(session) => session == child_id,
                None => text(input, "description").is_some_and(|description| description == title),
            };
            wanted.then(|| {
                state.claimed = true;
                (tool_id.clone(), agent)
            })
        })
    }

    /// Folds one report about a subagent's session into events nested under the tool call that started it.
    pub fn child_update(&mut self, params: &Value) -> Vec<TimelineEvent> {
        let Some(id) = text(params, "childSessionId") else {
            return Vec::new();
        };
        let title = text(params, "title").unwrap_or_default();
        let status = text(params, "status");
        let starting = matches!(status.as_deref(), Some("created" | "running"));
        let linked = self.children.get(&id).is_some_and(|child| child.tool_id.is_some() && (child.running || !starting));
        let call = if linked {
            None
        } else {
            match text(params, "parentSessionId").and_then(|parent| self.children.get_mut(&parent)) {
                Some(parent) => parent.timeline.claim_subagent_call(&id, &title),
                None => self.claim_subagent_call(&id, &title),
            }
        };
        let child = self.children.entry(id.clone()).or_default();
        if let Some((tool_id, agent)) = call {
            child.tool_id = Some(tool_id);
            child.agent = Some(agent);
        }
        if !title.is_empty() {
            child.title = title;
        }
        match (status.as_deref(), params.get("update")) {
            (Some("created" | "running"), _) => child.start(&id),
            (Some(ended @ ("completed" | "failed")), _) => child.finish(&id, ended),
            (Some(_), _) => child.finish(&id, "stopped"),
            (None, Some(update)) => child.fold(&id, update),
            (None, None) => Vec::new(),
        }
    }

    /// Reports every subagent still running as stopped, for when OpenCode itself is gone.
    pub fn stop_children(&mut self) -> Vec<TimelineEvent> {
        self.children.iter_mut().flat_map(|(id, child)| child.finish(id, "stopped")).collect()
    }

    /// Starts a turn: the cost counted for the result starts again from zero.
    pub fn start_turn(&mut self) {
        self.turn_cost = 0.0;
    }

    fn flush(&mut self) -> Vec<TimelineEvent> {
        let Some(message) = self.message.take() else {
            return Vec::new();
        };
        if message.text.trim().is_empty() {
            return Vec::new();
        }
        let event = match message.stream {
            Stream::Text => TimelineEvent::AssistantText { base: base(message.id.clone(), EventCategory::Message), message_id: message.id, text: message.text },
            Stream::Thought => TimelineEvent::Thinking { base: base(format!("{}:thinking", message.id), EventCategory::Thinking), message_id: message.id, text: message.text },
        };
        vec![event]
    }

    fn chunk(&mut self, update: &Value, stream: Stream) -> Vec<TimelineEvent> {
        let Some(piece) = update.get("content").filter(|content| content.get("type").and_then(Value::as_str) == Some("text")).and_then(|content| text(content, "text")) else {
            return Vec::new();
        };
        let id = text(update, "messageId").unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let mut events = Vec::new();
        if self.message.as_ref().is_none_or(|open| open.id != id || open.stream != stream) {
            events.extend(self.flush());
            self.message = Some(OpenMessage { id: id.clone(), stream, text: String::new(), chunks: 0 });
        }
        if let Some(open) = self.message.as_mut() {
            open.text.push_str(&piece);
            open.chunks += 1;
            let (delta_type, category) = match stream {
                Stream::Text => (TEXT_DELTA, EventCategory::Message),
                Stream::Thought => (THINKING_DELTA, EventCategory::Thinking),
            };
            events.push(TimelineEvent::StreamDelta { base: base(format!("{id}:delta:{}", open.chunks), category), block_index: 0, delta_type: delta_type.to_owned(), text: piece });
        }
        events
    }

    fn tool_events(&mut self, update: &Value) -> Vec<TimelineEvent> {
        let Some(tool_id) = text(update, "toolCallId") else {
            return Vec::new();
        };
        let mut events = self.flush();
        let state = self.tools.entry(tool_id.clone()).or_default();
        if let Some(fields) = update.as_object() {
            for (key, value) in fields {
                if !value.is_null() {
                    state.fields.insert(key.clone(), value.clone());
                }
            }
        }
        let tool = Value::Object(state.fields.clone());
        let status = text(&tool, "status").unwrap_or_default();
        let settled = status == "completed" || status == "failed";
        if !state.shown && (status == "in_progress" || settled) {
            state.shown = true;
            let name = tool_name(&tool);
            let input = tool.get("rawInput").cloned().unwrap_or_else(|| json!({}));
            events.push(TimelineEvent::ToolCall {
                base: base(tool_id.clone(), EventCategory::Tool),
                tool_use_id: tool_id.clone(),
                subagent_type: subagent_type(&name, &input),
                tool_name: name,
                input,
                mcp: None,
                skill_name: None,
            });
        }
        if state.shown && settled && !state.finished {
            state.finished = true;
            let session = tool.get("rawOutput").and_then(|output| output.get("metadata")).and_then(|metadata| text(metadata, "sessionID"));
            if let Some((id, child)) = session.and_then(|id| self.children.get_mut(&id).map(|child| (id, child))) {
                if child.running && child.tool_id.as_deref() != Some(tool_id.as_str()) {
                    child.tool_id = Some(tool_id.clone());
                    child.agent = tool.get("rawInput").and_then(|input| text(input, "agent")).or_else(|| child.agent.take());
                    events.push(child.event(&id, "started", "running", &child.title));
                }
            }
            let (content, truncated) = truncate(&tool_content(tool.get("content")));
            events.push(TimelineEvent::ToolResult { base: base(format!("{tool_id}:result"), EventCategory::Tool), tool_use_id: tool_id, content, is_error: status == "failed", truncated });
        }
        events
    }

    fn plan(&mut self, update: &Value) -> Vec<TimelineEvent> {
        let todos: Vec<Value> = update
            .get("entries")
            .and_then(Value::as_array)
            .map(|entries| {
                entries
                    .iter()
                    .map(|entry| {
                        let content = text(entry, "content").unwrap_or_default();
                        json!({ "content": content, "activeForm": content, "status": text(entry, "status").unwrap_or_default() })
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.plans += 1;
        let tool_id = format!("plan-{}-{}", self.plans, uuid::Uuid::new_v4());
        let mut events = self.flush();
        events.push(TimelineEvent::ToolCall {
            base: base(tool_id.clone(), EventCategory::Tool),
            tool_use_id: tool_id.clone(),
            tool_name: PLAN_TOOL.to_owned(),
            input: json!({ "todos": todos }),
            mcp: None,
            skill_name: None,
            subagent_type: None,
        });
        events.push(TimelineEvent::ToolResult { base: base(format!("{tool_id}:result"), EventCategory::Tool), tool_use_id: tool_id, content: String::new(), is_error: false, truncated: false });
        events
    }

    /// Folds one `session/update` into events.
    pub fn update(&mut self, update: &Value) -> Vec<TimelineEvent> {
        match update.get("sessionUpdate").and_then(Value::as_str) {
            Some("agent_message_chunk") => self.chunk(update, Stream::Text),
            Some("agent_thought_chunk") => self.chunk(update, Stream::Thought),
            Some("tool_call") | Some("tool_call_update") => self.tool_events(update),
            Some("plan") => self.plan(update),
            Some("usage_update") => {
                self.usage.used = number(update, "used");
                self.usage.size = number(update, "size");
                if let Some(cost) = update.get("cost") {
                    let amount = number(cost, "amount");
                    self.turn_cost = amount;
                    self.usage.cost_usd = amount;
                }
                Vec::new()
            }
            Some("available_commands_update") => {
                self.commands = commands(update);
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// Ends a turn with the `session/prompt` answer: the last message, the result and the idle state.
    pub fn finish(&mut self, answer: Result<&Value, &str>, model: Option<&str>, duration_ms: f64) -> Vec<TimelineEvent> {
        let mut events = self.flush();
        let (subtype, is_error, errors, usage) = match answer {
            Ok(result) => {
                let reason = text(result, "stopReason").unwrap_or_else(|| END_TURN.to_owned());
                let usage = result.get("usage").cloned().unwrap_or(Value::Null);
                match reason.as_str() {
                    END_TURN => ("success".to_owned(), false, Vec::new(), usage),
                    CANCELLED => ("interrupted".to_owned(), false, Vec::new(), usage),
                    other => (other.to_owned(), true, vec![other.to_owned()], usage),
                }
            }
            Err(error) => ("error_during_execution".to_owned(), true, vec![error.to_owned()], Value::Null),
        };
        if let Some(error) = errors.first().filter(|_| answer.is_err()) {
            events.push(TimelineEvent::Notice { base: base(uuid::Uuid::new_v4().to_string(), EventCategory::System), level: "error".into(), text: error.clone() });
        }
        let mut model_usage = Map::new();
        if let Some(model) = model {
            let summary = ModelUsageSummary {
                input_tokens: number(&usage, "inputTokens"),
                output_tokens: number(&usage, "outputTokens"),
                cache_read_input_tokens: number(&usage, "cachedReadTokens"),
                cache_creation_input_tokens: number(&usage, "cachedWriteTokens"),
                cost_usd: self.turn_cost,
                context_window: self.usage.size,
            };
            model_usage.insert(model.to_owned(), serde_json::to_value(summary).unwrap_or(Value::Null));
        }
        events.push(TimelineEvent::Result {
            base: base(uuid::Uuid::new_v4().to_string(), EventCategory::Result),
            subtype,
            is_error,
            duration_ms,
            num_turns: 1.0,
            estimated_cost_usd: self.turn_cost,
            model_usage,
            errors,
        });
        events.push(TimelineEvent::SessionState { base: base(uuid::Uuid::new_v4().to_string(), EventCategory::System), state: "idle".into() });
        events
    }
}

#[cfg(test)]
#[path = "../tests/unit/acp.rs"]
mod tests;
