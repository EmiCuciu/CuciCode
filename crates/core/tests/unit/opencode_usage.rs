use serde_json::json;

use super::*;

#[test]
fn opencode_stats_merge_model_variants_and_sort_by_steps() {
    let tokens = |input: u64| json!({ "input": input, "output": 2, "reasoning": 3, "cache": { "read": 4, "write": 5 } });
    let stats = json!({
        "sessions": 2, "prompts": 3, "steps": 9, "tokens": tokens(10), "cost": 0.5,
        "models": [
            { "model": { "id": "kimi", "providerID": "nvidia" }, "steps": 2, "tokens": tokens(1), "cost": 0.0 },
            { "model": { "id": "big-pickle", "providerID": "opencode", "variant": "default" }, "steps": 4, "tokens": tokens(1), "cost": 0.25 },
            { "model": { "id": "big-pickle", "providerID": "opencode" }, "steps": 3, "tokens": tokens(1), "cost": 0.25 }
        ]
    });
    let usage = parse_opencode_stats(&stats).unwrap();
    assert_eq!((usage.sessions, usage.prompts, usage.steps, usage.cost), (2, 3, 9, 0.5));
    assert_eq!(usage.tokens, OpenCodeTokens { input: 10, output: 2, reasoning: 3, cache_read: 4, cache_write: 5 });
    assert_eq!(usage.models.iter().map(|model| (model.model.as_str(), model.steps)).collect::<Vec<_>>(), [("opencode/big-pickle", 7), ("nvidia/kimi", 2)]);
    assert_eq!(usage.models[0].tokens.input, 2);
    assert_eq!(usage.models[0].cost, 0.5);
    assert!(parse_opencode_stats(&json!({ "error": "nope" })).is_none());
}
