//! The Ticket graph screen: the selected project's tickets from its tracker (Kaneo or GitHub Issues) as boxes in layers,
//! with labelled arrows for what blocks what, which ticket contains which, and related tickets. A ticket is red when
//! something unfinished blocks it, green when it can start now, blue when it is done and yellow when it is only related
//! to others; clicking a box opens the ticket in the browser. A mouse wheel zooms around the pointer and a touchpad
//! scrolls the graph in both directions (pinch or Ctrl zooms); dragging with the wheel held, or with the left button
//! while Pan is on, moves it too.

use std::path::PathBuf;

use cucicode_core::tracker::{RelationKind, TicketGraph, TicketNode};
use gpui_kit::component::button::Button;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Disableable, Selectable, Sizable, StyledExt, Theme};
use gpui_kit::{
    canvas, div, point, prelude::*, px, Bounds, Context, CursorStyle, Hsla, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, PathBuilder, PinchEvent, Pixels, Point, Render, ScrollDelta,
    ScrollEvent, Window,
};

use crate::ticket_graph::{canvas_size, edge_ends, edge_label, midpoint, node_origin, tone, Camera, Tone, NODE_HEIGHT, NODE_WIDTH, ZOOM_STEP};

const SCREEN_TITLE: &str = "Ticket graph";
const NO_PROJECT_TEXT: &str = "Select a project to see how its tickets link.";
const LOADING_TEXT: &str = "Reading the tickets…";
const EMPTY_TEXT: &str = "The project has no open tickets.";
const REFRESH_LABEL: &str = "Refresh";
const PAN_LABEL: &str = "Pan";
const PAN_TOOLTIP: &str = "Drag the graph with the left button; dragging with the wheel held works without it";
const FIT_LABEL: &str = "Fit";
const TONES: [(Tone, &str, &str); 5] = [
    (Tone::Blocked, "Blocked", "waits for a ticket that is not done"),
    (Tone::Ready, "Ready", "open, nothing unfinished blocks it: it can start now"),
    (Tone::Done, "Done", "implemented or finished"),
    (Tone::Related, "Related", "in progress, linked to others only as related"),
    (Tone::Settled, "In progress", "being worked on, nothing blocks it"),
];
const EDGE_WIDTH: f32 = 1.6;
const ARROW_SIZE: f32 = 7.0;
const DASH: f32 = 5.0;
const CURVE_PULL: f32 = 0.45;
const TONE_BORDER: f32 = 1.5;
const SWATCH: f32 = 10.0;
const LABEL_WIDTH: f32 = 60.0;
const LABEL_HEIGHT: f32 = 16.0;
const LABEL_FONT: f32 = 10.0;
const LABEL_MIN_SCALE: f32 = 0.45;
const STAGE_STRIPE: f32 = 4.0;
const BOX_PADDING: f32 = 8.0;
const ID_FONT: f32 = 11.0;
const TITLE_FONT: f32 = 13.0;
const TITLE_LINES: usize = 2;
const WHEEL_LINE: f32 = 20.0;
const WHEEL_NOTCH: f32 = 60.0;
const PERCENT: f32 = 100.0;
const ZOOM_LABEL_WIDTH: f32 = 44.0;
const SCREEN_PADDING: f32 = 24.0;
const EMBEDDED_PADDING: f32 = 8.0;

enum Loaded {
    Nothing,
    Loading,
    Graph(TicketGraph),
    Failed(String),
}

/// The graph of the selected project, read when the screen is shown or refreshed, and where the user moved it.
pub struct TicketGraphView {
    project: Option<PathBuf>,
    project_name: String,
    chosen: Option<String>,
    loaded: Loaded,
    camera: Camera,
    viewport: Option<Bounds<Pixels>>,
    fit_pending: bool,
    panning: bool,
    drag: Option<Point<Pixels>>,
    embedded: bool,
}

impl Default for TicketGraphView {
    fn default() -> Self {
        Self::new()
    }
}

impl TicketGraphView {
    /// A screen with no project yet.
    pub fn new() -> Self {
        Self {
            project: None,
            project_name: String::new(),
            chosen: None,
            loaded: Loaded::Nothing,
            camera: Camera::default(),
            viewport: None,
            fit_pending: false,
            panning: false,
            drag: None,
            embedded: false,
        }
    }

    /// A graph another screen feeds with [`Self::show_graph`]: only the zoom controls and the legend, no title,
    /// project buttons or refresh.
    pub fn embedded() -> Self {
        Self { embedded: true, ..Self::new() }
    }

    /// Shows `graph`, fitting it the first time a graph appears and keeping where the user moved it after that.
    pub fn show_graph(&mut self, graph: TicketGraph, cx: &mut Context<Self>) {
        let first = !matches!(self.loaded, Loaded::Graph(_));
        self.loaded = Loaded::Graph(graph);
        if first {
            self.fit_pending = true;
            self.fit();
        }
        cx.notify();
    }

    /// Shows a message instead of a graph, such as why the tracker could not be read.
    pub fn show_problem(&mut self, problem: String, cx: &mut Context<Self>) {
        self.loaded = Loaded::Failed(problem);
        cx.notify();
    }

    /// Shows the graph of `project`, reading it again.
    pub fn set_project(&mut self, project: Option<PathBuf>, name: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.project != project {
            self.chosen = None;
        }
        self.project = project;
        self.project_name = name;
        self.reload(window, cx);
    }

    fn choose(&mut self, project_id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.chosen = Some(project_id);
        self.reload(window, cx);
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.clone() else {
            self.loaded = Loaded::Nothing;
            cx.notify();
            return;
        };
        self.loaded = Loaded::Loading;
        let chosen = self.chosen.clone();
        cx.spawn_in(window, async move |this, cx| {
            let read = cx.background_spawn(async move { cucicode_orchestration::ticket_graph(&project, chosen.as_deref()).map_err(|error| error.to_string()) }).await;
            this.update_in(cx, |view, _, cx| {
                view.loaded = match read {
                    Ok(graph) => Loaded::Graph(graph),
                    Err(error) => Loaded::Failed(error),
                };
                view.fit_pending = true;
                view.fit();
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn fit(&mut self) {
        let (Loaded::Graph(graph), Some(viewport)) = (&self.loaded, self.viewport) else {
            return;
        };
        self.camera = Camera::fitting(canvas_size(graph), (f32::from(viewport.size.width), f32::from(viewport.size.height)));
        self.fit_pending = false;
    }

    fn viewport_point(&self, position: Point<Pixels>) -> (f32, f32) {
        let origin = self.viewport.map_or_else(Point::default, |viewport| viewport.origin);
        (f32::from(position.x - origin.x), f32::from(position.y - origin.y))
    }

    fn zoom_by(&mut self, factor: f32, cx: &mut Context<Self>) {
        let center = self.viewport.map_or((0.0, 0.0), |viewport| (f32::from(viewport.size.width) / 2.0, f32::from(viewport.size.height) / 2.0));
        self.camera = self.camera.zoomed(factor, center);
        cx.notify();
    }

    fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(px(WHEEL_LINE));
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        let touchpad = matches!(event.delta, ScrollDelta::Pixels(_));
        if touchpad && !event.modifiers.control {
            self.camera = self.camera.panned(dx, dy);
        } else if dy.abs() > f32::EPSILON {
            self.camera = self.camera.zoomed(ZOOM_STEP.powf(dy / WHEEL_NOTCH), self.viewport_point(event.position));
        } else {
            return;
        }
        cx.notify();
    }

    fn pinch(&mut self, event: &PinchEvent, cx: &mut Context<Self>) {
        self.camera = self.camera.zoomed(1.0 + event.delta, self.viewport_point(event.position));
        cx.notify();
    }

    fn start_drag(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        self.drag = Some(event.position);
        cx.notify();
    }

    fn drag_to(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(last) = self.drag else {
            return;
        };
        if event.pressed_button.is_none() {
            self.drag = None;
        } else {
            self.camera = self.camera.panned(f32::from(event.position.x - last.x), f32::from(event.position.y - last.y));
            self.drag = Some(event.position);
        }
        cx.notify();
    }

    fn end_drag(&mut self, cx: &mut Context<Self>) {
        self.drag = None;
        cx.notify();
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let subtitle = match &self.loaded {
            Loaded::Graph(graph) => format!("{} · {}", graph.tracker, graph.project.as_ref().map_or(self.project_name.as_str(), |project| project.name.as_str())),
            _ => self.project_name.clone(),
        };
        let projects = match &self.loaded {
            Loaded::Graph(graph) if graph.projects.len() > 1 => graph
                .projects
                .iter()
                .enumerate()
                .map(|(index, project)| {
                    let selected = graph.project.as_ref().is_some_and(|current| current.id == project.id);
                    let id = project.id.clone();
                    Button::new(("graph-project", index))
                        .small()
                        .label(project.name.clone())
                        .selected(selected)
                        .on_click(cx.listener(move |view, _, window, cx| view.choose(id.clone(), window, cx)))
                        .into_any_element()
                })
                .collect(),
            _ => Vec::new(),
        };
        let has_graph = matches!(&self.loaded, Loaded::Graph(graph) if !graph.nodes.is_empty());
        let zoom = format!("{:.0}%", self.camera.scale * PERCENT);
        let theme = cx.theme();
        let legend: Vec<_> = TONES
            .iter()
            .map(|(kind, name, meaning)| {
                h_flex()
                    .gap_1()
                    .items_center()
                    .child(div().size(px(SWATCH)).rounded_sm().bg(tone_color(*kind, theme)))
                    .child(div().font_semibold().child(*name))
                    .child(div().text_color(muted).child(*meaning))
            })
            .collect();
        v_flex()
            .gap_2()
            .px(px(if self.embedded { EMBEDDED_PADDING } else { SCREEN_PADDING }))
            .pt(px(if self.embedded { EMBEDDED_PADDING } else { SCREEN_PADDING }))
            .pb_2()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .when(!self.embedded, |row| row.child(div().text_xl().font_semibold().child(SCREEN_TITLE)).child(div().text_sm().text_color(muted).child(subtitle)))
                    .child(div().flex_1())
                    .child(Button::new("graph-pan").small().label(PAN_LABEL).tooltip(PAN_TOOLTIP).selected(self.panning).disabled(!has_graph).on_click(cx.listener(|view, _, _, cx| {
                        view.panning = !view.panning;
                        cx.notify();
                    })))
                    .child(Button::new("graph-zoom-out").small().label("−").disabled(!has_graph).on_click(cx.listener(|view, _, _, cx| view.zoom_by(1.0 / ZOOM_STEP, cx))))
                    .child(div().w(px(ZOOM_LABEL_WIDTH)).text_center().text_sm().text_color(muted).child(zoom))
                    .child(Button::new("graph-zoom-in").small().label("+").disabled(!has_graph).on_click(cx.listener(|view, _, _, cx| view.zoom_by(ZOOM_STEP, cx))))
                    .child(Button::new("graph-fit").small().label(FIT_LABEL).disabled(!has_graph).on_click(cx.listener(|view, _, _, cx| {
                        view.fit();
                        cx.notify();
                    })))
                    .when(!self.embedded, |row| {
                        row.child(
                            Button::new("graph-refresh")
                                .small()
                                .label(REFRESH_LABEL)
                                .disabled(self.project.is_none() || matches!(self.loaded, Loaded::Loading))
                                .on_click(cx.listener(|view, _, window, cx| view.reload(window, cx))),
                        )
                    }),
            )
            .child(h_flex().gap_2().flex_wrap().children(projects))
            .when(!self.embedded, |header| header.child(h_flex().gap_4().flex_wrap().text_xs().children(legend)))
    }
}

fn tone_color(kind: Tone, theme: &Theme) -> Hsla {
    match kind {
        Tone::Blocked => theme.danger,
        Tone::Ready => theme.success,
        Tone::Done => theme.info,
        Tone::Related => theme.warning,
        Tone::Settled => theme.muted_foreground,
    }
}

fn edge_color(kind: RelationKind, theme: &Theme) -> Hsla {
    match kind {
        RelationKind::Blocks => theme.danger.opacity(0.75),
        RelationKind::Subtask => theme.foreground.opacity(0.6),
        RelationKind::Related => theme.warning.opacity(0.7),
    }
}

fn edge_labels(graph: &TicketGraph, camera: Camera, theme: &Theme) -> Vec<gpui_kit::AnyElement> {
    if camera.scale < LABEL_MIN_SCALE {
        return Vec::new();
    }
    let scale = camera.scale;
    graph
        .edges
        .iter()
        .filter_map(|edge| {
            let (from, to) = edge_ends(graph, edge)?;
            let (x, y) = midpoint(camera.to_screen(from), camera.to_screen(to));
            Some(
                div()
                    .absolute()
                    .left(px(x - LABEL_WIDTH * scale / 2.0))
                    .top(px(y - LABEL_HEIGHT * scale / 2.0))
                    .w(px(LABEL_WIDTH * scale))
                    .h(px(LABEL_HEIGHT * scale))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_sm()
                    .bg(theme.background)
                    .text_size(px(LABEL_FONT * scale))
                    .text_color(edge_color(edge.kind, theme).opacity(1.0))
                    .child(edge_label(edge.kind))
                    .into_any_element(),
            )
        })
        .collect()
}

fn node_box(index: usize, node: &TicketNode, kind: Tone, camera: Camera, clickable: bool, theme: &Theme) -> impl IntoElement {
    let (x, y) = camera.to_screen(node_origin(node));
    let scale = camera.scale;
    let tone = tone_color(kind, theme);
    let url = node.url.clone().filter(|_| clickable);
    let title: String = node.title.lines().next().unwrap_or_default().to_owned();
    div()
        .id(("ticket", index))
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(NODE_WIDTH * scale))
        .h(px(NODE_HEIGHT * scale))
        .p(px(BOX_PADDING * scale))
        .pl(px((BOX_PADDING + STAGE_STRIPE) * scale))
        .rounded_md()
        .bg(theme.secondary)
        .border(px(TONE_BORDER))
        .border_color(tone.opacity(0.8))
        .when(node.draft, |card| card.border_dashed())
        .overflow_hidden()
        .child(div().absolute().left_0().top_0().bottom_0().w(px(STAGE_STRIPE * scale)).bg(tone))
        .when_some(url, |card, url| card.cursor_pointer().on_click(move |_, _, cx| cx.open_url(&url)))
        .child(h_flex().gap_2().text_size(px(ID_FONT * scale)).child(div().font_semibold().child(node.id.clone())).child(div().text_color(theme.muted_foreground).child(node.state.clone())))
        .child(div().text_size(px(TITLE_FONT * scale)).line_clamp(TITLE_LINES).child(title))
}

fn arrows(graph: &TicketGraph, camera: Camera, theme: &Theme) -> impl IntoElement {
    let lines: Vec<_> =
        graph.edges.iter().filter_map(|edge| edge_ends(graph, edge).map(|(from, to)| ((camera.to_screen(from), camera.to_screen(to)), edge.kind, edge_color(edge.kind, theme)))).collect();
    let scale = camera.scale;
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let origin = bounds.origin;
            for (((from_x, from_y), (to_x, to_y)), kind, color) in &lines {
                let start = origin + point(px(*from_x), px(*from_y));
                let end = origin + point(px(*to_x), px(*to_y));
                let pull = ((to_x - from_x).abs().max((to_y - from_y).abs())) * CURVE_PULL;
                let (control_a, control_b) = if (to_x - from_x).abs() > f32::EPSILON {
                    let direction = if to_x >= from_x { 1.0 } else { -1.0 };
                    (start + point(px(pull * direction), px(0.0)), end - point(px(pull * direction), px(0.0)))
                } else {
                    let direction = if to_y >= from_y { 1.0 } else { -1.0 };
                    (start + point(px(0.0), px(pull * direction)), end - point(px(0.0), px(pull * direction)))
                };
                let mut line = PathBuilder::stroke(px(EDGE_WIDTH));
                if *kind == RelationKind::Related {
                    line = line.dash_array(&[px(DASH * scale), px(DASH * scale)]);
                }
                line.move_to(start);
                line.cubic_bezier_to(end, control_a, control_b);
                if let Ok(path) = line.build() {
                    window.paint_path(path, *color);
                }
                if *kind != RelationKind::Related {
                    let (dx, dy) = (f32::from(end.x - control_b.x), f32::from(end.y - control_b.y));
                    let length = (dx * dx + dy * dy).sqrt().max(f32::EPSILON);
                    let (ux, uy) = (dx / length, dy / length);
                    let size = ARROW_SIZE * scale.max(0.5);
                    let back = end - point(px(ux * size), px(uy * size));
                    let side = point(px(-uy * size / 2.0), px(ux * size / 2.0));
                    let mut head = PathBuilder::fill();
                    head.move_to(end);
                    head.line_to(back + side);
                    head.line_to(back - side);
                    head.close();
                    if let Ok(path) = head.build() {
                        window.paint_path(path, *color);
                    }
                }
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

impl Render for TicketGraphView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header = self.header(cx);
        let entity = cx.entity();
        let measure = canvas(
            move |bounds, _, cx| {
                entity.update(cx, |view, cx| {
                    if view.viewport != Some(bounds) {
                        view.viewport = Some(bounds);
                        if view.fit_pending {
                            view.fit();
                            cx.notify();
                        }
                    }
                });
            },
            |_, (), _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let theme = cx.theme();
        let (muted, bad) = (theme.muted_foreground, theme.danger);
        let (camera, clickable) = (self.camera, !self.panning);
        let content = match &self.loaded {
            Loaded::Nothing => div().p_6().text_color(muted).child(NO_PROJECT_TEXT).into_any_element(),
            Loaded::Loading => div().p_6().text_color(muted).child(LOADING_TEXT).into_any_element(),
            Loaded::Failed(error) => div().p_6().text_color(bad).child(error.clone()).into_any_element(),
            Loaded::Graph(graph) if graph.nodes.is_empty() => div().p_6().text_color(muted).child(EMPTY_TEXT).into_any_element(),
            Loaded::Graph(graph) => {
                let boxes: Vec<_> = graph.nodes.iter().enumerate().map(|(index, node)| node_box(index, node, tone(graph, node), camera, clickable, theme).into_any_element()).collect();
                div().absolute().top_0().left_0().size_full().child(arrows(graph, camera, theme)).children(edge_labels(graph, camera, theme)).children(boxes).into_any_element()
            }
        };
        let grabbing = self.drag.is_some();
        let body = div()
            .id("ticket-graph-viewport")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .border_t_1()
            .border_color(theme.border)
            .when(self.panning || grabbing, |body| body.cursor(if grabbing { CursorStyle::ClosedHand } else { CursorStyle::OpenHand }))
            .on_scroll(cx.listener(|view, event: &ScrollEvent, _, cx| view.wheel(event, cx)))
            .on_pinch(cx.listener(|view, event: &PinchEvent, _, cx| view.pinch(event, cx)))
            .on_mouse_down(MouseButton::Middle, cx.listener(|view, event: &MouseDownEvent, _, cx| view.start_drag(event, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, event: &MouseDownEvent, _, cx| {
                    if view.panning {
                        view.start_drag(event, cx);
                    }
                }),
            )
            .on_mouse_move(cx.listener(|view, event: &MouseMoveEvent, _, cx| view.drag_to(event, cx)))
            .on_mouse_up(MouseButton::Middle, cx.listener(|view, _, _, cx| view.end_drag(cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|view, _, _, cx| view.end_drag(cx)))
            .child(measure)
            .child(content);
        v_flex().id("ticket-graph").size_full().bg(theme.background).child(header).child(body)
    }
}
