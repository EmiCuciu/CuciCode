use std::collections::{HashMap, HashSet};

use super::*;

const DOCUMENT: &str = "Notes before the first story are ignored.

## S2 [FE] Dialog everywhere
labels: FrontendRework
blocked by: S1
related: NEX-3

### Why
Dialogs differ.

## S1 [FE] Shared dialog component
labels: FrontendRework, Release 27/2
blocks: S2, NEX-12
parent: NEX-5

### Scope
- One dialog.

## NEX-12 [BE] Existing ticket, retitled
";

fn known() -> HashSet<String> {
    ["NEX-3", "NEX-5", "NEX-12"].iter().map(|id| (*id).to_owned()).collect()
}

#[test]
fn stories_their_headers_and_bodies_are_read() {
    let draft = parse(DOCUMENT, &known());
    assert_eq!(draft.stories.len(), 3);
    let first = &draft.stories[1];
    assert_eq!((first.id.as_str(), first.new, first.title.as_str()), ("S1", true, "[FE] Shared dialog component"));
    assert_eq!(first.labels, vec!["FrontendRework".to_owned(), "Release 27/2".to_owned()]);
    assert_eq!(first.blocks, vec!["S2".to_owned(), "NEX-12".to_owned()]);
    assert_eq!(first.parent.as_deref(), Some("NEX-5"));
    assert_eq!(first.body, "### Scope\n- One dialog.");
    assert!(!draft.stories[2].new);
    assert!(draft.problems.iter().all(|problem| !problem.blocking), "{:?}", draft.problems);
    assert!(draft.edges.contains(&TicketEdge { from: "S1".into(), to: "S2".into(), kind: RelationKind::Blocks }));
    assert!(draft.edges.contains(&TicketEdge { from: "NEX-5".into(), to: "S1".into(), kind: RelationKind::Subtask }));
    assert_eq!(draft.edges.iter().filter(|edge| edge.from == "S1" && edge.to == "S2").count(), 1);
}

#[test]
fn broken_documents_are_reported_on_their_lines() {
    let draft = parse("## S1\nblocks: S9, S1, oops\n\n## S1 Again\n\n## NEX-4 Other\nblocks: NEX-99\n", &known());
    let messages: Vec<(u32, bool)> = draft.problems.iter().map(|problem| (problem.line, problem.blocking)).collect();
    assert!(messages.contains(&(1, true)));
    assert!(draft.problems.iter().any(|problem| problem.message.contains("S9")));
    assert!(draft.problems.iter().any(|problem| problem.message.contains("itself")));
    assert!(draft.problems.iter().any(|problem| problem.message.contains("more than one")));
    assert!(draft.problems.iter().any(|problem| problem.message.contains("NEX-99") && !problem.blocking));
}

#[test]
fn a_blocking_cycle_is_reported() {
    let draft = parse("## S1 A\nblocks: S2\n\nx\n## S2 B\nblocks: S1\n\ny\n", &HashSet::new());
    assert!(draft.problems.iter().any(|problem| problem.message.contains("itself") && problem.blocking));
}

#[test]
fn new_stories_are_created_after_what_blocks_them_and_their_ids_replaced() {
    let draft = parse(DOCUMENT, &known());
    assert_eq!(creation_order(&draft), vec!["S1".to_owned(), "S2".to_owned()]);
    let created: HashMap<String, String> = [("S1", "NEX-20"), ("S2", "NEX-21")].iter().map(|(from, to)| ((*from).to_owned(), (*to).to_owned())).collect();
    let text = replace_ids("## S1 x\nblocks: S2, S10\n", &created);
    assert_eq!(text, "## NEX-20 x\nblocks: NEX-21, S10\n");
}

#[test]
fn the_preview_puts_drafts_on_the_tracker_graph() {
    let base = TicketGraph {
        nodes: vec![TicketNode {
            id: "NEX-12".into(),
            title: "Old".into(),
            state: "Todo".into(),
            stage: TicketStage::Open,
            url: None,
            labels: Vec::new(),
            ready: true,
            draft: false,
            assignees: vec!["Ana".into()],
            assignee_names: vec!["Ana".into()],
            layer: 0,
            row: 0,
        }],
        ..TicketGraph::default()
    };
    let graph = preview(&base, &parse(DOCUMENT, &known()));
    let node = |id: &str| graph.nodes.iter().find(|node| node.id == id);
    assert!(node("S1").is_some_and(|node| node.draft));
    assert!(node("NEX-12").is_some_and(|node| node.draft && node.title == "[BE] Existing ticket, retitled" && !node.ready));
    assert!(graph.edges.iter().any(|edge| edge.from == "S1" && edge.to == "NEX-12"));
}

#[test]
fn a_rendered_story_reads_back_the_same() {
    let story = DraftStory { id: "NEX-7".into(), title: "T".into(), labels: vec!["A".into()], blocks: vec!["NEX-8".into()], body: "Body".into(), line: 1, ..DraftStory::default() };
    let back = parse(&render_story(&story), &HashSet::new());
    assert_eq!(back.stories[0].labels, story.labels);
    assert_eq!(back.stories[0].blocks, story.blocks);
    assert_eq!(back.stories[0].body, "Body");
}

#[test]
fn a_blank_line_between_the_heading_and_the_header_is_skipped() {
    let draft = parse("## S1 [FE] A\n\nlabels: Frontend\nblocked by: S2\n\nBody.\n\n## S2 [BE] B\n\nBody.\n", &HashSet::new());
    let first = &draft.stories[0];
    assert_eq!(first.labels, vec!["Frontend".to_owned()]);
    assert_eq!(first.blocked_by, vec!["S2".to_owned()]);
    assert_eq!(first.body, "Body.");
}
