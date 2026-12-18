//! The Team plugin screen: where the enabled team plugin comes from, its keys (the same for every project, kept in the OS
//! keychain), the selected project's plugin settings and the repos pipelines work in. It reads and writes through
//! `cucicode_orchestration` and `cucicode_core::secrets`, so the Tauri app sees every change.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use cucicode_core::secrets;
use cucicode_orchestration::manifest::{Secret, Setting, SettingKind, SettingValue};
use cucicode_orchestration::protocol::JsonScriptResult;
use cucicode_orchestration::{add_repo, set_choice, set_folder_override, set_repo_included, view as read_view, OrchestrationView, PluginSource, RepoState};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Disableable, IndexPath, Sizable, StyledExt};
use gpui_kit::{div, prelude::*, px, AnyElement, Context, Div, Entity, EventEmitter, Hsla, IntoElement, PathPromptOptions, Render, SharedString, Window};
use serde_json::Value;

use crate::bridge::Bridge;
use crate::chat::Choice;
use crate::mockups_screen::MockupsView;
use crate::pipelines::host::args_of;
use crate::team_plugin::{
    current_text, current_value, declared_options, derived_line, kept_count, parse_options, repo_details, repo_status, select_choices, typed_value, visible_settings, OptionEntry, RepoTone,
};

const CONTENT_WIDTH: f32 = 860.0;
const SELECT_WIDTH: f32 = 320.0;
const LABEL_WIDTH: f32 = 96.0;
const SCREEN_TITLE: &str = "Team plugin";
const PLUGIN_NOTE: &str = "CuciCode runs the commands, pipelines, keys and settings of the enabled Claude Code plugin that ships orchestration.json. The plugin still works unchanged in a terminal; projects without one keep CuciCode's own story pipeline.";
const NO_PLUGIN_TEXT: &str = "No enabled plugin ships orchestration.json. Install the team's marketplace and plugin (marketplace nexttech, plugin nexttech-toolkit) in Add-ons, or choose a local plugin folder.";
const KEYS_NOTE: &str = "The same for every project. Stored in the OS keychain and passed only to the sessions and scripts CuciCode starts, as environment variables. Agents can read their own environment.";
const SETTINGS_NOTE: &str = "Personal, kept in .claude/cucicode/settings.local.json. They reach sessions and scripts started after the change.";
const REPOS_NOTE: &str = "The repos pipelines, scripts and the code map work in. A folder that is not a git repo stands for the repos inside it; remove the ones you don't need. Personal, kept in .claude/cucicode/settings.local.json.";
const NO_PROJECT_TEXT: &str = "Select a project to change its plugin settings.";
const NO_REPOS_TEXT: &str = "No folder or git repo found in this project.";
const INSTALLED_SOURCE: &str = "installed and enabled in Claude Code";
const FOLDER_SOURCE: &str = "a local folder (for working on the plugin)";
const STORED_MESSAGE: &str = "Saved in the OS keychain.";
const REMOVED_MESSAGE: &str = "Removed.";
const REPLACE_PLACEHOLDER: &str = "Enter a new value to replace it";
const PASTE_PLACEHOLDER: &str = "Paste the value";
const ENGINE_OFF: &str = "The pipeline engine is not running, so the options cannot be listed.";
const LOADING_TEXT: &str = "Loading…";
const TOLD_TO_AGENTS: &str = "told to agents";
const GENERAL_KEY: &str = "general";
const PLUGIN_KEY: &str = "plugin";
const REPOS_KEY: &str = "repos";

/// What the screen tells the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeamPluginEvent {
    Changed,
}

struct SettingUi {
    setting: Setting,
    input: Option<Entity<InputState>>,
    select: Option<Entity<SelectState<Vec<Choice>>>>,
    options: Vec<OptionEntry>,
}

struct SecretUi {
    secret: Secret,
    stored: bool,
    input: Entity<InputState>,
}

struct Job {
    key: String,
    done: Option<String>,
    clear: Option<Entity<InputState>>,
    work: Box<dyn FnOnce() -> Result<(), String> + Send>,
}

fn setting_key(id: &str) -> String {
    format!("setting:{id}")
}

fn options_key(id: &str) -> String {
    format!("options:{id}")
}

fn secret_key(env: &str) -> String {
    format!("secret:{env}")
}

fn repo_key(path: &Path) -> String {
    format!("repo:{}", path.display())
}

/// The Team plugin screen.
pub struct TeamPluginView {
    bridge: Rc<Bridge>,
    project: Option<PathBuf>,
    project_name: String,
    view: Option<OrchestrationView>,
    loaded: bool,
    settings: Vec<SettingUi>,
    secrets: Vec<SecretUi>,
    notes: BTreeMap<String, (bool, String)>,
    title: &'static str,
    mockups: Option<Entity<MockupsView>>,
}

impl EventEmitter<TeamPluginEvent> for TeamPluginView {}

impl TeamPluginView {
    /// An empty screen over the engine's script host; call [`TeamPluginView::set_project`] to read the plugin.
    pub fn new(bridge: Rc<Bridge>) -> Self {
        Self { bridge, project: None, project_name: String::new(), view: None, loaded: false, settings: Vec::new(), secrets: Vec::new(), notes: BTreeMap::new(), title: SCREEN_TITLE, mockups: None }
    }

    /// The same screen under another title, for a screen that embeds it.
    pub fn titled(self, title: &'static str) -> Self {
        Self { title, ..self }
    }

    /// The plugin and project state as last read.
    pub fn orchestration(&self) -> Option<&OrchestrationView> {
        self.view.as_ref()
    }

    /// The Mockups part, once a project was set.
    pub fn mockups(&self) -> Option<&Entity<MockupsView>> {
        self.mockups.as_ref()
    }

    /// The note shown under a row, with whether it reports success.
    pub fn note(&self, key: &str) -> Option<&(bool, String)> {
        self.notes.get(key)
    }

    /// Sets the project whose settings and repos show, and reads the plugin off the UI thread.
    pub fn set_project(&mut self, project: Option<PathBuf>, name: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.project != project {
            self.project = project;
            self.view = None;
            self.settings.clear();
            self.notes.clear();
        }
        self.project_name = name;
        let bridge = Rc::clone(&self.bridge);
        let mockups = self.mockups.get_or_insert_with(|| cx.new(|cx| MockupsView::new(bridge, window, cx))).clone();
        let project = self.project.clone();
        mockups.update(cx, |mockups, cx| mockups.set_project(project, window, cx));
        self.reload(window, cx);
    }

    /// Reads the plugin, its keys, settings and repos off the UI thread.
    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let project = self.project.clone();
        cx.spawn_in(window, async move |this, cx| {
            let loaded = cx.background_spawn(async move { read_view(project.as_deref()).map_err(|error| error.to_string()) }).await;
            this.update_in(cx, |view, window, cx| view.apply(loaded, window, cx)).ok();
        })
        .detach();
    }

    fn apply(&mut self, loaded: Result<Option<OrchestrationView>, String>, window: &mut Window, cx: &mut Context<Self>) {
        match loaded {
            Ok(view) => {
                self.notes.remove(GENERAL_KEY);
                self.sync_secrets(view.as_ref(), window, cx);
                self.sync_settings(view.as_ref(), window, cx);
                if let Some(mockups) = &self.mockups {
                    let scripts = view.as_ref().and_then(|view| view.manifest.mockups.clone());
                    mockups.update(cx, |mockups, cx| mockups.set_scripts(scripts.as_ref(), cx));
                }
                self.view = view;
            }
            Err(error) => {
                log::warn!("reading the team plugin failed: {error}");
                self.notes.insert(GENERAL_KEY.to_owned(), (false, error));
            }
        }
        self.loaded = true;
        cx.notify();
    }

    fn sync_secrets(&mut self, view: Option<&OrchestrationView>, window: &mut Window, cx: &mut Context<Self>) {
        let mut previous = std::mem::take(&mut self.secrets);
        for secret in view.map(|view| view.manifest.secrets.clone()).unwrap_or_default() {
            let stored = view.is_some_and(|view| view.secrets_set.contains(&secret.env));
            match previous.iter().position(|ui| ui.secret.env == secret.env && ui.stored == stored) {
                Some(position) => {
                    let mut ui = previous.swap_remove(position);
                    ui.secret = secret.clone();
                    self.secrets.push(ui);
                }
                None => {
                    let (masked, placeholder) = (secret.masked, if stored { REPLACE_PLACEHOLDER } else { PASTE_PLACEHOLDER });
                    let input = cx.new(|cx| InputState::new(window, cx).masked(masked).placeholder(placeholder));
                    let env = secret.env.clone();
                    cx.subscribe_in(&input, window, move |view: &mut Self, _, event: &InputEvent, window, cx| {
                        if let InputEvent::PressEnter { .. } = event {
                            view.save_secret(env.clone(), window, cx);
                        }
                    })
                    .detach();
                    self.secrets.push(SecretUi { secret: secret.clone(), stored, input });
                }
            }
        }
    }

    fn sync_settings(&mut self, view: Option<&OrchestrationView>, window: &mut Window, cx: &mut Context<Self>) {
        let mut previous = std::mem::take(&mut self.settings);
        let Some(view) = view else {
            return;
        };
        for setting in &view.manifest.settings {
            if let Some(position) = previous.iter().position(|ui| ui.setting.id == setting.id) {
                let mut ui = previous.swap_remove(position);
                ui.setting = setting.clone();
                self.settings.push(ui);
                continue;
            }
            let ui = self.create_setting(setting, &current_text(setting, &view.values), window, cx);
            self.settings.push(ui);
            if setting.options_script.is_some() {
                self.load_options(&setting.id, window, cx);
            }
        }
    }

    fn create_setting(&self, setting: &Setting, current: &str, window: &mut Window, cx: &mut Context<Self>) -> SettingUi {
        let options = if setting.options_script.is_some() { Vec::new() } else { declared_options(setting) };
        let mut ui = SettingUi { setting: setting.clone(), input: None, select: None, options };
        match setting.kind {
            SettingKind::Toggle => {}
            SettingKind::Select => ui.select = Some(self.build_select(&ui.setting, &ui.options, current, window, cx)),
            SettingKind::Text | SettingKind::Number => {
                let placeholder = setting.placeholder.clone();
                let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
                input.update(cx, |state, cx| state.set_value(current.to_owned(), window, cx));
                let id = setting.id.clone();
                cx.subscribe_in(&input, window, move |view: &mut Self, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        view.commit_text(&id, window, cx);
                    }
                })
                .detach();
                ui.input = Some(input);
            }
        }
        ui
    }

    fn build_select(&self, setting: &Setting, options: &[OptionEntry], current: &str, window: &mut Window, cx: &mut Context<Self>) -> Entity<SelectState<Vec<Choice>>> {
        let choices: Vec<Choice> = select_choices(setting, options, current).into_iter().map(|option| Choice { value: option.value, title: option.label.into() }).collect();
        let index = choices.iter().position(|choice| choice.value == current).unwrap_or(0);
        let select = cx.new(|cx| SelectState::new(choices, Some(IndexPath::new(index)), window, cx));
        let id = setting.id.clone();
        cx.subscribe_in(&select, window, move |view: &mut Self, _, event: &SelectEvent<Vec<Choice>>, window, cx| {
            if let SelectEvent::Confirm(Some(value)) = event {
                view.save_setting(id.clone(), Value::String(value.clone()), window, cx);
            }
        })
        .detach();
        select
    }

    fn load_options(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(script) = self.settings.iter().find(|ui| ui.setting.id == id).and_then(|ui| ui.setting.options_script.clone()) else {
            return;
        };
        let (Some(project), Some(host)) = (self.project.clone(), self.bridge.pipelines()) else {
            self.notes.insert(options_key(id), (false, ENGINE_OFF.to_owned()));
            return;
        };
        let path = project.display().to_string();
        let args = args_of(&script.args);
        let work = self.bridge.run(async move { host.json_script(&path, &script.script, &args).await });
        let id = id.to_owned();
        cx.spawn_in(window, async move |this, cx| {
            let outcome = work.await.and_then(|result| result);
            this.update_in(cx, |view, window, cx| view.options_loaded(&id, outcome, window, cx)).ok();
        })
        .detach();
    }

    fn options_loaded(&mut self, id: &str, outcome: Result<JsonScriptResult, String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(position) = self.settings.iter().position(|ui| ui.setting.id == id) else {
            return;
        };
        let problem = match outcome {
            Ok(result) => {
                self.settings[position].options = parse_options(result.data.as_ref());
                result.error
            }
            Err(error) => Some(error),
        };
        match problem {
            Some(error) => self.notes.insert(options_key(id), (false, error)),
            None => self.notes.remove(&options_key(id)),
        };
        let setting = self.settings[position].setting.clone();
        let current = self.view.as_ref().map(|view| current_text(&setting, &view.values)).unwrap_or_default();
        let options = self.settings[position].options.clone();
        self.settings[position].select = Some(self.build_select(&setting, &options, &current, window, cx));
        cx.notify();
    }

    fn run(&mut self, job: Job, window: &mut Window, cx: &mut Context<Self>) {
        let Job { key, done, clear, work } = job;
        cx.spawn_in(window, async move |this, cx| {
            let outcome = cx.background_spawn(async move { work() }).await;
            this.update_in(cx, |view, window, cx| {
                match outcome {
                    Ok(()) => {
                        match done {
                            Some(text) => view.notes.insert(key, (true, text)),
                            None => view.notes.remove(&key),
                        };
                        if let Some(input) = clear {
                            input.update(cx, |state, cx| state.set_value("", window, cx));
                        }
                        cx.emit(TeamPluginEvent::Changed);
                        view.reload(window, cx);
                    }
                    Err(error) => {
                        log::warn!("team plugin change failed: {error}");
                        view.notes.insert(key, (false, error));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Saves a plugin setting for the selected project.
    pub fn save_setting(&mut self, id: String, value: Value, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let key = setting_key(&id);
        self.notes.remove(&key);
        let work = Box::new(move || set_choice(&project, &id, Some(value)).map_err(|error| error.to_string()));
        self.run(Job { key, done: None, clear: None, work }, window, cx);
    }

    fn commit_text(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ui) = self.settings.iter().find(|ui| ui.setting.id == id) else {
            return;
        };
        let (Some(input), Some(view)) = (&ui.input, &self.view) else {
            return;
        };
        let text = input.read(cx).value().to_string();
        if text == current_text(&ui.setting, &view.values) {
            return;
        }
        match typed_value(ui.setting.kind, &text) {
            Ok(value) => self.save_setting(id.to_owned(), value, window, cx),
            Err(error) => {
                self.notes.insert(setting_key(id), (false, error));
                cx.notify();
            }
        }
    }

    fn save_secret(&mut self, env: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ui) = self.secrets.iter().find(|ui| ui.secret.env == env) else {
            return;
        };
        let value = ui.input.read(cx).value().trim().to_owned();
        if value.is_empty() {
            return;
        }
        let (key, clear) = (secret_key(&env), Some(ui.input.clone()));
        let work = Box::new(move || secrets::set(&env, &value).map_err(|error| error.to_string()));
        self.run(Job { key, done: Some(STORED_MESSAGE.to_owned()), clear, work }, window, cx);
    }

    fn remove_secret(&mut self, env: String, window: &mut Window, cx: &mut Context<Self>) {
        let key = secret_key(&env);
        let work = Box::new(move || secrets::delete(&env).map_err(|error| error.to_string()));
        self.run(Job { key, done: Some(REMOVED_MESSAGE.to_owned()), clear: None, work }, window, cx);
    }

    fn toggle_repo(&mut self, repo: &RepoState, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let (path, included, key) = (repo.path.clone(), !repo.included, repo_key(&repo.path));
        let work = Box::new(move || set_repo_included(&project, &path, included).map_err(|error| error.to_string()));
        self.run(Job { key, done: None, clear: None, work }, window, cx);
    }

    fn add_repo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let paths = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: None });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let work = Box::new(move || add_repo(&project, &path).map_err(|error| error.to_string()));
            this.update_in(cx, |view, window, cx| view.run(Job { key: REPOS_KEY.to_owned(), done: None, clear: None, work }, window, cx)).ok();
        })
        .detach();
    }

    fn choose_plugin_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: None });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let work = Box::new(move || set_folder_override(Some(&path)).map_err(|error| error.to_string()));
            this.update_in(cx, |view, window, cx| view.run(Job { key: PLUGIN_KEY.to_owned(), done: None, clear: None, work }, window, cx)).ok();
        })
        .detach();
    }

    fn use_installed_plugin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let work = Box::new(|| set_folder_override(None).map_err(|error| error.to_string()));
        self.run(Job { key: PLUGIN_KEY.to_owned(), done: None, clear: None, work }, window, cx);
    }

    fn note_line(&self, key: &str, ok: Hsla, bad: Hsla) -> Option<Div> {
        self.notes.get(key).map(|(good, text)| div().text_xs().text_color(if *good { ok } else { bad }).child(text.clone()))
    }

    fn plugin_card(&self, muted: Hsla, border: Hsla, ok: Hsla, bad: Hsla, cx: &mut Context<Self>) -> AnyElement {
        let details = self.view.as_ref().map(|view| {
            let plugin = &view.plugin;
            let source = if plugin.source == PluginSource::Installed { INSTALLED_SOURCE } else { FOLDER_SOURCE };
            let line = |label: &'static str, value: String| h_flex().gap_3().items_baseline().child(div().w(px(LABEL_WIDTH)).text_sm().text_color(muted).child(label)).child(div().flex_1().text_sm().child(value));
            v_flex()
                .gap_1()
                .child(line("Plugin", format!("{} {}", plugin.name, plugin.version.clone().unwrap_or_default()).trim().to_owned()))
                .child(line("Source", source.to_owned()))
                .child(line("Folder", plugin.path.display().to_string()))
        });
        let from_folder = self.view.as_ref().is_some_and(|view| view.plugin.source == PluginSource::Folder);
        let no_plugin = (self.loaded && self.view.is_none()).then(|| div().text_sm().child(NO_PLUGIN_TEXT));
        let buttons = h_flex()
            .gap_2()
            .child(Button::new("team-plugin-folder").small().label("Use a local plugin folder…").on_click(cx.listener(|view, _, window, cx| view.choose_plugin_folder(window, cx))))
            .when(from_folder, |row| row.child(Button::new("team-plugin-installed").small().label("Use the installed plugin").on_click(cx.listener(|view, _, window, cx| view.use_installed_plugin(window, cx)))));
        card(SCREEN_TITLE, PLUGIN_NOTE, muted, border)
            .id("team-plugin-card")
            .children(details)
            .children(no_plugin)
            .child(buttons)
            .children(self.note_line(PLUGIN_KEY, ok, bad))
            .into_any_element()
    }

    fn secret_row(&self, index: usize, ui: &SecretUi, muted: Hsla, border: Hsla, ok: Hsla, bad: Hsla, cx: &mut Context<Self>) -> AnyElement {
        let warning = cx.theme().warning;
        let secret = &ui.secret;
        let (save_env, remove_env) = (secret.env.clone(), secret.env.clone());
        let empty = ui.input.read(cx).value().trim().is_empty();
        let link = secret.url.clone().map(|url| Button::new(("secret-link", index)).ghost().xsmall().label("where to get it").on_click(move |_, _, cx| cx.open_url(&url)));
        let help = (!secret.help.is_empty()).then(|| div().text_xs().text_color(muted).child(secret.help.clone()));
        v_flex()
            .id(("secret", index))
            .gap_1()
            .py_2()
            .when(index > 0, |row| row.border_t_1().border_color(border))
            .child(
                h_flex()
                    .gap_2()
                    .items_baseline()
                    .child(div().text_sm().font_semibold().child(secret.label.clone()))
                    .child(div().text_xs().text_color(muted).font_family(cx.theme().mono_font_family.clone()).child(secret.env.clone()))
                    .child(div().text_xs().text_color(if ui.stored { ok } else { warning }).child(if ui.stored { "set" } else { "not set" }))
                    .children(link),
            )
            .children(help)
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&ui.input).small()))
                    .child(Button::new(("secret-save", index)).small().label("Save").disabled(empty).on_click(cx.listener(move |view, _, window, cx| view.save_secret(save_env.clone(), window, cx))))
                    .when(ui.stored, |row| row.child(Button::new(("secret-remove", index)).small().label("Remove").on_click(cx.listener(move |view, _, window, cx| view.remove_secret(remove_env.clone(), window, cx))))),
            )
            .children(self.note_line(&secret_key(&secret.env), ok, bad))
            .into_any_element()
    }

    fn keys_card(&self, view: &OrchestrationView, muted: Hsla, border: Hsla, ok: Hsla, bad: Hsla, cx: &mut Context<Self>) -> AnyElement {
        let rows: Vec<AnyElement> = self.secrets.iter().enumerate().map(|(index, ui)| self.secret_row(index, ui, muted, border, ok, bad, cx)).collect();
        let derived = view.manifest.derived.iter().map(|derived| div().text_xs().text_color(muted).child(derived_line(derived)));
        card("Keys", KEYS_NOTE, muted, border).id("team-plugin-keys").children(rows).children(derived).into_any_element()
    }

    fn setting_row(&self, index: usize, ui: &SettingUi, view: &OrchestrationView, muted: Hsla, border: Hsla, ok: Hsla, bad: Hsla, cx: &mut Context<Self>) -> AnyElement {
        let setting = &ui.setting;
        let accent = cx.theme().primary;
        let id = setting.id.clone();
        let flag = matches!(current_value(setting, &view.values), SettingValue::Toggle(true));
        let control: AnyElement = match setting.kind {
            SettingKind::Toggle => Switch::new(("setting-toggle", index))
                .checked(flag)
                .accessibility_label(setting.label.clone())
                .on_change(cx.listener(move |view, checked: &bool, window, cx| view.save_setting(id.clone(), Value::Bool(*checked), window, cx)))
                .into_any_element(),
            SettingKind::Select => match &ui.select {
                Some(select) => Select::new(select).id(("setting-select", index)).small().w(px(SELECT_WIDTH)).menu_width(px(SELECT_WIDTH)).into_any_element(),
                None => div().into_any_element(),
            },
            SettingKind::Text | SettingKind::Number => match &ui.input {
                Some(input) => {
                    let save_id = id.clone();
                    h_flex()
                        .gap_2()
                        .child(div().flex_1().child(Input::new(input).small()))
                        .child(Button::new(("setting-save", index)).small().label("Save").on_click(cx.listener(move |view, _, window, cx| view.commit_text(&save_id, window, cx))))
                        .into_any_element()
                }
                None => div().into_any_element(),
            },
        };
        let help = (!setting.help.is_empty()).then(|| div().text_xs().text_color(muted).child(setting.help.clone()));
        v_flex()
            .id(("setting", index))
            .gap_1()
            .py_2()
            .when(index > 0, |row| row.border_t_1().border_color(border))
            .child(
                h_flex()
                    .gap_2()
                    .items_baseline()
                    .child(div().text_sm().font_semibold().child(setting.label.clone()))
                    .children(setting.env.clone().map(|env| div().text_xs().text_color(muted).font_family(cx.theme().mono_font_family.clone()).child(format!("${env}"))))
                    .when(setting.context, |row| row.child(div().text_xs().text_color(accent).child(TOLD_TO_AGENTS))),
            )
            .children(help)
            .child(control)
            .children(self.note_line(&options_key(&setting.id), ok, bad))
            .children(self.note_line(&setting_key(&setting.id), ok, bad))
            .into_any_element()
    }

    fn settings_card(&self, view: &OrchestrationView, muted: Hsla, border: Hsla, ok: Hsla, bad: Hsla, cx: &mut Context<Self>) -> AnyElement {
        let shown = visible_settings(&view.manifest.settings, &view.values);
        let rows: Vec<AnyElement> = shown
            .iter()
            .enumerate()
            .filter_map(|(index, setting)| self.settings.iter().find(|ui| ui.setting.id == setting.id).map(|ui| self.setting_row(index, ui, view, muted, border, ok, bad, cx)))
            .collect();
        card(format!("Settings for {}", self.project_name), SETTINGS_NOTE, muted, border).id("team-plugin-settings").children(rows).into_any_element()
    }

    fn repo_row(&self, index: usize, repo: &RepoState, muted: Hsla, border: Hsla, ok: Hsla, bad: Hsla, cx: &mut Context<Self>) -> AnyElement {
        let (accent, warning, mono) = (cx.theme().primary, cx.theme().warning, cx.theme().mono_font_family.clone());
        let (status, tone) = repo_status(repo);
        let tone_color = match tone {
            RepoTone::Quiet => muted,
            RepoTone::Good => ok,
            RepoTone::Warn => warning,
        };
        let details = repo.included.then(|| repo_details(repo)).unwrap_or_default();
        let target = repo.clone();
        let label = if repo.included { "× Remove" } else { "+ Keep" };
        v_flex()
            .id(("repo", index))
            .py_2()
            .when(index > 0, |row| row.border_t_1().border_color(border))
            .when(!repo.included, |row| row.opacity(0.7))
            .child(
                h_flex()
                    .gap_3()
                    .items_start()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_baseline()
                                    .child(div().text_sm().font_semibold().font_family(mono.clone()).child(repo.name.clone()))
                                    .child(div().text_xs().text_color(tone_color).child(status))
                                    .when(repo.added, |row| row.child(div().text_xs().text_color(accent).child("added"))),
                            )
                            .child(div().text_xs().text_color(muted).font_family(mono).child(repo.path.display().to_string()))
                            .children(details.into_iter().map(|line| div().text_xs().text_color(muted).child(line)))
                            .children(self.note_line(&repo_key(&repo.path), ok, bad)),
                    )
                    .when(repo.git, |row| row.child(Button::new(("repo-toggle", index)).small().label(label).on_click(cx.listener(move |view, _, window, cx| view.toggle_repo(&target, window, cx))))),
            )
            .into_any_element()
    }

    fn repos_card(&self, view: &OrchestrationView, muted: Hsla, border: Hsla, ok: Hsla, bad: Hsla, cx: &mut Context<Self>) -> AnyElement {
        let rows: Vec<AnyElement> = view.repos.iter().enumerate().map(|(index, repo)| self.repo_row(index, repo, muted, border, ok, bad, cx)).collect();
        let empty = view.repos.is_empty().then(|| div().text_sm().text_color(cx.theme().warning).child(NO_REPOS_TEXT));
        card("Repos", REPOS_NOTE, muted, border)
            .id("team-plugin-repos")
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().text_sm().text_color(muted).child(format!("{} of {} in use", kept_count(&view.repos), view.repos.len())))
                    .child(div().flex_1())
                    .child(Button::new("repo-add").small().label("+ Add repo").on_click(cx.listener(|view, _, window, cx| view.add_repo(window, cx)))),
            )
            .children(empty)
            .children(rows)
            .children(self.note_line(REPOS_KEY, ok, bad))
            .into_any_element()
    }
}

/// A titled card with a note under its title, as every part of the screen is drawn.
pub(crate) fn card(title: impl Into<SharedString>, note: &'static str, muted: Hsla, border: Hsla) -> Div {
    v_flex().gap_2().p_3().rounded_md().border_1().border_color(border).child(div().font_semibold().child(title.into())).child(div().text_sm().text_color(muted).child(note))
}

impl Render for TeamPluginView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, border, muted, ok, bad) = (theme.background, theme.border, theme.muted_foreground, theme.success, theme.danger);
        let view = self.view.clone();
        let mut cards: Vec<AnyElement> = vec![self.plugin_card(muted, border, ok, bad, cx)];
        if let Some(view) = &view {
            if !view.manifest.secrets.is_empty() {
                cards.push(self.keys_card(view, muted, border, ok, bad, cx));
            }
            if self.project.is_some() {
                if !view.manifest.settings.is_empty() {
                    cards.push(self.settings_card(view, muted, border, ok, bad, cx));
                }
                cards.push(self.repos_card(view, muted, border, ok, bad, cx));
            } else {
                cards.push(div().text_sm().text_color(muted).child(NO_PROJECT_TEXT).into_any_element());
            }
        }
        if let Some(mockups) = self.mockups.clone().filter(|_| self.project.is_some()) {
            cards.push(mockups.into_any_element());
        }
        let loading = (!self.loaded).then(|| div().text_sm().text_color(muted).child(LOADING_TEXT));
        div().id("team-plugin").size_full().bg(background).overflow_y_scroll().flex().flex_col().items_center().child(
            v_flex()
                .flex_shrink_0()
                .w_full()
                .max_w(px(CONTENT_WIDTH))
                .gap_4()
                .p_6()
                .child(div().text_xl().font_semibold().child(self.title))
                .children(self.note_line(GENERAL_KEY, ok, bad))
                .children(loading)
                .children(cards),
        )
    }
}
