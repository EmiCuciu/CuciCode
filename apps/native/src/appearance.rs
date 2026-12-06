//! Light or dark: the choice the settings file stores under `native.theme` (`light`, `dark` or `system`), and the
//! operating system's appearance when there is none. It reads the same setting the Settings screen writes, so
//! the two stay compatible.

use cucicode_core::settings::cucicode::{read_user_settings, user_settings_path};
use std::rc::Rc;

use gpui_kit::component::{Theme, ThemeConfig, ThemeMode, ThemeSet};
use gpui_kit::{App, Window};
use serde_json::{Map, Value};

const NATIVE_SECTION: &str = "native";
const THEME_KEY: &str = "theme";
const RUST_THEME: &str = include_str!("../themes/rust.json");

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

/// The light and dark palettes of the app's own rust-toned theme, or `None` when the bundled file does not hold both.
pub fn rust_palettes() -> Option<(ThemeConfig, ThemeConfig)> {
    let set = serde_json::from_str::<ThemeSet>(RUST_THEME).map_err(|error| log::error!("the bundled theme could not be read: {error}")).ok()?;
    let (mut light, mut dark) = (None, None);
    for theme in set.themes {
        if theme.mode.is_dark() {
            dark = Some(theme);
        } else {
            light = Some(theme);
        }
    }
    light.zip(dark)
}

/// Makes the rust-toned palettes the ones light and dark mode use; the library's neutral ones stay when they cannot be read.
pub fn install_rust_theme(cx: &mut App) {
    if let Some((light, dark)) = rust_palettes() {
        Theme::update(cx, |theme| {
            theme.light_theme = Rc::new(light);
            theme.dark_theme = Rc::new(dark);
        });
    }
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
