//! Git and `repo.json` for the engine: what a repo says about itself, and the branch and diff operations a run needs.

use std::path::Path;
use std::process::Stdio;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio::process::Command;

use cucicode_core::error::{AppError, AppResult};

use crate::naming::Naming;

const STRAY_SHOWN: usize = 8;
const ONBOARDING_FILE: &str = ".claude/repo.json";
const ONBOARDING_RULES: &str = ".claude/rules/";
const DEFAULT_KIND: &str = "other";
const DEFAULT_STACK: &str = "unknown";
const DEFAULT_COMPONENT_PATH: &str = ".";
const REF_FORBIDDEN: &str = "~^:?*[\\";
const ORIGIN: &str = "origin";
const ORIGIN_HEAD: &str = "refs/remotes/origin/HEAD";
const ORIGIN_PREFIX: &str = "origin/";
/// The longest fetching the base branch may take before the run goes on without it.
pub const SYNC_FETCH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(90);

/// One component of a repo, from its `repo.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComponentInfo {
    pub id: String,
    pub kind: String,
    pub stack: String,
    pub path: String,
}

/// A repo's branch flow, from its `repo.json`.
#[derive(Debug, Clone, PartialEq)]
pub struct BranchFlow {
    pub base: String,
    pub protected: Vec<String>,
    pub hotfix_base: Option<String>,
    pub naming: Option<Naming>,
}

/// What a repo's `.claude/repo.json` says about it.
#[derive(Debug, Clone, PartialEq)]
pub struct RepoInfo {
    pub path: String,
    pub name: String,
    pub components: Vec<ComponentInfo>,
    pub branches: Option<BranchFlow>,
    pub sections: Vec<String>,
}

fn str_of(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned)
}

/// The last part of a path, whichever slash it uses.
pub fn base_name(path: &str) -> String {
    path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(path).to_owned()
}

/// Runs git in a repo; with `allow_fail` a failure reads as empty output.
pub async fn git(cwd: &str, args: &[&str], allow_fail: bool) -> AppResult<String> {
    let mut command = Command::new("git");
    command.args(args).current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command.output().await;
    match output {
        Ok(output) if output.status.success() => Ok(String::from_utf8_lossy(&output.stdout).trim_end().to_owned()),
        _ if allow_fail => Ok(String::new()),
        Ok(output) => Err(AppError::Invalid(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&output.stderr).trim()))),
        Err(error) => Err(AppError::Invalid(format!("git {}: {error}", args.join(" ")))),
    }
}

fn read_json(path: &Path) -> Option<Map<String, Value>> {
    let text = std::fs::read_to_string(path).ok()?;
    match serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) {
        Ok(Value::Object(record)) => Some(record),
        _ => None,
    }
}

fn branch_flow(raw: Option<&Value>) -> Option<BranchFlow> {
    let record = raw?.as_object()?;
    let base = str_of(record.get("base"))?;
    let naming = record.get("naming").and_then(Value::as_object).map(|naming| Naming { ticket: str_of(naming.get("ticket")), no_ticket: str_of(naming.get("no_ticket")) });
    Some(BranchFlow {
        base,
        protected: record.get("protected").and_then(Value::as_array).map(|items| items.iter().filter_map(|item| str_of(Some(item))).collect()).unwrap_or_default(),
        hotfix_base: str_of(record.get("hotfix_base")),
        naming,
    })
}

/// What a repo's `.claude/repo.json` says about it; an unreadable file reads as not onboarded.
pub fn read_repo(path: &str) -> RepoInfo {
    let raw = read_json(&Path::new(path).join(".claude").join("repo.json"));
    let components = raw
        .as_ref()
        .and_then(|raw| raw.get("components"))
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| {
                    let id = str_of(entry.get("id"))?;
                    Some(ComponentInfo {
                        id,
                        kind: str_of(entry.get("kind")).unwrap_or_else(|| DEFAULT_KIND.to_owned()),
                        stack: str_of(entry.get("stack")).unwrap_or_else(|| DEFAULT_STACK.to_owned()),
                        path: str_of(entry.get("path")).unwrap_or_else(|| DEFAULT_COMPONENT_PATH.to_owned()),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    RepoInfo {
        path: path.to_owned(),
        name: base_name(path),
        components,
        branches: branch_flow(raw.as_ref().and_then(|raw| raw.get("branches"))),
        sections: raw.map(|raw| raw.keys().cloned().collect()).unwrap_or_default(),
    }
}

/// Refuses a ref that git could read as an option or that is not a plain name.
pub fn check_ref(name: &str) -> AppResult<&str> {
    let forbidden =
        name.is_empty() || name.starts_with('-') || name.contains("..") || name.chars().any(|character| character.is_whitespace() || character.is_control() || REF_FORBIDDEN.contains(character));
    if forbidden {
        return Err(AppError::Invalid(format!("\"{name}\" is not a branch or ref name CuciCode will pass to git")));
    }
    Ok(name)
}

fn porcelain_files(porcelain: &str) -> Vec<String> {
    porcelain
        .split('\n')
        .filter(|line| !line.is_empty())
        .map(|line| {
            let shown: String = line.chars().skip(3).collect();
            let renamed = shown.rfind(" -> ").map_or(shown.as_str(), |at| &shown[at + 4..]);
            let unquoted = renamed.strip_prefix('"').unwrap_or(renamed);
            unquoted.strip_suffix('"').unwrap_or(unquoted).to_owned()
        })
        .collect()
}

/// Uncommitted files a run didn't make, from `git status --porcelain --untracked-files=all`: everything except
/// onboarding's `.claude/repo.json` and `.claude/rules/`. A new branch would carry them into the run's commit.
pub fn stray_changes(porcelain: &str) -> Vec<String> {
    porcelain_files(porcelain).into_iter().filter(|file| file != ONBOARDING_FILE && !file.starts_with(ONBOARDING_RULES)).collect()
}

async fn has_ref(repo: &str, reference: &str) -> AppResult<bool> {
    Ok(!git(repo, &["rev-parse", "--verify", "--quiet", reference], true).await?.is_empty())
}

/// Switches a repo to the run's branch, creating it from `from` (preferring the remote) the first time.
/// `strict`: fail when `from` exists neither on origin nor locally, instead of branching from where the repo is.
pub async fn ensure_branch(repo: &str, name: &str, from: Option<&str>, strict: bool) -> AppResult<()> {
    check_ref(name)?;
    if let Some(from) = from {
        check_ref(from)?;
    }
    if git(repo, &["branch", "--show-current"], true).await? == name {
        return Ok(());
    }
    if has_ref(repo, &format!("refs/heads/{name}")).await? {
        git(repo, &["switch", name], false).await?;
        return Ok(());
    }
    let mut start: Option<String> = None;
    if let Some(from) = from {
        git(repo, &["fetch", "--quiet", "origin", from], true).await?;
        if has_ref(repo, &format!("refs/remotes/origin/{from}")).await? {
            start = Some(format!("origin/{from}"));
        } else if has_ref(repo, &format!("refs/heads/{from}")).await? {
            start = Some(from.to_owned());
        }
    }
    if let (Some(from), None, true) = (from, &start, strict) {
        return Err(AppError::Invalid(format!("{} has no branch {from} (on origin or here) to start from.", base_name(repo))));
    }
    let stray = stray_changes(&git(repo, &["status", "--porcelain", "--untracked-files=all"], true).await?);
    if !stray.is_empty() {
        let more = if stray.len() > STRAY_SHOWN { format!("\n… ({} more)", stray.len() - STRAY_SHOWN) } else { String::new() };
        return Err(AppError::Invalid(format!(
            "{} has uncommitted changes this run didn't make. Commit, stash or discard them, then retry:\n{}{more}",
            base_name(repo),
            stray.iter().take(STRAY_SHOWN).cloned().collect::<Vec<_>>().join("\n")
        )));
    }
    match start {
        Some(start) => git(repo, &["switch", "--no-track", "-c", name, &start], false).await?,
        None => git(repo, &["switch", "-c", name], false).await?,
    };
    Ok(())
}

async fn git_succeeds(cwd: &str, args: &[&str]) -> bool {
    git(cwd, args, false).await.is_ok()
}

async fn default_branch(repo: &str) -> AppResult<Option<String>> {
    let head = git(repo, &["symbolic-ref", "--quiet", "--short", ORIGIN_HEAD], true).await?;
    Ok(head.strip_prefix(ORIGIN_PREFIX).filter(|name| !name.is_empty()).map(str::to_owned))
}

/// Brings a repo up to date with its base branch before a run: fetches origin, then fast-forwards the local base
/// branch to origin's, in the working tree when the repo is on it and clean, otherwise only the branch. `base` is the
/// run's base; without one, origin's default branch. Nothing here fails a run: what could not be done is the answer.
pub async fn sync_base(repo: &str, base: Option<&str>) -> AppResult<String> {
    if git(repo, &["remote", "get-url", ORIGIN], true).await?.is_empty() {
        return Ok("no origin remote; nothing to update".to_owned());
    }
    match tokio::time::timeout(SYNC_FETCH_TIMEOUT, git(repo, &["fetch", "--quiet", "--prune", ORIGIN], false)).await {
        Ok(Ok(_)) => {}
        Ok(Err(error)) => return Ok(format!("could not fetch origin: {error}")),
        Err(_) => return Ok(format!("fetching origin took longer than {} s; went on without it", SYNC_FETCH_TIMEOUT.as_secs())),
    }
    let base = match base.map(str::trim).filter(|base| !base.is_empty()) {
        Some(base) => Some(base.to_owned()),
        None => default_branch(repo).await?,
    };
    let Some(base) = base else {
        return Ok("fetched origin; no base branch known".to_owned());
    };
    check_ref(&base)?;
    let remote = format!("{ORIGIN_PREFIX}{base}");
    if !has_ref(repo, &format!("refs/remotes/{remote}")).await? {
        return Ok(format!("fetched origin; it has no {base}"));
    }
    if git(repo, &["branch", "--show-current"], true).await? == base {
        if !git(repo, &["status", "--porcelain", "--untracked-files=no"], true).await?.is_empty() {
            return Ok(format!("fetched {remote}; {base} has uncommitted changes, so it was not pulled"));
        }
        return Ok(if git_succeeds(repo, &["merge", "--ff-only", "--quiet", &remote]).await {
            format!("pulled {remote} into {base}")
        } else {
            format!("fetched {remote}; {base} could not be fast-forwarded (it has commits origin does not have, or files are in the way), so it was not pulled")
        });
    }
    if !has_ref(repo, &format!("refs/heads/{base}")).await? {
        return Ok(format!("fetched {remote}"));
    }
    let refspec = format!("{base}:{base}");
    Ok(if git_succeeds(repo, &["fetch", "--quiet", ORIGIN, &refspec]).await {
        format!("updated {base} from {remote}")
    } else {
        format!("fetched {remote}; local {base} has commits origin does not have, or is checked out elsewhere, so it was left as it is")
    })
}

async fn remote_base(repo: &str, base: &str) -> AppResult<String> {
    check_ref(base)?;
    Ok(if has_ref(repo, &format!("refs/remotes/origin/{base}")).await? { format!("origin/{base}") } else { base.to_owned() })
}

/// One file's change against the base, with git's usual context; empty when git can't say.
pub async fn file_diff(repo: &str, base: &str, file: &str) -> AppResult<String> {
    let range = format!("{}...HEAD", check_ref(base)?);
    git(repo, &["diff", "--no-color", "--no-ext-diff", &range, "--", file], true).await
}

/// Files changed against the base branch, committed or not, relative to the repo.
pub async fn changed_files(repo: &str, base: Option<&str>) -> AppResult<Vec<String>> {
    let committed = match base {
        Some(base) => {
            let range = format!("{}...HEAD", remote_base(repo, base).await?);
            git(repo, &["diff", "--name-only", &range], true).await?
        }
        None => String::new(),
    };
    let status = git(repo, &["status", "--porcelain", "--untracked-files=all"], true).await?;
    let mut files: Vec<String> = Vec::new();
    for file in committed.split('\n').filter(|line| !line.is_empty()).map(str::to_owned).chain(porcelain_files(&status)) {
        if !files.contains(&file) {
            files.push(file);
        }
    }
    Ok(files)
}
