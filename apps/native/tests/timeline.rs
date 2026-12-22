use cucicode_agent::events::TimelineEvent;
use cucicode_native::diff::DiffKind;
use cucicode_native::timeline::{summarize_input, AgentState, Outcome, Row, RunState, Step, Transcript};
use serde_json::{json, Value};

fn event(value: Value) -> TimelineEvent {
    let mut object = json!({ "id": "e", "ts": 1.0, "category": "message", "parentToolUseId": null });
    if let (Some(base), Some(fields)) = (object.as_object_mut(), value.as_object()) {
        base.extend(fields.clone());
    }
    serde_json::from_value(object).unwrap()
}

#[test]
fn a_turn_streams_then_settles_into_rows() {
    let mut transcript = Transcript::default();
    assert!(transcript.apply(event(json!({ "kind": "user_message", "text": "hi", "attachmentCount": 0 }))));
    assert_eq!(transcript.run_state, RunState::Running);
    assert!(!transcript.apply(event(json!({ "kind": "stream_delta", "blockIndex": 0, "deltaType": "text", "text": "Hel" }))));
    transcript.apply(event(json!({ "kind": "stream_delta", "blockIndex": 0, "deltaType": "text", "text": "lo" })));
    assert_eq!(transcript.draft, "Hello");
    transcript.apply(event(json!({ "kind": "assistant_text", "messageId": "m", "text": "Hello" })));
    assert!(transcript.draft.is_empty());
    transcript.apply(event(json!({ "kind": "result", "subtype": "success", "isError": false, "durationMs": 900.0, "numTurns": 1.0, "estimatedCostUsd": 0.01, "modelUsage": {}, "errors": [] })));
    assert_eq!(transcript.run_state, RunState::Idle);
    assert_eq!(
        transcript.rows,
        vec![Row::User { message_id: "e".into(), text: "hi".into(), attachments: 0 }, Row::Assistant { text: "Hello".into() }, Row::TurnEnd { cost_usd: 0.01, duration_ms: 900.0, failed: false }]
    );
    assert!((transcript.total_cost_usd - 0.01).abs() < f64::EPSILON);
}

#[test]
fn tool_results_fill_their_row_and_subagent_work_is_kept_as_steps_on_it() {
    let mut transcript = Transcript::default();
    transcript.apply(event(json!({ "kind": "tool_call", "toolUseId": "t1", "toolName": "Agent", "input": { "description": "map the repo" }, "subagentType": "Explore" })));
    let mut nested = event(json!({ "kind": "tool_call", "toolUseId": "t2", "toolName": "Read", "input": { "file_path": "a.rs" } }));
    if let TimelineEvent::ToolCall { base, .. } = &mut nested {
        base.parent_tool_use_id = Some("t1".into());
    }
    transcript.apply(nested);
    transcript.apply(event(json!({ "kind": "tool_result", "toolUseId": "t1", "content": "done", "isError": false, "truncated": false })));
    assert_eq!(
        transcript.rows,
        vec![Row::Tool {
            tool_use_id: "t1".into(),
            name: "Agent · Explore".into(),
            summary: "map the repo".into(),
            result: Some("done".into()),
            failed: false,
            truncated: false,
            steps: vec![Step::Tool { name: "Read".into(), summary: "a.rs".into(), diff: None }],
            diff: None,
            agent: Some(AgentState::Done)
        }]
    );
}

#[test]
fn a_subagent_that_starts_opens_its_row_and_deeper_work_lands_on_it() {
    let mut transcript = Transcript::default();
    transcript.apply(event(json!({ "kind": "tool_call", "toolUseId": "t1", "toolName": "Agent", "input": { "description": "fix it" }, "subagentType": "rust-dev" })));
    transcript.apply(event(json!({ "kind": "subagent", "phase": "started", "taskId": "k1", "toolUseId": "t1", "description": "fix it", "subagentType": "rust-dev", "taskType": "local_agent", "status": "running", "summary": null, "usage": null })));
    assert_eq!(transcript.take_opened(), Some(0));
    for (id, parent, text) in [("m1", "t1", "Looking at the parser"), ("m2", "t2", "deeper")] {
        let mut nested = event(json!({ "kind": "assistant_text", "id": id, "messageId": id, "text": text }));
        if let TimelineEvent::AssistantText { base, .. } = &mut nested {
            base.parent_tool_use_id = Some(parent.into());
        }
        if parent == "t2" {
            let mut inner_agent = event(json!({ "kind": "tool_call", "toolUseId": "t2", "toolName": "Agent", "input": { "description": "inner" }, "subagentType": "Explore" }));
            if let TimelineEvent::ToolCall { base, .. } = &mut inner_agent {
                base.parent_tool_use_id = Some("t1".into());
            }
            transcript.apply(inner_agent);
        }
        transcript.apply(nested);
    }
    let Row::Tool { steps, .. } = &transcript.rows[0] else { panic!("expected the agent row") };
    assert_eq!(steps.len(), 3);
    assert_eq!(steps[2], Step::Text("deeper".into()));
    assert_eq!(transcript.rows.len(), 1);
}

#[test]
fn a_prompt_waits_for_the_user_until_resolved() {
    let mut transcript = Transcript::default();
    transcript.apply(event(json!({ "kind": "user_message", "text": "ls", "attachmentCount": 0 })));
    transcript.apply(event(
        json!({ "kind": "permission_request", "requestId": "p1", "toolName": "Bash", "input": { "command": "ls -la" }, "title": null, "description": "not allowed yet", "canRemember": true }),
    ));
    assert_eq!(transcript.run_state, RunState::WaitingForYou);
    assert!(transcript.open_prompt().is_some());
    transcript.apply(event(json!({ "kind": "permission_resolved", "requestId": "p1", "outcome": "allowed" })));
    assert_eq!(transcript.run_state, RunState::Running);
    assert!(transcript.open_prompt().is_none());
    assert!(matches!(&transcript.rows[1], Row::Permission { outcome: Some(Outcome::Allowed), summary, .. } if summary == "ls -la"));
}

#[test]
fn history_ends_idle_with_the_session_known() {
    let transcript = Transcript::from_history([
        event(
            json!({ "kind": "system_init", "sessionId": "s1", "model": "haiku", "permissionMode": "default", "cwd": "C:/w", "claudeCodeVersion": "2", "authSource": "x", "outputStyle": "default", "effort": null, "tools": [], "slashCommands": [], "terminalSlashCommands": [], "skills": [], "agents": [], "mcpServers": [], "plugins": [] }),
        ),
        event(json!({ "kind": "user_message", "text": "q", "attachmentCount": 0 })),
    ]);
    assert_eq!(transcript.session_id.as_deref(), Some("s1"));
    assert_eq!(transcript.run_state, RunState::Idle);
    assert_eq!(transcript.rows.len(), 1);
}

#[test]
fn inputs_are_summarised_on_one_line() {
    assert_eq!(summarize_input(&json!({ "command": "cargo test\n--all" })), "cargo test");
    assert_eq!(summarize_input(&json!({ "file_path": "src/a.rs", "old_string": "x" })), "src/a.rs");
    assert_eq!(summarize_input(&json!({ "a": 1 })), "{\"a\":1}");
    assert_eq!(summarize_input(&json!({ "command": "x".repeat(200) })).chars().count(), 161);
}

#[test]
fn the_user_row_counts_its_attachments() {
    let mut transcript = Transcript::default();
    transcript.apply(event(json!({ "kind": "user_message", "text": "look", "attachmentCount": 2 })));
    assert_eq!(transcript.rows, vec![Row::User { message_id: "e".into(), text: "look".into(), attachments: 2 }]);
}

#[test]
fn an_edit_row_carries_its_diff_and_a_cut_result_is_flagged() {
    let mut transcript = Transcript::default();
    transcript.apply(event(json!({ "kind": "tool_call", "toolUseId": "t1", "toolName": "Edit", "input": { "file_path": "a.rs", "old_string": "x", "new_string": "y" }, "subagentType": null })));
    transcript.apply(event(json!({ "kind": "tool_result", "toolUseId": "t1", "content": "updated", "isError": false, "truncated": true })));
    let Row::Tool { diff: Some(diff), truncated, .. } = &transcript.rows[0] else {
        panic!("the row has no diff: {:?}", transcript.rows[0]);
    };
    assert!(*truncated);
    assert_eq!(diff.path, "a.rs");
    assert_eq!(diff.lines.iter().map(|line| line.kind).collect::<Vec<_>>(), [DiffKind::Removed, DiffKind::Added]);
}

#[test]
fn system_init_keeps_the_commands_skills_and_agents_for_the_menus() {
    let mut transcript = Transcript::default();
    transcript.apply(event(json!({
        "kind": "system_init", "sessionId": "s", "model": "m", "permissionMode": "default", "cwd": ".", "claudeCodeVersion": "1", "authSource": "none", "outputStyle": "default",
        "effort": null, "tools": [], "slashCommands": ["compact"], "terminalSlashCommands": [], "skills": ["cucicode:build"], "agents": ["Explore"], "mcpServers": [], "plugins": []
    })));
    assert_eq!(transcript.slash_commands, ["compact"]);
    assert_eq!(transcript.skills, ["cucicode:build"]);
    assert_eq!(transcript.agents, ["Explore"]);
}

#[test]
fn the_reply_of_a_turn_is_its_text_after_the_last_user_message() {
    let user = |text: &str| Row::User { message_id: "m".into(), text: text.into(), attachments: 0 };
    let said = |text: &str| Row::Assistant { text: text.into() };
    let end = Row::TurnEnd { cost_usd: 0.0, duration_ms: 1.0, failed: false };
    let rows = vec![user("one"), said("first"), end.clone(), user("two"), said("Reading."), Row::Thinking { text: "hm".into() }, said("Done."), end];
    assert_eq!(cucicode_native::rows::reply_before(&rows, 7), "Reading.\n\nDone.");
    assert_eq!(cucicode_native::rows::reply_before(&rows, 2), "first");
}

fn agent_state(transcript: &Transcript) -> Option<AgentState> {
    let Row::Tool { agent, .. } = &transcript.rows[0] else { panic!("expected the agent row") };
    *agent
}

#[test]
fn a_subagent_runs_until_its_result_and_a_failed_result_marks_it_failed() {
    let mut transcript = Transcript::default();
    transcript.apply(event(json!({ "kind": "tool_call", "toolUseId": "t1", "toolName": "Agent", "input": { "description": "x" }, "subagentType": "Explore" })));
    assert_eq!(agent_state(&transcript), Some(AgentState::Running));
    transcript.apply(event(json!({ "kind": "tool_result", "toolUseId": "t1", "content": "boom", "isError": true, "truncated": false })));
    assert_eq!(agent_state(&transcript), Some(AgentState::Failed));
}

#[test]
fn a_subagent_started_as_a_task_keeps_running_after_its_launch_result_until_it_reports_finished() {
    let mut transcript = Transcript::default();
    transcript.apply(event(json!({ "kind": "tool_call", "toolUseId": "t1", "toolName": "Agent", "input": { "description": "x" }, "subagentType": "gh-developer" })));
    transcript.apply(event(json!({ "kind": "subagent", "phase": "started", "taskId": "k1", "toolUseId": "t1", "description": "x", "subagentType": "gh-developer", "taskType": null, "status": "running", "summary": null, "usage": null })));
    transcript.apply(event(json!({ "kind": "tool_result", "toolUseId": "t1", "content": "launched", "isError": false, "truncated": false })));
    assert_eq!(agent_state(&transcript), Some(AgentState::Running));
    transcript.apply(event(json!({ "kind": "subagent", "phase": "finished", "taskId": "k1", "toolUseId": "t1", "description": "x", "subagentType": "gh-developer", "taskType": null, "status": "failed", "summary": null, "usage": null })));
    assert_eq!(agent_state(&transcript), Some(AgentState::Failed));
    assert!(matches!(&transcript.rows[0], Row::Tool { failed: true, .. }));
}

#[test]
fn history_does_not_claim_a_subagent_is_still_running() {
    let transcript = Transcript::from_history([event(json!({ "kind": "tool_call", "toolUseId": "t1", "toolName": "Agent", "input": { "description": "x" }, "subagentType": "Explore" }))]);
    assert_eq!(agent_state(&transcript), None);
}

fn report(phase: &str, task: &str, tool: &str, description: &str, status: &str) -> TimelineEvent {
    event(
        json!({ "kind": "subagent", "phase": phase, "taskId": task, "toolUseId": tool, "description": description, "subagentType": null, "taskType": "local_agent", "status": status, "summary": null, "usage": { "totalTokens": 10.0, "toolUses": 2.0, "durationMs": 900.0 } }),
    )
}

#[test]
fn the_subagent_list_keeps_one_entry_per_task_with_its_title_and_current_activity() {
    let mut transcript = Transcript::default();
    transcript.apply(report("started", "k1", "t1", "Fix the parser", "running"));
    transcript.apply(report("progress", "k1", "t1", "Reading a.rs", "running"));
    assert_eq!(transcript.subagents.len(), 1);
    assert_eq!(transcript.subagents[0].title, "Fix the parser");
    assert_eq!(transcript.subagents[0].activity.as_deref(), Some("Reading a.rs"));
    transcript.apply(report("finished", "k1", "t1", "", "completed"));
    assert_eq!(transcript.subagents[0].state, AgentState::Done);
    assert_eq!(transcript.subagents[0].activity, None);
}

#[test]
fn background_commands_are_not_listed_as_subagents() {
    let mut transcript = Transcript::default();
    transcript.apply(event(json!({ "kind": "subagent", "phase": "started", "taskId": "b1", "toolUseId": "t1", "description": "npm run dev", "subagentType": null, "taskType": "local_bash", "status": "running", "summary": null, "usage": null })));
    transcript.apply(event(json!({ "kind": "subagent", "phase": "finished", "taskId": "b1", "toolUseId": "t1", "description": "", "subagentType": null, "taskType": "local_bash", "status": "completed", "summary": null, "usage": null })));
    assert!(transcript.subagents.is_empty());
}

#[test]
fn every_row_that_called_the_same_subagent_finishes_with_it() {
    let mut transcript = Transcript::default();
    for tool in ["t1", "t2"] {
        transcript.apply(event(json!({ "kind": "tool_call", "toolUseId": tool, "toolName": "Subagent", "input": {}, "subagentType": "explore" })));
        transcript.apply(report("started", "k1", tool, "Find the docs", "running"));
    }
    transcript.apply(report("finished", "k1", "t2", "Find the docs", "completed"));
    assert!(transcript.rows.iter().all(|row| matches!(row, Row::Tool { agent: Some(AgentState::Done), .. })));
}
