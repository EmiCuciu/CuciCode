mod common;

use common::{close, draw, event, idle_cli, press, start_app, type_message, wait_until};
use cucicode_native::timeline::{ends_turn, Row};
use cucicode_native::ChatView;
use gpui_kit::base::Root;
use gpui_kit::{AppContext, Entity, TestAppContext, WindowHandle};
use serde_json::json;

fn user_texts(cx: &mut TestAppContext, chat: &Entity<ChatView>) -> Vec<String> {
    cx.read(|cx| {
        chat.read(cx)
            .transcript()
            .rows
            .iter()
            .filter_map(|row| match row {
                Row::User { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    })
}

fn clear_input(cx: &mut TestAppContext, window: WindowHandle<Root>, chat: &Entity<ChatView>) {
    cx.update_window(window.into(), |_, window, cx| chat.update(cx, |chat, cx| chat.input().update(cx, |input, cx| input.set_value("", window, cx)))).unwrap();
}

#[test]
fn a_turn_ends_on_a_result_or_when_the_session_goes_idle() {
    assert!(ends_turn(&event(json!({ "kind": "result", "subtype": "success", "isError": false, "durationMs": 1.0, "numTurns": 1.0, "estimatedCostUsd": 0.0, "modelUsage": {}, "errors": [] }))));
    assert!(ends_turn(&event(json!({ "kind": "session_state", "state": "idle" }))));
    assert!(!ends_turn(&event(json!({ "kind": "session_state", "state": "running" }))));
    assert!(!ends_turn(&event(json!({ "kind": "session_state", "state": "requires_action" }))));
    assert!(!ends_turn(&event(json!({ "kind": "assistant_text", "messageId": "m", "text": "hi" }))));
}

#[gpui_kit::test]
fn the_queue_advances_when_the_session_goes_idle_even_without_a_result(cx: &mut TestAppContext) {
    let (window, _app, chat) = start_app(cx, &idle_cli());
    type_message(cx, window, "first");
    press(cx, window, "enter");
    clear_input(cx, window, &chat);
    type_message(cx, window, "second");
    press(cx, window, "enter");
    cx.read(|cx| {
        let queued: Vec<&str> = chat.read(cx).queue().iter().map(|message| message.text.as_str()).collect();
        assert_eq!(queued, ["second"]);
    });
    wait_until(cx, "the second message to go out after the first turn went idle", |cx| chat.read(cx).transcript().rows.iter().filter(|row| matches!(row, Row::User { .. })).count() == 2);
    wait_until(cx, "the second answer", |cx| chat.read(cx).transcript().rows.iter().any(|row| matches!(row, Row::Assistant { text } if text == "answer: second")));
    assert_eq!(user_texts(cx, &chat), ["first", "second"]);
    cx.read(|cx| {
        assert!(chat.read(cx).queue().is_empty());
        assert!(!chat.read(cx).transcript().rows.iter().any(|row| matches!(row, Row::TurnEnd { .. })));
    });
    draw(cx, window);
    close(cx, window);
}
