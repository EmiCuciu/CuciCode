//! Where the ticket graph's boxes and arrows go on screen: every layer is a column, every row a box inside it, and an
//! arrow leaves a box on its right edge and enters the next one on its left edge.

use cucicode_core::tracker::{RelationKind, TicketEdge, TicketGraph, TicketNode, TicketStage};

/// The width of a ticket's box.
pub const NODE_WIDTH: f32 = 230.0;
/// The height of a ticket's box.
pub const NODE_HEIGHT: f32 = 66.0;
/// The space between two columns, where the arrows run.
pub const LAYER_GAP: f32 = 96.0;
/// The space between two boxes of a column.
pub const ROW_GAP: f32 = 22.0;
/// The margin around the whole graph.
pub const MARGIN: f32 = 24.0;

/// The top-left corner of a ticket's box.
pub fn node_origin(node: &TicketNode) -> (f32, f32) {
    (MARGIN + node.layer as f32 * (NODE_WIDTH + LAYER_GAP), MARGIN + node.row as f32 * (NODE_HEIGHT + ROW_GAP))
}

/// The size the graph needs, margins included.
pub fn canvas_size(graph: &TicketGraph) -> (f32, f32) {
    let (width, height) = graph.nodes.iter().map(node_origin).fold((0.0_f32, 0.0_f32), |(width, height), (x, y)| (width.max(x + NODE_WIDTH), height.max(y + NODE_HEIGHT)));
    (width + MARGIN, height + MARGIN)
}

/// The start and end of an edge's arrow: the middle of the source's right edge and of the target's left edge, or the
/// facing edges when the target sits in the same column or before it. `None` when an end is not in the graph.
pub fn edge_ends(graph: &TicketGraph, edge: &TicketEdge) -> Option<((f32, f32), (f32, f32))> {
    let from = graph.nodes.iter().find(|node| node.id == edge.from)?;
    let to = graph.nodes.iter().find(|node| node.id == edge.to)?;
    let ((from_x, from_y), (to_x, to_y)) = (node_origin(from), node_origin(to));
    let middle = NODE_HEIGHT / 2.0;
    if to.layer > from.layer {
        Some(((from_x + NODE_WIDTH, from_y + middle), (to_x, to_y + middle)))
    } else if to.layer == from.layer {
        let center = NODE_WIDTH / 2.0;
        if to.row > from.row {
            Some(((from_x + center, from_y + NODE_HEIGHT), (to_x + center, to_y)))
        } else {
            Some(((from_x + center, from_y), (to_x + center, to_y + NODE_HEIGHT)))
        }
    } else {
        Some(((from_x, from_y + middle), (to_x + NODE_WIDTH, to_y + middle)))
    }
}

/// The smallest zoom the graph allows.
pub const MIN_SCALE: f32 = 0.2;
/// The largest zoom the graph allows.
pub const MAX_SCALE: f32 = 2.5;
/// How much one zoom button press, or one wheel notch, changes the zoom.
pub const ZOOM_STEP: f32 = 1.2;

/// How the graph sits in its viewport: shifted by `x`, `y` screen pixels and scaled by `scale`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// Horizontal shift in screen pixels.
    pub x: f32,
    /// Vertical shift in screen pixels.
    pub y: f32,
    /// The zoom, 1 at natural size.
    pub scale: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self { x: 0.0, y: 0.0, scale: 1.0 }
    }
}

impl Camera {
    /// Where a graph point lands in the viewport.
    pub fn to_screen(self, (x, y): (f32, f32)) -> (f32, f32) {
        (self.x + x * self.scale, self.y + y * self.scale)
    }

    /// Moved by a drag of `dx`, `dy` screen pixels.
    pub fn panned(self, dx: f32, dy: f32) -> Self {
        Self { x: self.x + dx, y: self.y + dy, ..self }
    }

    /// Zoomed by `factor` around the viewport point `anchor`, which stays over the same part of the graph.
    pub fn zoomed(self, factor: f32, (anchor_x, anchor_y): (f32, f32)) -> Self {
        let scale = (self.scale * factor).clamp(MIN_SCALE, MAX_SCALE);
        let ratio = scale / self.scale;
        Self { x: anchor_x - (anchor_x - self.x) * ratio, y: anchor_y - (anchor_y - self.y) * ratio, scale }
    }

    /// The camera that shows the whole graph of `size` in a viewport of `viewport`, centred, never above natural size.
    pub fn fitting((width, height): (f32, f32), (viewport_width, viewport_height): (f32, f32)) -> Self {
        if width <= 0.0 || height <= 0.0 || viewport_width <= 0.0 || viewport_height <= 0.0 {
            return Self::default();
        }
        let scale = (viewport_width / width).min(viewport_height / height).clamp(MIN_SCALE, 1.0);
        Self { x: (viewport_width - width * scale) / 2.0, y: (viewport_height - height * scale) / 2.0, scale }
    }
}

/// What a ticket's colour says about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Not done, and a ticket that is not done blocks it.
    Blocked,
    /// Open, and nothing unfinished blocks it: it can start now.
    Ready,
    /// Finished: implemented or done.
    Done,
    /// In progress, nothing blocks it, and linked to other tickets as related.
    Related,
    /// In progress, with nothing blocking it.
    Settled,
}

/// The colour category of `node` within `graph`.
pub fn tone(graph: &TicketGraph, node: &TicketNode) -> Tone {
    let done = |id: &str| graph.nodes.iter().any(|other| other.id == id && other.stage == TicketStage::Done);
    let blocked = node.stage != TicketStage::Done && graph.edges.iter().any(|edge| edge.kind == RelationKind::Blocks && edge.to == node.id && !done(&edge.from));
    let related = graph.edges.iter().any(|edge| edge.kind == RelationKind::Related && (edge.from == node.id || edge.to == node.id));
    if blocked {
        Tone::Blocked
    } else if node.ready {
        Tone::Ready
    } else if node.stage == TicketStage::Done {
        Tone::Done
    } else if related {
        Tone::Related
    } else {
        Tone::Settled
    }
}

/// The words written on an edge, read from its source to its target.
pub fn edge_label(kind: RelationKind) -> &'static str {
    match kind {
        RelationKind::Blocks => "blocks",
        RelationKind::Subtask => "contains",
        RelationKind::Related => "related",
    }
}

/// The middle of the line between two points, where its label goes.
pub fn midpoint((from_x, from_y): (f32, f32), (to_x, to_y): (f32, f32)) -> (f32, f32) {
    ((from_x + to_x) / 2.0, (from_y + to_y) / 2.0)
}
