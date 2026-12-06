use super::*;

fn hook(event: &str, matcher: Option<&str>) -> HookCommand {
    HookCommand { event: event.to_owned(), matcher: matcher.map(str::to_owned), command: "echo".to_owned(), timeout_secs: None, plugin_root: None, source: "test".to_owned() }
}

#[test]
fn parses_matcher_timeout_and_plugin_root() {
    let settings = json!({"hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": " ./check.sh ", "timeout": 5}]}]}});
    let found = hooks_from_settings(&settings, Some(Path::new("/plugins/x")), "plugin x");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].event, "PreToolUse");
    assert_eq!(found[0].matcher.as_deref(), Some("Bash"));
    assert_eq!(found[0].command, "./check.sh");
    assert_eq!(found[0].timeout_secs, Some(5));
    assert_eq!(found[0].plugin_root.as_deref(), Some(Path::new("/plugins/x")));
    assert_eq!(found[0].source, "plugin x");
}

#[test]
fn accepts_the_events_object_itself_and_untyped_handlers() {
    let events = json!({"Stop": [{"hooks": [{"command": "a"}, {"type": "prompt", "command": "b"}, {"type": "command"}]}]});
    let found = hooks_from_settings(&events, None, "settings");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].command, "a");
    assert_eq!(found[0].matcher, None);
}

#[test]
fn ignores_malformed_settings() {
    assert!(hooks_from_settings(&json!("nope"), None, "s").is_empty());
    assert!(hooks_from_settings(&json!({"Stop": "x"}), None, "s").is_empty());
}

#[test]
fn matcher_missing_empty_or_star_matches_everything() {
    assert!(matches(None, "Bash"));
    assert!(matches(Some(""), "Bash"));
    assert!(matches(Some("*"), "anything"));
}

#[test]
fn matcher_is_anchored_regex() {
    assert!(matches(Some("Edit|Write"), "Write"));
    assert!(!matches(Some("Edit|Write"), "MultiEdit"));
    assert!(matches(Some("mcp__github__.*"), "mcp__github__create_issue"));
    assert!(matches(Some("Bash"), "Bash"));
    assert!(!matches(Some("Bash"), "BashOutput"));
}

#[test]
fn invalid_regex_compares_exactly() {
    assert!(matches(Some("Bash("), "Bash("));
    assert!(!matches(Some("Bash("), "Bash"));
}

#[test]
fn matching_filters_by_event_and_tool() {
    let hooks = vec![hook("PreToolUse", Some("Bash")), hook("PreToolUse", Some("Edit")), hook("PostToolUse", None), hook("Stop", Some("Bash"))];
    assert_eq!(matching(&hooks, "PreToolUse", Some("Bash")).len(), 1);
    assert_eq!(matching(&hooks, "PostToolUse", Some("Read")).len(), 1);
    assert_eq!(matching(&hooks, "Stop", None).len(), 1);
    assert!(matching(&hooks, "UserPromptSubmit", None).is_empty());
}

#[test]
fn matching_session_start_uses_the_source() {
    let hooks = vec![hook("SessionStart", Some("startup|resume")), hook("SessionStart", Some("clear"))];
    assert_eq!(matching(&hooks, "SessionStart", Some("resume")).len(), 1);
    assert_eq!(matching(&hooks, "SessionStart", Some("compact")).len(), 0);
}

#[test]
fn exit_two_denies_pre_tool_use() {
    let verdict = interpret("PreToolUse", Some(2), "", " no way \n");
    assert_eq!(verdict.decision, Some(HookDecision::Deny));
    assert_eq!(verdict.reason.as_deref(), Some("no way"));
    assert!(verdict.blocked());
}

#[test]
fn exit_two_blocks_prompt_stop_and_post_tool_use() {
    for event in ["UserPromptSubmit", "Stop", "PostToolUse"] {
        let verdict = interpret(event, Some(2), "", "bad");
        assert_eq!(verdict.block.as_deref(), Some("bad"));
        assert_eq!(verdict.decision, None);
    }
    assert!(!interpret("SessionStart", Some(2), "", "bad").blocked());
}

#[test]
fn other_exit_codes_are_non_blocking() {
    assert_eq!(interpret("PreToolUse", Some(1), "{\"decision\":\"block\"}", "x"), HookVerdict::default());
    assert_eq!(interpret("PreToolUse", None, "", "timed out"), HookVerdict::default());
}

#[test]
fn json_permission_decision_for_pre_tool_use() {
    let stdout = r#"{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"ask","permissionDecisionReason":"sure?"}}"#;
    let verdict = interpret("PreToolUse", Some(0), stdout, "");
    assert_eq!(verdict.decision, Some(HookDecision::Ask));
    assert_eq!(verdict.reason.as_deref(), Some("sure?"));
}

#[test]
fn json_legacy_decisions_for_pre_tool_use() {
    let approve = interpret("PreToolUse", Some(0), r#"{"decision":"approve","reason":"fine"}"#, "");
    assert_eq!(approve.decision, Some(HookDecision::Allow));
    let block = interpret("PreToolUse", Some(0), r#"{"decision":"block","reason":"no"}"#, "");
    assert_eq!(block.decision, Some(HookDecision::Deny));
    assert_eq!(block.reason.as_deref(), Some("no"));
}

#[test]
fn json_block_for_other_events() {
    let verdict = interpret("UserPromptSubmit", Some(0), r#"{"decision":"block","reason":"nope"}"#, "");
    assert_eq!(verdict.block.as_deref(), Some("nope"));
}

#[test]
fn json_continue_false_blocks_with_stop_reason() {
    let verdict = interpret("Stop", Some(0), r#"{"continue":false,"stopReason":"halt"}"#, "");
    assert_eq!(verdict.block.as_deref(), Some("halt"));
}

#[test]
fn json_additional_context_is_collected() {
    let stdout = r#"{"hookSpecificOutput":{"additionalContext":"remember"}}"#;
    assert_eq!(interpret("PostToolUse", Some(0), stdout, "").context, vec!["remember".to_owned()]);
}

#[test]
fn plain_stdout_is_context_for_prompt_and_session_start_only() {
    assert_eq!(interpret("UserPromptSubmit", Some(0), " extra \n", "").context, vec!["extra".to_owned()]);
    assert_eq!(interpret("SessionStart", Some(0), "hello", "").context, vec!["hello".to_owned()]);
    assert!(interpret("PreToolUse", Some(0), "hello", "").context.is_empty());
    assert!(interpret("UserPromptSubmit", Some(0), "", "").context.is_empty());
}

#[test]
fn combine_deny_beats_ask_beats_allow() {
    let allow = HookVerdict { decision: Some(HookDecision::Allow), reason: Some("a".to_owned()), ..HookVerdict::default() };
    let ask = HookVerdict { decision: Some(HookDecision::Ask), reason: Some("b".to_owned()), ..HookVerdict::default() };
    let deny = HookVerdict { decision: Some(HookDecision::Deny), reason: Some("c".to_owned()), ..HookVerdict::default() };
    assert_eq!(combine(&[allow.clone(), ask.clone()]).decision, Some(HookDecision::Ask));
    let all = combine(&[allow, ask, deny]);
    assert_eq!(all.decision, Some(HookDecision::Deny));
    assert_eq!(all.reason.as_deref(), Some("c"));
}

#[test]
fn combine_joins_blocks_and_keeps_context_order() {
    let first = HookVerdict { block: Some("one".to_owned()), context: vec!["x".to_owned()], ..HookVerdict::default() };
    let second = HookVerdict { block: Some("two".to_owned()), context: vec!["y".to_owned()], ..HookVerdict::default() };
    let outcome = combine(&[first, second]);
    assert_eq!(outcome.block.as_deref(), Some("one\ntwo"));
    assert_eq!(outcome.context, vec!["x".to_owned(), "y".to_owned()]);
    assert_eq!(combine(&[]), HookOutcome::default());
}

#[test]
fn plugin_root_is_expanded_with_forward_slashes() {
    let root = Path::new(r"C:\plugins\x");
    assert_eq!(expand_plugin_root("${CLAUDE_PLUGIN_ROOT}/a.sh && $CLAUDE_PLUGIN_ROOT/b", Some(root)), "C:/plugins/x/a.sh && C:/plugins/x/b");
    assert_eq!(expand_plugin_root("${CLAUDE_PLUGIN_ROOT}/a", None), "${CLAUDE_PLUGIN_ROOT}/a");
}

#[test]
fn claude_tool_maps_shell() {
    let (name, input) = claude_tool("shell", Some("execute"), &json!({"command": "ls", "description": "list"}));
    assert_eq!(name, "Bash");
    assert_eq!(input, json!({"command": "ls", "description": "list"}));
    assert_eq!(claude_tool("custom", Some("execute"), &json!({})).0, "Bash");
}

#[test]
fn claude_tool_maps_read_with_path() {
    let (name, input) = claude_tool("read", None, &json!({"path": "/a.txt"}));
    assert_eq!(name, "Read");
    assert_eq!(input, json!({"file_path": "/a.txt"}));
    let (_, input) = claude_tool("read", None, &json!({"filePath": "/b.txt"}));
    assert_eq!(input, json!({"file_path": "/b.txt"}));
}

#[test]
fn claude_tool_maps_edit_keys_to_snake_case() {
    let (name, input) = claude_tool("Edit", Some("edit"), &json!({"filePath": "/a", "oldString": "x", "newString": "y", "replaceAll": true}));
    assert_eq!(name, "Edit");
    assert_eq!(input, json!({"file_path": "/a", "old_string": "x", "new_string": "y", "replace_all": true}));
}

#[test]
fn claude_tool_maps_task_and_leaves_unknown_alone() {
    let (name, input) = claude_tool("task", None, &json!({"subagentType": "general"}));
    assert_eq!(name, "Task");
    assert_eq!(input, json!({"subagent_type": "general"}));
    let raw = json!({"someKey": 1});
    assert_eq!(claude_tool("github_create_issue", Some("other"), &raw), ("github_create_issue".to_owned(), raw));
}

#[test]
fn payload_has_the_common_fields_and_merges_the_event_fields() {
    let value = payload("PreToolUse", "s1", Path::new("/work"), json!({"tool_name": "Bash", "tool_input": {"command": "ls"}}));
    assert_eq!(value["session_id"], "s1");
    assert_eq!(value["transcript_path"], "");
    assert_eq!(value["cwd"], "/work");
    assert_eq!(value["hook_event_name"], "PreToolUse");
    assert_eq!(value["tool_name"], "Bash");
    assert_eq!(value["tool_input"]["command"], "ls");
}
