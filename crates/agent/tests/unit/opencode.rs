use std::collections::HashMap;

use serde_json::json;

use super::*;
use crate::chat::ChatOrchestration;
use crate::claude_hooks;

#[test]
fn only_the_opencode_provider_opens_an_opencode_chat() {
    assert!(wants_opencode(Some("opencode")));
    assert!(!wants_opencode(Some("claude")));
    assert!(!wants_opencode(None));
}

#[test]
fn every_tool_asks_and_the_claude_rules_load_as_instructions() {
    let config = opencode_config(Some(Path::new("ctx.md")), &ClaudeSetup::default());
    assert_eq!(config["permissions"], json!([{ "action": "*", "resource": "*", "effect": "ask" }]));
    assert_eq!(config["instructions"], json!([".claude/rules/*.md", "~/.claude/rules/*.md", "ctx.md"]));
    assert!(config.get("agents").is_none());
}

#[test]
fn plugin_agents_commands_and_skills_reach_the_config() {
    let mut setup = ClaudeSetup::default();
    setup.agents.insert("cucicode-extras/rust-dev".into(), json!({ "mode": "all" }));
    setup.commands.insert("nexttech/ship".into(), json!({ "template": "Ship it" }));
    setup.skill_dirs.push(PathBuf::from("plugin/skills"));
    let config = opencode_config(None, &setup);
    assert_eq!(config["agents"]["cucicode-extras/rust-dev"]["mode"], json!("all"));
    assert_eq!(config["commands"]["nexttech/ship"]["template"], json!("Ship it"));
    assert_eq!(config["skills"][0], json!("plugin/skills"));
}

#[test]
fn the_environment_drops_anthropic_credentials_and_carries_the_config() {
    let open = ChatOpen {
        env: HashMap::from([("TEAM_KEY".to_owned(), "1".to_owned())]),
        orchestration: Some(ChatOrchestration { env: HashMap::from([("PLUGIN_KEY".to_owned(), "2".to_owned()), ("CLAUDE_X".to_owned(), "3".to_owned())]), ..ChatOrchestration::default() }),
        ..ChatOpen::default()
    };
    let host = [("ANTHROPIC_API_KEY".to_owned(), "secret".to_owned()), ("PATH".to_owned(), "/bin".to_owned())];
    let env = opencode_env(host, &open, None, &ClaudeSetup::default());
    assert!(!env.contains_key("ANTHROPIC_API_KEY"));
    assert!(!env.contains_key("CLAUDE_X"));
    assert_eq!(env.get("TEAM_KEY").map(String::as_str), Some("1"));
    assert_eq!(env.get("PLUGIN_KEY").map(String::as_str), Some("2"));
    assert_eq!(env.get("PATH").map(String::as_str), Some("/bin"));
    assert!(env.get("OPENCODE_CONFIG_CONTENT").is_some_and(|config| config.contains("\"ask\"")));
    assert_eq!(env.get("OPENCODE_DISABLE_CLAUDE_CODE_PROMPT").map(String::as_str), Some("1"));
}

fn caveman() -> OutputStyle {
    OutputStyle { name: "ADHD Caveman".into(), plugin: Some("cucicode-extras".into()), description: None, prompt: "Action first.".into(), keep_coding_instructions: true }
}

#[test]
fn the_instructions_hold_memory_team_context_style_and_session_context_in_order() {
    let instructions = Instructions { memory: "# Memory".into(), team_context: Some("Team".into()), style: Some(caveman()), session_context: vec!["Started".into()] };
    let text = instructions.text();
    let positions: Vec<usize> = ["# Memory", "Team", "ADHD Caveman", "Session start context"].iter().map(|part| text.find(part).expect("every part")).collect();
    assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(Instructions::default().text().is_empty());
}

#[test]
fn styles_are_offered_with_default_first() {
    assert_eq!(style_ids(&[caveman()]), ["default", "cucicode-extras:ADHD Caveman"]);
}

#[test]
fn waiting_context_comes_first_except_for_slash_commands() {
    let context = vec!["Earlier conversation".to_owned()];
    let blocks = message_blocks("go on", &[], &context);
    assert_eq!(blocks[0]["text"], json!("Earlier conversation"));
    assert_eq!(blocks[1]["text"], json!("go on"));
    assert_eq!(message_blocks("/review", &[], &context).len(), 1);
}

#[test]
fn only_hooks_that_blocked_failed_or_spoke_become_rows() {
    let run = |exit_code, output: &str, blocked| claude_hooks::HookRun { command: "guard.sh".into(), exit_code, output: output.into(), blocked };
    let outcome = HookOutcome { runs: vec![run(Some(0), "", false), run(Some(2), "no", true), run(Some(0), "note", false)], ..HookOutcome::default() };
    let events = hook_events(PRE_TOOL_USE, &outcome);
    assert_eq!(events.len(), 2);
    assert!(matches!(&events[0], TimelineEvent::Hook { outcome: Some(result), exit_code: Some(2), .. } if result == "error"));
    assert!(matches!(&events[1], TimelineEvent::Hook { outcome: Some(result), .. } if result == "success"));
}

#[test]
fn hook_feedback_is_sent_back_as_one_message() {
    let prompt = feedback_prompt(&["fix the lint".to_owned(), "run the tests".to_owned()]);
    assert!(prompt.contains("fix the lint\n\nrun the tests"));
}

#[test]
fn the_context_file_name_is_safe_for_any_chat_id() {
    let path = context_file("project:a/b");
    assert_eq!(path.file_name().and_then(|name| name.to_str()), Some("project_a_b.md"));
}

#[test]
fn offers_the_nvidia_nim_models_only_with_a_key() {
    let open = ChatOpen::default();
    let config = |env: Vec<(String, String)>| -> Value { serde_json::from_str(&opencode_env(env, &open, None, &ClaudeSetup::default())[CONFIG_VARIABLE]).unwrap() };
    assert!(config(Vec::new()).get("provider").is_none());
    let with_key = config(vec![(NIM_KEY_VARIABLE.into(), "nvapi-test".into())]);
    assert_eq!(with_key["provider"]["nvidia"]["options"]["apiKey"], json!("{env:NVIDIA_API_KEY}"));
    assert_eq!(with_key["provider"]["nvidia"]["models"].as_object().map(Map::len), Some(NIM_MODELS.len()));
}
