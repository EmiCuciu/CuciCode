//! `{{path}}` templates: plain lookups into the run's inputs, stage results and current component, no expressions.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::{Captures, Regex};
use serde_json::{Map, Value};

use crate::ordered::OrderedMap;

const PLACEHOLDER_PATTERN: &str = r"\{\{\s*([^}|]+?)\s*(?:\|\s*([^}]*?)\s*)?\}\}";
const WHOLE_RESULT_PATTERN: &str = r"^\{\{\s*([\w-]+)\s*\}\}$";
const BLANK_LINES_PATTERN: &str = r"\n{3,}";

static PLACEHOLDER: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(PLACEHOLDER_PATTERN).ok());
static WHOLE_RESULT: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(WHOLE_RESULT_PATTERN).ok());
static BLANK_LINES: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(BLANK_LINES_PATTERN).ok());

/// What a stage has produced so far, as templates see it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StageScope {
    pub report: Option<String>,
    pub result: Option<Map<String, Value>>,
}

/// Everything a template can name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TemplateScope {
    pub inputs: Map<String, Value>,
    pub stages: HashMap<String, StageScope>,
    pub component: Option<Value>,
    pub summary: Option<String>,
}

/// The value at a dotted path: `inputs.x`, `component.id`, `summary`, `<stage>.report` or `<stage>.<field>`; None is undefined.
pub fn lookup(scope: &TemplateScope, path: &str) -> Option<Value> {
    let trimmed = path.trim();
    let mut parts = trimmed.split('.');
    let head = parts.next().unwrap_or_default();
    let rest: Vec<&str> = parts.collect();
    match head {
        "inputs" => {
            if rest.is_empty() {
                Some(Value::Object(scope.inputs.clone()))
            } else {
                scope.inputs.get(&rest.join(".")).cloned()
            }
        }
        "component" => match (rest.first(), &scope.component) {
            (Some(key), Some(component)) => component.get(*key).cloned(),
            (None, component) => component.clone(),
            _ => None,
        },
        "summary" => scope.summary.clone().map(Value::String),
        _ => {
            let stage = scope.stages.get(head)?;
            match rest.first() {
                None => Some(Value::Object(stage.result.clone().unwrap_or_default())),
                Some(&"report") => stage.report.clone().map(Value::String),
                Some(_) => {
                    let mut value = stage.result.clone().map(Value::Object);
                    for key in &rest {
                        value = value.and_then(|current| current.as_object().and_then(|object| object.get(*key).cloned()));
                    }
                    value
                }
            }
        }
    }
}

fn is_empty(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => true,
        Some(Value::String(text)) => text.is_empty(),
        Some(Value::Array(items)) => items.is_empty(),
        Some(_) => false,
    }
}

/// A value as a template or argument shows it: lists joined with ", ", objects as JSON.
pub fn text(value: Option<&Value>) -> String {
    if is_empty(value) {
        return String::new();
    }
    match value {
        Some(Value::Array(items)) => items.iter().map(|item| if item.is_null() { String::new() } else { text(Some(item)) }).collect::<Vec<_>>().join(", "),
        Some(Value::Object(_)) => value.map(Value::to_string).unwrap_or_default(),
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
        None => String::new(),
    }
}

/// Fills `{{path}}` and `{{path|fallback}}` placeholders.
pub fn fill(template: &str, scope: &TemplateScope) -> String {
    let filled = match PLACEHOLDER.as_ref() {
        Some(pattern) => pattern
            .replace_all(template, |captures: &Captures<'_>| {
                let value = lookup(scope, captures.get(1).map_or("", |found| found.as_str()));
                match captures.get(2) {
                    Some(fallback) if is_empty(value.as_ref()) => fallback.as_str().to_owned(),
                    _ => text(value.as_ref()),
                }
            })
            .into_owned(),
        None => template.to_owned(),
    };
    let collapsed = match BLANK_LINES.as_ref() {
        Some(pattern) => pattern.replace_all(&filled, "\n\n").into_owned(),
        None => filled,
    };
    collapsed.trim().to_owned()
}

/// Script arguments: a map of templates, or one template naming a whole result, which passes all its fields.
pub fn fill_args(args: &crate::definition::ScriptArgs, scope: &TemplateScope) -> OrderedMap<String> {
    match args {
        crate::definition::ScriptArgs::Whole(template) => {
            let name = WHOLE_RESULT.as_ref().and_then(|pattern| pattern.captures(template)).and_then(|captures| captures.get(1).map(|found| found.as_str().to_owned()));
            match name.and_then(|name| lookup(scope, &name)) {
                Some(Value::Object(fields)) => OrderedMap(fields.iter().map(|(key, item)| (key.clone(), text(Some(item)))).collect()),
                _ => OrderedMap::default(),
            }
        }
        crate::definition::ScriptArgs::Fields(fields) => OrderedMap(fields.iter().map(|(key, template)| (key.clone(), fill(template, scope))).collect()),
    }
}

/// Whether a `run_if` result is true; only `true` or "true" counts.
pub fn truthy(scope: &TemplateScope, path: &str) -> bool {
    matches!(lookup(scope, path), Some(Value::Bool(true))) || matches!(lookup(scope, path), Some(Value::String(text)) if text == "true")
}

#[cfg(test)]
#[path = "../tests/unit/template.rs"]
mod tests;
