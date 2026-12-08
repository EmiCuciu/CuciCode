//! Light or dark: the choice the settings file stores under `native.theme` (`light`, `dark` or `system`), and the
//! operating system's appearance when there is none. It reads the same setting the Settings screen writes, so
//! the two stay compatible.

use cucicode_core::error::AppResult;
use cucicode_core::settings::cucicode::{read_user_settings, set_user_setting, user_settings_path};
use std::path::Path;
use std::rc::Rc;

use gpui_kit::component::{Theme, ThemeConfig, ThemeMode, ThemeSet};
use gpui_kit::{App, Window};
use serde_json::{Map, Value};

const NATIVE_SECTION: &str = "native";
const THEME_KEY: &str = "theme";
const RUST_THEME: &str = include_str!("../themes/rust.json");
const FONT_KEY: &str = "font";
const CODE_FONT_KEY: &str = "codeFont";

/// The fonts the settings screen offers for the interface and for code; the font must be installed on the system.
pub const FONT_CHOICES: [&str; 16] = [
    "Adwaita Sans",
    "Adwaita Mono",
    "Inter",
    "Segoe UI",
    "Ubuntu",
    "Noto Sans",
    "Cascadia Code",
    "Cascadia Mono",
    "JetBrains Mono",
    "Fira Code",
    "Iosevka",
    "Ubuntu Mono",
    "Consolas",
    "JetBrainsMono Nerd Font",
    "FiraCode Nerd Font",
    "CaskaydiaCove Nerd Font",
];

/// The fonts chosen for the interface and for code; `None` keeps the theme's own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fonts {
    pub ui: Option<String>,
    pub code: Option<String>,
}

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

fn font_named(document: &Map<String, Value>, key: &str) -> Option<String> {
    document.get(NATIVE_SECTION).and_then(|native| native.get(key)).and_then(Value::as_str).map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned)
}

/// The fonts in a user settings document, stored under `native.font` and `native.codeFont`.
pub fn fonts_from(document: &Map<String, Value>) -> Fonts {
    Fonts { ui: font_named(document, FONT_KEY), code: font_named(document, CODE_FONT_KEY) }
}

/// The stored fonts; an unreadable settings file keeps the theme's.
pub fn stored_fonts() -> Fonts {
    user_settings_path().and_then(|path| read_user_settings(&path)).map(|document| fonts_from(&document)).unwrap_or_default()
}

/// Stores the fonts in the client's own section of the user settings file at `path`.
pub fn save_fonts(path: &Path, fonts: &Fonts) -> AppResult<()> {
    let mut native = read_user_settings(path)?.get(NATIVE_SECTION).and_then(Value::as_object).cloned().unwrap_or_default();
    for (key, value) in [(FONT_KEY, &fonts.ui), (CODE_FONT_KEY, &fonts.code)] {
        match value {
            Some(name) => native.insert(key.to_owned(), Value::String(name.clone())),
            None => native.shift_remove(key),
        };
    }
    set_user_setting(path, NATIVE_SECTION, Value::Object(native))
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

fn with_fonts(mut config: ThemeConfig, fonts: &Fonts) -> ThemeConfig {
    if let Some(ui) = &fonts.ui {
        config.font_family = Some(ui.clone().into());
    }
    if let Some(code) = &fonts.code {
        config.mono_font_family = Some(code.clone().into());
    }
    config
}

/// Makes the rust-toned palettes, with `fonts`, the ones light and dark mode use; the library's neutral ones stay when
/// they cannot be read. Takes effect at the next [`apply`].
pub fn install_rust_theme(cx: &mut App, fonts: &Fonts) {
    if let Some((light, dark)) = rust_palettes() {
        Theme::update(cx, |theme| {
            theme.light_theme = Rc::new(with_fonts(light, fonts));
            theme.dark_theme = Rc::new(with_fonts(dark, fonts));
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
