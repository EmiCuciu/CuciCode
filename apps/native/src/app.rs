//! The root view: the projects and sessions sidebar beside the chat of the selected project, and the pump that
//! carries engine events to the chat they belong to.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use cucicode_agent::events::{SessionSummary, TimelineEvent};
use cucicode_core::projects::{self, Project};
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Icon, IconName, Selectable, Sizable, StyledExt, WindowExt};
use gpui_kit::{div, prelude::*, px, AnyElement, Context, Entity, FocusHandle, IntoElement, PathPromptOptions, Render, Window};
use serde_json::json;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::bridge::{Bridge, ChatEvent};
use crate::chat::ChatView;
use crate::format::relative_age;
use crate::inbox::{self, WaitingChat};
use crate::info::parse_sessions;
use crate::notify;
use crate::pipelines::bar::PluginBar;
use crate::pipelines::dock::RunDock;
use crate::pipelines::drawer::drawer;
use crate::pipelines::hub::{DrawerTab, Hub, HubEvent, Overlay, ProjectRef};
use crate::pipelines::logic::is_run_chat;
use crate::pipelines::report::report_overlay;
use crate::shortcuts;
use crate::tabs::{Tab, Tabs};
use crate::tasks::TasksPanel;
use crate::terminal::{TerminalPanel, ToggleTerminal};
use crate::timeline::RunState;
use crate::updater::Updater;

const SIDEBAR_WIDTH: f32 = 260.0;
const SESSION_LIMIT: u32 = 50;
const PROJECT_LIST_MAX_HEIGHT: f32 = 220.0;
const EVENT_BATCH: usize = 256;
const APP_TITLE: &str = "CuciCode";
const NO_PROJECT_HINT: &str = "Add a project to start chatting";
const NO_TAB_HINT: &str = "No chat is open: start a new one or pick a session";
const TAB_MAX_WIDTH: f32 = 200.0;
const TAB_DOT_SIZE: f32 = 8.0;
const TAB_LIMIT_MESSAGE: &str = "Too many chats are open; close a tab first";
const NO_TERMINAL_PROJECT: &str = "Select a project to open a terminal in its folder";

/// The window's content.
pub struct AppView {
    bridge: Rc<Bridge>,
    projects: Vec<Project>,
    selected: Option<String>,
    sessions: Vec<SessionSummary>,
    tabs: Tabs<Entity<ChatView>>,
    terminal: Entity<TerminalPanel>,
    hub: Entity<Hub>,
    plugin_bar: Entity<PluginBar>,
    tasks: Entity<TasksPanel>,
    updater: Entity<Updater>,
    terminal_was_visible: bool,
    focus: FocusHandle,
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
        let terminal = cx.new(|cx| TerminalPanel::new(PathBuf::new(), window, cx));
        let hub = cx.new(|cx| Hub::new(Rc::clone(&bridge), cx));
        cx.subscribe_in(&hub, window, |app, _, event: &HubEvent, window, cx| app.on_hub_event(event.clone(), window, cx)).detach();
        cx.observe(&hub, |_, _, cx| cx.notify()).detach();
        let plugin_bar = cx.new(|cx| PluginBar::new(hub.clone(), cx));
        let tasks = cx.new(|cx| TasksPanel::new(hub.clone(), window, cx));
        cx.observe_in(&terminal, window, |app, terminal, window, cx| {
            let visible = terminal.read(cx).is_visible();
            if shortcuts::terminal_closed(app.terminal_was_visible, visible) {
                app.focus_composer(window, cx);
            }
            app.terminal_was_visible = visible;
        })
        .detach();
        let updater = cx.new(|_| Updater::new());
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self { bridge, projects: Vec::new(), selected: None, sessions: Vec::new(), tabs: Tabs::default(), terminal, hub, plugin_bar, tasks, updater, terminal_was_visible: false, focus }
    }

    /// The update control.
    pub fn updater(&self) -> &Entity<Updater> {
        &self.updater
    }

    /// The pipelines' controller.
    pub fn hub(&self) -> &Entity<Hub> {
        &self.hub
    }

    /// The plugin bar over the chat.
    pub fn plugin_bar(&self) -> &Entity<PluginBar> {
        &self.plugin_bar
    }

    fn on_hub_event(&mut self, event: HubEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            HubEvent::OpenRunChat { project_id, chat_id, title } => self.focus_chat(&project_id, &chat_id, &title, window, cx),
            HubEvent::SendMessage { project_id, text } => {
                if let Some(chat) = self.conversation_of(&project_id, window, cx) {
                    chat.update(cx, |chat, cx| chat.submit_text(text, window, cx));
                }
            }
            HubEvent::Notice { chat_id, event } => self.deliver(vec![ChatEvent { chat_id, event: *event }], window, cx),
            HubEvent::Failed { doing, error } => self.report(&doing, error, window, cx),
            HubEvent::DrawerChanged => cx.notify(),
        }
    }

    fn focus_chat(&mut self, project_id: &str, chat_id: &str, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.route(chat_id).is_some() {
            self.activate_tab(chat_id, window, cx);
            return;
        }
        let Some(project) = self.projects.iter().find(|project| project.id == project_id).cloned() else {
            return;
        };
        if !is_run_chat(chat_id) {
            self.select_project(project_id, window, cx);
            return;
        }
        if self.open_run_tab(&project, chat_id.to_owned(), title, window, cx).is_some() {
            self.follow_active_tab(window, cx);
        }
        cx.notify();
    }

    fn conversation_of(&mut self, project_id: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<ChatView>> {
        let own = |tab: &&Tab<Entity<ChatView>>| tab.project_id == project_id && !is_run_chat(&tab.chat_id);
        let found = self.tabs.active().filter(own).or_else(|| self.tabs.iter().filter(own).last()).map(|tab| (tab.chat_id.clone(), tab.payload.clone()));
        if let Some((chat_id, chat)) = found {
            self.activate_tab(&chat_id, window, cx);
            return Some(chat);
        }
        let project = self.projects.iter().find(|project| project.id == project_id).cloned()?;
        self.open_tab(&project, None, window, cx)
    }

    fn open_run_tab(&mut self, project: &Project, chat_id: String, title: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<ChatView>> {
        if self.tabs.is_full() {
            self.report("Opening a chat", TAB_LIMIT_MESSAGE.to_owned(), window, cx);
            return None;
        }
        let bridge = Rc::clone(&self.bridge);
        let chat = cx.new(|cx| ChatView::new(chat_id.clone(), project.path.clone(), project.name.clone(), bridge, window, cx));
        self.attach_dock(&chat, &chat_id, &project.id, cx);
        self.tabs.open(Tab { chat_id, project_id: project.id.clone(), payload: chat.clone() });
        chat.update(cx, |chat, cx| chat.set_title(Some(title.to_owned()), cx));
        Some(chat)
    }

    fn attach_dock(&self, chat: &Entity<ChatView>, chat_id: &str, project_id: &str, cx: &mut Context<Self>) {
        let (hub, chat_id, project_id) = (self.hub.clone(), chat_id.to_owned(), project_id.to_owned());
        let dock = cx.new(|cx| RunDock::new(hub, chat_id, project_id, cx));
        chat.update(cx, |chat, cx| chat.set_dock(dock, cx));
    }

    fn follow_pipelines(&mut self, cx: &mut Context<Self>) {
        let project_id = self.selected.clone();
        if let Some(id) = &project_id {
            self.hub.update(cx, |hub, cx| hub.load(id, cx));
        }
        self.plugin_bar.update(cx, |bar, cx| bar.show_project(project_id.clone(), cx));
        self.tasks.update(cx, |tasks, cx| tasks.show_project(project_id, cx));
    }

    fn inbox_items(&self, cx: &Context<Self>) -> Vec<inbox::InboxItem> {
        let waiting: Vec<WaitingChat> = self
            .tabs
            .iter()
            .filter(|tab| tab.payload.read(cx).transcript().run_state == RunState::WaitingForYou)
            .map(|tab| WaitingChat { project_id: tab.project_id.clone(), chat_id: tab.chat_id.clone() })
            .collect();
        let projects: Vec<ProjectRef> = self.projects.iter().map(|project| ProjectRef { id: project.id.clone(), name: project.name.clone(), path: project.path.clone() }).collect();
        inbox::collect(self.hub.read(cx).state(), &projects, &waiting)
    }

    fn overlay(&self, cx: &Context<Self>) -> Option<AnyElement> {
        match self.hub.read(cx).overlay()? {
            Overlay::Form(form) => Some(form.clone().into_any_element()),
            Overlay::Report(view) => Some(report_overlay(view, &self.hub, cx)),
        }
    }

    fn side_drawer(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let tab = self.hub.read(cx).drawer()?;
        Some(drawer(tab, self.selected.as_deref(), &self.inbox_items(cx), &self.hub, &self.tasks, cx))
    }

    /// The chat of a project that was in front most recently, once the project has been selected.
    pub fn chat(&self, project_id: &str) -> Option<&Entity<ChatView>> {
        self.tabs.latest_of(project_id).map(|tab| &tab.payload)
    }

    /// The open chats, one tab each.
    pub fn tabs(&self) -> &Tabs<Entity<ChatView>> {
        &self.tabs
    }

    /// The chat in front.
    pub fn active_chat(&self) -> Option<&Entity<ChatView>> {
        self.tabs.active().map(|tab| &tab.payload)
    }

    /// The bottom terminal panel.
    pub fn terminal(&self) -> &Entity<TerminalPanel> {
        &self.terminal
    }

    /// Shows or hides the terminal panel in the folder of the selected project.
    pub fn toggle_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_terminal_folder(cx);
        if !self.terminal.read(cx).is_visible() && self.selected_project().is_none() {
            self.report("Opening the terminal", NO_TERMINAL_PROJECT.to_owned(), window, cx);
            return;
        }
        self.terminal.update(cx, |panel, cx| panel.toggle(window, cx));
        cx.notify();
    }

    fn sync_terminal_folder(&self, cx: &mut Context<Self>) {
        if let Some(project) = self.selected_project() {
            let folder = PathBuf::from(&project.path);
            self.terminal.update(cx, |panel, _| panel.set_cwd(folder));
        }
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
        let refs = list.iter().map(|project| ProjectRef { id: project.id.clone(), name: project.name.clone(), path: project.path.clone() }).collect();
        self.hub.update(cx, |hub, cx| hub.set_projects(refs, cx));
        self.projects = list;
        cx.notify();
    }

    /// Selects a project: its most recent tab comes forward, or a new tab starts its Claude Code session straight away,
    /// so the first message does not wait for it.
    pub fn select_project(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.projects.iter().find(|project| project.id == id).cloned() else {
            return;
        };
        let known = self.tabs.latest_of(&project.id).map(|tab| tab.chat_id.clone());
        self.selected = Some(project.id.clone());
        self.sessions.clear();
        match known {
            Some(chat_id) => {
                self.tabs.activate(&chat_id);
            }
            None => {
                self.open_tab(&project, None, window, cx);
            }
        }
        self.sync_terminal_folder(cx);
        self.follow_pipelines(cx);
        self.refresh_sessions(window, cx);
        cx.notify();
    }

    fn selected_project(&self) -> Option<&Project> {
        let id = self.selected.as_ref()?;
        self.projects.iter().find(|project| &project.id == id)
    }

    fn open_tab(&mut self, project: &Project, session: Option<(&str, &str)>, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<ChatView>> {
        if self.tabs.is_full() {
            self.report("Opening a chat", TAB_LIMIT_MESSAGE.to_owned(), window, cx);
            return None;
        }
        let chat_id = self.tabs.next_chat_id(&project.id);
        let bridge = Rc::clone(&self.bridge);
        let chat = cx.new(|cx| ChatView::new(chat_id.clone(), project.path.clone(), project.name.clone(), bridge, window, cx));
        self.attach_dock(&chat, &chat_id, &project.id, cx);
        self.tabs.open(Tab { chat_id, project_id: project.id.clone(), payload: chat.clone() });
        chat.update(cx, |chat, cx| match session {
            Some((session_id, title)) => {
                chat.set_title(Some(title.to_owned()), cx);
                chat.resume(session_id.to_owned(), window, cx);
            }
            None => chat.prewarm(window, cx),
        });
        Some(chat)
    }

    /// Brings a tab to the front; the sidebar follows to the tab's project.
    pub fn activate_tab(&mut self, chat_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.activate(chat_id) {
            self.follow_active_tab(window, cx);
        }
        cx.notify();
    }

    /// Closes a tab and its chat in the engine.
    pub fn close_tab(&mut self, chat_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.close(chat_id) {
            tab.payload.update(cx, |chat, cx| chat.close(cx));
            self.hub.update(cx, |hub, cx| hub.close_chat(chat_id, cx));
            self.follow_active_tab(window, cx);
        }
        cx.notify();
    }

    fn follow_active_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project_id) = self.tabs.active().map(|tab| tab.project_id.clone()) else {
            return;
        };
        if self.selected.as_deref() != Some(project_id.as_str()) {
            self.selected = Some(project_id);
            self.sessions.clear();
            self.sync_terminal_folder(cx);
            self.follow_pipelines(cx);
            self.refresh_sessions(window, cx);
        }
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
                    Ok(answer) => app.sessions = app.without_stage_sessions(parse_sessions(answer)),
                    Err(error) => app.report("Listing the sessions", error, window, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn without_stage_sessions(&self, sessions: Vec<SessionSummary>) -> Vec<SessionSummary> {
        match self.bridge.pipelines() {
            Some(host) => sessions.into_iter().filter(|session| !host.is_stage_session(&session.session_id)).collect(),
            None => sessions,
        }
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
            let Some(tab) = self.tabs.route(&chat_id) else {
                continue;
            };
            turn_ended |= ended && self.selected.as_deref() == Some(tab.project_id.as_str());
            let chat = tab.payload.clone();
            notify::apply_with_notice(&chat, event, window, cx);
        }
        if turn_ended {
            self.refresh_sessions(window, cx);
        }
        cx.notify();
    }

    /// Starts a fresh chat of the selected project in a new tab.
    pub fn new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(project) = self.selected_project().cloned() {
            self.open_tab(&project, None, window, cx);
            self.refresh_sessions(window, cx);
            cx.notify();
        }
    }

    /// Opens a stored session in a tab; a session that is open already comes forward instead.
    pub fn open_session(&mut self, session_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.selected_project().cloned() else {
            return;
        };
        let open = self.tabs.iter().find(|tab| tab.project_id == project.id && tab.payload.read(cx).transcript().session_id.as_deref() == Some(session_id)).map(|tab| tab.chat_id.clone());
        if let Some(chat_id) = open {
            self.activate_tab(&chat_id, window, cx);
            return;
        }
        let title = self.sessions.iter().find(|session| session.session_id == session_id).map(|session| session.title.clone()).unwrap_or_default();
        self.open_tab(&project, Some((session_id, &title)), window, cx);
        cx.notify();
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
        let current = self.active_chat().and_then(|chat| chat.read(cx).transcript().session_id.clone());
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
            .child(self.updater.clone())
    }

    fn tab_strip(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, background, hover, running, waiting) = (theme.border, theme.background, theme.secondary, theme.primary, theme.warning);
        let active = self.tabs.active().map(|tab| tab.chat_id.clone());
        let tabs = self.tabs.iter().enumerate().map(|(index, tab)| {
            let chat = tab.payload.read(cx);
            let (state, title) = (chat.transcript().run_state, chat.tab_title());
            let is_active = active.as_deref() == Some(tab.chat_id.as_str());
            let dot = match state {
                RunState::Running => Some(running),
                RunState::WaitingForYou => Some(waiting),
                RunState::Idle => None,
            };
            let (open_id, close_id) = (tab.chat_id.clone(), tab.chat_id.clone());
            h_flex()
                .id(("tab", index))
                .test_support()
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
                .on_click(cx.listener(move |app, _, window, cx| app.activate_tab(&open_id, window, cx)))
                .child(div().id(("tab-state", index)).test_support().flex_shrink_0().size(px(TAB_DOT_SIZE)).rounded_full().when_some(dot, |marker, color| marker.bg(color)))
                .child(div().flex_1().min_w_0().truncate().text_sm().child(title))
                .child(Button::new(("close-tab", index)).ghost().xsmall().icon(Icon::new(IconName::Close)).on_click(cx.listener(move |app, _, window, cx| app.close_tab(&close_id, window, cx))))
        });
        h_flex()
            .id("tabs")
            .items_center()
            .border_b_1()
            .border_color(border)
            .bg(hover)
            .children(tabs)
            .child(Button::new("new-tab").ghost().small().icon(Icon::new(IconName::Plus)).on_click(cx.listener(|app, _, window, cx| app.new_chat(window, cx))))
            .child(div().flex_1())
            .child(
                Button::new("toggle-inbox")
                    .ghost()
                    .small()
                    .label(inbox::label(self.inbox_items(cx).len()))
                    .on_click(cx.listener(|app, _, _, cx| app.hub.update(cx, |hub, cx| hub.toggle_drawer(DrawerTab::Inbox, cx)))),
            )
            .child(
                Button::new("toggle-terminal").ghost().small().icon(Icon::new(AssetIcon::SquareTerminal)).label("Terminal").on_click(cx.listener(|app, _, window, cx| app.toggle_terminal(window, cx))),
            )
            .into_any_element()
    }

    fn main_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let Some(chat) = self.active_chat().cloned() else {
            let hint = if self.selected.is_some() { NO_TAB_HINT } else { NO_PROJECT_HINT };
            return div().size_full().flex().items_center().justify_center().text_color(muted).child(hint).into_any_element();
        };
        let terminal = self.terminal.read(cx).is_visible().then(|| self.terminal.clone());
        let body = h_flex().flex_1().min_h_0().child(div().flex_1().min_w_0().h_full().child(chat)).children(self.side_drawer(cx));
        v_flex().size_full().child(self.tab_strip(cx)).child(self.plugin_bar.clone()).child(body).children(terminal).into_any_element()
    }
}

fn event_kind(event: &TimelineEvent) -> String {
    serde_json::to_value(event).ok().and_then(|value| value.get("kind").and_then(|kind| kind.as_str().map(str::to_owned))).unwrap_or_default()
}

impl Render for AppView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, foreground) = (theme.background, theme.foreground);
        let panel = self.main_panel(cx);
        let overlay = self.overlay(cx);
        let root = h_flex().id("app").relative().track_focus(&self.focus).on_action(cx.listener(|app, _: &ToggleTerminal, window, cx| app.toggle_terminal(window, cx)));
        shortcuts::handle(root, cx)
            .size_full()
            .bg(background)
            .text_color(foreground)
            .child(self.sidebar(cx))
            .child(div().flex_1().min_w_0().h_full().child(panel))
            .children(overlay)
    }
}
