//! The keyboard shortcuts of the window: the actions, their keystrokes (listed in the README too) and what each does to
//! the root view. The terminal handles its own keys, so every shortcut except the terminal toggle and the tab switches
//! stands aside while a terminal has the focus.

use gpui_kit::component::notification::Notification;
use gpui_kit::component::WindowExt;
use gpui_kit::prelude::*;
use gpui_kit::{actions, App, Context, Div, KeyBinding, Stateful, Window};

use crate::app::AppView;
use crate::terminal::TOGGLE_KEYSTROKE;

actions!(cucicode_native_shortcuts, [NewChat, CloseTab, NextTab, PreviousTab, FocusComposer, OpenSettings, SearchSessions]);

/// The key context predicate of the shortcuts that do not apply inside the terminal: the terminal view's own context,
/// negated.
pub const OUTSIDE_TERMINAL: &str = "!Terminal";

/// One shortcut as the README lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shortcut {
    pub keystroke: &'static str,
    pub label: &'static str,
    pub in_terminal: bool,
}

impl Shortcut {
    fn context(&self) -> Option<&'static str> {
        (!self.in_terminal).then_some(OUTSIDE_TERMINAL)
    }
}

const NEW_CHAT_KEY: Shortcut = Shortcut { keystroke: "ctrl-n", label: "New chat", in_terminal: false };
const CLOSE_TAB_KEY: Shortcut = Shortcut { keystroke: "ctrl-w", label: "Close the tab", in_terminal: false };
const NEXT_TAB_KEY: Shortcut = Shortcut { keystroke: "ctrl-tab", label: "Next tab", in_terminal: true };
const PREVIOUS_TAB_KEY: Shortcut = Shortcut { keystroke: "ctrl-shift-tab", label: "Previous tab", in_terminal: true };
const FOCUS_COMPOSER_KEY: Shortcut = Shortcut { keystroke: "ctrl-l", label: "Focus the composer", in_terminal: false };
const TOGGLE_TERMINAL_KEY: Shortcut = Shortcut { keystroke: TOGGLE_KEYSTROKE, label: "Show or hide the terminal", in_terminal: true };
const OPEN_SETTINGS_KEY: Shortcut = Shortcut { keystroke: "ctrl-,", label: "Open settings", in_terminal: false };
const SEARCH_SESSIONS_KEY: Shortcut = Shortcut { keystroke: "ctrl-k", label: "Search sessions", in_terminal: false };

/// Every shortcut, in the order the README lists them. Ctrl+PageDown and Ctrl+PageUp switch tabs as well.
pub const SHORTCUTS: [Shortcut; 8] = [NEW_CHAT_KEY, CLOSE_TAB_KEY, NEXT_TAB_KEY, PREVIOUS_TAB_KEY, FOCUS_COMPOSER_KEY, TOGGLE_TERMINAL_KEY, OPEN_SETTINGS_KEY, SEARCH_SESSIONS_KEY];

/// The keystroke of the extra shortcut for the next tab.
pub const NEXT_TAB_PAGE_KEY: &str = "ctrl-pagedown";

/// The keystroke of the extra shortcut for the previous tab.
pub const PREVIOUS_TAB_PAGE_KEY: &str = "ctrl-pageup";

/// The message shown while the screen a shortcut opens is not part of this build.
pub const MISSING_SCREEN_MESSAGE: &str = "This screen is not available in this build yet";

/// Whether the terminal panel was closed between two looks at it, which hands the focus back to the composer.
pub fn terminal_closed(was_visible: bool, is_visible: bool) -> bool {
    was_visible && !is_visible
}

/// Binds every shortcut; the terminal's own toggle is bound by [`crate::terminal::init`].
pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(NEW_CHAT_KEY.keystroke, NewChat, NEW_CHAT_KEY.context()),
        KeyBinding::new(CLOSE_TAB_KEY.keystroke, CloseTab, CLOSE_TAB_KEY.context()),
        KeyBinding::new(NEXT_TAB_KEY.keystroke, NextTab, NEXT_TAB_KEY.context()),
        KeyBinding::new(PREVIOUS_TAB_KEY.keystroke, PreviousTab, PREVIOUS_TAB_KEY.context()),
        KeyBinding::new(NEXT_TAB_PAGE_KEY, NextTab, None),
        KeyBinding::new(PREVIOUS_TAB_PAGE_KEY, PreviousTab, None),
        KeyBinding::new(FOCUS_COMPOSER_KEY.keystroke, FocusComposer, FOCUS_COMPOSER_KEY.context()),
        KeyBinding::new(OPEN_SETTINGS_KEY.keystroke, OpenSettings, OPEN_SETTINGS_KEY.context()),
        KeyBinding::new(SEARCH_SESSIONS_KEY.keystroke, SearchSessions, SEARCH_SESSIONS_KEY.context()),
    ]);
}

/// Connects the shortcuts' actions to the root view's methods.
pub fn handle(root: Stateful<Div>, cx: &mut Context<AppView>) -> Stateful<Div> {
    root.on_action(cx.listener(|app, _: &NewChat, window, cx| app.new_chat(window, cx)))
        .on_action(cx.listener(|app, _: &CloseTab, window, cx| app.close_active_tab(window, cx)))
        .on_action(cx.listener(|app, _: &NextTab, window, cx| app.step_tab(1, window, cx)))
        .on_action(cx.listener(|app, _: &PreviousTab, window, cx| app.step_tab(-1, window, cx)))
        .on_action(cx.listener(|app, _: &FocusComposer, window, cx| app.focus_composer(window, cx)))
        .on_action(cx.listener(|app, _: &OpenSettings, window, cx| app.open_settings(window, cx)))
        .on_action(cx.listener(|app, _: &SearchSessions, window, cx| app.search_sessions(window, cx)))
}

impl AppView {
    /// Closes the tab in front.
    pub fn close_active_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(chat_id) = self.tabs().active().map(|tab| tab.chat_id.clone()) {
            self.close_tab(&chat_id, window, cx);
        }
    }

    /// Brings the tab `delta` places from the one in front forward, wrapping around the ends.
    pub fn step_tab(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(chat_id) = self.tabs().step(delta).map(|tab| tab.chat_id.clone()) {
            self.activate_tab(&chat_id, window, cx);
        }
    }

    /// Puts the cursor in the message box of the chat in front.
    pub fn focus_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(chat) = self.active_chat().cloned() {
            chat.update(cx, |chat, cx| chat.focus_composer(window, cx));
        }
    }

    /// Opens the settings screen.
    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.push_notification(Notification::info(MISSING_SCREEN_MESSAGE), cx);
    }

    /// Puts the cursor in the sessions search box.
    pub fn search_sessions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.push_notification(Notification::info(MISSING_SCREEN_MESSAGE), cx);
    }
}
