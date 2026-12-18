use std::collections::HashMap;

use serde_json::json;

use super::*;

fn board() -> Vec<Column> {
    parse_columns(&json!([
        { "slug": "done", "name": "Done", "position": 3, "isFinal": true },
        { "slug": "to-do", "name": "To do", "position": 1 },
        { "slug": "in-progress", "name": "In progress", "position": 2 },
        { "slug": "backlog", "name": "Backlog", "position": 0 }
    ]))
}

#[test]
fn the_api_suffix_is_dropped_from_the_address() {
    assert_eq!(base("https://kaneo.example.com/api/"), "https://kaneo.example.com");
    assert_eq!(base("https://kaneo.example.com"), "https://kaneo.example.com");
}

#[test]
fn columns_give_the_stage_and_state_of_a_task() {
    let columns = board();
    assert_eq!(start_index(&columns), Some(2));
    let task = |status: &str| node(&json!({ "id": "t", "number": 12, "title": "Tabs", "status": status, "labels": [{ "name": "FE" }] }), "nex", &columns, Some("https://kaneo.example.com/nexttech"));
    assert_eq!(task("to-do").stage, TicketStage::Open);
    assert_eq!(task("in-progress").stage, TicketStage::Started);
    let done = task("done");
    assert_eq!((done.stage, done.state.as_str(), done.id.as_str()), (TicketStage::Done, "Done", "NEX-12"));
    assert_eq!(done.url.as_deref(), Some("https://kaneo.example.com/nexttech/task/NEX-12"));
    assert_eq!(done.labels, vec!["FE".to_owned()]);
    assert_eq!(task("planned").state, "Planned");
    assert!(done.assignees.is_empty());
    let assigned = node(&json!({ "id": "t", "number": 13, "title": "T", "status": "to-do", "assigneeName": "Emilian" }), "nex", &columns, None);
    assert_eq!(assigned.status_line(), "To do · Emilian");
}

#[test]
fn a_board_page_lists_the_tasks_of_every_column_and_the_planned_ones() {
    let (tasks, pages) =
        parse_task_page(&json!({ "data": { "columns": [{ "tasks": [{ "id": "a" }] }, { "tasks": [{ "id": "b" }] }], "plannedTasks": [{ "id": "c" }] }, "pagination": { "totalPages": 3 } }));
    assert_eq!((tasks.len(), pages), (3, 3));
}

#[test]
fn relations_become_edges_by_ticket_id() {
    let tickets: HashMap<String, String> = [("a", "NEX-1"), ("b", "NEX-2")].iter().map(|(task, ticket)| ((*task).into(), (*ticket).into())).collect();
    let found = edges(
        &json!([
            { "sourceTaskId": "a", "targetTaskId": "b", "relationType": "blocks" },
            { "sourceTaskId": "a", "targetTaskId": "b", "relationType": "subtask" },
            { "sourceTaskId": "a", "targetTaskId": "zz", "relationType": "related" },
            { "sourceTaskId": "a", "targetTaskId": "b", "relationType": "duplicates" }
        ]),
        &tickets,
    );
    assert_eq!(found.len(), 2);
    assert_eq!(found[0], TicketEdge { from: "NEX-1".into(), to: "NEX-2".into(), kind: RelationKind::Blocks });
    assert_eq!(found[1].kind, RelationKind::Subtask);
}

#[test]
fn a_column_named_like_a_finished_state_counts_as_done() {
    let columns = parse_columns(&json!([
        { "slug": "to-do", "name": "To do", "position": 0 },
        { "slug": "in-progress", "name": "In progress", "position": 1 },
        { "slug": "implemented", "name": "Implemented", "position": 2 },
        { "slug": "archive", "name": "Archive", "position": 3, "isFinal": true }
    ]));
    let task = |status: &str| node(&json!({ "id": "t", "number": 1, "title": "T", "status": status }), "nex", &columns, None).stage;
    assert_eq!((task("in-progress"), task("implemented"), task("archive")), (TicketStage::Started, TicketStage::Done, TicketStage::Done));
}

#[test]
fn workspace_labels_fill_in_labels_the_task_list_left_out() {
    let mut tasks = vec![json!({"id": "a", "labels": []}), json!({"id": "b", "labels": [{"name": "Kept"}]})];
    let labels = json!([
        {"name": "AuthorizationRework", "taskId": "a"},
        {"name": "Release 27/3", "taskId": "a"},
        {"name": "Unused", "taskId": null}
    ]);
    attach_labels(&mut tasks, &labels);
    assert_eq!(tasks[0]["labels"].as_array().map(Vec::len), Some(2));
    assert_eq!(tasks[0]["labels"][1]["name"], "Release 27/3");
    assert_eq!(tasks[1]["labels"][0]["name"], "Kept");
}

#[test]
fn new_stories_go_to_the_named_column_else_backlog_else_the_first() {
    let columns = board();
    assert_eq!(stories_column(&columns, Some("to do")).unwrap(), "to-do");
    assert_eq!(stories_column(&columns, Some("in-progress")).unwrap(), "in-progress");
    assert_eq!(stories_column(&columns, None).unwrap(), "backlog");
    assert_eq!(stories_column(&columns, Some("  ")).unwrap(), "backlog");
    assert!(stories_column(&columns, Some("Review")).is_err());
    let without_backlog: Vec<Column> = columns.into_iter().filter(|column| column.slug != "backlog").collect();
    assert_eq!(stories_column(&without_backlog, None).unwrap(), "to-do");
    assert!(stories_column(&[], None).is_err());
}
