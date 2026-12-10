//! Turns the `claude` CLI's stream-json messages into timeline events, the same way the Node
//! sidecar's `normalize.ts` does, so the UI receives identical events from either engine.

use std::borrow::Cow;

use serde_json::{Map, Value};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

use crate::events::{EventBase, EventCategory, McpTool, ModelUsageSummary, NamedStatus, PluginRef, SubagentUsage, TimelineEvent};

/// Longest tool result text kept in an event, in UTF-16 code units like the TypeScript original.
pub const MAX_RESULT_CHARS: usize = 20_000;

const SUBAGENT_TOOLS: [&str; 2] = ["Agent", "Task"];
const SKILL_TOOL: &str = "Skill";
const MCP_PREFIX: &str = "mcp__";
const SILENT_TYPES: [&str; 4] = ["tool_progress", "prompt_suggestion", "thinking_tokens", "tool_use_summary"];

type Dict = Map<String, Value>;

/// Where a message comes from: a running session or a stored transcript.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NormalizeSource {
    Live,
    History,
}

/// What `normalize_message` needs besides the message itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NormalizeContext {
    pub source: NormalizeSource,
    /// The timestamp stamped on every event; for history, the message's recorded time.
    pub now: Option<f64>,
}

/// The category-specific fields of a tool call event.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolClass {
    pub category: EventCategory,
    pub mcp: Option<McpTool>,
    pub skill_name: Option<String>,
    pub subagent_type: Option<String>,
}

fn str_or(value: Option<&Value>, fallback: &str) -> String {
    value.and_then(Value::as_str).unwrap_or(fallback).to_owned()
}

fn str_of(value: Option<&Value>) -> String {
    str_or(value, "")
}

fn str_opt(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).map(str::to_owned)
}

fn num(value: Option<&Value>) -> f64 {
    num_opt(value).unwrap_or(0.0)
}

fn num_opt(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64).filter(|number| number.is_finite())
}

fn str_array(value: Option<&Value>) -> Vec<String> {
    value.and_then(Value::as_array).map(|items| items.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default()
}

fn dicts(value: Option<&Value>) -> Vec<&Dict> {
    value.and_then(Value::as_array).map(|items| items.iter().filter_map(Value::as_object).collect()).unwrap_or_default()
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn truncate_utf16(text: &str, limit: usize) -> String {
    let mut used = 0;
    let mut kept = String::new();
    for character in text.chars() {
        used += character.len_utf16();
        if used > limit {
            break;
        }
        kept.push(character);
    }
    kept
}

fn base(id: String, ts: Option<f64>, category: EventCategory, parent_tool_use_id: Option<String>) -> EventBase {
    EventBase { id, ts, category, parent_tool_use_id }
}

/// The epoch milliseconds of a transcript message's RFC 3339 `timestamp`, if it has a valid one.
pub fn recorded_at(message: &Value) -> Option<f64> {
    let text = message.as_object()?.get("timestamp")?.as_str()?;
    let moment = OffsetDateTime::parse(text, &Rfc3339).ok()?;
    Some((moment.unix_timestamp_nanos() / 1_000_000) as f64)
}

/// Sorts a tool call into subagent, skill, MCP or plain tool.
pub fn classify_tool(tool_name: &str, input: &Value) -> ToolClass {
    let fields = input.as_object();
    let field = |name: &str| fields.and_then(|map| map.get(name));
    let mut class = ToolClass { category: EventCategory::Tool, mcp: None, skill_name: None, subagent_type: None };
    if SUBAGENT_TOOLS.contains(&tool_name) {
        class.category = EventCategory::Subagent;
        class.subagent_type = Some(str_or(field("subagent_type"), "general-purpose"));
    } else if tool_name == SKILL_TOOL {
        class.category = EventCategory::Skill;
        class.skill_name = Some(str_or(field("skill"), &str_of(field("command"))));
    } else if let Some(rest) = tool_name.strip_prefix(MCP_PREFIX) {
        let (server, tool) = rest.split_once("__").unwrap_or((rest, ""));
        class.category = EventCategory::Mcp;
        class.mcp = Some(McpTool { server: server.to_owned(), tool: tool.to_owned() });
    }
    class
}

/// Flattens a tool result's content into text; non-text blocks become `[type]`.
pub fn flatten_tool_result(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        Value::Array(blocks) => blocks
            .iter()
            .map(|block| match block.as_object() {
                None => String::new(),
                Some(map) if map.get("type").and_then(Value::as_str) == Some("text") => str_of(map.get("text")),
                Some(map) => format!("[{}]", str_or(map.get("type"), "content")),
            })
            .collect::<Vec<_>>()
            .join("\n"),
        other => other.to_string(),
    }
}

fn blocks_of(message: Option<&Value>) -> Vec<Cow<'_, Dict>> {
    let Some(map) = message.and_then(Value::as_object) else {
        return Vec::new();
    };
    match map.get("content") {
        Some(Value::String(text)) => {
            let mut block = Dict::new();
            block.insert("type".into(), Value::String("text".into()));
            block.insert("text".into(), Value::String(text.clone()));
            vec![Cow::Owned(block)]
        }
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_object).map(Cow::Borrowed).collect(),
        _ => Vec::new(),
    }
}

fn block_type(block: &Dict) -> Option<&str> {
    block.get("type").and_then(Value::as_str)
}

fn normalize_assistant(msg: &Dict, ctx: &NormalizeContext) -> Vec<TimelineEvent> {
    let uuid = str_or(msg.get("uuid"), "assistant");
    let parent = str_opt(msg.get("parent_tool_use_id"));
    let mut events = Vec::new();
    for (index, block) in blocks_of(msg.get("message")).iter().enumerate() {
        let id = format!("{uuid}:{index}");
        let kind = block_type(block);
        let text = str_of(block.get("text"));
        let thinking = str_of(block.get("thinking"));
        if kind == Some("text") && !text.trim().is_empty() {
            events.push(TimelineEvent::AssistantText { base: base(id, ctx.now, EventCategory::Message, parent.clone()), message_id: uuid.clone(), text });
        } else if kind == Some("thinking") && !thinking.trim().is_empty() {
            events.push(TimelineEvent::Thinking { base: base(id, ctx.now, EventCategory::Thinking, parent.clone()), message_id: uuid.clone(), text: thinking });
        } else if kind == Some("tool_use") {
            let tool_name = str_of(block.get("name"));
            let input = block.get("input").cloned().unwrap_or(Value::Null);
            let class = classify_tool(&tool_name, &input);
            events.push(TimelineEvent::ToolCall {
                base: base(id, ctx.now, class.category, parent.clone()),
                tool_use_id: str_of(block.get("id")),
                tool_name,
                input,
                mcp: class.mcp,
                skill_name: class.skill_name,
                subagent_type: class.subagent_type,
            });
        }
    }
    events
}

fn normalize_user(msg: &Dict, ctx: &NormalizeContext) -> Vec<TimelineEvent> {
    let uuid = str_or(msg.get("uuid"), "user");
    let parent = str_opt(msg.get("parent_tool_use_id"));
    let show_text = ctx.source == NormalizeSource::History || parent.is_some();
    let mut events = Vec::new();
    let mut text_parts: Vec<String> = Vec::new();
    let mut attachment_count: u32 = 0;
    for (index, block) in blocks_of(msg.get("message")).iter().enumerate() {
        match block_type(block) {
            Some("tool_result") => {
                let full = flatten_tool_result(block.get("content").unwrap_or(&Value::Null));
                events.push(TimelineEvent::ToolResult {
                    base: base(format!("{uuid}:{index}"), ctx.now, EventCategory::Tool, parent.clone()),
                    tool_use_id: str_of(block.get("tool_use_id")),
                    truncated: utf16_len(&full) > MAX_RESULT_CHARS,
                    content: truncate_utf16(&full, MAX_RESULT_CHARS),
                    is_error: block.get("is_error") == Some(&Value::Bool(true)),
                });
            }
            Some("text") => text_parts.push(str_of(block.get("text"))),
            Some("image" | "document") => attachment_count += 1,
            _ => {}
        }
    }
    let text = text_parts.join("\n").trim().to_owned();
    let synthetic = msg.get("isSynthetic") == Some(&Value::Bool(true));
    if show_text && !synthetic && (!text.is_empty() || attachment_count > 0) {
        events.insert(0, TimelineEvent::UserMessage { base: base(format!("{uuid}:text"), ctx.now, EventCategory::Message, parent), text, attachment_count });
    }
    events
}

fn normalize_stream_event(msg: &Dict, ctx: &NormalizeContext) -> Vec<TimelineEvent> {
    let Some(event) = msg.get("event").and_then(Value::as_object) else {
        return Vec::new();
    };
    if event.get("type").and_then(Value::as_str) != Some("content_block_delta") {
        return Vec::new();
    }
    let Some(delta) = event.get("delta").and_then(Value::as_object) else {
        return Vec::new();
    };
    let (delta_type, category, text) = match delta.get("type").and_then(Value::as_str) {
        Some("text_delta") => ("text", EventCategory::Message, str_of(delta.get("text"))),
        Some("thinking_delta") => ("thinking", EventCategory::Thinking, str_of(delta.get("thinking"))),
        _ => return Vec::new(),
    };
    vec![TimelineEvent::StreamDelta {
        base: base(str_or(msg.get("uuid"), "delta"), ctx.now, category, str_opt(msg.get("parent_tool_use_id"))),
        block_index: num(event.get("index")) as u32,
        delta_type: delta_type.to_owned(),
        text,
    }]
}

fn summarize_model_usage(value: Option<&Value>) -> Dict {
    let mut summary = Dict::new();
    let Some(models) = value.and_then(Value::as_object) else {
        return summary;
    };
    for (model, raw) in models {
        let usage = raw.as_object();
        let field = |name: &str| num(usage.and_then(|map| map.get(name)));
        let entry = ModelUsageSummary {
            input_tokens: field("inputTokens"),
            output_tokens: field("outputTokens"),
            cache_read_input_tokens: field("cacheReadInputTokens"),
            cache_creation_input_tokens: field("cacheCreationInputTokens"),
            cost_usd: field("costUSD"),
            context_window: field("contextWindow"),
        };
        summary.insert(model.clone(), serde_json::to_value(entry).unwrap_or(Value::Null));
    }
    summary
}

fn task_usage(value: Option<&Value>) -> Option<SubagentUsage> {
    let usage = value?.as_object()?;
    Some(SubagentUsage { total_tokens: num(usage.get("total_tokens")), tool_uses: num(usage.get("tool_uses")), duration_ms: num(usage.get("duration_ms")) })
}

fn one_of(value: Option<&Value>, allowed: &[&str]) -> Option<String> {
    value.and_then(Value::as_str).filter(|text| allowed.contains(text)).map(str::to_owned)
}

fn normalize_system(msg: &Dict, ctx: &NormalizeContext) -> Vec<TimelineEvent> {
    let subtype = msg.get("subtype");
    let subtype_text = str_of(subtype);
    let id = str_or(msg.get("uuid"), &format!("system:{subtype_text}"));
    let base_for = |category: EventCategory| base(id.clone(), ctx.now, category, None);
    let notice = |level: &str, text: String| vec![TimelineEvent::Notice { base: base_for(EventCategory::System), level: level.to_owned(), text }];
    match subtype_text.as_str() {
        "init" => vec![TimelineEvent::SystemInit {
            base: base_for(EventCategory::System),
            session_id: str_of(msg.get("session_id")),
            model: str_of(msg.get("model")),
            permission_mode: str_of(msg.get("permissionMode")),
            cwd: str_of(msg.get("cwd")),
            claude_code_version: str_of(msg.get("claude_code_version")),
            auth_source: str_or(msg.get("apiKeySource"), "unknown"),
            output_style: str_of(msg.get("output_style")),
            effort: str_opt(msg.get("effort")),
            tools: str_array(msg.get("tools")),
            slash_commands: str_array(msg.get("slash_commands")),
            terminal_slash_commands: str_array(msg.get("terminal_slash_commands")),
            skills: str_array(msg.get("skills")),
            agents: str_array(msg.get("agents")),
            mcp_servers: dicts(msg.get("mcp_servers")).into_iter().map(|server| NamedStatus { name: str_of(server.get("name")), status: str_of(server.get("status")) }).collect(),
            plugins: dicts(msg.get("plugins")).into_iter().map(|plugin| PluginRef { name: str_of(plugin.get("name")), path: str_of(plugin.get("path")) }).collect(),
        }],
        "compact_boundary" => {
            let meta = msg.get("compact_metadata").and_then(Value::as_object);
            let field = |name: &str| meta.and_then(|map| map.get(name));
            let manual = field("trigger").and_then(Value::as_str) == Some("manual");
            vec![TimelineEvent::Compaction {
                base: base_for(EventCategory::Compaction),
                trigger: if manual { "manual" } else { "auto" }.to_owned(),
                pre_tokens: num(field("pre_tokens")),
                post_tokens: num_opt(field("post_tokens")),
            }]
        }
        "hook_started" | "hook_response" => {
            let finished = subtype_text == "hook_response";
            let outcome = one_of(msg.get("outcome"), &["success", "error", "cancelled"]);
            vec![TimelineEvent::Hook {
                base: base_for(EventCategory::Hook),
                phase: if finished { "finished" } else { "started" }.to_owned(),
                hook_id: str_of(msg.get("hook_id")),
                hook_name: str_of(msg.get("hook_name")),
                hook_event: str_of(msg.get("hook_event")),
                outcome: if finished { outcome } else { None },
                exit_code: num_opt(msg.get("exit_code")).map(|code| code as i64),
                output: str_or(msg.get("output"), &str_of(msg.get("stdout"))),
            }]
        }
        "hook_progress" => Vec::new(),
        "task_started" | "task_progress" | "task_notification" => {
            let finished = subtype_text == "task_notification";
            let status = one_of(msg.get("status"), &["completed", "failed", "stopped"]).unwrap_or_else(|| "running".to_owned());
            let phase = match subtype_text.as_str() {
                "task_notification" => "finished",
                "task_started" => "started",
                _ => "progress",
            };
            vec![TimelineEvent::Subagent {
                base: base_for(EventCategory::Subagent),
                phase: phase.to_owned(),
                task_id: str_of(msg.get("task_id")),
                tool_use_id: str_opt(msg.get("tool_use_id")),
                description: str_of(msg.get("description")),
                subagent_type: str_opt(msg.get("subagent_type")),
                task_type: str_opt(msg.get("task_type")),
                status: if finished { status } else { "running".to_owned() },
                summary: str_opt(msg.get("summary")),
                usage: task_usage(msg.get("usage")),
            }]
        }
        "status" => match msg.get("status") {
            None | Some(Value::Null) => Vec::new(),
            Some(status) => vec![TimelineEvent::Status { base: base_for(EventCategory::System), status: str_or(Some(status), &status.to_string()) }],
        },
        "session_state_changed" => {
            vec![TimelineEvent::SessionState { base: base_for(EventCategory::System), state: one_of(msg.get("state"), &["running", "requires_action"]).unwrap_or_else(|| "idle".to_owned()) }]
        }
        "informational" => {
            let warning = msg.get("level").and_then(Value::as_str) == Some("warning");
            notice(if warning { "warning" } else { "info" }, str_of(msg.get("content")))
        }
        "conversation_reset" => notice("info", "Conversation cleared".to_owned()),
        "local_command_output" => notice("info", str_of(msg.get("content"))),
        _ => vec![TimelineEvent::Raw { base: base_for(EventCategory::System), sdk_type: "system".to_owned(), sdk_subtype: str_opt(subtype) }],
    }
}

fn normalize_result(msg: &Dict, ctx: &NormalizeContext) -> Vec<TimelineEvent> {
    vec![TimelineEvent::Result {
        base: base(str_or(msg.get("uuid"), "result"), ctx.now, EventCategory::Result, None),
        subtype: str_of(msg.get("subtype")),
        is_error: msg.get("is_error") == Some(&Value::Bool(true)),
        duration_ms: num(msg.get("duration_ms")),
        num_turns: num(msg.get("num_turns")),
        estimated_cost_usd: num(msg.get("total_cost_usd")),
        model_usage: summarize_model_usage(msg.get("modelUsage")),
        errors: str_array(msg.get("errors")),
    }]
}

fn normalize_rate_limit(msg: &Dict, ctx: &NormalizeContext) -> Vec<TimelineEvent> {
    let info = msg.get("rate_limit_info").and_then(Value::as_object);
    let field = |name: &str| info.and_then(|map| map.get(name));
    vec![TimelineEvent::RateLimit {
        base: base(str_or(msg.get("uuid"), "rate_limit"), ctx.now, EventCategory::System, None),
        status: one_of(field("status"), &["allowed_warning", "rejected"]).unwrap_or_else(|| "allowed".to_owned()),
        window: str_opt(field("rateLimitType")),
        utilization: num_opt(field("utilization")),
        resets_at: num_opt(field("resetsAt")),
    }]
}

/// Turns one stream-json message (or stored transcript line) into zero or more timeline events.
pub fn normalize_message(message: &Value, ctx: &NormalizeContext) -> Vec<TimelineEvent> {
    let Some(msg) = message.as_object() else {
        return Vec::new();
    };
    let kind = str_of(msg.get("type"));
    match kind.as_str() {
        "assistant" => normalize_assistant(msg, ctx),
        "user" => normalize_user(msg, ctx),
        "stream_event" => normalize_stream_event(msg, ctx),
        "system" => normalize_system(msg, ctx),
        "result" => normalize_result(msg, ctx),
        "rate_limit_event" => normalize_rate_limit(msg, ctx),
        _ if SILENT_TYPES.contains(&kind.as_str()) => Vec::new(),
        _ => vec![TimelineEvent::Raw { base: base(str_or(msg.get("uuid"), &format!("raw:{kind}")), ctx.now, EventCategory::System, None), sdk_type: kind, sdk_subtype: str_opt(msg.get("subtype")) }],
    }
}

#[cfg(test)]
#[path = "../tests/unit/normalize.rs"]
mod tests;
