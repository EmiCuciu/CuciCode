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
#[path = "../tests/unit/memory.rs"]
mod tests;
