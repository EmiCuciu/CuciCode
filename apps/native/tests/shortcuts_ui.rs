mod common;

use common::{close, draw, fake_cli, press, start_app};
use cucicode_native::shortcuts;
use gpui_kit::{AppContext, Entity, Focusable, TestAppContext};

fn active_chat_id(cx: &mut TestAppContext, app: &Entity<cucicode_native::AppView>) -> Option<String> {
    cx.read(|cx| app.read(cx).tabs().active().map(|tab| tab.chat_id.clone()))
}

fn tab_count(cx: &mut TestAppContext, app: &Entity<cucicode_native::AppView>) -> usize {
    cx.read(|cx| app.read(cx).tabs().len())
}

#[gpui_kit::test]
fn the_shortcuts_open_switch_and_close_tabs(cx: &mut TestAppContext) {
    let (window, app, first) = start_app(cx, &fake_cli());
    cx.update(shortcuts::init);
    draw(cx, window);
    let first_id = cx.read(|cx| first.read(cx).chat_id().to_owned());

    press(cx, window, "ctrl-n");
    assert_eq!(tab_count(cx, &app), 2);
    let second_id = active_chat_id(cx, &app).unwrap();
    assert_ne!(second_id, first_id);

    press(cx, window, "ctrl-tab");
    assert_eq!(active_chat_id(cx, &app), Some(first_id.clone()));
    press(cx, window, "ctrl-shift-tab");
    assert_eq!(active_chat_id(cx, &app), Some(second_id.clone()));
    press(cx, window, "ctrl-pageup");
    assert_eq!(active_chat_id(cx, &app), Some(first_id.clone()));
    press(cx, window, "ctrl-pagedown");
    assert_eq!(active_chat_id(cx, &app), Some(second_id.clone()));

    press(cx, window, "ctrl-w");
    assert_eq!(tab_count(cx, &app), 1);
    assert_eq!(active_chat_id(cx, &app), Some(first_id));
    close(cx, window);
}

#[gpui_kit::test]
fn closing_the_terminal_panel_puts_the_cursor_back_in_the_composer(cx: &mut TestAppContext) {
    let (window, app, chat) = start_app(cx, &fake_cli());
    cx.update(shortcuts::init);
    cx.update(cucicode_native::terminal::init);
    draw(cx, window);
    cx.update_window(window.into(), |_, window, cx| app.update(cx, |app, cx| app.toggle_terminal(window, cx))).unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        let composer = chat.read(cx).input().read(cx).focus_handle(cx);
        assert!(!composer.is_focused(window));
    })
    .unwrap();
    cx.update_window(window.into(), |_, window, cx| app.update(cx, |app, cx| app.toggle_terminal(window, cx))).unwrap();
    draw(cx, window);
    cx.update_window(window.into(), |_, window, cx| {
        let composer = chat.read(cx).input().read(cx).focus_handle(cx);
        assert!(composer.is_focused(window));
    })
    .unwrap();
    close(cx, window);
}

#[gpui_kit::test]
fn the_focus_shortcut_puts_the_cursor_in_the_composer(cx: &mut TestAppContext) {
    let (window, app, chat) = start_app(cx, &fake_cli());
    cx.update(shortcuts::init);
    draw(cx, window);
    cx.update_window(window.into(), |_, window, cx| {
        let composer = chat.read(cx).input().read(cx).focus_handle(cx);
        assert!(!composer.is_focused(window));
        let _ = &app;
    })
    .unwrap();
    press(cx, window, "ctrl-l");
    cx.update_window(window.into(), |_, window, cx| {
        let composer = chat.read(cx).input().read(cx).focus_handle(cx);
        assert!(composer.is_focused(window));
    })
    .unwrap();
    close(cx, window);
}
