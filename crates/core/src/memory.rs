//! What Claude Code remembers and is told about a project: its auto memory, the CLAUDE.md files and the rules, with the tokens each adds to a session.

use crate::settings::claude::Scope;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use walkdir::WalkDir;

use crate::error::{AppError, AppResult};
use crate::paths::encode_project_path;

pub const BYTES_PER_TOKEN: usize = 4;
pub const MEMORY_INDEX_LINES: usize = 200;
const MEMORY_INDEX: &str = "MEMORY.md";
const MAX_NAME_LENGTH: usize = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Loading {
    Always,
    Index,
    OnDemand,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Group {
    Memory,
    Instructions,
    Rules,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MemoryFile {
    pub group: Group,
    pub scope: Scope,
    pub label: String,
    pub path: PathBuf,
    pub text: String,
    pub tokens: usize,
    pub loading: Loading,
    pub editable: bool,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MemoryOverview {
    pub memory_dir: Option<PathBuf>,
    pub files: Vec<MemoryFile>,
}

pub struct Roots {
    pub config: PathBuf,
    pub managed: PathBuf,
    pub project: Option<PathBuf>,
}

pub fn estimate_tokens(text: &str) -> usize {
    text.len().div_ceil(BYTES_PER_TOKEN)
}

fn index_part(text: &str) -> String {
    text.lines().take(MEMORY_INDEX_LINES).collect::<Vec<_>>().join("\n")
}

fn path_scoped(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("---") else {
        return false;
    };
    rest.split("\n---").next().is_some_and(|front| front.lines().any(|line| line.trim_start().starts_with("paths:")))
}

pub fn memory_dir(config: &Path, project: &Path) -> PathBuf {
    config.join("projects").join(encode_project_path(project)).join("memory")
}

fn file(group: Group, scope: Scope, label: String, path: &Path, loading: Loading, editable: bool) -> Option<MemoryFile> {
    let text = fs::read_to_string(path).ok()?;
    let counted = match loading {
        Loading::Always => estimate_tokens(&text),
        Loading::Index => estimate_tokens(&index_part(&text)),
        Loading::OnDemand => 0,
    };
    Some(MemoryFile { group, scope, label, path: path.to_path_buf(), text, tokens: counted, loading, editable })
}

fn markdown_under(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = WalkDir::new(dir)
        .into_iter()
        .flatten()
        .filter(|entry| entry.file_type().is_file() && entry.path().extension().is_some_and(|extension| extension == "md"))
        .map(|entry| entry.into_path())
        .collect();
    found.sort();
    found
}

fn rules(dir: &Path, scope: Scope, out: &mut Vec<MemoryFile>) {
    for path in markdown_under(dir) {
        let label = path.strip_prefix(dir).map(|relative| relative.to_string_lossy().replace('\\', "/")).unwrap_or_default();
        let loading = fs::read_to_string(&path).map(|text| if path_scoped(&text) { Loading::OnDemand } else { Loading::Always }).unwrap_or(Loading::Always);
        out.extend(file(Group::Rules, scope, label, &path, loading, true));
    }
}

/// Every file that shapes what Claude Code knows in this project, user-wide ones included, in the order they load.
pub fn overview(roots: &Roots) -> MemoryOverview {
    let mut files = Vec::new();
    files.extend(file(Group::Instructions, Scope::Managed, "CLAUDE.md (organization)".into(), &roots.managed.join("CLAUDE.md"), Loading::Always, false));
    files.extend(file(Group::Instructions, Scope::User, "~/.claude/CLAUDE.md".into(), &roots.config.join("CLAUDE.md"), Loading::Always, true));
    rules(&roots.config.join("rules"), Scope::User, &mut files);
    let mut dir = None;
    if let Some(project) = &roots.project {
        files.extend(file(Group::Instructions, Scope::Project, "CLAUDE.md".into(), &project.join("CLAUDE.md"), Loading::Always, true));
        files.extend(file(Group::Instructions, Scope::Project, ".claude/CLAUDE.md".into(), &project.join(".claude").join("CLAUDE.md"), Loading::Always, true));
        files.extend(file(Group::Instructions, Scope::Local, "CLAUDE.local.md".into(), &project.join("CLAUDE.local.md"), Loading::Always, true));
        rules(&project.join(".claude").join("rules"), Scope::Project, &mut files);
        let memory = memory_dir(&roots.config, project);
        files.extend(file(Group::Memory, Scope::Project, MEMORY_INDEX.into(), &memory.join(MEMORY_INDEX), Loading::Index, true));
        for path in markdown_under(&memory) {
            if path.file_name().is_some_and(|name| name == MEMORY_INDEX) {
                continue;
            }
            let label = path.strip_prefix(&memory).map(|relative| relative.to_string_lossy().replace('\\', "/")).unwrap_or_default();
            files.extend(file(Group::Memory, Scope::Project, label, &path, Loading::OnDemand, true));
        }
        dir = Some(memory);
    }
    MemoryOverview { memory_dir: dir, files }
}

fn invalid(message: impl Into<String>) -> AppError {
    AppError::Invalid(message.into())
}

/// Saves a file the overview lists as editable; nothing else can be written this way.
pub fn write(roots: &Roots, path: &Path, text: &str) -> AppResult<()> {
    let listed = overview(roots).files.into_iter().any(|entry| entry.editable && entry.path == path);
    if !listed {
        return Err(invalid(format!("{} is not a memory, instructions or rules file of this project", path.display())));
    }
    fs::write(path, text)?;
    Ok(())
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_NAME_LENGTH && !name.starts_with(['-', '.']) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Creates a memory file in the project's memory folder and lists it in MEMORY.md, so Claude Code finds it.
pub fn create(roots: &Roots, name: &str, text: &str) -> AppResult<PathBuf> {
    let project = roots.project.as_ref().ok_or_else(|| invalid("select a project first"))?;
    if !valid_name(name) {
        return Err(invalid("use letters, digits, - and _ for the memory name"));
    }
    let dir = memory_dir(&roots.config, project);
    fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{name}.md"));
    if path.exists() {
        return Err(invalid(format!("a memory named {name} already exists")));
    }
    fs::write(&path, text)?;
    let index = dir.join(MEMORY_INDEX);
    let current = fs::read_to_string(&index).unwrap_or_default();
    let entry = format!("- [{name}]({name}.md)");
    let separator = if current.is_empty() || current.ends_with('\n') { "" } else { "\n" };
    fs::write(&index, format!("{current}{separator}{entry}\n"))?;
    Ok(path)
}

/// Deletes a memory file (never MEMORY.md, never instructions or rules) and its line in MEMORY.md.
pub fn delete(roots: &Roots, path: &Path) -> AppResult<()> {
    let project = roots.project.as_ref().ok_or_else(|| invalid("select a project first"))?;
    let dir = memory_dir(&roots.config, project);
    let inside = path.parent() == Some(dir.as_path()) && path.extension().is_some_and(|extension| extension == "md");
    let file_name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    if !inside || file_name == MEMORY_INDEX {
        return Err(invalid(format!("{} is not a memory file of this project", path.display())));
    }
    fs::remove_file(path)?;
    let index = dir.join(MEMORY_INDEX);
    if let Ok(current) = fs::read_to_string(&index) {
        let link = format!("({file_name})");
        let kept: Vec<&str> = current.lines().filter(|line| !line.contains(&link)).collect();
        fs::write(&index, if kept.is_empty() { String::new() } else { format!("{}\n", kept.join("\n")) })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cucicode-memory-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn put(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn roots(base: &Path) -> Roots {
        Roots { config: base.join("config"), managed: base.join("managed"), project: Some(base.join("project")) }
    }

    #[test]
    fn counts_what_each_session_loads() {
        let base = temp("overview");
        let roots = roots(&base);
        let project = roots.project.clone().unwrap();
        put(&project.join("CLAUDE.md"), "12345678");
        put(&project.join(".claude/rules/general.md"), "abcd");
        put(&project.join(".claude/rules/api.md"), "---\npaths: src/api/**\n---\nrules");
        let memory = memory_dir(&roots.config, &project);
        put(&memory.join("MEMORY.md"), &"- [a](a.md)\n".repeat(MEMORY_INDEX_LINES + 50));
        put(&memory.join("a.md"), "remembered");
        let files = overview(&roots).files;
        let find = |label: &str| files.iter().find(|entry| entry.label == label).unwrap();
        assert_eq!((find("CLAUDE.md").tokens, find("CLAUDE.md").loading), (2, Loading::Always));
        assert_eq!(find("general.md").loading, Loading::Always);
        assert_eq!((find("api.md").tokens, find("api.md").loading), (0, Loading::OnDemand));
        assert_eq!(find("MEMORY.md").tokens, estimate_tokens(&index_part(&find("MEMORY.md").text)));
        assert!(find("MEMORY.md").tokens < estimate_tokens(&find("MEMORY.md").text));
        assert_eq!(find("a.md").loading, Loading::OnDemand);
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn creates_and_deletes_memories_with_their_index_line() {
        let base = temp("create");
        let roots = roots(&base);
        let path = create(&roots, "testing-notes", "Run cargo test").unwrap();
        let index = path.parent().unwrap().join(MEMORY_INDEX);
        assert!(fs::read_to_string(&index).unwrap().contains("(testing-notes.md)"));
        assert!(create(&roots, "testing-notes", "again").is_err());
        assert!(create(&roots, "../escape", "x").is_err());
        delete(&roots, &path).unwrap();
        assert!(!path.exists());
        assert!(!fs::read_to_string(&index).unwrap().contains("testing-notes"));
        assert!(delete(&roots, &index).is_err());
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn writes_only_listed_editable_files() {
        let base = temp("write");
        let roots = roots(&base);
        let claude = roots.project.clone().unwrap().join("CLAUDE.md");
        put(&claude, "old");
        put(&roots.managed.join("CLAUDE.md"), "org");
        write(&roots, &claude, "new").unwrap();
        assert_eq!(fs::read_to_string(&claude).unwrap(), "new");
        assert!(write(&roots, &roots.managed.join("CLAUDE.md"), "x").is_err());
        assert!(write(&roots, &base.join("elsewhere.md"), "x").is_err());
        fs::remove_dir_all(&base).unwrap();
    }
}
