//! The Add-ons screen's logic: the reviewed catalog the Tauri app ships (read from the same file), what state each add-on is
//! in, and which `claude plugin` steps turning one on or off takes.

use cucicode_core::claude_cli::{CliScope, PluginAction};
use cucicode_core::toolkit::model::PluginInfo;
use serde_json::Value;

const CATALOG_JSON: &str = include_str!("../../desktop/src/features/addons/catalog.json");
const STYLE_GROUP: &str = "style";

/// One reviewed third-party add-on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Addon {
    pub id: String,
    pub plugin: String,
    pub marketplace: String,
    pub repo: String,
    pub commit: String,
    pub version: String,
    pub is_style: bool,
    pub title: String,
    pub summary: String,
    pub hooks: String,
    pub advice: String,
}

/// A named set of add-ons that are on together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub id: String,
    pub title: String,
    pub summary: String,
    pub enabled: Vec<String>,
}

/// The reviewed add-ons and the profiles over them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Catalog {
    pub addons: Vec<Addon>,
    pub profiles: Vec<Profile>,
}

/// Whether an add-on is installed and on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddonState {
    Missing,
    Off,
    On,
}

impl AddonState {
    /// The words shown beside the add-on.
    pub fn label(self) -> &'static str {
        match self {
            Self::Missing => "not installed",
            Self::Off => "installed, off",
            Self::On => "on",
        }
    }
}

/// One `claude plugin` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub action: PluginAction,
    pub plugin: String,
    pub scope: CliScope,
}

fn text(value: &Value, key: &str) -> String {
    value.get(key).and_then(Value::as_str).unwrap_or_default().to_owned()
}

/// Reads catalog JSON; entries missing an id are skipped.
pub fn parse_catalog(json: &str) -> Catalog {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Catalog::default();
    };
    let addons = root
        .get("addons")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|item| !text(item, "id").is_empty())
                .map(|item| Addon {
                    id: text(item, "id"),
                    plugin: text(item, "plugin"),
                    marketplace: text(item, "marketplace"),
                    repo: text(item, "repo"),
                    commit: text(item, "commit"),
                    version: text(item, "version"),
                    is_style: text(item, "group") == STYLE_GROUP,
                    title: text(item, "title"),
                    summary: text(item, "summary"),
                    hooks: text(item, "hooks"),
                    advice: text(item, "advice"),
                })
                .collect()
        })
        .unwrap_or_default();
    let profiles = root
        .get("profiles")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| Profile {
                    id: text(item, "id"),
                    title: text(item, "title"),
                    summary: text(item, "summary"),
                    enabled: item.get("enabled").and_then(Value::as_array).map(|ids| ids.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default(),
                })
                .collect()
        })
        .unwrap_or_default();
    Catalog { addons, profiles }
}

/// The catalog the Tauri app ships.
pub fn shipped_catalog() -> Catalog {
    parse_catalog(CATALOG_JSON)
}

/// The id `claude plugin` knows an add-on by.
pub fn plugin_id(addon: &Addon) -> String {
    format!("{}@{}", addon.plugin, addon.marketplace)
}

/// The marketplace source pinned to the reviewed commit, so an install gets exactly the code that was checked.
pub fn pinned_source(addon: &Addon) -> String {
    format!("{}#{}", addon.repo, addon.commit)
}

/// The first twelve characters of the pinned commit, as the confirmation shows it.
pub fn short_commit(addon: &Addon) -> String {
    addon.commit.chars().take(12).collect()
}

/// Where an add-on stands among the installed plugins.
pub fn addon_state(addon: &Addon, plugins: &[PluginInfo]) -> AddonState {
    let id = plugin_id(addon);
    let mut matches = plugins.iter().filter(|plugin| plugin.id == id).peekable();
    if matches.peek().is_none() {
        AddonState::Missing
    } else if matches.any(|plugin| plugin.enabled) {
        AddonState::On
    } else {
        AddonState::Off
    }
}

/// What turning one add-on on or off takes: turning a style on turns the other enabled styles off, so only one shapes answers.
pub fn toggle_steps(catalog: &Catalog, addon: &Addon, enable: bool, scope: CliScope, plugins: &[PluginInfo]) -> Vec<Step> {
    let action = if enable { PluginAction::Enable } else { PluginAction::Disable };
    let mut steps = vec![Step { action, plugin: plugin_id(addon), scope }];
    if enable && addon.is_style {
        for other in catalog.addons.iter().filter(|other| other.id != addon.id && other.is_style && addon_state(other, plugins) == AddonState::On) {
            steps.push(Step { action: PluginAction::Disable, plugin: plugin_id(other), scope });
        }
    }
    steps
}

/// What applying a profile takes: installed add-ons outside it go off, those in it go on; missing ones are returned, not installed.
pub fn profile_steps<'a>(catalog: &'a Catalog, profile: &Profile, scope: CliScope, plugins: &[PluginInfo]) -> (Vec<Step>, Vec<&'a Addon>) {
    let mut steps = Vec::new();
    let mut missing = Vec::new();
    for addon in &catalog.addons {
        let wanted = profile.enabled.contains(&addon.id);
        match addon_state(addon, plugins) {
            AddonState::Missing if wanted => missing.push(addon),
            AddonState::Missing => {}
            state => {
                if wanted != (state == AddonState::On) {
                    steps.push(Step { action: if wanted { PluginAction::Enable } else { PluginAction::Disable }, plugin: plugin_id(addon), scope });
                }
            }
        }
    }
    (steps, missing)
}

/// Whether text can be a marketplace source: a GitHub `owner/repo`, a Git URL or a local folder, not an option for the CLI.
pub fn is_plausible_source(source: &str) -> bool {
    let source = source.trim();
    !source.is_empty() && !source.starts_with('-') && !source.contains(char::is_whitespace)
}
