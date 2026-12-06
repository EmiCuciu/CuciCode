//! The sidebar's session list: a search box, a row per stored session with rename and delete, and the inputs behind them.

use cucicode_agent::events::SessionSummary;
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Icon, IconName, Sizable, WindowExt};
use gpui_kit::{div, prelude::*, Context, Entity, IntoElement, SharedString, Window};

use crate::app::AppView;
use crate::format::relative_age;
use crate::provider::{is_opencode, session_caption, session_provider};
use crate::session_list::{clean_title, filter_sessions};

const SEARCH_PLACEHOLDER: &str = "Search sessions";
const RENAME_PLACEHOLDER: &str = "Session title";
const NO_MATCH_LABEL: &str = "No session matches.";
const DELETE_TITLE: &str = "Delete this session?";
const DELETE_CONFIRM: &str = "Delete";

/// What the session list keeps besides the sessions themselves: the search text and the title being edited.
pub struct SessionPanel {
    query: Entity<InputState>,
    rename: Entity<InputState>,
    renaming: Option<String>,
}

impl SessionPanel {
    /// The panel's inputs; typing in the search box or pressing Enter in the rename box reaches the app.
    pub fn new(window: &mut Window, cx: &mut Context<AppView>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(SEARCH_PLACEHOLDER));
        cx.subscribe_in(&query, window, |_, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let rename = cx.new(|cx| InputState::new(window, cx).placeholder(RENAME_PLACEHOLDER));
        cx.subscribe_in(&rename, window, |app: &mut AppView, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                app.commit_rename(window, cx);
            }
        })
        .detach();
        Self { query, rename, renaming: None }
    }

    /// Puts the cursor in the search box.
    pub fn focus_search(&self, window: &mut Window, cx: &mut gpui_kit::App) {
        self.query.update(cx, |query, cx| query.focus(window, cx));
    }

    /// The search text.
    pub fn search_text(&self, cx: &gpui_kit::App) -> String {
        self.query.read(cx).value().to_string()
    }

    /// Replaces the search text.
    pub fn set_search_text(&self, text: &str, window: &mut Window, cx: &mut gpui_kit::App) {
        let text = text.to_owned();
        self.query.update(cx, |query, cx| query.set_value(text, window, cx));
    }

    /// The session being renamed.
    pub fn renaming(&self) -> Option<&str> {
        self.renaming.as_deref()
    }

    /// Starts renaming a session with its current title in the box.
    pub fn begin_rename(&mut self, session_id: &str, title: &str, window: &mut Window, cx: &mut gpui_kit::App) {
        self.renaming = Some(session_id.to_owned());
        let title = title.to_owned();
        self.rename.update(cx, |rename, cx| {
            rename.set_value(title, window, cx);
            rename.focus(window, cx);
        });
    }

    /// Stops renaming without saving.
    pub fn cancel_rename(&mut self) {
        self.renaming = None;
    }

    /// The session and title typed so far, when a rename is under way and the title is not blank; the rename ends.
    pub fn finish_rename(&mut self, cx: &gpui_kit::App) -> Option<(String, String)> {
        let session = self.renaming.take()?;
        clean_title(&self.rename.read(cx).value()).map(|title| (session, title))
    }

    fn search_box(&self, cx: &mut Context<AppView>) -> impl IntoElement {
        div().id("session-search").test_support().child(Input::new(&self.query).small().cleanable(true).prefix(Icon::new(AssetIcon::Search).xsmall().text_color(cx.theme().muted_foreground)))
    }

    fn rename_row(&self, cx: &mut Context<AppView>) -> impl IntoElement {
        h_flex()
            .id("session-rename")
            .test_support()
            .gap_1()
            .items_center()
            .child(div().flex_1().min_w_0().child(Input::new(&self.rename).small()))
            .child(Button::new("rename-save").ghost().xsmall().icon(Icon::new(IconName::Check)).on_click(cx.listener(|app, _, window, cx| app.commit_rename(window, cx))))
            .child(Button::new("rename-cancel").ghost().xsmall().icon(Icon::new(IconName::Close)).on_click(cx.listener(|app, _, _, cx| app.cancel_rename(cx))))
    }

    fn session_row(&self, index: usize, session: &SessionSummary, is_current: bool, now_ms: f64, cx: &mut Context<AppView>) -> impl IntoElement {
        let theme = cx.theme();
        let (hover, active, muted) = (theme.secondary, theme.list_active, theme.muted_foreground);
        let (open_id, rename_id, delete_id) = (session.session_id.clone(), session.session_id.clone(), session.session_id.clone());
        let (rename_title, delete_title) = (session.title.clone(), session.title.clone());
        let renamable = !is_opencode(session_provider(&session.session_id));
        let caption = session_caption(&session.session_id, &relative_age(now_ms, session.last_modified));
        h_flex()
            .id(("session", index))
            .test_support()
            .gap_1()
            .items_center()
            .px_2()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .when(is_current, move |row| row.bg(active))
            .hover(move |style| style.bg(hover))
            .on_click(cx.listener(move |app, _, window, cx| app.open_session(&open_id, window, cx)))
            .child(v_flex().flex_1().min_w_0().child(div().text_sm().truncate().child(session.title.clone())).child(div().text_xs().text_color(muted).child(caption)))
            .when(renamable, |row| {
                row.child(
                    Button::new(("session-rename-start", index))
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(AssetIcon::Pencil))
                        .on_click(cx.listener(move |app, _, window, cx| app.begin_rename(&rename_id, &rename_title, window, cx))),
                )
            })
            .child(
                Button::new(("session-delete", index))
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::Delete))
                    .on_click(cx.listener(move |app, _, window, cx| app.confirm_delete(&delete_id, &delete_title, window, cx))),
            )
    }

    /// The search box over the matching sessions; the one being renamed shows its title box instead.
    pub fn render(&self, sessions: &[SessionSummary], current: Option<&str>, now_ms: f64, cx: &mut Context<AppView>) -> impl IntoElement {
        let query = self.search_text(cx);
        let matching = filter_sessions(sessions, &query);
        let muted = cx.theme().muted_foreground;
        let rows: Vec<_> = matching
            .iter()
            .enumerate()
            .map(|(index, session)| {
                if self.renaming.as_deref() == Some(session.session_id.as_str()) {
                    self.rename_row(cx).into_any_element()
                } else {
                    self.session_row(index, session, current == Some(session.session_id.as_str()), now_ms, cx).into_any_element()
                }
            })
            .collect();
        let empty = (rows.is_empty() && !sessions.is_empty()).then(|| div().px_2().text_sm().text_color(muted).child(NO_MATCH_LABEL));
        v_flex().flex_1().min_h_0().gap_1().child(self.search_box(cx)).child(v_flex().id("sessions").flex_1().min_h_0().gap_1().overflow_y_scroll().children(empty).children(rows))
    }
}

/// Asks before deleting a session; `on_confirm` runs when the person agrees.
pub fn confirm_delete(title: &str, window: &mut Window, cx: &mut gpui_kit::App, on_confirm: impl Fn(&mut Window, &mut gpui_kit::App) + 'static) {
    let description = SharedString::from(format!("\"{title}\" and its history are removed from this computer. This cannot be undone."));
    let on_confirm = std::rc::Rc::new(on_confirm);
    window.open_alert_dialog(cx, move |dialog, _, _| {
        let on_confirm = on_confirm.clone();
        dialog.confirm().title(DELETE_TITLE).description(description.clone()).ok_text(DELETE_CONFIRM).on_ok(move |_, window, cx| {
            on_confirm(window, cx);
            true
        })
    });
}
