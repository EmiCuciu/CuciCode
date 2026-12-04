use cucicode_native::question::{build_answers, is_complete, parse_questions, toggle};
use serde_json::json;

fn input() -> serde_json::Value {
    json!({ "questions": [
        { "question": "Which database?", "header": "Storage", "multiSelect": false, "options": [{ "label": "SQLite", "description": "One file" }, { "label": "Postgres" }] },
        { "question": "Which extras?", "multiSelect": true, "options": [{ "label": "Tests" }, { "label": "Docs" }, { "label": "CI" }] },
        { "options": [] }
    ] })
}

#[test]
fn questions_are_read_and_entries_without_text_are_skipped() {
    let questions = parse_questions(&input());
    assert_eq!(questions.len(), 2);
    assert_eq!(questions[0].header.as_deref(), Some("Storage"));
    assert_eq!(questions[0].options[0].description.as_deref(), Some("One file"));
    assert!(!questions[0].multi_select);
    assert!(questions[1].multi_select);
    assert!(parse_questions(&json!({})).is_empty());
}

#[test]
fn a_single_select_keeps_one_pick_and_a_multi_select_toggles() {
    let mut single = Vec::new();
    toggle(&mut single, "SQLite", false);
    toggle(&mut single, "Postgres", false);
    assert_eq!(single, ["Postgres"]);
    toggle(&mut single, "Postgres", false);
    assert!(single.is_empty());
    let mut multi = Vec::new();
    toggle(&mut multi, "Docs", true);
    toggle(&mut multi, "Tests", true);
    toggle(&mut multi, "Docs", true);
    assert_eq!(multi, ["Tests"]);
}

#[test]
fn answers_join_the_picks_in_option_order() {
    let questions = parse_questions(&input());
    let chosen = vec![vec!["Postgres".to_owned()], vec!["Docs".to_owned(), "Tests".to_owned()]];
    assert_eq!(build_answers(&questions, &chosen), json!({ "Which database?": "Postgres", "Which extras?": "Tests, Docs" }));
}

#[test]
fn every_question_needs_a_pick_before_submitting() {
    let questions = parse_questions(&input());
    assert!(!is_complete(&questions, &[]));
    assert!(!is_complete(&questions, &[vec!["SQLite".to_owned()], Vec::new()]));
    assert!(is_complete(&questions, &[vec!["SQLite".to_owned()], vec!["CI".to_owned()]]));
}
