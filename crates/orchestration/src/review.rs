//! What review and agent stages share in plain code: result schemas, review comments, targets and paths.

use std::path::{Component as PathPart, Path, PathBuf};

use serde::Serialize;
use serde_json::{json, Map, Value};

use crate::definition::FieldType;
use crate::diff_excerpt::{diff_excerpt, EXCERPT_CONTEXT_LINES};
use crate::ordered::OrderedMap;
use crate::protocol::{DiffExcerpt, ReviewDraft};

/// How many review comments get a diff excerpt before the rest go without.
pub const MAX_EXCERPTS: usize = 80;

const COMPONENT_DESCRIPTION: &str = "a component id from .claude/repo.json";
const FINDINGS_DESCRIPTION: &str = "Your findings, briefly, as markdown.";
const COMMENTS_DESCRIPTION: &str = "Each finding tied to a place in the code, as a reviewer would leave it on the PR.";
const FILE_DESCRIPTION: &str = "Path from the repository root.";
const LINE_DESCRIPTION: &str = "Line in the changed version of the file; 0 for the file as a whole.";

/// A component of a repo with the repo it belongs to: what `for_each` and `component` stages work on.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Component {
    pub id: String,
    pub kind: String,
    pub stack: String,
    pub path: String,
    pub repo: String,
}

/// The JSON schema a stage's `result` asks the agent to return; a component list may hold only the run's component ids.
pub fn result_schema(spec: &OrderedMap<FieldType>, component_ids: &[String]) -> Value {
    let mut component = json!({ "type": "string", "description": COMPONENT_DESCRIPTION });
    if !component_ids.is_empty() {
        component["enum"] = json!(component_ids);
    }
    let mut properties = Map::new();
    for (key, kind) in spec.iter() {
        let property = match kind {
            FieldType::Text => json!({ "type": "string" }),
            FieldType::Boolean => json!({ "type": "boolean" }),
            FieldType::ComponentList => json!({ "type": "array", "items": component }),
            FieldType::Choice(values) => json!({ "type": "string", "enum": values }),
        };
        properties.insert(key.clone(), property);
    }
    json!({ "type": "object", "properties": properties, "required": spec.keys().collect::<Vec<_>>(), "additionalProperties": false })
}

fn js_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Component ids a result names that the run's repo.json files don't list.
pub fn unknown_components(result: &Map<String, Value>, spec: &OrderedMap<FieldType>, component_ids: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for (key, kind) in spec.iter() {
        if *kind != FieldType::ComponentList {
            continue;
        }
        for id in result.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default() {
            let id = js_string(id);
            if !component_ids.contains(&id) {
                out.push(id);
            }
        }
    }
    out
}

/// The schema every reviewer's result follows.
pub fn review_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "blocking": { "type": "boolean" },
            "findings": { "type": "string", "description": FINDINGS_DESCRIPTION },
            "comments": {
                "type": "array",
                "description": COMMENTS_DESCRIPTION,
                "items": {
                    "type": "object",
                    "properties": {
                        "file": { "type": "string", "description": FILE_DESCRIPTION },
                        "line": { "type": "integer", "description": LINE_DESCRIPTION },
                        "text": { "type": "string" },
                        "blocking": { "type": "boolean" }
                    },
                    "required": ["file", "line", "text", "blocking"],
                    "additionalProperties": false
                }
            }
        },
        "required": ["blocking", "findings", "comments"],
        "additionalProperties": false
    })
}

/// A pull request checkout a review stage reviews.
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewTarget {
    pub repo: String,
    pub dir: String,
    pub base: String,
    pub label: String,
    pub context: String,
    pub pr: Option<String>,
}

/// The review targets a script listed; entries without a repo, a folder and a base are left out.
pub fn review_targets(value: Option<&Value>) -> Vec<ReviewTarget> {
    let Some(Value::Array(entries)) = value else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(Value::as_object)
        .map(|target| {
            let field = |key: &str| target.get(key).map(js_string).unwrap_or_default();
            let pr = target.get("pr").filter(|value| !value.is_null()).map(js_string);
            ReviewTarget {
                repo: field("repo"),
                dir: field("dir"),
                base: field("base"),
                label: target.get("label").filter(|value| !value.is_null()).or_else(|| target.get("pr")).map(js_string).unwrap_or_default(),
                context: field("context"),
                pr,
            }
        })
        .filter(|target| !target.repo.is_empty() && !target.dir.is_empty() && !target.base.is_empty())
        .collect()
}

/// A component's folder as a prefix of the repo's file paths; the whole repo has none.
pub fn folder_prefix(path: &str) -> String {
    if path == "." || path.is_empty() {
        String::new()
    } else {
        format!("{}/", path.trim_end_matches('/'))
    }
}

/// A folder inside a repo; `.` is the repo itself.
pub fn in_folder(repo: &str, path: &str) -> String {
    if path == "." || path.is_empty() {
        repo.to_owned()
    } else {
        Path::new(repo).join(path).to_string_lossy().into_owned()
    }
}

/// A reviewer's path from the repo root: reviewers run in the component's folder, so `src/a.ts` may be `web/src/a.ts`.
pub fn repo_path(file: &str, component_path: &str, changed: Option<&[String]>) -> String {
    let normalized = file.replace('\\', "/");
    let path = normalized.strip_prefix("./").unwrap_or(&normalized).to_owned();
    let prefix = folder_prefix(component_path);
    let Some(changed) = changed else { return path };
    if path.is_empty() || prefix.is_empty() || path.starts_with(&prefix) {
        return path;
    }
    let prefixed = format!("{prefix}{path}");
    if changed.contains(&prefixed) {
        prefixed
    } else {
        path
    }
}

/// A path made absolute and free of `.` and `..`, without touching the disk.
pub fn resolve(path: &str) -> PathBuf {
    let given = Path::new(path);
    let start = if given.has_root() || given.components().next().is_some_and(|part| matches!(part, PathPart::Prefix(_))) { PathBuf::new() } else { std::env::current_dir().unwrap_or_default() };
    let mut resolved = PathBuf::new();
    for part in start.join(given).components() {
        match part {
            PathPart::ParentDir => {
                resolved.pop();
            }
            PathPart::CurDir => {}
            other => resolved.push(other.as_os_str()),
        }
    }
    resolved
}

fn folded(path: &Path) -> Vec<String> {
    path.components().map(|part| if cfg!(windows) { part.as_os_str().to_string_lossy().to_lowercase() } else { part.as_os_str().to_string_lossy().into_owned() }).collect()
}

/// Whether `folder` is `root` or inside it.
pub fn within(folder: &str, root: &str) -> bool {
    let inside = folded(&resolve(folder));
    let outside = folded(&resolve(root));
    inside.len() >= outside.len() && inside[..outside.len()] == outside[..]
}

/// A review target must belong to one of the run's repos and live in that repo or the temporary folder.
pub fn allowed_target(target: &ReviewTarget, scope: &[String], temp_dir: &str) -> bool {
    scope.iter().find(|item| resolve(item) == resolve(&target.repo)).is_some_and(|repo| within(&target.dir, repo) || within(&target.dir, temp_dir))
}

fn number_of(value: Option<&Value>) -> i64 {
    match value {
        Some(Value::Number(number)) => number.as_f64().map_or(0, |line| line as i64),
        Some(Value::String(text)) => text.trim().parse::<f64>().map_or(0, |line| line as i64),
        _ => 0,
    }
}

/// A comment as its card shows it.
pub fn draft(comment: &Value) -> ReviewDraft {
    let line = number_of(comment.get("line"));
    let text_of = |key: &str| comment.get(key).map(js_string).unwrap_or_default();
    let stored: Option<DiffExcerpt> = comment.get("excerpt").filter(|value| !value.is_null()).and_then(|value| serde_json::from_value(value.clone()).ok());
    let excerpt = stored.or_else(|| comment.get("diff").and_then(Value::as_str).and_then(|diff| diff_excerpt(diff, line, EXCERPT_CONTEXT_LINES)));
    ReviewDraft {
        id: text_of("id"),
        repo_name: text_of("repo").rsplit(['/', '\\']).next().unwrap_or_default().to_owned(),
        pr: comment.get("pr").filter(|value| !value.is_null()).map(js_string),
        file: text_of("file"),
        line,
        text: text_of("text"),
        blocking: comment.get("blocking") == Some(&Value::Bool(true)),
        reviewer: text_of("reviewer"),
        excerpt,
    }
}

#[cfg(test)]
#[path = "../tests/unit/review.rs"]
mod tests;
