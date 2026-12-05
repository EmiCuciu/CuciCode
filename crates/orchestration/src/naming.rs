//! Names and text the engine derives in plain code: branch names, a run's chat title, results found in text or script output.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};

const SLUG_WORDS: usize = 6;
const DEFAULT_SLUG: &str = "change";
const DEFAULT_TICKET_NAMING: &str = "feature/NEX-{ticket}-{slug}";
const DEFAULT_NO_TICKET_NAMING: &str = "chore/{slug}";
const TICKET_KEY_PATTERN: &str = r"^(?:([A-Z][A-Z0-9]*)-)?([0-9]+)$";
const TRAILING_NUMBER_PATTERN: &str = r"([0-9]+)\s*$";
const WRITTEN_KEY_PATTERN: &str = r"[A-Z][A-Z0-9]*-\{ticket\}";
const TICKET_ID_PATTERN: &str = r"^[A-Za-z][A-Za-z0-9]*-[0-9]+$";
const FENCED_JSON_PATTERN: &str = r"(?s)```(?:json)?\s*\n(.*?)\n```";
const SLUG_SEPARATOR_PATTERN: &str = r"[^a-z0-9]+";
const TITLE_SEPARATOR: &str = " · ";

static TICKET_KEY: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(TICKET_KEY_PATTERN).ok());
static TRAILING_NUMBER: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(TRAILING_NUMBER_PATTERN).ok());
static WRITTEN_KEY: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(WRITTEN_KEY_PATTERN).ok());
static TICKET_ID: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(TICKET_ID_PATTERN).ok());
static FENCED_JSON: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(FENCED_JSON_PATTERN).ok());
static SLUG_SEPARATOR: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(SLUG_SEPARATOR_PATTERN).ok());

/// A repo's own branch naming, from its `repo.json`.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Naming {
    pub ticket: Option<String>,
    pub no_ticket: Option<String>,
}

fn slug_of(words: &str) -> String {
    let lower = words.to_lowercase();
    let dashed = match SLUG_SEPARATOR.as_ref() {
        Some(pattern) => pattern.replace_all(&lower, "-").into_owned(),
        None => lower,
    };
    let slug = dashed.trim_matches('-').split('-').take(SLUG_WORDS).collect::<Vec<_>>().join("-");
    if slug.is_empty() {
        DEFAULT_SLUG.to_owned()
    } else {
        slug
    }
}

fn ticket_parts(ticket: &str) -> Option<(String, String)> {
    let upper = ticket.trim().to_uppercase();
    if let Some(captures) = TICKET_KEY.as_ref().and_then(|pattern| pattern.captures(&upper)) {
        return Some((captures.get(1).map_or(String::new(), |key| key.as_str().to_owned()), captures.get(2).map_or(String::new(), |number| number.as_str().to_owned())));
    }
    TRAILING_NUMBER.as_ref().and_then(|pattern| pattern.captures(ticket)).map(|captures| (String::new(), captures.get(1).map_or(String::new(), |number| number.as_str().to_owned())))
}

/// `feature/NEX-{ticket}-{slug}` with NEX-142 giving feature/NEX-142-slug; `chore/{slug}` without a ticket. `{ticket}` is
/// the number, so a key written before it is the ticket's own (WEB-12 gives feature/WEB-12-slug); `{key}` is the whole id.
pub fn branch_name(ticket: Option<&str>, words: &str, naming: Option<&Naming>) -> String {
    let slug = slug_of(words);
    if let Some((key, number)) = ticket.and_then(ticket_parts) {
        let id = if key.is_empty() { number.clone() } else { format!("{key}-{number}") };
        let template = naming.and_then(|naming| naming.ticket.clone()).unwrap_or_else(|| DEFAULT_TICKET_NAMING.to_owned());
        let keyed = template.replacen("{key}", &id, 1);
        let written = match WRITTEN_KEY.as_ref().and_then(|pattern| pattern.find(&keyed)) {
            Some(found) if !key.is_empty() => format!("{}{id}{}", &keyed[..found.start()], &keyed[found.end()..]),
            _ => keyed,
        };
        return written.replacen("{ticket}", &number, 1).replacen("{slug}", &slug, 1);
    }
    naming.and_then(|naming| naming.no_ticket.clone()).unwrap_or_else(|| DEFAULT_NO_TICKET_NAMING.to_owned()).replacen("{slug}", &slug, 1)
}

/// The name a run's own chat gets: its ticket and the pipeline title, or just the title.
pub fn chat_title(title: &str, inputs: &Map<String, Value>) -> String {
    let named = inputs.get("ticket").and_then(Value::as_str).map(str::trim).unwrap_or_default();
    let found = if named.is_empty() { inputs.values().filter_map(Value::as_str).map(str::trim).find(|value| TICKET_ID.as_ref().is_some_and(|pattern| pattern.is_match(value))) } else { Some(named) };
    match found {
        Some(ticket) => format!("{ticket}{TITLE_SEPARATOR}{title}"),
        None => title.to_owned(),
    }
}

/// A JSON object from text that is one, else None.
pub fn parse_json_object(output: &str) -> Option<Map<String, Value>> {
    let trimmed = output.trim();
    if !trimmed.starts_with('{') {
        return None;
    }
    match serde_json::from_str::<Value>(trimmed) {
        Ok(Value::Object(record)) => Some(record),
        _ => None,
    }
}

/// A script's result: its whole output when that is one JSON object, else a JSON object on its last line, which is then not shown.
pub fn script_result(output: &str) -> (String, Option<Map<String, Value>>) {
    if let Some(whole) = parse_json_object(output) {
        return (output.to_owned(), Some(whole));
    }
    let lines: Vec<&str> = output.trim_end().split('\n').collect();
    let last = if lines.len() > 1 { lines.last().and_then(|line| parse_json_object(line)) } else { None };
    match last {
        Some(record) => (lines[..lines.len() - 1].join("\n"), Some(record)),
        None => (output.to_owned(), None),
    }
}

/// The structured result an agent wrote into its text instead of returning it: the last JSON object with every field asked for.
pub fn result_in_text(text: &str, keys: &[String]) -> Option<Map<String, Value>> {
    let mut blocks: Vec<String> =
        FENCED_JSON.as_ref().map(|pattern| pattern.captures_iter(text).filter_map(|captures| captures.get(1).map(|block| block.as_str().to_owned())).collect()).unwrap_or_default();
    if let Some(last) = text.rfind("\n{") {
        blocks.push(text[last + 1..].to_owned());
    }
    blocks.into_iter().rev().filter_map(|block| parse_json_object(&block)).find(|value| keys.iter().all(|key| value.contains_key(key)))
}

#[cfg(test)]
#[path = "../tests/unit/naming.rs"]
mod tests;
