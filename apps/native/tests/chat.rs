mod common;

use std::time::{Duration, Instant};

use common::{bridge_with, draw, event, missing_launcher, node_launcher, open};
use cucicode_native::chat::{ChatView, Link};
use cucicode_native::timeline::{Row, RunState, Transcript};
use cucicode_native::transcript::{sample_rows, DEFAULT_MESSAGE_COUNT};
use gpui_kit::component::WindowExt;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext};
use serde_json::json;

const FRAME_BUDGET: Duration = Duration::from_secs(2);

fn chat_window(cx: &mut TestAppContext, launcher: cucicode_agent::Launcher) -> (gpui_kit::WindowHandle<gpui_kit::base::Root>, Entity<ChatView>) {
    let (bridge, _events) = bridge_with(launcher);
    let project = common::temp_project("chat");
    open(cx, move |window, cx| cx.new(|cx| ChatView::new(project.id, project.path, project.name, bridge, window, cx)))
}

#[gpui_kit::test]
fn five_thousand_rows_draw_within_the_frame_budget(cx: &mut TestAppContext) {
    let (window, chat) = chat_window(cx, missing_launcher());
    let mut transcript = Transcript::default();
    transcript.rows = sample_rows(DEFAULT_MESSAGE_COUNT);
    cx.update(|cx| chat.update(cx, |chat, cx| chat.show(transcript, cx)));
    let started = Instant::now();
    draw(cx, window);
    let first_frame = started.elapsed();
    assert!(first_frame < FRAME_BUDGET, "the first frame took {first_frame:?}");
    cx.read(|cx| {
        assert_eq!(chat.read(cx).scroller().read(cx).item_count(), DEFAULT_MESSAGE_COUNT);
        assert!(chat.read(cx).scroller().read(cx).is_following_tail());
    });
}

#[gpui_kit::test]
fn a_blank_message_is_not_sent_and_shift_enter_adds_a_line(cx: &mut TestAppContext) {
    let (window, chat) = chat_window(cx, missing_launcher());
    cx.update_window(window.into(), |_, window, cx| {
        window.draw(cx).clear(cx);
        window.click("message", cx);
        window.input("   ", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.read(|cx| assert_eq!(chat.read(cx).link(), Link::Closed));
    cx.update_window(window.into(), |_, window, cx| {
        chat.update(cx, |chat, cx| chat.input().update(cx, |input, cx| input.set_value("", window, cx)));
        window.draw(cx).clear(cx);
        window.click("message", cx);
        window.input("Bună", cx);
        window.press("shift-enter", cx);
        window.input("ziua", cx);
    })
    .unwrap();
    cx.read(|cx| {
        assert_eq!(chat.read(cx).input().read(cx).value().as_ref(), "Bună\nziua");
        assert_eq!(chat.read(cx).link(), Link::Closed);
    });
}

#[gpui_kit::test]
fn a_failing_engine_shows_a_notification_and_the_chat_survives(cx: &mut TestAppContext) {
    let (window, chat) = chat_window(cx, missing_launcher());
    cx.update_window(window.into(), |_, window, cx| {
        window.draw(cx).clear(cx);
        window.click("message", cx);
        window.input("hello", cx);
        window.press("enter", cx);
    })
    .unwrap();
    common::wait_until(cx, "the failed open", |cx| chat.read(cx).link() == Link::Failed);
    let shown = cx.update_window(window.into(), |_, window, cx| window.notifications(cx).len()).unwrap();
    assert_eq!(shown, 1);
}

#[gpui_kit::test]
fn streaming_text_is_a_live_row_that_the_reply_replaces(cx: &mut TestAppContext) {
    let (window, chat) = chat_window(cx, node_launcher(&common::fake_cli()));
    let events = [
        json!({ "kind": "user_message", "text": "hi", "attachmentCount": 0 }),
        json!({ "kind": "stream_delta", "blockIndex": 0, "deltaType": "text", "text": "Hel" }),
        json!({ "kind": "stream_delta", "blockIndex": 0, "deltaType": "text", "text": "lo" }),
    ];
    cx.update_window(window.into(), |_, window, cx| {
        for value in events {
            chat.update(cx, |chat, cx| chat.apply_event(event(value), window, cx));
        }
        window.draw(cx).clear(cx);
    })
    .unwrap();
    cx.read(|cx| {
        let view = chat.read(cx);
        assert_eq!(view.transcript().draft, "Hello");
        assert_eq!(view.transcript().run_state, RunState::Running);
        assert_eq!(view.scroller().read(cx).item_count(), 2);
    });
    cx.update_window(window.into(), |_, window, cx| {
        chat.update(cx, |chat, cx| chat.apply_event(event(json!({ "kind": "assistant_text", "messageId": "m", "text": "Hello" })), window, cx));
        window.draw(cx).clear(cx);
    })
    .unwrap();
    cx.read(|cx| {
        let view = chat.read(cx);
        assert!(view.transcript().draft.is_empty());
        assert_eq!(view.scroller().read(cx).item_count(), 2);
        assert_eq!(view.transcript().rows[1], Row::Assistant { text: "Hello".into() });
    });
}

#[gpui_kit::test]
fn a_tool_row_expands_on_click_and_shows_its_steps(cx: &mut TestAppContext) {
    let (window, chat) = chat_window(cx, node_launcher(&common::fake_cli()));
    let events = [
        json!({ "kind": "tool_call", "toolUseId": "t1", "toolName": "Bash", "input": { "command": "ls" }, "subagentType": null }),
        json!({ "kind": "tool_result", "toolUseId": "t1", "content": "file-a\nfile-b", "isError": false, "truncated": false }),
    ];
    cx.update_window(window.into(), |_, window, cx| {
        for value in events {
            chat.update(cx, |chat, cx| chat.apply_event(event(value), window, cx));
        }
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
        window.click(("tool", 0usize), cx);
        window.draw(cx).clear(cx);
    })
    .unwrap();
    cx.read(|cx| {
        let view = chat.read(cx);
        assert!(matches!(&view.transcript().rows[0], Row::Tool { result: Some(result), failed: false, .. } if result == "file-a\nfile-b"));
        assert_eq!(view.scroller().read(cx).item_count(), 1);
        assert!(view.is_expanded(0));
    });
}
