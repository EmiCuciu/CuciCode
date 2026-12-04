use serde_json::json;

use super::*;

fn ask(broker: &PermissionBroker, suggestions: serde_json::Value) -> String {
    let request = json!({ "subtype": "can_use_tool", "tool_name": "Bash", "input": { "command": "ls" }, "tool_use_id": "toolu_1", "permission_suggestions": suggestions, "decision_reason": "not in the allow list" });
    match broker.request("chat-1", "cli-7", &request) {
        TimelineEvent::PermissionRequest { request_id, tool_name, input, description, can_remember, .. } => {
            assert_eq!(tool_name, "Bash");
            assert_eq!(input, json!({ "command": "ls" }));
            assert_eq!(description.as_deref(), Some("not in the allow list"));
            assert_eq!(can_remember, suggestions.as_array().is_some_and(|items| !items.is_empty()));
            request_id
        }
        other => panic!("unexpected event {other:?}"),
    }
}

#[test]
fn an_allowed_prompt_answers_the_cli_with_the_input_and_remembered_rules() {
    let broker = PermissionBroker::default();
    let rules = json!([{ "type": "addRules", "rules": [{ "toolName": "Bash" }] }]);
    let id = ask(&broker, rules.clone());
    let resolution = broker.respond(&id, &PermissionAnswer { allow: true, remember: true, ..PermissionAnswer::default() }).unwrap();
    assert_eq!(resolution.chat_id, "chat-1");
    assert_eq!(
        resolution.reply,
        json!({ "type": "control_response", "response": { "subtype": "success", "request_id": "cli-7", "response": { "behavior": "allow", "updatedInput": { "command": "ls" }, "updatedPermissions": rules, "toolUseID": "toolu_1" } } })
    );
    let event = serde_json::to_value(&resolution.event).unwrap();
    assert_eq!(event["kind"], "permission_resolved");
    assert_eq!(event["outcome"], "allowed");
    assert_eq!(event["id"], format!("{id}:resolved"));
    assert!(broker.respond(&id, &PermissionAnswer::default()).is_err());
}

#[test]
fn question_answers_are_added_to_the_input() {
    let broker = PermissionBroker::default();
    let id = ask(&broker, serde_json::Value::Null);
    let mut answers = serde_json::Map::new();
    answers.insert("Which one?".into(), json!("The second"));
    let resolution = broker.respond(&id, &PermissionAnswer { allow: true, answers: Some(answers), ..PermissionAnswer::default() }).unwrap();
    assert_eq!(resolution.reply["response"]["response"]["updatedInput"], json!({ "command": "ls", "answers": { "Which one?": "The second" } }));
    assert!(resolution.reply["response"]["response"].get("updatedPermissions").is_none());
}

#[test]
fn a_denied_prompt_carries_the_message_claude_reads() {
    let broker = PermissionBroker::default();
    let id = ask(&broker, json!([]));
    let resolution = broker.respond(&id, &PermissionAnswer::default()).unwrap();
    assert_eq!(resolution.reply["response"]["response"]["behavior"], "deny");
    assert_eq!(resolution.reply["response"]["response"]["message"], "Denied by the user");
}

#[test]
fn cancelled_prompts_close_their_cards() {
    let broker = PermissionBroker::default();
    let first = ask(&broker, json!([]));
    assert!(broker.cancel_cli_request("chat-1", "cli-7").is_some());
    assert!(broker.respond(&first, &PermissionAnswer::default()).is_err());
    ask(&broker, json!([]));
    ask(&broker, json!([]));
    assert_eq!(broker.cancel_chat("chat-1").len(), 2);
    assert!(broker.cancel_chat("chat-1").is_empty());
}
