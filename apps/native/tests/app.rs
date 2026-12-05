mod common;

use common::{ask_cli, bridge_with, close, draw, fake_cli, node_launcher, open, temp_project, wait_until};
use cucicode_agent::Launcher;
use cucicode_native::chat::Link;
use cucicode_native::timeline::{Outcome, Row, RunState};
use cucicode_native::AppView;
use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, ElementId, Entity, SharedString, TestAppContext, WindowHandle};
use serde_json::Value;

fn start(cx: &mut TestAppContext, script: &std::path::Path) -> (WindowHandle<Root>, Entity<AppView>, Entity<cucicode_native::ChatView>) {
    let (bridge, events) = bridge_with(node_launcher(script));
    let project = temp_project("turn");
    let id = project.id.clone();
    let (window, app) = open(cx, move |window, cx| cx.new(|cx| AppView::new(bridge, events, window, cx)));
    cx.update_window(window.into(), |_, window, cx| {
        app.update(cx, |app, cx| {
            app.set_projects(vec![project], window, cx);
            app.select_project(&id, window, cx);
        })
    })
    .unwrap();
    let chat = cx.read(|cx| app.read(cx).chat(&id).cloned()).unwrap();
    wait_until(cx, "the prewarmed chat to open", |cx| chat.read(cx).link() == Link::Open);
    (window, app, chat)
}

fn send(cx: &mut TestAppContext, window: WindowHandle<Root>, text: &str) {
    draw(cx, window);
    cx.update_window(window.into(), |_, window, cx| {
        window.click("message", cx);
        window.input(text, cx);
        window.press("enter", cx);
    })
    .unwrap();
}

fn permission_row(cx: &mut TestAppContext, chat: &Entity<cucicode_native::ChatView>) -> usize {
    wait_until(cx, "the permission card", |cx| chat.read(cx).transcript().open_prompt().is_some());
    cx.read(|cx| chat.read(cx).transcript().rows.iter().position(|row| matches!(row, Row::Permission { .. })).unwrap())
}

fn click(cx: &mut TestAppContext, window: WindowHandle<Root>, id: impl Into<ElementId> + Clone) {
    draw(cx, window);
    draw(cx, window);
    cx.update_window(window.into(), |_, window, cx| window.click(id, cx)).unwrap();
}

#[gpui_kit::test]
fn selecting_a_project_prewarms_and_a_full_turn_runs_through_the_fake_cli(cx: &mut TestAppContext) {
    let (window, app, chat) = start(cx, &fake_cli());
    cx.read(|cx| assert_eq!(app.read(cx).selected(), Some("project-turn")));
    draw(cx, window);
    cx.update_window(window.into(), |_, window, _| {
        assert!(window.try_find(("project", 0usize)).is_some());
        assert!(window.try_find("new-chat").is_some());
    })
    .unwrap();
    send(cx, window, "list the files");
    let card = permission_row(cx, &chat);
    cx.read(|cx| assert_eq!(chat.read(cx).transcript().run_state, RunState::WaitingForYou));
    click(cx, window, ("allow", card));
    wait_until(cx, "the turn to end", |cx| chat.read(cx).transcript().rows.iter().any(|row| matches!(row, Row::TurnEnd { .. })));
    cx.read(|cx| {
        let transcript = chat.read(cx).transcript();
        assert_eq!(transcript.run_state, RunState::Idle);
        assert!(matches!(&transcript.rows[0], Row::User { text, .. } if text == "list the files"));
        assert!(matches!(&transcript.rows[card], Row::Permission { outcome: Some(Outcome::Allowed), .. }));
        assert!(transcript.rows.iter().any(|row| matches!(row, Row::Assistant { text } if text == "allow: list the files")));
        assert_eq!(chat.read(cx).scroller().read(cx).item_count(), transcript.rows.len());
    });
    close(cx, window);
}

#[gpui_kit::test]
fn denying_ends_the_turn_with_the_denial(cx: &mut TestAppContext) {
    let (window, _app, chat) = start(cx, &fake_cli());
    send(cx, window, "remove everything");
    let card = permission_row(cx, &chat);
    click(cx, window, ("deny", card));
    wait_until(cx, "the denial", |cx| chat.read(cx).transcript().rows.iter().any(|row| matches!(row, Row::Assistant { text } if text == "deny: remove everything")));
    cx.read(|cx| assert!(matches!(&chat.read(cx).transcript().rows[card], Row::Permission { outcome: Some(Outcome::Denied), .. })));
    close(cx, window);
}

const CHECK_ATTEMPTS: usize = 5;

fn check(cx: &mut TestAppContext, window: WindowHandle<Root>, id: ElementId) {
    for _ in 0..CHECK_ATTEMPTS {
        click(cx, window, id.clone());
        draw(cx, window);
        let mut checked = false;
        cx.update_window(window.into(), |_, window, _| checked = window.try_find(id.clone()).and_then(|target| target.checked()) == Some(true)).unwrap();
        if checked {
            return;
        }
    }
    panic!("the checkbox never became checked");
}

#[gpui_kit::test]
fn ask_user_question_options_become_answers(cx: &mut TestAppContext) {
    let (window, _app, chat) = start(cx, &ask_cli());
    send(cx, window, "set it up");
    let card = permission_row(cx, &chat);
    let option = |question: usize, index: usize| -> ElementId { (SharedString::from(format!("option-{card}-{question}")), index).into() };
    click(cx, window, ("submit-answers", card));
    cx.read(|cx| assert!(chat.read(cx).transcript().open_prompt().is_some(), "an unanswered question must not submit"));
    click(cx, window, option(0, 1));
    check(cx, window, option(1, 1));
    check(cx, window, option(1, 0));
    click(cx, window, ("submit-answers", card));
    wait_until(cx, "the answers", |cx| chat.read(cx).transcript().rows.iter().any(|row| matches!(row, Row::Assistant { text } if text.starts_with("answers: "))));
    let reply = cx.read(|cx| {
        chat.read(cx).transcript().rows.iter().find_map(|row| match row {
            Row::Assistant { text } => text.strip_prefix("answers: ").map(str::to_owned),
            _ => None,
        })
    });
    let answers: Value = serde_json::from_str(&reply.unwrap()).unwrap();
    assert_eq!(answers["Which database?"], "Postgres");
    assert_eq!(answers["Which extras?"], "Tests, Docs");
    close(cx, window);
}

#[gpui_kit::test]
#[ignore = "runs the real claude CLI on Haiku and spends usage"]
fn the_real_cli_answers_through_the_screens(cx: &mut TestAppContext) {
    let (bridge, events) = bridge_with(Launcher::claude());
    let mut project = temp_project("real");
    project.path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).display().to_string();
    let id = project.id.clone();
    let (window, app) = open(cx, move |window, cx| cx.new(|cx| AppView::new(bridge, events, window, cx)));
    cx.update_window(window.into(), |_, window, cx| {
        app.update(cx, |app, cx| {
            app.set_projects(vec![project], window, cx);
            app.select_project(&id, window, cx);
        })
    })
    .unwrap();
    let chat = cx.read(|cx| app.read(cx).chat(&id).cloned()).unwrap();
    wait_until(cx, "the prewarmed chat to open", |cx| chat.read(cx).link() == Link::Open);
    wait_until(cx, "the model list", |cx| !chat.read(cx).models().is_empty());
    let haiku = cx.read(|cx| chat.read(cx).models().iter().find(|model| model.value.to_lowercase().contains("haiku")).map(|model| model.value.clone()));
    let haiku = haiku.unwrap();
    cx.update_window(window.into(), |_, window, cx| chat.update(cx, |chat, cx| chat.change_model(haiku, window, cx))).unwrap();
    send(cx, window, "Reply with the single word ok.");
    wait_until(cx, "the turn to end", |cx| chat.read(cx).transcript().rows.iter().any(|row| matches!(row, Row::TurnEnd { .. })));
    cx.read(|cx| {
        let transcript = chat.read(cx).transcript();
        assert!(transcript.rows.iter().any(|row| matches!(row, Row::Assistant { text } if text.to_lowercase().contains("ok"))), "rows: {:?}", transcript.rows);
        assert!(transcript.total_cost_usd > 0.0);
    });
    wait_until(cx, "the context meter", |cx| chat.read(cx).transcript().context_share().is_some());
    close(cx, window);
}
