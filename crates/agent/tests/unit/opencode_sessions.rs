use serde_json::json;

use super::*;

fn export() -> Value {
    json!({
        "info": { "id": "ses_1", "title": "List files", "time": { "created": 10.0, "updated": 20.0 } },
        "messages": [
            { "id": "m1", "type": "user", "text": "list the files", "files": [], "time": { "created": 11.0 } },
            { "id": "m2", "type": "assistant", "time": { "created": 12.0 }, "content": [
                { "type": "reasoning", "text": "use glob" },
                { "type": "text", "text": "Sure." },
                { "type": "tool", "id": "t1", "name": "glob", "state": { "status": "completed", "input": { "pattern": "*" }, "content": [{ "type": "text", "text": "a.txt" }] } }
            ] },
            { "id": "m3", "type": "idle" }
        ]
    })
}

#[test]
fn a_session_with_messages_becomes_an_opencode_summary() {
    let summary = summary(&export()).expect("a summary");
    assert_eq!(summary.session_id, "ses_1");
    assert_eq!(summary.title, "List files");
    assert_eq!(summary.first_prompt.as_deref(), Some("list the files"));
    assert_eq!(summary.last_modified, 20.0);
    assert_eq!(summary.provider.as_deref(), Some(SESSION_PROVIDER));
}

#[test]
fn an_empty_prewarmed_session_is_left_out() {
    assert!(summary(&json!({ "info": { "id": "ses_2", "time": { "created": 1.0, "updated": 1.0 } }, "messages": [] })).is_none());
    assert!(!was_used(&json!({ "id": "ses_2", "created": 1.0, "updated": 1.0 })));
    assert!(was_used(&json!({ "id": "ses_3", "created": 1.0, "updated": 2.0 })));
}

#[test]
fn the_history_shows_prompts_thoughts_answers_and_tools() {
    let events = history(&export());
    assert!(matches!(&events[0], TimelineEvent::UserMessage { text, .. } if text == "list the files"));
    assert!(matches!(&events[1], TimelineEvent::Thinking { text, .. } if text == "use glob"));
    assert!(matches!(&events[2], TimelineEvent::AssistantText { text, .. } if text == "Sure."));
    assert!(matches!(&events[3], TimelineEvent::ToolCall { tool_name, .. } if tool_name == "Glob"));
    assert!(matches!(&events[4], TimelineEvent::ToolResult { content, is_error: false, .. } if content == "a.txt"));
    assert_eq!(events.len(), 5);
}

#[test]
fn merged_sessions_are_newest_first_and_limited() {
    let entry = |id: &str, last_modified: f64| SessionSummary {
        session_id: id.into(),
        title: id.into(),
        first_prompt: None,
        last_modified,
        created_at: None,
        git_branch: None,
        file_size: None,
        provider: None,
    };
    let merged = merge(vec![entry("a", 1.0), entry("b", 3.0)], vec![entry("ses_c", 2.0)], Some(2));
    assert_eq!(merged.iter().map(|summary| summary.session_id.as_str()).collect::<Vec<_>>(), ["b", "ses_c"]);
    assert!(is_opencode_session("ses_c"));
    assert!(!is_opencode_session("b"));
}
