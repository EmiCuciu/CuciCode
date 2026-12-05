use cucicode_core::stories::{parse_story, Story};
use cucicode_native::stories_view::{draft_from_form, form_from, is_plain_status, lines_of, matching, status_label, with_other_status, with_status, RUN_UNAVAILABLE, STATUSES};

fn story(id: &str, status: &str, feature: &str, archived: bool) -> Story {
    let content = format!("---\nid: {id}\ntitle: Title of {id}\nstatus: {status}\nfeature: {feature}\n---\nBody of {id}\n");
    parse_story(std::path::Path::new(&format!("Stories/{id}.md")), &content, archived)
}

#[test]
fn stories_group_by_status_and_archived_ones_count_as_done() {
    let stories = vec![story("S-1", "todo", "auth", false), story("S-2", "review", "auth", false), story("S-3", "done", "ui", true), story("S-4", "blocked", "ui", false)];
    let ids = |list: Vec<&Story>| list.into_iter().map(|story| story.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(with_status(&stories, "todo")), ["S-1"]);
    assert_eq!(ids(with_status(&stories, "review")), ["S-2"]);
    assert_eq!(ids(with_status(&stories, "done")), ["S-3"]);
    assert_eq!(ids(with_other_status(&stories)), ["S-4"]);
    assert_eq!(STATUSES.len(), 4);
    assert_eq!(status_label("in_progress"), "in progress");
}

#[test]
fn the_search_looks_at_id_title_and_feature() {
    let stories = vec![story("S-1", "todo", "auth", false), story("S-2", "todo", "billing", false)];
    assert_eq!(matching(&stories, "billing").len(), 1);
    assert_eq!(matching(&stories, "s-1").len(), 1);
    assert_eq!(matching(&stories, "title of").len(), 2);
    assert_eq!(matching(&stories, "  ").len(), 2);
    assert!(matching(&stories, "zzz").is_empty());
}

#[test]
fn the_form_becomes_a_draft_and_a_story_fills_the_form() {
    assert!(draft_from_form("  ", "", "", "", "").is_err());
    let draft = draft_from_form(" Add login ", "auth", "works\n\n  fails cleanly \n", "src/**", "Text").unwrap();
    assert_eq!(draft.title, "Add login");
    assert_eq!(draft.acceptance_criteria, ["works", "fails cleanly"]);
    assert_eq!(draft.owned_files, ["src/**"]);
    assert_eq!(lines_of("a\n b \n"), ["a", "b"]);
    let existing = story("S-9", "todo", "auth", false);
    let [title, feature, criteria, files, body] = form_from(&existing);
    assert_eq!((title.as_str(), feature.as_str(), criteria.as_str(), files.as_str(), body.as_str()), ("Title of S-9", "auth", "", "", "Body of S-9"));
}

#[test]
fn statuses_are_one_plain_word_and_run_explains_why_it_is_off() {
    assert!(is_plain_status("in_progress"));
    assert!(!is_plain_status("a: b"));
    assert!(!is_plain_status(""));
    assert!(RUN_UNAVAILABLE.contains("pipeline"));
}
