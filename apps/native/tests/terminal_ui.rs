mod common;

use common::{close, draw, open, press, temp_project, wait_until};
use cucicode_native::terminal::metrics::GridSize;
use cucicode_native::terminal::TerminalPanel;
use gpui_kit::{AppContext, Entity, TestAppContext};

fn echo_command() -> &'static str {
    if cfg!(windows) {
        "Write-Output ('na'+'tive-ok')\r"
    } else {
        "echo na''tive-ok\r"
    }
}

fn shows(cx: &gpui_kit::App, panel: &Entity<TerminalPanel>, index: usize, text: &str) -> bool {
    panel.read(cx).views().get(index).is_some_and(|view| view.read(cx).lines().iter().any(|line| line == text))
}

#[gpui_kit::test]
fn a_terminal_runs_the_shell_and_the_grid_shows_its_output(cx: &mut TestAppContext) {
    let project = temp_project("terminal");
    let folder = std::path::PathBuf::from(&project.path);
    let (window, panel) = open(cx, move |window, cx| cx.new(|cx| TerminalPanel::new(folder, window, cx)));
    cx.update_window(window.into(), |_, window, cx| panel.update(cx, |panel, cx| panel.toggle(window, cx))).unwrap();
    draw(cx, window);
    cx.read(|cx| {
        assert!(panel.read(cx).is_visible());
        assert_eq!(panel.read(cx).views().len(), 1);
    });
    let view = cx.read(|cx| panel.read(cx).active_view().cloned()).unwrap();
    cx.read(|cx| view.read(cx).send(echo_command()));
    wait_until(cx, "the command's output on the grid", |cx| view.read(cx).lines().iter().any(|line| line == "native-ok"));
    close(cx, window);
}

#[gpui_kit::test]
fn the_grid_takes_the_size_of_the_panel_and_tabs_keep_their_own_shells(cx: &mut TestAppContext) {
    let project = temp_project("terminal-tabs");
    let folder = std::path::PathBuf::from(&project.path);
    let (window, panel) = open(cx, move |window, cx| cx.new(|cx| TerminalPanel::new(folder, window, cx)));
    cx.update_window(window.into(), |_, window, cx| panel.update(cx, |panel, cx| panel.toggle(window, cx))).unwrap();
    draw(cx, window);
    cx.run_until_parked();
    draw(cx, window);
    let first = cx.read(|cx| panel.read(cx).active_view().cloned()).unwrap();
    cx.read(|cx| assert_ne!(first.read(cx).size(), GridSize::default()));

    cx.update_window(window.into(), |_, window, cx| panel.update(cx, |panel, cx| panel.open_tab(window, cx))).unwrap();
    cx.read(|cx| assert_eq!(panel.read(cx).views().len(), 2));
    let second = cx.read(|cx| panel.read(cx).active_view().cloned()).unwrap();
    cx.read(|cx| second.read(cx).send(echo_command()));
    wait_until(cx, "the second tab to show its output", |cx| shows(cx, &panel, 1, "native-ok"));
    cx.read(|cx| assert!(!shows(cx, &panel, 0, "native-ok")));

    cx.update_window(window.into(), |_, _, cx| panel.update(cx, |panel, cx| panel.close_tab(0, cx))).unwrap();
    cx.read(|cx| {
        assert_eq!(panel.read(cx).views().len(), 1);
        assert!(panel.read(cx).is_visible());
    });
    cx.update_window(window.into(), |_, _, cx| panel.update(cx, |panel, cx| panel.close_tab(0, cx))).unwrap();
    cx.read(|cx| assert!(!panel.read(cx).is_visible()));
    close(cx, window);
}

#[gpui_kit::test]
fn toggling_hides_and_shows_the_panel_without_closing_the_shells(cx: &mut TestAppContext) {
    let project = temp_project("terminal-toggle");
    let folder = std::path::PathBuf::from(&project.path);
    let (window, panel) = open(cx, move |window, cx| cx.new(|cx| TerminalPanel::new(folder, window, cx)));
    cx.update_window(window.into(), |_, window, cx| panel.update(cx, |panel, cx| panel.toggle(window, cx))).unwrap();
    cx.update_window(window.into(), |_, window, cx| panel.update(cx, |panel, cx| panel.toggle(window, cx))).unwrap();
    cx.read(|cx| {
        assert!(!panel.read(cx).is_visible());
        assert_eq!(panel.read(cx).views().len(), 1);
    });
    cx.update_window(window.into(), |_, window, cx| panel.update(cx, |panel, cx| panel.toggle(window, cx))).unwrap();
    cx.read(|cx| {
        assert!(panel.read(cx).is_visible());
        assert_eq!(panel.read(cx).views().len(), 1);
    });
    close(cx, window);
}

#[gpui_kit::test]
fn keys_pressed_in_the_focused_terminal_reach_the_shell(cx: &mut TestAppContext) {
    let project = temp_project("terminal-keys");
    let folder = std::path::PathBuf::from(&project.path);
    let (window, panel) = open(cx, move |window, cx| cx.new(|cx| TerminalPanel::new(folder, window, cx)));
    cx.update_window(window.into(), |_, window, cx| panel.update(cx, |panel, cx| panel.toggle(window, cx))).unwrap();
    draw(cx, window);
    for key in ["z", "q", "x", "j"] {
        press(cx, window, key);
    }
    wait_until(cx, "the typed keys echoed by the shell", |cx| panel.read(cx).views().first().is_some_and(|view| view.read(cx).lines().iter().any(|line| line.ends_with("zqxj"))));
    close(cx, window);
}
