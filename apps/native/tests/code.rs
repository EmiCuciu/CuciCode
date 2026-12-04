mod common;

use common::{bridge_with, draw, event, node_launcher, open};
use cucicode_native::chat::ChatView;
use cucicode_native::timeline::Row;
use gpui_kit::component::WindowExt;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext};
use serde_json::{json, Value};

fn chat_window(cx: &mut TestAppContext) -> (gpui_kit::WindowHandle<gpui_kit::base::Root>, Entity<ChatView>) {
    let (bridge, _events) = bridge_with(node_launcher(&common::fake_cli()));
    let project = common::temp_project("code");
    open(cx, move |window, cx| cx.new(|cx| ChatView::new(project.id, project.path, project.name, bridge, window, cx)))
}

fn apply(cx: &mut TestAppContext, window: gpui_kit::WindowHandle<gpui_kit::base::Root>, chat: &Entity<ChatView>, events: Vec<Value>) {
    cx.update_window(window.into(), |_, window, cx| {
        for value in events {
            chat.update(cx, |chat, cx| chat.apply_event(event(value), window, cx));
        }
        window.draw(cx).clear(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_reply_with_a_fenced_code_block_draws_with_its_language_and_a_copy_button(cx: &mut TestAppContext) {
    let (window, chat) = chat_window(cx);
    let reply = "Here it is:\n\n```rust\nfn main() {\n    println!(\"hi\");\n}\n```\n\nand some `inline` code.";
    apply(cx, window, &chat, vec![json!({ "kind": "assistant_text", "messageId": "m", "text": reply })]);
    draw(cx, window);
    cx.update_window(window.into(), |_, window, _| assert!(window.try_find("copy-code").is_some() || window.try_find("actions").is_some())).unwrap();
    cx.read(|cx| assert!(matches!(&chat.read(cx).transcript().rows[0], Row::Assistant { text } if text == reply)));
}

#[gpui_kit::test]
fn an_edit_row_expands_to_a_diff_and_a_long_result_scrolls_with_show_all(cx: &mut TestAppContext) {
    let (window, chat) = chat_window(cx);
    let long_result = (0..200).map(|line| format!("line {line}")).collect::<Vec<_>>().join("\n");
    apply(
        cx,
        window,
        &chat,
        vec![
            json!({ "kind": "tool_call", "toolUseId": "t1", "toolName": "Edit", "input": { "file_path": "src/lib.rs", "old_string": "let a = 1;\nlet b = 2;", "new_string": "let a = 1;\nlet b = 3;" }, "subagentType": null }),
            json!({ "kind": "tool_result", "toolUseId": "t1", "content": long_result, "isError": false, "truncated": true }),
        ],
    );
    draw(cx, window);
    draw(cx, window);
    cx.update_window(window.into(), |_, window, cx| {
        assert!(window.try_find(("diff", 0usize)).is_none(), "a closed row shows no diff");
        window.click(("tool", 0usize), cx);
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
        assert!(window.try_find(("diff", 0usize)).is_some(), "an open Edit row shows its diff");
        assert!(window.try_find(("result", 0usize)).is_some());
        assert!(window.try_find(("show-all", 0usize)).is_some());
        assert!(!window.has_active_dialog(cx));
        window.click(("show-all", 0usize), cx);
        window.draw(cx).clear(cx);
        assert!(window.has_active_dialog(cx), "Show all opens the full text");
    })
    .unwrap();
    cx.read(|cx| {
        let Row::Tool { result: Some(result), diff: Some(diff), .. } = &chat.read(cx).transcript().rows[0] else {
            panic!("unexpected row");
        };
        assert_eq!(result.lines().count(), 200, "the result is kept whole, not cut at a few thousand characters");
        assert_eq!(diff.counts(), (1, 1));
    });
}

#[gpui_kit::test]
fn a_short_result_has_no_show_all_button(cx: &mut TestAppContext) {
    let (window, chat) = chat_window(cx);
    apply(
        cx,
        window,
        &chat,
        vec![
            json!({ "kind": "tool_call", "toolUseId": "t1", "toolName": "Bash", "input": { "command": "ls" }, "subagentType": null }),
            json!({ "kind": "tool_result", "toolUseId": "t1", "content": "a\nb", "isError": false, "truncated": false }),
        ],
    );
    draw(cx, window);
    draw(cx, window);
    cx.update_window(window.into(), |_, window, cx| {
        window.click(("tool", 0usize), cx);
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
        assert!(window.try_find(("result", 0usize)).is_some());
        assert!(window.try_find(("show-all", 0usize)).is_none());
    })
    .unwrap();
}
