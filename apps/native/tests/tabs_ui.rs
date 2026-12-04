mod common;

use common::{close, draw, event, fake_cli, press, start_app, type_message, wait_until};
use cucicode_native::bridge::ChatEvent;
use cucicode_native::chat::Link;
use cucicode_native::timeline::{Row, RunState};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, TestAppContext};
use serde_json::json;

fn chat_ids(cx: &mut TestAppContext, app: &gpui_kit::Entity<cucicode_native::AppView>) -> Vec<String> {
    cx.read(|cx| app.read(cx).tabs().iter().map(|tab| tab.chat_id.clone()).collect())
}

#[gpui_kit::test]
fn each_tab_keeps_its_own_chat_and_events_route_to_it_by_chat_id(cx: &mut TestAppContext) {
    let (window, app, first) = start_app(cx, &fake_cli());
    cx.update_window(window.into(), |_, window, cx| app.update(cx, |app, cx| app.new_chat(window, cx))).unwrap();
    let ids = chat_ids(cx, &app);
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1]);
    let second = cx.read(|cx| app.read(cx).active_chat().cloned()).unwrap();
    cx.read(|cx| {
        assert_eq!(first.read(cx).chat_id(), ids[0]);
        assert_eq!(second.read(cx).chat_id(), ids[1]);
        assert_eq!(app.read(cx).active_chat().map(|chat| chat.read(cx).chat_id().to_owned()), Some(ids[1].clone()));
    });
    wait_until(cx, "the second chat to open", |cx| second.read(cx).link() == Link::Open);

    let started = ChatEvent { chat_id: ids[0].clone(), event: event(json!({ "kind": "user_message", "text": "background work", "attachmentCount": 0 })) };
    cx.update_window(window.into(), |_, window, cx| app.update(cx, |app, cx| app.deliver(vec![started], window, cx))).unwrap();
    cx.read(|cx| {
        assert_eq!(first.read(cx).transcript().run_state, RunState::Running);
        assert!(matches!(&first.read(cx).transcript().rows[0], Row::User { text, .. } if text == "background work"));
        assert_eq!(second.read(cx).transcript().run_state, RunState::Idle);
        assert!(second.read(cx).transcript().rows.is_empty());
    });
    let stray = ChatEvent { chat_id: "no-such-chat".into(), event: event(json!({ "kind": "user_message", "text": "lost", "attachmentCount": 0 })) };
    cx.update_window(window.into(), |_, window, cx| app.update(cx, |app, cx| app.deliver(vec![stray], window, cx))).unwrap();
    cx.read(|cx| assert_eq!(first.read(cx).transcript().rows.len(), 1));
    close(cx, window);
}

#[gpui_kit::test]
fn a_chat_in_a_background_tab_keeps_running_while_another_tab_is_shown(cx: &mut TestAppContext) {
    let (window, app, first) = start_app(cx, &fake_cli());
    cx.update_window(window.into(), |_, window, cx| {
        first.update(cx, |chat, cx| {
            chat.input().update(cx, |input, cx| input.set_value("long task", window, cx));
            chat.send(window, cx);
        });
        app.update(cx, |app, cx| app.new_chat(window, cx));
    })
    .unwrap();
    wait_until(cx, "the background chat to ask for permission", |cx| first.read(cx).transcript().run_state == RunState::WaitingForYou);
    let second = cx.read(|cx| app.read(cx).active_chat().cloned()).unwrap();
    cx.read(|cx| {
        assert_ne!(second.read(cx).chat_id(), first.read(cx).chat_id());
        assert_eq!(second.read(cx).transcript().run_state, RunState::Idle);
        assert!(second.read(cx).transcript().rows.is_empty());
    });
    draw(cx, window);
    cx.update_window(window.into(), |_, window, _| {
        assert!(window.try_find(("tab", 0usize)).is_some());
        assert!(window.try_find(("tab-state", 0usize)).is_some());
        assert!(window.try_find(("tab", 1usize)).is_some());
    })
    .unwrap();
    let first_id = cx.read(|cx| first.read(cx).chat_id().to_owned());
    cx.update_window(window.into(), |_, window, cx| app.update(cx, |app, cx| app.activate_tab(&first_id, window, cx))).unwrap();
    cx.read(|cx| assert_eq!(app.read(cx).active_chat().map(|chat| chat.read(cx).chat_id().to_owned()), Some(first_id.clone())));
    close(cx, window);
}

#[gpui_kit::test]
fn closing_a_tab_closes_its_chat_and_brings_a_neighbour_forward(cx: &mut TestAppContext) {
    let (window, app, first) = start_app(cx, &fake_cli());
    cx.update_window(window.into(), |_, window, cx| app.update(cx, |app, cx| app.new_chat(window, cx))).unwrap();
    let ids = chat_ids(cx, &app);
    draw(cx, window);
    draw(cx, window);
    cx.update_window(window.into(), |_, window, cx| window.click(("close-tab", 1usize), cx)).unwrap();
    assert_eq!(chat_ids(cx, &app), [ids[0].clone()]);
    cx.read(|cx| assert_eq!(app.read(cx).active_chat().map(|chat| chat.read(cx).chat_id().to_owned()), Some(ids[0].clone())));
    let late = ChatEvent { chat_id: ids[1].clone(), event: event(json!({ "kind": "user_message", "text": "too late", "attachmentCount": 0 })) };
    cx.update_window(window.into(), |_, window, cx| app.update(cx, |app, cx| app.deliver(vec![late], window, cx))).unwrap();
    cx.read(|cx| assert!(first.read(cx).transcript().rows.is_empty()));
    type_message(cx, window, "still works");
    press(cx, window, "enter");
    wait_until(cx, "the remaining chat to answer", |cx| first.read(cx).transcript().open_prompt().is_some());
    cx.update_window(window.into(), |_, window, cx| app.update(cx, |app, cx| app.close_tab(&ids[0], window, cx))).unwrap();
    assert!(chat_ids(cx, &app).is_empty());
    cx.read(|cx| assert!(app.read(cx).active_chat().is_none()));
    close(cx, window);
}

#[gpui_kit::test]
fn opening_a_session_adds_a_tab_and_reselecting_the_project_keeps_the_open_tabs(cx: &mut TestAppContext) {
    let (window, app, _first) = start_app(cx, &fake_cli());
    cx.update_window(window.into(), |_, window, cx| app.update(cx, |app, cx| app.open_session("stored-session", window, cx))).unwrap();
    assert_eq!(chat_ids(cx, &app).len(), 2);
    let opened = cx.read(|cx| app.read(cx).active_chat().cloned()).unwrap();
    wait_until(cx, "the resumed chat to open", |cx| opened.read(cx).link() == Link::Open);
    cx.update_window(window.into(), |_, window, cx| app.update(cx, |app, cx| app.select_project("project-turn", window, cx))).unwrap();
    assert_eq!(chat_ids(cx, &app).len(), 2, "selecting a project with open tabs must not open another");
    close(cx, window);
}
