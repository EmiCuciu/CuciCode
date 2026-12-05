//! Reading the engine's JSON answers into the shapes the screens use.

use cucicode_agent::events::{SessionSummary, TimelineEvent};
use serde_json::Value;

use crate::autocomplete::{CommandEntry, CommandKind};

/// A model the person can pick, from `chat.info`.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelChoice {
    pub value: String,
    pub name: String,
    pub resolved: Option<String>,
    pub effort_levels: Vec<String>,
}

/// The models in a `chat.info` answer.
pub fn parse_models(info: &Value) -> Vec<ModelChoice> {
    let Some(models) = info.get("models").and_then(Value::as_array) else {
        return Vec::new();
    };
    models
        .iter()
        .filter_map(|model| {
            let value = model.get("value")?.as_str()?.to_owned();
            let name = model.get("displayName").and_then(Value::as_str).filter(|name| !name.is_empty()).unwrap_or(&value).to_owned();
            let effort_levels = model.get("effortLevels").and_then(Value::as_array).map(|levels| levels.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default();
            Some(ModelChoice { value, name, resolved: model.get("resolvedModel").and_then(Value::as_str).map(str::to_owned), effort_levels })
        })
        .collect()
}

/// The slash commands in a `chat.info` answer.
pub fn parse_commands(info: &Value) -> Vec<CommandEntry> {
    let Some(commands) = info.get("commands").and_then(Value::as_array) else {
        return Vec::new();
    };
    let text = |command: &Value, key: &str| command.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    commands
        .iter()
        .filter_map(|command| {
            let name = text(command, "name");
            (!name.is_empty()).then(|| CommandEntry { name, description: text(command, "description"), argument_hint: text(command, "argumentHint"), kind: CommandKind::Command })
        })
        .collect()
}

/// The context tokens used and the window size in a `chat.info` answer.
pub fn parse_context(info: &Value) -> Option<(f64, f64)> {
    let context = info.get("context")?;
    Some((context.get("usedTokens")?.as_f64()?, context.get("maxTokens")?.as_f64()?))
}

/// The model to show as selected: the one asked for, else the one the session runs, else the first.
pub fn pick_model<'a>(models: &'a [ModelChoice], requested: Option<&str>, running: Option<&str>) -> Option<&'a ModelChoice> {
    requested
        .and_then(|value| models.iter().find(|model| model.value == value))
        .or_else(|| running.and_then(|running| models.iter().find(|model| model.resolved.as_deref() == Some(running) || model.value == running)))
        .or_else(|| models.first())
}

/// The stored sessions in a `sessions.list` answer, newest first as the engine sends them.
pub fn parse_sessions(answer: Value) -> Vec<SessionSummary> {
    serde_json::from_value(answer).unwrap_or_default()
}

/// The timeline events in a `sessions.messages` answer; entries that do not parse are dropped.
pub fn parse_history(answer: &Value) -> Vec<TimelineEvent> {
    let Some(entries) = answer.as_array() else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|entry| match serde_json::from_value::<TimelineEvent>(entry.clone()) {
            Ok(event) => Some(event),
            Err(error) => {
                log::debug!("a stored event was skipped: {error}");
                None
            }
        })
        .collect()
}
