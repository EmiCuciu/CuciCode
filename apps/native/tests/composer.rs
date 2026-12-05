mod common;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use common::{close, draw, echo_cli, fake_cli, press, start_app, start_app_in, temp_project, type_message, wait_until};
use cucicode_native::attachments::PendingAttachment;
use cucicode_native::chat::MenuKind;
use cucicode_native::timeline::{Outcome, Row, RunState};
use cucicode_native::ChatView;
use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, WindowHandle};
use serde_json::Value;

fn reset_input(cx: &mut TestAppContext, window: WindowHandle<Root>, chat: &Entity<ChatView>) {
    cx.update_window(window.into(), |_, window, cx| {
        chat.update(cx, |chat, cx| {
            chat.input().update(cx, |input, cx| input.set_value("", window, cx));
            chat.close_menu(cx);
        })
    })
    .unwrap();
}

fn input_value(cx: &mut TestAppContext, chat: &Entity<ChatView>) -> String {
    cx.read(|cx| chat.read(cx).input().read(cx).value().to_string())
}

fn menu_labels(cx: &mut TestAppContext, chat: &Entity<ChatView>) -> Vec<String> {
    cx.read(|cx| chat.read(cx).menu().map(|menu| menu.items.iter().map(|item| item.label.clone()).collect()).unwrap_or_default())
}

fn open_prompt_index(cx: &mut TestAppContext, chat: &Entity<ChatView>) -> usize {
    wait_until(cx, "a permission card", |cx| chat.read(cx).transcript().open_prompt().is_some());
    cx.read(|cx| chat.read(cx).transcript().rows.iter().position(|row| matches!(row, Row::Permission { outcome: None, .. })).unwrap())
}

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

fn click_when_drawn(cx: &mut TestAppContext, window: WindowHandle<Root>, id: impl Into<gpui_kit::ElementId> + Clone) {
    draw(cx, window);
    draw(cx, window);
    cx.update_window(window.into(), |_, window, cx| window.click(id, cx)).unwrap();
}

#[gpui_kit::test]
fn messages_typed_while_claude_waits_are_queued_and_sent_in_order_as_turns_end(cx: &mut TestAppContext) {
    let (window, _app, chat) = start_app(cx, &fake_cli());
    type_message(cx, window, "first");
    press(cx, window, "enter");
    let card = open_prompt_index(cx, &chat);
    for text in ["second", "third"] {
        reset_input(cx, window, &chat);
        type_message(cx, window, text);
        press(cx, window, "enter");
    }
    cx.read(|cx| {
        let view = chat.read(cx);
        let queued: Vec<&str> = view.queue().iter().map(|message| message.text.as_str()).collect();
        assert_eq!(queued, ["second", "third"]);
        assert_eq!(view.transcript().run_state, RunState::WaitingForYou);
    });
    assert_eq!(user_texts(cx, &chat), ["first"]);
    draw(cx, window);
    cx.update_window(window.into(), |_, window, _| assert!(window.try_find(("queued", 1usize)).is_some())).unwrap();

    click_when_drawn(cx, window, ("allow", card));
    let second = {
        wait_until(cx, "the second message to go out", |cx| chat.read(cx).transcript().rows.iter().filter(|row| matches!(row, Row::Permission { .. })).count() == 2);
        open_prompt_index(cx, &chat)
    };
    cx.read(|cx| {
        let queued: Vec<&str> = chat.read(cx).queue().iter().map(|message| message.text.as_str()).collect();
        assert_eq!(queued, ["third"]);
    });
    click_when_drawn(cx, window, ("allow", second));
    wait_until(cx, "the third message to go out", |cx| chat.read(cx).transcript().rows.iter().filter(|row| matches!(row, Row::Permission { .. })).count() == 3);
    let third = open_prompt_index(cx, &chat);
    click_when_drawn(cx, window, ("deny", third));
    wait_until(cx, "the last turn to end", |cx| chat.read(cx).transcript().rows.iter().filter(|row| matches!(row, Row::TurnEnd { .. })).count() == 3);
    assert_eq!(user_texts(cx, &chat), ["first", "second", "third"]);
    cx.read(|cx| {
        let view = chat.read(cx);
        assert!(view.queue().is_empty());
        assert!(!view.is_busy());
        let answers: Vec<&str> = view.transcript().rows.iter().filter_map(|row| if let Row::Assistant { text } = row { Some(text.as_str()) } else { None }).collect();
        assert_eq!(answers, ["allow: first", "allow: second", "deny: third"]);
        assert!(matches!(&view.transcript().rows[card], Row::Permission { outcome: Some(Outcome::Allowed), .. }));
    });
    close(cx, window);
}

#[gpui_kit::test]
fn a_queued_message_can_be_removed_before_it_is_sent(cx: &mut TestAppContext) {
    let (window, _app, chat) = start_app(cx, &fake_cli());
    type_message(cx, window, "first");
    press(cx, window, "enter");
    let card = open_prompt_index(cx, &chat);
    for text in ["unwanted", "wanted"] {
        reset_input(cx, window, &chat);
        type_message(cx, window, text);
        press(cx, window, "enter");
    }
    click_when_drawn(cx, window, ("unqueue", 0usize));
    cx.read(|cx| {
        let queued: Vec<&str> = chat.read(cx).queue().iter().map(|message| message.text.as_str()).collect();
        assert_eq!(queued, ["wanted"]);
    });
    click_when_drawn(cx, window, ("allow", card));
    wait_until(cx, "the wanted message to go out", |cx| chat.read(cx).transcript().rows.iter().filter(|row| matches!(row, Row::Permission { .. })).count() == 2);
    let second = open_prompt_index(cx, &chat);
    click_when_drawn(cx, window, ("allow", second));
    wait_until(cx, "the second turn to end", |cx| chat.read(cx).transcript().rows.iter().filter(|row| matches!(row, Row::TurnEnd { .. })).count() == 2);
    assert_eq!(user_texts(cx, &chat), ["first", "wanted"]);
    close(cx, window);
}

#[gpui_kit::test]
fn attachments_reach_the_cli_and_the_user_row_counts_them(cx: &mut TestAppContext) {
    let (window, _app, chat) = start_app(cx, &echo_cli());
    cx.update_window(window.into(), |_, window, cx| {
        chat.update(cx, |chat, cx| {
            chat.attach(PendingAttachment::from_bytes("notes.txt", "text/plain", b"hello notes"), window, cx);
            chat.attach(PendingAttachment::from_bytes("shot.png", "image/png", b"png-bytes"), window, cx);
        })
    })
    .unwrap();
    cx.read(|cx| assert_eq!(chat.read(cx).draft_attachments().len(), 2));
    draw(cx, window);
    cx.update_window(window.into(), |_, window, _| {
        assert!(window.try_find(("attachment", 0usize)).is_some());
        assert!(window.try_find(("attachment", 1usize)).is_some());
    })
    .unwrap();
    click_when_drawn(cx, window, ("detach", 0usize));
    cx.read(|cx| assert_eq!(chat.read(cx).draft_attachments().len(), 1));
    cx.update_window(window.into(), |_, window, cx| chat.update(cx, |chat, cx| chat.attach(PendingAttachment::from_bytes("notes.txt", "text/plain", b"hello notes"), window, cx))).unwrap();
    type_message(cx, window, "look at these");
    press(cx, window, "enter");
    wait_until(cx, "the echo", |cx| chat.read(cx).transcript().rows.iter().any(|row| matches!(row, Row::Assistant { text } if text.starts_with("received "))));
    cx.read(|cx| {
        let view = chat.read(cx);
        assert!(view.draft_attachments().is_empty());
        let rows = &view.transcript().rows;
        assert!(matches!(&rows[0], Row::User { text, attachments: 2, .. } if text == "look at these"));
        let Some(Row::Assistant { text }) = rows.iter().find(|row| matches!(row, Row::Assistant { .. })) else {
            panic!("no reply in {rows:?}");
        };
        let received: Vec<String> = serde_json::from_str::<Value>(text.trim_start_matches("received ")).unwrap().as_array().unwrap().iter().map(|block| block.as_str().unwrap().to_owned()).collect();
        assert_eq!(received, [format!("image:image/png:{}", STANDARD.encode(b"png-bytes")), "document:notes.txt:text:hello notes".to_owned(), "text:look at these".to_owned()]);
    });
    close(cx, window);
}

#[gpui_kit::test]
fn files_picked_from_disk_are_read_in_the_background_and_attached(cx: &mut TestAppContext) {
    let (window, _app, chat) = start_app(cx, &echo_cli());
    let folder = std::env::temp_dir().join(format!("cucicode-native-picked-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let good = folder.join("todo.md");
    std::fs::write(&good, "- ship it").unwrap();
    let binary = folder.join("blob.bin");
    std::fs::write(&binary, [0_u8, 159, 146, 150]).unwrap();
    cx.update_window(window.into(), |_, window, cx| chat.update(cx, |chat, cx| chat.attach_paths(vec![good, binary], window, cx))).unwrap();
    wait_until(cx, "the readable file", |cx| chat.read(cx).draft_attachments().len() == 1);
    cx.read(|cx| {
        let attachment = &chat.read(cx).draft_attachments()[0];
        assert_eq!((attachment.name.as_str(), attachment.media_type.as_str()), ("todo.md", "text/plain"));
    });
    close(cx, window);
}

#[gpui_kit::test]
fn the_slash_menu_lists_what_the_session_reports_filters_as_you_type_and_completes_with_enter(cx: &mut TestAppContext) {
    let (window, _app, chat) = start_app(cx, &echo_cli());
    wait_until(cx, "the session's command list", |cx| !chat.read(cx).transcript().slash_commands.is_empty());
    type_message(cx, window, "/");
    wait_until(cx, "the slash menu", |cx| chat.read(cx).menu().is_some());
    let all = menu_labels(cx, &chat);
    for expected in ["/compact", "/review", "/cucicode:build", "@agent-Explore", "@agent-reviewer"] {
        assert!(all.iter().any(|label| label == expected), "{expected} is missing from {all:?}");
    }
    cx.read(|cx| assert_eq!(chat.read(cx).menu().map(|menu| menu.kind), Some(MenuKind::Commands)));

    reset_input(cx, window, &chat);
    type_message(cx, window, "/cuc");
    wait_until(cx, "the filtered menu", |cx| chat.read(cx).menu().is_some_and(|menu| menu.items.len() == 1));
    assert_eq!(menu_labels(cx, &chat), ["/cucicode:build"]);

    reset_input(cx, window, &chat);
    type_message(cx, window, "/re");
    wait_until(cx, "the menu for re", |cx| chat.read(cx).menu().is_some_and(|menu| menu.items.len() == 3));
    press(cx, window, "enter");
    assert_eq!(input_value(cx, &chat), "/review ");
    cx.read(|cx| {
        assert!(chat.read(cx).menu().is_none());
        assert!(chat.read(cx).transcript().rows.is_empty(), "Enter completes the menu and must not send");
        assert!(chat.read(cx).queue().is_empty());
    });

    reset_input(cx, window, &chat);
    type_message(cx, window, "/re");
    wait_until(cx, "the menu for re again", |cx| chat.read(cx).menu().is_some_and(|menu| menu.items.len() == 3));
    press(cx, window, "down");
    press(cx, window, "enter");
    assert_eq!(input_value(cx, &chat), "@agent-reviewer ");

    reset_input(cx, window, &chat);
    type_message(cx, window, "/re");
    wait_until(cx, "the menu to close with escape", |cx| chat.read(cx).menu().is_some());
    press(cx, window, "escape");
    cx.read(|cx| assert!(chat.read(cx).menu().is_none()));
    close(cx, window);
}

#[gpui_kit::test]
fn at_completes_project_file_paths_best_match_first(cx: &mut TestAppContext) {
    let project = temp_project("mentions");
    let root = std::path::PathBuf::from(&project.path);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::create_dir_all(root.join("node_modules")).unwrap();
    std::fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
    std::fs::write(root.join("README.md"), "# demo").unwrap();
    std::fs::write(root.join("node_modules/main.js"), "ignored").unwrap();
    let (window, _app, chat) = start_app_in(cx, &echo_cli(), project);
    type_message(cx, window, "see @mai");
    wait_until(cx, "the project files", |cx| chat.read(cx).project_files().is_some());
    wait_until(cx, "the file menu", |cx| chat.read(cx).menu().is_some_and(|menu| !menu.items.is_empty()));
    cx.read(|cx| {
        let menu = chat.read(cx).menu().unwrap();
        assert_eq!(menu.kind, MenuKind::Files);
        assert_eq!(menu.items.iter().map(|item| item.value.as_str()).collect::<Vec<_>>(), ["src/main.rs"]);
        assert!(chat.read(cx).project_files().unwrap().iter().all(|path| !path.starts_with("node_modules")));
    });
    press(cx, window, "tab");
    assert_eq!(input_value(cx, &chat), "see @src/main.rs ");
    cx.read(|cx| assert!(chat.read(cx).menu().is_none()));
    close(cx, window);
}
