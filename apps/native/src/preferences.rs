//! The settings the native client shares with the Tauri app: CuciCode's user-level settings file (prewarm), Claude Code's
//! user settings (default model, effort and permission mode) and the client's own theme choice, all through `crates/core`.

use std::path::Path;

use cucicode_core::error::AppResult;
use cucicode_core::settings::claude::{self, ResolvedSetting, Scope, SettingsLocations};
use cucicode_core::settings::cucicode::{read_chat_default, read_user_settings, set_user_setting, user_settings_path, ModelPick};
use serde_json::{json, Map, Value};

const CHAT_SECTION: &str = "chat";
const PREWARM_KEY: &str = "prewarm";
const NATIVE_SECTION: &str = "native";
const THEME_KEY: &str = "theme";
const MODEL_SETTING: &str = "model";
const EFFORT_SETTING: &str = "effortLevel";
const OUTPUT_STYLE_SETTING: &str = "outputStyle";
const PERMISSIONS_SETTING: &str = "permissions";
const DEFAULT_MODE_KEY: &str = "defaultMode";
const RESOLVED_MODE_KEY: &str = "permissions.defaultMode";

/// How the window is coloured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeChoice {
    Light,
    #[default]
    Dark,
    System,
}

impl ThemeChoice {
    /// Every choice, in the order the picker lists them.
    pub const ALL: [ThemeChoice; 3] = [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::System];

    /// The word stored in the settings file.
    pub fn as_str(self) -> &'static str {
        match self {
            ThemeChoice::Light => "light",
            ThemeChoice::Dark => "dark",
            ThemeChoice::System => "system",
        }
    }

    /// The word the person reads in the picker.
    pub fn label(self) -> &'static str {
        match self {
            ThemeChoice::Light => "Light",
            ThemeChoice::Dark => "Dark",
            ThemeChoice::System => "Follow the system",
        }
    }

    /// The choice stored under `word`; anything else is the default.
    pub fn parse(word: &str) -> Self {
        Self::ALL.into_iter().find(|choice| choice.as_str() == word).unwrap_or_default()
    }
}

/// The app-wide choices the settings screen edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppPreferences {
    pub prewarm: bool,
    pub theme: ThemeChoice,
}

impl Default for AppPreferences {
    fn default() -> Self {
        Self { prewarm: true, theme: ThemeChoice::default() }
    }
}

/// The preferences in a user settings document; a missing or wrongly typed value is the default.
pub fn preferences_from(document: &Map<String, Value>) -> AppPreferences {
    let defaults = AppPreferences::default();
    let prewarm = document.get(CHAT_SECTION).and_then(|chat| chat.get(PREWARM_KEY)).and_then(Value::as_bool).unwrap_or(defaults.prewarm);
    let theme = document.get(NATIVE_SECTION).and_then(|native| native.get(THEME_KEY)).and_then(Value::as_str).map_or(defaults.theme, ThemeChoice::parse);
    AppPreferences { prewarm, theme }
}

/// Reads the preferences from the user settings file at `path`.
pub fn load_preferences(path: &Path) -> AppResult<AppPreferences> {
    read_user_settings(path).map(|document| preferences_from(&document))
}

fn set_in_section(path: &Path, section: &str, key: &str, value: Value) -> AppResult<()> {
    let mut object = read_user_settings(path)?.get(section).and_then(Value::as_object).cloned().unwrap_or_default();
    object.insert(key.to_owned(), value);
    set_user_setting(path, section, Value::Object(object))
}

/// Stores whether a chat starts its session when its project is selected, where the Tauri app reads it.
pub fn save_prewarm(path: &Path, prewarm: bool) -> AppResult<()> {
    set_in_section(path, CHAT_SECTION, PREWARM_KEY, json!(prewarm))
}

/// Stores the theme under the client's own section of the user settings file.
pub fn save_theme(path: &Path, theme: ThemeChoice) -> AppResult<()> {
    set_in_section(path, NATIVE_SECTION, THEME_KEY, json!(theme.as_str()))
}

/// What a new chat starts with, from Claude Code's settings; `None` leaves the choice to Claude Code.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChatDefaults {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission_mode: Option<String>,
    pub output_style: Option<String>,
    /// The provider and model new chats start with when their project has not chosen one, from CuciCode's own settings.
    pub chat_default: Option<ModelPick>,
}

/// The defaults among Claude Code's resolved settings.
pub fn defaults_from(resolved: &[ResolvedSetting]) -> ChatDefaults {
    let text = |key: &str| resolved.iter().find(|setting| setting.key == key).and_then(|setting| setting.value.as_str()).filter(|value| !value.is_empty()).map(str::to_owned);
    ChatDefaults { model: text(MODEL_SETTING), effort: text(EFFORT_SETTING), permission_mode: text(RESOLVED_MODE_KEY), output_style: text(OUTPUT_STYLE_SETTING), chat_default: None }
}

/// The defaults in force for a project (or for no project), after the user, project and local settings are combined.
pub fn load_defaults(project: Option<&Path>) -> AppResult<ChatDefaults> {
    let mut defaults = claude::resolve_for_project(project).map(|resolved| defaults_from(&resolved))?;
    defaults.chat_default = user_settings_path().and_then(|path| read_chat_default(&path)).ok().flatten();
    Ok(defaults)
}

/// Which default is being stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefaultKind {
    Model,
    Effort,
    PermissionMode,
    OutputStyle,
}

/// Sets (or with `None` clears) one default in Claude Code's user settings, the file the Tauri app writes too.
pub fn save_default(locations: &SettingsLocations, kind: DefaultKind, value: Option<&str>) -> AppResult<()> {
    let stored = value.map(|value| json!(value));
    match kind {
        DefaultKind::Model => claude::set_value(locations, Scope::User, None, MODEL_SETTING, stored),
        DefaultKind::Effort => claude::set_value(locations, Scope::User, None, EFFORT_SETTING, stored),
        DefaultKind::OutputStyle => claude::set_value(locations, Scope::User, None, OUTPUT_STYLE_SETTING, stored),
        DefaultKind::PermissionMode => {
            let files = claude::scope_files(locations, None)?;
            let mut permissions = files.iter().find(|file| file.scope == Scope::User).and_then(|file| file.value.get(PERMISSIONS_SETTING)).and_then(Value::as_object).cloned().unwrap_or_default();
            match stored {
                Some(mode) => {
                    permissions.insert(DEFAULT_MODE_KEY.to_owned(), mode);
                }
                None => {
                    permissions.shift_remove(DEFAULT_MODE_KEY);
                }
            }
            let remaining = (!permissions.is_empty()).then_some(Value::Object(permissions));
            claude::set_value(locations, Scope::User, None, PERMISSIONS_SETTING, remaining)
        }
    }
}
