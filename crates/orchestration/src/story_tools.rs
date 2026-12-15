//! The tools of a Write Stories chat: the agent reads and replaces the story document the screen holds, through the
//! host, so no file is written. The document lives only in memory, per chat.

use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::{json, Value};

use cucicode_agent::stage::BoxFuture;
use cucicode_agent::stop::StopSignal;
use cucicode_agent::tools::{ChatToolServer, ToolOutput, ToolProvider, ToolSpec};
use cucicode_core::tracker::draft;

/// The MCP server name of the story tools.
pub const STORY_SERVER: &str = "cucicode_stories";
/// The `chat.open` flag that gives a chat the story tools.
pub const STORY_WRITER_FLAG: &str = "storyWriter";
const READ_DRAFT: &str = "read_draft";
const WRITE_DRAFT: &str = "write_draft";
const SERVER_VERSION: &str = "1.0.0";
const READ_DESCRIPTION: &str = "Read the story document the user is editing on the Write Stories screen, exactly as it is now.";
const WRITE_DESCRIPTION: &str = "Replace the whole story document on the Write Stories screen with `text`. The user sees it at once and can keep editing it; nothing is published until the user presses Publish. Answers with the problems the document still has.";
const EMPTY_DOCUMENT: &str = "(The document is empty.)";
const NO_PROBLEMS: &str = "Saved to the screen. The document has no problems.";

/// What the agent of a Write Stories chat is told once, with the user's first message.
pub const STORY_BRIEF: &str = "(You are helping the user write tickets on CuciCode's Write Stories screen. The stories live in one Markdown document that the screen holds; read it with read_draft and change it only with write_draft, which replaces the whole document. Do not write story files to disk and do not create tickets yourself: the user publishes from the screen.

Document format: every story is a section starting with `## <id> <title>`. A new story's id is S1, S2 and so on, unique in the document; an existing ticket keeps its tracker id (NEX-12, #12) and must not be renamed. Directly under the heading, optional header lines, one per key: `labels: A, B`, `blocks: S2, NEX-12`, `blocked by: S1`, `parent: NEX-5`, `related: S3`. A blank line ends the header; the rest of the section is the description in Markdown.

Write each story like the team's tickets: a title prefixed with the side it touches, such as [FE], [BE] or [FE + BE], then a short plain description; labels for the area and the release when known; then the sections ### Why (the concrete problem and the places it affects), ### Scope (a concrete list of what to do), ### Notes (order, such as Start after NEX-671, and anything to watch), and ### Acceptance criteria (verifiable points, including that lint, tests and the build pass). Write plain, complete sentences in a neutral tone; never use a terse or abbreviated style. When splitting work, link the stories with blocks, parent and related so the order is clear.)";

/// Called when the agent replaces a chat's document, with the chat id and the new text.
pub type DraftWritten = Arc<dyn Fn(&str, &str) + Send + Sync>;

/// The documents of the open Write Stories chats, and who to tell when the agent changes one.
pub struct StoryDrafts {
    texts: Mutex<HashMap<String, String>>,
    written: DraftWritten,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl StoryDrafts {
    /// An empty registry that calls `written` when the agent replaces a document.
    pub fn new(written: DraftWritten) -> Arc<Self> {
        Arc::new(Self { texts: Mutex::default(), written })
    }

    /// Keeps the document the screen shows for `chat_id`, for the agent to read.
    pub fn set(&self, chat_id: &str, text: &str) {
        locked(&self.texts).insert(chat_id.to_owned(), text.to_owned());
    }

    /// The document of `chat_id`, empty when the screen has sent none.
    pub fn get(&self, chat_id: &str) -> String {
        locked(&self.texts).get(chat_id).cloned().unwrap_or_default()
    }

    /// Forgets the document of a closed chat.
    pub fn forget(&self, chat_id: &str) {
        locked(&self.texts).remove(chat_id);
    }

    /// Offers the story tools to every chat that opens with the `storyWriter` flag.
    pub fn provider(self: &Arc<Self>) -> ToolProvider {
        let drafts = Arc::clone(self);
        Arc::new(move |open, raw| {
            let wanted = raw.get(STORY_WRITER_FLAG).and_then(Value::as_bool).unwrap_or(false);
            wanted.then(|| Arc::new(StoryTools { drafts: Arc::clone(&drafts), chat_id: open.chat_id.clone(), briefed: AtomicBool::new(false) }) as Arc<dyn ChatToolServer>)
        })
    }
}

/// Uses the first provider that offers a chat tools.
pub fn first_provider(providers: Vec<ToolProvider>) -> ToolProvider {
    Arc::new(move |open, raw| providers.iter().find_map(|provider| provider(open, raw)))
}

/// The problems of a document, as the agent reads them after writing it.
pub fn problems_text(text: &str) -> String {
    let parsed = draft::parse(text, &HashSet::new());
    if parsed.problems.is_empty() {
        return NO_PROBLEMS.to_owned();
    }
    let lines: Vec<String> = parsed.problems.iter().map(|problem| format!("- line {}: {}{}", problem.line, problem.message, if problem.blocking { "" } else { " (warning)" })).collect();
    format!("Saved to the screen. Problems to fix before publishing:\n{}", lines.join("\n"))
}

struct StoryTools {
    drafts: Arc<StoryDrafts>,
    chat_id: String,
    briefed: AtomicBool,
}

impl ChatToolServer for StoryTools {
    fn name(&self) -> String {
        STORY_SERVER.to_owned()
    }

    fn version(&self) -> String {
        SERVER_VERSION.to_owned()
    }

    fn tools(&self) -> Vec<ToolSpec> {
        vec![
            ToolSpec { name: READ_DRAFT.to_owned(), description: READ_DESCRIPTION.to_owned(), input_schema: json!({ "type": "object", "properties": {}, "additionalProperties": false }) },
            ToolSpec {
                name: WRITE_DRAFT.to_owned(),
                description: WRITE_DESCRIPTION.to_owned(),
                input_schema: json!({ "type": "object", "properties": { "text": { "type": "string", "description": "The whole new document" } }, "required": ["text"], "additionalProperties": false }),
            },
        ]
    }

    fn call(&self, tool: &str, input: Value, _stop: StopSignal) -> BoxFuture<ToolOutput> {
        let output = match tool {
            READ_DRAFT => {
                let text = self.drafts.get(&self.chat_id);
                ToolOutput::text(if text.trim().is_empty() { EMPTY_DOCUMENT.to_owned() } else { text })
            }
            WRITE_DRAFT => match input.get("text").and_then(Value::as_str) {
                Some(text) => {
                    self.drafts.set(&self.chat_id, text);
                    (self.drafts.written)(&self.chat_id, text);
                    ToolOutput::text(problems_text(text))
                }
                None => ToolOutput::error("text is required: the whole new document"),
            },
            other => ToolOutput::error(format!("unknown tool {other}")),
        };
        Box::pin(async move { output })
    }

    fn take_context(&self) -> Option<String> {
        (!self.briefed.swap(true, Ordering::SeqCst)).then(|| STORY_BRIEF.to_owned())
    }
}

#[cfg(test)]
#[path = "../tests/unit/story_tools.rs"]
mod tests;
