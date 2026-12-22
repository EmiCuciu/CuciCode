//! How each transcript row is drawn: bubbles, Markdown, collapsible thinking and tool rows, permission cards and turn lines.

use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::base::{ObservedElement, TestSupportExt};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Disableable, Icon, IconName, Sizable, StyledExt, Theme, WindowExt};
use gpui_kit::{div, prelude::*, px, AnyElement, App, ClickEvent, ClipboardItem, ElementId, Entity, Hsla, IntoElement, SharedString, StyleRefinement, Window};

use crate::chat::{ChatView, Link};
use crate::code_palette;
use crate::diff::{DiffKind, DiffPreview};
use crate::format::{clip, format_cost, format_duration, pluralize};
use crate::question::{self, Question, ASK_USER_QUESTION};
use crate::timeline::{AgentState, Outcome, Row, RunState, Step};

const CONTENT_WIDTH: f32 = 860.0;
const BUBBLE_WIDTH: f32 = 680.0;
const RESULT_ROW_MAX_CHARS: usize = 100_000;
const RESULT_MAX_HEIGHT: f32 = 320.0;
const RESULT_SHOW_ALL_LINES: usize = 12;
const DIFF_MAX_HEIGHT: f32 = 360.0;
const DIFF_TINT: f32 = 0.16;
const FULL_RESULT_WIDTH: f32 = 920.0;
const FULL_RESULT_HEIGHT: f32 = 560.0;
const DRAFT_ID: &str = "draft";
const REWIND_LABEL: &str = "Rewind files to here";
const REWIND_TOOLTIP: &str = "Restores files Claude edited after this message. Shell commands and subagent edits are not undone.";
const FORK_LABEL: &str = "Fork from here";
const FORK_TOOLTIP: &str = "Copies the conversation up to this message into a new session and opens it in a new tab.";
const COPY_REPLY_LABEL: &str = "Copy";
const COPY_REPLY_TOOLTIP: &str = "Copies Claude's answer from this turn";
const REPLY_SEPARATOR: &str = "\n\n";
const ENGINE_CUT_NOTE: &str = "The engine keeps only the start of a very long result.";
const STEPS_SHOWN: usize = 40;
const AGENT_RUNNING_LABEL: &str = "running";
const AGENT_DONE_LABEL: &str = "done";
const AGENT_FAILED_LABEL: &str = "failed";
const AGENT_STOPPED_LABEL: &str = "stopped";

fn steps_label(nested: usize) -> String {
    if nested == 1 {
        "· 1 step".to_owned()
    } else {
        format!("· {nested} steps")
    }
}

/// The word a subagent's state is shown with.
pub fn agent_label(state: AgentState) -> &'static str {
    match state {
        AgentState::Running => AGENT_RUNNING_LABEL,
        AgentState::Done => AGENT_DONE_LABEL,
        AgentState::Failed => AGENT_FAILED_LABEL,
        AgentState::Stopped => AGENT_STOPPED_LABEL,
    }
}

/// The colour a subagent's state is shown in.
pub fn agent_tone(state: AgentState, theme: &Theme) -> Hsla {
    match state {
        AgentState::Done => theme.success,
        AgentState::Failed => theme.danger,
        AgentState::Running | AgentState::Stopped => theme.muted_foreground,
    }
}

fn outcome_label(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Allowed => "Allowed",
        Outcome::Denied => "Denied",
        Outcome::Cancelled => "Cancelled",
    }
}

/// Draws row `index` of the chat; the index one past the last row is the reply that is still streaming.
pub fn render_row(chat: &Entity<ChatView>, index: usize, cx: &App) -> AnyElement {
    let view = chat.read(cx);
    let theme = cx.theme();
    let content = match view.transcript.rows.get(index) {
        None => assistant(DRAFT_ID.into(), view.transcript.draft.clone(), theme),
        Some(Row::User { text, attachments, .. }) => user(chat, index, text, *attachments, view.link() == Link::Open, theme),
        Some(Row::Assistant { text }) => assistant(("assistant", index).into(), text.clone(), theme),
        Some(Row::Thinking { text }) => thinking(chat, index, text, view.expanded.contains(&index), theme),
        Some(Row::Tool { name, summary, result, failed, truncated, steps, diff, agent, .. }) => {
            let pending = match agent {
                Some(state) => *state == AgentState::Running,
                None => result.is_none() && view.transcript.run_state != RunState::Idle,
            };
            let line =
                ToolLine { name, summary, result: result.as_deref(), failed: *failed, truncated: *truncated, steps, open: view.expanded.contains(&index), pending, diff: diff.as_ref(), agent: *agent };
            tool(chat, index, line, theme)
        }
        Some(Row::Permission { request_id, tool, summary, title, description, can_remember, outcome }) => {
            let prompt = Prompt { request_id, tool, summary, title: title.as_deref(), description: description.as_deref(), can_remember: *can_remember, outcome: *outcome };
            permission(chat, index, &prompt, view, theme)
        }
        Some(Row::Notice { error, text }) => notice(*error, text, theme),
        Some(Row::TurnEnd { cost_usd, duration_ms, failed }) => turn_end(index, reply_before(&view.transcript.rows, index), *cost_usd, *duration_ms, *failed, theme),
    };
    div().w_full().flex().justify_center().px_4().child(div().w_full().max_w(px(CONTENT_WIDTH)).child(content)).into_any_element()
}

fn user(chat: &Entity<ChatView>, index: usize, text: &str, attachments: usize, can_act: bool, theme: &Theme) -> AnyElement {
    let (rewind_chat, fork_chat) = (chat.clone(), chat.clone());
    let actions = can_act.then(|| {
        h_flex()
            .gap_1()
            .justify_end()
            .child(
                Button::new(("rewind-files", index))
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(AssetIcon::Undo2))
                    .label(REWIND_LABEL)
                    .tooltip(REWIND_TOOLTIP)
                    .on_click(move |_, window, cx| rewind_chat.update(cx, |view, cx| view.request_rewind(index, window, cx))),
            )
            .child(
                Button::new(("fork-from", index))
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(AssetIcon::GitFork))
                    .label(FORK_LABEL)
                    .tooltip(FORK_TOOLTIP)
                    .on_click(move |_, window, cx| fork_chat.update(cx, |view, cx| view.fork_from(index, window, cx))),
            )
    });
    let note = (attachments > 0).then(|| {
        h_flex()
            .id(("user-attachments", index))
            .gap_1()
            .items_center()
            .pt_1()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(Icon::new(AssetIcon::Paperclip).xsmall())
            .child(pluralize(attachments, "attachment"))
    });
    let bubble = v_flex()
        .max_w(px(BUBBLE_WIDTH))
        .px_3()
        .py_2()
        .rounded_lg()
        .bg(theme.secondary)
        .when(!text.is_empty(), |column| column.child(TextView::markdown(("user", index), text.to_owned())))
        .children(note);
    v_flex().items_end().child(bubble).children(actions).into_any_element()
}

fn code_block_style(theme: &Theme) -> TextViewStyle {
    let dark = theme.mode.is_dark();
    let (background, foreground) = code_palette::block_colors(dark);
    let mut block = StyleRefinement { background: Some(background.into()), ..StyleRefinement::default() };
    block.text.color = Some(foreground);
    let mut style = TextViewStyle::default().code_block(block);
    style.highlight_theme = code_palette::highlight_theme(dark);
    style
}

/// Claude's answer in the turn that ends at row `end`: its text rows after the last message of the person.
pub fn reply_before(rows: &[Row], end: usize) -> String {
    let start = rows[..end.min(rows.len())].iter().rposition(|row| matches!(row, Row::User { .. })).map_or(0, |user| user + 1);
    rows[start..end.min(rows.len())]
        .iter()
        .filter_map(|row| match row {
            Row::Assistant { text } if !text.trim().is_empty() => Some(text.trim()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(REPLY_SEPARATOR)
}

fn assistant(id: ElementId, text: String, theme: &Theme) -> AnyElement {
    div()
        .py_1()
        .child(
            TextView::markdown(id, text).style(code_block_style(theme)).code_block_actions(|block, _, cx| code_block_header(block.lang().map(|lang| lang.to_string()), block.code().to_string(), cx)),
        )
        .into_any_element()
}

fn code_block_header(language: Option<String>, code: String, cx: &App) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    h_flex()
        .gap_2()
        .items_center()
        .children(language.filter(|language| !language.is_empty()).map(|language| div().text_xs().text_color(muted).child(language)))
        .child(Button::new("copy-code").ghost().xsmall().icon(Icon::new(IconName::Copy)).label("Copy").on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(code.clone()))))
}

fn toggle_header(chat: &Entity<ChatView>, id: impl Into<ElementId>, index: usize, theme: &Theme) -> ObservedElement<gpui_kit::Stateful<gpui_kit::Div>> {
    let chat = chat.clone();
    let hover = theme.secondary;
    h_flex()
        .id(id)
        .test_support()
        .gap_2()
        .items_center()
        .px_2()
        .py_1()
        .rounded_md()
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .on_click(move |_, _, cx| chat.update(cx, |view, cx| view.toggle_row(index, cx)))
}

fn chevron(open: bool, theme: &Theme) -> Icon {
    Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).small().text_color(theme.muted_foreground)
}

fn thinking(chat: &Entity<ChatView>, index: usize, text: &str, open: bool, theme: &Theme) -> AnyElement {
    let header = toggle_header(chat, ("thinking", index), index, theme).text_sm().text_color(theme.muted_foreground).child(chevron(open, theme)).child("Thinking");
    v_flex()
        .child(header)
        .when(open, |column| {
            column.child(div().ml_6().pl_3().border_l_2().border_color(theme.border).text_color(theme.muted_foreground).child(TextView::markdown(("thought", index), text.to_owned())))
        })
        .into_any_element()
}

struct ToolLine<'a> {
    name: &'a str,
    summary: &'a str,
    result: Option<&'a str>,
    failed: bool,
    truncated: bool,
    steps: &'a [Step],
    open: bool,
    pending: bool,
    diff: Option<&'a DiffPreview>,
    agent: Option<AgentState>,
}

fn diff_tint(kind: DiffKind, theme: &Theme) -> Option<Hsla> {
    match kind {
        DiffKind::Added => Some(theme.success.opacity(DIFF_TINT)),
        DiffKind::Removed => Some(theme.danger.opacity(DIFF_TINT)),
        DiffKind::Context | DiffKind::Gap => None,
    }
}

fn diff_marker(kind: DiffKind) -> &'static str {
    match kind {
        DiffKind::Added => "+ ",
        DiffKind::Removed => "- ",
        DiffKind::Context => "  ",
        DiffKind::Gap => "⋯",
    }
}

fn diff_view(id: impl Into<ElementId>, diff: &DiffPreview, theme: &Theme) -> AnyElement {
    let (added, removed) = diff.counts();
    let header = h_flex()
        .gap_2()
        .px_2()
        .pt_1()
        .text_xs()
        .child(div().flex_1().min_w_0().truncate().font_family(theme.mono_font_family.clone()).child(diff.path.clone()))
        .child(div().text_color(theme.success).child(format!("+{added}")))
        .child(div().text_color(theme.danger).child(format!("-{removed}")));
    let lines = diff.lines.iter().map(|line| div().w_full().px_2().when_some(diff_tint(line.kind, theme), |row, tint| row.bg(tint)).child(format!("{}{}", diff_marker(line.kind), line.text)));
    let more = (diff.hidden > 0).then(|| div().px_2().text_color(theme.muted_foreground).child(format!("… {} more lines", diff.hidden)));
    let body = v_flex()
        .id(id)
        .test_support()
        .max_h(px(DIFF_MAX_HEIGHT))
        .overflow_y_scroll()
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .font_family(theme.mono_font_family.clone())
        .text_xs()
        .children(lines)
        .children(more);
    v_flex().rounded_md().bg(theme.secondary).child(header).child(body).into_any_element()
}

fn show_all_dialog(index: usize, name: String, text: String) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    move |_, window, cx| {
        let (name, text) = (name.clone(), SharedString::from(text.clone()));
        window.open_dialog(cx, move |dialog, _, _| {
            let text = text.clone();
            dialog.title(name.clone()).w(px(FULL_RESULT_WIDTH)).content(move |content, _, cx| {
                let font = cx.theme().mono_font_family.clone();
                content.child(
                    div().id(("full-result", index)).max_h(px(FULL_RESULT_HEIGHT)).overflow_y_scroll().on_scroll(|_, _, cx| cx.stop_propagation()).font_family(font).text_xs().child(text.clone()),
                )
            })
        });
    }
}

fn result_view(index: usize, name: &str, result: &str, line: &ToolLine, theme: &Theme) -> AnyElement {
    let (shown, clipped) = clip(result, RESULT_ROW_MAX_CHARS);
    let long = clipped || line.truncated || result.lines().count() > RESULT_SHOW_ALL_LINES;
    let text = div()
        .id(("result", index))
        .test_support()
        .p_2()
        .max_h(px(RESULT_MAX_HEIGHT))
        .overflow_y_scroll()
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .rounded_md()
        .bg(theme.secondary)
        .text_xs()
        .font_family(theme.mono_font_family.clone())
        .text_color(if line.failed { theme.danger } else { theme.foreground })
        .child(shown.to_owned());
    let footer = long.then(|| {
        h_flex()
            .gap_2()
            .items_center()
            .child(Button::new(("show-all", index)).ghost().xsmall().label("Show all").on_click(show_all_dialog(index, name.to_owned(), result.to_owned())))
            .when(line.truncated, |row| row.child(div().text_xs().text_color(theme.muted_foreground).child(ENGINE_CUT_NOTE)))
    });
    v_flex().gap_1().child(text).children(footer).into_any_element()
}

fn tool(chat: &Entity<ChatView>, index: usize, line: ToolLine, theme: &Theme) -> AnyElement {
    let tone = if line.failed { theme.danger } else { theme.muted_foreground };
    let icon = if line.failed { IconName::CircleAlert } else { IconName::SquareTerminal };
    let header = toggle_header(chat, ("tool", index), index, theme)
        .text_sm()
        .child(chevron(line.open, theme))
        .child(Icon::new(icon).small().text_color(tone))
        .child(div().font_semibold().text_color(if line.failed { theme.danger } else { theme.foreground }).child(line.name.to_owned()))
        .child(div().flex_1().min_w_0().truncate().text_color(tone).child(line.summary.to_owned()))
        .when(!line.steps.is_empty(), |row| row.child(div().text_xs().text_color(theme.muted_foreground).child(steps_label(line.steps.len()))))
        .children(line.agent.map(|state| div().text_xs().text_color(agent_tone(state, theme)).child(agent_label(state))))
        .when(line.pending, |row| row.child(Spinner::new().xsmall()));
    let body = line.open.then(|| {
        v_flex()
            .ml_6()
            .mt_1()
            .gap_1()
            .children((!line.steps.is_empty()).then(|| steps_view(index, line.steps, theme)))
            .children(line.diff.map(|diff| diff_view(("diff", index), diff, theme)))
            .children(line.result.map(|result| result_view(index, line.name, result, &line, theme)))
    });
    v_flex().child(header).children(body).into_any_element()
}

fn step_view(row: usize, position: usize, step: &Step, theme: &Theme) -> AnyElement {
    match step {
        Step::Text(text) => div().text_sm().text_color(theme.muted_foreground).child(text.clone()).into_any_element(),
        Step::Tool { name, summary, diff } => v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .text_xs()
                    .child(Icon::new(IconName::SquareTerminal).xsmall().text_color(theme.muted_foreground))
                    .child(div().font_semibold().child(name.clone()))
                    .child(div().flex_1().min_w_0().truncate().text_color(theme.muted_foreground).font_family(theme.mono_font_family.clone()).child(summary.clone())),
            )
            .children(diff.as_ref().map(|diff| diff_view(SharedString::from(format!("step-diff-{row}-{position}")), diff, theme)))
            .into_any_element(),
    }
}

fn steps_view(row: usize, steps: &[Step], theme: &Theme) -> AnyElement {
    let skipped = steps.len().saturating_sub(STEPS_SHOWN);
    let earlier = (skipped > 0).then(|| div().text_xs().text_color(theme.muted_foreground).child(format!("… {} earlier", pluralize(skipped, "step"))));
    let shown = steps.iter().enumerate().skip(skipped).map(|(position, step)| step_view(row, position, step, theme));
    v_flex().gap_1().pl_2().border_l_1().border_color(theme.border).children(earlier).children(shown).into_any_element()
}

struct Prompt<'a> {
    request_id: &'a str,
    tool: &'a str,
    summary: &'a str,
    title: Option<&'a str>,
    description: Option<&'a str>,
    can_remember: bool,
    outcome: Option<Outcome>,
}

fn permission(chat: &Entity<ChatView>, index: usize, prompt: &Prompt, view: &ChatView, theme: &Theme) -> AnyElement {
    if let Some(outcome) = prompt.outcome {
        let tone = if outcome == Outcome::Allowed { theme.success } else { theme.muted_foreground };
        return h_flex()
            .gap_2()
            .items_center()
            .px_2()
            .py_1()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(Icon::new(if outcome == Outcome::Allowed { IconName::CircleCheck } else { IconName::CircleX }).small().text_color(tone))
            .child(div().text_color(tone).child(outcome_label(outcome)))
            .child(div().font_semibold().child(prompt.tool.to_owned()))
            .child(div().flex_1().min_w_0().truncate().child(prompt.summary.to_owned()))
            .into_any_element();
    }
    let questions = if prompt.tool == ASK_USER_QUESTION { view.transcript.prompt_input(prompt.request_id).map(question::parse_questions).unwrap_or_default() } else { Vec::new() };
    let card = v_flex().gap_2().p_3().rounded_lg().border_1().border_color(theme.warning).bg(theme.secondary).child(
        h_flex()
            .gap_2()
            .items_center()
            .child(Icon::new(IconName::TriangleAlert).small().text_color(theme.warning))
            .child(div().font_semibold().child(prompt.title.map_or_else(|| format!("Claude wants to use {}", prompt.tool), str::to_owned))),
    );
    let card = card.children(prompt.description.map(|description| div().text_sm().text_color(theme.muted_foreground).child(description.to_owned())));
    if questions.is_empty() {
        let card = card.child(div().text_sm().font_family(theme.mono_font_family.clone()).child(prompt.summary.to_owned()));
        card.child(permission_buttons(chat, index, prompt)).into_any_element()
    } else {
        questions_card(chat, index, prompt, &questions, view, card, theme)
    }
}

fn permission_buttons(chat: &Entity<ChatView>, index: usize, prompt: &Prompt) -> impl IntoElement {
    let respond = |allow: bool, remember: bool| {
        let chat = chat.clone();
        let request_id = prompt.request_id.to_owned();
        move |_: &gpui_kit::ClickEvent, window: &mut gpui_kit::Window, cx: &mut App| chat.update(cx, |view, cx| view.respond(&request_id, allow, remember, None, window, cx))
    };
    h_flex()
        .gap_2()
        .child(Button::new(("allow", index)).primary().small().label("Allow").on_click(respond(true, false)))
        .when(prompt.can_remember, |row| row.child(Button::new(("always-allow", index)).small().label("Always allow").on_click(respond(true, true))))
        .child(Button::new(("deny", index)).danger().small().label("Deny").on_click(respond(false, false)))
}

fn questions_card(chat: &Entity<ChatView>, index: usize, prompt: &Prompt, questions: &[Question], view: &ChatView, card: gpui_kit::Div, theme: &Theme) -> AnyElement {
    let picks = view.chosen.get(prompt.request_id);
    let mut card = card;
    for (question_index, question) in questions.iter().enumerate() {
        let picked = |label: &str| picks.and_then(|picks| picks.get(question_index)).is_some_and(|chosen| chosen.iter().any(|pick| pick == label));
        let mut options = v_flex().gap_1();
        for (option_index, option) in question.options.iter().enumerate() {
            let id: ElementId = (SharedString::from(format!("option-{index}-{question_index}")), option_index).into();
            let choose = {
                let chat = chat.clone();
                let request_id = prompt.request_id.to_owned();
                let label = option.label.clone();
                let (count, multi) = (questions.len(), question.multi_select);
                move |cx: &mut App| chat.update(cx, |view, cx| view.pick_answer(&request_id, count, question_index, &label, multi, cx))
            };
            let control: AnyElement = if question.multi_select {
                Checkbox::new(id).checked(picked(&option.label)).label(option.label.clone()).on_click(move |_, _, cx| choose(cx)).into_any_element()
            } else {
                let button = Button::new(id).small().label(option.label.clone()).on_click(move |_, _, cx| choose(cx));
                if picked(&option.label) {
                    button.primary().into_any_element()
                } else {
                    button.into_any_element()
                }
            };
            options = options
                .child(v_flex().child(h_flex().child(control)).children(option.description.clone().map(|description| div().ml_2().text_xs().text_color(theme.muted_foreground).child(description))));
        }
        card = card.child(
            v_flex()
                .gap_1()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .children(question.header.clone().map(|header| Tag::secondary().small().child(header)))
                        .child(div().font_semibold().child(question.question.clone())),
                )
                .child(options),
        );
    }
    let complete = question::is_complete(questions, picks.map(Vec::as_slice).unwrap_or_default());
    let submit = {
        let chat = chat.clone();
        let request_id = prompt.request_id.to_owned();
        let questions = questions.to_vec();
        move |_: &gpui_kit::ClickEvent, window: &mut gpui_kit::Window, cx: &mut App| chat.update(cx, |view, cx| view.submit_answers(&request_id, &questions, window, cx))
    };
    let skip = {
        let chat = chat.clone();
        let request_id = prompt.request_id.to_owned();
        move |_: &gpui_kit::ClickEvent, window: &mut gpui_kit::Window, cx: &mut App| chat.update(cx, |view, cx| view.respond(&request_id, false, false, None, window, cx))
    };
    card.child(
        h_flex()
            .gap_2()
            .child(Button::new(("submit-answers", index)).primary().small().label("Submit answers").disabled(!complete).on_click(submit))
            .child(Button::new(("skip-questions", index)).danger().small().label("Skip").on_click(skip)),
    )
    .into_any_element()
}

fn notice(error: bool, text: &str, theme: &Theme) -> AnyElement {
    let tone = if error { theme.danger } else { theme.muted_foreground };
    h_flex()
        .gap_2()
        .items_start()
        .px_2()
        .py_1()
        .text_sm()
        .text_color(tone)
        .child(div().flex_none().child(Icon::new(if error { IconName::CircleAlert } else { IconName::Info }).small()))
        .child(div().flex_1().min_w_0().child(text.to_owned()))
        .into_any_element()
}

fn turn_end(index: usize, reply: String, cost_usd: f64, duration_ms: f64, failed: bool, theme: &Theme) -> AnyElement {
    let label = if failed { format!("Turn failed · {}", format_duration(duration_ms)) } else { format!("{} · {}", format_cost(cost_usd), format_duration(duration_ms)) };
    let tone = if failed { theme.danger } else { theme.muted_foreground };
    let copy = (!reply.is_empty()).then(|| {
        h_flex().child(
            Button::new(("copy-reply", index))
                .ghost()
                .xsmall()
                .icon(Icon::new(IconName::Copy))
                .label(COPY_REPLY_LABEL)
                .tooltip(COPY_REPLY_TOOLTIP)
                .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(reply.clone()))),
        )
    });
    let line = h_flex().gap_3().items_center().py_2().text_xs().text_color(tone).child(div().h_px().flex_1().bg(theme.border)).child(label).child(div().h_px().flex_1().bg(theme.border));
    v_flex().children(copy).child(line).into_any_element()
}
