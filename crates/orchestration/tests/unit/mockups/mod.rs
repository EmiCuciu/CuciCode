use std::fs;

use super::*;

const LINK: &str = "https://bitbucket.org/team/tech-community-docu/src/main/mockups";

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cucicode-mockups-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn page(title: &str) -> String {
    format!("<!doctype html><html><head><title>\n  {title}\n</title></head><body></body></html>")
}

#[test]
fn reads_the_title_decoded_and_collapsed() {
    assert_eq!(title_of(&page("Tabs &amp; panels")), "Tabs & panels");
    assert_eq!(title_of("<TITLE lang=\"en\">A &lt;b&gt; &quot;c&quot; &#39;d&#39;</TITLE>"), "A <b> \"c\" 'd'");
    assert_eq!(title_of("<p>no title</p>"), "");
}

#[test]
fn names_a_mockup_as_lower_case_words_joined_by_dashes() {
    assert_eq!(slug("Team Settings — Members.HTML"), "team-settings-members");
    assert_eq!(slug("  --  "), "");
    assert_eq!(slug(&"a".repeat(80)).len(), SLUG_MAX_CHARS);
}

#[test]
fn names_history_versions_like_the_plugin_tools() {
    let at = time::Date::from_calendar_date(2026, time::Month::December, 18).unwrap().with_hms_milli(9, 30, 5, 123).unwrap().assume_utc();
    assert_eq!(version_name(at, 0), "2026-12-18T09-30-05-123Z-000.html");
    assert_eq!(version_name(at, 12), "2026-12-18T09-30-05-123Z-012.html");
}

#[test]
fn lists_sections_location_then_repos_then_import_and_a_folder_once() {
    let root = PathBuf::from("/data/checkouts");
    let repos = vec![PathBuf::from("/w/docs"), PathBuf::from("/w/ui")];
    let local = MockupSettings { location: Some("/w/docs/mockups".to_owned()), import: Some("/designs".to_owned()) };
    let summary = |found: Vec<MockupFolder>| found.into_iter().map(|folder| (folder.label, folder.source, folder.read_only, folder.remote.is_some())).collect::<Vec<_>>();
    assert_eq!(
        summary(folders(&repos, &local, &root)),
        vec![
            ("docs/mockups".to_owned(), SectionSource::Location, false, false),
            ("docs/.mockups".to_owned(), SectionSource::Repo, false, false),
            ("ui/.mockups".to_owned(), SectionSource::Repo, false, false),
            ("designs".to_owned(), SectionSource::Import, true, false),
        ]
    );
    let linked = MockupSettings { location: Some(LINK.to_owned()), import: Some(format!("{LINK}/")) };
    assert_eq!(
        summary(folders(&repos[1..], &linked, &root)),
        vec![("tech-community-docu/mockups".to_owned(), SectionSource::Location, false, true), ("ui/.mockups".to_owned(), SectionSource::Repo, false, false)]
    );
    let same_local = MockupSettings { location: Some("/w/ui/.mockups".to_owned()), import: Some("/w/ui/.mockups".to_owned()) };
    assert_eq!(summary(folders(&repos[1..], &same_local, &root)), vec![("ui/.mockups".to_owned(), SectionSource::Location, false, false)]);
}

#[test]
fn lists_a_folder_newest_first_with_titles_and_undo_counts_without_history() {
    let dir = temp("list");
    fs::write(dir.join("older.html"), page("Older one")).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    fs::write(dir.join("newer.htm"), "<p>untitled</p>").unwrap();
    fs::write(dir.join("notes.txt"), "x").unwrap();
    fs::create_dir_all(dir.join(HISTORY_DIR).join("older")).unwrap();
    fs::write(dir.join(HISTORY_DIR).join("older").join("2026-01-01T00-00-00-000Z-000.html"), "v1").unwrap();
    let listed = list_folder(&dir, true);
    let summary: Vec<(&str, &str, usize)> = listed.iter().map(|mockup| (mockup.name.as_str(), mockup.title.as_str(), mockup.undo_count)).collect();
    assert_eq!(summary, vec![("newer", "newer", 0), ("older", "Older one", 1)]);
    assert_eq!(listed[1].file, dir.join("older.html"));
    assert_eq!(list_folder(&dir, false)[1].undo_count, 0);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn keeps_the_last_three_versions_and_undo_restores_the_newest() {
    let dir = temp("undo");
    assert!(save_mockup(&dir, "tabs", "v1").unwrap());
    assert!(!save_mockup(&dir, "tabs", "v1").unwrap());
    for version in ["v2", "v3", "v4", "v5"] {
        save_mockup(&dir, "tabs", version).unwrap();
    }
    assert_eq!(versions(&dir, "tabs").len(), KEPT_VERSIONS);
    assert_eq!(undo_mockup(&dir, "tabs").unwrap(), 2);
    assert_eq!(fs::read_to_string(dir.join("tabs.html")).unwrap(), "v4");
    undo_mockup(&dir, "tabs").unwrap();
    assert_eq!(undo_mockup(&dir, "tabs").unwrap(), 0);
    assert_eq!(fs::read_to_string(dir.join("tabs.html")).unwrap(), "v2");
    assert!(undo_mockup(&dir, "tabs").is_err());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn excludes_a_repo_mockups_folder_whole_and_a_location_only_its_history() {
    let repo = PathBuf::from("/w/docs");
    assert_eq!(exclude_line(&repo.join(".mockups"), &repo).as_deref(), Some("/.mockups/"));
    assert_eq!(exclude_line(&repo.join("design").join("mockups"), &repo).as_deref(), Some("/design/mockups/.history/"));
    assert_eq!(exclude_line(Path::new("/elsewhere"), &repo), None);
    let dir = temp("exclude");
    let file = dir.join("info").join("exclude");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "*.log").unwrap();
    add_exclude(&file, "/.mockups/").unwrap();
    add_exclude(&file, "/.mockups/").unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), format!("*.log\n{EXCLUDE_NOTE}\n/.mockups/\n"));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn an_import_never_replaces_a_mockup() {
    let dir = temp("free");
    assert_eq!(free_name(&dir, "Tabs"), "tabs");
    fs::write(dir.join("tabs.html"), "").unwrap();
    fs::write(dir.join("tabs-2.html"), "").unwrap();
    assert_eq!(free_name(&dir, "Tabs"), "tabs-3");
    assert_eq!(free_name(&dir, "!!!"), FALLBACK_NAME);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_linked_location_is_the_folder_in_its_checkout() {
    let root = PathBuf::from("/data/checkouts");
    let dir = local_dir(Some(LINK), FolderKind::Location, &root).unwrap();
    assert!(dir.starts_with(&root) && dir.ends_with("mockups"));
    assert_eq!(local_dir(Some(" /w/docs/mockups "), FolderKind::Location, &root), Some(PathBuf::from("/w/docs/mockups")));
    assert_eq!(local_dir(Some(""), FolderKind::Location, &root), None);
}
