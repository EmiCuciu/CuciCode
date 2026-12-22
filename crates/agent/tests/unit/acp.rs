use serde_json::json;

use super::*;

fn chunk(kind: &str, message_id: &str, text: &str) -> Value {
    json!({ "sessionUpdate": kind, "messageId": message_id, "content": { "type": "text", "text": text } })
}

#[test]
fn lines_are_told_apart_by_method_and_id() {
    assert_eq!(parse_incoming(r#"{"jsonrpc":"2.0","id":3,"result":{"ok":true}}"#), AcpIncoming::Response { id: 3, result: Ok(json!({ "ok": true })) });
    assert_eq!(parse_incoming(r#"{"jsonrpc":"2.0","id":4,"error":{"code":1,"message":"nope"}}"#), AcpIncoming::Response { id: 4, result: Err("nope".into()) });
    assert_eq!(
        parse_incoming(r#"{"jsonrpc":"2.0","id":0,"method":"session/request_permission","params":{"a":1}}"#),
        AcpIncoming::Request { id: json!(0), method: "session/request_permission".into(), params: json!({ "a": 1 }) }
    );
    assert_eq!(parse_incoming(r#"{"jsonrpc":"2.0","method":"session/update","params":{}}"#), AcpIncoming::Notification { method: "session/update".into(), params: json!({}) });
    assert_eq!(parse_incoming("not json"), AcpIncoming::Unparsed("not json".into()));
}

#[test]
fn chunks_stream_as_deltas_and_settle_into_one_message() {
    let mut timeline = AcpTimeline::default();
    let first = timeline.update(&chunk("agent_message_chunk", "m1", "Hel"));
    assert!(matches!(&first[..], [TimelineEvent::StreamDelta { delta_type, text, .. }] if delta_type == "text" && text == "Hel"));
    timeline.update(&chunk("agent_message_chunk", "m1", "lo"));
    let events = timeline.finish(Ok(&json!({ "stopReason": "end_turn" })), Some("opencode/big-pickle"), 12.0);
    assert!(matches!(&events[0], TimelineEvent::AssistantText { text, message_id, .. } if text == "Hello" && message_id == "m1"));
    assert!(matches!(&events[1], TimelineEvent::Result { is_error: false, subtype, .. } if subtype == "success"));
    assert!(matches!(&events[2], TimelineEvent::SessionState { state, .. } if state == "idle"));
}

#[test]
fn a_thought_before_the_answer_becomes_its_own_row() {
    let mut timeline = AcpTimeline::default();
    timeline.update(&chunk("agent_thought_chunk", "m1:reasoning:0", "Think"));
    let events = timeline.update(&chunk("agent_message_chunk", "m1", "Done"));
    assert!(matches!(&events[0], TimelineEvent::Thinking { text, .. } if text == "Think"));
    assert!(matches!(&events[1], TimelineEvent::StreamDelta { delta_type, .. } if delta_type == "text"));
}

#[test]
fn a_tool_shows_once_it_runs_and_ends_with_its_output() {
    let mut timeline = AcpTimeline::default();
    let pending = timeline.update(&json!({ "sessionUpdate": "tool_call", "toolCallId": "t1", "name": "shell", "kind": "execute", "status": "pending", "rawInput": { "cwd": "/p" } }));
    assert!(pending.is_empty());
    let running = timeline.update(&json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "in_progress", "rawInput": { "command": "ls" } }));
    assert!(matches!(&running[..], [TimelineEvent::ToolCall { tool_name, input, .. }] if tool_name == "Shell" && input == &json!({ "command": "ls" })));
    let done =
        timeline.update(&json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "completed", "content": [{ "type": "content", "content": { "type": "text", "text": "a.txt" } }] }));
    assert!(matches!(&done[..], [TimelineEvent::ToolResult { content, is_error: false, .. }] if content == "a.txt"));
}

#[test]
fn a_failed_tool_that_never_ran_still_shows_with_its_error() {
    let mut timeline = AcpTimeline::default();
    let events = timeline
        .update(&json!({ "sessionUpdate": "tool_call", "toolCallId": "t2", "name": "edit", "status": "failed", "content": [{ "type": "content", "content": { "type": "text", "text": "denied" } }] }));
    assert!(matches!(&events[0], TimelineEvent::ToolCall { .. }));
    assert!(matches!(&events[1], TimelineEvent::ToolResult { is_error: true, content, .. } if content == "denied"));
}

#[test]
fn a_plan_becomes_a_todo_list() {
    let mut timeline = AcpTimeline::default();
    let events = timeline.update(&json!({ "sessionUpdate": "plan", "entries": [{ "content": "Read", "status": "completed", "priority": "high" }] }));
    assert!(matches!(&events[0], TimelineEvent::ToolCall { tool_name, input, .. } if tool_name == "TodoWrite" && input["todos"][0]["content"] == "Read"));
}

#[test]
fn usage_and_cost_reach_the_result() {
    let mut timeline = AcpTimeline::default();
    timeline.start_turn();
    timeline.update(&json!({ "sessionUpdate": "usage_update", "used": 8000, "size": 200000, "cost": { "amount": 0, "currency": "USD" } }));
    let events = timeline.finish(Ok(&json!({ "stopReason": "end_turn", "usage": { "inputTokens": 7, "outputTokens": 3 } })), Some("opencode/big-pickle"), 5.0);
    let TimelineEvent::Result { model_usage, estimated_cost_usd, .. } = &events[0] else { panic!("expected a result, got {events:?}") };
    assert_eq!(*estimated_cost_usd, 0.0);
    assert_eq!(model_usage["opencode/big-pickle"]["inputTokens"], json!(7.0));
    assert_eq!(model_usage["opencode/big-pickle"]["contextWindow"], json!(200000.0));
    assert_eq!(timeline.usage().used, 8000.0);
}

#[test]
fn a_cancelled_turn_is_not_an_error_and_a_failed_one_is() {
    let mut timeline = AcpTimeline::default();
    let cancelled = timeline.finish(Ok(&json!({ "stopReason": "cancelled" })), None, 1.0);
    assert!(matches!(&cancelled[0], TimelineEvent::Result { is_error: false, subtype, .. } if subtype == "interrupted"));
    let failed = timeline.finish(Err("boom"), None, 1.0);
    assert!(matches!(&failed[0], TimelineEvent::Notice { level, text, .. } if level == "error" && text == "boom"));
    assert!(matches!(&failed[1], TimelineEvent::Result { is_error: true, .. }));
}

#[test]
fn the_permission_mode_decides_which_prompts_answer_themselves() {
    assert_eq!(automatic_answer("default", Some("read")), Some(true));
    assert_eq!(automatic_answer("default", Some("edit")), None);
    assert_eq!(automatic_answer("acceptEdits", Some("edit")), Some(true));
    assert_eq!(automatic_answer("acceptEdits", Some("execute")), None);
    assert_eq!(automatic_answer("bypassPermissions", Some("execute")), Some(true));
    assert_eq!(automatic_answer("default", None), None);
    assert_eq!(mode_for("plan"), PLAN_MODE);
    assert_eq!(mode_for("acceptEdits"), BUILD_MODE);
}

#[test]
fn answers_pick_the_matching_option() {
    let options = vec![json!({ "optionId": "once", "kind": "allow_once" }), json!({ "optionId": "always", "kind": "allow_always" }), json!({ "optionId": "reject", "kind": "reject_once" })];
    assert_eq!(chosen_option(&options, true, false).as_deref(), Some("once"));
    assert_eq!(chosen_option(&options, true, true).as_deref(), Some("always"));
    assert_eq!(chosen_option(&options, false, true).as_deref(), Some("reject"));
    assert!(offers_always(&options));
    assert_eq!(permission_outcome(None), json!({ "outcome": { "outcome": "cancelled" } }));
}

#[test]
fn models_come_from_the_session_options_without_the_provider_prefix() {
    let options = vec![json!({ "id": "model", "currentValue": "opencode/big-pickle", "options": [{ "value": "opencode/big-pickle", "name": "opencode/Big Pickle" }] })];
    let models = models(&options);
    assert_eq!(models[0].value, "opencode/big-pickle");
    assert_eq!(models[0].display_name, "Big Pickle");
    assert_eq!(option_current(&options, MODEL_OPTION).as_deref(), Some("opencode/big-pickle"));
}

#[test]
fn attachments_become_image_and_resource_blocks() {
    let image = Attachment { name: "a.png".into(), media_type: "image/png".into(), data_base64: "AAAA".into() };
    let note = Attachment { name: "n.txt".into(), media_type: "text/plain".into(), data_base64: "aGk=".into() };
    let blocks = prompt_blocks("look", &[image, note]);
    assert_eq!(blocks[0], json!({ "type": "image", "mimeType": "image/png", "data": "AAAA" }));
    assert_eq!(blocks[1]["resource"]["text"], json!("hi"));
    assert_eq!(blocks[2], json!({ "type": "text", "text": "look" }));
}

fn subagent_call(id: &str, status: &str) -> Value {
    json!({ "sessionUpdate": "tool_call_update", "toolCallId": id, "name": "subagent", "kind": "think", "status": status, "rawInput": { "agent": "explore", "description": "Find the docs", "prompt": "..." } })
}

fn child(extra: Value) -> Value {
    let mut params = json!({ "rootSessionId": "ses_root", "childSessionId": "ses_child", "parentSessionId": "ses_root", "depth": 1, "title": "Find the docs" });
    if let (Some(fields), Some(more)) = (params.as_object_mut(), extra.as_object()) {
        fields.extend(more.clone());
    }
    params
}

fn launched(id: &str) -> Value {
    let mut call = subagent_call(id, "completed");
    call["rawOutput"] = json!({ "metadata": { "sessionID": "ses_child", "status": "running" } });
    call
}

#[test]
fn a_subagents_session_nests_under_its_call_and_reports_its_state() {
    let mut timeline = AcpTimeline::default();
    let call = timeline.update(&subagent_call("t1", "in_progress"));
    assert!(matches!(&call[..], [TimelineEvent::ToolCall { subagent_type: Some(kind), .. }] if kind == "explore"));
    let started = timeline.child_update(&child(json!({ "type": "status", "status": "created" })));
    assert!(
        matches!(&started[..], [TimelineEvent::Subagent { phase, tool_use_id: Some(tool), subagent_type: Some(kind), status, .. }] if phase == "started" && tool == "t1" && kind == "explore" && status == "running")
    );
    assert!(timeline.child_update(&child(json!({ "type": "status", "status": "running" }))).is_empty());
    assert!(matches!(&timeline.update(&launched("t1"))[..], [TimelineEvent::ToolResult { .. }]));

    let step = timeline.child_update(&child(
        json!({ "type": "update", "update": { "sessionUpdate": "tool_call", "toolCallId": "ses_child:c1", "name": "glob", "status": "in_progress", "rawInput": { "pattern": "*.md" } } }),
    ));
    assert!(matches!(&step[0], TimelineEvent::ToolCall { base, .. } if base.parent_tool_use_id.as_deref() == Some("t1")));
    assert!(matches!(&step[1], TimelineEvent::Subagent { phase, description, usage: Some(usage), .. } if phase == "progress" && description == "Glob *.md" && usage.tool_uses == 1.0));

    timeline.child_update(&child(json!({ "type": "update", "update": chunk("agent_message_chunk", "m1", "One file") })));
    let ended = timeline.child_update(&child(json!({ "type": "status", "status": "completed" })));
    assert!(matches!(&ended[0], TimelineEvent::AssistantText { base, text, .. } if text == "One file" && base.parent_tool_use_id.as_deref() == Some("t1")));
    assert!(matches!(&ended[1], TimelineEvent::Subagent { phase, status, .. } if phase == "finished" && status == "completed"));
}

#[test]
fn a_second_call_to_a_running_subagent_follows_the_same_session() {
    let mut timeline = AcpTimeline::default();
    timeline.update(&subagent_call("t1", "in_progress"));
    timeline.child_update(&child(json!({ "status": "created" })));
    timeline.update(&launched("t1"));
    timeline.update(&subagent_call("t2", "in_progress"));
    let settled = timeline.update(&launched("t2"));
    assert!(
        matches!(&settled[..], [TimelineEvent::Subagent { phase, task_id, tool_use_id: Some(tool), .. }, TimelineEvent::ToolResult { .. }] if phase == "started" && task_id == "ses_child" && tool == "t2")
    );
}

#[test]
fn an_interrupted_subagent_and_one_left_behind_are_stopped() {
    for stop in [|timeline: &mut AcpTimeline| timeline.child_update(&child(json!({ "status": "interrupted" }))), |timeline: &mut AcpTimeline| timeline.stop_children()] {
        let mut timeline = AcpTimeline::default();
        timeline.update(&subagent_call("t1", "in_progress"));
        timeline.child_update(&child(json!({ "status": "created" })));
        assert!(matches!(&stop(&mut timeline)[..], [TimelineEvent::Subagent { status, .. }] if status == "stopped"));
        assert!(timeline.stop_children().is_empty());
    }
}
