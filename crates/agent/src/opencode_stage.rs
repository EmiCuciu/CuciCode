//! A pipeline stage run by OpenCode instead of Claude Code, for projects whose chats use OpenCode's free models. The
//! stage drives an [`OpenCodeChat`] with one message: tool calls and the session id reach the host as they do for a
//! Claude Code stage, permission prompts go to the stage's permission handler, and the structured result is read from
//! the JSON block the model is asked to end its reply with.

use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Map, Value};
use tokio::sync::mpsc;

use crate::chat::{ChatOpen, ChatSend, Emit};
use crate::claude_hooks;
use crate::events::{EngineMessage, TimelineEvent};
use crate::opencode::{OpenCodeChat, PROVIDER};
use crate::session::Launcher;
use crate::stage::{StageHooks, StageOutcome, StageRequest};
use crate::stop::StopSignal;

const EDIT_TOOLS: [&str; 4] = ["Edit", "Write", "MultiEdit", "NotebookEdit"];
const PROVIDER_PREFIX: &str = "opencode/";
const AGENTS_DIR: &str = "agents";
const AGENT_EXTENSION: &str = "md";
const FRONTMATTER_FENCE: &str = "---";
const JSON_FENCE: &str = "```json";
const FENCE: &str = "```";
const READ_ONLY_REFUSAL: &str = "This stage may only read files.";
const NO_APPROVER: &str = "No one is there to approve this tool call.";

/// Whether a stage request runs in OpenCode.
pub fn wants_opencode(request: &StageRequest) -> bool {
    request.provider.as_deref() == Some(PROVIDER)
}

/// The OpenCode model of a stage: only OpenCode's own model names are kept; a Claude model name falls back to the
/// session's default.
pub fn stage_model(model: Option<&str>) -> Option<String> {
    model.filter(|model| model.starts_with(PROVIDER_PREFIX)).map(str::to_owned)
}

/// The OpenCode agent id of a Claude Code agent name such as `kit:planner`.
pub fn agent_id(agent: &str) -> String {
    agent.replace(':', "/")
}

/// The stage's prompt for OpenCode: the agent's instructions first when OpenCode does not know the agent, and the
/// result schema last.
pub fn stage_prompt(prompt: &str, agent_body: Option<&str>, schema: Option<&Value>) -> String {
    let mut parts = Vec::new();
    if let Some(body) = agent_body.filter(|body| !body.trim().is_empty()) {
        parts.push(format!("Work as this agent:\n\n{}", body.trim()));
    }
    parts.push(prompt.to_owned());
    if let Some(schema) = schema {
        parts.push(format!("When you are done, end your reply with one JSON object that matches this JSON schema, in a ```json block, and nothing after it:\n\n{schema}"));
    }
    parts.join("\n\n")
}

/// The JSON object in the last ```json block of a reply.
pub fn structured_result(reply: &str) -> Option<Map<String, Value>> {
    let start = reply.rfind(JSON_FENCE)? + JSON_FENCE.len();
    let rest = &reply[start..];
    let end = rest.find(FENCE).unwrap_or(rest.len());
    serde_json::from_str::<Value>(rest[..end].trim()).ok()?.as_object().cloned()
}

fn agent_body(plugin_dir: Option<&Path>, agent: &str) -> Option<String> {
    let local = agent.rsplit(':').next().unwrap_or(agent);
    let text = std::fs::read_to_string(plugin_dir?.join(AGENTS_DIR).join(format!("{local}.{AGENT_EXTENSION}"))).ok()?;
    let body = match text.trim_start().strip_prefix(FRONTMATTER_FENCE) {
        Some(rest) => rest.split_once(&format!("\n{FRONTMATTER_FENCE}")).map_or(rest, |(_, body)| body),
        None => &text,
    };
    Some(body.trim().to_owned())
}

fn failed(report: impl Into<String>, session_id: Option<String>) -> StageOutcome {
    StageOutcome { ok: false, report: report.into(), result: None, session_id, turns: 0, cost: 0.0 }
}

/// Runs one stage in OpenCode to its result. Never fails: a stage that could not start or ended without a result is a
/// failed outcome with the reason as its report.
pub async fn run_opencode_stage(launcher: &Launcher, request: &StageRequest, hooks: &StageHooks, stop: &StopSignal) -> StageOutcome {
    let (sender, mut events) = mpsc::unbounded_channel::<EngineMessage>();
    let emit: Emit = Arc::new(move |message| {
        let _ = sender.send(message);
    });
    let open = ChatOpen {
        chat_id: format!("stage-{}", uuid::Uuid::new_v4()),
        cwd: request.cwd.clone(),
        resume: request.resume.clone().filter(|id| crate::opencode_sessions::is_opencode_session(id)),
        model: stage_model(request.model.as_deref()),
        permission_mode: Some("default".to_owned()),
        env: request.env.clone(),
        lean: true,
        provider: Some(PROVIDER.to_owned()),
        ..ChatOpen::default()
    };
    let host: Vec<(String, String)> = std::env::vars().collect();
    let chat = match OpenCodeChat::start(launcher, &open, host, emit, Vec::new()).await {
        Ok(chat) => chat,
        Err(error) => return failed(error, None),
    };
    let mut unknown_agent = None;
    if let Some(agent) = request.agent.as_deref() {
        if chat.set_agent(&agent_id(agent)).await.is_err() {
            unknown_agent = agent_body(request.plugin_dir.as_deref(), agent);
        }
    }
    let prompt = stage_prompt(&request.prompt, unknown_agent.as_deref(), request.json_schema.as_ref());
    if let Err(error) = chat.send(&ChatSend { chat_id: open.chat_id.clone(), text: prompt, ..ChatSend::default() }).await {
        chat.close().await;
        return failed(error, None);
    }
    let mut session_id: Option<String> = None;
    let mut reply = String::new();
    let outcome = loop {
        let message = tokio::select! {
            message = events.recv() => message,
            () = stop.stopped() => {
                let _ = chat.interrupt().await;
                break failed("Stopped.", session_id.clone());
            }
        };
        let Some(EngineMessage::Event { event, .. }) = message else {
            if message.is_none() {
                break failed("OpenCode exited", session_id.clone());
            }
            continue;
        };
        match *event {
            TimelineEvent::SystemInit { session_id: id, .. } => {
                if let Some(on_session) = &hooks.on_session {
                    on_session(&id);
                }
                session_id = Some(id);
            }
            TimelineEvent::ToolCall { tool_name, input, .. } => {
                if let Some(on_tool) = &hooks.on_tool {
                    on_tool(&tool_name, input.as_object().unwrap_or(&Map::new()));
                }
            }
            TimelineEvent::AssistantText { text, .. } => reply = text,
            TimelineEvent::PermissionRequest { request_id, tool_name, input, .. } => {
                let (claude_name, claude_input) = claude_hooks::claude_tool(&tool_name, None, &input);
                let decision = if request.read_only && EDIT_TOOLS.contains(&claude_name.as_str()) {
                    Err(READ_ONLY_REFUSAL.to_owned())
                } else {
                    match &hooks.on_permission {
                        Some(handler) => tokio::select! {
                            decision = handler(json!({ "subtype": "can_use_tool", "tool_name": claude_name, "input": claude_input })) => decision,
                            () = stop.stopped() => Err("The run was stopped.".to_owned()),
                        },
                        None => Err(NO_APPROVER.to_owned()),
                    }
                };
                if let Err(error) = chat.respond(&request_id, decision.is_ok(), false).await {
                    break failed(error, session_id.clone());
                }
            }
            TimelineEvent::Notice { level, text, .. } if level == "error" => {
                if let Some(on_log) = &hooks.on_log {
                    on_log(&text);
                }
            }
            TimelineEvent::Result { is_error, subtype, num_turns, estimated_cost_usd, errors, .. } => {
                let report = if is_error { errors.first().cloned().unwrap_or_else(|| format!("Stopped: {}", subtype.replace('_', " "))) } else { reply.trim().to_owned() };
                break StageOutcome { ok: !is_error, result: structured_result(&reply), report, session_id: session_id.clone(), turns: num_turns as u64, cost: estimated_cost_usd };
            }
            _ => {}
        }
    };
    chat.close().await;
    outcome
}

#[cfg(test)]
#[path = "../tests/unit/opencode_stage.rs"]
mod tests;
