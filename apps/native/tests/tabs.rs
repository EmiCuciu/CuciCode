use cucicode_native::tabs::{Tab, Tabs, TAB_LIMIT};

fn tab(chat_id: &str, project_id: &str) -> Tab<u32> {
    Tab { chat_id: chat_id.to_owned(), project_id: project_id.to_owned(), payload: 0 }
}

fn front(tabs: &Tabs<u32>) -> Option<&str> {
    tabs.active().map(|tab| tab.chat_id.as_str())
}

#[test]
fn chat_ids_are_never_reused_and_name_their_project() {
    let mut tabs: Tabs<u32> = Tabs::default();
    let first = tabs.next_chat_id("alpha");
    let second = tabs.next_chat_id("alpha");
    assert_ne!(first, second);
    assert!(first.starts_with("alpha#"));
}

#[test]
fn a_new_tab_comes_to_the_front_and_events_route_to_any_tab_by_chat_id() {
    let mut tabs = Tabs::default();
    tabs.open(tab("a#1", "a"));
    tabs.open(tab("b#2", "b"));
    assert_eq!(front(&tabs), Some("b#2"));
    assert_eq!(tabs.route("a#1").map(|found| found.project_id.as_str()), Some("a"));
    assert!(tabs.route("missing").is_none());
    assert!(tabs.activate("a#1"));
    assert_eq!(front(&tabs), Some("a#1"));
    assert!(!tabs.activate("missing"));
    assert_eq!(front(&tabs), Some("a#1"));
}

#[test]
fn closing_the_front_tab_brings_a_tab_of_the_same_project_forward_first() {
    let mut tabs = Tabs::default();
    tabs.open(tab("a#1", "a"));
    tabs.open(tab("b#2", "b"));
    tabs.open(tab("a#3", "a"));
    tabs.activate("a#3");
    assert!(tabs.close("a#3").is_some());
    assert_eq!(front(&tabs), Some("a#1"));
    assert!(tabs.close("a#1").is_some());
    assert_eq!(front(&tabs), Some("b#2"));
    assert!(tabs.close("b#2").is_some());
    assert!(tabs.is_empty());
    assert_eq!(front(&tabs), None);
}

#[test]
fn closing_a_tab_behind_the_front_one_keeps_the_front() {
    let mut tabs = Tabs::default();
    tabs.open(tab("a#1", "a"));
    tabs.open(tab("b#2", "b"));
    assert!(tabs.close("a#1").is_some());
    assert_eq!(front(&tabs), Some("b#2"));
    assert!(tabs.close("a#1").is_none());
    assert_eq!(tabs.len(), 1);
}

#[test]
fn a_project_is_shown_by_the_tab_that_was_in_front_most_recently() {
    let mut tabs = Tabs::default();
    tabs.open(tab("a#1", "a"));
    tabs.open(tab("a#2", "a"));
    tabs.open(tab("b#3", "b"));
    assert_eq!(tabs.latest_of("a").map(|found| found.chat_id.as_str()), Some("a#2"));
    tabs.activate("a#1");
    assert_eq!(tabs.latest_of("a").map(|found| found.chat_id.as_str()), Some("a#1"));
    assert!(tabs.latest_of("c").is_none());
}

#[test]
fn the_strip_refuses_tabs_past_its_limit() {
    let mut tabs = Tabs::default();
    for number in 0..TAB_LIMIT {
        assert!(tabs.open(tab(&format!("a#{number}"), "a")));
    }
    assert!(tabs.is_full());
    assert!(!tabs.open(tab("a#extra", "a")));
    assert_eq!(tabs.len(), TAB_LIMIT);
}
