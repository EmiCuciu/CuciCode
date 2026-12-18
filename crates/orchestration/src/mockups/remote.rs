//! A mockups location or import location given as a Bitbucket folder link. CuciCode keeps its own checkout of it in
//! its data folder, cloned with the user's git login. The import location's checkout is reset to the remote on every
//! update (read-only); the mockups location's only fast-forwards, never over an unpublished change, and Publish
//! commits that folder (never `.history/`) and pushes it to the link's branch. One git operation at a time per checkout.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use sha2::{Digest, Sha256};

use cucicode_core::error::{AppError, AppResult};
use cucicode_core::git_ops::git_with_env;
use cucicode_core::paths::{claude_config_dir, CUCICODE_DIR};

use super::exclude_line;

const CHECKOUTS_DIR: &str = "mockup-repos";
const CHECKOUT_ID_HEX_CHARS: usize = 12;
const HTTPS_PREFIX: &str = "https://";
const LINK_PREFIXES: [&str; 4] = ["https://", "http://", "git@", "ssh://"];
const BROWSE_MARKERS: [&str; 3] = ["src", "tree", "-/tree"];
const GIT_SUFFIX: &str = ".git";
const SSH_HOSTS: [(&str, &str); 1] = [("bitbucket.org", "ssh.bitbucket.org")];
const DEFAULT_REF: &str = "HEAD";
const DETACHED: &str = "HEAD";
const ORIGIN: &str = "origin";
const QUIET_GIT: [(&str, &str); 2] = [("GIT_TERMINAL_PROMPT", "0"), ("GIT_SSH_COMMAND", "ssh -o BatchMode=yes")];
const PORCELAIN_PREFIX_CHARS: usize = 3;
const RENAME_ARROW: &str = " -> ";

/// Which mockups folder a link stands for: they never share a checkout, one keeps local changes, the other is reset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum FolderKind {
    Location,
    Import,
}

impl FolderKind {
    fn key(self) -> &'static str {
        match self {
            Self::Location => "location",
            Self::Import => "import",
        }
    }
}

/// A repository folder link: `https://bitbucket.org/<workspace>/<repo>/src/<branch>/<folder>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoLink {
    pub host: String,
    pub workspace: String,
    pub repo: String,
    pub branch: Option<String>,
    pub folder: Vec<String>,
}

impl RepoLink {
    /// The https address git clones.
    pub fn clone_url(&self) -> String {
        format!("{HTTPS_PREFIX}{}/{}/{}{GIT_SUFFIX}", self.host, self.workspace, self.repo)
    }

    /// The ssh address tried when https fails; Bitbucket Cloud takes ssh only on its own ssh host.
    pub fn ssh_url(&self) -> String {
        let host = SSH_HOSTS.iter().find(|(web, _)| web.eq_ignore_ascii_case(&self.host)).map_or(self.host.as_str(), |(_, ssh)| ssh);
        format!("git@{host}:{}/{}{GIT_SUFFIX}", self.workspace, self.repo)
    }

    fn same_folder(&self, other: &Self) -> bool {
        self.clone_url() == other.clone_url() && self.branch == other.branch && self.folder == other.folder
    }
}

/// Whether a setting's value is a repository link rather than a folder on this computer.
pub fn is_repo_link(value: &str) -> bool {
    let trimmed = value.trim().to_lowercase();
    LINK_PREFIXES.iter().any(|prefix| trimmed.starts_with(prefix))
}

/// Reads a repository page link (`…/src/<branch>/<folder>`, `…/tree/…`, `…/-/tree/…`) or an https clone address.
/// None for anything else, or a folder that climbs out of the repository.
pub fn parse_link(link: &str) -> Option<RepoLink> {
    let rest = link.trim().strip_prefix(HTTPS_PREFIX)?;
    let mut parts = rest.splitn(4, '/');
    let host = parts.next().filter(|part| !part.is_empty())?.to_owned();
    let workspace = parts.next().filter(|part| !part.is_empty())?.to_owned();
    let raw_repo = parts.next().filter(|part| !part.is_empty())?;
    let repo = raw_repo.strip_suffix(GIT_SUFFIX).unwrap_or(raw_repo).to_owned();
    let tail = parts.next().unwrap_or_default().trim_matches('/');
    let after = BROWSE_MARKERS.iter().find_map(|marker| tail.strip_prefix(marker).and_then(|rest| rest.strip_prefix('/')));
    let mut segments = after.unwrap_or_default().split('/').filter(|segment| !segment.is_empty());
    let branch = segments.next().map(str::to_owned);
    let folder: Vec<String> = segments.map(str::to_owned).collect();
    if folder.iter().any(|segment| segment == ".." || segment == ".") {
        return None;
    }
    Some(RepoLink { host, workspace, repo, branch, folder })
}

/// Whether two links name the same repository, branch and folder.
pub fn same_folder(left: Option<&str>, right: Option<&str>) -> bool {
    let parsed = |value: Option<&str>| value.filter(|value| is_repo_link(value)).and_then(parse_link);
    matches!((parsed(left), parsed(right)), (Some(left), Some(right)) if left.same_folder(&right))
}

/// Where CuciCode keeps its checkouts of linked mockup folders: outside every repo, next to Claude Code's own data.
pub fn checkouts_root() -> AppResult<PathBuf> {
    Ok(claude_config_dir()?.join(CUCICODE_DIR).join(CHECKOUTS_DIR))
}

/// A link as CuciCode keeps it: its checkout, and the mockups folder inside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteFolder {
    pub link: String,
    pub kind: FolderKind,
    pub spec: RepoLink,
    pub checkout: PathBuf,
    pub dir: PathBuf,
    /// The repository and folder, such as `tech-community-docu/mockups`.
    pub label: String,
}

impl RemoteFolder {
    /// The checkout of a link under `root`, one per link and kind; None when the link is not one CuciCode can read.
    pub fn new(link: &str, kind: FolderKind, root: &Path) -> Option<Self> {
        let spec = parse_link(link)?;
        let digest = Sha256::digest(format!("{}:{}#{}", kind.key(), spec.clone_url(), spec.branch.as_deref().unwrap_or_default()).as_bytes());
        let id: String = digest.iter().map(|byte| format!("{byte:02x}")).collect::<String>().chars().take(CHECKOUT_ID_HEX_CHARS).collect();
        let checkout = root.join(id);
        let dir = spec.folder.iter().fold(checkout.clone(), |dir, segment| dir.join(segment));
        let label = std::iter::once(spec.repo.as_str()).chain(spec.folder.iter().map(String::as_str)).collect::<Vec<_>>().join("/");
        Some(Self { link: link.trim().to_owned(), kind, spec, checkout, dir, label })
    }

    fn cloned(&self) -> bool {
        self.checkout.join(".git").exists()
    }

    fn git(&self, args: &[&str]) -> AppResult<String> {
        git_with_env(&self.checkout, args, &QUIET_GIT)
    }

    fn wanted_ref(&self) -> &str {
        self.spec.branch.as_deref().unwrap_or(DEFAULT_REF)
    }
}

/// Where a link stands: the branch checked out, what is not published yet, and the last update or its failure.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteStatus {
    pub kind: FolderKind,
    pub link: String,
    pub label: String,
    /// None before the first download.
    pub branch: Option<String>,
    /// Paths inside the folder changed here and not on the remote yet (the mockups location only).
    pub unpublished: Vec<String>,
    pub updated_at_ms: Option<u64>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct Memo {
    updated_at_ms: Option<u64>,
    error: Option<String>,
}

fn guard<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn memos() -> &'static Mutex<HashMap<PathBuf, Memo>> {
    static MEMOS: OnceLock<Mutex<HashMap<PathBuf, Memo>>> = OnceLock::new();
    MEMOS.get_or_init(Mutex::default)
}

fn checkout_lock(checkout: &Path) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    guard(LOCKS.get_or_init(Mutex::default)).entry(checkout.to_path_buf()).or_default().clone()
}

fn serial<T>(folder: &RemoteFolder, work: impl FnOnce() -> T) -> T {
    let lock = checkout_lock(&folder.checkout);
    let _held = guard(&lock);
    work()
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)).unwrap_or_default()
}

fn remember(folder: &RemoteFolder, error: Option<String>) {
    let mut all = guard(memos());
    let memo = all.entry(folder.checkout.clone()).or_default();
    if error.is_none() {
        memo.updated_at_ms = Some(now_ms());
    }
    memo.error = error;
}

/// The paths a `git status --porcelain` lists, made relative to the folder `prefix` names.
pub fn porcelain_paths(output: &str, prefix: &str) -> Vec<String> {
    output
        .lines()
        .filter_map(|line| line.get(PORCELAIN_PREFIX_CHARS..).filter(|path| !path.is_empty()))
        .map(|path| {
            let path = path.rsplit(RENAME_ARROW).next().unwrap_or(path).trim_matches('"');
            if prefix.is_empty() {
                path.to_owned()
            } else {
                path.strip_prefix(prefix).and_then(|rest| rest.strip_prefix('/')).unwrap_or(path).to_owned()
            }
        })
        .collect()
}

fn unpublished(folder: &RemoteFolder) -> Vec<String> {
    if folder.kind != FolderKind::Location || !folder.cloned() {
        return Vec::new();
    }
    let dir = folder.dir.display().to_string();
    let output = folder.git(&["-c", "core.quotePath=false", "status", "--porcelain", "--untracked-files=all", "--", &dir]).unwrap_or_default();
    porcelain_paths(&output, &folder.spec.folder.join("/"))
}

fn status_now(folder: &RemoteFolder) -> RemoteStatus {
    let branch = if folder.cloned() {
        folder.spec.branch.clone().or_else(|| folder.git(&["rev-parse", "--abbrev-ref", "HEAD"]).ok().map(|branch| branch.trim().to_owned()).filter(|branch| !branch.is_empty()))
    } else {
        None
    };
    let memo = guard(memos()).get(&folder.checkout).cloned().unwrap_or_default();
    RemoteStatus { kind: folder.kind, link: folder.link.clone(), label: folder.label.clone(), branch, unpublished: unpublished(folder), updated_at_ms: memo.updated_at_ms, error: memo.error }
}

/// Where a link stands, without touching the network.
pub fn status(folder: &RemoteFolder) -> RemoteStatus {
    serial(folder, || status_now(folder))
}

fn clone(folder: &RemoteFolder, shallow: bool) -> AppResult<()> {
    let root = folder.checkout.parent().map(Path::to_path_buf).unwrap_or_default();
    let checkout = folder.checkout.display().to_string();
    let mut last = AppError::Invalid("no address to clone".to_owned());
    for url in [folder.spec.clone_url(), folder.spec.ssh_url()] {
        if folder.checkout.exists() {
            std::fs::remove_dir_all(&folder.checkout)?;
        }
        std::fs::create_dir_all(&root)?;
        let mut args = vec!["clone"];
        if shallow {
            args.extend(["--depth", "1"]);
        }
        if let Some(branch) = &folder.spec.branch {
            args.extend(["--branch", branch.as_str()]);
        }
        args.extend([url.as_str(), checkout.as_str()]);
        match git_with_env(&root, &args, &QUIET_GIT) {
            Ok(_) => return Ok(()),
            Err(error) => last = error,
        }
    }
    if folder.checkout.exists() {
        std::fs::remove_dir_all(&folder.checkout)?;
    }
    Err(last)
}

fn exclude_history(folder: &RemoteFolder) -> AppResult<()> {
    let Some(line) = exclude_line(&folder.dir, &folder.checkout) else { return Ok(()) };
    let exclude = folder.git(&["rev-parse", "--git-path", "info/exclude"])?;
    super::add_exclude(&folder.checkout.join(exclude.trim()), &line)
}

fn sync_now(folder: &RemoteFolder) -> AppResult<()> {
    let wanted = folder.wanted_ref();
    if !folder.cloned() {
        clone(folder, folder.kind == FolderKind::Import)?;
    } else if folder.kind == FolderKind::Import {
        folder.git(&["fetch", "--depth", "1", ORIGIN, wanted])?;
        folder.git(&["reset", "--hard", "FETCH_HEAD"])?;
        folder.git(&["clean", "-fdx"])?;
    } else {
        folder.git(&["fetch", ORIGIN, wanted])?;
        folder.git(&["merge", "--ff-only", "FETCH_HEAD"])?;
    }
    if folder.kind == FolderKind::Location {
        exclude_history(folder)?;
    }
    Ok(())
}

/// Brings a link's checkout up to date: the import location is reset to the remote, the mockups location only
/// fast-forwards, so a mockup changed here and not published is kept and the reason shown in the status.
pub fn sync(folder: &RemoteFolder) -> RemoteStatus {
    serial(folder, || {
        let was_cloned = folder.cloned();
        let error = sync_now(folder).err().map(|error| format!("Couldn't {} {}: {error}", if was_cloned { "update" } else { "download" }, folder.label));
        remember(folder, error);
        status_now(folder)
    })
}

fn push_or_replay(folder: &RemoteFolder, branch: &str) -> AppResult<()> {
    let target = format!("HEAD:refs/heads/{branch}");
    if folder.git(&["push", ORIGIN, &target]).is_ok() {
        return Ok(());
    }
    folder.git(&["fetch", ORIGIN, branch])?;
    if let Err(error) = folder.git(&["rebase", "FETCH_HEAD"]) {
        let _ = folder.git(&["rebase", "--abort"]);
        return Err(error);
    }
    folder.git(&["push", ORIGIN, &target]).map(|_| ())
}

fn publish_now(folder: &RemoteFolder, message: &str) -> AppResult<RemoteStatus> {
    if folder.kind != FolderKind::Location || !folder.cloned() {
        return Err(AppError::Invalid("Nothing downloaded to publish from yet.".to_owned()));
    }
    let status = status_now(folder);
    if status.unpublished.is_empty() {
        return Err(AppError::Invalid("Nothing to publish.".to_owned()));
    }
    let Some(branch) = status.branch.clone().filter(|branch| branch != DETACHED) else {
        return Err(AppError::Invalid("The checkout is on no branch.".to_owned()));
    };
    let dir = folder.dir.display().to_string();
    folder.git(&["add", "--all", "--", &dir])?;
    let text = if message.trim().is_empty() { format!("Mockups: {}", status.unpublished.join(", ")) } else { message.trim().to_owned() };
    if let Err(error) = folder.git(&["commit", "-m", &text]) {
        let _ = folder.git(&["reset", "--quiet"]);
        return Err(error);
    }
    if let Err(error) = push_or_replay(folder, &branch) {
        let _ = folder.git(&["reset", "--mixed", "HEAD~1"]);
        return Err(AppError::Invalid(format!("Couldn't push to {branch}: {error}")));
    }
    remember(folder, None);
    Ok(status_now(folder))
}

/// Commits the mockups location's changes (that folder only; `.history/` is excluded) with `message` and pushes them
/// to the link's branch, replaying the commit on top when the branch moved on. When that fails the commit is undone,
/// so the changes stay unpublished, and the reason is the error.
pub fn publish(folder: &RemoteFolder, message: &str) -> AppResult<RemoteStatus> {
    serial(folder, || publish_now(folder, message))
}

#[cfg(test)]
#[path = "../../tests/unit/mockups/remote.rs"]
mod tests;
