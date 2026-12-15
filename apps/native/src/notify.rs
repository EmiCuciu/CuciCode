//! System notifications for a chat that finished a turn or waits for the person, sent only while the window is not in
//! front. `notice_for` decides; `send` shows a Windows toast, and a click on it comes back through `clicks`.

use std::sync::OnceLock;

use cucicode_agent::events::TimelineEvent;
use gpui_kit::{App, Entity, Window};
use tokio::sync::mpsc;

use crate::chat::ChatView;
use crate::timeline::RunState;

/// The notification's title when a turn ended.
pub const FINISHED_TITLE: &str = "CuciCode: Claude finished";

/// The notification's title when Claude needs an answer.
pub const WAITING_TITLE: &str = "CuciCode: Claude is waiting for you";

/// What a notification says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub title: &'static str,
    pub body: String,
}

/// The notification a chat's change of state calls for, if any. Nothing is sent while the window is in front, or when
/// the state did not change in a way the person cares about: a turn ending, or Claude starting to wait.
pub fn notice_for(before: RunState, after: RunState, window_active: bool, chat_title: &str) -> Option<Notice> {
    if window_active || before == after {
        return None;
    }
    match after {
        RunState::WaitingForYou => Some(Notice { title: WAITING_TITLE, body: chat_title.to_owned() }),
        RunState::Idle => Some(Notice { title: FINISHED_TITLE, body: chat_title.to_owned() }),
        RunState::Running => None,
    }
}

static CLICKED: OnceLock<mpsc::UnboundedSender<()>> = OnceLock::new();

/// The clicks on the notifications this process shows, one `()` per click. Only the first caller receives them.
pub fn clicks() -> mpsc::UnboundedReceiver<()> {
    let (sender, receiver) = mpsc::unbounded_channel();
    CLICKED.set(sender).ok();
    receiver
}

/// Shows the notification without blocking the caller; a failure is logged, never raised.
#[cfg(windows)]
pub fn send(notice: Notice) {
    use tauri_winrt_notification::Toast;
    std::thread::spawn(move || {
        let report_click = |_: Option<String>| {
            if let Some(clicked) = CLICKED.get() {
                clicked.send(()).ok();
            }
            Ok(())
        };
        if let Err(error) = Toast::new(Toast::POWERSHELL_APP_ID).title(notice.title).text1(&notice.body).on_activated(report_click).show() {
            log::warn!("showing a notification failed: {error}");
        }
    });
}

/// Notifications are shown on Windows only.
#[cfg(not(windows))]
pub fn send(notice: Notice) {
    log::debug!("notification not shown on this system: {}", notice.title);
}

/// Hands `event` to `chat` and sends the notification its change of state calls for.
pub fn apply_with_notice(chat: &Entity<ChatView>, event: TimelineEvent, window: &mut Window, cx: &mut App) {
    let before = chat.read(cx).transcript().run_state;
    chat.update(cx, |chat, cx| chat.apply_event(event, window, cx));
    let view = chat.read(cx);
    if let Some(notice) = notice_for(before, view.transcript().run_state, window.is_window_active(), &view.tab_title()) {
        send(notice);
    }
}
