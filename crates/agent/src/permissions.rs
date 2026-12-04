//! Tool permission prompts: the CLI's `can_use_tool` requests become `permission_request` events, and the
//! user's answer becomes the control response the CLI waits for.

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::{json, Map, Value};

use crate::events::{EventBase, EventCategory, TimelineEvent};

/// A prompt the user has not answered yet.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingPermission {
    pub chat_id: String,
    pub cli_request_id: String,
    pub tool_use_id: Option<String>,
    pub input: Value,
    pub suggestions: Option<Value>,
}

/// The user's answer to a prompt, as `permission.respond` carries it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PermissionAnswer {
    pub allow: bool,
    pub remember: bool,
    pub message: Option<String>,
    pub answers: Option<Map<String, Value>>,
}

/// What answering a prompt produces: the line for the chat's CLI and the event that closes the card.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolution {
    pub chat_id: String,
    pub reply: Value,
    pub event: TimelineEvent,
}

const DENIED_BY_USER: &str = "Denied by the user";

/// Keeps every open prompt of every chat, keyed by the id the UI answers with.
#[derive(Debug, Default)]
pub struct PermissionBroker {
    pending: Mutex<HashMap<String, PendingPermission>>,
}

fn now_ms() -> Option<f64> {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().map(|elapsed| elapsed.as_millis() as f64)
}

fn base(id: String) -> EventBase {
    EventBase { id, ts: now_ms(), category: EventCategory::Permission, parent_tool_use_id: None }
}

fn text(request: &Value, key: &str) -> Option<String> {
    request.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn has_suggestions(suggestions: &Option<Value>) -> bool {
    suggestions.as_ref().and_then(Value::as_array).is_some_and(|items| !items.is_empty())
}

/// The control response that answers a `can_use_tool` request.
pub fn permission_reply(cli_request_id: &str, response: Value) -> Value {
    json!({ "type": "control_response", "response": { "subtype": "success", "request_id": cli_request_id, "response": response } })
}

fn resolved(request_id: &str, outcome: &str) -> TimelineEvent {
    TimelineEvent::PermissionResolved { base: base(format!("{request_id}:resolved")), request_id: request_id.to_owned(), outcome: outcome.to_owned() }
}

impl PermissionBroker {
    fn table(&self) -> std::sync::MutexGuard<'_, HashMap<String, PendingPermission>> {
        self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether `request_id` is still waiting for an answer.
    pub fn is_pending(&self, request_id: &str) -> bool {
        self.table().contains_key(request_id)
    }

    /// Registers a `can_use_tool` request of `chat_id` and returns the event that shows it.
    pub fn request(&self, chat_id: &str, cli_request_id: &str, request: &Value) -> TimelineEvent {
        let request_id = uuid::Uuid::new_v4().to_string();
        let input = request.get("input").cloned().unwrap_or_else(|| json!({}));
        let suggestions = request.get("permission_suggestions").cloned().filter(|value| !value.is_null());
        let can_remember = has_suggestions(&suggestions);
        self.table().insert(
            request_id.clone(),
            PendingPermission { chat_id: chat_id.to_owned(), cli_request_id: cli_request_id.to_owned(), tool_use_id: text(request, "tool_use_id"), input: input.clone(), suggestions },
        );
        TimelineEvent::PermissionRequest {
            base: base(request_id.clone()),
            request_id,
            tool_name: text(request, "tool_name").unwrap_or_default(),
            input,
            title: text(request, "title"),
            description: text(request, "description").or_else(|| text(request, "decision_reason")),
            can_remember,
        }
    }

    /// Answers the prompt `request_id`; fails when it is not open any more.
    pub fn respond(&self, request_id: &str, answer: &PermissionAnswer) -> Result<Resolution, String> {
        let entry = self.table().remove(request_id).ok_or_else(|| format!("no pending permission request {request_id}"))?;
        let mut response = Map::new();
        if answer.allow {
            let mut input = entry.input.clone();
            if let (Some(answers), Some(fields)) = (&answer.answers, input.as_object_mut()) {
                fields.insert("answers".into(), Value::Object(answers.clone()));
            }
            response.insert("behavior".into(), json!("allow"));
            response.insert("updatedInput".into(), input);
            if answer.remember {
                if let Some(suggestions) = &entry.suggestions {
                    response.insert("updatedPermissions".into(), suggestions.clone());
                }
            }
        } else {
            response.insert("behavior".into(), json!("deny"));
            response.insert("message".into(), json!(answer.message.clone().unwrap_or_else(|| DENIED_BY_USER.to_owned())));
        }
        if let Some(tool_use_id) = &entry.tool_use_id {
            response.insert("toolUseID".into(), json!(tool_use_id));
        }
        let outcome = if answer.allow { "allowed" } else { "denied" };
        Ok(Resolution { chat_id: entry.chat_id.clone(), reply: permission_reply(&entry.cli_request_id, Value::Object(response)), event: resolved(request_id, outcome) })
    }

    /// The CLI withdrew its request (`control_cancel_request`); returns the event that marks the card cancelled.
    pub fn cancel_cli_request(&self, chat_id: &str, cli_request_id: &str) -> Option<TimelineEvent> {
        let mut table = self.table();
        let request_id = table.iter().find(|(_, entry)| entry.chat_id == chat_id && entry.cli_request_id == cli_request_id).map(|(id, _)| id.clone())?;
        table.remove(&request_id);
        Some(resolved(&request_id, "cancelled"))
    }

    /// Drops every open prompt of a chat that is closing; returns the events that mark them cancelled.
    pub fn cancel_chat(&self, chat_id: &str) -> Vec<TimelineEvent> {
        let mut table = self.table();
        let ids: Vec<String> = table.iter().filter(|(_, entry)| entry.chat_id == chat_id).map(|(id, _)| id.clone()).collect();
        ids.into_iter()
            .map(|request_id| {
                table.remove(&request_id);
                resolved(&request_id, "cancelled")
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "../tests/unit/permissions.rs"]
mod tests;
