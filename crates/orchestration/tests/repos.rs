#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::process::Command;

use cucicode_orchestration::repos::{changed_files, check_ref, ensure_branch, file_diff, read_repo};

struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("cucicode-git-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    fn dir(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let mut stack = vec![self.root.clone()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if let Ok(meta) = path.metadata() {
                    let mut permissions = meta.permissions();
                    permissions.set_readonly(false);
                    let _ = std::fs::set_permissions(&path, permissions);
                }
            }
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn git(cwd: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main"])
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn commit(repo: &Path, file: &str, text: &str) {
    if let Some(parent) = repo.join(file).parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(repo.join(file), text).unwrap();
    git(repo, &["add", "-A"]);
    git(repo, &["commit", "-q", "-m", file]);
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

struct Pair {
    sandbox: Sandbox,
    work: PathBuf,
}

fn with_origin() -> Pair {
    let sandbox = Sandbox::new();
    let origin = sandbox.dir("origin.git");
    std::fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "-q", "--bare"]);
    let seed = sandbox.dir("seed");
    std::fs::create_dir_all(&seed).unwrap();
    git(&seed, &["init", "-q"]);
    commit(&seed, "a.txt", "one\n");
    git(&seed, &["remote", "add", "origin", &text(&origin)]);
    git(&seed, &["push", "-q", "origin", "main"]);
    git(&seed, &["switch", "-q", "-c", "development"]);
    commit(&seed, "dev.txt", "dev\n");
    git(&seed, &["push", "-q", "origin", "development"]);
    let work = sandbox.dir("work");
    git(&sandbox.root, &["clone", "-q", &text(&origin), &text(&work)]);
    Pair { sandbox, work }
}

fn current(repo: &Path) -> String {
    git(repo, &["branch", "--show-current"])
}

#[tokio::test]
async fn creates_the_run_branch_from_origin_even_when_the_base_is_not_a_local_branch() {
    let pair = with_origin();
    assert_eq!(current(&pair.work), "main");
    ensure_branch(&text(&pair.work), "feature/NEX-1-x", Some("development"), true).await.unwrap();
    assert_eq!(current(&pair.work), "feature/NEX-1-x");
    assert_eq!(git(&pair.work, &["rev-parse", "HEAD"]), git(&pair.work, &["rev-parse", "origin/development"]));
    drop(pair.sandbox);
}

#[tokio::test]
async fn creates_the_run_branch_from_a_local_base_when_origin_has_none() {
    let sandbox = Sandbox::new();
    let repo = sandbox.dir("solo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    commit(&repo, "a.txt", "one\n");
    git(&repo, &["switch", "-q", "-c", "development"]);
    commit(&repo, "dev.txt", "dev\n");
    git(&repo, &["switch", "-q", "main"]);
    ensure_branch(&text(&repo), "chore/x", Some("development"), true).await.unwrap();
    assert_eq!(current(&repo), "chore/x");
    assert_eq!(git(&repo, &["rev-parse", "HEAD"]), git(&repo, &["rev-parse", "development"]));
}

#[tokio::test]
async fn refuses_a_missing_base_when_strict_and_branches_from_here_otherwise() {
    let sandbox = Sandbox::new();
    let repo = sandbox.dir("solo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    commit(&repo, "a.txt", "one\n");
    let error = ensure_branch(&text(&repo), "chore/x", Some("ghost"), true).await.unwrap_err().to_string();
    assert!(error.contains("has no branch ghost"), "{error}");
    assert_eq!(current(&repo), "main");
    ensure_branch(&text(&repo), "chore/x", Some("ghost"), false).await.unwrap();
    assert_eq!(current(&repo), "chore/x");
}

#[tokio::test]
async fn goes_back_to_an_existing_run_branch_and_does_nothing_when_already_on_it() {
    let sandbox = Sandbox::new();
    let repo = sandbox.dir("solo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    commit(&repo, "a.txt", "one\n");
    ensure_branch(&text(&repo), "chore/x", None, false).await.unwrap();
    ensure_branch(&text(&repo), "chore/x", None, false).await.unwrap();
    git(&repo, &["switch", "-q", "main"]);
    std::fs::write(repo.join("scratch.txt"), "not mine").unwrap();
    ensure_branch(&text(&repo), "chore/x", None, false).await.unwrap();
    assert_eq!(current(&repo), "chore/x");
}

#[tokio::test]
async fn refuses_to_branch_over_uncommitted_work_that_is_not_onboardings() {
    let sandbox = Sandbox::new();
    let repo = sandbox.dir("solo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    commit(&repo, "a.txt", "one\n");
    std::fs::create_dir_all(repo.join(".claude").join("rules")).unwrap();
    std::fs::write(repo.join(".claude").join("repo.json"), "{}").unwrap();
    std::fs::write(repo.join(".claude").join("rules").join("r.md"), "rule").unwrap();
    ensure_branch(&text(&repo), "chore/onboarded", None, false).await.unwrap();
    assert_eq!(current(&repo), "chore/onboarded");
    git(&repo, &["switch", "-q", "main"]);
    std::fs::write(repo.join("a.txt"), "changed\n").unwrap();
    std::fs::write(repo.join("new.txt"), "new\n").unwrap();
    let error = ensure_branch(&text(&repo), "chore/y", None, false).await.unwrap_err().to_string();
    assert!(error.contains("uncommitted changes this run didn't make"), "{error}");
    assert!(error.contains("a.txt") && error.contains("new.txt"), "{error}");
    assert_eq!(current(&repo), "main");
}

#[tokio::test]
async fn lists_committed_staged_and_untracked_files_against_the_base_once_each() {
    let pair = with_origin();
    let repo = text(&pair.work);
    ensure_branch(&repo, "feature/x", Some("development"), true).await.unwrap();
    commit(&pair.work, "src/committed.ts", "c\n");
    std::fs::write(pair.work.join("a.txt"), "edited\n").unwrap();
    std::fs::write(pair.work.join("src").join("untracked.ts"), "u\n").unwrap();
    std::fs::write(pair.work.join("src").join("committed.ts"), "c edited\n").unwrap();
    let mut files = changed_files(&repo, Some("development")).await.unwrap();
    files.sort();
    assert_eq!(files, ["a.txt", "src/committed.ts", "src/untracked.ts"]);
    let mut only_working = changed_files(&repo, None).await.unwrap();
    only_working.sort();
    assert_eq!(only_working, ["a.txt", "src/committed.ts", "src/untracked.ts"]);
}

#[tokio::test]
async fn shows_one_files_change_against_the_base_and_nothing_for_an_unknown_one() {
    let pair = with_origin();
    let repo = text(&pair.work);
    ensure_branch(&repo, "feature/x", Some("development"), true).await.unwrap();
    commit(&pair.work, "a.txt", "one\ntwo\n");
    let diff = file_diff(&repo, "origin/development", "a.txt").await.unwrap();
    assert!(diff.contains("@@"), "{diff}");
    assert!(diff.contains("+two"), "{diff}");
    assert!(file_diff(&repo, "origin/development", "ghost.txt").await.unwrap().is_empty());
    assert!(file_diff(&repo, "--output=x", "a.txt").await.is_err());
}

#[test]
fn passes_only_plain_names_to_git() {
    assert!(check_ref("feature/NEX-1-x").is_ok());
    for bad in ["", "-x", "a..b", "a b", "a~1", "a^", "a:b", "a?", "a*", "a[", "a\\b"] {
        assert!(check_ref(bad).is_err(), "{bad}");
    }
}

#[test]
fn reads_what_a_repo_says_about_itself() {
    let sandbox = Sandbox::new();
    let repo = sandbox.dir("shop");
    std::fs::create_dir_all(repo.join(".claude")).unwrap();
    std::fs::write(
        repo.join(".claude").join("repo.json"),
        r#"{"components":[{"id":"shop-api","kind":"backend","stack":"java-maven","path":"backend"},{"id":"shop-web"},{"kind":"x"}],"branches":{"base":"development","protected":["main"],"hotfix_base":"main","naming":{"ticket":"feature/{key}-{slug}"}}}"#,
    )
    .unwrap();
    let info = read_repo(&text(&repo));
    assert_eq!(info.name, "shop");
    assert_eq!(info.components.len(), 2);
    assert_eq!((info.components[1].kind.as_str(), info.components[1].stack.as_str(), info.components[1].path.as_str()), ("other", "unknown", "."));
    let branches = info.branches.unwrap();
    assert_eq!((branches.base.as_str(), branches.hotfix_base.as_deref(), branches.protected.as_slice()), ("development", Some("main"), ["main".to_owned()].as_slice()));
    assert!(info.sections.contains(&"branches".to_owned()));
    let bare = read_repo(&text(&sandbox.dir("nothing")));
    assert!(bare.components.is_empty() && bare.branches.is_none() && bare.sections.is_empty());
}
