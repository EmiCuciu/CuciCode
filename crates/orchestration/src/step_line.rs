//! One tool call of a stage's agent as a short line for its live activity.

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};

/// The longest a step line gets.
pub const STEP_TEXT_MAX: usize = 100;

const FILE_TOOLS: [&str; 5] = ["Read", "Write", "Edit", "MultiEdit", "NotebookEdit"];
const PREFERRED_FIELDS: [&str; 7] = ["command", "description", "pattern", "skill", "url", "query", "prompt"];
const MCP_PREFIX_PATTERN: &str = r"^mcp__.+?__";
const ELLIPSIS: char = '…';

static MCP_PREFIX: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(MCP_PREFIX_PATTERN).ok());

fn flat(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > STEP_TEXT_MAX {
        let clipped: String = line.chars().take(STEP_TEXT_MAX - 1).collect();
        format!("{clipped}{ELLIPSIS}")
    } else {
        line
    }
}

fn short_path(path: &str, cwd: &str) -> String {
    let target = Path::new(path);
    let shown = if target.is_absolute() { target.strip_prefix(cwd).ok().map(|inside| inside.to_string_lossy().into_owned()).filter(|inside| !inside.is_empty()) } else { None };
    shown.unwrap_or_else(|| path.to_owned()).replace('\\', "/")
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str).filter(|value| !value.trim().is_empty())
}

/// One tool call as a short line: "Read src/a.ts", "Bash: mvn test".
pub fn step_line(tool_name: &str, input: &Map<String, Value>, cwd: &str) -> String {
    let name = MCP_PREFIX.as_ref().map_or_else(|| tool_name.to_owned(), |pattern| pattern.replace(tool_name, "").into_owned());
    let path = input.get("file_path").filter(|value| !value.is_null()).or_else(|| input.get("notebook_path")).and_then(Value::as_str).filter(|path| !path.trim().is_empty());
    if let (true, Some(path)) = (FILE_TOOLS.contains(&name.as_str()), path) {
        return flat(&format!("{name} {}", short_path(path, cwd)));
    }
    match PREFERRED_FIELDS.iter().find_map(|key| text_field(input, key)) {
        Some(field) => flat(&format!("{name}: {field}")),
        None => name,
    }
}

#[cfg(test)]
#[path = "../tests/unit/step_line.rs"]
mod tests;
