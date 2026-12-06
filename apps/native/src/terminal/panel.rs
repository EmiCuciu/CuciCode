//! The bottom terminal panel: tabs of shells in the project folder, toggled by a shortcut or a button. One reader task
//! carries the output of every shell to the tab it belongs to.

use std::path::PathBuf;
use std::sync::Arc;

use cucicode_terminal::{TerminalCallback, TerminalEvent, Terminals};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Icon, IconName, Sizable, WindowExt};
use gpui_kit::{div, prelude::*, px, Context, Entity, IntoElement, Render, Window};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

use super::metrics::GridSize;
use super::view::TerminalView;

pub const PANEL_HEIGHT: f32 = 300.0;
/// The lowest the panel can be dragged.
pub const PANEL_MIN_HEIGHT: f32 = 120.0;
/// The tallest the panel can be dragged.
pub const PANEL_MAX_HEIGHT: f32 = 900.0;
pub const MAX_TERMINALS: usize = 8;
const EVENT_BATCH: usize = 256;
const TAB_MAX_WIDTH: f32 = 160.0;
const TITLE_PREFIX: &str = "Terminal";
const ID_PREFIX: &str = "native-terminal";
const TOO_MANY_MESSAGE: &str = "Too many terminals are open; close one first";

/// The panel with its terminal tabs.
pub struct TerminalPanel {
    terminals: Arc<Terminals>,
    views: Vec<Entity<TerminalView>>,
    shell_ids: Vec<String>,
    active: usize,
    visible: bool,
    cwd: PathBuf,
    opened: usize,
    events: UnboundedSender<TerminalEvent>,
}

impl TerminalPanel {
    /// An empty, hidden panel; shells open in `cwd` until [`TerminalPanel::set_cwd`] says otherwise.
    pub fn new(cwd: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (events, mut incoming) = unbounded_channel();
        cx.spawn_in(window, async move |this, cx| {
            while let Some(first) = incoming.recv().await {
                let mut batch = vec![first];
                while batch.len() < EVENT_BATCH {
                    match incoming.try_recv() {
                        Ok(next) => batch.push(next),
                        Err(_) => break,
                    }
                }
                if this.update(cx, |panel, cx| panel.route(batch, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        Self { terminals: Arc::new(Terminals::default()), views: Vec::new(), shell_ids: Vec::new(), active: 0, visible: false, cwd, opened: 0, events }
    }

    /// Whether the panel is showing.
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// The open terminals, one per tab.
    pub fn views(&self) -> &[Entity<TerminalView>] {
        &self.views
    }

    /// The terminal in front.
    pub fn active_view(&self) -> Option<&Entity<TerminalView>> {
        self.views.get(self.active)
    }

    /// The folder new terminals open in.
    pub fn set_cwd(&mut self, cwd: PathBuf) {
        self.cwd = cwd;
    }

    /// Shows the panel, or hides it; showing an empty panel opens a first terminal.
    pub fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.visible {
            self.visible = false;
            cx.notify();
            return;
        }
        self.visible = true;
        if self.views.is_empty() {
            self.open_tab(window, cx);
        } else {
            self.focus_active(window, cx);
        }
        cx.notify();
    }

    /// Opens a terminal in a new tab and brings it forward.
    pub fn open_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.views.len() >= MAX_TERMINALS {
            window.push_notification(Notification::error(TOO_MANY_MESSAGE), cx);
            return;
        }
        self.opened += 1;
        let id = format!("{ID_PREFIX}-{}-{}", std::process::id(), self.opened);
        let title = format!("{TITLE_PREFIX} {}", self.opened);
        let sender = self.events.clone();
        let callback: TerminalCallback = Arc::new(move |event| {
            sender.send(event).ok();
        });
        let size = GridSize::default();
        if let Err(error) = self.terminals.open(&id, &self.cwd, size.cols, size.rows, None, callback) {
            log::warn!("opening a terminal failed: {error}");
            window.push_notification(Notification::error(format!("Opening a terminal: {error}")), cx);
            return;
        }
        let terminals = Arc::clone(&self.terminals);
        let view = cx.new(|cx| TerminalView::new(id.clone(), title.into(), terminals, cx));
        self.shell_ids.push(id);
        self.views.push(view);
        self.active = self.views.len() - 1;
        self.visible = true;
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Brings a tab forward.
    pub fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index < self.views.len() {
            self.active = index;
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    /// Closes a tab and stops its shell; closing the last tab hides the panel.
    pub fn close_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.views.len() {
            return;
        }
        self.views.remove(index);
        self.terminals.close(&self.shell_ids.remove(index));
        self.active = self.active.min(self.views.len().saturating_sub(1));
        if self.views.is_empty() {
            self.visible = false;
        }
        cx.notify();
    }

    fn route(&mut self, batch: Vec<TerminalEvent>, cx: &mut Context<Self>) {
        for event in batch {
            let id = match &event {
                TerminalEvent::Output { id, .. } | TerminalEvent::Exit { id, .. } => id.clone(),
            };
            if let Some(view) = self.views.iter().find(|view| view.read(cx).id() == id).cloned() {
                view.update(cx, |view, cx| view.receive(event, cx));
            }
        }
    }

    fn focus_active(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self.active_view() {
            view.update(cx, |view, cx| view.focus(window, cx));
        }
    }

    fn tab_strip(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (border, hover, active_background) = (theme.border, theme.secondary, theme.background);
        let tabs = self.views.iter().enumerate().map(|(index, view)| {
            let is_active = index == self.active;
            h_flex()
                .id(("terminal-tab", index))
                .gap_2()
                .items_center()
                .max_w(px(TAB_MAX_WIDTH))
                .px_3()
                .py_1()
                .cursor_pointer()
                .border_r_1()
                .border_color(border)
                .when(is_active, move |tab| tab.bg(active_background))
                .when(!is_active, move |tab| tab.hover(move |style| style.bg(hover)))
                .on_click(cx.listener(move |panel, _, window, cx| panel.activate(index, window, cx)))
                .child(div().flex_1().min_w_0().truncate().text_sm().child(view.read(cx).title().clone()))
                .child(Button::new(("close-terminal", index)).ghost().xsmall().icon(Icon::new(IconName::Close)).on_click(cx.listener(move |panel, _, _, cx| panel.close_tab(index, cx))))
        });
        h_flex()
            .id("terminal-tabs")
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(border)
            .bg(hover)
            .child(
                h_flex()
                    .items_center()
                    .children(tabs)
                    .child(Button::new("new-terminal").ghost().small().icon(Icon::new(IconName::Plus)).on_click(cx.listener(|panel, _, window, cx| panel.open_tab(window, cx)))),
            )
            .child(Button::new("hide-terminal").ghost().small().icon(Icon::new(IconName::ChevronDown)).on_click(cx.listener(|panel, _, window, cx| panel.toggle(window, cx))))
    }
}

impl Drop for TerminalPanel {
    fn drop(&mut self) {
        for id in &self.shell_ids {
            self.terminals.close(id);
        }
    }
}

impl Render for TerminalPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let border = cx.theme().border;
        let body = self.active_view().cloned();
        v_flex().id("terminal-panel").size_full().border_t_1().border_color(border).child(self.tab_strip(cx)).child(div().flex_1().min_h_0().children(body))
    }
}
