//! The Stories screen: the project's stories by status, a details panel, and creating, editing, moving and archiving
//! stories through `cucicode_core::stories`. Running a story needs the pipeline engine, so Run is off for now.

use std::path::{Path, PathBuf};

use cucicode_core::error::AppResult;
use cucicode_core::settings::cucicode::{effective_setting, read_project_settings};
use cucicode_core::stories::{FolderTarget, NewStory, StoriesTarget, Story};
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Disableable, Icon, IconName, Selectable, Sizable, StyledExt, WindowExt};
use gpui_kit::{div, prelude::*, px, AnyElement, Context, Entity, IntoElement, Render, SharedString, Window};
use serde_json::Value;

use crate::stories_view::{draft_from_form, form_from, matching, status_label, with_other_status, with_status, RUN_UNAVAILABLE, STATUSES};

const CONTENT_WIDTH: f32 = 1000.0;
const LIST_WIDTH: f32 = 320.0;
const FORM_MAX_ROWS: usize = 8;
const FORM_MIN_ROWS: usize = 2;
const NO_PROJECT_LABEL: &str = "Select a project to see its stories.";
const NO_STORIES_LABEL: &str = "No stories yet. Create one, or let the story workflow write them.";
const STORIES_FOLDER_KEYS: [&str; 2] = ["stories", "folder"];

/// The stories folder of a project, as the project's settings name it.
pub fn stories_target(project: &Path) -> AppResult<FolderTarget> {
    let settings = read_project_settings(project)?;
    let folder = effective_setting(&settings, &STORIES_FOLDER_KEYS);
    FolderTarget::new(project, folder.as_ref().and_then(Value::as_str))
}

/// What the right-hand panel shows.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Panel {
    Details(String),
    Editing(Option<String>),
}

struct Form {
    title: Entity<InputState>,
    feature: Entity<InputState>,
    criteria: Entity<TextareaState>,
    files: Entity<TextareaState>,
    body: Entity<TextareaState>,
}

/// The Stories screen.
pub struct StoriesView {
    project: Option<PathBuf>,
    stories: Vec<Story>,
    loading: bool,
    panel: Option<Panel>,
    search: Entity<InputState>,
    form: Form,
}

impl StoriesView {
    /// An empty screen; give it a project with [`StoriesView::set_project`].
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = |placeholder: &'static str, window: &mut Window, cx: &mut Context<Self>| cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let area =
            |placeholder: &'static str, window: &mut Window, cx: &mut Context<Self>| cx.new(|cx| TextareaState::new(window, cx).auto_grow(FORM_MIN_ROWS, FORM_MAX_ROWS).placeholder(placeholder));
        let search = text("Search stories", window, cx);
        cx.subscribe_in(&search, window, |_, _, _: &gpui_kit::component::input::InputEvent, _, cx| cx.notify()).detach();
        let form = Form {
            title: text("Title", window, cx),
            feature: text("Feature", window, cx),
            criteria: area("Acceptance criteria, one per line", window, cx),
            files: area("Owned files, one pattern per line", window, cx),
            body: area("Story text", window, cx),
        };
        Self { project: None, stories: Vec::new(), loading: false, panel: None, search, form }
    }

    /// The stories read.
    pub fn stories(&self) -> &[Story] {
        &self.stories
    }

    /// Switches to a project's stories and reads them; the same project is read again.
    pub fn set_project(&mut self, project: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if self.project != project {
            self.project = project;
            self.stories.clear();
            self.panel = None;
        }
        self.reload(window, cx);
    }

    /// Reads the stories off the UI thread.
    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.clone() else {
            cx.notify();
            return;
        };
        self.loading = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let listed = cx.background_spawn(async move { stories_target(&project)?.list() }).await;
            this.update_in(cx, |view, window, cx| {
                view.loading = false;
                match listed {
                    Ok(stories) => view.stories = stories,
                    Err(error) => view.fail("Reading the stories", error.to_string(), window, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn fail(&mut self, doing: &str, error: String, window: &mut Window, cx: &mut Context<Self>) {
        log::warn!("{doing} failed: {error}");
        window.push_notification(Notification::error(format!("{doing}: {error}")), cx);
    }

    fn change(&mut self, doing: &'static str, work: impl FnOnce(FolderTarget) -> AppResult<Option<String>> + Send + 'static, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.clone() else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let done = cx.background_spawn(async move { work(stories_target(&project)?) }).await;
            this.update_in(cx, |view, window, cx| {
                match done {
                    Ok(selected) => {
                        view.panel = selected.map(Panel::Details);
                        view.reload(window, cx);
                    }
                    Err(error) => view.fail(doing, error.to_string(), window, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The id of the story whose details show.
    pub fn selected_story(&self) -> Option<&str> {
        match &self.panel {
            Some(Panel::Details(id)) => Some(id),
            _ => None,
        }
    }

    /// Shows a story's details.
    pub fn select(&mut self, id: &str, cx: &mut Context<Self>) {
        self.panel = Some(Panel::Details(id.to_owned()));
        cx.notify();
    }

    /// Opens the empty form for a new story.
    pub fn start_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fill_form(["", "", "", "", ""].map(str::to_owned), window, cx);
        self.panel = Some(Panel::Editing(None));
        cx.notify();
    }

    /// Opens the form with a story's fields.
    pub fn start_edit(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(story) = self.stories.iter().find(|story| story.id == id) else {
            return;
        };
        let fields = form_from(story);
        self.fill_form(fields, window, cx);
        self.panel = Some(Panel::Editing(Some(id.to_owned())));
        cx.notify();
    }

    fn fill_form(&mut self, fields: [String; 5], window: &mut Window, cx: &mut Context<Self>) {
        let [title, feature, criteria, files, body] = fields;
        self.form.title.update(cx, |input, cx| input.set_value(title, window, cx));
        self.form.feature.update(cx, |input, cx| input.set_value(feature, window, cx));
        self.form.criteria.update(cx, |input, cx| input.set_value(criteria, window, cx));
        self.form.files.update(cx, |input, cx| input.set_value(files, window, cx));
        self.form.body.update(cx, |input, cx| input.set_value(body, window, cx));
    }

    /// Writes the form: a new story, or the story being edited.
    pub fn save_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (title, feature) = (self.form.title.read(cx).value(), self.form.feature.read(cx).value());
        let (criteria, files, body) = (self.form.criteria.read(cx).value(), self.form.files.read(cx).value(), self.form.body.read(cx).value());
        let draft = match draft_from_form(&title, &feature, &criteria, &files, &body) {
            Ok(draft) => draft,
            Err(message) => {
                window.push_notification(Notification::error(message), cx);
                return;
            }
        };
        match self.panel.clone() {
            Some(Panel::Editing(Some(id))) => self.update(&id, draft, window, cx),
            _ => self.create(draft, window, cx),
        }
    }

    /// Writes a new story and shows it.
    pub fn create(&mut self, draft: NewStory, window: &mut Window, cx: &mut Context<Self>) {
        self.change("Creating the story", move |target| target.create(&draft).map(|story| Some(story.id)), window, cx);
    }

    /// Replaces the written parts of a story and shows it.
    pub fn update(&mut self, id: &str, draft: NewStory, window: &mut Window, cx: &mut Context<Self>) {
        let id = id.to_owned();
        self.change("Saving the story", move |target| target.update(&id, &draft).map(|story| Some(story.id)), window, cx);
    }

    /// Closes the form.
    pub fn cancel_form(&mut self, cx: &mut Context<Self>) {
        self.panel = None;
        cx.notify();
    }

    /// Moves a story to another status.
    pub fn set_status(&mut self, id: &str, status: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (id, status) = (id.to_owned(), status.to_owned());
        self.change("Changing the status", move |target| target.set_field(&id, "status", Some(&status)).map(|()| Some(id)), window, cx);
    }

    /// Archives a story as done.
    pub fn archive(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let id = id.to_owned();
        self.change("Archiving the story", move |target| target.archive(&id).map(|_| None), window, cx);
    }

    fn story_row(&self, index: usize, story: &Story, selected: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (hover, active, muted) = (theme.secondary, theme.list_active, theme.muted_foreground);
        let id = story.id.clone();
        v_flex()
            .id(("story", index))
            .test_support()
            .px_2()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .when(selected, move |row| row.bg(active))
            .hover(move |style| style.bg(hover))
            .on_click(cx.listener(move |view, _, _, cx| view.select(&id, cx)))
            .child(div().text_sm().truncate().child(format!("{} · {}", story.id, story.title)))
            .child(div().text_xs().text_color(muted).child(if story.feature.is_empty() { status_label(&story.status) } else { format!("{} · {}", story.feature, status_label(&story.status)) }))
    }

    fn list(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let query = self.search.read(cx).value().to_string();
        let visible: Vec<Story> = matching(&self.stories, &query).into_iter().cloned().collect();
        let current = match &self.panel {
            Some(Panel::Details(id)) | Some(Panel::Editing(Some(id))) => Some(id.clone()),
            _ => None,
        };
        let mut sections: Vec<AnyElement> = Vec::new();
        let mut index = 0;
        let mut groups: Vec<(String, Vec<&Story>)> = STATUSES.iter().map(|status| (status_label(status), with_status(&visible, status))).collect();
        groups.push(("other".to_owned(), with_other_status(&visible)));
        for (label, stories) in groups.into_iter().filter(|(_, stories)| !stories.is_empty()) {
            let rows: Vec<AnyElement> = stories
                .into_iter()
                .map(|story| {
                    index += 1;
                    self.story_row(index, story, current.as_deref() == Some(story.id.as_str()), cx).into_any_element()
                })
                .collect();
            sections.push(v_flex().gap_1().child(div().px_2().pt_2().text_xs().font_semibold().text_color(muted).child(label.to_uppercase())).children(rows).into_any_element());
        }
        let empty = (self.stories.is_empty() && !self.loading).then(|| div().px_2().text_sm().text_color(muted).child(NO_STORIES_LABEL));
        v_flex()
            .w(px(LIST_WIDTH))
            .flex_shrink_0()
            .gap_2()
            .child(Input::new(&self.search).small())
            .child(Button::new("story-create").small().icon(Icon::new(IconName::Plus)).label("New story").on_click(cx.listener(|view, _, window, cx| view.start_create(window, cx))))
            .child(v_flex().id("stories-list").flex_1().min_h_0().overflow_y_scroll().gap_1().children(empty).children(sections))
            .into_any_element()
    }

    fn details(&self, story: &Story, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let id = story.id.clone();
        let list = |label: &'static str, items: &[String]| {
            (!items.is_empty())
                .then(|| v_flex().gap_1().child(div().text_xs().font_semibold().text_color(muted).child(label)).children(items.iter().map(|item| div().text_sm().child(format!("• {item}")))))
        };
        let statuses = STATUSES.iter().map(|status| {
            let (id, wanted) = (story.id.clone(), (*status).to_owned());
            Button::new(("story-status", STATUSES.iter().position(|candidate| candidate == status).unwrap_or(0)))
                .ghost()
                .xsmall()
                .selected(story.status == *status)
                .label(status_label(status))
                .on_click(cx.listener(move |view, _, window, cx| view.set_status(&id, &wanted, window, cx)))
        });
        let (edit_id, archive_id) = (id.clone(), id);
        let actions = h_flex()
            .gap_2()
            .child(Button::new("story-edit").small().icon(Icon::new(IconName::Settings2)).label("Edit").on_click(cx.listener(move |view, _, window, cx| view.start_edit(&edit_id, window, cx))))
            .child(Button::new("story-archive").small().label("Archive").disabled(story.archived).on_click(cx.listener(move |view, _, window, cx| view.archive(&archive_id, window, cx))))
            .child(Button::new("story-run").small().primary().icon(Icon::new(IconName::Play)).label("Run").disabled(true).tooltip(RUN_UNAVAILABLE));
        v_flex()
            .id("story-details")
            .test_support()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().text_lg().font_semibold().child(format!("{} · {}", story.id, story.title)))
                    .child(Tag::secondary().small().child(status_label(&story.status))),
            )
            .children((!story.feature.is_empty()).then(|| div().text_sm().text_color(muted).child(format!("Feature: {}", story.feature))))
            .child(h_flex().gap_1().items_center().child(div().text_xs().text_color(muted).child("Move to")).children(statuses))
            .children(story.problem.clone().map(|problem| div().text_sm().text_color(cx.theme().danger).child(problem)))
            .children(list("ACCEPTANCE CRITERIA", &story.acceptance_criteria))
            .children(list("OWNED FILES", &story.owned_files))
            .children(list("DEPENDS ON", &story.depends_on))
            .children(story.worker.clone().map(|worker| div().text_sm().child(format!("Worker: {worker}"))))
            .children(story.branch.clone().map(|branch| div().text_sm().child(format!("Branch: {branch}"))))
            .child(div().pt_2().border_t_1().border_color(border).text_sm().child(SharedString::from(story.body.trim().to_owned())))
            .child(actions)
            .into_any_element()
    }

    fn editor(&self, editing: Option<&str>, cx: &mut Context<Self>) -> AnyElement {
        let title = editing.map_or_else(|| "New story".to_owned(), |id| format!("Edit {id}"));
        v_flex()
            .id("story-form")
            .test_support()
            .gap_2()
            .child(div().text_lg().font_semibold().child(title))
            .child(Input::new(&self.form.title))
            .child(Input::new(&self.form.feature))
            .child(Textarea::new(&self.form.criteria))
            .child(Textarea::new(&self.form.files))
            .child(Textarea::new(&self.form.body))
            .child(
                h_flex()
                    .gap_2()
                    .child(Button::new("story-save").primary().small().label("Save").on_click(cx.listener(|view, _, window, cx| view.save_form(window, cx))))
                    .child(Button::new("story-cancel").small().label("Cancel").on_click(cx.listener(|view, _, _, cx| view.cancel_form(cx)))),
            )
            .into_any_element()
    }
}

impl Render for StoriesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, muted) = (theme.background, theme.muted_foreground);
        if self.project.is_none() {
            return div().size_full().bg(background).flex().items_center().justify_center().text_color(muted).child(NO_PROJECT_LABEL).into_any_element();
        }
        let right = match self.panel.clone() {
            Some(Panel::Editing(editing)) => self.editor(editing.as_deref(), cx),
            Some(Panel::Details(id)) => match self.stories.iter().find(|story| story.id == id).cloned() {
                Some(story) => self.details(&story, cx),
                None => div().into_any_element(),
            },
            None => div().text_sm().text_color(muted).child("Pick a story, or create one.").into_any_element(),
        };
        let list = self.list(cx);
        div()
            .id("stories")
            .size_full()
            .bg(background)
            .flex()
            .justify_center()
            .child(h_flex().w_full().max_w(px(CONTENT_WIDTH)).h_full().gap_6().p_6().child(list).child(div().id("stories-panel").flex_1().min_w_0().overflow_y_scroll().child(right)))
            .into_any_element()
    }
}
