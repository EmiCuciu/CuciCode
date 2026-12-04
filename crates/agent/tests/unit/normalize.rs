use super::*;
use serde_json::json;

const LIVE: NormalizeContext = NormalizeContext { source: NormalizeSource::Live, now: Some(1000.0) };
const HISTORY: NormalizeContext = NormalizeContext { source: NormalizeSource::History, now: None };
const MARCH_12_0730_MS: f64 = 1_741_764_600_000.0;

fn contains(actual: &Value, expected: &Value) -> bool {
    match (actual, expected) {
        (Value::Object(a), Value::Object(e)) => e.iter().all(|(key, want)| a.get(key).is_some_and(|got| contains(got, want))),
        (Value::Array(a), Value::Array(e)) => a.len() == e.len() && a.iter().zip(e).all(|(got, want)| contains(got, want)),
        (Value::Number(a), Value::Number(e)) => a.as_f64() == e.as_f64(),
        _ => actual == expected,
    }
}

fn run(message: Value, ctx: &NormalizeContext) -> Vec<Value> {
    normalize_message(&message, ctx).iter().map(|event| serde_json::to_value(event).unwrap()).collect()
}

fn assert_matches(actual: &Value, expected: Value) {
    assert!(contains(actual, &expected), "expected {expected} in {actual}");
}

fn kinds(events: &[Value]) -> Vec<&str> {
    events.iter().map(|event| event["kind"].as_str().unwrap()).collect()
}

fn system(fields: Value) -> Value {
    let mut message = json!({ "type": "system", "uuid": "sys" });
    message.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
    run(message, &LIVE).remove(0)
}

#[test]
fn classify_tool_routes_subagent_skill_mcp_and_plain_tools() {
    let classify = |name: &str, input: Value| {
        let class = classify_tool(name, &input);
        let mut value = json!({ "category": class.category });
        if let Some(mcp) = class.mcp {
            value["mcp"] = serde_json::to_value(mcp).unwrap();
        }
        if let Some(skill) = class.skill_name {
            value["skillName"] = json!(skill);
        }
        if let Some(subagent) = class.subagent_type {
            value["subagentType"] = json!(subagent);
        }
        value
    };
    assert_eq!(classify("Agent", json!({ "subagent_type": "Explore" })), json!({ "category": "subagent", "subagentType": "Explore" }));
    assert_eq!(classify("Task", json!(null)), json!({ "category": "subagent", "subagentType": "general-purpose" }));
    assert_eq!(classify("Skill", json!({ "skill": "pdf" })), json!({ "category": "skill", "skillName": "pdf" }));
    assert_eq!(classify("Skill", json!({ "command": "x" })), json!({ "category": "skill", "skillName": "x" }));
    assert_eq!(classify("mcp__github__create_issue", json!({})), json!({ "category": "mcp", "mcp": { "server": "github", "tool": "create_issue" } }));
    assert_eq!(classify("mcp__a__b__c", json!({})), json!({ "category": "mcp", "mcp": { "server": "a", "tool": "b__c" } }));
    assert_eq!(classify("Bash", json!({ "command": "ls" })), json!({ "category": "tool" }));
}

#[test]
fn recorded_at_returns_the_transcript_timestamp_as_epoch_milliseconds() {
    assert_eq!(recorded_at(&json!({ "timestamp": "2025-03-12T07:30:00.000Z" })), Some(MARCH_12_0730_MS));
    assert_eq!(recorded_at(&json!({ "timestamp": "2025-03-12T09:30:00.500+02:00" })), Some(MARCH_12_0730_MS + 500.0));
}

#[test]
fn recorded_at_is_none_when_the_timestamp_is_missing_not_a_string_or_invalid() {
    assert_eq!(recorded_at(&json!({})), None);
    assert_eq!(recorded_at(&json!(null)), None);
    assert_eq!(recorded_at(&json!({ "timestamp": 1_741_764_600_000_u64 })), None);
    assert_eq!(recorded_at(&json!({ "timestamp": "not a date" })), None);
}

#[test]
fn history_events_are_stamped_through_a_per_message_context() {
    let message = json!({
        "type": "user", "uuid": "u1", "parent_tool_use_id": null,
        "timestamp": "2025-03-12T07:30:00.000Z", "message": { "content": "hi" }
    });
    let ctx = NormalizeContext { source: NormalizeSource::History, now: recorded_at(&message) };
    let events = run(message, &ctx);
    assert_matches(&events[0], json!({ "kind": "user_message", "ts": MARCH_12_0730_MS }));
}

#[test]
fn an_assistant_message_splits_into_text_thinking_and_tool_call_events() {
    let events = run(
        json!({
            "type": "assistant", "uuid": "a1", "parent_tool_use_id": null,
            "message": { "content": [
                { "type": "thinking", "thinking": "hmm" },
                { "type": "text", "text": "Hello" },
                { "type": "tool_use", "id": "t1", "name": "Read", "input": { "file_path": "x" } }
            ] }
        }),
        &LIVE,
    );
    assert_eq!(kinds(&events), ["thinking", "assistant_text", "tool_call"]);
    let ids: Vec<&str> = events.iter().map(|event| event["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["a1:0", "a1:1", "a1:2"]);
    assert_eq!(
        events[2],
        json!({
            "kind": "tool_call", "id": "a1:2", "ts": 1000.0, "category": "tool", "parentToolUseId": null,
            "toolUseId": "t1", "toolName": "Read", "input": { "file_path": "x" }
        })
    );
    assert_eq!(
        events[1],
        json!({
            "kind": "assistant_text", "id": "a1:1", "ts": 1000.0, "category": "message", "parentToolUseId": null,
            "messageId": "a1", "text": "Hello"
        })
    );
}

#[test]
fn blank_assistant_blocks_are_skipped_but_still_take_an_index() {
    let events = run(
        json!({
            "type": "assistant", "uuid": "a2",
            "message": { "content": [{ "type": "text", "text": "  " }, { "type": "text", "text": "x" }] }
        }),
        &LIVE,
    );
    assert_eq!(events.len(), 1);
    assert_matches(&events[0], json!({ "id": "a2:1" }));
}

#[test]
fn tool_results_come_from_live_user_messages_but_not_the_echoed_prompt_text() {
    let message = json!({
        "type": "user", "uuid": "u1", "parent_tool_use_id": null,
        "message": { "content": [
            { "type": "text", "text": "my prompt" },
            { "type": "tool_result", "tool_use_id": "t1", "content": [{ "type": "text", "text": "ok" }], "is_error": true }
        ] }
    });
    let live_events = run(message.clone(), &LIVE);
    assert_eq!(live_events.len(), 1);
    assert_eq!(
        live_events[0],
        json!({
            "kind": "tool_result", "id": "u1:1", "ts": 1000.0, "category": "tool", "parentToolUseId": null,
            "toolUseId": "t1", "content": "ok", "isError": true, "truncated": false
        })
    );
    assert_eq!(kinds(&run(message, &HISTORY)), ["user_message", "tool_result"]);
}

#[test]
fn the_prompt_given_to_a_subagent_shows_in_live_mode() {
    let events = run(json!({ "type": "user", "uuid": "u2", "parent_tool_use_id": "task1", "message": { "content": "explore the repo" } }), &LIVE);
    assert_eq!(
        events[0],
        json!({
            "kind": "user_message", "id": "u2:text", "ts": 1000.0, "category": "message", "parentToolUseId": "task1",
            "text": "explore the repo", "attachmentCount": 0
        })
    );
}

#[test]
fn synthetic_user_messages_and_attachments_are_handled() {
    let synthetic = json!({ "type": "user", "uuid": "u", "isSynthetic": true, "message": { "content": "x" } });
    assert!(run(synthetic, &HISTORY).is_empty());
    let attachments = json!({ "type": "user", "uuid": "u", "message": { "content": [{ "type": "image" }, { "type": "document" }] } });
    assert_matches(&run(attachments, &HISTORY)[0], json!({ "text": "", "attachmentCount": 2 }));
}

#[test]
fn very_long_tool_results_are_truncated_and_flagged() {
    let events = run(
        json!({
            "type": "user", "uuid": "u3", "parent_tool_use_id": null,
            "message": { "content": [{ "type": "tool_result", "tool_use_id": "t", "content": "x".repeat(MAX_RESULT_CHARS + 5) }] }
        }),
        &LIVE,
    );
    assert_matches(&events[0], json!({ "kind": "tool_result", "truncated": true }));
    assert_eq!(events[0]["content"].as_str().unwrap().len(), MAX_RESULT_CHARS);
}

#[test]
fn text_and_thinking_stream_deltas_become_stream_delta_events_and_the_rest_is_ignored() {
    let delta = |inner: Value| run(json!({ "type": "stream_event", "uuid": "s", "parent_tool_use_id": null, "event": inner }), &LIVE);
    assert_eq!(
        delta(json!({ "type": "content_block_delta", "index": 1, "delta": { "type": "text_delta", "text": "ab" } }))[0],
        json!({
            "kind": "stream_delta", "id": "s", "ts": 1000.0, "category": "message", "parentToolUseId": null,
            "blockIndex": 1, "deltaType": "text", "text": "ab"
        })
    );
    assert_matches(
        &delta(json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "thinking_delta", "thinking": "t" } }))[0],
        json!({ "deltaType": "thinking", "category": "thinking", "text": "t" }),
    );
    assert!(delta(json!({ "type": "message_start" })).is_empty());
    assert!(delta(json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "input_json_delta", "partial_json": "{" } })).is_empty());
}

#[test]
fn system_subtypes_map_to_typed_events() {
    assert_matches(
        &system(json!({ "subtype": "init", "session_id": "s1", "model": "m", "tools": ["Bash"], "mcp_servers": [{ "name": "gh", "status": "connected" }] })),
        json!({
            "kind": "system_init", "sessionId": "s1", "tools": ["Bash"], "authSource": "unknown", "effort": null,
            "mcpServers": [{ "name": "gh", "status": "connected" }], "plugins": []
        }),
    );
    assert_matches(
        &system(json!({ "subtype": "compact_boundary", "compact_metadata": { "trigger": "manual", "pre_tokens": 9 } })),
        json!({ "kind": "compaction", "category": "compaction", "trigger": "manual", "preTokens": 9, "postTokens": null }),
    );
    assert_matches(
        &system(json!({ "subtype": "hook_response", "hook_id": "h", "hook_name": "guard", "hook_event": "PreToolUse", "outcome": "error", "exit_code": 2, "output": "no" })),
        json!({ "kind": "hook", "phase": "finished", "outcome": "error", "exitCode": 2, "output": "no" }),
    );
    assert_matches(&system(json!({ "subtype": "hook_started", "hook_id": "h", "outcome": "success", "stdout": "out" })), json!({ "phase": "started", "outcome": null, "output": "out" }));
    assert_matches(
        &system(json!({ "subtype": "task_notification", "task_id": "k", "status": "completed", "summary": "done" })),
        json!({ "kind": "subagent", "phase": "finished", "status": "completed", "summary": "done", "usage": null }),
    );
    assert_matches(
        &system(json!({ "subtype": "task_progress", "status": "completed", "usage": { "total_tokens": 3, "tool_uses": 1, "duration_ms": 7 } })),
        json!({ "phase": "progress", "status": "running", "usage": { "totalTokens": 3, "toolUses": 1, "durationMs": 7 } }),
    );
    assert_matches(&system(json!({ "subtype": "something_new" })), json!({ "kind": "raw", "sdkType": "system", "sdkSubtype": "something_new" }));
}

#[test]
fn system_status_state_and_notice_subtypes() {
    assert_matches(&system(json!({ "subtype": "status", "status": "compacting" })), json!({ "kind": "status", "status": "compacting" }));
    assert_matches(&system(json!({ "subtype": "status", "status": 5 })), json!({ "kind": "status", "status": "5" }));
    assert!(run(json!({ "type": "system", "subtype": "status", "status": null }), &LIVE).is_empty());
    assert!(run(json!({ "type": "system", "subtype": "hook_progress" }), &LIVE).is_empty());
    assert_matches(&system(json!({ "subtype": "session_state_changed", "state": "requires_action" })), json!({ "kind": "session_state", "state": "requires_action" }));
    assert_matches(&system(json!({ "subtype": "session_state_changed", "state": "weird" })), json!({ "state": "idle" }));
    assert_matches(&system(json!({ "subtype": "informational", "level": "warning", "content": "careful" })), json!({ "kind": "notice", "level": "warning", "text": "careful" }));
    assert_matches(&system(json!({ "subtype": "conversation_reset" })), json!({ "kind": "notice", "level": "info", "text": "Conversation cleared" }));
    assert_matches(&system(json!({ "subtype": "local_command_output", "content": "out" })), json!({ "kind": "notice", "text": "out" }));
    let without_uuid = run(json!({ "type": "system", "subtype": "status", "status": "x" }), &LIVE);
    assert_matches(&without_uuid[0], json!({ "id": "system:status" }));
}

#[test]
fn result_usage_is_summarised_per_model_and_rate_limits_are_mapped() {
    let results = run(
        json!({
            "type": "result", "uuid": "r", "subtype": "success", "is_error": false, "duration_ms": 5, "num_turns": 1,
            "total_cost_usd": 0.01,
            "modelUsage": { "sonnet": { "inputTokens": 1, "outputTokens": 2, "cacheReadInputTokens": 3, "cacheCreationInputTokens": 4, "costUSD": 0.01, "contextWindow": 200000 } }
        }),
        &LIVE,
    );
    assert_eq!(
        results[0],
        json!({
            "kind": "result", "id": "r", "ts": 1000.0, "category": "result", "parentToolUseId": null,
            "subtype": "success", "isError": false, "durationMs": 5.0, "numTurns": 1.0, "estimatedCostUsd": 0.01,
            "modelUsage": { "sonnet": {
                "inputTokens": 1.0, "outputTokens": 2.0, "cacheReadInputTokens": 3.0,
                "cacheCreationInputTokens": 4.0, "costUsd": 0.01, "contextWindow": 200000.0
            } },
            "errors": []
        })
    );
    let limits = run(json!({ "type": "rate_limit_event", "uuid": "l", "rate_limit_info": { "status": "allowed_warning", "rateLimitType": "five_hour", "utilization": 0.8, "resetsAt": 123 } }), &LIVE);
    assert_eq!(
        limits[0],
        json!({
            "kind": "rate_limit", "id": "l", "ts": 1000.0, "category": "system", "parentToolUseId": null,
            "status": "allowed_warning", "window": "five_hour", "utilization": 0.8, "resetsAt": 123.0
        })
    );
}

#[test]
fn unknown_message_types_stay_visible_as_raw_events_and_noisy_ones_are_dropped() {
    assert_matches(&run(json!({ "type": "brand_new", "uuid": "n" }), &LIVE)[0], json!({ "kind": "raw", "id": "n", "sdkType": "brand_new" }));
    assert_matches(&run(json!({ "type": "brand_new" }), &LIVE)[0], json!({ "id": "raw:brand_new", "sdkSubtype": null }));
    assert!(run(json!({ "type": "tool_progress", "uuid": "p" }), &LIVE).is_empty());
    assert!(normalize_message(&json!(null), &LIVE).is_empty());
}

#[test]
fn flatten_tool_result_joins_text_blocks_and_marks_non_text_blocks() {
    assert_eq!(flatten_tool_result(&json!([{ "type": "text", "text": "a" }, { "type": "image" }])), "a\n[image]");
    assert_eq!(flatten_tool_result(&json!([{}, 3])), "[content]\n");
    assert_eq!(flatten_tool_result(&Value::Null), "");
    assert_eq!(flatten_tool_result(&json!({ "a": 1 })), "{\"a\":1}");
}
