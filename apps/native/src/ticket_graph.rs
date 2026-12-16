//! Where the ticket graph's boxes and arrows go on screen: every layer is a column, every row a box inside it, and an
//! arrow leaves a box on its right edge and enters a later one on its left edge, through the bands between rows when it
//! skips layers.

use cucicode_core::tracker::{RelationKind, TicketGraph, TicketNode, TicketStage};

/// The width of a ticket's box.
pub const NODE_WIDTH: f32 = 230.0;
/// The height of a ticket's box without labels.
pub const NODE_HEIGHT: f32 = 66.0;
/// The height one row of label chips adds to a box.
pub const CHIP_ROW: f32 = 18.0;
/// The space between two label chips.
pub const CHIP_GAP: f32 = 4.0;
/// The space a box's padding and colour stripe take from its width.
pub const BOX_INSET: f32 = 20.0;
const CHIP_CHAR_WIDTH: f32 = 6.0;
const CHIP_PADDING: f32 = 10.0;
/// The space between two columns, where the arrows run.
pub const LAYER_GAP: f32 = 96.0;
/// The space between two boxes of a column.
pub const ROW_GAP: f32 = 22.0;
/// The margin around the whole graph.
pub const MARGIN: f32 = 24.0;

/// How many rows a box's label chips wrap onto, estimated from their length.
pub fn label_rows(labels: &[String]) -> usize {
    let room = NODE_WIDTH - BOX_INSET;
    let mut rows = 0;
    let mut used = room;
    for label in labels {
        let width = (label.chars().count() as f32 * CHIP_CHAR_WIDTH + CHIP_PADDING).min(room);
        if used + CHIP_GAP + width > room {
            rows += 1;
            used = width;
        } else {
            used += CHIP_GAP + width;
        }
    }
    rows
}

/// The height of every box of the graph: tall enough for the ticket with the most rows of labels.
pub fn card_height(graph: &TicketGraph) -> f32 {
    NODE_HEIGHT + graph.nodes.iter().map(|node| label_rows(&node.labels)).max().unwrap_or(0) as f32 * CHIP_ROW
}

/// The top-left corner of a ticket's box when boxes are `height` tall.
pub fn node_origin(node: &TicketNode, height: f32) -> (f32, f32) {
    (MARGIN + node.layer as f32 * (NODE_WIDTH + LAYER_GAP), MARGIN + node.row as f32 * (height + ROW_GAP))
}

/// The size the graph needs, margins included.
pub fn canvas_size(graph: &TicketGraph) -> (f32, f32) {
    let height = card_height(graph);
    let (right, bottom) = graph.nodes.iter().map(|node| node_origin(node, height)).fold((0.0_f32, 0.0_f32), |(right, bottom), (x, y)| (right.max(x + NODE_WIDTH), bottom.max(y + height)));
    (right + MARGIN, bottom + MARGIN)
}

/// How much of the band between two rows the long arrows sharing it spread over.
const LANE_SPREAD: f32 = ROW_GAP - 6.0;
/// How far an arrow's curve reaches past its ends, as a share of the distance it covers.
const CURVE_PULL: f32 = 0.45;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

/// The line an edge follows: from `start` through `waypoints` to `end`, with its label at `label`.
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeRoute {
    /// Where the line leaves its source's box.
    pub start: (f32, f32),
    /// The points it passes on the way, in the free band between two rows of boxes.
    pub waypoints: Vec<(f32, f32)>,
    /// Where it enters its target's box.
    pub end: (f32, f32),
    /// Where its label goes.
    pub label: (f32, f32),
}

impl EdgeRoute {
    /// Every point of the line in order, ends included.
    pub fn points(&self) -> Vec<(f32, f32)> {
        std::iter::once(self.start).chain(self.waypoints.iter().copied()).chain(std::iter::once(self.end)).collect()
    }
}

fn sides(from: &TicketNode, to: &TicketNode) -> (Side, Side) {
    if to.layer > from.layer {
        (Side::Right, Side::Left)
    } else if to.layer == from.layer {
        if to.row > from.row {
            (Side::Bottom, Side::Top)
        } else {
            (Side::Top, Side::Bottom)
        }
    } else {
        (Side::Left, Side::Right)
    }
}

fn anchor(node: &TicketNode, height: f32, side: Side, (slot, count): (usize, usize)) -> (f32, f32) {
    let (x, y) = node_origin(node, height);
    let share = (slot + 1) as f32 / (count + 1) as f32;
    match side {
        Side::Left => (x, y + height * share),
        Side::Right => (x + NODE_WIDTH, y + height * share),
        Side::Top => (x + NODE_WIDTH * share, y),
        Side::Bottom => (x + NODE_WIDTH * share, y + height),
    }
}

fn lane_y(lane: u32, height: f32) -> f32 {
    MARGIN + lane as f32 * (height + ROW_GAP) - ROW_GAP / 2.0
}

fn spread((slot, count): (usize, usize)) -> f32 {
    -LANE_SPREAD / 2.0 + LANE_SPREAD * (slot + 1) as f32 / (count + 1) as f32
}

fn slots<K: std::hash::Hash + Eq, O: Ord>(groups: std::collections::HashMap<K, Vec<(O, usize)>>) -> std::collections::HashMap<usize, (usize, usize)> {
    let mut placed = std::collections::HashMap::new();
    for mut members in groups.into_values() {
        members.sort();
        let count = members.len();
        for (slot, (_, member)) in members.into_iter().enumerate() {
            placed.insert(member, (slot, count));
        }
    }
    placed
}

/// The route of every edge, in the order of `graph.edges`; `None` for an edge whose end is not in the graph. Edges
/// sharing a side of a box each get their own point on it, ordered by where their other end sits, and an edge that
/// skips layers runs through the free band between two rows instead of behind the boxes it passes.
pub fn edge_routes(graph: &TicketGraph) -> Vec<Option<EdgeRoute>> {
    let ends: Vec<Option<(&TicketNode, &TicketNode)>> =
        graph.edges.iter().map(|edge| Some((graph.nodes.iter().find(|node| node.id == edge.from)?, graph.nodes.iter().find(|node| node.id == edge.to)?))).collect();
    let mut leaving = std::collections::HashMap::new();
    let mut entering = std::collections::HashMap::new();
    let mut lanes = std::collections::HashMap::new();
    for (index, (from, to)) in ends.iter().enumerate().filter_map(|(index, pair)| pair.map(|pair| (index, pair))) {
        let (from_side, to_side) = sides(from, to);
        leaving.entry((from.id.as_str(), from_side)).or_insert_with(Vec::new).push(((to.row, to.layer, index), index));
        entering.entry((to.id.as_str(), to_side)).or_insert_with(Vec::new).push(((from.row, from.layer, index), index));
        if to.layer > from.layer + 1 {
            let lane = if to.row < from.row { from.row } else { from.row + 1 };
            lanes.entry(lane).or_insert_with(Vec::new).push(((from.layer, to.layer, to.row, index), index));
        }
    }
    let (leaving, entering, lane_slots) = (slots(leaving), slots(entering), slots(lanes));
    let height = card_height(graph);
    ends.iter()
        .enumerate()
        .map(|(index, pair)| {
            let (from, to) = (*pair)?;
            let (from_side, to_side) = sides(from, to);
            let start = anchor(from, height, from_side, leaving.get(&index).copied().unwrap_or((0, 1)));
            let end = anchor(to, height, to_side, entering.get(&index).copied().unwrap_or((0, 1)));
            let waypoints = match lane_slots.get(&index) {
                Some(&slot) if to.layer > from.layer + 1 => {
                    let lane = if to.row < from.row { from.row } else { from.row + 1 };
                    let y = lane_y(lane, height) + spread(slot);
                    vec![(node_origin(from, height).0 + NODE_WIDTH + LAYER_GAP / 2.0, y), (node_origin(to, height).0 - LAYER_GAP / 2.0, y)]
                }
                _ => Vec::new(),
            };
            let label = match waypoints.as_slice() {
                [first, last] => midpoint(*first, *last),
                _ => midpoint(start, end),
            };
            Some(EdgeRoute { start, waypoints, end, label })
        })
        .collect()
}

/// The two control points of the curve between consecutive route points `a` and `b`: it leaves and arrives level
/// when the points are side by side, upright when one is above the other, and never reaches past either point.
pub fn curve_controls((ax, ay): (f32, f32), (bx, by): (f32, f32)) -> ((f32, f32), (f32, f32)) {
    let (dx, dy) = (bx - ax, by - ay);
    if dx.abs() > f32::EPSILON {
        let pull = (dx.abs().max(dy.abs()) * CURVE_PULL).min(dx.abs()) * dx.signum();
        ((ax + pull, ay), (bx - pull, by))
    } else {
        let pull = dy.abs() * CURVE_PULL * dy.signum();
        ((ax, ay + pull), (bx, by - pull))
    }
}

/// The ticket `id` and every ticket linked to it either way.
pub fn neighbourhood(graph: &TicketGraph, id: &str) -> std::collections::HashSet<String> {
    graph
        .edges
        .iter()
        .filter_map(|edge| {
            if edge.from == id {
                Some(edge.to.clone())
            } else if edge.to == id {
                Some(edge.from.clone())
            } else {
                None
            }
        })
        .chain(std::iter::once(id.to_owned()))
        .collect()
}

/// The smallest zoom the graph allows.
pub const MIN_SCALE: f32 = 0.2;
/// The largest zoom the graph allows.
pub const MAX_SCALE: f32 = 2.5;
/// How much one zoom button press, or one wheel notch, changes the zoom.
pub const ZOOM_STEP: f32 = 1.2;
/// Below this zoom a card is too small to read, so going to a ticket zooms back to natural size.
pub const READABLE_SCALE: f32 = 0.6;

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

    /// The camera with the graph point `target` in the middle of a viewport of `viewport`, at the same zoom unless
    /// that is below [`READABLE_SCALE`], when it goes back to natural size.
    pub fn centred_on(self, (target_x, target_y): (f32, f32), (viewport_width, viewport_height): (f32, f32)) -> Self {
        let scale = if self.scale < READABLE_SCALE { 1.0 } else { self.scale };
        Self { x: viewport_width / 2.0 - target_x * scale, y: viewport_height / 2.0 - target_y * scale, scale }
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

/// The words written on an edge as the ticket at one of its ends reads it: what it does to the other ticket when the
/// edge leaves it, what is done to it when the edge enters it.
pub fn edge_label_from(kind: RelationKind, outgoing: bool) -> &'static str {
    match (kind, outgoing) {
        (RelationKind::Blocks, false) => "blocked by",
        (RelationKind::Subtask, false) => "part of",
        _ => edge_label(kind),
    }
}

/// The middle of the line between two points, where its label goes.
pub fn midpoint((from_x, from_y): (f32, f32), (to_x, to_y): (f32, f32)) -> (f32, f32) {
    ((from_x + to_x) / 2.0, (from_y + to_y) / 2.0)
}
