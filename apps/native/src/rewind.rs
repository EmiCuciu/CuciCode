//! Rewinding files and forking a conversation from a user message: which id the engine wants and how its answers read.

use serde_json::{json, Value};

use crate::format::pluralize;

const TEXT_SUFFIX: &str = ":text";

/// The message id the engine knows a user message by: the event id without the `:text` suffix the timeline adds.
pub fn message_id(event_id: &str) -> &str {
    event_id.strip_suffix(TEXT_SUFFIX).unwrap_or(event_id)
}

/// The `chat.rewind` parameters; `dry_run` only previews what would be restored.
pub fn rewind_params(chat_id: &str, message_id: &str, dry_run: bool) -> Value {
    json!({ "chatId": chat_id, "messageId": message_id, "dryRun": dry_run })
}

/// The `sessions.fork` parameters for a fork that ends with `message_id` of the open chat `chat_id`.
pub fn fork_params(cwd: &str, session_id: &str, chat_id: &str, message_id: &str) -> Value {
    json!({ "cwd": cwd, "sessionId": session_id, "chatId": chat_id, "upToMessageId": message_id })
}

/// What rewinding files to a message would change, or did change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewindPreview {
    pub can_rewind: bool,
    pub error: Option<String>,
    pub files_changed: Vec<String>,
    pub insertions: u64,
    pub deletions: u64,
}

/// Reads a `chat.rewind` answer.
pub fn parse_rewind(answer: &Value) -> RewindPreview {
    let files = answer.get("filesChanged").and_then(Value::as_array).map(|files| files.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default();
    let count = |key: &str| answer.get(key).and_then(Value::as_u64).unwrap_or(0);
    RewindPreview {
        can_rewind: answer.get("canRewind").and_then(Value::as_bool).unwrap_or(false),
        error: answer.get("error").and_then(Value::as_str).map(str::to_owned),
        files_changed: files,
        insertions: count("insertions"),
        deletions: count("deletions"),
    }
}

impl RewindPreview {
    /// The sentence the confirmation shows before files are restored.
    pub fn question(&self) -> String {
        format!(
            "This restores {} to how {} when you sent this message (+{} -{} lines).",
            pluralize(self.files_changed.len(), "file"),
            if self.files_changed.len() == 1 { "it was" } else { "they were" },
            self.insertions,
            self.deletions
        )
    }

    /// The note shown once files are restored.
    pub fn restored(&self) -> String {
        format!("Restored {}. The conversation itself was not rewound.", pluralize(self.files_changed.len(), "file"))
    }

    /// Why nothing can be rewound, or a plain sentence when the engine gave no reason.
    pub fn refusal(&self) -> String {
        self.error.clone().unwrap_or_else(|| "Nothing to rewind for this message.".to_owned())
    }
}
