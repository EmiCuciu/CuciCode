use cucicode_core::tracker::{RelationKind, TicketEdge, TicketGraph, TicketNode, TicketStage};
use cucicode_native::ticket_graph::{canvas_size, edge_ends, node_origin, LAYER_GAP, MARGIN, NODE_HEIGHT, NODE_WIDTH, ROW_GAP};

fn node(id: &str, layer: u32, row: u32) -> TicketNode {
    TicketNode { id: id.into(), title: id.into(), state: String::new(), stage: TicketStage::Open, url: None, labels: Vec::new(), ready: false, draft: false, layer, row }
}

#[test]
fn boxes_sit_in_columns_by_layer_and_arrows_join_facing_edges() {
    let graph = TicketGraph {
        nodes: vec![node("A", 0, 0), node("B", 1, 1), node("C", 1, 0)],
        edges: vec![TicketEdge { from: "A".into(), to: "B".into(), kind: RelationKind::Blocks }, TicketEdge { from: "C".into(), to: "B".into(), kind: RelationKind::Related }],
        ..TicketGraph::default()
    };
    assert_eq!(node_origin(&graph.nodes[1]), (MARGIN + NODE_WIDTH + LAYER_GAP, MARGIN + NODE_HEIGHT + ROW_GAP));
    let ((from_x, _), (to_x, _)) = edge_ends(&graph, &graph.edges[0]).unwrap_or_default();
    assert!((from_x - (MARGIN + NODE_WIDTH)).abs() < f32::EPSILON);
    assert!((to_x - (MARGIN + NODE_WIDTH + LAYER_GAP)).abs() < f32::EPSILON);
    let ((_, from_y), (_, to_y)) = edge_ends(&graph, &graph.edges[1]).unwrap_or_default();
    assert!(from_y < to_y);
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
