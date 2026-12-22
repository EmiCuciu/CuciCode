//! The Subagents side panel: what the subagents of the chat in front do, how long they take and what they use.

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme};
use gpui_kit::{div, prelude::*, AnyElement, App, Entity, IntoElement};

use crate::chat::ChatView;
use crate::format::{format_duration, pluralize};
use crate::rows::{agent_label, agent_tone};
use crate::timeline::{AgentState, Subagent};
use cucicode_agent::events::SubagentUsage;

const TAB_LABEL: &str = "Subagents";
const NO_CHAT: &str = "Open a chat to see its subagents.";
const NO_SUBAGENTS: &str = "This chat has not started a subagent yet.";
const CONTEXT_NOTE: &str = "Each subagent has its own context; only its final answer enters this chat.";

/// The tab's label, with the number of subagents running now.
pub fn label(subagents: &[Subagent]) -> String {
    match subagents.iter().filter(|subagent| subagent.state == AgentState::Running).count() {
        0 => TAB_LABEL.to_owned(),
        running => format!("{TAB_LABEL} · {running}"),
    }
}

/// What the subagents used together; running ones count with what they reported so far.
pub fn totals(subagents: &[Subagent]) -> SubagentUsage {
    subagents.iter().filter_map(|subagent| subagent.usage.as_ref()).fold(SubagentUsage { total_tokens: 0.0, tool_uses: 0.0, duration_ms: 0.0 }, |sum, usage| SubagentUsage {
        total_tokens: sum.total_tokens + usage.total_tokens,
        tool_uses: sum.tool_uses + usage.tool_uses,
        duration_ms: sum.duration_ms + usage.duration_ms,
    })
}

/// One line about what was used; tokens are left out when the engine does not report them.
pub fn usage_line(usage: &SubagentUsage) -> String {
    let tokens = (usage.total_tokens > 0.0).then(|| format!("{} tokens", usage.total_tokens));
    tokens.into_iter().chain([pluralize(usage.tool_uses as usize, "tool use"), format_duration(usage.duration_ms)]).collect::<Vec<_>>().join(" · ")
}

/// The list of the chat's subagents, newest first; a row jumps to the subagent's steps in the chat.
pub fn panel(chat: Option<&Entity<ChatView>>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (muted, hover) = (theme.muted_foreground, theme.secondary);
    let note = |text: &'static str| div().p_3().text_sm().text_color(muted).child(text).into_any_element();
    let Some(chat) = chat else {
        return note(NO_CHAT);
    };
    let subagents = &chat.read(cx).transcript().subagents;
    if subagents.is_empty() {
        return note(NO_SUBAGENTS);
    }
    let rows = subagents.iter().enumerate().rev().map(|(index, subagent)| {
        let (chat, tool_use_id) = (chat.clone(), subagent.tool_use_id.clone());
        v_flex()
            .id(("subagent", index))
            .test_support()
            .px_3()
            .py_2()
            .gap_1()
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .on_click(move |_, _, cx| {
                if let Some(tool_use_id) = &tool_use_id {
                    chat.update(cx, |chat, cx| chat.reveal_subagent(tool_use_id, cx));
                }
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().min_w_0().truncate().text_sm().child(subagent.title.clone()))
                    .child(div().text_xs().text_color(agent_tone(subagent.state, theme)).child(agent_label(subagent.state))),
            )
            .children(subagent.kind.clone().map(|kind| div().truncate().text_xs().text_color(muted).child(kind)))
            .children(subagent.activity.clone().map(|activity| div().truncate().text_xs().text_color(muted).font_family(theme.mono_font_family.clone()).child(activity)))
            .children(subagent.usage.as_ref().map(|usage| div().text_xs().text_color(muted).child(usage_line(usage))))
    });
    v_flex()
        .id("subagents")
        .test_support()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .child(div().px_3().py_2().text_xs().text_color(muted).child(usage_line(&totals(subagents))))
        .children(rows)
        .child(div().px_3().py_2().text_xs().text_color(muted).child(CONTEXT_NOTE))
        .into_any_element()
}
