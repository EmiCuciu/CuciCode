use super::*;

fn initialize_answer() -> Value {
    json!({
        "commands": [
            { "name": "compact", "description": "Clear history", "argumentHint": "<instructions>", "builtin": true },
            { "name": "deploy", "description": "Ship it", "argumentHint": "" }
        ],
        "agents": [],
        "output_style": "default",
        "available_output_styles": ["default", "Explanatory"],
        "models": [
            { "value": "default", "resolvedModel": "claude-sonnet-5", "displayName": "Default", "description": "Recommended", "supportsEffort": true, "supportedEffortLevels": ["low", "high"] },
            { "value": "haiku", "displayName": "Haiku", "description": "Fast" }
        ],
        "account": { "email": "a@b.c", "subscriptionType": "max", "apiKeySource": "none", "tokenSource": "claude.ai" }
    })
}

fn usage_answer() -> Value {
    json!({
        "categories": [
            { "id": "system_prompt", "name": "System prompt", "tokens": 3000, "color": "x", "kind": "used" },
            { "name": "Free space", "tokens": 150000.0, "color": "y", "kind": "free" }
        ],
        "totalTokens": 12000, "maxTokens": 160000, "rawMaxTokens": 200000, "percentage": 6.0,
        "mcpTools": [
            { "name": "a", "serverName": "git", "tokens": 100, "isLoaded": true },
            { "name": "b", "serverName": "git", "tokens": 50 },
            { "name": "c", "serverName": "web", "tokens": 900, "isLoaded": false },
            { "name": "d", "serverName": "idle", "tokens": 0 }
        ],
        "mcpInstructions": [{ "serverName": "git", "tokens": 25 }, { "serverName": "docs", "tokens": 175 }],
        "memoryFiles": [{ "path": "CLAUDE.md", "type": "Project", "tokens": 40 }, { "path": "a.md", "type": "User", "tokens": 40 }, { "path": "empty.md", "type": "User", "tokens": 0 }],
        "skills": { "skillFrontmatter": [{ "name": "rust", "pluginName": "cucicode-extras", "tokens": 30 }, { "name": "plain", "tokens": 60 }] },
        "agents": [{ "agentType": "reviewer", "source": "plugin", "tokens": 70 }]
    })
}

fn sources(list: &[ContextSource]) -> Vec<(&str, u64)> {
    list.iter().map(|source| (source.name.as_str(), source.tokens)).collect()
}

#[test]
fn initialize_sends_only_what_was_asked() {
    assert_eq!(initialize(&InitializeOptions::default()), json!({ "subtype": "initialize" }));
    let options = InitializeOptions { append_system_prompt: Some("Team rules".into()), skills: Some(vec!["rust".into()]), forward_subagent_text: true, sdk_mcp_servers: Vec::new() };
    assert_eq!(initialize(&options), json!({ "subtype": "initialize", "appendSystemPrompt": "Team rules", "skills": ["rust"], "forwardSubagentText": true }));
    let empty = InitializeOptions { append_system_prompt: Some(String::new()), skills: Some(vec![]), ..InitializeOptions::default() };
    assert_eq!(initialize(&empty), json!({ "subtype": "initialize", "skills": [] }));
}

#[test]
fn requests_use_the_sdk_subtypes_and_field_names() {
    assert_eq!(set_model(Some("haiku")), json!({ "subtype": "set_model", "model": "haiku" }));
    assert_eq!(set_model(None), json!({ "subtype": "set_model" }));
    assert_eq!(set_permission_mode("plan"), json!({ "subtype": "set_permission_mode", "mode": "plan" }));
    assert_eq!(interrupt(), json!({ "subtype": "interrupt" }));
    assert_eq!(context_usage_request(), json!({ "subtype": "get_context_usage", "detail": "full" }));
    assert_eq!(mcp_status(), json!({ "subtype": "mcp_status" }));
    assert_eq!(mcp_toggle("git", false), json!({ "subtype": "mcp_toggle", "serverName": "git", "enabled": false }));
    assert_eq!(update_local_settings(json!({ "outputStyle": "Explanatory" })), json!({ "subtype": "update_settings", "source": "localSettings", "settings": { "outputStyle": "Explanatory" } }));
    assert_eq!(rewind_files("u1", true), json!({ "subtype": "rewind_files", "user_message_id": "u1", "dry_run": true }));
}

#[test]
fn context_usage_sums_filters_and_sorts_the_sources() {
    let usage = context_usage(&usage_answer());
    assert_eq!((usage.used_tokens, usage.max_tokens, usage.percentage), (12000, 200000, 6.0));
    assert_eq!(usage.categories[0], ContextCategory { id: Some("system_prompt".into()), name: "System prompt".into(), tokens: 3000, kind: "used".into() });
    assert_eq!(usage.categories[1].id, None);
    assert_eq!(usage.categories[1].tokens, 150000);
    assert_eq!(sources(&usage.mcp_servers), [("docs", 175), ("git", 175)]);
    assert_eq!(sources(&usage.memory_files), [("CLAUDE.md", 40), ("a.md", 40)]);
    assert_eq!(sources(&usage.skills), [("plain", 60), ("cucicode-extras:rust", 30)]);
    assert_eq!(sources(&usage.agents), [("reviewer", 70)]);
}

#[test]
fn context_usage_serializes_as_the_protocol_type() {
    let value = serde_json::to_value(context_usage(&usage_answer())).unwrap();
    assert_eq!(value["usedTokens"], 12000);
    assert_eq!(value["categories"][1]["id"], Value::Null);
    assert!(value["mcpServers"].is_array() && value["memoryFiles"].is_array());
}

#[test]
fn context_usage_survives_an_empty_answer() {
    let usage = context_usage(&json!({}));
    assert_eq!((usage.used_tokens, usage.max_tokens), (0, 0));
    assert!(usage.categories.is_empty() && usage.skills.is_empty() && usage.mcp_servers.is_empty());
    assert_eq!(context_usage(&Value::Null), usage);
}

#[test]
fn chat_info_takes_each_field_from_its_answer() {
    let mcp = json!({ "mcpServers": [{ "name": "git", "status": "connected" }, { "name": "web", "status": "failed", "error": "boom" }] });
    let info = chat_info(Some(&initialize_answer()), None, Some(&usage_answer()), Some(&mcp));
    assert_eq!(info.models.len(), 2);
    assert_eq!(
        info.models[0],
        ModelOption {
            value: "default".into(),
            display_name: "Default".into(),
            description: "Recommended".into(),
            effort_levels: vec!["low".into(), "high".into()],
            resolved_model: Some("claude-sonnet-5".into())
        }
    );
    assert_eq!((info.models[1].effort_levels.len(), info.models[1].resolved_model.clone()), (0, None));
    assert_eq!(info.commands[0], CommandOption { name: "compact".into(), description: "Clear history".into(), argument_hint: "<instructions>".into(), builtin: true });
    assert!(!info.commands[1].builtin);
    assert_eq!((info.subscription_type.as_deref(), info.auth_source.as_deref()), (Some("max"), Some("claude.ai")));
    assert_eq!((info.output_style.as_deref(), info.output_styles.len()), (Some("default"), 2));
    assert!(info.context.is_some());
    assert_eq!(info.mcp_servers[1], McpServerState { name: "web".into(), status: "failed".into(), error: Some("boom".into()) });
}

#[test]
fn chat_info_prefers_newer_commands_and_falls_back_on_api_key() {
    let mut init = initialize_answer();
    init["account"] = json!({ "apiKeySource": "env" });
    let changed = json!({ "commands": [{ "name": "fresh", "description": "", "argumentHint": "" }] });
    let info = chat_info(Some(&init), Some(&changed), None, None);
    assert_eq!(info.commands.len(), 1);
    assert_eq!(info.commands[0].name, "fresh");
    assert_eq!(info.auth_source.as_deref(), Some("env"));
    assert!(info.context.is_none() && info.mcp_servers.is_empty());
}

#[test]
fn chat_info_without_answers_is_empty() {
    let info = chat_info(None, None, None, None);
    assert!(info.models.is_empty() && info.commands.is_empty() && info.output_styles.is_empty());
    assert_eq!((info.subscription_type.clone(), info.output_style.clone()), (None, None));
    let value = serde_json::to_value(&info).unwrap();
    assert_eq!(value["subscriptionType"], Value::Null);
    assert_eq!(value["outputStyles"], json!([]));
}

#[test]
fn rewind_result_reads_a_preview_and_a_refusal() {
    let preview = rewind_result(&json!({ "canRewind": true, "filesChanged": ["a.rs", "b.rs"], "insertions": 4, "deletions": 1 }));
    assert_eq!(preview, RewindResult { can_rewind: true, error: None, files_changed: vec!["a.rs".into(), "b.rs".into()], insertions: 4, deletions: 1 });
    let refused = rewind_result(&json!({ "canRewind": false, "error": "No checkpoint" }));
    assert_eq!((refused.can_rewind, refused.error.as_deref(), refused.files_changed.len()), (false, Some("No checkpoint"), 0));
    assert_eq!(serde_json::to_value(&refused).unwrap()["filesChanged"], json!([]));
}
