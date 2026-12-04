use cucicode_native::autocomplete::CommandKind;
use cucicode_native::info::{parse_commands, parse_context, parse_history, parse_models, parse_sessions, pick_model, ModelChoice};
use serde_json::json;

fn info() -> serde_json::Value {
    json!({
        "models": [
            { "value": "default", "displayName": "Default", "description": "", "effortLevels": [], "resolvedModel": "claude-sonnet" },
            { "value": "haiku", "displayName": "Haiku", "description": "", "effortLevels": [] },
            { "value": "no-name" }
        ],
        "context": { "usedTokens": 1200.0, "maxTokens": 200000.0 }
    })
}

#[test]
fn models_and_context_are_read_from_chat_info() {
    let models = parse_models(&info());
    assert_eq!(models.iter().map(|model| model.name.as_str()).collect::<Vec<_>>(), ["Default", "Haiku", "no-name"]);
    assert_eq!(models[0].resolved.as_deref(), Some("claude-sonnet"));
    assert_eq!(parse_context(&info()), Some((1200.0, 200_000.0)));
    assert_eq!(parse_context(&json!({})), None);
    assert!(parse_models(&json!(null)).is_empty());
}

#[test]
fn the_selected_model_is_the_requested_then_the_running_then_the_first() {
    let models: Vec<ModelChoice> = parse_models(&info());
    assert_eq!(pick_model(&models, Some("haiku"), Some("claude-sonnet")).map(|model| model.value.as_str()), Some("haiku"));
    assert_eq!(pick_model(&models, None, Some("claude-sonnet")).map(|model| model.value.as_str()), Some("default"));
    assert_eq!(pick_model(&models, None, None).map(|model| model.value.as_str()), Some("default"));
    assert!(pick_model(&[], None, None).is_none());
}

#[test]
fn sessions_and_history_survive_odd_input() {
    let sessions = parse_sessions(json!([{ "sessionId": "s1", "title": "Fix the build", "firstPrompt": null, "lastModified": 1.0, "createdAt": null, "gitBranch": null, "fileSize": null }]));
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].title, "Fix the build");
    assert!(parse_sessions(json!("nope")).is_empty());
    let history = json!([
        { "id": "e", "ts": 1.0, "category": "message", "parentToolUseId": null, "kind": "user_message", "text": "hi", "attachmentCount": 0 },
        { "kind": "not-an-event" }
    ]);
    assert_eq!(parse_history(&history).len(), 1);
    assert!(parse_history(&json!(null)).is_empty());
}

#[test]
fn commands_are_read_from_chat_info_and_nameless_ones_are_dropped() {
    let answer = json!({ "commands": [
        { "name": "review", "description": "Review the changes", "argumentHint": "<pr>", "builtin": false },
        { "name": "", "description": "no name" },
        { "name": "compact" }
    ] });
    let commands = parse_commands(&answer);
    assert_eq!(commands.len(), 2);
    assert_eq!((commands[0].name.as_str(), commands[0].description.as_str(), commands[0].argument_hint.as_str(), commands[0].kind), ("review", "Review the changes", "<pr>", CommandKind::Command));
    assert_eq!(commands[1].description, "");
    assert!(parse_commands(&json!({})).is_empty());
}
