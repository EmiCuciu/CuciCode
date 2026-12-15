use std::collections::BTreeMap;

use super::*;

fn node(id: &str, stage: TicketStage) -> TicketNode {
    TicketNode { id: id.into(), title: id.into(), state: String::new(), stage, url: None, labels: Vec::new(), ready: false, draft: false, layer: 0, row: 0 }
}

fn edge(from: &str, to: &str, kind: RelationKind) -> TicketEdge {
    TicketEdge { from: from.into(), to: to.into(), kind }
}

#[test]
fn only_open_tickets_and_the_finished_ones_linked_to_them_stay() {
    let graph = finish(TicketGraph {
        nodes: vec![node("A", TicketStage::Done), node("B", TicketStage::Open), node("C", TicketStage::Done), node("D", TicketStage::Open)],
        edges: vec![edge("A", "B", RelationKind::Blocks), edge("B", "B", RelationKind::Related), edge("A", "B", RelationKind::Blocks), edge("B", "X", RelationKind::Blocks)],
        ..TicketGraph::default()
    });
    let mut ids: Vec<&str> = graph.nodes.iter().map(|node| node.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["A", "B", "D"]);
    assert_eq!(graph.edges, vec![edge("A", "B", RelationKind::Blocks)]);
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
