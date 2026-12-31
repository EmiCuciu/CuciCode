//! The pipeline runs of one chat as live cards above its transcript: stages with their status, items, notes, reports,
//! activity and cost, and what a run waits for from the user (approve, confirm, form, comments, retry), plus the
//! pipelines the chat proposed and the questions the pipeline tools and stages ask.

use std::collections::{HashMap, HashSet};

use cucicode_orchestration::protocol::{CommentEdit, FailedAction, RunAnswer, RunStatus, RunView, RunWaiting, StageStatus, StageView};
use gpui_kit::base::{HandleEdge, TestSupportExt};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::text::TextView;
use gpui_kit::component::{h_flex, resize_handle, v_flex, ActiveTheme, Disableable, Sizable, StyledExt, Theme};
use gpui_kit::{div, prelude::*, px, AnyElement, Axis, Context, DragMoveEvent, ElementId, Entity, Hsla, IntoElement, Render, Window};

use super::form::FormTarget;
use super::hub::Hub;
use super::logic::{comment_place, is_active, is_resumable, run_label, run_meta, runs_of_chat, sent_comments, shown_stages, stage_activity, stage_meta, step_count, CardDraft};
use super::model::{PermissionPrompt, ProposalState};

const DOCK_MAX_HEIGHT: f32 = 480.0;
const DOCK_MIN_HEIGHT: f32 = 80.0;
const CHAT_MIN_HEIGHT: f32 = 220.0;
const CARD_MAX_WIDTH: f32 = 860.0;
const REPORT_MAX_HEIGHT: f32 = 320.0;
const FAILURE_MAX_HEIGHT: f32 = 240.0;
const EXCERPT_CONTEXT: usize = 3;
const ID_SPAN: usize = 1_000;
const PENDING_MARK: &str = "\u{25CB}";
const RUNNING_MARK: &str = "\u{25D0}";
const DONE_MARK: &str = "\u{2713}";
const SKIPPED_MARK: &str = "\u{21B7}";
const FAILED_MARK: &str = "\u{2715}";
const WAITING_MARK: &str = "\u{23F8}";
const RESUME_PLACEHOLDER: &str = "Optional: what the next agent should do differently";
const CONTINUE_INSTRUCTIONS: &str = "Your previous turn stopped before you finished, for example on a usage limit. Continue the task from where you left off: the changes you already made are still in the working tree, so check them and go on instead of starting over.";

struct WaitingUi {
    key: String,
    sent: bool,
    asks: Vec<(String, bool, Entity<TextareaState>)>,
    comments: HashMap<String, Entity<TextareaState>>,
    drafts: HashMap<String, CardDraft>,
    whole_hunks: HashSet<String>,
    asking_again: bool,
}

/// The cards of one chat's pipeline runs, proposals and questions.
pub struct RunDock {
    hub: Entity<Hub>,
    chat_id: String,
    project_id: String,
    waiting: HashMap<String, WaitingUi>,
    resume: HashMap<String, Entity<TextareaState>>,
    open_reports: HashSet<String>,
    height: Option<f32>,
}

/// The drag of the line under the run cards, which sets their height; it is also the drag's (empty) preview.
#[derive(Debug, Clone, Copy)]
struct DockEdge;

impl Render for DockEdge {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn stage_mark(status: StageStatus) -> &'static str {
    match status {
        StageStatus::Pending => PENDING_MARK,
        StageStatus::Running => RUNNING_MARK,
        StageStatus::Done => DONE_MARK,
        StageStatus::Skipped => SKIPPED_MARK,
        StageStatus::Failed => FAILED_MARK,
        StageStatus::Waiting => WAITING_MARK,
    }
}

fn stage_tone(status: StageStatus, theme: &Theme) -> Hsla {
    match status {
        StageStatus::Pending | StageStatus::Skipped => theme.muted_foreground,
        StageStatus::Running => theme.primary,
        StageStatus::Done => theme.success,
        StageStatus::Failed => theme.danger,
        StageStatus::Waiting => theme.warning,
    }
}

fn run_tone(status: RunStatus, theme: &Theme) -> Hsla {
    match status {
        RunStatus::Running => theme.primary,
        RunStatus::Waiting => theme.warning,
        RunStatus::Done => theme.success,
        RunStatus::Failed => theme.danger,
        RunStatus::Stopped => theme.muted_foreground,
    }
}

fn waiting_key(waiting: &RunWaiting) -> String {
    format!("{}:{}", waiting.kind(), waiting.stage_id())
}

impl RunDock {
    /// The dock of `chat_id`, which belongs to `project_id`.
    pub fn new(hub: Entity<Hub>, chat_id: String, project_id: String, cx: &mut Context<Self>) -> Self {
        cx.observe(&hub, |_, _, cx| cx.notify()).detach();
        Self { hub, chat_id, project_id, waiting: HashMap::new(), resume: HashMap::new(), open_reports: HashSet::new(), height: None }
    }

    /// The chat the dock belongs to.
    pub fn chat_id(&self) -> &str {
        &self.chat_id
    }

    fn line_input(window: &mut Window, cx: &mut Context<Self>, text: &str, placeholder: &str) -> Entity<TextareaState> {
        let placeholder = placeholder.to_owned();
        let input = cx.new(|cx| TextareaState::new(window, cx).rows(1).placeholder(placeholder));
        input.update(cx, |state, cx| state.set_value(text.to_owned(), window, cx));
        input
    }

    fn ensure_waiting(&mut self, run: &RunView, window: &mut Window, cx: &mut Context<Self>) {
        let Some(waiting) = &run.waiting else {
            self.waiting.remove(&run.id);
            return;
        };
        let key = waiting_key(waiting);
        if self.waiting.get(&run.id).is_some_and(|ui| ui.key == key) {
            return;
        }
        let mut ui = WaitingUi { key, sent: false, asks: Vec::new(), comments: HashMap::new(), drafts: HashMap::new(), whole_hunks: HashSet::new(), asking_again: false };
        match waiting {
            RunWaiting::Ask { fields, .. } => {
                for field in fields {
                    ui.asks.push((field.name.clone(), field.required, Self::line_input(window, cx, &field.value, &field.label)));
                }
            }
            RunWaiting::Edit { comments, .. } => {
                for comment in comments {
                    let input = cx.new(|cx| TextareaState::new(window, cx).rows(3));
                    input.update(cx, |state, cx| state.set_value(comment.text.clone(), window, cx));
                    ui.comments.insert(comment.id.clone(), input);
                    ui.drafts.insert(comment.id.clone(), CardDraft { ticked: true, text: comment.text.clone(), blocking: comment.blocking });
                }
            }
            _ => {}
        }
        self.waiting.insert(run.id.clone(), ui);
    }

    fn send_answer(&mut self, run_id: &str, answer: RunAnswer, cx: &mut Context<Self>) {
        let Some(ui) = self.waiting.get_mut(run_id) else {
            return;
        };
        if ui.sent {
            return;
        }
        ui.sent = true;
        let project = self.project_id.clone();
        self.hub.update(cx, |hub, cx| hub.answer(&project, run_id, &answer, cx));
        cx.notify();
    }

    fn collect_comments(&self, run: &RunView, cx: &gpui_kit::App) -> Vec<CommentEdit> {
        let Some(RunWaiting::Edit { comments, .. }) = &run.waiting else {
            return Vec::new();
        };
        let Some(ui) = self.waiting.get(&run.id) else {
            return Vec::new();
        };
        let drafts: HashMap<String, CardDraft> = ui
            .drafts
            .iter()
            .map(|(id, draft)| (id.clone(), CardDraft { text: ui.comments.get(id).map(|input| input.read(cx).value().to_string()).unwrap_or_else(|| draft.text.clone()), ..draft.clone() }))
            .collect();
        sent_comments(comments, &drafts)
    }

    fn send_continue(&mut self, run_id: &str, cx: &mut Context<Self>) {
        let Some(ui) = self.waiting.get_mut(run_id) else {
            return;
        };
        if ui.sent {
            return;
        }
        ui.sent = true;
        let project = self.project_id.clone();
        self.hub.update(cx, |hub, cx| hub.resume(&project, run_id, CONTINUE_INSTRUCTIONS, cx));
        cx.notify();
    }

    fn button_row(&self) -> gpui_kit::Div {
        h_flex().gap_2().flex_wrap().pt_2()
    }

    fn ask_again(&mut self, run_id: &str, asking: bool, cx: &mut Context<Self>) {
        if let Some(ui) = self.waiting.get_mut(run_id) {
            ui.asking_again = asking;
            cx.notify();
        }
    }

    fn answer_button(&self, id: ElementId, label: &str, run_id: &str, answer: RunAnswer, kind: ButtonKind, cx: &mut Context<Self>) -> AnyElement {
        let run_id = run_id.to_owned();
        let button = Button::new(id).small().label(label.to_owned());
        let button = match kind {
            ButtonKind::Primary => button.primary(),
            ButtonKind::Danger => button.danger(),
            ButtonKind::Plain => button,
        };
        button.on_click(cx.listener(move |dock, _, _, cx| dock.send_answer(&run_id, answer.clone(), cx))).into_any_element()
    }

    fn report_view(&self, id: (&'static str, usize), text: &str, max: f32, theme: &Theme) -> AnyElement {
        div()
            .id(id)
            .w_full()
            .max_h(px(max))
            .overflow_y_scroll()
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(TextView::markdown(id, text.to_owned()))
            .into_any_element()
    }

    fn report_tools(&self, ids: (ElementId, ElementId), run: &RunView, stage_id: &str, report: &str, cx: &mut Context<Self>) -> gpui_kit::Div {
        let (run_for_expand, stage_for_expand, report_for_expand) = (run.clone(), stage_id.to_owned(), report.to_owned());
        let (run_for_export, stage_for_export, report_for_export) = (run.clone(), stage_id.to_owned(), report.to_owned());
        h_flex()
            .gap_1()
            .child(Button::new(ids.0).ghost().xsmall().label("Expand").on_click(cx.listener(move |dock, _, _, cx| {
                dock.hub.update(cx, |hub, cx| hub.expand_report(&run_for_expand, &stage_for_expand, &report_for_expand, cx));
            })))
            .child(Button::new(ids.1).ghost().xsmall().label("Export (.md)").on_click(cx.listener(move |dock, _, _, cx| {
                dock.hub.update(cx, |hub, cx| hub.export_report(&run_for_export, &stage_for_export, &report_for_export, cx));
            })))
    }

    fn waiting_block(&mut self, index: usize, run: &RunView, waiting: &RunWaiting, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let sent = self.waiting.get(&run.id).is_some_and(|ui| ui.sent);
        let heading = |text: String| div().id(("waiting-text", index)).text_color(theme.warning).child(text);
        let mut block =
            v_flex().id(("waiting", index)).test_support().mt_2().p_2().gap_1().rounded_md().border_1().border_color(theme.warning).bg(theme.secondary).when(sent, |column| column.opacity(0.6));
        match waiting {
            RunWaiting::Gate { stage_id, report } => {
                let tools = (!report.is_empty()).then(|| self.report_tools((("expand", index).into(), ("export", index).into()), run, stage_id, report, cx));
                block = block
                    .child(h_flex().gap_2().items_center().child(div().flex_1().text_color(theme.warning).child(format!("Approve {stage_id} before the run goes on?"))).children(tools))
                    .when(!report.is_empty(), |column| column.child(self.report_view(("gate-report", index), report, REPORT_MAX_HEIGHT, &theme)))
                    .child(
                        self.button_row()
                            .child(self.answer_button(("approve", index).into(), "Approve", &run.id, RunAnswer::Gate { approve: true }, ButtonKind::Primary, cx))
                            .child(self.answer_button(("reject", index).into(), "Stop the run", &run.id, RunAnswer::Gate { approve: false }, ButtonKind::Danger, cx)),
                    );
            }
            RunWaiting::Confirm { text, report, skippable, again, .. } => {
                let no_label = if skippable.unwrap_or(false) { "No, skip this step" } else { "No, stop the run" };
                let asking_again = again.is_some() && self.waiting.get(&run.id).is_some_and(|ui| ui.asking_again);
                let question = if asking_again { again.clone().unwrap_or_default() } else { text.clone() };
                let buttons = if asking_again {
                    let run_id = run.id.clone();
                    self.button_row()
                        .child(self.answer_button(("confirm-sure", index).into(), "Yes, I'm sure", &run.id, RunAnswer::Confirm { yes: true }, ButtonKind::Danger, cx))
                        .child(Button::new(("confirm-cancel", index)).small().label("Cancel").on_click(cx.listener(move |dock, _, _, cx| dock.ask_again(&run_id, false, cx))))
                } else if again.is_some() {
                    let run_id = run.id.clone();
                    self.button_row()
                        .child(Button::new(("confirm-yes", index)).small().primary().label("Yes").on_click(cx.listener(move |dock, _, _, cx| dock.ask_again(&run_id, true, cx))))
                        .child(self.answer_button(("confirm-no", index).into(), no_label, &run.id, RunAnswer::Confirm { yes: false }, ButtonKind::Plain, cx))
                } else {
                    self.button_row().child(self.answer_button(("confirm-yes", index).into(), "Yes", &run.id, RunAnswer::Confirm { yes: true }, ButtonKind::Primary, cx)).child(self.answer_button(
                        ("confirm-no", index).into(),
                        no_label,
                        &run.id,
                        RunAnswer::Confirm { yes: false },
                        ButtonKind::Plain,
                        cx,
                    ))
                };
                block = block
                    .child(heading(question))
                    .children(report.as_ref().filter(|report| !report.is_empty()).map(|report| self.report_view(("confirm-report", index), report, REPORT_MAX_HEIGHT, &theme)))
                    .child(buttons);
            }
            RunWaiting::Ask { title, fields, .. } => {
                let inputs = self.waiting.get(&run.id).map(|ui| ui.asks.clone()).unwrap_or_default();
                let rows = fields.iter().zip(inputs.iter()).map(|(field, (_, _, input))| {
                    v_flex()
                        .gap_1()
                        .child(h_flex().gap_1().text_sm().child(field.label.clone()).when(field.required, |row| row.child(div().text_color(theme.danger).child("*"))))
                        .child(Textarea::new(input).aria_label(field.label.clone()))
                });
                let run_id = run.id.clone();
                block = block.child(heading(title.clone())).children(rows).child(self.button_row().child(Button::new(("ask-continue", index)).small().primary().label("Continue").on_click(
                    cx.listener(move |dock, _, _, cx| {
                        let Some(ui) = dock.waiting.get(&run_id) else {
                            return;
                        };
                        let values: Vec<(String, String)> = ui.asks.iter().map(|(name, _, input)| (name.clone(), input.read(cx).value().to_string())).collect();
                        if ui.asks.iter().zip(values.iter()).any(|((_, required, _), (_, text))| *required && text.trim().is_empty()) {
                            return;
                        }
                        dock.send_answer(&run_id, RunAnswer::Ask { values: cucicode_orchestration::ordered::OrderedMap(values) }, cx);
                    }),
                )));
            }
            RunWaiting::Edit { text, comments, report, purpose, .. } => {
                let fixing = purpose.as_deref() == Some("fix");
                block = block
                    .children(report.as_ref().filter(|report| !report.is_empty()).map(|report| self.report_view(("edit-report", index), report, REPORT_MAX_HEIGHT, &theme)))
                    .child(heading(text.clone()));
                for (position, comment) in comments.iter().enumerate() {
                    block = block.child(self.comment_card(index, position, run, comment, fixing, cx));
                }
                let chosen = self.collect_comments(run, cx).len();
                let (send_label, none_label) = if fixing { (format!("Fix {chosen} comment(s)"), "Fix none".to_owned()) } else { (format!("Add {chosen} comment(s)"), "Don't post".to_owned()) };
                let run_id = run.id.clone();
                let none_id = run.id.clone();
                block = block.child(
                    self.button_row()
                        .child(Button::new(("edit-send", index)).small().primary().disabled(chosen == 0).label(send_label).on_click(cx.listener(move |dock, _, _, cx| {
                            let Some(current) = dock.current_run(&run_id, cx) else {
                                return;
                            };
                            let comments = dock.collect_comments(&current, cx);
                            if !comments.is_empty() {
                                dock.send_answer(&run_id, RunAnswer::Edit { comments: Some(comments) }, cx);
                            }
                        })))
                        .child(
                            Button::new(("edit-none", index)).small().label(none_label).on_click(cx.listener(move |dock, _, _, cx| dock.send_answer(&none_id, RunAnswer::Edit { comments: None }, cx))),
                        ),
                );
            }
            RunWaiting::Failed { text, .. } => {
                block = block
                    .child(
                        div()
                            .id(("failure", index))
                            .max_h(px(FAILURE_MAX_HEIGHT))
                            .overflow_y_scroll()
                            .on_scroll(|_, _, cx| cx.stop_propagation())
                            .font_family(theme.mono_font_family.clone())
                            .text_xs()
                            .text_color(theme.danger)
                            .child(text.clone()),
                    )
                    .child(
                        self.button_row()
                            .child(Button::new(("continue", index)).small().primary().label("Resume where it stopped").on_click(cx.listener({
                                let run_id = run.id.clone();
                                move |dock, _, _, cx| dock.send_continue(&run_id, cx)
                            })))
                            .child(self.answer_button(("retry", index).into(), "Retry the stage", &run.id, RunAnswer::Failed { action: FailedAction::Retry }, ButtonKind::Plain, cx))
                            .child(self.answer_button(("skip", index).into(), "Skip it", &run.id, RunAnswer::Failed { action: FailedAction::Skip }, ButtonKind::Plain, cx))
                            .child(self.answer_button(("stop-failed", index).into(), "Stop the run", &run.id, RunAnswer::Failed { action: FailedAction::Stop }, ButtonKind::Danger, cx)),
                    );
            }
        }
        block.into_any_element()
    }

    fn current_run(&self, run_id: &str, cx: &gpui_kit::App) -> Option<RunView> {
        self.hub.read(cx).state.project(&self.project_id).and_then(|project| project.runs.get(run_id)).cloned()
    }

    fn comment_card(&mut self, index: usize, position: usize, run: &RunView, comment: &cucicode_orchestration::protocol::ReviewDraft, fixing: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let Some(ui) = self.waiting.get(&run.id) else {
            return div().into_any_element();
        };
        let draft = ui.drafts.get(&comment.id).cloned().unwrap_or(CardDraft { ticked: true, text: comment.text.clone(), blocking: comment.blocking });
        let input = ui.comments.get(&comment.id).cloned();
        let whole = ui.whole_hunks.contains(&comment.id);
        let (run_id, comment_id) = (run.id.clone(), comment.id.clone());
        let (tick_run, tick_id) = (run_id.clone(), comment_id.clone());
        let (block_run, block_id) = (run_id.clone(), comment_id.clone());
        let (hunk_run, hunk_id) = (run_id, comment_id);
        let card_id = index * ID_SPAN + position;
        let excerpt = comment.excerpt.as_ref().map(|excerpt| {
            let shown: Vec<(usize, &cucicode_orchestration::protocol::DiffLine)> =
                excerpt.lines.iter().enumerate().filter(|(at, _)| whole || (*at as i64 - excerpt.focus).unsigned_abs() as usize <= EXCERPT_CONTEXT).collect();
            let hidden = shown.len() < excerpt.lines.len();
            let rows = shown.iter().map(|(at, line)| {
                let tint = match line.kind.as_str() {
                    "+" => Some(theme.success.opacity(0.14)),
                    "-" => Some(theme.danger.opacity(0.14)),
                    _ => None,
                };
                let number = line.new.or(line.old).map(|number| number.to_string()).unwrap_or_default();
                h_flex()
                    .px_2()
                    .gap_2()
                    .when_some(tint, |row, tint| row.bg(tint))
                    .when(*at as i64 == excerpt.focus, |row| row.border_l_2().border_color(theme.primary))
                    .child(div().w(px(36.0)).text_color(theme.muted_foreground).child(number))
                    .child(format!("{}{}", line.kind, line.text))
            });
            v_flex()
                .id(("excerpt", card_id))
                .test_support()
                .font_family(theme.mono_font_family.clone())
                .text_xs()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .children(rows)
                .when(hidden || whole, |column| {
                    column.child(Button::new(("hunk", card_id)).ghost().xsmall().label(if whole { "show less" } else { "show the whole hunk" }).on_click(cx.listener(move |dock, _, _, cx| {
                        if let Some(ui) = dock.waiting.get_mut(&hunk_run) {
                            if !ui.whole_hunks.remove(&hunk_id) {
                                ui.whole_hunks.insert(hunk_id.clone());
                            }
                        }
                        cx.notify();
                    })))
                })
        });
        let outside = comment.excerpt.as_ref().filter(|excerpt| !excerpt.in_diff).map(|_| div().text_xs().text_color(theme.warning).child("outside the diff: goes on the file"));
        v_flex()
            .id(("comment", card_id))
            .test_support()
            .gap_1()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .when(!draft.ticked, |card| card.opacity(0.6))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(Checkbox::new(("tick", card_id)).checked(draft.ticked).on_click(cx.listener(move |dock, checked: &bool, _, cx| {
                        if let Some(draft) = dock.waiting.get_mut(&tick_run).and_then(|ui| ui.drafts.get_mut(&tick_id)) {
                            draft.ticked = *checked;
                        }
                        cx.notify();
                    })))
                    .child(div().text_xs().font_family(theme.mono_font_family.clone()).child(comment_place(comment)))
                    .child(div().text_xs().text_color(theme.muted_foreground).child(comment.reviewer.clone()))
                    .children(outside),
            )
            .children(excerpt)
            .children(input.map(|input| Textarea::new(&input).disabled(!draft.ticked).aria_label(format!("Comment on {}", comment_place(comment)))))
            .when(!fixing, |card| {
                card.child(Checkbox::new(("blocking", card_id)).label("Blocking").checked(draft.blocking).on_click(cx.listener(move |dock, checked: &bool, _, cx| {
                    if let Some(draft) = dock.waiting.get_mut(&block_run).and_then(|ui| ui.drafts.get_mut(&block_id)) {
                        draft.blocking = *checked;
                    }
                    cx.notify();
                })))
            })
            .into_any_element()
    }

    fn stage_row(&mut self, index: usize, position: usize, run: &RunView, stage: &StageView, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let key = format!("{}:{}", run.id, stage.id);
        let open = self.open_reports.contains(&key);
        let tone = stage_tone(stage.status, &theme);
        let items = stage.items.iter().map(|item| format!("{} {}", stage_mark(item.status), item.key)).collect::<Vec<_>>().join("  ");
        let note = stage.note.as_deref().and_then(|note| note.lines().next()).map(str::to_owned).filter(|note| !note.is_empty());
        let meta = stage_meta(stage);
        let steps = step_count(stage.steps);
        let activity = stage_activity(stage);
        let row_id = index * ID_SPAN + position;
        let report = stage.report.clone();
        let has_report = !report.is_empty();
        let toggle_key = key;
        v_flex()
            .id(("stage", row_id))
            .test_support()
            .child(
                h_flex()
                    .id(("stage-header", row_id))
                    .gap_2()
                    .items_baseline()
                    .text_sm()
                    .when(has_report, |row| row.cursor_pointer())
                    .on_click(cx.listener(move |dock, _, _, cx| {
                        if dock.open_reports.contains(&toggle_key) {
                            dock.open_reports.remove(&toggle_key);
                        } else {
                            dock.open_reports.insert(toggle_key.clone());
                        }
                        cx.notify();
                    }))
                    .child(div().text_color(tone).child(stage_mark(stage.status)))
                    .child(div().when(stage.status == StageStatus::Skipped, |name| name.text_color(theme.muted_foreground)).child(stage.id.clone()))
                    .when(!items.is_empty(), |row| row.child(div().min_w_0().truncate().text_xs().text_color(theme.muted_foreground).child(items)))
                    .when_some(note, |row, note| row.child(div().min_w_0().truncate().text_xs().text_color(theme.muted_foreground).child(note)))
                    .when(!meta.is_empty(), |row| row.child(div().flex_shrink_0().text_xs().text_color(theme.muted_foreground).child(meta)))
                    .when(!steps.is_empty(), |row| row.child(div().flex_shrink_0().text_xs().text_color(theme.primary).child(steps)))
                    .child(div().flex_1())
                    .when(has_report, |row| row.child(div().text_xs().text_color(theme.muted_foreground).child(if open { "hide report" } else { "report" }))),
            )
            .children((!activity.is_empty()).then(|| v_flex().ml_5().text_xs().text_color(theme.muted_foreground).children(activity.into_iter().map(|line| div().truncate().child(line)))))
            .when(open && has_report, |column| {
                let tools = self.report_tools((("stage-expand", row_id).into(), ("stage-export", row_id).into()), run, &stage.id, &report, cx);
                column.child(v_flex().ml_5().mt_1().gap_1().child(tools.justify_end()).child(self.report_view(("stage-report", row_id), &report, REPORT_MAX_HEIGHT, &theme)))
            })
            .into_any_element()
    }

    fn resume_form(&mut self, index: usize, run: &RunView, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let input = self.resume.entry(run.id.clone()).or_insert_with(|| Self::line_input(window, cx, "", RESUME_PLACEHOLDER)).clone();
        let (project, run_id, field) = (self.project_id.clone(), run.id.clone(), input.clone());
        h_flex()
            .gap_2()
            .mt_2()
            .items_end()
            .child(div().flex_1().child(Textarea::new(&input).aria_label("Instructions for the next agent")))
            .child(Button::new(("resume", index)).small().primary().label("Resume").on_click(cx.listener(move |dock, _, window, cx| {
                let text = field.read(cx).value().to_string();
                dock.hub.update(cx, |hub, cx| hub.resume(&project, &run_id, &text, cx));
                field.update(cx, |state, cx| state.set_value("", window, cx));
            })))
            .into_any_element()
    }

    fn posted(&self, index: usize, run: &RunView, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme().clone();
        let posted = run.posted.as_ref().filter(|posted| !posted.is_empty())?;
        let rows = posted.iter().enumerate().map(|(position, entry)| {
            let (label, tone) = match &entry.result {
                Some(result) if result.duplicate.is_some() => (format!("already on the PR ({})", result.duplicate.clone().unwrap_or_default()), theme.muted_foreground),
                Some(result) if result.ok => ("posted".to_owned(), theme.success),
                Some(_) => ("refused".to_owned(), theme.danger),
                None => ("no answer".to_owned(), theme.muted_foreground),
            };
            let url = entry.result.as_ref().and_then(|result| result.url.clone());
            h_flex()
                .w_full()
                .gap_2()
                .items_baseline()
                .text_xs()
                .child(div().flex_shrink_0().text_color(tone).child(label))
                .child(div().flex_1().min_w_0().truncate().font_family(theme.mono_font_family.clone()).child(comment_place(&entry.draft)))
                .when_some(url, |row, url| row.child(Button::new(("open-posted", index * ID_SPAN + position)).ghost().xsmall().label("open").on_click(move |_, _, cx| cx.open_url(&url))))
                .when_some(entry.result.as_ref().and_then(|result| result.error.clone()), |row, error| row.child(div().text_color(theme.danger).child(error)))
        });
        Some(v_flex().id(("posted", index)).mt_2().gap_1().children(rows).into_any_element())
    }

    fn run_card(&mut self, index: usize, run: &RunView, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.ensure_waiting(run, window, cx);
        let theme = cx.theme().clone();
        let tone = run_tone(run.status, &theme);
        let meta = run_meta(run);
        let (project, run_id) = (self.project_id.clone(), run.id.clone());
        let active = is_active(run);
        let stages: Vec<AnyElement> = shown_stages(&run.stages).into_iter().enumerate().map(|(position, stage)| self.stage_row(index, position, run, stage, cx)).collect();
        let waiting = run.waiting.clone().map(|waiting| self.waiting_block(index, run, &waiting, cx));
        let control = if active {
            Button::new(("run-stop", index))
                .ghost()
                .xsmall()
                .label("stop")
                .on_click(cx.listener(move |dock, _, _, cx| dock.hub.update(cx, |hub, cx| hub.stop(&project, &run_id, cx))))
                .into_any_element()
        } else {
            Button::new(("run-remove", index))
                .ghost()
                .xsmall()
                .label("remove")
                .on_click(cx.listener(move |dock, _, _, cx| dock.hub.update(cx, |hub, cx| hub.dismiss(&project, &run_id, cx))))
                .into_any_element()
        };
        v_flex()
            .id(("run", index))
            .test_support()
            .w_full()
            .min_w_0()
            .overflow_x_hidden()
            .p_3()
            .gap_1()
            .rounded_md()
            .border_1()
            .border_color(theme.primary.opacity(0.4))
            .bg(theme.secondary)
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().text_xs().text_color(theme.primary).child("PIPELINE"))
                    .child(div().font_semibold().min_w_0().truncate().child(run_label(run)))
                    .when_some(run.branch.clone(), |row, branch| row.child(div().text_xs().text_color(theme.muted_foreground).child(branch)))
                    .child(div().id(("run-status", index)).test_support().text_xs().text_color(tone).child(run.status.as_str()))
                    .when(!meta.is_empty(), |row| row.child(div().text_xs().text_color(theme.muted_foreground).child(meta)))
                    .child(div().flex_1())
                    .child(control),
            )
            .child(v_flex().gap_1().mt_1().children(stages))
            .children(waiting)
            .when_some(run.steer.clone(), |card, steer| card.child(div().mt_2().text_xs().text_color(theme.muted_foreground).child(format!("Waiting for the next agent: {steer}"))))
            .children(self.posted(index, run, cx))
            .when_some(run.error.clone(), |card, error| card.child(div().id(("run-error", index)).mt_2().text_color(theme.danger).child(error)))
            .when(is_resumable(run), |card| card.child(self.resume_form(index, run, window, cx)))
            .into_any_element()
    }

    fn proposal_card(&self, index: usize, entry: &ProposalState, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let proposal = entry.proposal.clone();
        let title = self
            .hub
            .read(cx)
            .state
            .project(&self.project_id)
            .and_then(|project| project.overview.as_ref())
            .and_then(|overview| overview.catalog.pipelines.iter().find(|pipeline| pipeline.name == proposal.pipeline))
            .map_or_else(|| proposal.pipeline.clone(), |pipeline| pipeline.title.clone());
        let inputs = serde_json::to_string_pretty(&proposal.inputs).unwrap_or_default();
        let (project, review, decline) = (self.project_id.clone(), proposal.clone(), proposal.proposal_id.clone());
        v_flex()
            .id(("proposal", index))
            .test_support()
            .w_full()
            .p_3()
            .gap_1()
            .rounded_md()
            .border_1()
            .border_color(theme.primary.opacity(0.6))
            .bg(theme.secondary)
            .child(div().text_xs().text_color(theme.primary).child("PIPELINE PROPOSED"))
            .child(div().child(format!("Claude proposes to run {title}.")))
            .child(div().max_h(px(FAILURE_MAX_HEIGHT)).overflow_hidden().font_family(theme.mono_font_family.clone()).text_xs().text_color(theme.muted_foreground).child(inputs))
            .child(
                self.button_row()
                    .child(Button::new(("proposal-start", index)).small().primary().label("Review and start").on_click(cx.listener(move |dock, _, window, cx| {
                        let target = FormTarget::Pipeline {
                            pipeline: review.pipeline.clone(),
                            repo: review.repo.clone(),
                            proposal_id: Some(review.proposal_id.clone()),
                            given: review.inputs.clone(),
                            alternatives: Vec::new(),
                        };
                        let project = project.clone();
                        dock.hub.update(cx, |hub, cx| hub.open_form(&project, target, window, cx));
                    })))
                    .child(
                        Button::new(("proposal-decline", index))
                            .small()
                            .danger()
                            .label("Decline")
                            .on_click(cx.listener(move |dock, _, _, cx| dock.hub.update(cx, |hub, cx| hub.respond_proposal(&decline, false, None, cx)))),
                    ),
            )
            .into_any_element()
    }

    fn permission_card(&self, index: usize, prompt: &PermissionPrompt, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let (allow, deny) = (prompt.id.clone(), prompt.id.clone());
        v_flex()
            .id(("stage-permission", index))
            .test_support()
            .w_full()
            .p_3()
            .gap_1()
            .rounded_md()
            .border_1()
            .border_color(theme.warning)
            .bg(theme.secondary)
            .child(div().text_color(theme.warning).child(format!("{} asks for permission", prompt.label)))
            .child(div().font_family(theme.mono_font_family.clone()).text_xs().child(prompt.summary.clone()))
            .children(prompt.description.clone().map(|text| div().text_xs().text_color(theme.muted_foreground).child(text)))
            .child(
                self.button_row()
                    .child(
                        Button::new(("stage-allow", index))
                            .small()
                            .primary()
                            .label("Allow")
                            .on_click(cx.listener(move |dock, _, _, cx| dock.hub.update(cx, |hub, cx| hub.answer_permission(&allow, true, cx)))),
                    )
                    .child(
                        Button::new(("stage-deny", index))
                            .small()
                            .danger()
                            .label("Deny")
                            .on_click(cx.listener(move |dock, _, _, cx| dock.hub.update(cx, |hub, cx| hub.answer_permission(&deny, false, cx)))),
                    ),
            )
            .into_any_element()
    }

    fn ask_card(&self, index: usize, id: &str, title: &str, description: Option<&str>, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let (yes, no) = (id.to_owned(), id.to_owned());
        v_flex()
            .id(("question", index))
            .test_support()
            .w_full()
            .p_3()
            .gap_1()
            .rounded_md()
            .border_1()
            .border_color(theme.warning)
            .bg(theme.secondary)
            .child(div().text_color(theme.warning).child(title.to_owned()))
            .children(description.map(|text| div().text_xs().text_color(theme.muted_foreground).child(text.to_owned())))
            .child(
                self.button_row()
                    .child(
                        Button::new(("question-yes", index)).small().primary().label("Yes").on_click(cx.listener(move |dock, _, _, cx| dock.hub.update(cx, |hub, cx| hub.answer_ask(&yes, true, cx)))),
                    )
                    .child(Button::new(("question-no", index)).small().label("No").on_click(cx.listener(move |dock, _, _, cx| dock.hub.update(cx, |hub, cx| hub.answer_ask(&no, false, cx))))),
            )
            .into_any_element()
    }
}

#[derive(Clone, Copy)]
enum ButtonKind {
    Primary,
    Danger,
    Plain,
}

impl Render for RunDock {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hub = self.hub.read(cx);
        let runs: Vec<RunView> = hub.state.project(&self.project_id).map(|project| runs_of_chat(project.runs.values(), &self.chat_id).into_iter().cloned().collect()).unwrap_or_default();
        let proposals: Vec<ProposalState> = hub.state.open_proposals(&self.chat_id).into_iter().cloned().collect();
        let permissions: Vec<PermissionPrompt> = hub
            .state
            .permissions
            .iter()
            .filter(|prompt| prompt.chat_id == self.chat_id)
            .map(|prompt| PermissionPrompt {
                id: prompt.id.clone(),
                chat_id: prompt.chat_id.clone(),
                label: prompt.label.clone(),
                owner: prompt.owner.clone(),
                tool_name: prompt.tool_name.clone(),
                summary: prompt.summary.clone(),
                description: prompt.description.clone(),
                input: prompt.input.clone(),
                reply: None,
            })
            .collect();
        let asks: Vec<(String, String, Option<String>)> =
            hub.state.asks.iter().filter(|ask| ask.chat_id == self.chat_id).map(|ask| (ask.id.clone(), ask.question.title.clone(), ask.question.description.clone())).collect();
        let live: HashSet<String> = runs.iter().map(|run| run.id.clone()).collect();
        self.waiting.retain(|id, _| live.contains(id));
        self.resume.retain(|id, _| live.contains(id));
        if runs.is_empty() && proposals.is_empty() && permissions.is_empty() && asks.is_empty() {
            return div().id("run-dock-empty").into_any_element();
        }
        let mut cards: Vec<AnyElement> = Vec::new();
        for (index, run) in runs.iter().enumerate() {
            cards.push(self.run_card(index, run, window, cx));
        }
        for (index, entry) in proposals.iter().enumerate() {
            cards.push(self.proposal_card(index, entry, cx));
        }
        for (index, prompt) in permissions.iter().enumerate() {
            cards.push(self.permission_card(index, prompt, cx));
        }
        for (index, (id, title, description)) in asks.iter().enumerate() {
            cards.push(self.ask_card(index, id, title, description.as_deref(), cx));
        }
        let border = cx.theme().border;
        let cards = div()
            .id("run-dock")
            .test_support()
            .w_full()
            .h_full()
            .when(self.height.is_none(), |cards| cards.max_h(px(DOCK_MAX_HEIGHT)))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .px_4()
            .py_2()
            .child(v_flex().flex_shrink_0().w_full().max_w(px(CARD_MAX_WIDTH)).gap_2().children(cards));
        div()
            .relative()
            .w_full()
            .flex_shrink_0()
            .border_b_1()
            .border_color(border)
            .when_some(self.height, |frame, height| frame.h(px(height)))
            .on_drag_move(cx.listener(|dock, event: &DragMoveEvent<DockEdge>, window, cx| {
                let room = (f32::from(window.viewport_size().height) - CHAT_MIN_HEIGHT).max(DOCK_MIN_HEIGHT);
                dock.height = Some(f32::from(event.event.position.y - event.bounds.top()).clamp(DOCK_MIN_HEIGHT, room));
                cx.notify();
            }))
            .child(cards)
            .child(resize_handle::<DockEdge, DockEdge>("run-dock-edge", Axis::Vertical).inside(HandleEdge::Trailing).on_drag(DockEdge, |edge, _, _, cx| cx.new(|_| *edge)))
            .into_any_element()
    }
}
