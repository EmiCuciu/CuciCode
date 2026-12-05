use super::*;
use serde_json::json;

fn target(repo: &str, dir: &str) -> ReviewTarget {
    ReviewTarget { repo: repo.to_owned(), dir: dir.to_owned(), base: "origin/development".to_owned(), label: "web #1".to_owned(), context: String::new(), pr: None }
}

#[test]
fn allows_a_target_in_a_run_repo_or_the_temporary_folder_only() {
    let scope = vec!["/w/web".to_owned()];
    assert!(allowed_target(&target("/w/web", "/w/web/sub"), &scope, "/tmp"));
    assert!(allowed_target(&target("/w/web", "/tmp/orch/web-1"), &scope, "/tmp"));
    assert!(!allowed_target(&target("/w/web", "/etc"), &scope, "/tmp"));
    assert!(!allowed_target(&target("/w/other", "/w/other"), &scope, "/tmp"));
}

#[test]
fn leaves_out_targets_missing_a_repo_a_folder_or_a_base() {
    let listed = review_targets(Some(&json!([{ "repo": "/r", "dir": "/d", "base": "b", "pr": 12 }, { "repo": "/r", "dir": "", "base": "b" }, "x"])));
    assert_eq!(listed.len(), 1);
    assert_eq!((listed[0].pr.as_deref(), listed[0].label.as_str()), (Some("12"), "12"));
    assert!(review_targets(None).is_empty());
}

#[test]
fn builds_repo_paths_from_component_folders() {
    assert_eq!(folder_prefix("."), "");
    assert_eq!(folder_prefix("backend"), "backend/");
}
