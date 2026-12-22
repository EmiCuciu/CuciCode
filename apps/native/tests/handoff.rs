use cucicode_native::handoff::{handoff, switch_notice, HANDOFF_LIMIT, TOOL_RESULT_LIMIT};
use cucicode_native::timeline::Row;

fn user(text: &str) -> Row {
    Row::User { message_id: String::new(), text: text.into(), attachments: 0 }
}

fn tool(result: &str) -> Row {
    Row::Tool { tool_use_id: "t".into(), name: "Bash".into(), summary: "ls".into(), result: Some(result.into()), failed: false, truncated: false, steps: Vec::new(), diff: None, agent: None }
}

#[test]
fn nothing_said_hands_nothing_over() {
    assert_eq!(handoff(&[Row::Thinking { text: "hm".into() }], "Claude"), None);
}

#[test]
fn prompts_answers_and_tools_go_along_oldest_first() {
    let text = handoff(&[user("list files"), Row::Thinking { text: "skip".into() }, tool("a.txt"), Row::Assistant { text: "One file.".into() }], "Claude").expect("a handoff");
    assert!(text.contains("started with Claude"));
    let order: Vec<usize> = ["User: list files", "Tool Bash(ls) → a.txt", "Assistant: One file."].iter().map(|part| text.find(part).expect("every part")).collect();
    assert!(order.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(!text.contains("skip"));
}

#[test]
fn long_tool_results_are_shortened() {
    let text = handoff(&[tool(&"x".repeat(TOOL_RESULT_LIMIT * 2))], "OpenCode").expect("a handoff");
    assert!(text.contains('…'));
    assert!(!text.contains(&"x".repeat(TOOL_RESULT_LIMIT + 1)));
}

#[test]
fn a_long_conversation_keeps_its_newest_part() {
    let rows: Vec<Row> = (0..200).map(|index| user(&format!("message {index} {}", "y".repeat(500)))).collect();
    let text = handoff(&rows, "Claude").expect("a handoff");
    assert!(text.contains("message 199"));
    assert!(!text.contains("message 0 "));
    assert!(text.len() < HANDOFF_LIMIT + 1_000);
}

#[test]
fn the_notice_names_the_new_provider() {
    assert!(switch_notice("OpenCode").starts_with("Switched to OpenCode."));
}
