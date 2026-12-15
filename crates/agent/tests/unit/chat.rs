use std::collections::HashMap;

use serde_json::json;

use super::*;

fn open() -> ChatOpen {
    ChatOpen { chat_id: "c1".into(), cwd: "C:/work".into(), ..ChatOpen::default() }
}

#[test]
fn args_match_what_the_sdk_passes() {
    let mut chat = open();
    chat.model = Some("haiku".into());
    chat.permission_mode = Some("acceptEdits".into());
    chat.resume = Some("s-1".into());
    chat.allowed_tools = vec!["Bash(npm test:*)".into(), "Read".into()];
    chat.lean = true;
    chat.orchestration = Some(ChatOrchestration { load_explicitly: true, plugin_path: Some("C:/plugins/team".into()), ..ChatOrchestration::default() });
    let args = chat_args(&chat, &[]);
    let joined = args.join(" ");
    assert!(joined.starts_with("--output-format stream-json --verbose --input-format stream-json --permission-prompt-tool stdio"));
    for expected in [
        "--model haiku",
        "--resume s-1",
        "--allowedTools Bash(npm test:*),Read",
        "--setting-sources user,project,local",
        "--strict-mcp-config",
        "--allow-dangerously-skip-permissions --permission-mode acceptEdits",
        "--include-hook-events",
        "--include-partial-messages",
        "--plugin-dir C:/plugins/team",
        "--replay-user-messages",
    ] {
        assert!(joined.contains(expected), "missing {expected} in {joined}");
    }
    assert!(!joined.contains("--fork-session"));
    assert!(!joined.contains("--effort"));
}

#[test]
fn the_plugin_is_not_passed_when_claude_code_loads_it_itself() {
    let mut chat = open();
    chat.orchestration = Some(ChatOrchestration { load_explicitly: false, plugin_path: Some("C:/plugins/team".into()), ..ChatOrchestration::default() });
    assert!(!chat_args(&chat, &[]).iter().any(|arg| arg == "--plugin-dir"));
}

#[test]
fn chat_settings_are_passed_only_when_given() {
    let mut chat = open();
    assert!(!chat_args(&chat, &[]).iter().any(|arg| arg == "--settings"));
    chat.settings = Some(json!({ "outputStyle": "default" }));
    let args = chat_args(&chat, &[]);
    let at = args.iter().position(|arg| arg == "--settings");
    assert_eq!(at.and_then(|at| args.get(at + 1)).map(String::as_str), Some(r#"{"outputStyle":"default"}"#));
}

#[test]
fn the_environment_drops_credential_overrides_and_keeps_user_choices() {
    let mut chat = open();
    chat.env = HashMap::from([("CUCICODE_SECRET".into(), "s".into())]);
    chat.orchestration = Some(ChatOrchestration {
        env: HashMap::from([("ORCH_REPOS".into(), "a,b".into()), ("ANTHROPIC_BASE_URL".into(), "x".into()), ("Path".into(), "C:/shim".into())]),
        ..ChatOrchestration::default()
    });
    let host = [("ANTHROPIC_API_KEY".to_owned(), "k".to_owned()), ("CAVEMAN_DEFAULT_MODE".to_owned(), "off".to_owned()), ("NODE_OPTIONS".to_owned(), "--x".to_owned())];
    let env = agent_env(host, &chat);
    assert!(!env.contains_key("ANTHROPIC_API_KEY"));
    assert!(!env.contains_key("NODE_OPTIONS"));
    assert!(!env.contains_key("ANTHROPIC_BASE_URL"));
    assert_eq!(env.get("CAVEMAN_DEFAULT_MODE").map(String::as_str), Some("off"));
    assert_eq!(env.get("CAVEMAN_SUBAGENT_MATCHER").map(String::as_str), Some("^(?!nexttech-toolkit:|cucicode:|cucicode-extras:)"));
    assert_eq!(env.get("ORCH_REPOS").map(String::as_str), Some("a,b"));
    assert_eq!(env.get("Path").map(String::as_str), Some("C:/shim"));
    assert_eq!(env.get("CUCICODE_SECRET").map(String::as_str), Some("s"));
    assert_eq!(env.get("CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING").map(String::as_str), Some("true"));
    assert_eq!(env.get("CLAUDE_CODE_ENTRYPOINT").map(String::as_str), Some("sdk-ts"));
}

#[test]
fn attachments_become_the_blocks_the_sdk_sends() {
    let image = Attachment { name: "a.png".into(), media_type: "image/png".into(), data_base64: "AAAA".into() };
    assert_eq!(attachment_block(&image), json!({ "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "AAAA" } }));
    let text = Attachment { name: "notes.txt".into(), media_type: "text/plain".into(), data_base64: "aGVsbG8=".into() };
    assert_eq!(attachment_block(&text), json!({ "type": "document", "title": "notes.txt", "source": { "type": "text", "media_type": "text/plain", "data": "hello" } }));
    let pdf = Attachment { name: "d.pdf".into(), media_type: "application/pdf".into(), data_base64: "JVBE".into() };
    assert_eq!(attachment_block(&pdf)["source"]["type"], "base64");
}

#[test]
fn open_parameters_read_the_ui_request() {
    let parsed: ChatOpen = serde_json::from_value(json!({ "chatId": "c1", "cwd": "C:/w", "forkSession": true, "maxTurns": 3, "allowedTools": ["Read"], "orchestration": { "context": "ctx", "pluginPath": "C:/p", "loadExplicitly": true, "env": {}, "pipelines": [] } })).unwrap();
    assert!(parsed.fork_session);
    assert_eq!(parsed.max_turns, Some(3));
    assert_eq!(parsed.orchestration.and_then(|orchestration| orchestration.context), Some("ctx".into()));
}

#[test]
fn the_handed_over_conversation_is_left_out_of_the_message() {
    assert_eq!(without_handoff("This conversation started with OpenCode…\n<previous-conversation>\nUser: hi\n</previous-conversation>\n\nWhat next?"), "What next?");
    assert_eq!(without_handoff("plain prompt"), "plain prompt");
}
