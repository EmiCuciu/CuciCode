use serde_json::json;

use super::*;

#[test]
fn issues_their_parents_children_and_blockers_become_nodes_and_edges() {
    let issue = |number: i64, state: &str, labels: &[&str]| json!({ "number": number, "title": format!("Issue {number}"), "url": format!("https://github.com/o/r/issues/{number}"), "state": state, "labels": { "nodes": labels.iter().map(|name| json!({ "name": name })).collect::<Vec<_>>() } });
    let mut main = issue(2, "OPEN", &["in progress"]);
    main["assignees"] = json!({ "nodes": [{ "login": "emi" }, { "login": "ana" }] });
    main["parent"] = issue(1, "OPEN", &[]);
    main["subIssues"] = json!({ "nodes": [issue(3, "OPEN", &[])] });
    main["blockedBy"] = json!({ "nodes": [issue(4, "CLOSED", &[])] });
    let (nodes, edges) = parse_issues(&[main, issue(3, "OPEN", &[])]);
    let ids: Vec<&str> = nodes.iter().map(|node| node.id.as_str()).collect();
    assert_eq!(ids, ["#2", "#1", "#3", "#4"]);
    assert_eq!(nodes[0].stage, TicketStage::Started);
    assert_eq!(nodes[3].stage, TicketStage::Done);
    assert_eq!(nodes[0].status_line(), "In progress · emi, ana");
    assert_eq!(nodes[1].status_line(), "Open · Unassigned");
    assert_eq!(
        edges,
        vec![
            TicketEdge { from: "#1".into(), to: "#2".into(), kind: RelationKind::Subtask },
            TicketEdge { from: "#2".into(), to: "#3".into(), kind: RelationKind::Subtask },
            TicketEdge { from: "#4".into(), to: "#2".into(), kind: RelationKind::Blocks },
        ]
    );
}
