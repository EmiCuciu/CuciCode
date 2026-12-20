use serde_json::json;

use super::*;

#[test]
fn provider_model_names_are_kept() {
    assert_eq!(stage_model(Some("opencode/big-pickle")).as_deref(), Some("opencode/big-pickle"));
    assert_eq!(stage_model(Some("nvidia/moonshotai/kimi-k3.1-pro")).as_deref(), Some("nvidia/moonshotai/kimi-k3.1-pro"));
    assert_eq!(stage_model(Some("sonnet")), None);
    assert_eq!(stage_model(None), None);
}

#[test]
fn agent_names_become_opencode_ids() {
    assert_eq!(agent_id("kit:planner"), "kit/planner");
    assert_eq!(agent_id("planner"), "planner");
}

#[test]
fn the_prompt_carries_the_agent_and_asks_for_the_schema_last() {
    let schema = json!({ "type": "object" });
    let prompt = stage_prompt("Plan it.", Some("You plan."), Some(&schema));
    let positions: Vec<usize> = ["You plan.", "Plan it.", "```json"].iter().map(|part| prompt.find(part).expect("every part")).collect();
    assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(stage_prompt("Plan it.", None, None), "Plan it.");
}

#[test]
fn the_result_comes_from_the_last_json_block() {
    let reply = "Done.\n```json\n{\"a\": 1}\n```\nmore\n```json\n{\"ok\": true}\n```";
    assert_eq!(structured_result(reply).and_then(|result| result.get("ok").cloned()), Some(json!(true)));
    assert_eq!(structured_result("no json here"), None);
    assert_eq!(structured_result("```json\n[1, 2]\n```"), None);
}

#[test]
fn a_stage_runs_in_opencode_only_when_asked() {
    assert!(wants_opencode(&StageRequest { provider: Some("opencode".into()), ..StageRequest::default() }));
    assert!(!wants_opencode(&StageRequest::default()));
}
