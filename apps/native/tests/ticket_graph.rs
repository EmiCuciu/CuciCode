use cucicode_core::tracker::{RelationKind, TicketEdge, TicketGraph, TicketNode, TicketStage};
use cucicode_native::ticket_graph::{
    canvas_size, card_height, edge_label_from, edge_routes, label_rows, neighbourhood, node_origin, Camera, CHIP_ROW, LAYER_GAP, MARGIN, NODE_HEIGHT, NODE_WIDTH, READABLE_SCALE, ROW_GAP,
};

fn node(id: &str, layer: u32, row: u32) -> TicketNode {
    TicketNode {
        id: id.into(),
        title: id.into(),
        state: String::new(),
        stage: TicketStage::Open,
        url: None,
        labels: Vec::new(),
        ready: false,
        draft: false,
        assignees: Vec::new(),
        assignee_names: Vec::new(),
        layer,
        row,
    }
}

#[test]
fn boxes_sit_in_columns_by_layer_and_arrows_join_facing_edges() {
    let graph = TicketGraph {
        nodes: vec![node("A", 0, 0), node("B", 1, 1), node("C", 1, 0)],
        edges: vec![TicketEdge { from: "A".into(), to: "B".into(), kind: RelationKind::Blocks }, TicketEdge { from: "C".into(), to: "B".into(), kind: RelationKind::Related }],
        ..TicketGraph::default()
    };
    assert_eq!(node_origin(&graph.nodes[1], NODE_HEIGHT), (MARGIN + NODE_WIDTH + LAYER_GAP, MARGIN + NODE_HEIGHT + ROW_GAP));
    let routes = edge_routes(&graph);
    let blocks = routes[0].clone().unwrap_or_else(|| unreachable!());
    assert!((blocks.start.0 - (MARGIN + NODE_WIDTH)).abs() < f32::EPSILON);
    assert!((blocks.end.0 - (MARGIN + NODE_WIDTH + LAYER_GAP)).abs() < f32::EPSILON);
    let related = routes[1].clone().unwrap_or_else(|| unreachable!());
    assert!(related.start.1 < related.end.1);
    let (width, height) = canvas_size(&graph);
    assert!((width - (2.0 * MARGIN + 2.0 * NODE_WIDTH + LAYER_GAP)).abs() < f32::EPSILON);
    assert!((height - (2.0 * MARGIN + 2.0 * NODE_HEIGHT + ROW_GAP)).abs() < f32::EPSILON);
}

#[test]
fn zooming_keeps_the_point_under_the_cursor_and_fitting_centres_the_graph() {
    use cucicode_native::ticket_graph::{Camera, MAX_SCALE};
    let camera = Camera { x: 10.0, y: 20.0, scale: 1.0 };
    let under = camera.to_screen((100.0, 50.0));
    let zoomed = camera.zoomed(2.0, under);
    let after = zoomed.to_screen((100.0, 50.0));
    assert!((after.0 - under.0).abs() < 1e-3 && (after.1 - under.1).abs() < 1e-3);
    assert!((camera.zoomed(100.0, (0.0, 0.0)).scale - MAX_SCALE).abs() < f32::EPSILON);
    assert_eq!(camera.panned(5.0, -5.0), Camera { x: 15.0, y: 15.0, scale: 1.0 });
    let fit = Camera::fitting((400.0, 100.0), (200.0, 200.0));
    assert!((fit.scale - 0.5).abs() < f32::EPSILON);
    assert!((fit.x - 0.0).abs() < f32::EPSILON && (fit.y - 75.0).abs() < f32::EPSILON);
    assert_eq!(Camera::fitting((100.0, 100.0), (1000.0, 1000.0)).scale, 1.0);
}

#[test]
fn a_ticket_is_coloured_by_what_holds_it_up() {
    use cucicode_native::ticket_graph::{tone, Tone};
    let mut done = node("D", 0, 0);
    done.stage = TicketStage::Done;
    let mut ready = node("R", 0, 1);
    ready.ready = true;
    let mut started = node("S", 0, 2);
    started.stage = TicketStage::Started;
    let graph = TicketGraph {
        nodes: vec![done, ready, started, node("B", 1, 0), node("X", 1, 1)],
        edges: vec![
            TicketEdge { from: "R".into(), to: "B".into(), kind: RelationKind::Blocks },
            TicketEdge { from: "D".into(), to: "X".into(), kind: RelationKind::Blocks },
            TicketEdge { from: "S".into(), to: "X".into(), kind: RelationKind::Related },
        ],
        ..TicketGraph::default()
    };
    let tones: Vec<Tone> = graph.nodes.iter().map(|node| tone(&graph, node)).collect();
    assert_eq!(tones, vec![Tone::Done, Tone::Ready, Tone::Related, Tone::Blocked, Tone::Related]);
}

#[test]
fn edges_get_their_own_points_and_long_ones_run_between_the_rows() {
    let graph = TicketGraph {
        nodes: vec![node("A", 0, 0), node("B", 0, 1), node("M", 1, 0), node("Z", 2, 0)],
        edges: vec![
            TicketEdge { from: "A".into(), to: "Z".into(), kind: RelationKind::Blocks },
            TicketEdge { from: "B".into(), to: "Z".into(), kind: RelationKind::Blocks },
            TicketEdge { from: "M".into(), to: "Z".into(), kind: RelationKind::Blocks },
        ],
        ..TicketGraph::default()
    };
    let routes: Vec<_> = edge_routes(&graph).into_iter().flatten().collect();
    let mut entries: Vec<f32> = routes.iter().map(|route| route.end.1).collect();
    entries.dedup_by(|a, b| (*a - *b).abs() < f32::EPSILON);
    assert_eq!(entries.len(), 3);
    let middle_top = MARGIN;
    let middle_bottom = MARGIN + NODE_HEIGHT;
    for route in routes.iter().filter(|route| !route.waypoints.is_empty()) {
        for (_, y) in &route.waypoints {
            assert!(*y < middle_top || *y > middle_bottom, "a long edge must not cross the box in the middle column");
        }
    }
    assert_eq!(routes.iter().filter(|route| !route.waypoints.is_empty()).count(), 2);
    assert_eq!(neighbourhood(&graph, "M").len(), 2);
    assert_eq!(edge_label_from(RelationKind::Blocks, false), "blocked by");
    assert_eq!(edge_label_from(RelationKind::Subtask, true), "contains");
}

#[test]
fn boxes_grow_to_fit_their_label_chips() {
    assert_eq!(label_rows(&[]), 0);
    assert_eq!(label_rows(&["AuthorizationRework".into(), "Release 27/3".into()]), 1);
    let long: Vec<String> = (0..6).map(|index| format!("AuthorizationRework{index}")).collect();
    assert!(label_rows(&long) > 1);
    let mut labelled = node("A", 0, 0);
    labelled.labels = long.clone();
    let graph = TicketGraph { nodes: vec![labelled, node("B", 0, 1)], ..TicketGraph::default() };
    let height = card_height(&graph);
    assert!((height - (NODE_HEIGHT + label_rows(&long) as f32 * CHIP_ROW)).abs() < f32::EPSILON);
    assert!((node_origin(&graph.nodes[1], height).1 - (MARGIN + height + ROW_GAP)).abs() < f32::EPSILON);
}

#[test]
fn going_to_a_ticket_centres_it_and_zooms_in_only_when_too_small() {
    let close = Camera { x: 5.0, y: 5.0, scale: 1.5 }.centred_on((100.0, 40.0), (800.0, 600.0));
    assert_eq!(close.to_screen((100.0, 40.0)), (400.0, 300.0));
    assert_eq!(close.scale, 1.5);
    let far = Camera { x: 0.0, y: 0.0, scale: READABLE_SCALE / 2.0 }.centred_on((100.0, 40.0), (800.0, 600.0));
    assert_eq!(far.scale, 1.0);
    assert_eq!(far.to_screen((100.0, 40.0)), (400.0, 300.0));
}
