//! The Ticket graph screen: the selected project's tickets from its tracker (Kaneo or GitHub Issues) as boxes in layers,
//! with labelled arrows for what blocks what, which ticket contains which, and related tickets. A ticket is red when
//! something unfinished blocks it, green when it can start now, blue when it is done and yellow when it is only related
//! to others; each box shows the ticket's state and who it is assigned to. Pointing at a box highlights its links and
//! the tickets at their other ends, labelled from its side, and dims the rest; clicking it opens the ticket in the browser.
//! Every ticket is read, finished ones included; Filter picks the states and labels shown (unfinished states until the
//! user picks others, remembered per tracker project while the app runs), and each box lists its labels as chips. A mouse wheel zooms around the pointer and a touchpad
//! scrolls the graph in both directions (pinch or Ctrl zooms); dragging with the wheel held, or with the left button
//! while Pan is on, moves it too. The Find box beside Filter searches the tickets shown by id, assignee or title,
//! centres the first match and highlights it as if pointed at; Enter and Shift+Enter step through the matches.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use cucicode_core::tracker::{filtered, labels, search, states, unfinished_states, RelationKind, TicketFilter, TicketGraph, TicketNode};
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Disableable, Selectable, Sizable, StyledExt, Theme};
use gpui_kit::{
    canvas, div, point, prelude::*, px, Bounds, Context, CursorStyle, Entity, Hsla, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, PathBuilder, PinchEvent, Pixels, Point, Render,
    ScrollDelta, ScrollEvent, Subscription, WeakEntity, Window,
};

use crate::ticket_graph::{
    canvas_size, card_height, curve_controls, edge_label, edge_label_from, edge_routes, neighbourhood, node_origin, tone, Camera, EdgeRoute, Tone, CHIP_GAP, CHIP_ROW, NODE_WIDTH, ZOOM_STEP,
};

const SCREEN_TITLE: &str = "Ticket graph";
const NO_PROJECT_TEXT: &str = "Select a project to see how its tickets link.";
const LOADING_TEXT: &str = "Reading the tickets…";
const EMPTY_TEXT: &str = "The project has no tickets.";
const NOTHING_MATCHES_TEXT: &str = "No ticket matches the filter.";
const FILTER_LABEL: &str = "Filter";
const SEARCH_PLACEHOLDER: &str = "Find a ticket";
const NO_TICKET_TEXT: &str = "No ticket";
const SEARCH_WIDTH: f32 = 180.0;
const STATES_HEADING: &str = "States";
const LABELS_HEADING: &str = "Labels";
const FILTER_MENU_WIDTH: f32 = 260.0;
const FILTER_MENU_HEIGHT: f32 = 420.0;
const OFFSCREEN_MARGIN: f32 = 40.0;
const CHIP_FONT: f32 = 10.0;
const CHIP_PADDING_X: f32 = 5.0;
const CHIP_LIGHTEN: f32 = 0.035;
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
const DIMMED: f32 = 0.2;
const FOCUS_EDGE_WIDTH: f32 = 2.4;
const TONE_BORDER: f32 = 1.5;
const SELECTED_BORDER: f32 = 3.0;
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
    hovered: Option<String>,
    shown: Option<TicketGraph>,
    filters: HashMap<String, TicketFilter>,
    tones: Vec<Tone>,
    routes: Vec<Option<EdgeRoute>>,
    card: f32,
    search_input: Option<Entity<InputState>>,
    search_subscription: Option<Subscription>,
    search_text: String,
    matches: Vec<String>,
    match_index: usize,
    searched: Option<String>,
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
            hovered: None,
            shown: None,
            filters: HashMap::new(),
            tones: Vec::new(),
            routes: Vec::new(),
            card: 0.0,
            search_input: None,
            search_subscription: None,
            search_text: String::new(),
            matches: Vec::new(),
            match_index: 0,
            searched: None,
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
        self.refresh_shown();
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
                view.refresh_shown();
                view.fit_pending = true;
                view.fit();
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn filter_of(&self, graph: &TicketGraph) -> TicketFilter {
        self.filters.get(&graph_key(graph)).cloned().unwrap_or_else(|| TicketFilter { states: unfinished_states(graph), labels: Vec::new() })
    }

    fn refresh_shown(&mut self) {
        self.shown = match &self.loaded {
            Loaded::Graph(graph) if self.embedded => Some(graph.clone()),
            Loaded::Graph(graph) => Some(filtered(graph, &self.filter_of(graph))),
            _ => None,
        };
        (self.tones, self.routes, self.card) = match &self.shown {
            Some(graph) => (graph.nodes.iter().map(|node| tone(graph, node)).collect(), edge_routes(graph), card_height(graph)),
            None => (Vec::new(), Vec::new(), 0.0),
        };
        self.matches = self.shown.as_ref().map(|graph| search(graph, &self.search_text)).unwrap_or_default();
        if !self.searched.as_ref().is_some_and(|id| self.matches.contains(id)) {
            self.searched = None;
            self.match_index = 0;
        }
    }

    fn ensure_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.embedded || self.search_input.is_some() {
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(SEARCH_PLACEHOLDER).clean_on_escape());
        self.search_subscription = Some(cx.subscribe_in(&input, window, |view: &mut Self, input, event: &InputEvent, _, cx| match event {
            InputEvent::Change => {
                let text = input.read(cx).value().to_string();
                view.find(text, cx);
            }
            InputEvent::PressEnter { shift, .. } => view.step_match(if *shift { -1 } else { 1 }, cx),
            _ => {}
        }));
        self.search_input = Some(input);
    }

    fn find(&mut self, text: String, cx: &mut Context<Self>) {
        self.matches = self.shown.as_ref().map(|graph| search(graph, &text)).unwrap_or_default();
        self.search_text = text;
        self.match_index = 0;
        self.go_to_match(cx);
    }

    fn step_match(&mut self, step: isize, cx: &mut Context<Self>) {
        if self.matches.is_empty() {
            return;
        }
        let count = self.matches.len() as isize;
        self.match_index = (self.match_index as isize + step).rem_euclid(count) as usize;
        self.go_to_match(cx);
    }

    fn go_to_match(&mut self, cx: &mut Context<Self>) {
        self.searched = self.matches.get(self.match_index).cloned();
        if let (Some(id), Some(graph), Some(viewport)) = (&self.searched, &self.shown, self.viewport) {
            if let Some(node) = graph.nodes.iter().find(|node| node.id == *id) {
                let height = card_height(graph);
                let (x, y) = node_origin(node, height);
                self.camera = self.camera.centred_on((x + NODE_WIDTH / 2.0, y + height / 2.0), (f32::from(viewport.size.width), f32::from(viewport.size.height)));
            }
        }
        cx.notify();
    }

    fn search_status(&self) -> Option<String> {
        if self.search_text.trim().is_empty() {
            None
        } else if self.matches.is_empty() {
            Some(NO_TICKET_TEXT.to_owned())
        } else {
            Some(format!("{} of {}", self.match_index + 1, self.matches.len()))
        }
    }

    fn toggle_filter(&mut self, value: String, is_label: bool, cx: &mut Context<Self>) {
        let Loaded::Graph(graph) = &self.loaded else {
            return;
        };
        let mut filter = self.filter_of(graph);
        let chosen = if is_label { &mut filter.labels } else { &mut filter.states };
        if let Some(index) = chosen.iter().position(|item| *item == value) {
            chosen.remove(index);
        } else {
            chosen.push(value);
        }
        self.filters.insert(graph_key(graph), filter);
        self.refresh_shown();
        cx.notify();
    }

    fn fit(&mut self) {
        let (Some(graph), Some(viewport)) = (&self.shown, self.viewport) else {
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

    fn hover(&mut self, id: &str, hovered: bool, cx: &mut Context<Self>) {
        if self.drag.is_some() {
            return;
        }
        if hovered {
            if self.searched.as_deref().is_some_and(|searched| searched != id) {
                self.searched = None;
            }
            self.hovered = Some(id.to_owned());
        } else if self.hovered.as_deref() == Some(id) {
            self.hovered = None;
        } else {
            return;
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
                    .when(!self.embedded, |row| {
                        let graph_view = cx.entity();
                        row.child(Popover::new("graph-filter").trigger(Button::new("graph-filter-button").small().label(FILTER_LABEL).disabled(!has_graph)).content(move |_, _, cx| {
                            let view = graph_view.read(cx);
                            let groups = match &view.loaded {
                                Loaded::Graph(graph) => {
                                    let filter = view.filter_of(graph);
                                    vec![(STATES_HEADING, states(graph), filter.states, false), (LABELS_HEADING, labels(graph), filter.labels, true)]
                                }
                                _ => Vec::new(),
                            };
                            let muted = cx.theme().muted_foreground;
                            v_flex().id("graph-filter-menu").w(px(FILTER_MENU_WIDTH)).max_h(px(FILTER_MENU_HEIGHT)).overflow_y_scroll().gap_3().children(
                                groups.into_iter().filter(|(_, values, _, _)| !values.is_empty()).map(|(heading, values, chosen, is_label)| {
                                    let boxes = values.into_iter().enumerate().map(|(index, value)| {
                                        let (graph_view, toggled) = (graph_view.clone(), value.clone());
                                        Checkbox::new((if is_label { "graph-filter-label" } else { "graph-filter-state" }, index)).label(value.clone()).checked(chosen.contains(&value)).on_click(
                                            move |_: &bool, _, cx| {
                                                graph_view.update(cx, |view, cx| view.toggle_filter(toggled.clone(), is_label, cx));
                                            },
                                        )
                                    });
                                    v_flex().gap_1().child(div().text_xs().text_color(muted).child(heading)).children(boxes)
                                }),
                            )
                        }))
                    })
                    .when_some(self.search_input.clone().filter(|_| !self.embedded), |row, input| {
                        row.child(div().w(px(SEARCH_WIDTH)).child(Input::new(&input).small().disabled(!has_graph)))
                            .when_some(self.search_status(), |row, status| row.child(div().text_xs().text_color(muted).child(status)))
                    })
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

fn graph_key(graph: &TicketGraph) -> String {
    format!("{}|{}", graph.tracker, graph.project.as_ref().map_or("", |project| project.id.as_str()))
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

/// What the pointer is on: the ticket it points at and the tickets linked to it.
struct Focus<'a> {
    id: &'a str,
    near: HashSet<String>,
}

impl Focus<'_> {
    fn touches(&self, from: &str, to: &str) -> bool {
        from == self.id || to == self.id
    }

    fn keeps(&self, id: &str) -> bool {
        self.near.contains(id)
    }
}

fn edge_labels(graph: &TicketGraph, routes: &[Option<EdgeRoute>], focus: Option<&Focus>, camera: Camera, view: (f32, f32), theme: &Theme) -> Vec<gpui_kit::AnyElement> {
    if camera.scale < LABEL_MIN_SCALE {
        return Vec::new();
    }
    let scale = camera.scale;
    graph
        .edges
        .iter()
        .zip(routes)
        .filter_map(|(edge, route)| {
            let (x, y) = camera.to_screen(route.as_ref()?.label);
            if !crosses_view(&[(x, y)], view) {
                return None;
            }
            let (text, opacity) = match focus {
                Some(focus) if focus.touches(&edge.from, &edge.to) => (edge_label_from(edge.kind, edge.from == focus.id), 1.0),
                Some(_) => (edge_label(edge.kind), DIMMED),
                None => (edge_label(edge.kind), 1.0),
            };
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
                    .bg(theme.background.opacity(opacity))
                    .text_size(px(LABEL_FONT * scale))
                    .text_color(edge_color(edge.kind, theme).opacity(opacity))
                    .child(text)
                    .into_any_element(),
            )
        })
        .collect()
}

fn crosses_view(points: &[(f32, f32)], (width, height): (f32, f32)) -> bool {
    let left = points.iter().map(|point| point.0).fold(f32::MAX, f32::min);
    let right = points.iter().map(|point| point.0).fold(f32::MIN, f32::max);
    let top = points.iter().map(|point| point.1).fold(f32::MAX, f32::min);
    let bottom = points.iter().map(|point| point.1).fold(f32::MIN, f32::max);
    right >= -OFFSCREEN_MARGIN && bottom >= -OFFSCREEN_MARGIN && left <= width + OFFSCREEN_MARGIN && top <= height + OFFSCREEN_MARGIN
}

struct BoxLook {
    kind: Tone,
    clickable: bool,
    dimmed: bool,
    selected: bool,
    height: f32,
}

fn node_box(index: usize, node: &TicketNode, look: BoxLook, camera: Camera, view: WeakEntity<TicketGraphView>, theme: &Theme) -> impl IntoElement {
    let (x, y) = camera.to_screen(node_origin(node, look.height));
    let scale = camera.scale;
    let tone = tone_color(look.kind, theme);
    let url = node.url.clone().filter(|_| look.clickable);
    let title: String = node.title.lines().next().unwrap_or_default().to_owned();
    let id = node.id.clone();
    div()
        .id(("ticket", index))
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(NODE_WIDTH * scale))
        .h(px(look.height * scale))
        .p(px(BOX_PADDING * scale))
        .pl(px((BOX_PADDING + STAGE_STRIPE) * scale))
        .rounded_md()
        .bg(theme.secondary)
        .border(px(if look.selected { SELECTED_BORDER } else { TONE_BORDER }))
        .border_color(if look.selected { theme.ring } else { tone.opacity(0.8) })
        .when(node.draft, |card| card.border_dashed())
        .when(look.dimmed, |card| card.opacity(DIMMED))
        .overflow_hidden()
        .on_hover(move |hovered, _, cx| {
            view.update(cx, |view, cx| view.hover(&id, *hovered, cx)).ok();
        })
        .child(div().absolute().left_0().top_0().bottom_0().w(px(STAGE_STRIPE * scale)).bg(tone))
        .when_some(url, |card, url| card.cursor_pointer().on_click(move |_, _, cx| cx.open_url(&url)))
        .child(
            h_flex()
                .gap_2()
                .text_size(px(ID_FONT * scale))
                .child(div().flex_none().font_semibold().child(node.id.clone()))
                .child(div().min_w_0().truncate().text_color(theme.muted_foreground).child(node.status_line())),
        )
        .child(div().text_size(px(TITLE_FONT * scale)).line_clamp(TITLE_LINES).child(title))
        .when(!node.labels.is_empty(), |card| {
            card.child(h_flex().flex_wrap().gap(px(CHIP_GAP * scale)).children(node.labels.iter().map(|label| {
                div()
                    .h(px((CHIP_ROW - CHIP_GAP) * scale))
                    .px(px(CHIP_PADDING_X * scale))
                    .flex()
                    .items_center()
                    .rounded_sm()
                    .bg(gpui_kit::Hsla { l: (theme.muted.l + CHIP_LIGHTEN).min(1.0), ..theme.muted })
                    .text_size(px(CHIP_FONT * scale))
                    .text_color(theme.muted_foreground)
                    .truncate()
                    .child(label.clone())
            })))
        })
}

fn arrows(graph: &TicketGraph, routes: &[Option<EdgeRoute>], focus: Option<&Focus>, camera: Camera, view: (f32, f32), theme: &Theme) -> impl IntoElement {
    let lines: Vec<_> = graph
        .edges
        .iter()
        .zip(routes)
        .filter_map(|(edge, route)| {
            let points: Vec<(f32, f32)> = route.as_ref()?.points().into_iter().map(|point| camera.to_screen(point)).collect();
            if !crosses_view(&points, view) {
                return None;
            }
            let (color, width) = match focus {
                Some(focus) if focus.touches(&edge.from, &edge.to) => (edge_color(edge.kind, theme).opacity(1.0), FOCUS_EDGE_WIDTH),
                Some(_) => (edge_color(edge.kind, theme).opacity(DIMMED), EDGE_WIDTH),
                None => (edge_color(edge.kind, theme), EDGE_WIDTH),
            };
            Some((points, edge.kind, color, width))
        })
        .collect();
    let scale = camera.scale;
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let origin = bounds.origin;
            let at = |(x, y): (f32, f32)| origin + point(px(x), px(y));
            for (points, kind, color, width) in &lines {
                let (Some(first), Some(last)) = (points.first(), points.last()) else {
                    continue;
                };
                let mut line = PathBuilder::stroke(px(*width));
                if *kind == RelationKind::Related {
                    line = line.dash_array(&[px(DASH * scale), px(DASH * scale)]);
                }
                line.move_to(at(*first));
                let mut arrival = *first;
                for pair in points.windows(2) {
                    let (control_a, control_b) = curve_controls(pair[0], pair[1]);
                    line.cubic_bezier_to(at(pair[1]), at(control_a), at(control_b));
                    arrival = control_b;
                }
                if let Ok(path) = line.build() {
                    window.paint_path(path, *color);
                }
                if *kind != RelationKind::Related {
                    let (dx, dy) = (last.0 - arrival.0, last.1 - arrival.1);
                    let length = (dx * dx + dy * dy).sqrt().max(f32::EPSILON);
                    let (ux, uy) = (dx / length, dy / length);
                    let size = ARROW_SIZE * scale.max(0.5);
                    let end = at(*last);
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_search(window, cx);
        let header = self.header(cx);
        let entity = cx.entity();
        let view = cx.entity().downgrade();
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
            Loaded::Graph(full) if full.nodes.is_empty() => div().p_6().text_color(muted).child(EMPTY_TEXT).into_any_element(),
            Loaded::Graph(_) => match &self.shown {
                Some(graph) if !graph.nodes.is_empty() => {
                    let (height, routes) = (self.card, &self.routes);
                    let (view_width, view_height) = self.viewport.map_or((f32::MAX, f32::MAX), |viewport| (f32::from(viewport.size.width), f32::from(viewport.size.height)));
                    let on_screen = |(x, y): (f32, f32), width: f32, tall: f32| {
                        x + width >= -OFFSCREEN_MARGIN && y + tall >= -OFFSCREEN_MARGIN && x <= view_width + OFFSCREEN_MARGIN && y <= view_height + OFFSCREEN_MARGIN
                    };
                    let focus = self.hovered.as_deref().or(self.searched.as_deref()).filter(|id| graph.nodes.iter().any(|node| node.id == *id)).map(|id| Focus { id, near: neighbourhood(graph, id) });
                    let boxes: Vec<_> = graph
                        .nodes
                        .iter()
                        .enumerate()
                        .filter(|(_, node)| on_screen(camera.to_screen(node_origin(node, height)), NODE_WIDTH * camera.scale, height * camera.scale))
                        .map(|(index, node)| {
                            let look = BoxLook {
                                kind: self.tones.get(index).copied().unwrap_or(Tone::Settled),
                                clickable,
                                dimmed: focus.as_ref().is_some_and(|focus| !focus.keeps(&node.id)),
                                selected: self.searched.as_ref() == Some(&node.id),
                                height,
                            };
                            node_box(index, node, look, camera, view.clone(), theme).into_any_element()
                        })
                        .collect();
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .child(arrows(graph, routes, focus.as_ref(), camera, (view_width, view_height), theme))
                        .children(edge_labels(graph, routes, focus.as_ref(), camera, (view_width, view_height), theme))
                        .children(boxes)
                        .into_any_element()
                }
                _ => div().p_6().text_color(muted).child(NOTHING_MATCHES_TEXT).into_any_element(),
            },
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
