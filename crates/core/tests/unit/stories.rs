use super::*;

const STORY: &str = "---\nid: S-001\nfeature: auth\ntitle: Add login form\nstatus: todo\nacceptance_criteria:\n  - shows an error on a wrong password\n  - redirects after login\nowned_files:\n  - src/login/**\ndepends_on: []\nworker: null\nbranch: null\nreview: null\n---\n\n## Story\n\nAs a user, I want to log in.\n";

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cucicode-stories-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("Stories")).unwrap();
    dir
}

#[test]
fn parses_frontmatter_lists_and_nulls() {
    let story = parse_story(Path::new("Stories/S-001-login.md"), STORY, false);
    assert_eq!((story.id.as_str(), story.feature.as_str(), story.status.as_str()), ("S-001", "auth", "todo"));
    assert_eq!(story.acceptance_criteria.len(), 2);
    assert_eq!(story.owned_files, vec!["src/login/**"]);
    assert!(story.depends_on.is_empty());
    assert_eq!((story.worker, story.review), (None, None));
    assert!(story.body.contains("As a user"));
}

#[test]
fn a_file_without_frontmatter_still_becomes_a_story_named_after_the_file() {
    let story = parse_story(Path::new("Stories/S-014-fix-header.md"), "Just text", false);
    assert_eq!((story.id.as_str(), story.status.as_str(), story.title.as_str()), ("S-014", "todo", "S-014"));
    assert_eq!(parse_story(Path::new("Stories/notes.md"), "x", false).id, "notes");
}

#[test]
fn update_changes_one_line_and_keeps_the_rest_byte_for_byte() {
    let updated = update_frontmatter(STORY, "status", Some("in_progress"));
    assert_eq!(updated, STORY.replace("status: todo", "status: in_progress"));
    assert_eq!(update_frontmatter(&updated, "review", None), updated, "null stays null");
    let windows = STORY.replace('\n', "\r\n");
    assert_eq!(update_frontmatter(&windows, "worker", Some("w1")), windows.replace("worker: null", "worker: w1"));
}

#[test]
fn update_adds_a_missing_key_or_missing_frontmatter() {
    assert_eq!(update_frontmatter("---\nid: S-1\n---\nBody\n", "status", Some("done")), "---\nid: S-1\nstatus: done\n---\nBody\n");
    assert_eq!(update_frontmatter("Body\n", "status", Some("done")), "---\nstatus: done\n---\nBody\n");
    assert_eq!(update_frontmatter("---\nid: S-1\n---\nstatus: in body\n", "status", Some("x")), "---\nid: S-1\nstatus: x\n---\nstatus: in body\n");
}

#[test]
fn folder_target_lists_updates_and_archives() {
    let dir = project("target");
    fs::write(dir.join("Stories/S-001-login.md"), STORY).unwrap();
    fs::write(dir.join("Stories/S-002-logout.md"), STORY.replace("S-001", "S-002")).unwrap();
    let target = FolderTarget::new(&dir, None).unwrap();
    assert_eq!(target.list().unwrap().iter().map(|story| story.id.as_str()).collect::<Vec<_>>(), vec!["S-001", "S-002"]);

    target.set_field("S-001", "status", Some("review")).unwrap();
    assert!(target.set_field("S-001", "title", Some("x")).is_err());
    assert!(target.set_field("S-001", "status", Some("a: b")).is_err());
    assert!(target.set_field("S-404", "status", Some("x")).is_err());

    let archived = target.archive("S-001").unwrap();
    assert!(archived.ends_with("Stories/archive/S-001-login.md") || archived.ends_with(r"Stories\archive\S-001-login.md"));
    let stories = target.list().unwrap();
    let done = stories.iter().find(|story| story.id == "S-001").unwrap();
    assert!(done.archived);
    assert_eq!(done.status, "done");
    assert!(!stories.iter().find(|story| story.id == "S-002").unwrap().archived);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn shows_the_status_a_worker_set_in_its_worktree() {
    let dir = project("worktree");
    fs::write(dir.join("Stories/S-001-login.md"), STORY).unwrap();
    let copy = worktree_path(&dir, "S-001").join("Stories");
    fs::create_dir_all(&copy).unwrap();
    fs::write(copy.join("S-001-login.md"), STORY.replace("status: todo", "status: review")).unwrap();
    let stories = FolderTarget::new(&dir, None).unwrap().list().unwrap();
    assert_eq!(stories[0].status, "todo");
    assert_eq!(stories[0].worktree_status.as_deref(), Some("review"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_stories_folder_must_stay_inside_the_project() {
    let dir = project("folder");
    assert!(FolderTarget::new(&dir, Some("../elsewhere")).is_err());
    assert!(FolderTarget::new(&dir, Some("/abs")).is_err());
    assert!(FolderTarget::new(&dir, Some("docs/stories")).is_ok());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn create_numbers_the_next_story_and_writes_a_file_that_parses_back() {
    let dir = project("create");
    fs::write(dir.join("Stories/S-001-login.md"), STORY).unwrap();
    let target = FolderTarget::new(&dir, None).unwrap();
    let draft = NewStory {
        title: "Add \"logout\" button".into(),
        feature: "auth".into(),
        acceptance_criteria: vec!["ends the session".into()],
        owned_files: vec!["src/logout/**".into()],
        body: "Details.".into(),
    };
    let created = target.create(&draft).unwrap();
    assert_eq!(created.id, "S-002");
    assert_eq!(created.title, "Add \"logout\" button");
    assert_eq!(created.status, "todo");
    assert_eq!(created.acceptance_criteria, vec!["ends the session".to_owned()]);
    assert_eq!(created.owned_files, vec!["src/logout/**".to_owned()]);
    assert!(created.path.ends_with("S-002-add-logout-button.md"));
    assert_eq!(target.list().unwrap().len(), 2);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn create_refuses_an_empty_title_and_creates_the_folder_when_missing() {
    let dir = project("create-empty");
    fs::remove_dir_all(dir.join("Stories")).unwrap();
    let target = FolderTarget::new(&dir, None).unwrap();
    assert!(target.create(&NewStory { title: "  ".into(), ..NewStory::default() }).is_err());
    let created = target.create(&NewStory { title: "First".into(), ..NewStory::default() }).unwrap();
    assert_eq!(created.id, "S-001");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn update_replaces_the_editable_fields_and_keeps_the_rest() {
    let dir = project("update");
    fs::write(dir.join("Stories/S-001-login.md"), STORY).unwrap();
    let target = FolderTarget::new(&dir, None).unwrap();
    let edit = NewStory { title: "Sign in".into(), feature: "auth".into(), acceptance_criteria: vec!["one".into(), "two".into()], owned_files: Vec::new(), body: "New body.".into() };
    let updated = target.update("S-001", &edit).unwrap();
    assert_eq!(updated.title, "Sign in");
    assert_eq!(updated.acceptance_criteria.len(), 2);
    assert!(updated.owned_files.is_empty());
    assert_eq!(updated.status, "todo");
    assert!(updated.body.contains("New body."));
    assert!(target.update("S-404", &edit).is_err());
    fs::remove_dir_all(dir).unwrap();
}
