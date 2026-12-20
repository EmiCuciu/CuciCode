//! The form over the screen that asks for a command's arguments or a pipeline's inputs, the repo it works in and the
//! command's confirmation before anything runs. Pick fields list their options from the plugin's scripts.

use std::rc::Rc;

use cucicode_orchestration::manifest::{Command, CommandKind};
use cucicode_orchestration::RepoState;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Selectable, Sizable, StyledExt};
use gpui_kit::{div, prelude::*, px, AnimationExt, AnyElement, Context, Entity, Hsla, IntoElement, MouseButton, Render, Window};
use serde_json::Value;

use super::hub::Hub;
use super::logic::{
    command_fields, component_ids, filter_pick, initial_values, missing_required, parse_pick_groups, pipeline_fields, value_text, work_repos, ArgValues, FieldKind, FormField, PickGroup,
};
use super::model::PluginOverview;
use crate::bridge::Bridge;
use crate::chat::{Choice, ModelList};
use cucicode_agent::model_catalog::{model_entries, stored_model_groups};
use cucicode_core::settings::cucicode::{read_pipeline_model, user_settings_path, ModelPick};
use gpui_kit::component::select::{Select, SelectState};
use gpui_kit::component::IndexPath;

const FORM_WIDTH: f32 = 576.0;
const FORM_MAX_HEIGHT: f32 = 640.0;
const PICK_MAX_HEIGHT: f32 = 192.0;
const TEXT_ROWS: usize = 5;
const LINE_ROWS: usize = 1;
const OVERLAY_OPACITY: f32 = 0.5;
const FIRST_REPO_LABEL: &str = "The first repo";
const NOT_ONBOARDED_NOTE: &str = " (not onboarded)";
const NO_COMPONENTS_NOTE: &str = "No components yet: onboard the repo so .claude/repo.json lists them.";
const PICK_LOADING: &str = "Loading…";
const PICK_EMPTY: &str = "Nothing here.";
const SEARCH_PLACEHOLDER: &str = "Search";
const SEARCH_ROWS_ID: usize = 1_000;
const CHOICE_ID_SPAN: usize = 1_000;
const MODEL_LABEL: &str = "Model";
const MODEL_SEARCH_PLACEHOLDER: &str = "Search models";
const FORM_PADDING: f32 = 16.0;
const FORM_BORDER: f32 = 1.0;
const MODEL_WIDTH: f32 = FORM_WIDTH - 2.0 * (FORM_PADDING + FORM_BORDER);
const SETTING_MODEL_PREFIX: &str = "As set for this pipeline";
const NO_SETTING_MODEL: &str = "Each stage's own model";

/// What a form asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum FormTarget {
    Command(Box<Command>),
    Pipeline { pipeline: String, repo: Option<String>, proposal_id: Option<String>, given: ArgValues, alternatives: Vec<String> },
}

struct PickUi {
    groups: Vec<PickGroup>,
    loading: bool,
    error: Option<String>,
    tab: usize,
    search: Entity<TextareaState>,
}

struct FieldUi {
    field: FormField,
    input: Option<Entity<TextareaState>>,
    flag: bool,
    choice: String,
    pick: Option<PickUi>,
}

/// The start form of one command or pipeline.
pub struct StartForm {
    hub: Entity<Hub>,
    bridge: Rc<Bridge>,
    project_id: String,
    overview: PluginOverview,
    target: FormTarget,
    fields: Vec<FieldUi>,
    repo: String,
    problem: Option<String>,
    model_select: Option<Entity<SelectState<ModelList>>>,
}

fn label_of(text: &str, required: bool, danger: Hsla) -> AnyElement {
    h_flex().gap_1().text_sm().child(text.to_owned()).when(required, move |row| row.child(div().text_color(danger).child("*"))).into_any_element()
}

fn is_onboarding(overview: &PluginOverview, target: &FormTarget) -> bool {
    matches!(target, FormTarget::Pipeline { pipeline, .. } if overview.manifest.onboarding.as_deref() == Some(pipeline.as_str()))
}

fn initial_repo(overview: &PluginOverview, target: &FormTarget) -> String {
    if let FormTarget::Pipeline { repo: Some(repo), .. } = target {
        return repo.clone();
    }
    let repos = work_repos(&overview.repos);
    if is_onboarding(overview, target) && repos.len() > 1 {
        return repos.iter().find(|repo| !repo.onboarded).or(repos.first()).map(|repo| repo.path.display().to_string()).unwrap_or_default();
    }
    String::new()
}

fn fields_of(overview: &PluginOverview, target: &FormTarget) -> Vec<FormField> {
    match target {
        FormTarget::Command(command) => command_fields(command),
        FormTarget::Pipeline { pipeline, .. } => overview.catalog.pipelines.iter().find(|item| &item.name == pipeline).map(pipeline_fields).unwrap_or_default(),
    }
}

impl StartForm {
    /// A form for `target` over the project's plugin; it fills its fields from what the target was given.
    pub fn new(hub: Entity<Hub>, bridge: Rc<Bridge>, project_id: String, overview: PluginOverview, target: FormTarget, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let repo = initial_repo(&overview, &target);
        let model_select = Self::model_picker(&target, window, cx);
        let mut form = Self { hub, bridge, project_id, overview, target, fields: Vec::new(), repo, problem: None, model_select };
        form.build_fields(&ArgValues::new(), window, cx);
        form
    }

    fn model_picker(target: &FormTarget, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<SelectState<ModelList>>> {
        let FormTarget::Pipeline { pipeline, .. } = target else {
            return None;
        };
        let groups = stored_model_groups();
        let entries = model_entries(&groups);
        let set = user_settings_path().and_then(|path| read_pipeline_model(&path, pipeline)).ok().flatten();
        let setting = set.as_ref().map_or_else(|| NO_SETTING_MODEL.to_owned(), |pick| cucicode_agent::model_catalog::model_name(&groups, pick));
        let items: Vec<Choice> = std::iter::once(Choice { value: String::new(), title: format!("{SETTING_MODEL_PREFIX}: {setting}").into() })
            .chain(entries.iter().map(|entry| Choice { value: entry.key.clone(), title: entry.name.clone().into() }))
            .collect();
        Some(cx.new(|cx| SelectState::new(ModelList::from(items), Some(IndexPath::new(0)), window, cx).searchable(true)))
    }

    fn picked_model(&self, cx: &gpui_kit::App) -> Option<ModelPick> {
        self.model_select.as_ref().and_then(|select| select.read(cx).selected_value().cloned()).and_then(|key| ModelPick::from_key(&key))
    }

    fn build_fields(&mut self, carried: &ArgValues, window: &mut Window, cx: &mut Context<Self>) {
        let given = match &self.target {
            FormTarget::Pipeline { given, .. } => given.clone(),
            FormTarget::Command(_) => ArgValues::new(),
        };
        let mut wanted = given;
        wanted.extend(carried.clone());
        let fields = fields_of(&self.overview, &self.target);
        let values = initial_values(&fields, &wanted);
        self.fields = fields
            .into_iter()
            .map(|field| {
                let value = values.get(&field.name).cloned().unwrap_or(Value::Null);
                let text = value_text(&value);
                let input = matches!(field.kind, FieldKind::Line | FieldKind::Text | FieldKind::Pick).then(|| self.text_input(&field, &text, window, cx));
                let pick = field.pick.clone().map(|source| {
                    self.load_pick(&field.name, &source, cx);
                    let search = cx.new(|cx| TextareaState::new(window, cx).rows(LINE_ROWS).placeholder(SEARCH_PLACEHOLDER));
                    cx.observe(&search, |_, _, cx| cx.notify()).detach();
                    PickUi { groups: Vec::new(), loading: true, error: None, tab: 0, search }
                });
                FieldUi { flag: value == Value::Bool(true), choice: if field.kind == FieldKind::Component { text } else { String::new() }, field, input, pick }
            })
            .collect();
        cx.notify();
    }

    fn text_input(&self, field: &FormField, text: &str, window: &mut Window, cx: &mut Context<Self>) -> Entity<TextareaState> {
        let rows = if field.kind == FieldKind::Text { TEXT_ROWS } else { LINE_ROWS };
        let line = field.kind != FieldKind::Text;
        let placeholder = field.placeholder.clone();
        let input = cx.new(|cx| TextareaState::new(window, cx).rows(rows).submit_on_enter(line).placeholder(placeholder));
        input.update(cx, |state, cx| state.set_value(text.to_owned(), window, cx));
        if line {
            cx.subscribe_in(&input, window, |form: &mut Self, _, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { shift: false, .. } = event {
                    form.submit(window, cx);
                }
            })
            .detach();
        }
        input
    }

    fn load_pick(&self, field_name: &str, source: &cucicode_orchestration::protocol::ScriptRef, cx: &mut Context<Self>) {
        let Some(host) = self.bridge.pipelines() else {
            return;
        };
        let (name, script, args) = (field_name.to_owned(), source.script.clone(), super::host::args_of(&source.args));
        let (hub, project_id, bridge) = (self.hub.clone(), self.project_id.clone(), Rc::clone(&self.bridge));
        cx.spawn(async move |this, cx| {
            let Some(path) = hub.read_with(cx, |hub, _| hub.project_ref(&project_id).map(|project| project.path.clone())) else {
                return;
            };
            let outcome = bridge.run(async move { host.json_script(&path, &script, &args).await }).await.and_then(|result| result);
            this.update(cx, |form, cx| {
                let Some(pick) = form.fields.iter_mut().find(|item| item.field.name == name).and_then(|item| item.pick.as_mut()) else {
                    return;
                };
                pick.loading = false;
                match outcome {
                    Ok(result) => {
                        pick.groups = parse_pick_groups(result.data.as_ref());
                        pick.error = result.error;
                    }
                    Err(error) => pick.error = Some(error),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The text or flag each field holds now.
    pub fn values(&self, cx: &gpui_kit::App) -> ArgValues {
        self.fields
            .iter()
            .map(|item| {
                let value = match item.field.kind {
                    FieldKind::Toggle => Value::Bool(item.flag),
                    FieldKind::Component => Value::String(item.choice.clone()),
                    _ => Value::String(item.input.as_ref().map(|input| input.read(cx).value().to_string()).unwrap_or_default()),
                };
                (item.field.name.clone(), value)
            })
            .collect()
    }

    /// Sets a field by name; picks fill the other fields this way.
    pub fn set_field(&mut self, name: &str, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.fields.iter_mut().find(|item| item.field.name == name) else {
            return;
        };
        match item.field.kind {
            FieldKind::Toggle => item.flag = value == "true",
            FieldKind::Component => item.choice = value.to_owned(),
            _ => {
                if let Some(input) = &item.input {
                    input.update(cx, |state, cx| state.set_value(value.to_owned(), window, cx));
                }
            }
        }
        cx.notify();
    }

    /// Takes an option of a picker: its value goes into the field, and what it fills into the others.
    pub fn pick_item(&mut self, field_name: &str, group: usize, item: usize, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.fields.iter().find(|ui| ui.field.name == field_name).and_then(|ui| ui.pick.as_ref()).and_then(|pick| {
            let search = pick.search.read(cx).value().to_string();
            let groups = filter_pick(&pick.groups, &search);
            groups.get(group).and_then(|group| group.items.get(item)).cloned()
        });
        let Some(chosen) = chosen else {
            return;
        };
        self.set_field(field_name, &chosen.value, window, cx);
        for (key, text) in &chosen.fill {
            self.set_field(key, text, window, cx);
        }
    }

    /// Switches the pipeline the form starts, keeping what was typed in fields both pipelines have.
    pub fn switch_pipeline(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let carried = self.values(cx);
        if let FormTarget::Pipeline { pipeline, .. } = &mut self.target {
            *pipeline = name.to_owned();
        }
        self.model_select = Self::model_picker(&self.target, window, cx);
        self.build_fields(&carried, window, cx);
    }

    /// Chooses the repo the run works in.
    pub fn choose_repo(&mut self, repo: String, cx: &mut Context<Self>) {
        self.repo = repo;
        cx.notify();
    }

    /// The problem the last attempt to send had, if any.
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    fn pipeline_title(&self) -> Option<String> {
        match &self.target {
            FormTarget::Pipeline { pipeline, .. } => Some(self.overview.catalog.pipelines.iter().find(|item| &item.name == pipeline).map_or_else(|| pipeline.clone(), |item| item.title.clone())),
            FormTarget::Command(_) => None,
        }
    }

    fn has_pipeline(&self) -> bool {
        match &self.target {
            FormTarget::Pipeline { pipeline, .. } => self.overview.catalog.pipelines.iter().any(|item| &item.name == pipeline),
            FormTarget::Command(_) => true,
        }
    }

    fn confirm_text(&self) -> Option<String> {
        match &self.target {
            FormTarget::Command(command) => command.confirm.clone(),
            FormTarget::Pipeline { .. } => None,
        }
    }

    fn repo_choice(&self) -> Option<(bool, Vec<&RepoState>)> {
        let repos = work_repos(&self.overview.repos);
        if repos.len() < 2 {
            return None;
        }
        let single = is_onboarding(&self.overview, &self.target);
        let script = matches!(&self.target, FormTarget::Command(command) if command.kind == CommandKind::Script);
        (single || script).then_some((single, repos))
    }

    /// Checks the required fields, then closes the form and runs what it asked for.
    pub fn submit(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if !self.has_pipeline() {
            return;
        }
        let values = self.values(cx);
        let fields: Vec<FormField> = self.fields.iter().map(|item| item.field.clone()).collect();
        if let Some(label) = missing_required(&fields, &values) {
            self.problem = Some(format!("{label} is required."));
            cx.notify();
            return;
        }
        let repo = Some(self.repo.clone()).filter(|repo| !repo.is_empty());
        let model = self.picked_model(cx);
        let (project_id, target) = (self.project_id.clone(), self.target.clone());
        self.hub.update(cx, |hub, cx| {
            hub.close_overlay(cx);
            match target {
                FormTarget::Command(command) => hub.run_command(&project_id, &command, values, repo, cx),
                FormTarget::Pipeline { proposal_id: Some(id), .. } => hub.respond_proposal_with(&id, true, Some(values), model, cx),
                FormTarget::Pipeline { pipeline, .. } => hub.start_pipeline_with(&project_id, &pipeline, values, repo, model, cx),
            }
        });
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| hub.close_overlay(cx));
    }

    fn pick_list(&self, index: usize, item: &FieldUi, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pick = item.pick.as_ref()?;
        let theme = cx.theme();
        let (border, muted, hover, warning) = (theme.border, theme.muted_foreground, theme.secondary, theme.warning);
        let search = pick.search.read(cx).value().to_string();
        let groups = filter_pick(&pick.groups, &search);
        let current = pick.tab.min(groups.len().saturating_sub(1));
        let name = item.field.name.clone();
        let tabs = groups.iter().enumerate().map(|(position, group)| {
            Button::new(("pick-tab", index * CHOICE_ID_SPAN + position)).ghost().xsmall().selected(position == current).label(format!("{} ({})", group.label, group.items.len())).on_click(cx.listener(
                move |form, _, _, cx| {
                    if let Some(pick) = form.fields.get_mut(index).and_then(|item| item.pick.as_mut()) {
                        pick.tab = position;
                    }
                    cx.notify();
                },
            ))
        });
        let rows = groups.get(current).map(|group| {
            group
                .items
                .iter()
                .enumerate()
                .map(|(position, entry)| {
                    let name = name.clone();
                    v_flex()
                        .id(("pick-item", index * CHOICE_ID_SPAN + position))
                        .test_support()
                        .px_2()
                        .py_1()
                        .cursor_pointer()
                        .hover(move |style| style.bg(hover))
                        .on_click(cx.listener(move |form, _, window, cx| form.pick_item(&name, current, position, window, cx)))
                        .child(
                            h_flex()
                                .gap_2()
                                .child(div().text_xs().font_family(cx.theme().mono_font_family.clone()).child(entry.value.clone()))
                                .child(div().text_sm().child(if entry.label == entry.value { String::new() } else { entry.label.clone() })),
                        )
                        .when(!entry.detail.is_empty(), |column| column.child(div().text_xs().text_color(muted).child(entry.detail.clone())))
                })
                .collect::<Vec<_>>()
        });
        let empty = rows.as_ref().is_some_and(Vec::is_empty).then(|| div().p_2().text_sm().text_color(muted).child(PICK_EMPTY));
        let error = pick.error.clone().filter(|_| !pick.loading).map(|error| div().p_2().text_sm().text_color(warning).child(format!("{error} You can still type a value.")));
        Some(
            v_flex()
                .id(("pick", SEARCH_ROWS_ID + index))
                .rounded_md()
                .border_1()
                .border_color(border)
                .child(
                    h_flex()
                        .gap_1()
                        .flex_wrap()
                        .p_1()
                        .border_b_1()
                        .border_color(border)
                        .children(tabs)
                        .child(div().flex_1().min_w(px(120.0)).child(Textarea::new(&pick.search).aria_label(SEARCH_PLACEHOLDER))),
                )
                .child(
                    v_flex()
                        .id(("pick-list", index))
                        .max_h(px(PICK_MAX_HEIGHT))
                        .overflow_y_scroll()
                        .on_scroll(|_, _, cx| cx.stop_propagation())
                        .when(pick.loading, |column| column.child(div().p_2().text_sm().text_color(muted).child(PICK_LOADING)))
                        .children(error)
                        .children(empty)
                        .children(rows.unwrap_or_default()),
                )
                .into_any_element(),
        )
    }

    fn field_view(&self, index: usize, item: &FieldUi, cx: &mut Context<Self>) -> AnyElement {
        let field = &item.field;
        let (muted, danger) = (cx.theme().muted_foreground, cx.theme().danger);
        match field.kind {
            FieldKind::Toggle => Checkbox::new(("field-toggle", index))
                .checked(item.flag)
                .label(field.label.clone())
                .on_click(cx.listener(move |form, checked: &bool, _, cx| {
                    if let Some(item) = form.fields.get_mut(index) {
                        item.flag = *checked;
                    }
                    cx.notify();
                }))
                .into_any_element(),
            FieldKind::Component => {
                let components = component_ids(&self.overview.repos);
                let empty = components.is_empty().then(|| div().text_xs().text_color(muted).child(NO_COMPONENTS_NOTE));
                let buttons = components.into_iter().enumerate().map(|(position, component)| {
                    let chosen = component.clone();
                    Button::new(("field-component", index * CHOICE_ID_SPAN + position)).small().ghost().selected(item.choice == component).label(component).on_click(cx.listener(
                        move |form, _, _, cx| {
                            if let Some(item) = form.fields.get_mut(index) {
                                item.choice = chosen.clone();
                            }
                            cx.notify();
                        },
                    ))
                });
                v_flex().gap_1().child(label_of(&field.label, field.required, danger)).child(h_flex().gap_1().flex_wrap().children(buttons)).children(empty).into_any_element()
            }
            _ => {
                let input = item.input.as_ref().map(|input| Textarea::new(input).aria_label(field.label.clone()));
                v_flex().gap_1().child(label_of(&field.label, field.required, danger)).children(input).children(self.pick_list(index, item, cx)).into_any_element()
            }
        }
    }

    fn pipeline_switch(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let danger = cx.theme().danger;
        let FormTarget::Pipeline { pipeline, alternatives, .. } = &self.target else {
            return None;
        };
        if alternatives.len() < 2 {
            return None;
        }
        let buttons = alternatives.iter().enumerate().map(|(position, name)| {
            let title = self.overview.catalog.pipelines.iter().find(|item| &item.name == name).map_or_else(|| name.clone(), |item| item.title.clone());
            let chosen = name.clone();
            Button::new(("form-pipeline", position)).small().ghost().selected(name == pipeline).label(title).on_click(cx.listener(move |form, _, window, cx| form.switch_pipeline(&chosen, window, cx)))
        });
        Some(v_flex().gap_1().child(label_of("Pipeline", false, danger)).child(h_flex().gap_1().flex_wrap().children(buttons)).into_any_element())
    }

    fn repo_picker(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let danger = cx.theme().danger;
        let (single, repos) = self.repo_choice()?;
        let mut options: Vec<(String, String)> = Vec::new();
        if !single {
            options.push((String::new(), FIRST_REPO_LABEL.to_owned()));
        }
        options.extend(repos.iter().map(|repo| (repo.path.display().to_string(), format!("{}{}", repo.name, if repo.onboarded { "" } else { NOT_ONBOARDED_NOTE }))));
        let buttons = options.into_iter().enumerate().map(|(position, (path, label))| {
            Button::new(("form-repo", position)).small().ghost().selected(self.repo == path).label(label).on_click(cx.listener(move |form, _, _, cx| form.choose_repo(path.clone(), cx)))
        });
        Some(v_flex().gap_1().child(label_of("Repo", false, danger)).child(h_flex().gap_1().flex_wrap().children(buttons)).into_any_element())
    }
}

impl Render for StartForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (popover, border, muted, warning, danger) = (theme.popover, theme.border, theme.muted_foreground, theme.warning, theme.danger);
        let title = match &self.target {
            FormTarget::Command(command) => command.label.clone(),
            FormTarget::Pipeline { .. } => self.pipeline_title().unwrap_or_default(),
        };
        let pipeline = match &self.target {
            FormTarget::Pipeline { pipeline, .. } => self.overview.catalog.pipelines.iter().find(|item| &item.name == pipeline).cloned(),
            FormTarget::Command(_) => None,
        };
        let describe = pipeline.as_ref().map(|item| item.description.clone()).filter(|text| !text.is_empty());
        let stages = pipeline.as_ref().map(|item| format!("stages: {}", item.stages.join(" → ")));
        let kind = match &self.target {
            FormTarget::Command(command) => Some(format!("{} · {}", command.kind.key(), command.target)),
            FormTarget::Pipeline { .. } => None,
        };
        let missing = (!self.has_pipeline()).then(|| div().text_color(danger).child("The plugin has no such pipeline."));
        let confirm = self.confirm_text().map(|text| div().id("form-confirm").p_2().rounded_md().border_1().border_color(warning).text_color(warning).child(text));
        let problem = self.problem.clone().map(|text| div().id("form-problem").text_color(danger).child(text));
        let submit_label = match &self.target {
            FormTarget::Pipeline { .. } => "Start pipeline",
            FormTarget::Command(command) if command.confirm.is_some() => "Yes, run it",
            FormTarget::Command(_) => "Run",
        };
        let fields = self.fields.iter().enumerate().map(|(index, item)| self.field_view(index, item, cx)).collect::<Vec<_>>();
        let card = v_flex()
            .id("start-form")
            .test_support()
            .w(px(FORM_WIDTH))
            .max_h(px(FORM_MAX_HEIGHT))
            .overflow_y_scroll()
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(border)
            .bg(popover)
            .child(div().font_semibold().child(title))
            .children(self.pipeline_switch(cx))
            .children(describe.map(|text| div().text_sm().text_color(muted).child(text)))
            .children(kind.map(|text| div().text_xs().text_color(muted).child(text)))
            .children(stages.map(|text| div().text_xs().text_color(muted).child(text)))
            .children(missing)
            .children(fields)
            .children(
                self.model_select
                    .as_ref()
                    .map(|select| v_flex().gap_1().child(label_of(MODEL_LABEL, false, danger)).child(Select::new(select).id("form-model").small().search_placeholder(MODEL_SEARCH_PLACEHOLDER).w(px(MODEL_WIDTH)).menu_width(px(MODEL_WIDTH)))),
            )
            .children(self.repo_picker(cx))
            .children(confirm)
            .children(problem)
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(Button::new("form-cancel").label("Cancel").on_click(cx.listener(|form, _, _, cx| form.cancel(cx))))
                    .child(Button::new("form-submit").primary().label(submit_label).on_click(cx.listener(|form, _, window, cx| form.submit(window, cx)))),
            );
        let card = card.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        div()
            .id("overlay")
            .occlude()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui_kit::black().opacity(OVERLAY_OPACITY))
            .on_mouse_down(MouseButton::Left, cx.listener(|form, _, _, cx| form.cancel(cx)))
            .child(card)
            .with_animation("overlay-fade", crate::motion::fade_in(), |overlay, delta| overlay.opacity(delta))
    }
}
