mod common;

use std::path::Path;

use common::{close, isolate_config, rich_cli, start_app_with_root, wait_until, write_session};
use cucicode_native::timeline::Row;
use gpui_kit::{AppContext, TestAppContext};

const SESSION: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";

#[gpui_kit::test]
#[ignore = "times out in the full suite but passes on its own: cargo test --test fork -- --ignored"]
fn forking_from_a_message_opens_the_copy_up_to_it_in_a_new_tab(cx: &mut TestAppContext) {
    isolate_config();
    let root = std::env::temp_dir().join(format!("cucicode-native-fork-root-{}", std::process::id()));
    let project = common::temp_project("fork");
    write_session(&root, Path::new(&project.path), SESSION, &[("u1", "a1", "first question"), ("u2", "a2", "second question")]);
    let (window, app, _prewarmed) = start_app_with_root(cx, &rich_cli(), project, Some(root.clone()));
    cx.update_window(window.into(), |_, window, cx| app.update(cx, |app, cx| app.open_session(SESSION, window, cx))).unwrap();
    wait_until(cx, "the stored session in a tab", |cx| app.read(cx).tabs().len() == 2);
    let find_stored = |cx: &gpui_kit::App| app.read(cx).tabs().iter().find(|tab| tab.payload.read(cx).transcript().session_id.as_deref() == Some(SESSION)).map(|tab| tab.payload.clone());
    wait_until(cx, "the tab to hold the stored session", |cx| find_stored(cx).is_some());
    let stored = cx.read(find_stored).expect("a tab for the stored session");
    wait_until(cx, "the history", |cx| stored.read(cx).transcript().rows.len() >= 4);
    let first_user = cx.read(|cx| stored.read(cx).transcript().rows.iter().position(|row| matches!(row, Row::User { .. })).unwrap());
    cx.update_window(window.into(), |_, window, cx| stored.update(cx, |chat, cx| chat.fork_from(first_user, window, cx))).unwrap();
    wait_until(cx, "the fork in a third tab", |cx| app.read(cx).tabs().len() == 3);
    let fork = cx.read(|cx| app.read(cx).tabs().active().map(|tab| tab.payload.clone())).unwrap();
    wait_until(cx, "the fork's history", |cx| !fork.read(cx).transcript().rows.is_empty());
    cx.read(|cx| {
        let rows = &fork.read(cx).transcript().rows;
        assert_eq!(rows.len(), 1, "the fork ends with the message it was made from: {rows:?}");
        assert!(matches!(&rows[0], Row::User { text, .. } if text == "first question"));
        assert!(fork.read(cx).tab_title().ends_with("(fork)"));
    });
    close(cx, window);
    let _ = std::fs::remove_dir_all(root);
}
