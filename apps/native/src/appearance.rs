//! Light or dark: the choice the settings file stores under `native.theme` (`light`, `dark` or `system`), and the
//! operating system's appearance when there is none. It reads the same setting the Settings screen writes, so
//! the two stay compatible.

use cucicode_core::settings::cucicode::{read_user_settings, user_settings_path};
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Window};
use serde_json::{Map, Value};

const NATIVE_SECTION: &str = "native";
const THEME_KEY: &str = "theme";

/// How the window is coloured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeChoice {
    Light,
    Dark,
    #[default]
    System,
}

impl ThemeChoice {
    /// The choice a settings word names; anything else follows the system.
    pub fn parse(word: &str) -> Self {
        match word {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::System,
        }
    }
}

/// The theme choice in a user settings document; a missing or wrongly typed value follows the system.
pub fn choice_from(document: &Map<String, Value>) -> ThemeChoice {
    document.get(NATIVE_SECTION).and_then(|native| native.get(THEME_KEY)).and_then(Value::as_str).map_or_else(ThemeChoice::default, ThemeChoice::parse)
}

/// The stored choice; an unreadable settings file follows the system.
pub fn stored_choice() -> ThemeChoice {
    user_settings_path().and_then(|path| read_user_settings(&path)).map(|document| choice_from(&document)).unwrap_or_default()
}

/// Colours the app (and `window`, when there is one) as `choice` says.
pub fn apply(choice: ThemeChoice, window: Option<&mut Window>, cx: &mut App) {
    match choice {
        ThemeChoice::Light => Theme::change(ThemeMode::Light, window, cx),
        ThemeChoice::Dark => Theme::change(ThemeMode::Dark, window, cx),
        ThemeChoice::System => Theme::sync_system_appearance(window, cx),
    }
}

/// Follows the operating system when it switches between light and dark, as long as the stored choice is to follow it.
pub fn follow_system(window: &mut Window) {
    window
        .observe_window_appearance(|window, cx| {
            if stored_choice() == ThemeChoice::System {
                apply(ThemeChoice::System, Some(window), cx);
            }
        })
        .detach();
}
