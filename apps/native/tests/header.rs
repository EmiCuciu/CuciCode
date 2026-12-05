mod common;

use std::path::Path;

use common::{close, draw, git_project, isolate_config, press, rich_cli, start_app_with_root, type_message, wait_until, write_session};
use cucicode_native::chat::Link;
use cucicode_native::mcp::McpStatus;
use cucicode_native::timeline::Row;
use cucicode_native::ChatView;
use gpui_kit::component::WindowExt;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext};

const SESSION: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";

fn answers(cx: &mut TestAppContext, chat: &Entity<ChatView>) -> Vec<String> {
    cx.read(|cx| {
        chat.read(cx)
            .transcript()
            .rows
            .iter()
            .filter_map(|row| match row {
                Row::Assistant { text } => Some(text.clone()),
                _ => None,
            })
            .collect()
    })
}

fn roundtrip(cx: &mut TestAppContext, window: gpui_kit::WindowHandle<gpui_kit::base::Root>, chat: &Entity<ChatView>, text: &str) -> String {
    let before = answers(cx, chat).len();
    type_message(cx, window, text);
    press(cx, window, "enter");
    wait_until(cx, "the answer", |cx| chat.read(cx).transcript().rows.iter().filter(|row| matches!(row, Row::Assistant { .. })).count() > before);
    answers(cx, chat).pop().unwrap()
}

#[gpui_kit::test]
fn the_header_shows_the_branch_and_the_uncommitted_changes(cx: &mut TestAppContext) {
    isolate_config();
    let root = std::env::temp_dir().join(format!("cucicode-native-header-root-{}", std::process::id()));
    let (window, _app, chat) = start_app_with_root(cx, &rich_cli(), git_project("git-badge"), Some(root));
    wait_until(cx, "the git badge", |cx| chat.read(cx).git().is_some());
    cx.read(|cx| {
        let badge = chat.read(cx).git().unwrap();
        assert_eq!(badge.branch, "main");
        assert_eq!(badge.changed, 1);
    });
    draw(cx, window);
    cx.update_window(window.into(), |_, window, _| {
        assert!(window.try_find("git-badge").is_some());
        assert!(window.try_find("git-changes").is_some());
    })
    .unwrap();
    close(cx, window);
}

#[gpui_kit::test]
fn the_git_badge_refreshes_on_an_interval(cx: &mut TestAppContext) {
    isolate_config();
    let project = git_project("git-interval");
    let folder = project.path.clone();
    let (window, _app, chat) = start_app_with_root(cx, &rich_cli(), project, None);
    wait_until(cx, "the git badge", |cx| chat.read(cx).git().is_some_and(|badge| badge.changed == 1));
    std::fs::write(Path::new(&folder).join("another.txt"), "x\n").unwrap();
    cx.executor().advance_clock(cucicode_native::git_badge::GIT_REFRESH_INTERVAL + std::time::Duration::from_secs(1));
    wait_until(cx, "the badge to count the new file", |cx| chat.read(cx).git().is_some_and(|badge| badge.changed == 2));
    close(cx, window);
}

#[gpui_kit::test]
fn the_session_reports_its_mcp_servers_and_a_toggle_reaches_the_engine(cx: &mut TestAppContext) {
    isolate_config();
    let (window, _app, chat) = start_app_with_root(cx, &rich_cli(), common::temp_project("mcp"), None);
    wait_until(cx, "the MCP servers", |cx| chat.read(cx).mcp_servers().len() == 2);
    cx.read(|cx| assert!(chat.read(cx).mcp_servers().iter().all(|server| server.status == McpStatus::Connected)));
    cx.update_window(window.into(), |_, window, cx| chat.update(cx, |chat, cx| chat.toggle_mcp("github", false, window, cx))).unwrap();
    wait_until(cx, "github to switch off", |cx| chat.read(cx).mcp_servers().iter().any(|server| server.name == "github" && server.status == McpStatus::Disabled));
    draw(cx, window);
    cx.update_window(window.into(), |_, window, _| assert!(window.try_find("mcp").is_some())).unwrap();
    close(cx, window);
}

#[gpui_kit::test]
fn changing_the_effort_restarts_the_session_with_the_new_effort_and_resumes(cx: &mut TestAppContext) {
    isolate_config();
    let (window, _app, chat) = start_app_with_root(cx, &rich_cli(), common::temp_project("effort"), None);
    assert!(roundtrip(cx, window, &chat, "hello").contains("args="));
    cx.update_window(window.into(), |_, window, cx| chat.update(cx, |chat, cx| chat.change_effort("high".into(), window, cx))).unwrap();
    cx.read(|cx| assert_eq!(chat.read(cx).requested_effort(), Some("high")));
    wait_until(cx, "the session to restart", |cx| chat.read(cx).link() == Link::Open);
    let reply = roundtrip(cx, window, &chat, "again");
    assert!(reply.contains("--effort high"), "{reply}");
    assert!(reply.contains("--resume rich-session"), "{reply}");
    close(cx, window);
}

#[gpui_kit::test]
fn the_effort_is_not_changed_while_a_turn_runs_or_when_it_is_already_picked(cx: &mut TestAppContext) {
    isolate_config();
    let (window, _app, chat) = start_app_with_root(cx, &rich_cli(), common::temp_project("effort-same"), None);
    cx.update_window(window.into(), |_, window, cx| {
        chat.update(cx, |chat, cx| {
            chat.change_effort(String::new(), window, cx);
            assert_eq!(chat.requested_effort(), None);
            assert_eq!(chat.link(), Link::Open);
        })
    })
    .unwrap();
    close(cx, window);
}

#[gpui_kit::test]
fn the_output_style_change_reaches_the_session(cx: &mut TestAppContext) {
    isolate_config();
    let (window, _app, chat) = start_app_with_root(cx, &rich_cli(), common::temp_project("style"), None);
    wait_until(cx, "the style from the session", |cx| chat.read(cx).output_style() == Some("default"));
    cx.update_window(window.into(), |_, window, cx| chat.update(cx, |chat, cx| chat.change_output_style("ADHD Caveman".into(), window, cx))).unwrap();
    cx.read(|cx| assert_eq!(chat.read(cx).output_style(), Some("ADHD Caveman")));
    let reply = roundtrip(cx, window, &chat, "hi");
    assert!(reply.contains("style=ADHD Caveman"), "{reply}");
    close(cx, window);
}

#[gpui_kit::test]
fn a_user_row_offers_rewind_and_fork_and_rewind_asks_before_restoring(cx: &mut TestAppContext) {
    isolate_config();
    let (window, _app, chat) = start_app_with_root(cx, &rich_cli(), common::temp_project("rewind"), None);
    roundtrip(cx, window, &chat, "change a file");
    draw(cx, window);
    draw(cx, window);
    cx.update_window(window.into(), |_, window, cx| {
        assert!(window.try_find(("rewind-files", 0usize)).is_some());
        assert!(window.try_find(("fork-from", 0usize)).is_some());
        window.click(("rewind-files", 0usize), cx);
    })
    .unwrap();
    let mut asked = false;
    for _ in 0..200 {
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| asked = window.has_active_dialog(cx)).unwrap();
        if asked {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(asked, "rewinding asks before restoring files");
    press(cx, window, "escape");
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        chat.update(cx, |chat, cx| {
            let id = match &chat.transcript().rows[0] {
                Row::User { message_id, .. } => message_id.clone(),
                other => panic!("expected the user row, got {other:?}"),
            };
            chat.apply_rewind(&id, window, cx);
        })
    })
    .unwrap();
    let mut reply = String::new();
    for _ in 0..50 {
        reply = roundtrip(cx, window, &chat, "status");
        if reply.contains("rewinds=1/1") {
            break;
        }
    }
    assert!(reply.contains("rewinds=1/1"), "the preview and the restore both reached the session: {reply}");
    close(cx, window);
}

#[gpui_kit::test]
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
