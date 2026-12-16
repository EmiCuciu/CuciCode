use std::collections::BTreeMap;

use super::*;

fn node(id: &str, stage: TicketStage) -> TicketNode {
    TicketNode {
        id: id.into(),
        title: id.into(),
        state: String::new(),
        stage,
        url: None,
        labels: Vec::new(),
        ready: false,
        draft: false,
        assignees: Vec::new(),
        assignee_names: Vec::new(),
        layer: 0,
        row: 0,
    }
}

fn edge(from: &str, to: &str, kind: RelationKind) -> TicketEdge {
    TicketEdge { from: from.into(), to: to.into(), kind }
}

#[test]
fn every_ticket_stays_and_only_known_distinct_links_remain() {
    let graph = finish(TicketGraph {
        nodes: vec![node("A", TicketStage::Done), node("B", TicketStage::Open), node("C", TicketStage::Done), node("D", TicketStage::Open)],
        edges: vec![edge("A", "B", RelationKind::Blocks), edge("B", "B", RelationKind::Related), edge("A", "B", RelationKind::Blocks), edge("B", "X", RelationKind::Blocks)],
        ..TicketGraph::default()
    });
    let mut ids: Vec<&str> = graph.nodes.iter().map(|node| node.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["A", "B", "C", "D"]);
    assert_eq!(graph.edges, vec![edge("A", "B", RelationKind::Blocks)]);
    let mut open: Vec<String> = open_part(graph).nodes.into_iter().map(|node| node.id).collect();
    open.sort_unstable();
    assert_eq!(open, ["A", "B", "D"]);
}

#[test]
fn namesakes_get_an_initial_and_shared_initials_the_full_name() {
    let names: Vec<String> = ["Tudor Paraschiv", "Tudor Ivancea", "Tudor Popescu", "Emilian Cuciurean", "octocat", "Ana Pop", "Ana Ionescu"].iter().map(|name| (*name).to_owned()).collect();
    let short = short_names(&names);
    assert_eq!(short["Tudor Paraschiv"], "Tudor Paraschiv");
    assert_eq!(short["Tudor Popescu"], "Tudor Popescu");
    assert_eq!(short["Tudor Ivancea"], "Tudor I");
    assert_eq!(short["Emilian Cuciurean"], "Emilian");
    assert_eq!(short["octocat"], "octocat");
    assert_eq!((short["Ana Pop"].as_str(), short["Ana Ionescu"].as_str()), ("Ana P", "Ana I"));
}

#[test]
fn a_filter_keeps_the_chosen_states_and_labels_and_closes_the_gaps() {
    let mut done = node("A", TicketStage::Done);
    done.state = "Done".into();
    let mut open = node("B", TicketStage::Open);
    open.state = "Todo".into();
    open.labels = vec!["Release 27/3".into(), "AuthorizationRework".into()];
    let mut other = node("C", TicketStage::Open);
    other.state = "Todo".into();
    let graph = finish(TicketGraph { nodes: vec![done, open, other], edges: vec![edge("A", "B", RelationKind::Blocks), edge("B", "C", RelationKind::Blocks)], ..TicketGraph::default() });
    assert_eq!(states(&graph), ["Todo", "Done"]);
    assert_eq!(unfinished_states(&graph), ["Todo"]);
    assert_eq!(labels(&graph), ["AuthorizationRework", "Release 27/3"]);
    let shown = filtered(&graph, &TicketFilter { states: unfinished_states(&graph), labels: Vec::new() });
    let ids: Vec<(&str, u32)> = shown.nodes.iter().map(|node| (node.id.as_str(), node.layer)).collect();
    assert_eq!(ids, [("B", 0), ("C", 1)]);
    assert_eq!(shown.edges, vec![edge("B", "C", RelationKind::Blocks)]);
    let labelled = filtered(&graph, &TicketFilter { states: states(&graph), labels: vec!["AuthorizationRework".into()] });
    assert_eq!(labelled.nodes.iter().map(|node| node.id.as_str()).collect::<Vec<_>>(), ["B"]);
}

#[test]
fn a_ticket_is_ready_when_every_ticket_blocking_it_is_done() {
    let graph = finish(TicketGraph {
        nodes: vec![node("A", TicketStage::Done), node("B", TicketStage::Open), node("C", TicketStage::Open), node("D", TicketStage::Started)],
        edges: vec![edge("A", "B", RelationKind::Blocks), edge("B", "C", RelationKind::Blocks), edge("D", "C", RelationKind::Related)],
        ..TicketGraph::default()
    });
    let ready = |id: &str| graph.nodes.iter().find(|node| node.id == id).is_some_and(|node| node.ready);
    assert!(ready("B"));
    assert!(!ready("C"));
    assert!(!ready("D"));
    let layer = |id: &str| graph.nodes.iter().find(|node| node.id == id).map(|node| node.layer);
    assert_eq!((layer("A"), layer("B"), layer("C"), layer("D")), (Some(0), Some(1), Some(2), Some(0)));
}

#[test]
fn a_cycle_does_not_loop_forever() {
    let graph = finish(TicketGraph {
        nodes: vec![node("A", TicketStage::Open), node("B", TicketStage::Open)],
        edges: vec![edge("A", "B", RelationKind::Blocks), edge("B", "A", RelationKind::Blocks)],
        ..TicketGraph::default()
    });
    assert!(graph.nodes.iter().all(|node| node.layer < 2));
}

#[test]
fn kaneo_is_the_source_only_when_the_settings_choose_it_with_a_key() {
    let env: BTreeMap<String, String> =
        [("TRACKER", "kaneo"), ("KANEO_API_URL", "https://kaneo.example.com"), ("KANEO_API_KEY", "k"), ("KANEO_WORKSPACE", "w")].iter().map(|(key, value)| ((*key).into(), (*value).into())).collect();
    assert!(matches!(TrackerSource::of_project(&env, &[]), Some(TrackerSource::Kaneo(KaneoSource { project: None, .. }))));
    let mut without_key = env.clone();
    without_key.remove("KANEO_API_KEY");
    assert_eq!(TrackerSource::of_project(&without_key, &[]), None);
}

#[test]
fn tickets_without_links_are_packed_in_a_grid_after_the_linked_ones() {
    let mut nodes = vec![node("A", TicketStage::Open), node("B", TicketStage::Open)];
    nodes.extend((0..9).map(|index| node(&format!("L{index}"), TicketStage::Open)));
    let graph = finish(TicketGraph { nodes, edges: vec![edge("A", "B", RelationKind::Blocks)], ..TicketGraph::default() });
    let loose: Vec<_> = graph.nodes.iter().filter(|node| node.id.starts_with('L')).collect();
    assert!(loose.iter().all(|node| node.layer >= 2 && node.row < 3));
    assert_eq!(loose.iter().map(|node| node.layer).max(), Some(4));
    assert_eq!(layout::loose_rows(9, 1), 3);
    assert_eq!(layout::loose_rows(2, 5), 5);
}

#[test]
fn search_finds_the_exact_id_then_ids_in_natural_order_then_titles() {
    let mut titled = node("WEB-3", TicketStage::Open);
    titled.title = "Fix nex-7 regression".into();
    let graph = TicketGraph {
        nodes: vec![node("NEX-70", TicketStage::Open), titled, node("NEX-712", TicketStage::Open), node("NEX-7", TicketStage::Open), node("NEX-8", TicketStage::Open)],
        ..TicketGraph::default()
    };
    assert_eq!(search(&graph, " nex-7 "), vec!["NEX-7", "NEX-70", "NEX-712", "WEB-3"]);
    assert_eq!(search(&graph, "NEX-"), vec!["NEX-7", "NEX-8", "NEX-70", "NEX-712"]);
    assert_eq!(search(&graph, "7"), vec!["NEX-7", "NEX-70", "NEX-712", "WEB-3"]);
    assert_eq!(search(&graph, "70"), vec!["NEX-70"]);
    assert!(search(&graph, "  ").is_empty());
    assert!(search(&graph, "zzz").is_empty());
}

#[test]
fn search_finds_a_persons_tickets_by_full_first_last_or_short_name() {
    let full = ["Tudor Ivancea", "Tudor Paraschiv", "Tudor Popescu"];
    let short = short_names(&full.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>());
    let mut nodes: Vec<TicketNode> = full
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let mut ticket = node(&format!("NEX-{}", index + 1), TicketStage::Open);
            ticket.assignee_names = vec![(*name).to_owned()];
            ticket.assignees = vec![short[*name].clone()];
            ticket
        })
        .collect();
    let mut titled = node("NEX-9", TicketStage::Open);
    titled.title = "Ask Tudor about roles".into();
    nodes.push(titled);
    let graph = TicketGraph { nodes, ..TicketGraph::default() };
    assert_eq!(search(&graph, "tudor"), vec!["NEX-1", "NEX-2", "NEX-3", "NEX-9"]);
    assert_eq!(search(&graph, "tudor i"), vec!["NEX-1"]);
    assert_eq!(search(&graph, "paraschiv"), vec!["NEX-2"]);
}

#[test]
fn the_filter_offers_every_board_state_even_without_tickets() {
    let mut todo = node("A", TicketStage::Open);
    todo.state = "Todo".into();
    let graph = TicketGraph {
        nodes: vec![todo],
        states: vec![
            BoardState { name: "Backlog".into(), finished: false },
            BoardState { name: "Todo".into(), finished: false },
            BoardState { name: "Testable".into(), finished: false },
            BoardState { name: "Done".into(), finished: true },
        ],
        ..TicketGraph::default()
    };
    assert_eq!(states(&graph), ["Backlog", "Todo", "Testable", "Done"]);
    assert_eq!(unfinished_states(&graph), ["Backlog", "Todo", "Testable"]);
}
