//! The settings screen: the project list (add, remove, reorder), prewarm, the defaults new chats start with and the theme.
//! Settings are stored where the Tauri app stores them, through `crates/core`, so both apps share them.

use std::collections::BTreeMap;
use std::path::PathBuf;

use cucicode_core::projects::Project;
use cucicode_core::settings::claude::SettingsLocations;
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Disableable, Icon, IconName, IndexPath, Sizable, StyledExt, Theme, ThemeMode, WindowExt};
use gpui_kit::{div, prelude::*, px, Context, Entity, EventEmitter, IntoElement, Render, Window};

use crate::appearance::{install_rust_theme, save_fonts, stored_fonts, Fonts, FONT_CHOICES};
use crate::chat::{Choice, ModelList, PERMISSION_MODES};
use crate::pickers::{style_choices, DEFAULT_EFFORTS};
use crate::preferences::{load_defaults, load_preferences, save_default, save_prewarm, save_theme, AppPreferences, ChatDefaults, DefaultKind, ThemeChoice};
use cucicode_agent::model_catalog::{model_entries, stored_model_groups, CLAUDE_PROVIDER};
use cucicode_agent::opencode::{NIM_KEY_VARIABLE, NIM_MODELS};
use cucicode_core::secrets;
use cucicode_core::settings::cucicode::{read_pipeline_models, user_settings_path, write_chat_default, write_pipeline_model, ModelEntry, ModelGroup, ModelPick};
use gpui_kit::component::input::{Input, InputEvent, InputState};

const CONTENT_WIDTH: f32 = 720.0;
const SELECT_WIDTH: f32 = 240.0;
const MODEL_MENU_WIDTH: f32 = 460.0;
const MODEL_SEARCH_PLACEHOLDER: &str = "Search models";
const PROJECT_LIST_HEIGHT: f32 = 260.0;
const UNSET_LABEL: &str = "Claude Code's choice";
const PIPELINE_UNSET_LABEL: &str = "The plugin's and the project's choice";
const SETTINGS_TITLE: &str = "Settings";
const APPEARANCE_NOTE: &str =
    "Light, dark, or the operating system's choice, and the fonts of the interface and of code. A font must be installed on the system; one that is not falls back to the default.";
const THEME_FONT_LABEL: &str = "Theme default";
const NIM_NOTE: &str = "OpenCode chats offer the NVIDIA NIM models when a key is stored. Kept in the OS keychain.";
const NIM_KEYS_URL: &str = "https://build.nvidia.com/settings/api-keys";
const NIM_REPLACE_PLACEHOLDER: &str = "Enter a new key to replace it";
const NIM_PASTE_PLACEHOLDER: &str = "Paste the key (nvapi-…)";
const NIM_GROUP: &str = "NVIDIA NIM (needs the NVIDIA NIM API key above; in the OpenCode model picker)";
const MODEL_GROUPS: [(&str, &[&str]); 2] = [
    ("Claude (Claude Code subscription)", &["Claude Opus 5.5", "Claude Sonnet 5.5", "Claude Haiku 5.5", "Claude Fable 5.2"]),
    ("OpenCode · free (listed live in the chat's model picker; they change often)", &["Big Pickle and the other free OpenCode models"]),
];
const ABOUT_TITLE: &str = "About CuciCode Native";
const ABOUT_NOTE: &str = "A desktop client for Claude Code drawn on the GPU, on the Rust engine, without Node or a webview. It reads and edits the same files Claude Code uses, so a project behaves the same in a terminal. It works on its own, without the Tauri app.";
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const APP_REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
const PROJECTS_NOTE: &str = "The projects of the sidebar. The Tauri app lists the same ones.";
const PREWARM_NOTE: &str = "Start a project's Claude Code session when the project is selected, so the first message does not wait for it.";
const DEFAULTS_NOTE: &str = "What a new chat starts with. A Claude model, the effort, the permission mode and the output style are stored in Claude Code's user settings, so Claude Code and the Tauri app see them too. An OpenCode or NVIDIA NIM model is kept in CuciCode's settings and starts new chats in OpenCode, unless the project already picked a provider in its chat. The free OpenCode models are the ones the last OpenCode chat listed.";
const PIPELINES_TITLE: &str = "Pipeline models";
const PIPELINES_NOTE: &str = "The provider and model every agent stage of a pipeline runs with, in every project, so a pipeline that ships a ticket can use a strong model and one that reviews a pull request a lighter one. The start form can pick another model for one run. Unset, each stage uses its own model on the project's chat provider. The list shows the pipelines of the selected project's plugin and those already set.";
const NO_PIPELINES_NOTE: &str = "Select a project whose plugin has pipelines to set their models.";

/// What the settings screen asks of the app, or tells it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsEvent {
    AddProject,
    RemoveProject(String),
    MoveProject { id: String, delta: i32 },
    PreferencesChanged(AppPreferences),
    DefaultsChanged(ChatDefaults),
}

/// Applies a theme choice to every window; `System` follows the operating system.
pub fn apply_theme(choice: ThemeChoice, window: &mut Window, cx: &mut gpui_kit::App) {
    match choice {
        ThemeChoice::Light => Theme::change(ThemeMode::Light, Some(window), cx),
        ThemeChoice::Dark => Theme::change(ThemeMode::Dark, Some(window), cx),
        ThemeChoice::System => Theme::sync_system_appearance(Some(window), cx),
    }
}

/// The settings screen.
pub struct SettingsView {
    path: Option<PathBuf>,
    locations: Option<SettingsLocations>,
    projects: Vec<Project>,
    preferences: AppPreferences,
    defaults: ChatDefaults,
    theme_select: Entity<SelectState<Vec<Choice>>>,
    model_select: Entity<SelectState<ModelList>>,
    effort_select: Entity<SelectState<Vec<Choice>>>,
    mode_select: Entity<SelectState<Vec<Choice>>>,
    style_select: Entity<SelectState<Vec<Choice>>>,
    font_select: Entity<SelectState<Vec<Choice>>>,
    code_font_select: Entity<SelectState<Vec<Choice>>>,
    fonts: Fonts,
    nim_key: Entity<InputState>,
    nim_stored: bool,
    styles: Vec<String>,
    model_groups: Vec<ModelGroup>,
    pipelines: Vec<(String, String)>,
    pipeline_selects: Vec<(String, Entity<SelectState<ModelList>>)>,
}

impl EventEmitter<SettingsEvent> for SettingsView {}

fn unset_choice() -> Choice {
    Choice { value: String::new(), title: UNSET_LABEL.into() }
}

fn choices<'a>(values: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<Choice> {
    std::iter::once(unset_choice()).chain(values.into_iter().map(|(value, title)| Choice { value: value.to_owned(), title: title.to_owned().into() })).collect()
}

fn model_choices(unset: &str, entries: &[ModelEntry], current: Option<&ModelPick>) -> Vec<Choice> {
    let mut items: Vec<Choice> = std::iter::once(Choice { value: String::new(), title: unset.to_owned().into() })
        .chain(entries.iter().map(|entry| Choice { value: entry.key.clone(), title: entry.name.clone().into() }))
        .collect();
    if let Some(current) = current.filter(|current| !entries.iter().any(|entry| entry.pick == **current)) {
        items.push(Choice { value: current.key(), title: current.model.clone().unwrap_or_else(|| current.provider.clone()).into() });
    }
    items
}

fn shown_model(defaults: &ChatDefaults) -> Option<ModelPick> {
    defaults.chat_default.clone().or_else(|| defaults.model.clone().map(|model| ModelPick { provider: CLAUDE_PROVIDER.to_owned(), model: Some(model) }))
}

fn picker(items: Vec<Choice>, selected: &str, window: &mut Window, cx: &mut Context<SettingsView>) -> Entity<SelectState<Vec<Choice>>> {
    let index = items.iter().position(|item| item.value == selected).unwrap_or(0);
    cx.new(|cx| SelectState::new(items, Some(IndexPath::new(index)), window, cx))
}

fn model_picker(items: Vec<Choice>, selected: &str, window: &mut Window, cx: &mut Context<SettingsView>) -> Entity<SelectState<ModelList>> {
    let index = items.iter().position(|item| item.value == selected).unwrap_or(0);
    cx.new(|cx| SelectState::new(ModelList::from(items), Some(IndexPath::new(index)), window, cx).searchable(true))
}

impl SettingsView {
    /// The screen over the user settings file at `path` and Claude Code's settings in `locations` (`None` uses the real ones).
    pub fn new(path: Option<PathBuf>, locations: Option<SettingsLocations>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let themes = ThemeChoice::ALL.iter().map(|choice| Choice { value: choice.as_str().to_owned(), title: choice.label().into() }).collect();
        let theme_select = picker(themes, ThemeChoice::default().as_str(), window, cx);
        let model_groups = stored_model_groups();
        let model_select = model_picker(model_choices(UNSET_LABEL, &model_entries(&model_groups), None), "", window, cx);
        let effort_select = picker(choices(DEFAULT_EFFORTS.iter().map(|effort| (*effort, *effort))), "", window, cx);
        let mode_select = picker(choices(PERMISSION_MODES.iter().copied()), "", window, cx);
        let styles = style_choices(None, None);
        let style_select = picker(choices(styles.iter().map(|style| (style.as_str(), style.as_str()))), "", window, cx);
        let nim_stored = secrets::names().unwrap_or_default().iter().any(|name| name == NIM_KEY_VARIABLE);
        let nim_key = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(if nim_stored { NIM_REPLACE_PLACEHOLDER } else { NIM_PASTE_PLACEHOLDER }));
        cx.subscribe_in(&nim_key, window, |view: &mut Self, _, event: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = event {
                view.save_nim_key(window, cx);
            }
        })
        .detach();
        let fonts = stored_fonts();
        let font_choices = || {
            std::iter::once(Choice { value: String::new(), title: THEME_FONT_LABEL.into() })
                .chain(FONT_CHOICES.iter().map(|name| Choice { value: (*name).to_owned(), title: (*name).into() }))
                .collect::<Vec<_>>()
        };
        let font_select = picker(font_choices(), fonts.ui.as_deref().unwrap_or_default(), window, cx);
        let code_font_select = picker(font_choices(), fonts.code.as_deref().unwrap_or_default(), window, cx);
        for (code, select) in [(false, &font_select), (true, &code_font_select)] {
            cx.subscribe_in(select, window, move |view: &mut Self, _, event: &SelectEvent<Vec<Choice>>, window, cx| {
                if let SelectEvent::Confirm(Some(value)) = event {
                    view.set_font(code, value.clone(), window, cx);
                }
            })
            .detach();
        }
        cx.subscribe_in(&theme_select, window, |view: &mut Self, _, event: &SelectEvent<Vec<Choice>>, window, cx| {
            if let SelectEvent::Confirm(Some(value)) = event {
                view.set_theme(ThemeChoice::parse(value), window, cx);
            }
        })
        .detach();
        cx.subscribe_in(&model_select, window, |view: &mut Self, _, event: &SelectEvent<ModelList>, window, cx| {
            if let SelectEvent::Confirm(Some(value)) = event {
                view.set_model_default(value, window, cx);
            }
        })
        .detach();
        for (kind, select) in [(DefaultKind::Effort, &effort_select), (DefaultKind::PermissionMode, &mode_select), (DefaultKind::OutputStyle, &style_select)] {
            cx.subscribe_in(select, window, move |view: &mut Self, _, event: &SelectEvent<Vec<Choice>>, window, cx| {
                if let SelectEvent::Confirm(Some(value)) = event {
                    view.set_default(kind, value.clone(), window, cx);
                }
            })
            .detach();
        }
        Self {
            path,
            locations,
            projects: Vec::new(),
            preferences: AppPreferences::default(),
            defaults: ChatDefaults::default(),
            theme_select,
            model_select,
            effort_select,
            mode_select,
            style_select,
            font_select,
            code_font_select,
            fonts,
            nim_key,
            nim_stored,
            styles,
            model_groups,
            pipelines: Vec::new(),
            pipeline_selects: Vec::new(),
        }
    }

    /// The preferences shown.
    pub fn preferences(&self) -> AppPreferences {
        self.preferences
    }

    /// The defaults shown.
    pub fn defaults(&self) -> &ChatDefaults {
        &self.defaults
    }

    /// Shows the projects of the sidebar.
    pub fn set_projects(&mut self, projects: Vec<Project>, cx: &mut Context<Self>) {
        self.projects = projects;
        cx.notify();
    }

    /// Reads the stored preferences and defaults off the UI thread and shows them.
    pub fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.path.clone();
        cx.spawn_in(window, async move |this, cx| {
            let loaded = cx
                .background_spawn(async move {
                    let preferences = match &path {
                        Some(path) => load_preferences(path)?,
                        None => AppPreferences::default(),
                    };
                    let defaults = load_defaults(None)?;
                    Ok::<_, cucicode_core::error::AppError>((preferences, defaults))
                })
                .await;
            this.update_in(cx, |view, window, cx| match loaded {
                Ok((preferences, defaults)) => view.show(preferences, defaults, window, cx),
                Err(error) => view.fail("Reading the settings", error.to_string(), window, cx),
            })
            .ok();
        })
        .detach();
    }

    /// Offers `styles` (those a chat reported, plugin styles included) as output style defaults, keeping the stored one.
    pub fn offer_styles(&mut self, styles: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.defaults.output_style.clone();
        let mut offered = styles;
        if let Some(current) = &current {
            if !offered.contains(current) {
                offered.push(current.clone());
            }
        }
        self.styles.clone_from(&offered);
        let items = choices(offered.iter().map(|style| (style.as_str(), style.as_str())));
        self.style_select.update(cx, |select, cx| {
            select.set_items(items, window, cx);
            select.set_selected_value(&current.unwrap_or_default(), window, cx);
        });
    }

    /// Shows values that were read elsewhere.
    pub fn show(&mut self, preferences: AppPreferences, defaults: ChatDefaults, window: &mut Window, cx: &mut Context<Self>) {
        self.preferences = preferences;
        self.defaults = defaults.clone();
        let select = |state: &Entity<SelectState<Vec<Choice>>>, value: &str, window: &mut Window, cx: &mut Context<Self>| {
            state.update(cx, |state, cx| state.set_selected_value(&value.to_owned(), window, cx));
        };
        select(&self.theme_select, preferences.theme.as_str(), window, cx);
        self.offer_models(window, cx);
        select(&self.effort_select, defaults.effort.as_deref().unwrap_or_default(), window, cx);
        select(&self.mode_select, defaults.permission_mode.as_deref().unwrap_or_default(), window, cx);
        self.offer_styles(self.styles.clone(), window, cx);
        cx.notify();
    }

    fn offer_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = shown_model(&self.defaults);
        let items = model_choices(UNSET_LABEL, &model_entries(&self.model_groups), current.as_ref());
        let selected = current.map(|pick| pick.key()).unwrap_or_default();
        self.model_select.update(cx, |select, cx| {
            select.set_items(ModelList::from(items), window, cx);
            select.set_selected_value(&selected, window, cx);
        });
    }

    /// Lists `pipelines` (name and title) with a model picker each, beside those that already have a model stored, and
    /// reads the stored models off the UI thread.
    pub fn set_pipelines(&mut self, pipelines: Vec<(String, String)>, window: &mut Window, cx: &mut Context<Self>) {
        self.pipelines = pipelines;
        cx.spawn_in(window, async move |this, cx| {
            let loaded = cx.background_spawn(async move { (stored_model_groups(), user_settings_path().and_then(|path| read_pipeline_models(&path))) }).await;
            this.update_in(cx, |view, window, cx| {
                let (groups, stored) = loaded;
                view.model_groups = groups;
                match stored {
                    Ok(stored) => view.show_pipelines(&stored, window, cx),
                    Err(error) => view.fail("Reading the pipeline models", error.to_string(), window, cx),
                }
                view.offer_models(window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn show_pipelines(&mut self, stored: &BTreeMap<String, ModelPick>, window: &mut Window, cx: &mut Context<Self>) {
        let mut listed = self.pipelines.clone();
        for name in stored.keys() {
            if !listed.iter().any(|(listed_name, _)| listed_name == name) {
                listed.push((name.clone(), name.clone()));
            }
        }
        self.pipelines = listed;
        let entries = model_entries(&self.model_groups);
        self.pipeline_selects = self
            .pipelines
            .iter()
            .map(|(name, _)| {
                let current = stored.get(name);
                let select = model_picker(model_choices(PIPELINE_UNSET_LABEL, &entries, current), &current.map(ModelPick::key).unwrap_or_default(), window, cx);
                let pipeline = name.clone();
                cx.subscribe_in(&select, window, move |view: &mut Self, _, event: &SelectEvent<ModelList>, window, cx| {
                    if let SelectEvent::Confirm(Some(value)) = event {
                        view.set_pipeline_model(&pipeline, value, window, cx);
                    }
                })
                .detach();
                (name.clone(), select)
            })
            .collect();
        cx.notify();
    }

    /// Stores the model a pipeline runs with; an empty value goes back to the plugin's and the project's choice.
    pub fn set_pipeline_model(&mut self, pipeline: &str, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        let pick = ModelPick::from_key(value);
        let pipeline = pipeline.to_owned();
        self.store("Saving the pipeline model", move || write_pipeline_model(&user_settings_path()?, &pipeline, pick.as_ref()), window, cx);
    }

    /// Stores the model new chats start with: a Claude model in Claude Code's settings, an OpenCode one in CuciCode's;
    /// an empty value goes back to Claude Code's own choice.
    pub fn set_model_default(&mut self, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        let pick = ModelPick::from_key(value);
        if pick == shown_model(&self.defaults) {
            return;
        }
        let opencode = pick.clone().filter(|pick| pick.provider != CLAUDE_PROVIDER);
        let claude_model = match &pick {
            Some(pick) if pick.provider == CLAUDE_PROVIDER => pick.model.clone(),
            Some(_) => self.defaults.model.clone(),
            None => None,
        };
        self.defaults.chat_default.clone_from(&opencode);
        self.store("Saving the default chat model", move || write_chat_default(&user_settings_path()?, opencode.as_ref()), window, cx);
        self.set_default(DefaultKind::Model, claude_model.unwrap_or_default(), window, cx);
        cx.emit(SettingsEvent::DefaultsChanged(self.defaults.clone()));
    }

    fn fail(&mut self, doing: &str, error: String, window: &mut Window, cx: &mut Context<Self>) {
        log::warn!("{doing} failed: {error}");
        window.push_notification(Notification::error(format!("{doing}: {error}")), cx);
    }

    fn store(&mut self, doing: &'static str, work: impl FnOnce() -> Result<(), cucicode_core::error::AppError> + Send + 'static, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let stored = cx.background_spawn(async move { work() }).await;
            this.update_in(cx, |view, window, cx| {
                if let Err(error) = stored {
                    view.fail(doing, error.to_string(), window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Turns prewarm on or off and stores it.
    pub fn set_prewarm(&mut self, prewarm: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.preferences.prewarm = prewarm;
        cx.emit(SettingsEvent::PreferencesChanged(self.preferences));
        if let Some(path) = self.path.clone() {
            self.store("Saving the prewarm setting", move || save_prewarm(&path, prewarm), window, cx);
        }
        cx.notify();
    }

    /// Switches the theme, shows it at once and stores it.
    pub fn set_theme(&mut self, theme: ThemeChoice, window: &mut Window, cx: &mut Context<Self>) {
        if self.preferences.theme == theme {
            return;
        }
        self.preferences.theme = theme;
        apply_theme(theme, window, cx);
        cx.emit(SettingsEvent::PreferencesChanged(self.preferences));
        if let Some(path) = self.path.clone() {
            self.store("Saving the theme", move || save_theme(&path, theme), window, cx);
        }
        cx.notify();
    }

    /// Switches the interface font (`code` false) or the code font, shows it at once and stores it; an empty name goes
    /// back to the theme's own font.
    pub fn set_font(&mut self, code: bool, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = Some(name).filter(|name| !name.is_empty());
        if code {
            self.fonts.code = chosen;
        } else {
            self.fonts.ui = chosen;
        }
        install_rust_theme(cx, &self.fonts);
        apply_theme(self.preferences.theme, window, cx);
        if let Some(path) = self.path.clone() {
            let fonts = self.fonts.clone();
            self.store("Saving the font", move || save_fonts(&path, &fonts), window, cx);
        }
        cx.notify();
    }

    /// Stores the NVIDIA NIM API key typed in the box in the OS keychain, for OpenCode chats.
    pub fn save_nim_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.nim_key.read(cx).value().trim().to_owned();
        if value.is_empty() {
            return;
        }
        self.nim_key.update(cx, |input, cx| input.set_value(String::new(), window, cx));
        self.nim_stored = true;
        self.store("Saving the NVIDIA NIM key", move || secrets::set(NIM_KEY_VARIABLE, &value), window, cx);
        cx.notify();
    }

    /// Removes the stored NVIDIA NIM API key.
    pub fn remove_nim_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.nim_stored = false;
        self.store("Removing the NVIDIA NIM key", || secrets::delete(NIM_KEY_VARIABLE), window, cx);
        cx.notify();
    }

    /// Stores one default; an empty value goes back to Claude Code's own choice.
    pub fn set_default(&mut self, kind: DefaultKind, value: String, window: &mut Window, cx: &mut Context<Self>) {
        let value = Some(value).filter(|value| !value.is_empty());
        let slot = match kind {
            DefaultKind::Model => &mut self.defaults.model,
            DefaultKind::Effort => &mut self.defaults.effort,
            DefaultKind::PermissionMode => &mut self.defaults.permission_mode,
            DefaultKind::OutputStyle => &mut self.defaults.output_style,
        };
        if *slot == value {
            return;
        }
        slot.clone_from(&value);
        cx.emit(SettingsEvent::DefaultsChanged(self.defaults.clone()));
        let own = self.locations.as_ref().map(|locations| SettingsLocations {
            config_dir: locations.config_dir.clone(),
            managed_dir: locations.managed_dir.clone(),
            read_os_policy: locations.read_os_policy,
        });
        self.store(
            "Saving the default",
            move || {
                let locations = match own {
                    Some(locations) => locations,
                    None => SettingsLocations::system()?,
                };
                save_default(&locations, kind, value.as_deref())
            },
            window,
            cx,
        );
    }

    fn project_rows(&self, cx: &mut Context<Self>) -> Vec<impl IntoElement> {
        let theme = cx.theme();
        let (border, muted) = (theme.border, theme.muted_foreground);
        let last = self.projects.len().saturating_sub(1);
        self.projects
            .iter()
            .enumerate()
            .map(|(index, project)| {
                let (up_id, down_id, remove_id) = (project.id.clone(), project.id.clone(), project.id.clone());
                h_flex()
                    .id(("settings-project", index))
                    .test_support()
                    .gap_2()
                    .items_center()
                    .px_2()
                    .py_1()
                    .border_b_1()
                    .border_color(border)
                    .child(Icon::new(IconName::Folder).small())
                    .child(v_flex().flex_1().min_w_0().child(div().text_sm().truncate().child(project.name.clone())).child(div().text_xs().truncate().text_color(muted).child(project.path.clone())))
                    .child(
                        Button::new(("project-up", index))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::ArrowUp))
                            .disabled(index == 0)
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(SettingsEvent::MoveProject { id: up_id.clone(), delta: -1 }))),
                    )
                    .child(
                        Button::new(("project-down", index))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::ArrowDown))
                            .disabled(index == last)
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(SettingsEvent::MoveProject { id: down_id.clone(), delta: 1 }))),
                    )
                    .child(
                        Button::new(("project-remove", index))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::Delete))
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(SettingsEvent::RemoveProject(remove_id.clone())))),
                    )
            })
            .collect()
    }
}

fn section(title: &'static str, note: &'static str, muted: gpui_kit::Hsla) -> gpui_kit::Div {
    v_flex().gap_1().child(div().font_semibold().child(title)).child(div().text_sm().text_color(muted).child(note))
}

fn labelled(label: &'static str, control: impl IntoElement) -> impl IntoElement {
    h_flex().gap_3().items_center().child(div().w(px(160.0)).text_sm().child(label)).child(control)
}

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, border, muted) = (theme.background, theme.border, theme.muted_foreground);
        let rows = self.project_rows(cx);
        let prewarm = self.preferences.prewarm;
        let projects = v_flex()
            .gap_2()
            .child(section("Projects", PROJECTS_NOTE, muted))
            .child(
                v_flex()
                    .id("settings-projects")
                    .max_h(px(PROJECT_LIST_HEIGHT))
                    .overflow_y_scroll()
                    .on_scroll(|_, _, cx| cx.stop_propagation())
                    .rounded_md()
                    .border_1()
                    .border_color(border)
                    .children(rows),
            )
            .child(Button::new("settings-add-project").small().icon(Icon::new(IconName::Plus)).label("Add project").on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::AddProject))));
        let chat = v_flex().gap_2().child(section("Chats", PREWARM_NOTE, muted)).child(labelled(
            "Prewarm",
            Switch::new("settings-prewarm").checked(prewarm).accessibility_label("Prewarm").on_change(cx.listener(|view, checked: &bool, window, cx| view.set_prewarm(*checked, window, cx))),
        ));
        let select = |state: &Entity<SelectState<Vec<Choice>>>, id: &'static str| Select::new(state).id(id).small().w(px(SELECT_WIDTH)).menu_width(px(SELECT_WIDTH));
        let model_select = |state: &Entity<SelectState<ModelList>>, id: &'static str| Select::new(state).id(id).small().w(px(SELECT_WIDTH)).search_placeholder(MODEL_SEARCH_PLACEHOLDER).menu_width(px(MODEL_MENU_WIDTH));
        let defaults = v_flex()
            .gap_2()
            .child(section("Defaults", DEFAULTS_NOTE, muted))
            .child(labelled("Model", model_select(&self.model_select, "settings-model")))
            .child(labelled("Effort", select(&self.effort_select, "settings-effort")))
            .child(labelled("Permission mode", select(&self.mode_select, "settings-mode")))
            .child(labelled("Output style", select(&self.style_select, "settings-output-style")));
        let pipeline_rows = self.pipeline_selects.iter().enumerate().map(|(index, (name, state))| {
            let title = self.pipelines.iter().find(|(listed, _)| listed == name).map_or_else(|| name.clone(), |(_, title)| title.clone());
            h_flex()
                .gap_3()
                .items_center()
                .child(div().w(px(160.0)).text_sm().truncate().child(title))
                .child(Select::new(state).id(("settings-pipeline-model", index)).small().search_placeholder(MODEL_SEARCH_PLACEHOLDER).w(px(SELECT_WIDTH)).menu_width(px(MODEL_MENU_WIDTH)))
        });
        let pipelines = v_flex()
            .gap_2()
            .child(section(PIPELINES_TITLE, PIPELINES_NOTE, muted))
            .when(self.pipeline_selects.is_empty(), |column| column.child(div().text_sm().text_color(muted).child(NO_PIPELINES_NOTE)))
            .children(pipeline_rows);
        let look = v_flex()
            .gap_2()
            .child(section("Appearance", APPEARANCE_NOTE, muted))
            .child(labelled("Theme", select(&self.theme_select, "settings-theme")))
            .child(labelled("Font", select(&self.font_select, "settings-font")))
            .child(labelled("Code font", select(&self.code_font_select, "settings-code-font")));
        let nim_status = if self.nim_stored { "set" } else { "not set" };
        let providers = v_flex().gap_2().child(section("Model providers", NIM_NOTE, muted)).child(labelled(
            "NVIDIA NIM API key",
            h_flex()
                .gap_2()
                .child(div().w(px(SELECT_WIDTH)).child(Input::new(&self.nim_key).small()))
                .child(Button::new("settings-nim-save").small().label("Save").on_click(cx.listener(|view, _, window, cx| view.save_nim_key(window, cx))))
                .when(self.nim_stored, |row| row.child(Button::new("settings-nim-remove").small().ghost().label("Remove").on_click(cx.listener(|view, _, window, cx| view.remove_nim_key(window, cx)))))
                .child(div().text_xs().text_color(muted).child(nim_status))
                .child(Button::new("settings-nim-link").small().ghost().label("where to get it").on_click(|_, _, cx| cx.open_url(NIM_KEYS_URL))),
        ));
        let models = MODEL_GROUPS.iter().map(|(group, names)| v_flex().gap_0p5().child(div().text_sm().font_semibold().child(*group)).child(div().text_sm().text_color(muted).child(names.join(", "))));
        let nim_models = NIM_MODELS.iter().map(|(id, name)| format!("{name} ({id})")).collect::<Vec<_>>().join(", ");
        let about = v_flex()
            .gap_2()
            .child(section(ABOUT_TITLE, ABOUT_NOTE, muted))
            .child(div().font_semibold().child("Models"))
            .children(models)
            .child(v_flex().gap_0p5().child(div().text_sm().font_semibold().child(NIM_GROUP)).child(div().text_sm().text_color(muted).child(nim_models)))
            .child(labelled("Version", div().id("settings-version").text_sm().child(APP_VERSION)))
            .child(labelled("Source", Button::new("settings-repository").small().ghost().label(APP_REPOSITORY).on_click(|_, _, cx| cx.open_url(APP_REPOSITORY))));
        div().id("settings").size_full().bg(background).overflow_y_scroll().flex().flex_col().items_center().child(
            v_flex()
                .flex_shrink_0()
                .w_full()
                .max_w(px(CONTENT_WIDTH))
                .gap_6()
                .p_6()
                .child(div().text_xl().font_semibold().child(SETTINGS_TITLE))
                .child(projects)
                .child(chat)
                .child(defaults)
                .child(pipelines)
                .child(look)
                .child(providers)
                .child(about),
        )
    }
}

/// The gear icon of the sidebar entry.
pub fn gear_icon() -> Icon {
    Icon::new(AssetIcon::Settings)
}
