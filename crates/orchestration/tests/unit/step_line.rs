use super::*;
use serde_json::json;

fn input(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

#[test]
fn shows_a_file_tool_with_its_path_relative_to_the_working_folder() {
    let cwd = std::env::temp_dir();
    let file = cwd.join("src").join("a.ts");
    let line = step_line("Read", &input(json!({ "file_path": file.to_string_lossy() })), &cwd.to_string_lossy());
    assert_eq!(line, "Read src/a.ts");
}

#[test]
fn shows_the_command_or_the_first_useful_field() {
    assert_eq!(step_line("Bash", &input(json!({ "command": "mvn   test" })), "/w"), "Bash: mvn test");
    assert_eq!(step_line("Grep", &input(json!({ "pattern": "foo" })), "/w"), "Grep: foo");
    assert_eq!(step_line("Task", &input(json!({})), "/w"), "Task");
}

#[test]
fn drops_the_mcp_prefix_and_clips_long_lines() {
    assert_eq!(step_line("mcp__srv__lookup", &input(json!({ "query": "x" })), "/w"), "lookup: x");
    let long = step_line("Bash", &input(json!({ "command": "a".repeat(300) })), "/w");
    assert_eq!(long.chars().count(), STEP_TEXT_MAX);
    assert!(long.ends_with('…'));
}
