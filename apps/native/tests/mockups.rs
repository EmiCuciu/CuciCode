use std::path::{Path, PathBuf};

use cucicode_native::mockups::{attached_note, mockup_line, pulled_note, section_title, section_where, selected_mockup, shown_sections, undo_note, update_line};
use cucicode_native::pipelines::logic::add_chat_directory;
use cucicode_orchestration::mockups::remote::{FolderKind, RemoteStatus};
use cucicode_orchestration::mockups::{Mockup, MockupSection, SectionSource};
use serde_json::json;

const NOW: f64 = 1_700_000_000_000.0;
const MINUTE_MS: u64 = 60_000;

fn mockup(name: &str, minutes_ago: u64) -> Mockup {
    Mockup {
        name: name.to_owned(),
        title: name.to_uppercase(),
        file: PathBuf::from(format!("/work/{name}.html")),
        modified_ms: NOW as u64 - minutes_ago * MINUTE_MS,
        size: 2048,
        undo_count: 0,
        unpublished: false,
    }
}

fn section(source: SectionSource, label: &str, mockups: Vec<Mockup>) -> MockupSection {
    MockupSection { dir: PathBuf::from("/work"), label: label.to_owned(), source, read_only: source == SectionSource::Import, remote: None, mockups }
}

fn remote(branch: Option<&str>, updated_at_ms: Option<u64>) -> RemoteStatus {
    RemoteStatus { kind: FolderKind::Location, link: String::new(), label: "docs/mockups".to_owned(), branch: branch.map(str::to_owned), unpublished: Vec::new(), updated_at_ms, error: None }
}

#[test]
fn empty_repo_sections_are_left_out_but_the_locations_stay() {
    let sections = vec![
        section(SectionSource::Location, "docs/mockups", Vec::new()),
        section(SectionSource::Repo, "web/.mockups", Vec::new()),
        section(SectionSource::Repo, "api/.mockups", vec![mockup("a", 1)]),
    ];
    let shown: Vec<&str> = shown_sections(&sections).iter().map(|section| section.label.as_str()).collect();
    assert_eq!(shown, ["docs/mockups", "api/.mockups"]);
}

#[test]
fn sections_are_titled_by_their_source() {
    assert_eq!(section_title(&section(SectionSource::Location, "docs/mockups", Vec::new())), "Mockups location");
    assert_eq!(section_title(&section(SectionSource::Import, "x", Vec::new())), "Import location");
    assert_eq!(section_title(&section(SectionSource::Repo, "web/.mockups", Vec::new())), "web");
}

#[test]
fn a_repo_section_says_it_is_never_committed_and_a_linked_one_names_its_branch() {
    assert_eq!(section_where(&section(SectionSource::Repo, "web/.mockups", Vec::new())), "web/.mockups · never committed");
    let mut linked = section(SectionSource::Location, "docs/mockups", Vec::new());
    linked.remote = Some(remote(Some("main"), None));
    assert_eq!(section_where(&linked), "docs/mockups · main");
}

#[test]
fn a_linked_folder_tells_when_it_was_updated() {
    assert_eq!(update_line(&remote(None, None), false, NOW), "Not downloaded yet");
    assert_eq!(update_line(&remote(None, Some(NOW as u64 - 5 * MINUTE_MS)), true, NOW), "Updated 5m ago · read-only");
}

#[test]
fn a_mockup_line_has_its_name_age_and_size() {
    assert_eq!(mockup_line(&mockup("login", 5), NOW), "login · 5m ago · 2.0 KB");
}

#[test]
fn the_picked_mockup_is_used_else_the_first_shown() {
    let sections = vec![section(SectionSource::Repo, "web/.mockups", Vec::new()), section(SectionSource::Repo, "api/.mockups", vec![mockup("a", 1), mockup("b", 2)])];
    assert_eq!(selected_mockup(&sections, None).map(|(_, mockup)| mockup.name.as_str()), Some("a"));
    assert_eq!(selected_mockup(&sections, Some(Path::new("/work/b.html"))).map(|(_, mockup)| mockup.name.as_str()), Some("b"));
    assert_eq!(selected_mockup(&sections, Some(Path::new("/work/gone.html"))).map(|(_, mockup)| mockup.name.as_str()), Some("a"));
    assert!(selected_mockup(&[], None).is_none());
}

#[test]
fn notes_tell_what_an_action_did() {
    assert_eq!(undo_note(0), "Back to the previous version.");
    assert_eq!(undo_note(2), "Back to the previous version (2 more kept).");
    assert_eq!(pulled_note(1, " WEB-12 "), "Pulled 1 mockup from WEB-12.");
    assert_eq!(attached_note("WEB-12", Some("https://x/1")), "Attached to WEB-12: https://x/1");
    assert_eq!(attached_note("WEB-12", None), "Attached to WEB-12.");
}

#[test]
fn a_chat_directory_is_added_once_beside_the_chat_settings() {
    let mut params = json!({ "chatId": "c", "settings": { "outputStyle": "default" } });
    add_chat_directory(&mut params, "/data/mockups");
    add_chat_directory(&mut params, "/data/mockups");
    assert_eq!(params["settings"], json!({ "outputStyle": "default", "permissions": { "additionalDirectories": ["/data/mockups"] } }));
    let mut bare = json!({ "chatId": "c" });
    add_chat_directory(&mut bare, "/data/mockups");
    assert_eq!(bare["settings"]["permissions"]["additionalDirectories"], json!(["/data/mockups"]));
}
