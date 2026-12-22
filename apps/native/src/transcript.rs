use crate::timeline::Row;

/// Who wrote a message in the trial transcript.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Author {
    User,
    Claude,
}

/// One chat message: its author and its Markdown text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub author: Author,
    pub text: String,
}

impl Message {
    pub fn from_user(text: impl Into<String>) -> Self {
        Self { author: Author::User, text: text.into() }
    }
}

/// How many messages the trial opens with, unless `CUCICODE_NATIVE_MESSAGES` says otherwise.
pub const DEFAULT_MESSAGE_COUNT: usize = 5_000;
const MESSAGE_COUNT_VARIABLE: &str = "CUCICODE_NATIVE_MESSAGES";

/// The message count from `CUCICODE_NATIVE_MESSAGES`, or [`DEFAULT_MESSAGE_COUNT`] when it is unset or not a number.
pub fn configured_message_count() -> usize {
    message_count_from(std::env::var(MESSAGE_COUNT_VARIABLE).ok().as_deref())
}

pub fn message_count_from(value: Option<&str>) -> usize {
    value.and_then(|value| value.trim().parse().ok()).unwrap_or(DEFAULT_MESSAGE_COUNT)
}

/// A long made-up conversation in which every fourth message carries a list and a code block, so rows differ in height.
pub fn sample_transcript(count: usize) -> Vec<Message> {
    (0..count)
        .map(|index| {
            if index % 2 == 0 {
                Message::from_user(format!("Question {index}: what does `step_{index}` change?"))
            } else if index % 4 == 1 {
                Message { author: Author::Claude, text: format!("**Answer {index}**\n\n- reads the project\n- edits `src/step_{index}.rs`\n\n```rust\nfn step_{index}() -> usize {{ {index} }}\n```") }
            } else {
                Message { author: Author::Claude, text: format!("Answer {index}: done, with *diacritics* ăâîșț.") }
            }
        })
        .collect()
}

/// The text to send from what the user typed, or `None` when there is nothing but whitespace.
pub fn outgoing(typed: &str) -> Option<String> {
    let trimmed = typed.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// The sample as transcript rows: every eighth reply is a finished tool call, so rows differ in kind as well as height.
pub fn sample_rows(count: usize) -> Vec<Row> {
    sample_transcript(count)
        .into_iter()
        .enumerate()
        .map(|(index, message)| match message.author {
            Author::User => Row::User { message_id: format!("sample-{index}"), text: message.text, attachments: 0 },
            Author::Claude if index % 8 == 3 => Row::Tool {
                tool_use_id: format!("tool-{index}"),
                name: "Bash".into(),
                summary: format!("cargo test step_{index}"),
                result: Some("ok".into()),
                failed: false,
                truncated: false,
                steps: Vec::new(),
                diff: None,
                agent: None,
            },
            Author::Claude => Row::Assistant { text: message.text },
        })
        .collect()
}
