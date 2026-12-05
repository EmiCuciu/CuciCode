use super::*;

#[test]
fn parses_branch_and_clean_state() {
    let status = parse_status("# branch.oid abc\n# branch.head main\n# branch.upstream origin/main\n");
    assert_eq!(status, GitStatus { branch: Some("main".into()), dirty: false });
}

#[test]
fn any_changed_or_untracked_entry_means_dirty() {
    assert!(parse_status("# branch.head feature/x\n1 .M N... 100644 100644 100644 a b src/lib.rs\n").dirty);
    assert!(parse_status("# branch.head main\n? notes.txt\n").dirty);
}

#[test]
fn extracts_the_host_from_common_remote_url_forms() {
    assert_eq!(remote_host("https://github.com/me/repo.git\n").as_deref(), Some("github.com"));
    assert_eq!(remote_host("git@bitbucket.org:team/repo.git").as_deref(), Some("bitbucket.org"));
    assert_eq!(remote_host("ssh://git@gitlab.example.com:2222/a/b.git").as_deref(), Some("gitlab.example.com"));
    assert_eq!(remote_host("https://user:token@github.com/me/repo").as_deref(), Some("github.com"));
    assert_eq!(remote_host("../local/repo"), None);
    assert_eq!(remote_host(r"C:\repos\origin.git"), None);
}

#[test]
fn reordering_follows_the_ids_and_keeps_unlisted_projects_last() {
    let paths = vec![PathBuf::from("/work/a"), PathBuf::from("/work/b"), PathBuf::from("/work/c")];
    let ids = vec![encode_project_path(Path::new("/work/c")), encode_project_path(Path::new("/work/a"))];
    let ordered = reordered(paths, &ids);
    assert_eq!(ordered, vec![PathBuf::from("/work/c"), PathBuf::from("/work/a"), PathBuf::from("/work/b")]);
}

#[test]
fn reordering_ignores_unknown_ids() {
    let ordered = reordered(vec![PathBuf::from("/work/a")], &["nope".to_owned()]);
    assert_eq!(ordered, vec![PathBuf::from("/work/a")]);
}
