//! A project's mockups: single self-contained HTML files in a mockups folder. By default that is each repo's
//! `.mockups/`, never committed; a project can name one folder of its own instead (its mockups location, inside one of
//! its repos or a Bitbucket folder link), whose files are committed, and an import location listed read-only. Before a
//! file is replaced its old version is kept in `<folder>/.history/<name>/`, the last three only, so a change can be
//! undone; that history is never committed. The same layout as the plugin's mockup tools.

pub mod fold;
pub mod remote;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::UNIX_EPOCH;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use cucicode_core::error::{AppError, AppResult};
use cucicode_core::git_ops::git_optional;
use cucicode_core::settings::cucicode::{effective_setting, read_project_settings, set_project_setting};

use crate::real_executors::process_environment;
use crate::scripts::{arg_env, run_json_script};
use remote::{checkouts_root, is_repo_link, same_folder, FolderKind, RemoteFolder, RemoteStatus};

/// A repo's own mockups folder, kept out of git.
pub const MOCKUPS_DIR: &str = ".mockups";
/// Where a mockups folder keeps the earlier versions of each mockup, one folder per mockup.
pub const HISTORY_DIR: &str = ".history";
/// How many earlier versions of a mockup are kept for undo.
pub const KEPT_VERSIONS: usize = 3;
/// The largest mockup read, listed or imported.
pub const MAX_BYTES: u64 = 10 * BYTES_PER_MEGABYTE;
/// What agents and plugin scripts are told the mockups folder is.
pub const MOCKUPS_ENV: &str = "ORCH_MOCKUPS_DIR";

const BYTES_PER_MEGABYTE: u64 = 1024 * 1024;
const TITLE_HEAD_BYTES: usize = 4096;
const SLUG_MAX_CHARS: usize = 60;
const FALLBACK_NAME: &str = "mockup";
const PAGE_EXTENSIONS: [&str; 2] = ["html", "htm"];
const PAGE_EXTENSION: &str = "html";
const VERSION_COUNTER_DIGITS: usize = 3;
const SETTINGS_KEY: &str = "mockups";
const EXCLUDE_NOTE: &str = "# mockups: local only (nexttech-toolkit)";
const FRONTEND_KIND: &str = "frontend";
const TICKET_ARG: &str = "ticket";
const REPO_ARG: &str = "repo";
const FILE_ARG: &str = "file";
const HTML_ENTITIES: [(&str, &str); 5] = [("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&amp;", "&")];

/// The project's mockup folders (personal, not committed): the mockups location, a folder inside one of its repos or a
/// Bitbucket folder link, and the import location, any folder or a Bitbucket folder link.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MockupSettings {
    pub location: Option<String>,
    pub import: Option<String>,
}

/// Which of the project's folders a section is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum SectionSource {
    Location,
    Repo,
    Import,
}

/// A folder the project's mockups are in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MockupFolder {
    pub dir: PathBuf,
    /// The folder from its repo's parent (`ui/.mockups`), or a link's repository and folder.
    pub label: String,
    /// The project repo it is in, whose exclude file keeps its local part out of git.
    pub repo: Option<PathBuf>,
    pub read_only: bool,
    pub source: SectionSource,
    pub remote: Option<RemoteFolder>,
}

/// One mockup as listed.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Mockup {
    pub name: String,
    pub title: String,
    pub file: PathBuf,
    pub modified_ms: u64,
    pub size: u64,
    /// Earlier versions Undo can go back to; none in the import location.
    pub undo_count: usize,
    /// Changed here and not on Bitbucket yet (a linked mockups location only).
    pub unpublished: bool,
}

/// One folder of the project's mockups, newest first. `remote` is None for a folder on this computer.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MockupSection {
    pub dir: PathBuf,
    pub label: String,
    pub source: SectionSource,
    pub read_only: bool,
    pub remote: Option<RemoteStatus>,
    pub mockups: Vec<Mockup>,
}

/// A mockup the plugin's pull script downloaded from a ticket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PulledMockup {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub status: String,
}

/// What pulling a ticket's mockups did.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PullOutcome {
    pub mockups: Vec<PulledMockup>,
    pub error: Option<String>,
}

/// What attaching a mockup to a ticket did.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AttachOutcome {
    pub attached: bool,
    pub url: Option<String>,
    pub error: Option<String>,
}

fn invalid<T>(message: impl Into<String>) -> AppResult<T> {
    Err(AppError::Invalid(message.into()))
}

fn clean(value: Option<String>) -> Option<String> {
    value.map(|value| value.trim().to_owned()).filter(|value| !value.is_empty())
}

/// The project's mockup settings.
pub fn settings(project: &Path) -> AppResult<MockupSettings> {
    let stored = effective_setting(&read_project_settings(project)?, &[SETTINGS_KEY]);
    Ok(stored.and_then(|value| serde_json::from_value(value).ok()).unwrap_or_default())
}

fn checked_link(link: &str) -> AppResult<()> {
    match remote::parse_link(link) {
        Some(_) => Ok(()),
        None => invalid("That link isn't a repository folder: paste one from Bitbucket, e.g. https://bitbucket.org/team/docs/src/main/mockups"),
    }
}

/// Saves the project's mockup settings: the mockups location must be a folder inside one of the project's repos or a
/// repository folder link; the import location any folder or such a link.
pub fn save_settings(project: &Path, chosen: &MockupSettings) -> AppResult<()> {
    let location = clean(chosen.location.clone());
    let import = clean(chosen.import.clone());
    if let Some(location) = &location {
        if is_repo_link(location) {
            checked_link(location)?;
        } else if !crate::repos(project).iter().any(|repo| Path::new(location).starts_with(repo)) {
            return invalid("Pick a folder inside one of the project's repos for its mockups, or paste a Bitbucket link to one.");
        }
    }
    if let Some(import) = import.as_deref().filter(|import| is_repo_link(import)) {
        checked_link(import)?;
    }
    let value = MockupSettings { location, import };
    let stored = (value != MockupSettings::default()).then(|| serde_json::to_value(&value)).transpose().map_err(|error| AppError::Invalid(error.to_string()))?;
    set_project_setting(project, true, SETTINGS_KEY, stored)
}

/// The folder on this computer a setting names: itself, or a link's folder in CuciCode's checkout.
pub fn local_dir(value: Option<&str>, kind: FolderKind, root: &Path) -> Option<PathBuf> {
    let value = value.map(str::trim).filter(|value| !value.is_empty())?;
    if is_repo_link(value) {
        RemoteFolder::new(value, kind, root).map(|folder| folder.dir)
    } else {
        Some(PathBuf::from(value))
    }
}

/// The project's mockups location on this computer (`ORCH_MOCKUPS_DIR`), when it names one.
pub fn mockups_dir(project: &Path) -> AppResult<Option<PathBuf>> {
    Ok(local_dir(settings(project)?.location.as_deref(), FolderKind::Location, &checkouts_root()?))
}

/// The mockups location when it is outside the project's repos (a link's checkout), for a chat's extra directories.
pub fn extra_directory(project: &Path) -> AppResult<Option<PathBuf>> {
    let repos = crate::repos(project);
    Ok(mockups_dir(project)?.filter(|dir| !repos.iter().any(|repo| dir.starts_with(repo))))
}

/// A repo's own mockups folder.
pub fn repo_mockups(repo: &Path) -> PathBuf {
    repo.join(MOCKUPS_DIR)
}

/// The project repo a folder is in (the folder itself may be the repo).
pub fn repo_of(dir: &Path, repos: &[PathBuf]) -> Option<PathBuf> {
    repos.iter().find(|repo| dir.starts_with(repo)).cloned()
}

fn label_of(dir: &Path, repo: Option<&Path>) -> String {
    let parent = repo.and_then(Path::parent);
    match parent.and_then(|parent| dir.strip_prefix(parent).ok()) {
        Some(relative) => relative.components().map(|part| part.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/"),
        None => dir.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
    }
}

/// The project's mockup folders in order: its mockups location, each repo's `.mockups/`, its import location. The same
/// folder named twice is listed once, first come; a link CuciCode can't read is left out.
pub fn folders(repos: &[PathBuf], chosen: &MockupSettings, root: &Path) -> Vec<MockupFolder> {
    let mut out: Vec<MockupFolder> = Vec::new();
    let mut add = |value: &str, source: SectionSource| {
        let kind = match source {
            SectionSource::Location => Some(FolderKind::Location),
            SectionSource::Import => Some(FolderKind::Import),
            SectionSource::Repo => None,
        };
        let remote = match kind.filter(|_| is_repo_link(value)) {
            Some(kind) => match RemoteFolder::new(value, kind, root) {
                Some(folder) => Some(folder),
                None => return,
            },
            None => None,
        };
        let dir = remote.as_ref().map_or_else(|| PathBuf::from(value), |folder| folder.dir.clone());
        if out.iter().any(|known| known.dir == dir) {
            return;
        }
        let repo = if remote.is_some() { None } else { repo_of(&dir, repos) };
        let label = remote.as_ref().map_or_else(|| label_of(&dir, repo.as_deref()), |folder| folder.label.clone());
        out.push(MockupFolder { dir, label, repo, read_only: source == SectionSource::Import, source, remote });
    };
    if let Some(location) = clean(chosen.location.clone()) {
        add(&location, SectionSource::Location);
    }
    for repo in repos {
        add(&repo_mockups(repo).display().to_string(), SectionSource::Repo);
    }
    if let Some(import) = clean(chosen.import.clone()).filter(|import| !same_folder(Some(import.as_str()), chosen.location.as_deref())) {
        add(&import, SectionSource::Import);
    }
    out
}

fn title_pattern() -> Option<&'static Regex> {
    static CELL: OnceLock<Option<Regex>> = OnceLock::new();
    CELL.get_or_init(|| Regex::new(r"(?is)<title[^>]*>(.*?)</title>").ok()).as_ref()
}

/// A page's `<title>`, entities decoded and white space collapsed; empty when it has none.
pub fn title_of(html: &str) -> String {
    let Some(raw) = title_pattern().and_then(|regex| regex.captures(html)).and_then(|captures| captures.get(1)) else {
        return String::new();
    };
    let decoded = HTML_ENTITIES.iter().fold(raw.as_str().to_owned(), |text, (entity, character)| text.replace(entity, character));
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether a file is an HTML page by its extension.
pub fn is_page(path: &Path) -> bool {
    path.extension().is_some_and(|extension| PAGE_EXTENSIONS.iter().any(|known| extension.eq_ignore_ascii_case(known)))
}

/// A mockup's name as a file name: lower-case words joined by dashes.
pub fn slug(name: &str) -> String {
    let lower = name.to_lowercase();
    let without_extension = PAGE_EXTENSIONS.iter().find_map(|extension| lower.strip_suffix(&format!(".{extension}"))).unwrap_or(&lower);
    let mut out = String::new();
    for character in without_extension.chars() {
        if character.is_ascii_lowercase() || character.is_ascii_digit() {
            out.push(character);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').chars().take(SLUG_MAX_CHARS).collect()
}

fn file_of(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.{PAGE_EXTENSION}"))
}

fn history_of(dir: &Path, name: &str) -> PathBuf {
    dir.join(HISTORY_DIR).join(name)
}

/// A mockup's kept versions, newest first.
pub fn versions(dir: &Path, name: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(history_of(dir, name)) else { return Vec::new() };
    let mut found: Vec<PathBuf> = entries.filter_map(Result::ok).map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|extension| extension == PAGE_EXTENSION)).collect();
    found.sort();
    found.reverse();
    found
}

/// The file name of a new version: the UTC time as `2026-12-18T09-30-05-123Z`, then a counter, so two saves in the
/// same millisecond keep both and sort in order.
pub fn version_name(at: time::OffsetDateTime, counter: usize) -> String {
    format!(
        "{:04}-{:02}-{:02}T{:02}-{:02}-{:02}-{:03}Z-{counter:0width$}.{PAGE_EXTENSION}",
        at.year(),
        u8::from(at.month()),
        at.day(),
        at.hour(),
        at.minute(),
        at.second(),
        at.millisecond(),
        width = VERSION_COUNTER_DIGITS
    )
}

fn version_file(history: &Path) -> PathBuf {
    let now = time::OffsetDateTime::now_utc();
    let mut counter = 0;
    while history.join(version_name(now, counter)).exists() {
        counter += 1;
    }
    history.join(version_name(now, counter))
}

fn modified_ms(metadata: &std::fs::Metadata) -> u64 {
    metadata.modified().ok().and_then(|modified| modified.duration_since(UNIX_EPOCH).ok()).map(|elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)).unwrap_or_default()
}

fn read_head(file: &Path) -> Option<String> {
    use std::io::Read;
    let mut head = Vec::with_capacity(TITLE_HEAD_BYTES);
    std::fs::File::open(file).ok()?.take(TITLE_HEAD_BYTES as u64).read_to_end(&mut head).ok()?;
    Some(String::from_utf8_lossy(&head).into_owned())
}

/// A folder's mockups, newest first; a file over the size limit or unreadable is left out, and so is `.history/`.
pub fn list_folder(dir: &Path, with_undo: bool) -> Vec<Mockup> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<Mockup> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|file| is_page(file))
        .filter_map(|file| {
            let metadata = std::fs::metadata(&file).ok().filter(|metadata| metadata.is_file() && metadata.len() <= MAX_BYTES)?;
            let name = file.file_stem()?.to_string_lossy().into_owned();
            let title = Some(title_of(&read_head(&file)?)).filter(|title| !title.is_empty()).unwrap_or_else(|| name.clone());
            let undo_count = if with_undo { versions(dir, &name).len() } else { 0 };
            Some(Mockup { title, undo_count, modified_ms: modified_ms(&metadata), size: metadata.len(), unpublished: false, name, file })
        })
        .collect();
    out.sort_by(|left, right| right.modified_ms.cmp(&left.modified_ms));
    out
}

fn section(folder: &MockupFolder) -> MockupSection {
    let status = folder.remote.as_ref().map(remote::status);
    let mut mockups = list_folder(&folder.dir, !folder.read_only);
    if let Some(status) = &status {
        for mockup in &mut mockups {
            let file_name = mockup.file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            mockup.unpublished = status.unpublished.contains(&file_name);
        }
    }
    MockupSection { dir: folder.dir.clone(), label: folder.label.clone(), source: folder.source, read_only: folder.read_only, remote: status, mockups }
}

fn project_folders(project: &Path) -> AppResult<Vec<MockupFolder>> {
    Ok(folders(&crate::repos(project), &settings(project)?, &checkouts_root()?))
}

/// The project's mockups, one section per folder in [`folders`] order. Linked folders are read as last downloaded;
/// [`update`] brings them up to date.
pub fn list(project: &Path) -> AppResult<Vec<MockupSection>> {
    Ok(project_folders(project)?.iter().map(section).collect())
}

/// A mockup's name when it is a plain file name: no folders, no dots leading out.
fn valid_name(name: &str) -> bool {
    let mut characters = name.chars();
    characters.next().is_some_and(|first| first.is_ascii_alphanumeric())
        && characters.all(|character| character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-'))
        && !name.contains("..")
}

/// Writes a mockup, keeping the version it replaces in `.history/`; true when the file changed.
pub fn save_mockup(dir: &Path, name: &str, html: &str) -> AppResult<bool> {
    std::fs::create_dir_all(dir)?;
    let file = file_of(dir, name);
    if file.is_file() {
        if std::fs::read_to_string(&file).is_ok_and(|current| current == html) {
            return Ok(false);
        }
        let history = history_of(dir, name);
        std::fs::create_dir_all(&history)?;
        std::fs::copy(&file, version_file(&history))?;
        for old in versions(dir, name).into_iter().skip(KEPT_VERSIONS) {
            std::fs::remove_file(old)?;
        }
    }
    std::fs::write(&file, html)?;
    Ok(true)
}

/// Puts a mockup's newest kept version back and returns how many are left.
pub fn undo_mockup(dir: &Path, name: &str) -> AppResult<usize> {
    let file = file_of(dir, name);
    let latest = versions(dir, name).into_iter().next();
    match latest.filter(|_| valid_name(name) && file.is_file()) {
        Some(latest) => {
            std::fs::rename(latest, &file)?;
            Ok(versions(dir, name).len())
        }
        None => invalid("This mockup has no earlier version to go back to."),
    }
}

fn writable_folder_of(project: &Path, file: &Path) -> AppResult<MockupFolder> {
    let dir = file.parent().unwrap_or(file);
    let Some(folder) = project_folders(project)?.into_iter().find(|folder| folder.dir == dir) else {
        return invalid("That mockup is not in one of the project's mockup folders.");
    };
    if folder.read_only {
        return invalid("Mockups in the import location are not changed here.");
    }
    Ok(folder)
}

/// Undoes the last change of one of the project's mockups and returns how many earlier versions are left.
pub fn undo(project: &Path, file: &Path) -> AppResult<usize> {
    let folder = writable_folder_of(project, file)?;
    let name = file.file_stem().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    undo_mockup(&folder.dir, &name)
}

/// What a mockups folder keeps out of git, as a line of its repo's exclude file: a repo's `.mockups/` entirely, a
/// mockups location only its `.history/`. None for a folder outside the repo.
pub fn exclude_line(dir: &Path, repo: &Path) -> Option<String> {
    if dir == repo_mockups(repo) {
        return Some(format!("/{MOCKUPS_DIR}/"));
    }
    let relative = dir.strip_prefix(repo).ok()?;
    let parts: Vec<String> = relative.components().map(|part| part.as_os_str().to_string_lossy().into_owned()).chain(std::iter::once(HISTORY_DIR.to_owned())).collect();
    Some(format!("/{}/", parts.join("/")))
}

/// Adds a line to a repo's exclude file (local to the clone), once.
pub fn add_exclude(exclude_file: &Path, line: &str) -> AppResult<()> {
    let text = std::fs::read_to_string(exclude_file).unwrap_or_default();
    if text.lines().any(|known| known.trim() == line || format!("/{}", known.trim()) == line) {
        return Ok(());
    }
    if let Some(parent) = exclude_file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let separator = if text.is_empty() || text.ends_with('\n') { "" } else { "\n" };
    std::fs::write(exclude_file, format!("{text}{separator}{EXCLUDE_NOTE}\n{line}\n"))?;
    Ok(())
}

fn exclude(dir: &Path, repos: &[PathBuf]) -> AppResult<()> {
    let Some(repo) = repo_of(dir, repos) else { return Ok(()) };
    let Some(line) = exclude_line(dir, &repo) else { return Ok(()) };
    match git_optional(&repo, &["rev-parse", "--git-path", "info/exclude"]) {
        Some(path) => add_exclude(&repo.join(path.trim()), &line),
        None => Ok(()),
    }
}

/// A name not taken yet in the folder: `base`, else `base-2`, `base-3`… An import never replaces a mockup.
pub fn free_name(dir: &Path, base: &str) -> String {
    let slugged = Some(slug(base)).filter(|slugged| !slugged.is_empty()).unwrap_or_else(|| FALLBACK_NAME.to_owned());
    let mut name = slugged.clone();
    let mut counter = 2;
    while file_of(dir, &name).exists() {
        name = format!("{slugged}-{counter}");
        counter += 1;
    }
    name
}

fn default_repo(repos: &[PathBuf], wanted: Option<&Path>) -> AppResult<PathBuf> {
    if let Some(wanted) = wanted {
        return match repos.iter().find(|repo| repo.as_path() == wanted) {
            Some(repo) => Ok(repo.clone()),
            None => invalid(format!("{} is not one of the project's repos.", wanted.display())),
        };
    }
    let frontend = repos.iter().find(|repo| crate::repos::read_repo(&repo.display().to_string()).components.iter().any(|component| component.kind == FRONTEND_KIND));
    match frontend.or_else(|| repos.first()) {
        Some(repo) => Ok(repo.clone()),
        None => invalid("The project has no repo to keep mockups in."),
    }
}

/// Where new mockups go: the project's mockups location, else the `.mockups/` of the repo asked for, else of the first
/// repo with a frontend component, else of the first repo.
pub fn new_mockups_dir(project: &Path, wanted: Option<&Path>) -> AppResult<PathBuf> {
    if let Some(location) = mockups_dir(project)? {
        return Ok(location);
    }
    Ok(repo_mockups(&default_repo(&crate::repos(project), wanted)?))
}

/// Imports an HTML file, or a folder folded into one page, as a new mockup in [`new_mockups_dir`].
pub fn import(project: &Path, source: &Path, wanted: Option<&Path>) -> AppResult<Mockup> {
    let page = fold::read_import(source)?;
    let dir = new_mockups_dir(project, wanted)?;
    exclude(&dir, &crate::repos(project))?;
    let name = free_name(&dir, &page.name);
    save_mockup(&dir, &name, &page.html)?;
    let file = file_of(&dir, &name);
    match list_folder(&dir, true).into_iter().find(|mockup| mockup.file == file) {
        Some(mockup) => Ok(mockup),
        None => invalid("The imported mockup could not be read back."),
    }
}

/// Saves a copy of a mockup where the user chose.
pub fn save_copy(file: &Path, target: &Path) -> AppResult<()> {
    std::fs::copy(file, target)?;
    Ok(())
}

fn project_remotes(project: &Path) -> AppResult<Vec<RemoteFolder>> {
    Ok(project_folders(project)?.into_iter().filter_map(|folder| folder.remote).collect())
}

/// Where the project's linked folders stand, without touching the network.
pub fn remote_statuses(project: &Path) -> AppResult<Vec<RemoteStatus>> {
    Ok(project_remotes(project)?.iter().map(remote::status).collect())
}

/// Brings the project's linked folders up to date (download, fast-forward or reset); each status carries its failure.
pub fn update(project: &Path) -> AppResult<Vec<RemoteStatus>> {
    Ok(project_remotes(project)?.iter().map(remote::sync).collect())
}

/// Publishes the linked mockups location's changes with the user's message.
pub fn publish(project: &Path, message: &str) -> AppResult<RemoteStatus> {
    match project_remotes(project)?.into_iter().find(|folder| folder.kind == FolderKind::Location) {
        Some(folder) => remote::publish(&folder, message),
        None => invalid("The mockups location is not a repository link."),
    }
}

#[derive(Debug, Clone, Copy)]
enum MockupScript {
    Pull,
    Attach,
}

async fn run_mockup_script(project: &Path, which: MockupScript, args: BTreeMap<String, String>) -> AppResult<(Option<Map<String, Value>>, Option<String>)> {
    let missing = || match which {
        MockupScript::Pull => "The plugin has no script to download mockups from a ticket.",
        MockupScript::Attach => "The plugin has no script to attach a mockup to a ticket.",
    };
    let Some(context) = crate::sidecar_context(project)? else { return invalid(missing()) };
    let mockups = crate::manifest::read(Path::new(&context.plugin_path)).and_then(|manifest| manifest.mockups);
    let reference = mockups.and_then(|mockups| match which {
        MockupScript::Pull => mockups.pull,
        MockupScript::Attach => mockups.attach,
    });
    let Some(reference) = reference else { return invalid(missing()) };
    let mut all_args = reference.args.clone();
    all_args.extend(args);
    let plugin_env: BTreeMap<String, String> = context.env.into_iter().collect();
    let extra: BTreeMap<String, String> = arg_env(&all_args).into_iter().collect();
    let env = process_environment(&plugin_env, &extra);
    let cwd = context.repos.first().cloned().unwrap_or_else(|| project.display().to_string());
    let result = run_json_script(&context.plugin_path, &reference.script, &cwd, &env).await;
    Ok((result.data, result.error))
}

fn ticket_of(ticket: &str) -> AppResult<String> {
    match ticket.trim() {
        "" => invalid("Which ticket?"),
        trimmed => Ok(trimmed.to_owned()),
    }
}

/// Downloads a ticket's HTML mockups with the plugin's `pull` script (ARG_TICKET, ARG_REPO) into the mockups location,
/// else the repo's `.mockups/`.
pub async fn pull(project: &Path, ticket: &str, wanted: Option<&Path>) -> AppResult<PullOutcome> {
    let ticket = ticket_of(ticket)?;
    let dir = new_mockups_dir(project, wanted)?;
    let mut args = BTreeMap::from([(TICKET_ARG.to_owned(), ticket.clone())]);
    if let Some(repo) = repo_of(&dir, &crate::repos(project)) {
        args.insert(REPO_ARG.to_owned(), repo.display().to_string());
    }
    let (data, error) = run_mockup_script(project, MockupScript::Pull, args).await?;
    let mockups: Vec<PulledMockup> = data.and_then(|data| data.get("mockups").cloned()).and_then(|list| serde_json::from_value(list).ok()).unwrap_or_default();
    let error = error.or_else(|| mockups.is_empty().then(|| format!("{ticket} has no HTML mockups attached.")));
    Ok(PullOutcome { mockups, error })
}

/// Attaches a mockup file to a ticket with the plugin's `attach` script (ARG_TICKET, ARG_FILE).
pub async fn attach(project: &Path, file: &Path, ticket: &str) -> AppResult<AttachOutcome> {
    let ticket = ticket_of(ticket)?;
    if !file.is_file() {
        return invalid("That mockup is gone.");
    }
    let args = BTreeMap::from([(TICKET_ARG.to_owned(), ticket), (FILE_ARG.to_owned(), file.display().to_string())]);
    let (data, error) = run_mockup_script(project, MockupScript::Attach, args).await?;
    let field = |key: &str| data.as_ref().and_then(|data| data.get(key).cloned());
    let url = field("url").and_then(|url| url.as_str().map(str::to_owned));
    let attached = field("attached").and_then(|attached| attached.as_bool()).unwrap_or(error.is_none() && url.is_some());
    Ok(AttachOutcome { attached, url, error })
}

#[cfg(test)]
#[path = "../../tests/unit/mockups/mod.rs"]
mod tests;
