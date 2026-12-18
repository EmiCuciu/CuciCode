//! The Mockups part of the Team plugin screen: the project's mockups location and import location, its mockups in
//! sections (the location, each repo's `.mockups/`, the import location), and Undo, Save a copy, Open in the browser,
//! Attach to a ticket, Import, Pull, Update and Publish. It reads and writes through `cucicode_orchestration::mockups`,
//! off the UI thread, and re-reads the list every couple of seconds while it shows.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use cucicode_core::error::AppResult;
use cucicode_orchestration::manifest::Mockups as MockupScripts;
use cucicode_orchestration::mockups::{self, Mockup, MockupSection, MockupSettings, SectionSource};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Disableable, Sizable, StyledExt};
use gpui_kit::{div, prelude::*, px, AnyElement, Context, Entity, Hsla, IntoElement, PathPromptOptions, Render, Window};

use crate::bridge::Bridge;
use crate::mockups::{
    attached_note, mockup_line, published_note, pulled_note, section_title, section_where, selected_mockup, shown_sections, undo_note, update_line, LOCAL_BADGE, POLL_INTERVAL, REMOTE_BADGE,
};
use crate::pipelines::hub::now_ms;
use crate::team_plugin_screen::card;

const LABEL_WIDTH: f32 = 128.0;
const TICKET_WIDTH: f32 = 140.0;
const ROW_STRIDE: usize = 10_000;
const TITLE: &str = "Mockups";
const NOTE: &str = "HTML mockups the plugin's agents draw, in each repo's .mockups/ (never committed) unless the project names a mockups location. Personal, kept in .claude/cucicode/settings.local.json; agents get the location as ORCH_MOCKUPS_DIR.";
const LOCATION_LABEL: &str = "Mockups location";
const IMPORT_LABEL: &str = "Import location";
const FOLDER_PLACEHOLDER: &str = "A folder, or a Bitbucket link such as https://bitbucket.org/team/docs/src/main/mockups";
const TICKET_PLACEHOLDER: &str = "Ticket, e.g. WEB-12";
const MESSAGE_PLACEHOLDER: &str = "Commit message";
const EMPTY_TEXT: &str = "No mockups yet. Ask the chat to draw one, import a file or a folder, or pull one from a ticket.";
const NOTHING_HERE: &str = "Nothing here yet.";
const NOT_PUBLISHED: &str = "not published";
const SAVED_SETTINGS: &str = "Saved.";

/// The Mockups part of the selected project.
pub struct MockupsView {
    bridge: Rc<Bridge>,
    project: Option<PathBuf>,
    can_pull: bool,
    can_attach: bool,
    sections: Vec<MockupSection>,
    picked: Option<PathBuf>,
    location: Entity<InputState>,
    import: Entity<InputState>,
    message: Entity<InputState>,
    pull_ticket: Entity<InputState>,
    attach_ticket: Entity<InputState>,
    note: Option<(bool, String)>,
    busy: bool,
    reading: bool,
    painted: bool,
}

impl MockupsView {
    /// An empty part that re-reads its project's mockups every [`POLL_INTERVAL`] while it is drawn.
    pub fn new(bridge: Rc<Bridge>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = |placeholder: &'static str, window: &mut Window, cx: &mut Context<Self>| cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let (location, import) = (input(FOLDER_PLACEHOLDER, window, cx), input(FOLDER_PLACEHOLDER, window, cx));
        let (message, pull_ticket, attach_ticket) = (input(MESSAGE_PLACEHOLDER, window, cx), input(TICKET_PLACEHOLDER, window, cx), input(TICKET_PLACEHOLDER, window, cx));
        for field in [&location, &import] {
            cx.subscribe_in(field, window, |view: &mut Self, _, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    view.save_settings(window, cx);
                }
            })
            .detach();
        }
        cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor().timer(POLL_INTERVAL).await;
            if this.update_in(cx, |view, window, cx| view.tick(window, cx)).is_err() {
                break;
            }
        })
        .detach();
        Self {
            bridge,
            project: None,
            can_pull: false,
            can_attach: false,
            sections: Vec::new(),
            picked: None,
            location,
            import,
            message,
            pull_ticket,
            attach_ticket,
            note: None,
            busy: false,
            reading: false,
            painted: true,
        }
    }

    /// The sections as last read.
    pub fn sections(&self) -> &[MockupSection] {
        &self.sections
    }

    /// Which of the plugin's mockup scripts (pull, attach) the part offers.
    pub fn set_scripts(&mut self, scripts: Option<&MockupScripts>, cx: &mut Context<Self>) {
        self.can_pull = scripts.is_some_and(|scripts| scripts.pull.is_some());
        self.can_attach = scripts.is_some_and(|scripts| scripts.attach.is_some());
        cx.notify();
    }

    /// Sets the project and, each time the part opens, reads its settings and mockups and updates its linked folders.
    pub fn set_project(&mut self, project: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if self.project != project {
            self.project = project.clone();
            self.sections.clear();
            self.picked = None;
            self.note = None;
            self.load_settings(window, cx);
        }
        self.painted = true;
        self.reload(window, cx);
        if project.is_some() {
            self.update(window, cx);
        }
    }

    fn load_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let read = cx.background_spawn(async move { mockups::settings(&project) });
        cx.spawn_in(window, async move |this, cx| {
            let chosen = read.await;
            this.update_in(cx, |view, window, cx| match chosen {
                Ok(chosen) => {
                    view.location.update(cx, |state, cx| state.set_value(chosen.location.unwrap_or_default(), window, cx));
                    view.import.update(cx, |state, cx| state.set_value(chosen.import.unwrap_or_default(), window, cx));
                }
                Err(error) => view.note = Some((false, error.to_string())),
            })
            .ok();
        })
        .detach();
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.painted {
            return;
        }
        self.painted = false;
        self.reload(window, cx);
    }

    /// Reads the project's mockups off the UI thread.
    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.clone().filter(|_| !self.reading) else {
            return;
        };
        self.reading = true;
        let read = cx.background_spawn(async move { mockups::list(&project) });
        cx.spawn_in(window, async move |this, cx| {
            let listed = read.await;
            this.update_in(cx, |view, _, cx| {
                view.reading = false;
                match listed {
                    Ok(sections) => view.sections = sections,
                    Err(error) => log::warn!("reading the mockups failed: {error}"),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn blocking<T: Send + 'static>(cx: &Context<Self>, work: impl FnOnce() -> AppResult<T> + Send + 'static) -> impl Future<Output = Result<T, String>> + 'static {
        cx.background_spawn(async move { work().map_err(|error| error.to_string()) })
    }

    fn run<T: 'static>(
        &mut self,
        work: impl Future<Output = Result<T, String>> + 'static,
        done: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) -> Option<(bool, String)> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = true;
        self.note = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let outcome = work.await;
            this.update_in(cx, |view, window, cx| {
                view.busy = false;
                match outcome {
                    Ok(value) => {
                        if let Some(note) = done(view, value, window, cx) {
                            view.note = Some(note);
                        }
                    }
                    Err(error) => {
                        log::warn!("a mockups action failed: {error}");
                        view.note = Some((false, error));
                    }
                }
                view.reload(window, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn text(input: &Entity<InputState>, cx: &Context<Self>) -> String {
        input.read(cx).value().trim().to_owned()
    }

    fn save_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let chosen = MockupSettings { location: Some(Self::text(&self.location, cx)), import: Some(Self::text(&self.import, cx)) };
        let work = Self::blocking(cx, move || mockups::save_settings(&project, &chosen));
        self.run(
            work,
            |view, (), window, cx| {
                view.update(window, cx);
                Some((true, SAVED_SETTINGS.to_owned()))
            },
            window,
            cx,
        );
    }

    fn update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let work = Self::blocking(cx, move || mockups::update(&project));
        self.run(work, |_, _, _, _| None, window, cx);
    }

    fn publish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let message = Self::text(&self.message, cx);
        let work = Self::blocking(cx, move || mockups::publish(&project, &message));
        self.run(
            work,
            |view, status, window, cx| match status.error {
                Some(error) => Some((false, error)),
                None => {
                    view.message.update(cx, |state, cx| state.set_value("", window, cx));
                    Some((true, published_note(&status)))
                }
            },
            window,
            cx,
        );
    }

    fn import(&mut self, directories: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let paths = cx.prompt_for_paths(PathPromptOptions { files: !directories, directories, multiple: false, prompt: None });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(source) = paths.into_iter().next() else {
                return;
            };
            this.update_in(cx, |view, window, cx| {
                let work = Self::blocking(cx, move || mockups::import(&project, &source, None));
                view.run(
                    work,
                    |view, mockup: Mockup, _, _| {
                        let note = format!("Imported as {}.", mockup.file.display());
                        view.picked = Some(mockup.file);
                        Some((true, note))
                    },
                    window,
                    cx,
                );
            })
            .ok();
        })
        .detach();
    }

    fn pull(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let ticket = Self::text(&self.pull_ticket, cx);
        let shown = ticket.clone();
        let work = self.bridge.run(async move { mockups::pull(&project, &ticket, None).await.map_err(|error| error.to_string()) });
        self.run(
            async move { work.await.and_then(|outcome| outcome) },
            move |_, outcome, _, _| match outcome.error {
                Some(error) => Some((false, error)),
                None => Some((true, pulled_note(outcome.mockups.len(), &shown))),
            },
            window,
            cx,
        );
    }

    fn attach(&mut self, file: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let ticket = Self::text(&self.attach_ticket, cx);
        let shown = ticket.clone();
        let work = self.bridge.run(async move { mockups::attach(&project, &file, &ticket).await.map_err(|error| error.to_string()) });
        self.run(
            async move { work.await.and_then(|outcome| outcome) },
            move |_, outcome, _, _| match outcome.error {
                Some(error) => Some((false, error)),
                None => Some((true, attached_note(&shown, outcome.url.as_deref()))),
            },
            window,
            cx,
        );
    }

    fn undo(&mut self, file: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let work = Self::blocking(cx, move || mockups::undo(&project, &file));
        self.run(work, |_, left, _, _| Some((true, undo_note(left))), window, cx);
    }

    fn save_copy(&mut self, file: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let folder = file.parent().map(Path::to_path_buf).unwrap_or_default();
        let name = file.file_name().map(|name| name.to_string_lossy().into_owned());
        let chosen = cx.prompt_for_new_path(&folder, name.as_deref());
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(target))) = chosen.await else {
                return;
            };
            this.update_in(cx, |view, window, cx| {
                let note = format!("Saved a copy as {}.", target.display());
                let work = Self::blocking(cx, move || mockups::save_copy(&file, &target));
                view.run(work, move |_, (), _, _| Some((true, note)), window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn pick(&mut self, file: PathBuf, cx: &mut Context<Self>) {
        self.picked = Some(file);
        cx.notify();
    }

    fn labelled(label: &'static str, control: impl IntoElement, muted: Hsla) -> impl IntoElement {
        h_flex().gap_3().items_center().child(div().w(px(LABEL_WIDTH)).flex_shrink_0().text_sm().text_color(muted).child(label)).child(div().flex_1().child(control))
    }

    fn settings_rows(&self, muted: Hsla, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .gap_2()
            .child(Self::labelled(LOCATION_LABEL, Input::new(&self.location).small(), muted))
            .child(Self::labelled(IMPORT_LABEL, Input::new(&self.import).small(), muted))
            .child(
                h_flex()
                    .child(div().flex_1())
                    .child(Button::new("mockups-settings-save").small().label("Save").disabled(self.busy).on_click(cx.listener(|view, _, window, cx| view.save_settings(window, cx)))),
            )
            .into_any_element()
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .gap_2()
            .flex_wrap()
            .child(Button::new("mockups-reload").small().label("Reload").on_click(cx.listener(|view, _, window, cx| view.reload(window, cx))))
            .child(Button::new("mockups-update").small().label("Update").disabled(self.busy).on_click(cx.listener(|view, _, window, cx| view.update(window, cx))))
            .child(Button::new("mockups-import-file").small().label("Import a file…").disabled(self.busy).on_click(cx.listener(|view, _, window, cx| view.import(false, window, cx))))
            .child(Button::new("mockups-import-folder").small().label("Import a folder…").disabled(self.busy).on_click(cx.listener(|view, _, window, cx| view.import(true, window, cx))))
            .when(self.can_pull, |row| {
                row.child(div().flex_1())
                    .child(div().w(px(TICKET_WIDTH)).child(Input::new(&self.pull_ticket).small()))
                    .child(Button::new("mockups-pull").small().label("Pull from ticket").disabled(self.busy).on_click(cx.listener(|view, _, window, cx| view.pull(window, cx))))
            })
            .into_any_element()
    }

    fn selected_bar(&self, section: &MockupSection, mockup: &Mockup, muted: Hsla, border: Hsla, cx: &mut Context<Self>) -> AnyElement {
        let mono = cx.theme().mono_font_family.clone();
        let (open_file, undo_file, copy_file, attach_file) = (mockup.file.clone(), mockup.file.clone(), mockup.file.clone(), mockup.file.clone());
        let undo_label = format!("Undo ({})", mockup.undo_count);
        v_flex()
            .gap_2()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(border)
            .child(div().text_sm().font_semibold().child(mockup.title.clone()))
            .child(div().text_xs().text_color(muted).font_family(mono).child(mockup.file.display().to_string()))
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(Button::new("mockup-open").small().label("Open in the browser").on_click(move |_, _, cx| cx.open_with_system(&open_file)))
                    .when(!section.read_only, |row| {
                        row.child(
                            Button::new("mockup-undo")
                                .small()
                                .label(undo_label)
                                .disabled(self.busy || mockup.undo_count == 0)
                                .on_click(cx.listener(move |view, _, window, cx| view.undo(undo_file.clone(), window, cx))),
                        )
                    })
                    .child(Button::new("mockup-copy").small().label("Save a copy…").on_click(cx.listener(move |view, _, window, cx| view.save_copy(copy_file.clone(), window, cx))))
                    .when(self.can_attach, |row| {
                        row.child(div().flex_1()).child(div().w(px(TICKET_WIDTH)).child(Input::new(&self.attach_ticket).small())).child(
                            Button::new("mockup-attach").small().label("Attach").disabled(self.busy).on_click(cx.listener(move |view, _, window, cx| view.attach(attach_file.clone(), window, cx))),
                        )
                    }),
            )
            .into_any_element()
    }

    fn section_header(&self, index: usize, section: &MockupSection, muted: Hsla, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (accent, warning, bad, mono) = (theme.primary, theme.warning, theme.danger, theme.mono_font_family.clone());
        let now = now_ms() as f64;
        let badge = if section.remote.is_some() { REMOTE_BADGE } else { LOCAL_BADGE };
        let remote =
            section.remote.as_ref().map(|status| {
                let is_location = section.source == SectionSource::Location;
                let unpublished = status.unpublished.len();
                v_flex()
                    .gap_1()
                    .child(h_flex().gap_2().items_center().child(div().text_xs().text_color(muted).child(update_line(status, section.read_only, now))).child(
                        Button::new(("mockups-section-update", index)).ghost().xsmall().label("Update").disabled(self.busy).on_click(cx.listener(|view, _, window, cx| view.update(window, cx))),
                    ))
                    .children(status.error.clone().map(|error| div().text_xs().text_color(bad).child(error)))
                    .when(is_location, |column| {
                        column.child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .when(unpublished > 0, |row| row.child(div().text_xs().text_color(warning).child(format!("{unpublished} {NOT_PUBLISHED}"))))
                                .child(div().flex_1().child(Input::new(&self.message).small()))
                                .child(
                                    Button::new(("mockups-publish", index))
                                        .small()
                                        .primary()
                                        .label("Publish")
                                        .disabled(self.busy || unpublished == 0)
                                        .on_click(cx.listener(|view, _, window, cx| view.publish(window, cx))),
                                ),
                        )
                    })
            });
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .items_baseline()
                    .child(div().text_sm().font_semibold().child(section_title(section)))
                    .child(div().text_xs().text_color(if section.remote.is_some() { accent } else { muted }).child(badge))
                    .child(div().flex_1())
                    .child(div().text_xs().text_color(muted).child(section.mockups.len().to_string())),
            )
            .child(div().text_xs().text_color(muted).font_family(mono).child(section_where(section)))
            .children(remote)
            .into_any_element()
    }

    fn mockup_row(&self, id: usize, mockup: &Mockup, selected: bool, muted: Hsla, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (accent, warning) = (theme.primary, theme.warning);
        let file = mockup.file.clone();
        v_flex()
            .id(("mockup-row", id))
            .px_2()
            .py_1()
            .rounded_md()
            .when(selected, |row| row.border_1().border_color(accent))
            .cursor_pointer()
            .on_click(cx.listener(move |view, _, _, cx| view.pick(file.clone(), cx)))
            .child(
                h_flex()
                    .gap_2()
                    .items_baseline()
                    .child(div().text_sm().child(mockup.title.clone()))
                    .when(mockup.unpublished, |row| row.child(div().text_xs().text_color(warning).child(NOT_PUBLISHED))),
            )
            .child(div().text_xs().text_color(muted).child(mockup_line(mockup, now_ms() as f64)))
            .into_any_element()
    }
}

impl Render for MockupsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.painted = true;
        let theme = cx.theme();
        let (border, muted, ok, bad) = (theme.border, theme.muted_foreground, theme.success, theme.danger);
        let sections = self.sections.clone();
        let selected = selected_mockup(&sections, self.picked.as_deref());
        let selected_file = selected.map(|(_, mockup)| mockup.file.clone());
        let bar = selected.map(|(section, mockup)| self.selected_bar(section, mockup, muted, border, cx));
        let shown = shown_sections(&sections);
        let empty = shown.iter().all(|section| section.mockups.is_empty()).then(|| div().text_sm().text_color(muted).child(EMPTY_TEXT));
        let mut list: Vec<AnyElement> = Vec::new();
        for (index, section) in shown.iter().enumerate() {
            list.push(div().pt_2().border_t_1().border_color(border).child(self.section_header(index, section, muted, cx)).into_any_element());
            if section.mockups.is_empty() {
                list.push(div().text_xs().text_color(muted).child(NOTHING_HERE).into_any_element());
            }
            for (position, mockup) in section.mockups.iter().enumerate() {
                let is_selected = selected_file.as_deref() == Some(mockup.file.as_path());
                list.push(self.mockup_row(index * ROW_STRIDE + position, mockup, is_selected, muted, cx));
            }
        }
        let note = self.note.clone().map(|(good, text)| div().text_xs().text_color(if good { ok } else { bad }).child(text));
        card(TITLE, NOTE, muted, border).id("team-plugin-mockups").child(self.settings_rows(muted, cx)).child(self.toolbar(cx)).children(note).children(bar).children(empty).children(list)
    }
}
