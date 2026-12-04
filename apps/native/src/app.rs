//! The root view: the projects and sessions sidebar beside the chat of the selected project, and the pump that
//! carries engine events to the chat they belong to.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use cucicode_agent::events::{SessionSummary, TimelineEvent};
use cucicode_core::projects::{self, Project};
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Icon, IconName, Selectable, Sizable, StyledExt, WindowExt};
use gpui_kit::{div, prelude::*, px, AnyElement, Context, Entity, IntoElement, PathPromptOptions, Render, Window};
use serde_json::json;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::bridge::{Bridge, ChatEvent};
use crate::chat::ChatView;
use crate::format::relative_age;
use crate::info::parse_sessions;

const SIDEBAR_WIDTH: f32 = 260.0;
const SESSION_LIMIT: u32 = 50;
const PROJECT_LIST_MAX_HEIGHT: f32 = 220.0;
const EVENT_BATCH: usize = 256;
const APP_TITLE: &str = "CuciCode";
const NO_PROJECT_HINT: &str = "Add a project to start chatting";

/// The window's content.
pub struct AppView {
    bridge: Rc<Bridge>,
    projects: Vec<Project>,
    selected: Option<String>,
    sessions: Vec<SessionSummary>,
    chats: HashMap<String, Entity<ChatView>>,
}

fn now_ms() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |elapsed| elapsed.as_secs_f64() * 1000.0)
}

impl AppView {
    /// The root view over a running engine; `events` is the engine's event stream, drained by one task for the view's lifetime.
    pub fn new(bridge: Rc<Bridge>, events: UnboundedReceiver<ChatEvent>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut events = events;
        cx.spawn_in(window, async move |this, cx| {
            while let Some(first) = events.recv().await {
                let mut batch = vec![first];
                while batch.len() < EVENT_BATCH {
                    match events.try_recv() {
                        Ok(next) => batch.push(next),
                        Err(_) => break,
                    }
                }
                if this.update_in(cx, |app, window, cx| app.deliver(batch, window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        Self { bridge, projects: Vec::new(), selected: None, sessions: Vec::new(), chats: HashMap::new() }
    }

    /// The chat of a project, once it has been selected.
    pub fn chat(&self, project_id: &str) -> Option<&Entity<ChatView>> {
        self.chats.get(project_id)
    }

    /// The id of the selected project.
    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    /// The stored sessions of the selected project.
    pub fn sessions(&self) -> &[SessionSummary] {
        &self.sessions
    }

    /// Reads the project list off the UI thread, then shows it and selects the most recently used project.
    pub fn load_projects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let listed = cx.background_spawn(async { projects::list() }).await;
            this.update_in(cx, |app, window, cx| match listed {
                Ok(list) => {
                    let recent = list.iter().max_by_key(|project| project.last_activity.unwrap_or(0)).map(|project| project.id.clone());
                    app.set_projects(list, window, cx);
                    if let Some(id) = recent {
                        app.select_project(&id, window, cx);
                    }
                }
                Err(error) => app.report("Reading the projects", error.to_string(), window, cx),
            })
            .ok();
        })
        .detach();
    }

    /// Replaces the project list; the selection stays when its project is still listed.
    pub fn set_projects(&mut self, list: Vec<Project>, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected.as_ref().is_some_and(|id| !list.iter().any(|project| &project.id == id)) {
            self.selected = None;
            self.sessions.clear();
        }
        self.projects = list;
        cx.notify();
    }

    /// Selects a project and starts its Claude Code session straight away, so the first message does not wait for it.
    pub fn select_project(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.projects.iter().find(|project| project.id == id).cloned() else {
            return;
        };
        self.selected = Some(project.id.clone());
        self.sessions.clear();
        let bridge = Rc::clone(&self.bridge);
        let chat = self.chats.entry(project.id.clone()).or_insert_with(|| cx.new(|cx| ChatView::new(project.id.clone(), project.path.clone(), project.name.clone(), bridge, window, cx))).clone();
        chat.update(cx, |chat, cx| chat.prewarm(window, cx));
        self.refresh_sessions(window, cx);
        cx.notify();
    }

    fn selected_project(&self) -> Option<&Project> {
        let id = self.selected.as_ref()?;
        self.projects.iter().find(|project| &project.id == id)
    }

    fn selected_chat(&self) -> Option<Entity<ChatView>> {
        self.chats.get(self.selected.as_ref()?).cloned()
    }

    fn refresh_sessions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.selected_project() else {
            return;
        };
        let id = project.id.clone();
        let request = self.bridge.request("sessions.list", json!({ "cwd": project.path, "limit": SESSION_LIMIT }));
        cx.spawn_in(window, async move |this, cx| {
            let answer = request.await;
            this.update_in(cx, |app, window, cx| {
                if app.selected.as_deref() != Some(id.as_str()) {
                    return;
                }
                match answer {
                    Ok(answer) => app.sessions = parse_sessions(answer),
                    Err(error) => app.report("Listing the sessions", error, window, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn report(&mut self, doing: &str, error: String, window: &mut Window, cx: &mut Context<Self>) {
        log::warn!("{doing} failed: {error}");
        window.push_notification(Notification::error(format!("{doing}: {error}")), cx);
    }

    /// Asks for a folder with the system dialog and adds it to the projects.
    pub fn add_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: None });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let added = cx.background_spawn(async move { projects::add(&path).and_then(|project| projects::list().map(|list| (project, list))) }).await;
            this.update_in(cx, |app, window, cx| match added {
                Ok((project, list)) => {
                    app.set_projects(list, window, cx);
                    app.select_project(&project.id, window, cx);
                }
                Err(error) => app.report("Adding the project", error.to_string(), window, cx),
            })
            .ok();
        })
        .detach();
    }

    /// Hands a batch of engine events to the chats they belong to.
    pub fn deliver(&mut self, batch: Vec<ChatEvent>, window: &mut Window, cx: &mut Context<Self>) {
        let mut turn_ended = false;
        for ChatEvent { chat_id, event } in batch {
            if log::log_enabled!(log::Level::Debug) {
                log::debug!("event for {chat_id}: {}", event_kind(&event));
            }
            let ended = matches!(event, TimelineEvent::Result { .. });
            turn_ended |= ended && self.selected.as_deref() == Some(chat_id.as_str());
            if let Some(chat) = self.chats.get(&chat_id).cloned() {
                chat.update(cx, |chat, cx| chat.apply_event(event, window, cx));
            }
        }
        if turn_ended {
            self.refresh_sessions(window, cx);
        }
        cx.notify();
    }

    fn new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(chat) = self.selected_chat() {
            chat.update(cx, |chat, cx| chat.new_chat(window, cx));
            self.refresh_sessions(window, cx);
        }
    }

    fn open_session(&mut self, session_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(chat) = self.selected_chat() {
            let session_id = session_id.to_owned();
            chat.update(cx, |chat, cx| chat.resume(session_id, window, cx));
        }
    }

    fn project_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let items = self.projects.iter().enumerate().map(|(index, project)| {
            let id = project.id.clone();
            Button::new(("project", index))
                .ghost()
                .small()
                .w_full()
                .justify_start()
                .selected(self.selected.as_deref() == Some(project.id.as_str()))
                .icon(Icon::new(IconName::Folder))
                .label(project.name.clone())
                .on_click(cx.listener(move |app, _, window, cx| app.select_project(&id, window, cx)))
        });
        v_flex().id("projects").gap_1().max_h(px(PROJECT_LIST_MAX_HEIGHT)).overflow_y_scroll().children(items)
    }

    fn session_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (hover, active, muted) = (theme.secondary, theme.list_active, theme.muted_foreground);
        let current = self.selected_chat().and_then(|chat| chat.read(cx).transcript().session_id.clone());
        let now = now_ms();
        let items = self.sessions.iter().enumerate().map(|(index, session)| {
            let id = session.session_id.clone();
            let is_current = current.as_deref() == Some(session.session_id.as_str());
            v_flex()
                .id(("session", index))
                .test_support()
                .px_2()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .when(is_current, move |row| row.bg(active))
                .hover(move |style| style.bg(hover))
                .on_click(cx.listener(move |app, _, window, cx| app.open_session(&id, window, cx)))
                .child(div().text_sm().truncate().child(session.title.clone()))
                .child(div().text_xs().text_color(muted).child(relative_age(now, session.last_modified)))
        });
        v_flex().id("sessions").flex_1().min_h_0().gap_1().overflow_y_scroll().children(items)
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, border, muted) = (theme.sidebar, theme.border, theme.muted_foreground);
        let section = move |label: &'static str| div().px_2().pt_3().text_xs().font_semibold().text_color(muted).child(label);
        v_flex()
            .w(px(SIDEBAR_WIDTH))
            .flex_shrink_0()
            .h_full()
            .gap_1()
            .p_2()
            .bg(background)
            .border_r_1()
            .border_color(border)
            .child(div().px_2().py_1().font_semibold().child(APP_TITLE))
            .child(section("PROJECTS"))
            .child(self.project_list(cx))
            .child(
                Button::new("add-project")
                    .ghost()
                    .small()
                    .w_full()
                    .justify_start()
                    .icon(Icon::new(IconName::Plus))
                    .label("Add project")
                    .on_click(cx.listener(|app, _, window, cx| app.add_project(window, cx))),
            )
            .when(self.selected.is_some(), |column| {
                column
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .child(section("SESSIONS"))
                            .child(Button::new("new-chat").ghost().small().icon(Icon::new(IconName::Plus)).label("New chat").on_click(cx.listener(|app, _, window, cx| app.new_chat(window, cx)))),
                    )
                    .child(self.session_list(cx))
            })
    }

    fn main_panel(&self, cx: &Context<Self>) -> AnyElement {
        match self.selected_chat() {
            Some(chat) => chat.into_any_element(),
            None => div().size_full().flex().items_center().justify_center().text_color(cx.theme().muted_foreground).child(NO_PROJECT_HINT).into_any_element(),
        }
    }
}

fn event_kind(event: &TimelineEvent) -> String {
    serde_json::to_value(event).ok().and_then(|value| value.get("kind").and_then(|kind| kind.as_str().map(str::to_owned))).unwrap_or_default()
}

impl Render for AppView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, foreground) = (theme.background, theme.foreground);
        h_flex().size_full().bg(background).text_color(foreground).child(self.sidebar(cx)).child(div().flex_1().min_w_0().h_full().child(self.main_panel(cx)))
    }
}
