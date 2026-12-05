//! The sidebar's stored sessions: how often the list refreshes, how the search box filters it, and the engine requests for
//! renaming and deleting a session.

use std::time::Duration;

use cucicode_agent::events::SessionSummary;
use serde_json::{json, Value};

/// How often the sidebar asks the engine for the project's sessions again, besides when a turn ends.
pub const SESSION_REFRESH_INTERVAL: Duration = Duration::from_secs(30);

/// The sessions whose title or first prompt contains the search text, ignoring case; an empty search keeps them all.
pub fn filter_sessions<'a>(sessions: &'a [SessionSummary], query: &str) -> Vec<&'a SessionSummary> {
    let needle = query.trim().to_lowercase();
    sessions
        .iter()
        .filter(|session| needle.is_empty() || session.title.to_lowercase().contains(&needle) || session.first_prompt.as_deref().is_some_and(|prompt| prompt.to_lowercase().contains(&needle)))
        .collect()
}

/// A title typed for a session: trimmed, and `None` when nothing is left.
pub fn clean_title(typed: &str) -> Option<String> {
    let title = typed.trim();
    (!title.is_empty()).then(|| title.to_owned())
}

/// The `sessions.rename` parameters.
pub fn rename_params(cwd: &str, session_id: &str, title: &str) -> Value {
    json!({ "cwd": cwd, "sessionId": session_id, "title": title })
}

/// The `sessions.delete` parameters.
pub fn delete_params(cwd: &str, session_id: &str) -> Value {
    json!({ "cwd": cwd, "sessionId": session_id })
}

/// The `sessions.fork` parameters for a whole session.
pub fn fork_params(cwd: &str, session_id: &str) -> Value {
    json!({ "cwd": cwd, "sessionId": session_id })
}

/// The id in a `sessions.fork` answer.
pub fn forked_session_id(answer: &Value) -> Option<String> {
    answer.get("sessionId").and_then(Value::as_str).map(str::to_owned)
}
