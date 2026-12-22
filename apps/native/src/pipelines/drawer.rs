//! The panel beside the chat that holds the Pipelines list, the Tasks list, the Inbox and the Subagents list.

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Selectable, Sizable};
use gpui_kit::{div, prelude::*, AnyElement, App, Entity, IntoElement};

use super::hub::{DrawerTab, Hub};
use super::panel;
use crate::chat::ChatView;
use crate::inbox::{self, InboxItem};
use crate::subagents;
use crate::tasks::TasksPanel;

/// The drawer's width until the person drags its edge.
pub const DRAWER_WIDTH: f32 = 380.0;
/// The narrowest the drawer can be dragged.
pub const DRAWER_MIN_WIDTH: f32 = 280.0;
/// The widest the drawer can be dragged.
pub const DRAWER_MAX_WIDTH: f32 = 720.0;
const NO_PROJECT: &str = "Select a project to see its pipelines.";

/// The drawer showing `tab` for `project_id`; the Inbox lists `items` of every project and
/// Subagents the ones of `chat`, the chat in front.
pub fn drawer(tab: DrawerTab, project_id: Option<&str>, items: &[InboxItem], chat: Option<&Entity<ChatView>>, hub: &Entity<Hub>, tasks: &Entity<TasksPanel>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let subagents_label = subagents::label(chat.map_or(&[][..], |chat| &chat.read(cx).transcript().subagents));
    let tabs = [
        (DrawerTab::Pipelines, "Pipelines".to_owned(), "drawer-pipelines"),
        (DrawerTab::Tasks, "Tasks".to_owned(), "drawer-tasks"),
        (DrawerTab::Inbox, "Inbox".to_owned(), "drawer-inbox"),
        (DrawerTab::Subagents, subagents_label, "drawer-subagents"),
    ];
    let buttons = tabs.into_iter().map(|(candidate, label, id)| {
        let hub = hub.clone();
        Button::new(id).ghost().xsmall().selected(candidate == tab).label(label).on_click(move |_, _, cx| {
            hub.update(cx, |hub, cx| {
                if hub.drawer() != Some(candidate) {
                    hub.toggle_drawer(candidate, cx);
                }
            });
        })
    });
    let close_hub = hub.clone();
    let body = match (tab, project_id) {
        (DrawerTab::Inbox, _) => inbox::panel(items, hub, cx),
        (DrawerTab::Subagents, _) => subagents::panel(chat, cx),
        (DrawerTab::Pipelines, Some(project)) => panel::panel(hub, project, cx),
        (DrawerTab::Tasks, Some(_)) => tasks.clone().into_any_element(),
        (_, None) => div().p_3().text_sm().text_color(theme.muted_foreground).child(NO_PROJECT).into_any_element(),
    };
    v_flex()
        .id("drawer")
        .test_support()
        .size_full()
        .border_l_1()
        .border_color(theme.border)
        .bg(theme.sidebar)
        .child(
            h_flex()
                .gap_1()
                .items_center()
                .px_2()
                .py_1()
                .border_b_1()
                .border_color(theme.border)
                .children(buttons)
                .child(div().flex_1())
                .child(Button::new("drawer-close").ghost().xsmall().label("Close").on_click(move |_, _, cx| close_hub.update(cx, |hub, cx| hub.toggle_drawer(tab, cx)))),
        )
        .child(body)
        .into_any_element()
}
