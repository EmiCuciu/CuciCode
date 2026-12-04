use cucicode_native::diff::{line_diff, preview_for, DiffKind, MAX_DIFF_LINES};
use serde_json::json;

fn kinds(old: &str, new: &str) -> Vec<(DiffKind, String)> {
    line_diff(old, new).into_iter().map(|line| (line.kind, line.text)).collect()
}

#[test]
fn an_edit_shows_removed_and_added_lines_around_shared_context() {
    assert_eq!(kinds("a\nb\nc", "a\nB\nc"), vec![(DiffKind::Context, "a".into()), (DiffKind::Removed, "b".into()), (DiffKind::Added, "B".into()), (DiffKind::Context, "c".into())]);
}

#[test]
fn lines_that_moved_apart_are_matched_instead_of_rewritten() {
    assert_eq!(
        kinds("one\ntwo\nthree\nfour", "one\nthree\nfour\nfive"),
        vec![(DiffKind::Context, "one".into()), (DiffKind::Removed, "two".into()), (DiffKind::Context, "three".into()), (DiffKind::Context, "four".into()), (DiffKind::Added, "five".into())]
    );
}

#[test]
fn empty_sides_are_all_added_or_all_removed() {
    assert_eq!(kinds("", "x\ny"), vec![(DiffKind::Added, "x".into()), (DiffKind::Added, "y".into())]);
    assert_eq!(kinds("x", ""), vec![(DiffKind::Removed, "x".into())]);
    assert!(kinds("", "").is_empty());
}

#[test]
fn the_edit_tool_input_becomes_a_preview_with_counts() {
    let input = json!({ "file_path": "src/lib.rs", "old_string": "let a = 1;\nlet b = 2;", "new_string": "let a = 1;\nlet b = 3;\nlet c = 4;" });
    let preview = preview_for("Edit", &input).unwrap();
    assert_eq!(preview.path, "src/lib.rs");
    assert_eq!(preview.counts(), (2, 1));
    assert_eq!(preview.hidden, 0);
}

#[test]
fn multi_edit_separates_its_edits_with_a_gap() {
    let input = json!({ "file_path": "a.rs", "edits": [{ "old_string": "x", "new_string": "y" }, { "old_string": "p", "new_string": "q" }] });
    let preview = preview_for("MultiEdit", &input).unwrap();
    let shape: Vec<DiffKind> = preview.lines.iter().map(|line| line.kind).collect();
    assert_eq!(shape, [DiffKind::Removed, DiffKind::Added, DiffKind::Gap, DiffKind::Removed, DiffKind::Added]);
}

#[test]
fn write_shows_the_whole_content_as_added_and_long_content_is_cut() {
    let content = (0..MAX_DIFF_LINES + 25).map(|number| format!("line {number}")).collect::<Vec<_>>().join("\n");
    let preview = preview_for("Write", &json!({ "file_path": "new.txt", "content": content })).unwrap();
    assert_eq!(preview.lines.len(), MAX_DIFF_LINES);
    assert_eq!(preview.hidden, 25);
    assert!(preview.lines.iter().all(|line| line.kind == DiffKind::Added));
}

#[test]
fn other_tools_and_inputs_without_a_file_have_no_preview() {
    assert!(preview_for("Bash", &json!({ "command": "ls" })).is_none());
    assert!(preview_for("Edit", &json!({ "old_string": "a", "new_string": "b" })).is_none());
    assert!(preview_for("MultiEdit", &json!({ "file_path": "a.rs" })).is_none());
}
