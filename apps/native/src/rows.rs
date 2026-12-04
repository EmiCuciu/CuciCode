//! How each transcript row is drawn: bubbles, Markdown, collapsible thinking and tool rows, permission cards and turn lines.

use gpui_kit::base::{ObservedElement, TestSupportExt};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Disableable, Icon, IconName, Sizable, StyledExt, Theme};
use gpui_kit::{div, prelude::*, px, AnyElement, App, ElementId, Entity, IntoElement, SharedString};

use crate::chat::ChatView;
use crate::format::{format_cost, format_duration};
use crate::question::{self, Question, ASK_USER_QUESTION};
use crate::timeline::{Outcome, Row, RunState};

const CONTENT_WIDTH: f32 = 860.0;
const BUBBLE_WIDTH: f32 = 680.0;
const RESULT_PREVIEW_CHARS: usize = 4_000;
const RESULT_MAX_HEIGHT: f32 = 320.0;
const DRAFT_ID: &str = "draft";

fn preview(text: &str) -> String {
    if text.chars().count() > RESULT_PREVIEW_CHARS {
        format!("{}…", text.chars().take(RESULT_PREVIEW_CHARS).collect::<String>())
    } else {
        text.to_owned()
    }
}

fn steps_label(nested: usize) -> String {
    if nested == 1 {
        "· 1 step".to_owned()
    } else {
        format!("· {nested} steps")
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
        None => assistant(DRAFT_ID.into(), view.transcript.draft.clone()),
        Some(Row::User { text }) => user(index, text, theme),
        Some(Row::Assistant { text }) => assistant(("assistant", index).into(), text.clone()),
        Some(Row::Thinking { text }) => thinking(chat, index, text, view.expanded.contains(&index), theme),
        Some(Row::Tool { name, summary, result, failed, nested, .. }) => {
            let pending = result.is_none() && view.transcript.run_state != RunState::Idle;
            tool(chat, index, ToolLine { name, summary, result: result.as_deref(), failed: *failed, nested: *nested, open: view.expanded.contains(&index), pending }, theme)
        }
        Some(Row::Permission { request_id, tool, summary, title, description, can_remember, outcome }) => {
            let prompt = Prompt { request_id, tool, summary, title: title.as_deref(), description: description.as_deref(), can_remember: *can_remember, outcome: *outcome };
            permission(chat, index, &prompt, view, theme)
        }
        Some(Row::Notice { error, text }) => notice(*error, text, theme),
        Some(Row::TurnEnd { cost_usd, duration_ms, failed }) => turn_end(*cost_usd, *duration_ms, *failed, theme),
    };
    div().w_full().flex().justify_center().px_4().child(div().w_full().max_w(px(CONTENT_WIDTH)).child(content)).into_any_element()
}

fn user(index: usize, text: &str, theme: &Theme) -> AnyElement {
    div().flex().justify_end().child(div().max_w(px(BUBBLE_WIDTH)).px_3().py_2().rounded_lg().bg(theme.secondary).child(TextView::markdown(("user", index), text.to_owned()))).into_any_element()
}

fn assistant(id: ElementId, text: String) -> AnyElement {
    div().py_1().child(TextView::markdown(id, text)).into_any_element()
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
    nested: usize,
    open: bool,
    pending: bool,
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
        .when(line.nested > 0, |row| row.child(div().text_xs().text_color(theme.muted_foreground).child(steps_label(line.nested))))
        .when(line.pending, |row| row.child(Spinner::new().xsmall()));
    let body = line.result.filter(|_| line.open).map(|result| {
        div()
            .ml_6()
            .mt_1()
            .p_2()
            .max_h(px(RESULT_MAX_HEIGHT))
            .overflow_hidden()
            .rounded_md()
            .bg(theme.secondary)
            .text_xs()
            .font_family(theme.mono_font_family.clone())
            .text_color(if line.failed { theme.danger } else { theme.foreground })
            .child(preview(result))
    });
    v_flex().child(header).children(body).into_any_element()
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
        .items_center()
        .px_2()
        .py_1()
        .text_sm()
        .text_color(tone)
        .child(Icon::new(if error { IconName::CircleAlert } else { IconName::Info }).small())
        .child(text.to_owned())
        .into_any_element()
}

fn turn_end(cost_usd: f64, duration_ms: f64, failed: bool, theme: &Theme) -> AnyElement {
    let label = if failed { format!("Turn failed · {}", format_duration(duration_ms)) } else { format!("{} · {}", format_cost(cost_usd), format_duration(duration_ms)) };
    let tone = if failed { theme.danger } else { theme.muted_foreground };
    h_flex().gap_3().items_center().py_2().text_xs().text_color(tone).child(div().h_px().flex_1().bg(theme.border)).child(label).child(div().h_px().flex_1().bg(theme.border)).into_any_element()
}
