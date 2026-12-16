use std::collections::HashSet;

use cucicode_core::tracker::draft::parse;
use cucicode_core::tracker::{TicketGraph, TicketNode, TicketStage};
use cucicode_native::stories::{appended, chat_id, insert_suggestion, is_story_session, requested_ids, story_at_line, suggestions, ticket_matches, typed_reference};
use cucicode_orchestration::story_tools::STORY_BRIEF;

fn ticket(id: &str, title: &str) -> TicketNode {
    TicketNode {
        id: id.into(),
        title: title.into(),
        state: String::new(),
        stage: TicketStage::Open,
        url: None,
        labels: Vec::new(),
        ready: false,
        draft: false,
        assignees: Vec::new(),
        assignee_names: Vec::new(),
        layer: 0,
        row: 0,
    }
}

#[test]
fn a_relation_value_offers_story_and_ticket_ids() {
    assert_eq!(typed_reference("blocks: S1, NE", 14).as_deref(), Some("NE"));
    assert_eq!(typed_reference("blocked by: ", 12).as_deref(), Some(""));
    assert_eq!(typed_reference("labels: Fr", 10), None);
    assert_eq!(typed_reference("blocks", 3), None);
    let draft = parse("## S1 First\n\n## S2 Second\n", &HashSet::new());
    let base = TicketGraph { nodes: vec![ticket("NEX-12", "Old"), ticket("NEX-130", "Other")], ..TicketGraph::default() };
    let all: Vec<String> = suggestions("", Some("S2"), &draft, Some(&base)).into_iter().map(|suggestion| suggestion.id).collect();
    assert_eq!(all, vec!["S1".to_owned(), "NEX-12".to_owned(), "NEX-130".to_owned()]);
    assert_eq!(suggestions("nex-13", None, &draft, Some(&base)).len(), 1);
}

#[test]
fn a_suggestion_replaces_what_was_typed() {
    assert_eq!(insert_suggestion("blocks: S1, NE", 14, "NEX-12"), ("blocks: S1, NEX-12".to_owned(), 18));
    assert_eq!(insert_suggestion("parent:", 7, "NEX-5"), ("parent: NEX-5".to_owned(), 13));
    assert_eq!(insert_suggestion("blocks: S|x", 9, "S2"), ("blocks: S2|x".to_owned(), 10));
}

#[test]
fn the_story_under_the_caret_and_the_ids_to_load_are_found() {
    let text = "## S1 A\nblocks: \n## NEX-4 B\nparent: ";
    assert_eq!(story_at_line(text, 1).as_deref(), Some("S1"));
    assert_eq!(story_at_line(text, 3).as_deref(), Some("NEX-4"));
    assert_eq!(requested_ids("NEX-12, NEX-13 nex-1 #4 NEX-12"), vec!["NEX-12".to_owned(), "NEX-13".to_owned(), "#4".to_owned()]);
    assert_eq!(appended("## S1 A\n\n", "## NEX-1 B\n"), "## S1 A\n\n## NEX-1 B\n");
    assert_eq!(appended("", "## NEX-1 B\n"), "## NEX-1 B\n");
    assert_eq!(chat_id("p1"), "p1::stories");
}

#[test]
fn the_document_splits_into_one_tab_per_story_and_joins_back() {
    use cucicode_native::stories::{join_sections, new_section, section_of_line, section_starts, section_title, split_sections};
    let document = "Intro\n## S1 A\nlabels: x\n\nBody\n\n## NEX-4 B\nBody B\n";
    let sections = split_sections(document);
    assert_eq!(sections, vec!["Intro\n## S1 A\nlabels: x\n\nBody".to_owned(), "## NEX-4 B\nBody B".to_owned()]);
    let joined = join_sections(&sections);
    assert_eq!(joined, "Intro\n## S1 A\nlabels: x\n\nBody\n\n## NEX-4 B\nBody B\n");
    let starts = section_starts(&sections);
    assert_eq!(starts, vec![1, 7]);
    assert_eq!(joined.lines().nth(6), Some("## NEX-4 B"));
    assert_eq!(section_of_line(&starts, 8), (1, 2));
    assert_eq!(section_of_line(&starts, 3), (0, 3));
    assert_eq!(new_section(&joined), "## S2 ");
    assert_eq!(section_title("## S2 "), "New story");
    assert_eq!(section_title(&sections[1]), "NEX-4 B");
    assert!(split_sections("").is_empty());
    assert_eq!(join_sections(&[String::new()]), "");
}

#[test]
fn the_picker_matches_ids_and_titles_after_the_last_comma_and_skips_open_tabs() {
    let tickets = vec![ticket("NEX-12", "Login page"), ticket("NEX-13", "Logout"), ticket("NEX-14", "Search")];
    let open: HashSet<String> = ["NEX-13".to_owned()].into_iter().collect();
    let ids = |input: &str, limit: usize| ticket_matches(input, &tickets, &open, limit).into_iter().map(|ticket| ticket.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids("NEX-14, log", 8), vec!["NEX-12"]);
    assert_eq!(ids("", 8), vec!["NEX-12", "NEX-14"]);
    assert_eq!(ids("", 1), vec!["NEX-12"]);
    assert_eq!(ids("nex-14", 8), vec!["NEX-14"]);
}

#[test]
fn story_sessions_are_told_apart_by_the_brief_at_the_start() {
    let prompt = format!("{STORY_BRIEF}\n\nwrite a story");
    assert!(is_story_session(Some(&prompt), "Follow-up mock story"));
    assert!(is_story_session(None, &prompt));
    assert!(!is_story_session(Some("say hi"), "say hi"));
    assert!(!is_story_session(None, "(You are helping"));
}
