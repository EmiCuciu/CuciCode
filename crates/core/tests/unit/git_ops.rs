use super::*;

#[test]
fn a_story_can_be_rewound_to_its_own_checkpoints_only() {
    let dir = repo("rewind");
    let worktree = PathBuf::from(worktree_add(&dir, "S-009").unwrap().path);
    commit_in(&worktree, "one.txt", "1\n", "S-009: build");
    commit_in(&worktree, "two.txt", "2\n", "S-009: fixing");
    fs::write(worktree.join("scratch.txt"), "uncommitted\n").unwrap();
    git(&worktree, &["add", "scratch.txt"]).unwrap();

    let commits = story_commits(&dir, "S-009").unwrap();
    let subjects: Vec<&str> = commits.iter().map(|commit| commit.subject.as_str()).collect();
    assert_eq!(subjects, vec!["S-009: fixing", "S-009: build", "init"]);
    assert_eq!(commits.iter().map(|commit| commit.is_base).collect::<Vec<_>>(), vec![false, false, true]);

    story_reset(&dir, "S-009", &commits[1].sha).unwrap();
    assert!(worktree.join("one.txt").exists());
    assert!(!worktree.join("two.txt").exists());
    assert!(!worktree.join("scratch.txt").exists(), "staged but uncommitted work is discarded too");
    assert_eq!(story_commits(&dir, "S-009").unwrap().len(), 2);

    story_reset(&dir, "S-009", &commits[2].short).unwrap();
    assert!(!worktree.join("one.txt").exists());

    commit_in(&dir, "main-only.txt", "x\n", "work on main");
    let main_head = git(&dir, &["rev-parse", "HEAD"]).unwrap().trim().to_owned();
    assert!(story_reset(&dir, "S-009", &main_head).is_err(), "a commit outside the story is refused");
    assert!(story_reset(&dir, "S-009", "HEAD~1").is_err());
    assert!(story_reset(&dir, "S-009", "zzzzzzz").is_err());
    worktree_remove(&dir, "S-009", true).unwrap();
    cleanup(&dir);
}

#[test]
fn commit_folder_commits_only_that_folder_and_reports_when_nothing_changed() {
    let dir = repo("commit-folder");
    fs::create_dir_all(dir.join("Stories")).unwrap();
    fs::write(dir.join("Stories/S-1.md"), "story").unwrap();
    fs::write(dir.join("other.txt"), "untouched").unwrap();
    assert!(commit_folder(&dir, "Stories", "archive").unwrap());
    assert!(!commit_folder(&dir, "Stories", "archive").unwrap());
    assert!(git(&dir, &["status", "--porcelain"]).unwrap().contains("other.txt"));
    assert!(git(&dir, &["log", "--oneline", "-1"]).unwrap().contains("archive"));
    cleanup(&dir);
}

fn repo(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cucicode-git-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]).unwrap();
    git(&dir, &["config", "user.email", "test@example.com"]).unwrap();
    git(&dir, &["config", "user.name", "Test"]).unwrap();
    git(&dir, &["config", "commit.gpgsign", "false"]).unwrap();
    git(&dir, &["config", "core.autocrlf", "false"]).unwrap();
    fs::write(dir.join("a.txt"), "one\n").unwrap();
    git(&dir, &["add", "."]).unwrap();
    git(&dir, &["commit", "-q", "-m", "init"]).unwrap();
    dir
}

fn cleanup(dir: &Path) {
    git_optional(dir, &["worktree", "prune"]);
    let _ = fs::remove_dir_all(dir);
}

fn commit_in(worktree: &Path, file: &str, content: &str, message: &str) {
    fs::write(worktree.join(file), content).unwrap();
    git(worktree, &["add", "."]).unwrap();
    git(worktree, &["commit", "-q", "-m", message]).unwrap();
}

#[test]
fn parses_porcelain_worktree_output() {
    let entries = parse_worktree_list("worktree /repo\nHEAD abc\nbranch refs/heads/main\n\nworktree /repo/.claude/worktrees/S-1\nHEAD def\nbranch refs/heads/story/S-1\n");
    assert_eq!(entries, vec![("/repo".into(), "abc".into(), "main".into()), ("/repo/.claude/worktrees/S-1".into(), "def".into(), "story/S-1".into())]);
}

#[test]
fn parses_numstat_including_binary_files() {
    let stats = parse_numstat("3\t1\tsrc/a.rs\n-\t-\tlogo.png\n");
    assert_eq!(stats[0], FileStat { path: "src/a.rs".into(), added: Some(3), removed: Some(1) });
    assert_eq!(stats[1], FileStat { path: "logo.png".into(), added: None, removed: None });
}

#[test]
fn rejects_story_ids_that_are_not_plain_names() {
    for id in ["", "-x", "a/b", "a b", "../x"] {
        assert!(check_story_id(id).is_err(), "{id:?}");
    }
    assert!(check_story_id("S-001").is_ok());
}

#[test]
fn a_story_worktree_can_be_created_diffed_merged_and_removed() {
    let dir = repo("flow");
    let worktree = worktree_add(&dir, "S-001").unwrap();
    assert_eq!(worktree.branch, "story/S-001");
    assert_eq!(worktree.commits_ahead, 0);
    assert!(git(&dir, &["status", "--porcelain"]).unwrap().trim().is_empty(), "worktrees must not show up as untracked files");
    assert_eq!(worktree_add(&dir, "S-001").unwrap().path, worktree.path, "adding twice returns the same worktree");

    let path = PathBuf::from(&worktree.path);
    commit_in(&path, "b.txt", "new\n", "S-001: add b");
    fs::write(path.join("a.txt"), "one\ntwo\n").unwrap();
    let listed = worktree_list(&dir).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!((listed[0].commits_ahead, listed[0].changed_files, listed[0].dirty), (1, 2, true));

    let diff = story_diff(&dir, "S-001").unwrap();
    assert_eq!(diff.base, "main");
    assert_eq!(diff.files.len(), 2);
    assert!(diff.patch.contains("+two") && diff.patch.contains("+new"));

    assert!(merge_story(&dir, "S-001").unwrap_err().to_string().contains("uncommitted"));
    fs::write(path.join("c.txt"), "untracked\n").unwrap();
    assert!(commit_worktree(&dir, "S-001", "S-001: build").unwrap());
    assert!(!commit_worktree(&dir, "S-001", "S-001: build").unwrap(), "nothing left to commit");
    assert!(git(&path, &["status", "--porcelain"]).unwrap().trim().is_empty());
    merge_story(&dir, "S-001").unwrap();
    assert_eq!(fs::read_to_string(dir.join("b.txt")).unwrap(), "new\n");
    assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap().replace("\r\n", "\n"), "one\ntwo\n");

    worktree_remove(&dir, "S-001", true).unwrap();
    assert!(worktree_list(&dir).unwrap().is_empty());
    assert!(git_optional(&dir, &["rev-parse", "--verify", "refs/heads/story/S-001"]).is_none());
    cleanup(&dir);
}

#[test]
fn a_conflicting_merge_is_aborted_and_leaves_the_base_branch_clean() {
    let dir = repo("conflict");
    let worktree = PathBuf::from(worktree_add(&dir, "S-002").unwrap().path);
    commit_in(&worktree, "a.txt", "story\n", "S-002: change a");
    commit_in(&dir, "a.txt", "main\n", "change a on main");
    let error = merge_story(&dir, "S-002").unwrap_err().to_string();
    assert!(error.contains("aborted"), "{error}");
    assert!(git(&dir, &["status", "--porcelain"]).unwrap().trim().is_empty());
    assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap().replace("\r\n", "\n"), "main\n");
    worktree_remove(&dir, "S-002", true).unwrap();
    cleanup(&dir);
}

#[test]
fn a_repository_without_commits_is_refused_with_a_clear_message() {
    let dir = std::env::temp_dir().join(format!("cucicode-git-empty-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]).unwrap();
    assert!(worktree_add(&dir, "S-001").is_err());
    cleanup(&dir);
}

#[test]
fn counts_changed_entries_and_reads_the_branch() {
    let clean = parse_working_tree("# branch.oid abc\n# branch.head main\n# branch.upstream origin/main\n");
    assert_eq!(clean, WorkingTree { branch: Some("main".into()), changed: 0 });
    let dirty = parse_working_tree("# branch.head feature/x\n1 .M N... 100644 100644 100644 a b src/lib.rs\n2 R. N... 100644 100644 100644 a b R100 new.rs\told.rs\n? notes.txt\n");
    assert_eq!(dirty, WorkingTree { branch: Some("feature/x".into()), changed: 3 });
}

#[test]
fn working_tree_reads_a_real_repository() {
    let dir = repo("working-tree");
    commit_in(&dir, "a.txt", "1\n", "first");
    assert_eq!(working_tree(&dir).unwrap(), WorkingTree { branch: Some("main".into()), changed: 0 });
    fs::write(dir.join("b.txt"), "new\n").unwrap();
    fs::write(dir.join("a.txt"), "2\n").unwrap();
    assert_eq!(working_tree(&dir).unwrap().changed, 2);
    cleanup(&dir);
}
