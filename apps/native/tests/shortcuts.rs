use std::collections::HashSet;

use cucicode_native::shortcuts::{terminal_closed, NEXT_TAB_PAGE_KEY, OUTSIDE_TERMINAL, PREVIOUS_TAB_PAGE_KEY, SHORTCUTS};
use cucicode_native::tabs::{Tab, Tabs};
use cucicode_native::terminal::view::KEY_CONTEXT;
use cucicode_native::terminal::TOGGLE_KEYSTROKE;
use gpui_kit::Keystroke;

fn tabs_of(ids: &[&str], active: Option<&str>) -> Tabs<()> {
    let mut tabs = Tabs::default();
    for id in ids {
        tabs.open(Tab { chat_id: (*id).to_owned(), project_id: "p".to_owned(), payload: () });
    }
    if let Some(id) = active {
        tabs.activate(id);
    }
    tabs
}

fn stepped(tabs: &Tabs<()>, delta: isize) -> Option<String> {
    tabs.step(delta).map(|tab| tab.chat_id.clone())
}

#[test]
fn every_shortcut_is_a_valid_keystroke_and_none_is_listed_twice() {
    for shortcut in SHORTCUTS {
        assert!(Keystroke::parse(shortcut.keystroke).is_ok(), "{} does not parse", shortcut.keystroke);
    }
    assert!(Keystroke::parse(NEXT_TAB_PAGE_KEY).is_ok());
    assert!(Keystroke::parse(PREVIOUS_TAB_PAGE_KEY).is_ok());
    let distinct: HashSet<&str> = SHORTCUTS.iter().map(|shortcut| shortcut.keystroke).collect();
    assert_eq!(distinct.len(), SHORTCUTS.len());
}

#[test]
fn the_terminal_toggle_is_listed_with_the_keystroke_the_terminal_binds() {
    let toggle = SHORTCUTS.iter().find(|shortcut| shortcut.label == "Show or hide the terminal").unwrap();
    assert_eq!(toggle.keystroke, TOGGLE_KEYSTROKE);
    assert!(toggle.in_terminal);
}

#[test]
fn shortcuts_that_a_shell_uses_stand_aside_inside_the_terminal() {
    assert_eq!(OUTSIDE_TERMINAL, format!("!{KEY_CONTEXT}"));
    for shortcut in SHORTCUTS.iter().filter(|shortcut| ["ctrl-n", "ctrl-w", "ctrl-l", "ctrl-k"].contains(&shortcut.keystroke)) {
        assert!(!shortcut.in_terminal, "{} would steal a shell key", shortcut.keystroke);
    }
}

#[test]
fn stepping_goes_round_the_tabs_in_both_directions() {
    let tabs = tabs_of(&["a", "b", "c"], Some("b"));
    assert_eq!(stepped(&tabs, 1).as_deref(), Some("c"));
    assert_eq!(stepped(&tabs, -1).as_deref(), Some("a"));
    let last = tabs_of(&["a", "b", "c"], Some("c"));
    assert_eq!(stepped(&last, 1).as_deref(), Some("a"));
    let first = tabs_of(&["a", "b", "c"], Some("a"));
    assert_eq!(stepped(&first, -1).as_deref(), Some("c"));
    assert_eq!(stepped(&first, 7).as_deref(), Some("b"));
}

#[test]
fn stepping_with_one_tab_stays_and_with_none_does_nothing() {
    assert_eq!(stepped(&tabs_of(&["only"], Some("only")), 1).as_deref(), Some("only"));
    assert_eq!(stepped(&tabs_of(&[], None), 1), None);
}

#[test]
fn closing_the_terminal_panel_is_what_returns_focus_to_the_composer() {
    assert!(terminal_closed(true, false));
    assert!(!terminal_closed(false, true));
    assert!(!terminal_closed(true, true));
    assert!(!terminal_closed(false, false));
}
