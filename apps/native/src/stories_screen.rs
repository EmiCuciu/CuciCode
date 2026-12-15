//! The Write Stories screen: one document of stories on the left, their preview or graph on the right, and a chat
//! below whose agent reads and replaces the document through the app. Nothing is saved to disk; publishing writes
//! the stories to the project's tracker.

use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use cucicode_core::tracker::draft::{parse, preview, Draft, DraftStory};
use cucicode_core::tracker::publish::PublishOutcome;
use cucicode_core::tracker::saved_drafts;
use cucicode_core::tracker::TicketGraph;
use cucicode_orchestration::story_tools::StoryDrafts;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Editor, EditorState, Input, InputEvent, InputState, Position};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::resizable::{h_resizable, resizable_panel, v_resizable};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Disableable, Icon, IconName, Selectable, Sizable, StyledExt, WindowExt};
use gpui_kit::{div, prelude::*, px, AnyElement, Context, Entity, IntoElement, Render, SharedString, Task, Window};
use serde_json::json;

use crate::bridge::Bridge;
use crate::chat::ChatView;
use crate::stories::{
    appended, chat_id, insert_suggestion, is_story_session, join_sections, new_section, picker_query, requested_ids, section_of_line, section_starts, section_title, split_sections, story_at_line,
    suggestions, ticket_matches, typed_reference, Suggestion, SUGGESTION_LIMIT,
};
use crate::ticket_graph_screen::TicketGraphView;

const SCREEN_TITLE: &str = "Write Stories";
const EDITOR_PLACEHOLDER: &str = "## S1 [FE] A title\nlabels: Frontend, Release 1\nblocked by: NEX-12\n\nWhy, Scope, Notes and Acceptance criteria…";
const LOAD_PLACEHOLDER: &str = "NEX-12, NEX-13";
const LOAD_LABEL: &str = "Load tickets";
const PUBLISH_LABEL: &str = "Publish";
const PREVIEW_LABEL: &str = "Preview";
const GRAPH_LABEL: &str = "Graph";
const NOTHING_PUBLISHED: &str = "Nothing to publish: every story and link is already in the tracker.";
const NO_PROJECT: &str = "Choose a project in the sidebar to write its stories.";
const EMPTY_PREVIEW: &str = "Stories appear here as you write them.";
const CHAT_HEIGHT: f32 = 300.0;
const CHAT_MIN_HEIGHT: f32 = 120.0;
const PANEL_MIN_WIDTH: f32 = 240.0;
const TAB_MAX_WIDTH: f32 = 260.0;
const TAB_DOT_SIZE: f32 = 6.0;
const NEW_STORY_TOOLTIP: &str = "New story";
const PROBLEMS_HEIGHT: f32 = 120.0;
const SCREEN_PADDING: f32 = 16.0;
const DEFAULT_OUTPUT_STYLE: &str = "default";
const CAVEMAN_MODE_KEY: &str = "CAVEMAN_DEFAULT_MODE";
const CAVEMAN_OFF: &str = "off";
const SAVE_DELAY: Duration = Duration::from_millis(500);
const SESSION_LIMIT: usize = 50;
const BROWSE_LABEL: &str = "Browse";
const NO_MATCHES: &str = "No tickets match.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Preview,
    Graph,
}

/// The Write Stories screen of the selected project.
pub struct StoriesView {
    bridge: Rc<Bridge>,
    drafts: Arc<StoryDrafts>,
    project: Option<PathBuf>,
    project_id: String,
    project_name: String,
    editor: Entity<EditorState>,
    load_input: Entity<InputState>,
    graph: Entity<TicketGraphView>,
    chat: Option<Entity<ChatView>>,
    base: Option<TicketGraph>,
    chosen: Option<String>,
    draft: Draft,
    sections: Vec<String>,
    active: usize,
    side: Side,
    suggestions: Vec<Suggestion>,
    busy: bool,
    applying: bool,
    drafts_file: Option<PathBuf>,
    last_saved: String,
    save_task: Option<Task<()>>,
    picker_open: bool,
}

impl StoriesView {
    /// An empty screen; the agent's replaced documents arrive through the bridge.
    pub fn new(bridge: Rc<Bridge>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| EditorState::new(window, cx).line_number(true).soft_wrap(true).placeholder(EDITOR_PLACEHOLDER));
        cx.subscribe_in(&editor, window, |view: &mut Self, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                view.edited(window, cx);
            }
        })
        .detach();
        let load_input = cx.new(|cx| InputState::new(window, cx).placeholder(LOAD_PLACEHOLDER));
        cx.subscribe_in(&load_input, window, |_: &mut Self, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        if let Some(mut events) = bridge.take_story_events() {
            cx.spawn_in(window, async move |this, cx| {
                while let Some(written) = events.recv().await {
                    let delivered = this.update_in(cx, |view, window, cx| {
                        if view.chat_id().as_deref() == Some(written.chat_id.as_str()) {
                            view.replace_document(&written.text, window, cx);
                        }
                    });
                    if delivered.is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        Self {
            drafts: bridge.stories(),
            bridge,
            project: None,
            project_id: String::new(),
            project_name: String::new(),
            editor,
            load_input,
            graph: cx.new(|_| TicketGraphView::embedded()),
            chat: None,
            base: None,
            chosen: None,
            draft: Draft::default(),
            sections: vec![String::new()],
            active: 0,
            side: Side::Preview,
            suggestions: Vec::new(),
            busy: false,
            applying: false,
            drafts_file: None,
            last_saved: String::new(),
            save_task: None,
            picker_open: false,
        }
    }

    /// The chat id of the story chat, when a project is shown.
    pub fn chat_id(&self) -> Option<String> {
        self.project.as_ref().map(|_| chat_id(&self.project_id))
    }

    /// The story chat, which takes the engine's events for [`Self::chat_id`].
    pub fn chat(&self) -> Option<Entity<ChatView>> {
        self.chat.clone()
    }

    /// Shows the stories of a project; the document and chat of the previous project are dropped.
    pub fn set_project(&mut self, project: Option<PathBuf>, project_id: String, name: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.project == project && self.project_id == project_id {
            return;
        }
        if let Some(previous) = self.chat_id() {
            self.drafts.forget(&previous);
        }
        if let Some(chat) = self.chat.take() {
            chat.update(cx, |chat, cx| chat.close(cx));
        }
        self.project = project;
        self.project_id = project_id;
        self.project_name = name;
        self.base = None;
        self.chosen = None;
        self.save_task = None;
        self.drafts_file = self.project.as_deref().and_then(|path| saved_drafts::drafts_file(path).ok());
        let restored = match self.drafts_file.as_deref().map(saved_drafts::load) {
            Some(Ok(sections)) => join_sections(&sections),
            Some(Err(error)) => {
                window.push_notification(Notification::error(error.to_string()), cx);
                String::new()
            }
            None => String::new(),
        };
        self.last_saved = restored.clone();
        self.active = 0;
        self.replace_document(&restored, window, cx);
        if let Some(path) = self.project.clone() {
            let id = chat_id(&self.project_id);
            let bridge = Rc::clone(&self.bridge);
            let extras = json!({ "storyWriter": true, "settings": { "outputStyle": DEFAULT_OUTPUT_STYLE }, "env": { CAVEMAN_MODE_KEY: CAVEMAN_OFF } });
            let name = self.project_name.clone();
            let chat = cx.new(|cx| ChatView::new(id, path.to_string_lossy().into_owned(), name, bridge, window, cx).with_open_extras(extras));
            self.resume_last_story_session(&chat, &path, window, cx);
            self.chat = Some(chat);
            self.read_base(window, cx);
        }
        cx.notify();
    }

    fn resume_last_story_session(&self, chat: &Entity<ChatView>, path: &std::path::Path, window: &mut Window, cx: &mut Context<Self>) {
        let request = self.bridge.request("sessions.list", json!({ "cwd": path, "limit": SESSION_LIMIT }));
        let chat = chat.downgrade();
        cx.spawn_in(window, async move |_, cx| {
            let sessions = request.await.map(crate::info::parse_sessions).unwrap_or_default();
            let last =
                sessions.into_iter().filter(|session| is_story_session(session.first_prompt.as_deref(), &session.title)).max_by(|left, right| left.last_modified.total_cmp(&right.last_modified));
            chat.update_in(cx, |chat, window, cx| match last {
                Some(session) => chat.resume(session.session_id, window, cx),
                None => chat.prewarm(window, cx),
            })
            .ok();
        })
        .detach();
    }

    fn save_later(&mut self, sections: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = self.drafts_file.clone() else {
            return;
        };
        self.save_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            let saved = cx.background_spawn(async move { saved_drafts::save(&file, &sections).map_err(|error| error.to_string()) }).await;
            if let Err(error) = saved {
                this.update_in(cx, |_, window, cx| window.push_notification(Notification::error(error), cx)).ok();
            }
        }));
    }

    fn read_base(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let chosen = self.chosen.clone();
        cx.spawn_in(window, async move |this, cx| {
            let read = cx.background_spawn(async move { cucicode_orchestration::ticket_graph(&project, chosen.as_deref()).map_err(|error| error.to_string()) }).await;
            this.update_in(cx, |view, window, cx| {
                match read {
                    Ok(graph) => {
                        view.chosen = graph.project.as_ref().map(|project| project.id.clone());
                        view.base = Some(graph);
                    }
                    Err(error) => window.push_notification(Notification::error(error), cx),
                }
                view.edited(window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn known_ids(&self) -> HashSet<String> {
        self.base.as_ref().map(|graph| graph.nodes.iter().map(|node| node.id.clone()).collect()).unwrap_or_default()
    }

    fn text(&self, cx: &Context<Self>) -> String {
        self.editor.read(cx).value().to_string()
    }

    fn document(&self) -> String {
        join_sections(&self.sections)
    }

    fn show_section(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.sections.get(self.active).cloned().unwrap_or_default();
        self.applying = true;
        self.editor.update(cx, |editor, cx| editor.set_value(text, window, cx));
        self.applying = false;
        self.edited(window, cx);
    }

    fn replace_document(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.sections = split_sections(text);
        if self.sections.is_empty() {
            self.sections.push(String::new());
        }
        self.active = self.active.min(self.sections.len() - 1);
        self.show_section(window, cx);
    }

    fn select_story(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index < self.sections.len() && index != self.active {
            self.active = index;
            self.show_section(window, cx);
        }
    }

    fn new_story(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let heading = new_section(&self.document());
        let column = u32::try_from(heading.chars().count()).unwrap_or(0);
        if self.sections.get(self.active).is_some_and(|section| section.trim().is_empty()) {
            self.sections[self.active] = heading;
        } else {
            self.sections.push(heading);
            self.active = self.sections.len() - 1;
        }
        self.show_section(window, cx);
        self.editor.update(cx, |editor, cx| {
            editor.set_cursor_position(Position::new(0, column), window, cx);
            editor.focus(window, cx);
        });
    }

    fn close_story(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.sections.len() {
            return;
        }
        self.sections.remove(index);
        if self.sections.is_empty() {
            self.sections.push(String::new());
        }
        if index < self.active || self.active >= self.sections.len() {
            self.active = self.active.saturating_sub(1);
        }
        self.show_section(window, cx);
    }

    fn edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let section = self.text(cx);
        if let Some(slot) = self.sections.get_mut(self.active) {
            *slot = section.clone();
        }
        let document = self.document();
        self.draft = parse(&document, &self.known_ids());
        if let Some(id) = self.chat_id() {
            self.drafts.set(&id, &document);
        }
        if document != self.last_saved {
            self.last_saved = document.clone();
            self.save_later(self.sections.clone(), window, cx);
        }
        let text = section;
        let shown = self.base.as_ref().map(|base| preview(base, &self.draft)).unwrap_or_else(|| preview(&TicketGraph::default(), &self.draft));
        self.graph.update(cx, |graph, cx| graph.show_graph(shown, cx));
        self.suggestions = if self.applying { Vec::new() } else { self.current_suggestions(&text, cx) };
        cx.notify();
    }

    fn current_suggestions(&self, text: &str, cx: &Context<Self>) -> Vec<Suggestion> {
        let caret = self.editor.read(cx).cursor_position();
        let line = caret.line as usize;
        let Some(typed) = text.lines().nth(line).and_then(|current| typed_reference(current, caret.character as usize)) else {
            return Vec::new();
        };
        let own = story_at_line(text, line);
        suggestions(&typed, own.as_deref(), &self.draft, self.base.as_ref())
    }

    fn accept(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.text(cx);
        let caret = self.editor.read(cx).cursor_position();
        let line = caret.line as usize;
        let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
        let Some(current) = lines.get_mut(line) else {
            return;
        };
        let (replaced, column) = insert_suggestion(current, caret.character as usize, &id);
        *current = replaced;
        let joined = lines.join("\n");
        self.editor.update(cx, |editor, cx| editor.set_value(joined, window, cx));
        self.edited(window, cx);
        self.editor.update(cx, |editor, cx| editor.set_cursor_position(Position::new(caret.line, column as u32), window, cx));
    }

    fn go_to_line(&mut self, line: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            editor.set_cursor_position(Position::new(line.saturating_sub(1), 0), window, cx);
            editor.focus(window, cx);
        });
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = requested_ids(&self.load_input.read(cx).value());
        self.load_ids(ids, window, cx);
    }

    fn pick(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.picker_open = false;
        self.load_ids(vec![id], window, cx);
    }

    fn load_ids(&mut self, ids: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.clone().filter(|_| !ids.is_empty()) else {
            return;
        };
        self.busy = true;
        let chosen = self.chosen.clone();
        cx.spawn_in(window, async move |this, cx| {
            let read = cx.background_spawn(async move { cucicode_orchestration::load_stories(&project, chosen.as_deref(), &ids).map_err(|error| error.to_string()) }).await;
            this.update_in(cx, |view, window, cx| {
                view.busy = false;
                match read {
                    Ok(sections) => {
                        let first_loaded = if view.document().trim().is_empty() { 0 } else { view.sections.len() };
                        let document = appended(&view.document(), &sections);
                        view.load_input.update(cx, |input, cx| input.set_value(String::new(), window, cx));
                        view.active = first_loaded;
                        view.replace_document(&document, window, cx);
                    }
                    Err(error) => window.push_notification(Notification::error(error), cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn publish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let text = self.document();
        let chosen = self.chosen.clone();
        self.busy = true;
        cx.spawn_in(window, async move |this, cx| {
            let sent = cx.background_spawn(async move { cucicode_orchestration::publish_stories(&project, chosen.as_deref(), &text).map_err(|error| error.to_string()) }).await;
            this.update_in(cx, |view, window, cx| {
                view.busy = false;
                match sent {
                    Ok(outcome) => {
                        if outcome.error.is_none() {
                            view.last_saved = join_sections(&split_sections(&outcome.document));
                            view.save_later(Vec::new(), window, cx);
                        }
                        view.replace_document(&outcome.document, window, cx);
                        window.push_notification(Notification::success(published_text(&outcome)), cx);
                        if let Some(error) = outcome.error {
                            window.push_notification(Notification::error(error), cx);
                        }
                        view.read_base(window, cx);
                    }
                    Err(error) => window.push_notification(Notification::error(error), cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn choose(&mut self, project: String, window: &mut Window, cx: &mut Context<Self>) {
        self.chosen = Some(project);
        self.read_base(window, cx);
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let blocked = self.draft.problems.iter().any(|problem| problem.blocking) || self.draft.stories.is_empty();
        let subtitle = match &self.base {
            Some(graph) => format!("{} · {}", graph.tracker, graph.project.as_ref().map_or(self.project_name.as_str(), |project| project.name.as_str())),
            None => self.project_name.clone(),
        };
        let projects: Vec<AnyElement> = match &self.base {
            Some(graph) if graph.projects.len() > 1 => graph
                .projects
                .iter()
                .enumerate()
                .map(|(index, project)| {
                    let selected = self.chosen.as_deref() == Some(project.id.as_str());
                    let id = project.id.clone();
                    Button::new(("stories-project", index))
                        .small()
                        .label(project.name.clone())
                        .selected(selected)
                        .on_click(cx.listener(move |view, _, window, cx| view.choose(id.clone(), window, cx)))
                        .into_any_element()
                })
                .collect(),
            _ => Vec::new(),
        };
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().text_xl().font_semibold().child(SCREEN_TITLE))
                    .child(div().text_sm().text_color(muted).child(subtitle))
                    .child(div().flex_1())
                    .child(div().w(px(200.0)).child(Input::new(&self.load_input).small()))
                    .child(Button::new("stories-browse").small().label(BROWSE_LABEL).selected(self.picker_open).on_click(cx.listener(|view, _, _, cx| {
                        view.picker_open = !view.picker_open;
                        cx.notify();
                    })))
                    .child(Button::new("stories-load").small().label(LOAD_LABEL).disabled(self.busy).on_click(cx.listener(|view, _, window, cx| view.load(window, cx))))
                    .child(
                        Button::new("stories-publish")
                            .small()
                            .primary()
                            .label(PUBLISH_LABEL)
                            .loading(self.busy)
                            .disabled(blocked || self.busy)
                            .on_click(cx.listener(|view, _, window, cx| view.publish(window, cx))),
                    ),
            )
            .child(h_flex().gap_2().flex_wrap().children(projects))
            .child(self.picker(cx))
    }

    fn picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let input = self.load_input.read(cx).value().to_string();
        if !self.picker_open && picker_query(&input).is_empty() {
            return div().into_any_element();
        }
        let tickets = self.base.as_ref().map(|graph| graph.nodes.as_slice()).unwrap_or_default();
        let open: HashSet<String> = self.draft.stories.iter().map(|story| story.id.clone()).collect();
        let entries: Vec<AnyElement> = ticket_matches(&input, tickets, &open, SUGGESTION_LIMIT)
            .into_iter()
            .enumerate()
            .map(|(index, ticket)| {
                let id = ticket.id.clone();
                Button::new(("stories-pick", index))
                    .xsmall()
                    .label(format!("{} — {}", ticket.id, ticket.title))
                    .disabled(self.busy)
                    .on_click(cx.listener(move |view, _, window, cx| view.pick(id.clone(), window, cx)))
                    .into_any_element()
            })
            .collect();
        if entries.is_empty() {
            return div().text_xs().text_color(cx.theme().muted_foreground).child(NO_MATCHES).into_any_element();
        }
        h_flex().gap_1().flex_wrap().children(entries).into_any_element()
    }

    fn section_of(&self, line: u32) -> (usize, u32) {
        section_of_line(&section_starts(&self.sections), line)
    }

    fn problems(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let rows: Vec<AnyElement> = self
            .draft
            .problems
            .iter()
            .filter_map(|problem| {
                let (section, local) = self.section_of(problem.line);
                (section == self.active).then_some((problem, local))
            })
            .enumerate()
            .map(|(index, (problem, local))| {
                let color = if problem.blocking { theme.danger } else { theme.warning };
                let line = local;
                div()
                    .id(("story-problem", index))
                    .cursor_pointer()
                    .text_color(color)
                    .child(format!("Line {}: {}", local, problem.message))
                    .on_click(cx.listener(move |view, _, window, cx| view.go_to_line(line, window, cx)))
                    .into_any_element()
            })
            .collect();
        div().id("story-problems").max_h(px(PROBLEMS_HEIGHT)).overflow_y_scroll().text_xs().child(v_flex().gap_1().children(rows))
    }

    fn suggestion_row(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let entries: Vec<AnyElement> = self
            .suggestions
            .iter()
            .enumerate()
            .map(|(index, suggestion)| {
                let id = suggestion.id.clone();
                Button::new(("story-suggestion", index))
                    .xsmall()
                    .label(format!("{} — {}", suggestion.id, suggestion.label))
                    .on_click(cx.listener(move |view, _, window, cx| view.accept(id.clone(), window, cx)))
                    .into_any_element()
            })
            .collect();
        h_flex().gap_1().flex_wrap().children(entries)
    }

    fn story_card(story: &DraftStory, index: usize, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let mut links: Vec<String> = Vec::new();
        if !story.blocks.is_empty() {
            links.push(format!("blocks {}", story.blocks.join(", ")));
        }
        if !story.blocked_by.is_empty() {
            links.push(format!("blocked by {}", story.blocked_by.join(", ")));
        }
        if let Some(parent) = &story.parent {
            links.push(format!("parent {parent}"));
        }
        if !story.related.is_empty() {
            links.push(format!("related {}", story.related.join(", ")));
        }
        let id: SharedString = format!("story-body-{index}").into();
        v_flex()
            .gap_1()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .when(story.new, |card| card.border_dashed())
            .child(h_flex().gap_2().child(div().font_semibold().child(story.id.clone())).child(div().child(story.title.clone())))
            .child(h_flex().gap_1().flex_wrap().children(story.labels.iter().map(|label| Tag::secondary().small().child(label.clone()))))
            .when(!links.is_empty(), |card| card.child(div().text_xs().text_color(theme.muted_foreground).child(links.join(" · "))))
            .child(TextView::markdown(id, story.body.clone()))
            .into_any_element()
    }

    fn right(&self, cx: &mut Context<Self>) -> AnyElement {
        let toggle = h_flex()
            .gap_1()
            .child(Button::new("stories-preview").small().label(PREVIEW_LABEL).selected(self.side == Side::Preview).on_click(cx.listener(|view, _, _, cx| {
                view.side = Side::Preview;
                cx.notify();
            })))
            .child(Button::new("stories-graph").small().label(GRAPH_LABEL).selected(self.side == Side::Graph).on_click(cx.listener(|view, _, _, cx| {
                view.side = Side::Graph;
                cx.notify();
            })));
        let body = match self.side {
            Side::Graph => div().flex_1().min_h_0().child(self.graph.clone()).into_any_element(),
            Side::Preview => {
                let stories: Vec<&DraftStory> = self.draft.stories.iter().filter(|story| self.section_of(story.line).0 == self.active).collect();
                if stories.is_empty() {
                    return v_flex().size_full().gap_2().child(toggle).child(div().text_sm().text_color(cx.theme().muted_foreground).child(EMPTY_PREVIEW)).into_any_element();
                }
                let cards: Vec<AnyElement> = stories.into_iter().enumerate().map(|(index, story)| Self::story_card(story, index, cx)).collect();
                div().id("stories-preview-list").flex_1().min_h_0().overflow_y_scroll().child(v_flex().gap_2().children(cards)).into_any_element()
            }
        };
        v_flex().size_full().overflow_hidden().gap_2().child(toggle).child(body).into_any_element()
    }
}

impl StoriesView {
    fn story_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (border, background, hover, danger) = (theme.border, theme.background, theme.secondary, theme.danger);
        let blocked: HashSet<usize> = self.draft.problems.iter().filter(|problem| problem.blocking).map(|problem| self.section_of(problem.line).0).collect();
        let tabs: Vec<AnyElement> = self
            .sections
            .iter()
            .enumerate()
            .map(|(index, section)| {
                let is_active = index == self.active;
                h_flex()
                    .id(("story-tab", index))
                    .gap_2()
                    .items_center()
                    .max_w(px(TAB_MAX_WIDTH))
                    .px_3()
                    .py_1()
                    .cursor_pointer()
                    .border_r_1()
                    .border_color(border)
                    .when(is_active, move |row| row.bg(background))
                    .when(!is_active, move |row| row.hover(move |style| style.bg(hover)))
                    .on_click(cx.listener(move |view, _, window, cx| view.select_story(index, window, cx)))
                    .child(div().flex_shrink_0().size(px(TAB_DOT_SIZE)).rounded_full().when(blocked.contains(&index), |dot| dot.bg(danger)))
                    .child(div().flex_1().min_w_0().truncate().text_sm().child(section_title(section)))
                    .child(Button::new(("close-story", index)).ghost().xsmall().icon(Icon::new(IconName::Close)).on_click(cx.listener(move |view, _, window, cx| view.close_story(index, window, cx))))
                    .into_any_element()
            })
            .collect();
        h_flex()
            .id("story-tabs")
            .items_center()
            .border_1()
            .border_color(border)
            .rounded_md()
            .bg(hover)
            .overflow_x_scroll()
            .children(tabs)
            .child(Button::new("new-story").ghost().small().icon(Icon::new(IconName::Plus)).tooltip(NEW_STORY_TOOLTIP).on_click(cx.listener(|view, _, window, cx| view.new_story(window, cx))))
    }
}

impl Render for StoriesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = window;
        if self.project.is_none() {
            return v_flex().size_full().p(px(SCREEN_PADDING)).child(div().text_color(cx.theme().muted_foreground).child(NO_PROJECT)).into_any_element();
        }
        let left = v_flex().size_full().pr_2().gap_2().child(div().flex_1().min_h_0().child(Editor::new(&self.editor).h_full())).child(self.suggestion_row(cx)).child(self.problems(cx));
        let split = h_resizable("stories-split")
            .child(resizable_panel().size_range(px(PANEL_MIN_WIDTH)..px(f32::MAX)).child(left))
            .child(resizable_panel().size_range(px(PANEL_MIN_WIDTH)..px(f32::MAX)).child(div().size_full().pl_2().child(self.right(cx))));
        let mut rows = v_resizable("stories-rows").child(resizable_panel().child(div().size_full().pb_2().child(split)));
        if let Some(chat) = self.chat.clone() {
            rows = rows.child(resizable_panel().size(px(CHAT_HEIGHT)).size_range(px(CHAT_MIN_HEIGHT)..px(f32::MAX)).child(div().size_full().pt_2().child(chat)));
        }
        v_flex().size_full().p(px(SCREEN_PADDING)).gap_3().child(self.header(cx)).child(self.story_tabs(cx)).child(div().flex_1().min_h_0().overflow_hidden().child(rows)).into_any_element()
    }
}

fn published_text(outcome: &PublishOutcome) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !outcome.created.is_empty() {
        let created: Vec<String> = outcome.created.iter().map(|created| format!("{} → {}", created.draft_id, created.ticket_id)).collect();
        parts.push(format!("Created {}", created.join(", ")));
    }
    if !outcome.updated.is_empty() {
        parts.push(format!("updated {}", outcome.updated.join(", ")));
    }
    if outcome.linked > 0 {
        parts.push(format!("linked {}", outcome.linked));
    }
    if parts.is_empty() {
        NOTHING_PUBLISHED.to_owned()
    } else {
        parts.join(" · ")
    }
}
