//! The settings screen: the project list (add, remove, reorder), prewarm, the defaults new chats start with and the theme.
//! Settings are stored where the Tauri app stores them, through `crates/core`, so both apps share them.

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

use crate::chat::{Choice, PERMISSION_MODES};
use crate::pickers::{style_choices, DEFAULT_EFFORTS};
use crate::preferences::{load_defaults, load_preferences, save_default, save_prewarm, save_theme, AppPreferences, ChatDefaults, DefaultKind, ThemeChoice};

const CONTENT_WIDTH: f32 = 720.0;
const SELECT_WIDTH: f32 = 240.0;
const PROJECT_LIST_HEIGHT: f32 = 260.0;
const UNSET_LABEL: &str = "Claude Code's choice";
const MODEL_ALIASES: [&str; 5] = ["default", "sonnet", "opus", "haiku", "opusplan"];
const SETTINGS_TITLE: &str = "Settings";
const ABOUT_TITLE: &str = "About CuciCode Native";
const ABOUT_NOTE: &str = "A desktop client for Claude Code drawn on the GPU, on the Rust engine, without Node or a webview. It reads and edits the same files Claude Code uses, so a project behaves the same in a terminal. It works on its own, without the Tauri app.";
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const APP_REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
const PROJECTS_NOTE: &str = "The projects of the sidebar. The Tauri app lists the same ones.";
const PREWARM_NOTE: &str = "Start a project's Claude Code session when the project is selected, so the first message does not wait for it.";
const DEFAULTS_NOTE: &str = "What a new chat starts with. They are stored in Claude Code's user settings, so Claude Code and the Tauri app see them too.";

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
    model_select: Entity<SelectState<Vec<Choice>>>,
    effort_select: Entity<SelectState<Vec<Choice>>>,
    mode_select: Entity<SelectState<Vec<Choice>>>,
    style_select: Entity<SelectState<Vec<Choice>>>,
    styles: Vec<String>,
}

impl EventEmitter<SettingsEvent> for SettingsView {}

fn unset_choice() -> Choice {
    Choice { value: String::new(), title: UNSET_LABEL.into() }
}

fn choices<'a>(values: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<Choice> {
    std::iter::once(unset_choice()).chain(values.into_iter().map(|(value, title)| Choice { value: value.to_owned(), title: title.to_owned().into() })).collect()
}

fn picker(items: Vec<Choice>, selected: &str, window: &mut Window, cx: &mut Context<SettingsView>) -> Entity<SelectState<Vec<Choice>>> {
    let index = items.iter().position(|item| item.value == selected).unwrap_or(0);
    cx.new(|cx| SelectState::new(items, Some(IndexPath::new(index)), window, cx))
}

impl SettingsView {
    /// The screen over the user settings file at `path` and Claude Code's settings in `locations` (`None` uses the real ones).
    pub fn new(path: Option<PathBuf>, locations: Option<SettingsLocations>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let themes = ThemeChoice::ALL.iter().map(|choice| Choice { value: choice.as_str().to_owned(), title: choice.label().into() }).collect();
        let theme_select = picker(themes, ThemeChoice::default().as_str(), window, cx);
        let model_select = picker(choices(MODEL_ALIASES.iter().map(|alias| (*alias, *alias))), "", window, cx);
        let effort_select = picker(choices(DEFAULT_EFFORTS.iter().map(|effort| (*effort, *effort))), "", window, cx);
        let mode_select = picker(choices(PERMISSION_MODES.iter().copied()), "", window, cx);
        let styles = style_choices(None, None);
        let style_select = picker(choices(styles.iter().map(|style| (style.as_str(), style.as_str()))), "", window, cx);
        cx.subscribe_in(&theme_select, window, |view: &mut Self, _, event: &SelectEvent<Vec<Choice>>, window, cx| {
            if let SelectEvent::Confirm(Some(value)) = event {
                view.set_theme(ThemeChoice::parse(value), window, cx);
            }
        })
        .detach();
        for (kind, select) in [(DefaultKind::Model, &model_select), (DefaultKind::Effort, &effort_select), (DefaultKind::PermissionMode, &mode_select), (DefaultKind::OutputStyle, &style_select)] {
            cx.subscribe_in(select, window, move |view: &mut Self, _, event: &SelectEvent<Vec<Choice>>, window, cx| {
                if let SelectEvent::Confirm(Some(value)) = event {
                    view.set_default(kind, value.clone(), window, cx);
                }
            })
            .detach();
        }
        Self { path, locations, projects: Vec::new(), preferences: AppPreferences::default(), defaults: ChatDefaults::default(), theme_select, model_select, effort_select, mode_select, style_select, styles }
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
        select(&self.model_select, defaults.model.as_deref().unwrap_or_default(), window, cx);
        select(&self.effort_select, defaults.effort.as_deref().unwrap_or_default(), window, cx);
        select(&self.mode_select, defaults.permission_mode.as_deref().unwrap_or_default(), window, cx);
        self.offer_styles(self.styles.clone(), window, cx);
        cx.notify();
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
            .child(v_flex().id("settings-projects").max_h(px(PROJECT_LIST_HEIGHT)).overflow_y_scroll().on_scroll(|_, _, cx| cx.stop_propagation()).rounded_md().border_1().border_color(border).children(rows))
            .child(Button::new("settings-add-project").small().icon(Icon::new(IconName::Plus)).label("Add project").on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::AddProject))));
        let chat = v_flex().gap_2().child(section("Chats", PREWARM_NOTE, muted)).child(labelled(
            "Prewarm",
            Switch::new("settings-prewarm").checked(prewarm).accessibility_label("Prewarm").on_change(cx.listener(|view, checked: &bool, window, cx| view.set_prewarm(*checked, window, cx))),
        ));
        let select = |state: &Entity<SelectState<Vec<Choice>>>, id: &'static str| Select::new(state).id(id).small().w(px(SELECT_WIDTH)).menu_width(px(SELECT_WIDTH));
        let defaults = v_flex()
            .gap_2()
            .child(section("Defaults", DEFAULTS_NOTE, muted))
            .child(labelled("Model", select(&self.model_select, "settings-model")))
            .child(labelled("Effort", select(&self.effort_select, "settings-effort")))
            .child(labelled("Permission mode", select(&self.mode_select, "settings-mode")))
            .child(labelled("Output style", select(&self.style_select, "settings-output-style")));
        let look = v_flex().gap_2().child(section("Appearance", "Light, dark, or the operating system's choice.", muted)).child(labelled("Theme", select(&self.theme_select, "settings-theme")));
        let about = v_flex()
            .gap_2()
            .child(section(ABOUT_TITLE, ABOUT_NOTE, muted))
            .child(labelled("Version", div().id("settings-version").text_sm().child(APP_VERSION)))
            .child(labelled("Source", Button::new("settings-repository").small().ghost().label(APP_REPOSITORY).on_click(|_, _, cx| cx.open_url(APP_REPOSITORY))));
        div()
            .id("settings")
            .size_full()
            .bg(background)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .child(v_flex().flex_shrink_0().w_full().max_w(px(CONTENT_WIDTH)).gap_6().p_6().child(div().text_xl().font_semibold().child(SETTINGS_TITLE)).child(projects).child(chat).child(defaults).child(look).child(about))
    }
}

/// The gear icon of the sidebar entry.
pub fn gear_icon() -> Icon {
    Icon::new(AssetIcon::Settings)
}
