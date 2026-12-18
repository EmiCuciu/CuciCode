use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Serialize;

use crate::error::{AppError, AppResult};

const WORKTREES_DIR: &str = ".claude/worktrees";
const BRANCH_PREFIX: &str = "story/";
const MAX_PATCH_BYTES: usize = 400 * 1024;
const LOCAL_EXCLUDES: &[&str] = &[".claude/worktrees/", ".claude/cucicode/*.local.json"];

fn invalid(message: impl Into<String>) -> AppError {
    AppError::Invalid(message.into())
}

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(dir).args(args).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Runs git and returns stdout, or the error text git printed.
pub fn git(dir: &Path, args: &[&str]) -> AppResult<String> {
    git_with_env(dir, args, &[])
}

/// Like [`git`], with extra environment variables for this one call.
pub fn git_with_env(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> AppResult<String> {
    let output = command(dir, args).envs(env.iter().copied()).output().map_err(|error| invalid(format!("cannot run git: {error}")))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    Err(invalid(format!("git {} failed: {}", args.first().copied().unwrap_or_default(), stderr.trim())))
}

/// Like [`git`], but a failing command is `None` instead of an error.
pub fn git_optional(dir: &Path, args: &[&str]) -> Option<String> {
    git(dir, args).ok()
}

/// The branch a working tree is on and how many entries `git status` lists as changed or untracked.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WorkingTree {
    pub branch: Option<String>,
    pub changed: usize,
}

/// Reads `git status --porcelain=v2 --branch` output.
pub fn parse_working_tree(porcelain: &str) -> WorkingTree {
    let mut tree = WorkingTree::default();
    for line in porcelain.lines() {
        if let Some(head) = line.strip_prefix("# branch.head ") {
            tree.branch = Some(head.trim().to_owned());
        } else if !line.starts_with('#') && !line.trim().is_empty() {
            tree.changed += 1;
        }
    }
    tree
}

/// The current branch and the number of uncommitted entries of a repository.
pub fn working_tree(dir: &Path) -> AppResult<WorkingTree> {
    git(dir, &["status", "--porcelain=v2", "--branch"]).map(|output| parse_working_tree(&output))
}

pub fn check_story_id(id: &str) -> AppResult<()> {
    let valid = !id.is_empty() && !id.starts_with('-') && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    valid.then_some(()).ok_or_else(|| invalid(format!("\"{id}\" is not a valid story id")))
}

pub fn worktree_path(project: &Path, id: &str) -> PathBuf {
    project.join(".claude").join("worktrees").join(id)
}

pub fn branch_name(id: &str) -> String {
    format!("{BRANCH_PREFIX}{id}")
}

/// The branch stories are cut from and merged into: the one checked out in the main working tree.
pub fn base_branch(project: &Path) -> AppResult<String> {
    let branch = git(project, &["rev-parse", "--abbrev-ref", "HEAD"])?.trim().to_owned();
    if branch.is_empty() || branch == "HEAD" {
        return Err(invalid("the project is not on a branch (detached HEAD); check out a branch first"));
    }
    Ok(branch)
}

/// Keeps worktrees and CuciCode's local state out of `git status` without touching the committed `.gitignore`.
fn ensure_local_excludes(project: &Path) -> AppResult<()> {
    let git_dir = git(project, &["rev-parse", "--git-common-dir"])?;
    let git_dir = project.join(git_dir.trim());
    let exclude = git_dir.join("info").join("exclude");
    let existing = fs::read_to_string(&exclude).unwrap_or_default();
    let missing: Vec<&str> = LOCAL_EXCLUDES.iter().copied().filter(|entry| !existing.lines().any(|line| line.trim() == *entry)).collect();
    if missing.is_empty() {
        return Ok(());
    }
    if let Some(parent) = exclude.parent() {
        fs::create_dir_all(parent)?;
    }
    let separator = if existing.is_empty() || existing.ends_with('\n') { "" } else { "\n" };
    fs::write(&exclude, format!("{existing}{separator}{}\n", missing.join("\n")))?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Worktree {
    pub story_id: String,
    pub path: String,
    pub branch: String,
    pub head: String,
    pub dirty: bool,
    pub commits_ahead: u32,
    pub changed_files: u32,
}

/// Parses `git worktree list --porcelain` into `(path, head, branch)` entries.
pub fn parse_worktree_list(porcelain: &str) -> Vec<(String, String, String)> {
    let mut entries = Vec::new();
    let (mut path, mut head, mut branch) = (String::new(), String::new(), String::new());
    for line in porcelain.lines().chain(std::iter::once("")) {
        if let Some(value) = line.strip_prefix("worktree ") {
            path = value.to_owned();
        } else if let Some(value) = line.strip_prefix("HEAD ") {
            head = value.to_owned();
        } else if let Some(value) = line.strip_prefix("branch ") {
            branch = value.trim_start_matches("refs/heads/").to_owned();
        } else if line.is_empty() && !path.is_empty() {
            entries.push((std::mem::take(&mut path), std::mem::take(&mut head), std::mem::take(&mut branch)));
        }
    }
    entries
}

fn describe(project: &Path, base: &str, path: &str, head: &str, branch: &str) -> Option<Worktree> {
    let story_id = branch.strip_prefix(BRANCH_PREFIX)?.to_owned();
    let normalized = path.replace('\\', "/");
    if !normalized.contains(WORKTREES_DIR) {
        return None;
    }
    let dir = Path::new(path);
    let dirty = git_optional(dir, &["status", "--porcelain"]).is_some_and(|output| !output.trim().is_empty());
    let range = format!("{base}..{branch}");
    let commits_ahead = git_optional(project, &["rev-list", "--count", &range]).and_then(|count| count.trim().parse().ok()).unwrap_or(0);
    let changed_files = diff_stat(dir, base).map(|stat| stat.len() as u32).unwrap_or(0);
    Some(Worktree { story_id, path: path.to_owned(), branch: branch.to_owned(), head: head.chars().take(10).collect(), dirty, commits_ahead, changed_files })
}

pub fn worktree_list(project: &Path) -> AppResult<Vec<Worktree>> {
    let Some(porcelain) = git_optional(project, &["worktree", "list", "--porcelain"]) else {
        return Ok(Vec::new());
    };
    let base = base_branch(project)?;
    Ok(parse_worktree_list(&porcelain).iter().filter_map(|(path, head, branch)| describe(project, &base, path, head, branch)).collect())
}

/// Creates the worktree for a story on branch `story/<id>`, or returns the existing one.
pub fn worktree_add(project: &Path, id: &str) -> AppResult<Worktree> {
    check_story_id(id)?;
    let base = base_branch(project)?;
    if git_optional(project, &["rev-parse", "--verify", "HEAD"]).is_none() {
        return Err(invalid("the repository has no commits yet; make a first commit before building stories"));
    }
    ensure_local_excludes(project)?;
    let path = worktree_path(project, id);
    let branch = branch_name(id);
    if !path.exists() {
        let path_text = path.to_string_lossy();
        let branch_exists = git_optional(project, &["rev-parse", "--verify", &format!("refs/heads/{branch}")]).is_some();
        if branch_exists {
            git(project, &["worktree", "add", &path_text, &branch])?;
        } else {
            git(project, &["worktree", "add", "-b", &branch, &path_text, &base])?;
        }
    }
    worktree_list(project)?.into_iter().find(|worktree| worktree.story_id == id).ok_or_else(|| invalid(format!("the worktree for {id} was not created")))
}

pub fn worktree_remove(project: &Path, id: &str, delete_branch: bool) -> AppResult<()> {
    check_story_id(id)?;
    let path = worktree_path(project, id);
    if path.exists() {
        git(project, &["worktree", "remove", "--force", &path.to_string_lossy()])?;
    }
    git_optional(project, &["worktree", "prune"]);
    if delete_branch {
        git_optional(project, &["branch", "-D", &branch_name(id)]);
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FileStat {
    pub path: String,
    pub added: Option<u32>,
    pub removed: Option<u32>,
}

pub fn parse_numstat(output: &str) -> Vec<FileStat> {
    output
        .lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            let added = parts.next()?;
            let removed = parts.next()?;
            let path = parts.next()?;
            Some(FileStat { path: path.to_owned(), added: added.parse().ok(), removed: removed.parse().ok() })
        })
        .collect()
}

fn merge_base(worktree: &Path, base: &str) -> AppResult<String> {
    Ok(git(worktree, &["merge-base", base, "HEAD"])?.trim().to_owned())
}

/// Files changed in a worktree since it branched off, including uncommitted edits.
fn diff_stat(worktree: &Path, base: &str) -> AppResult<Vec<FileStat>> {
    let from = merge_base(worktree, base)?;
    Ok(parse_numstat(&git(worktree, &["diff", "--numstat", &from])?))
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StoryDiff {
    pub base: String,
    pub files: Vec<FileStat>,
    pub patch: String,
    pub truncated: bool,
}

pub fn story_diff(project: &Path, id: &str) -> AppResult<StoryDiff> {
    check_story_id(id)?;
    let worktree = worktree_path(project, id);
    if !worktree.is_dir() {
        return Err(invalid(format!("there is no worktree for {id}")));
    }
    let base = base_branch(project)?;
    let from = merge_base(&worktree, &base)?;
    let mut patch = git(&worktree, &["diff", &from])?;
    let truncated = patch.len() > MAX_PATCH_BYTES;
    if truncated {
        let mut end = MAX_PATCH_BYTES;
        while !patch.is_char_boundary(end) {
            end -= 1;
        }
        patch.truncate(end);
    }
    Ok(StoryDiff { files: parse_numstat(&git(&worktree, &["diff", "--numstat", &from])?), base, patch, truncated })
}

/// Merges a story branch into the base branch. A conflicting merge is aborted, leaving the base branch as it was.
pub fn merge_story(project: &Path, id: &str) -> AppResult<String> {
    check_story_id(id)?;
    let branch = branch_name(id);
    let worktree = worktree_path(project, id);
    if worktree.is_dir() && git(&worktree, &["status", "--porcelain"])?.lines().any(|line| !line.starts_with("??")) {
        return Err(invalid(format!("story {id} has uncommitted changes in its worktree; they would not be part of the merge")));
    }
    if git(project, &["status", "--porcelain"])?.lines().any(|line| !line.starts_with("??")) {
        return Err(invalid("the main working tree has uncommitted changes; commit or stash them before merging a story"));
    }
    let message = format!("Merge story {id}");
    match git(project, &["merge", "--no-ff", "-m", &message, &branch]) {
        Ok(_) => Ok(git(project, &["rev-parse", "--short", "HEAD"])?.trim().to_owned()),
        Err(error) => {
            git_optional(project, &["merge", "--abort"]);
            Err(invalid(format!("{error}. The merge was aborted and nothing changed; resolve the conflict in the story's worktree and try again.")))
        }
    }
}

/// Commits everything under one folder of the main working tree, if anything there changed.
pub fn commit_folder(project: &Path, folder: &str, message: &str) -> AppResult<bool> {
    git(project, &["add", "-A", "--", folder])?;
    if git(project, &["diff", "--cached", "--name-only", "--", folder])?.trim().is_empty() {
        return Ok(false);
    }
    git(project, &["commit", "-q", "-m", message, "--", folder])?;
    Ok(true)
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StoryCommit {
    pub sha: String,
    pub short: String,
    pub date: String,
    pub subject: String,
    /// True for the commit the story branched from, which is "before any work".
    pub is_base: bool,
}

pub fn parse_commit_log(output: &str) -> Vec<StoryCommit> {
    output
        .lines()
        .filter_map(|line| {
            let mut parts = line.splitn(4, '\t');
            Some(StoryCommit { sha: parts.next()?.to_owned(), short: parts.next()?.to_owned(), date: parts.next()?.to_owned(), subject: parts.next().unwrap_or_default().to_owned(), is_base: false })
        })
        .filter(|commit| !commit.sha.is_empty())
        .collect()
}

const LOG_FORMAT: &str = "--format=%H%x09%h%x09%cI%x09%s";

/// The story's checkpoints, newest first, ending with the commit it branched from.
pub fn story_commits(project: &Path, id: &str) -> AppResult<Vec<StoryCommit>> {
    check_story_id(id)?;
    let worktree = worktree_path(project, id);
    if !worktree.is_dir() {
        return Err(invalid(format!("there is no worktree for {id}")));
    }
    let from = merge_base(&worktree, &base_branch(project)?)?;
    let mut commits = parse_commit_log(&git(&worktree, &["log", LOG_FORMAT, &format!("{from}..HEAD")])?);
    let mut base = parse_commit_log(&git(&worktree, &["log", "-1", LOG_FORMAT, &from])?);
    for commit in &mut base {
        commit.is_base = true;
    }
    commits.extend(base);
    Ok(commits)
}

/// Moves a story back to one of its own checkpoints, discarding later commits and uncommitted edits.
pub fn story_reset(project: &Path, id: &str, sha: &str) -> AppResult<()> {
    check_story_id(id)?;
    if sha.len() < 7 || sha.len() > 40 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(invalid("that is not a commit id"));
    }
    let worktree = worktree_path(project, id);
    if !worktree.is_dir() {
        return Err(invalid(format!("there is no worktree for {id}")));
    }
    let from = merge_base(&worktree, &base_branch(project)?)?;
    let within = git(&worktree, &["merge-base", "--is-ancestor", sha, "HEAD"]).is_ok() && git(&worktree, &["merge-base", "--is-ancestor", &from, sha]).is_ok();
    if !within {
        return Err(invalid(format!("{sha} is not one of the checkpoints of story {id}")));
    }
    git(&worktree, &["reset", "--hard", sha])?;
    Ok(())
}

/// Commits everything a worker left in its worktree. Returns false when there was nothing to commit.
pub fn commit_worktree(project: &Path, id: &str, message: &str) -> AppResult<bool> {
    check_story_id(id)?;
    let worktree = worktree_path(project, id);
    if !worktree.is_dir() {
        return Err(invalid(format!("there is no worktree for {id}")));
    }
    git(&worktree, &["add", "-A"])?;
    if git(&worktree, &["diff", "--cached", "--name-only"])?.trim().is_empty() {
        return Ok(false);
    }
    git(&worktree, &["commit", "-q", "-m", message])?;
    Ok(true)
}

pub fn push(project: &Path) -> AppResult<String> {
    let branch = base_branch(project)?;
    git(project, &["push", "origin", &branch])?;
    Ok(branch)
}

#[cfg(test)]
#[path = "../tests/unit/git_ops.rs"]
mod tests;
