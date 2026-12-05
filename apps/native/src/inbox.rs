//! The Inbox: what waits for the user across every project, so one list can jump to it. Waiting runs, pipelines a chat
//! proposed, questions and permission requests of pipeline stages, and chats that ask for permission.

use cucicode_orchestration::protocol::RunStatus;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::{v_flex, ActiveTheme};
use gpui_kit::{div, prelude::*, AnyElement, App, Entity, IntoElement};

use crate::pipelines::hub::{Hub, ProjectRef};
use crate::pipelines::logic::{is_run_chat, run_label};
use crate::pipelines::model::{PipelineState, ProposalOutcome};

const NOTHING_WAITING: &str = "Nothing is waiting for you.";
const CHAT_PERMISSION: &str = "The chat is asking for permission";
const RUN_CHAT_PERMISSION: &str = "A pipeline chat is asking for permission";
const PROPOSAL_TEXT: &str = "Claude proposes a pipeline";
const STAGE_PERMISSION: &str = "A pipeline stage asks for permission";
const QUESTION_TEXT: &str = "A pipeline asks you a question";
const A_STEP: &str = "a step";

/// A chat of the app that waits for the user, as the tab strip knows it.
#[derive(Debug, Clone, PartialEq)]
pub struct WaitingChat {
    pub project_id: String,
    pub chat_id: String,
}

/// One thing waiting for the user, and the chat that shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct InboxItem {
    pub project_id: String,
    pub project_name: String,
    pub chat_id: String,
    pub text: String,
}

fn name_of(projects: &[ProjectRef], project_id: &str) -> String {
    projects.iter().find(|project| project.id == project_id).map_or_else(|| project_id.to_owned(), |project| project.name.clone())
}

/// Everything waiting for the user: chats asking for permission, runs waiting at a step, proposals, stage requests and questions.
pub fn collect(state: &PipelineState, projects: &[ProjectRef], waiting_chats: &[WaitingChat]) -> Vec<InboxItem> {
    let item = |project_id: &str, chat_id: &str, text: String| InboxItem { project_id: project_id.to_owned(), project_name: name_of(projects, project_id), chat_id: chat_id.to_owned(), text };
    let project_of = |chat_id: &str| crate::pipelines::logic::project_of_chat(projects.iter().map(|project| project.id.as_str()), chat_id).map(str::to_owned);
    let mut items: Vec<InboxItem> =
        waiting_chats.iter().map(|chat| item(&chat.project_id, &chat.chat_id, if is_run_chat(&chat.chat_id) { RUN_CHAT_PERMISSION } else { CHAT_PERMISSION }.to_owned())).collect();
    for (project_id, project) in &state.projects {
        for run in project.runs.values().filter(|run| run.status == RunStatus::Waiting) {
            let at = run.waiting.as_ref().map_or(A_STEP, |waiting| waiting.stage_id());
            items.push(item(project_id, &run.chat_id, format!("{}: waiting for you at {at}", run_label(run))));
        }
    }
    for entry in state.proposals.values().filter(|entry| entry.outcome == ProposalOutcome::Pending) {
        if let Some(project_id) = project_of(&entry.chat_id) {
            items.push(item(&project_id, &entry.chat_id, PROPOSAL_TEXT.to_owned()));
        }
    }
    for prompt in &state.permissions {
        if let Some(project_id) = project_of(&prompt.chat_id) {
            items.push(item(&project_id, &prompt.chat_id, format!("{STAGE_PERMISSION}: {}", prompt.label)));
        }
    }
    for ask in &state.asks {
        if let Some(project_id) = project_of(&ask.chat_id) {
            items.push(item(&project_id, &ask.chat_id, format!("{QUESTION_TEXT}: {}", ask.question.title)));
        }
    }
    items
}

/// The Inbox's label in the tab strip.
pub fn label(count: usize) -> String {
    if count == 0 {
        "Inbox".to_owned()
    } else {
        format!("Inbox · {count} waiting for you")
    }
}

/// The Inbox list: each row jumps to the chat that shows what waits.
pub fn panel(items: &[InboxItem], hub: &Entity<Hub>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (muted, hover) = (theme.muted_foreground, theme.secondary);
    let rows = items.iter().enumerate().map(|(index, entry)| {
        let (hub, project_id, chat_id) = (hub.clone(), entry.project_id.clone(), entry.chat_id.clone());
        v_flex()
            .id(("inbox-item", index))
            .test_support()
            .px_3()
            .py_2()
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .on_click(move |_, _, cx| {
                let (project_id, chat_id) = (project_id.clone(), chat_id.clone());
                hub.update(cx, |hub, cx| hub.focus_chat(&project_id, &chat_id, cx));
            })
            .child(div().text_xs().text_color(muted).child(entry.project_name.clone()))
            .child(div().text_sm().child(entry.text.clone()))
    });
    v_flex()
        .id("inbox")
        .test_support()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .children((items.is_empty()).then(|| div().p_3().text_sm().text_color(muted).child(NOTHING_WAITING)))
        .children(rows)
        .into_any_element()
}
