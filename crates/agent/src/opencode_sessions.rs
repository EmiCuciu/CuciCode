//! Stored OpenCode sessions of a project, read with the `opencode session` commands so the sessions list shows them
//! beside Claude Code's, opens their history and deletes them. Ids of OpenCode sessions start with `ses_`.

use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio;
use std::sync::Mutex;

use serde_json::{json, Value};
use tokio::process::Command;

use crate::acp::subagent_type;
use crate::chat::without_handoff;
use crate::events::{EventBase, EventCategory, SessionSummary, TimelineEvent};
use crate::session::Launcher;

/// What every OpenCode session id starts with.
pub const SESSION_PREFIX: &str = "ses_";

/// The `provider` of a session summary that belongs to OpenCode.
pub const SESSION_PROVIDER: &str = "opencode";

/// The most OpenCode sessions read for one list.
pub const LIST_LIMIT: usize = 30;

const SESSION_COMMAND: &str = "session";
const ERROR_STATUSES: [&str; 2] = ["error", "failed"];

/// Whether `session_id` names an OpenCode session.
pub fn is_opencode_session(session_id: &str) -> bool {
    session_id.starts_with(SESSION_PREFIX)
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn number(value: &Value, path: &[&str]) -> Option<f64> {
    path.iter().try_fold(value, |current, key| current.get(*key)).and_then(Value::as_f64)
}

fn messages(export: &Value) -> &[Value] {
    export.get("messages").and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn first_prompt(export: &Value) -> Option<String> {
    messages(export)
        .iter()
        .filter(|message| message.get("type").and_then(Value::as_str) == Some("user"))
        .find_map(|message| text(message, "text"))
        .map(|prompt| without_handoff(&prompt).to_owned())
        .filter(|prompt| !prompt.trim().is_empty())
}

/// The list entry of an exported session; `None` when it holds no messages, as OpenCode's prewarmed sessions do.
pub fn summary(export: &Value) -> Option<SessionSummary> {
    let info = export.get("info")?;
    let session_id = text(info, "id")?;
    let prompt = first_prompt(export)?;
    let title = text(info, "title").filter(|title| !title.trim().is_empty()).unwrap_or_else(|| prompt.clone());
    Some(SessionSummary {
        session_id,
        title,
        first_prompt: Some(prompt),
        last_modified: number(info, &["time", "updated"]).unwrap_or_default(),
        created_at: number(info, &["time", "created"]),
        git_branch: None,
        file_size: None,
        provider: Some(SESSION_PROVIDER.to_owned()),
    })
}

fn base(id: String, category: EventCategory, ts: Option<f64>) -> EventBase {
    EventBase { id, ts, category, parent_tool_use_id: None }
}

fn tool_name(name: &str) -> String {
    let mut letters = name.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

fn tool_output(state: &Value) -> String {
    let content = state.get("content").and_then(Value::as_array).map(|items| items.iter().filter_map(|item| text(item, "text")).collect::<Vec<_>>().join("\n"));
    content.filter(|output| !output.is_empty()).or_else(|| text(state, "error")).or_else(|| text(state, "output")).unwrap_or_default()
}

fn part_events(message_id: &str, index: usize, part: &Value, ts: Option<f64>) -> Vec<TimelineEvent> {
    let part_id = format!("{message_id}:{index}");
    match part.get("type").and_then(Value::as_str) {
        Some("text") => text(part, "text")
            .filter(|body| !body.trim().is_empty())
            .map(|body| TimelineEvent::AssistantText { base: base(part_id.clone(), EventCategory::Message, ts), message_id: part_id, text: body })
            .into_iter()
            .collect(),
        Some("reasoning") => text(part, "text")
            .filter(|body| !body.trim().is_empty())
            .map(|body| TimelineEvent::Thinking { base: base(format!("{part_id}:thinking"), EventCategory::Thinking, ts), message_id: part_id, text: body })
            .into_iter()
            .collect(),
        Some("tool") => {
            let tool_id = text(part, "id").unwrap_or(part_id);
            let state = part.get("state").cloned().unwrap_or(Value::Null);
            let status = text(&state, "status").unwrap_or_default();
            let name = tool_name(&text(part, "name").unwrap_or_default());
            let input = state.get("input").cloned().unwrap_or_else(|| json!({}));
            vec![
                TimelineEvent::ToolCall {
                    base: base(tool_id.clone(), EventCategory::Tool, ts),
                    tool_use_id: tool_id.clone(),
                    subagent_type: subagent_type(&name, &input),
                    tool_name: name,
                    input,
                    mcp: None,
                    skill_name: None,
                },
                TimelineEvent::ToolResult {
                    base: base(format!("{tool_id}:result"), EventCategory::Tool, ts),
                    tool_use_id: tool_id,
                    content: tool_output(&state),
                    is_error: ERROR_STATUSES.contains(&status.as_str()),
                    truncated: false,
                },
            ]
        }
        _ => Vec::new(),
    }
}

/// The timeline of an exported session, as its chat showed it.
pub fn history(export: &Value) -> Vec<TimelineEvent> {
    messages(export)
        .iter()
        .flat_map(|message| {
            let message_id = text(message, "id").unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            let ts = number(message, &["time", "created"]);
            match message.get("type").and_then(Value::as_str) {
                Some("user") => vec![TimelineEvent::UserMessage {
                    base: base(message_id, EventCategory::Message, ts),
                    text: without_handoff(&text(message, "text").unwrap_or_default()).to_owned(),
                    attachment_count: message.get("files").and_then(Value::as_array).map_or(0, |files| u32::try_from(files.len()).unwrap_or(u32::MAX)),
                }],
                Some("assistant") => message
                    .get("content")
                    .and_then(Value::as_array)
                    .map_or_else(Vec::new, |parts| parts.iter().enumerate().flat_map(|(index, part)| part_events(&message_id, index, part, ts)).collect()),
                _ => Vec::new(),
            }
        })
        .collect()
}

/// Whether a `session list` entry may hold messages: a prewarmed, unused session was never updated after it was made.
fn was_used(entry: &Value) -> bool {
    match (number(entry, &["created"]), number(entry, &["updated"])) {
        (Some(created), Some(updated)) => updated > created,
        _ => true,
    }
}

/// Sorts the Claude Code and OpenCode sessions together, newest first, and keeps `limit` of them.
pub fn merge(mut claude: Vec<SessionSummary>, opencode: Vec<SessionSummary>, limit: Option<usize>) -> Vec<SessionSummary> {
    claude.extend(opencode);
    claude.sort_by(|a, b| b.last_modified.total_cmp(&a.last_modified).then_with(|| b.session_id.cmp(&a.session_id)));
    if let Some(limit) = limit {
        claude.truncate(limit);
    }
    claude
}

/// Runs the `opencode session` commands of one project and remembers the summaries it already read.
pub struct OpenCodeSessions {
    launcher: Launcher,
    known: Mutex<HashMap<String, (f64, Option<SessionSummary>)>>,
}

impl OpenCodeSessions {
    /// Sessions read through `launcher`.
    pub fn new(launcher: Launcher) -> Self {
        Self { launcher, known: Mutex::default() }
    }

    async fn run(&self, cwd: &Path, args: &[&str]) -> Result<String, String> {
        let mut command = Command::new(&self.launcher.program);
        command
            .args(&self.launcher.args)
            .arg(SESSION_COMMAND)
            .args(args)
            .current_dir(cwd)
            .env_remove("NODE_OPTIONS")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let output = command.output().await.map_err(|error| format!("cannot run OpenCode: {error}"))?;
        if !output.status.success() {
            return Err(format!("opencode session {} failed: {}", args.first().copied().unwrap_or_default(), String::from_utf8_lossy(&output.stderr).trim()));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    async fn export(&self, cwd: &Path, session_id: &str) -> Result<Value, String> {
        let output = self.run(cwd, &["export", session_id]).await?;
        serde_json::from_str(&output).map_err(|error| format!("cannot read OpenCode session {session_id}: {error}"))
    }

    fn locked(&self) -> std::sync::MutexGuard<'_, HashMap<String, (f64, Option<SessionSummary>)>> {
        self.known.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The project's OpenCode sessions that hold messages, newest first.
    pub async fn list(&self, cwd: &Path, limit: Option<usize>) -> Result<Vec<SessionSummary>, String> {
        let count = limit.unwrap_or(LIST_LIMIT).min(LIST_LIMIT).to_string();
        let output = self.run(cwd, &["list", "--format", "json", "-n", &count]).await?;
        let entries: Vec<Value> = serde_json::from_str(output.trim()).unwrap_or_default();
        let used: Vec<(String, f64)> = entries.iter().filter(|entry| was_used(entry)).filter_map(|entry| Some((text(entry, "id")?, number(entry, &["updated"]).unwrap_or_default()))).collect();
        let stale: Vec<(String, f64)> = {
            let known = self.locked();
            used.iter().filter(|(id, updated)| known.get(id).is_none_or(|(seen, _)| seen != updated)).cloned().collect()
        };
        let exports = futures_util::future::join_all(stale.iter().map(|(id, _)| self.export(cwd, id))).await;
        {
            let mut known = self.locked();
            for ((id, updated), export) in stale.into_iter().zip(exports) {
                if let Ok(export) = export {
                    known.insert(id, (updated, summary(&export)));
                }
            }
        }
        let known = self.locked();
        Ok(used.iter().filter_map(|(id, _)| known.get(id).and_then(|(_, summary)| summary.clone())).collect())
    }

    /// The timeline of one OpenCode session.
    pub async fn messages(&self, cwd: &Path, session_id: &str) -> Result<Vec<TimelineEvent>, String> {
        Ok(history(&self.export(cwd, session_id).await?))
    }

    /// Deletes one OpenCode session.
    pub async fn delete(&self, cwd: &Path, session_id: &str) -> Result<(), String> {
        self.run(cwd, &["delete", session_id]).await?;
        self.locked().remove(session_id);
        Ok(())
    }
}

#[cfg(test)]
#[path = "../tests/unit/opencode_sessions.rs"]
mod tests;
