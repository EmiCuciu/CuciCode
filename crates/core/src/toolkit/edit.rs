use std::fs;
use std::path::{Component, Path, PathBuf};

use walkdir::WalkDir;

use super::model::{ItemKind, ItemScope};
use crate::error::{AppError, AppResult};

/// The directories CuciCode may touch. Tests point these at temporary folders.
pub struct Roots {
    pub config: PathBuf,
    pub managed: PathBuf,
    pub project: Option<PathBuf>,
}

fn invalid(message: impl Into<String>) -> AppError {
    AppError::Invalid(message.into())
}

fn normalized(path: &Path) -> AppResult<String> {
    if path.components().any(|component| matches!(component, Component::ParentDir)) {
        return Err(invalid(format!("{} must not contain \"..\"", path.display())));
    }
    if !path.is_absolute() {
        return Err(invalid(format!("{} must be an absolute path", path.display())));
    }
    Ok(path.to_string_lossy().replace('\\', "/").to_lowercase())
}

const PROJECT_MEMORY_FILES: &[&str] = &["CLAUDE.md", "CLAUDE.local.md"];

fn normalized_lossy(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/").to_lowercase()
}

fn inside(path: &str, root: &Path) -> bool {
    let root = normalized_lossy(root);
    let root = root.trim_end_matches('/');
    path == root || path.strip_prefix(root).is_some_and(|rest| rest.starts_with('/'))
}

impl Roots {
    fn check_readable(&self, path: &Path) -> AppResult<()> {
        let normalized = normalized(path)?;
        let allowed = inside(&normalized, &self.config) || inside(&normalized, &self.managed) || self.project.as_deref().is_some_and(|project| inside(&normalized, project));
        allowed.then_some(()).ok_or_else(|| invalid(format!("{} is outside the Claude Code and project folders", path.display())))
    }

    fn check_writable(&self, path: &Path) -> AppResult<()> {
        let normalized = normalized(path)?;
        if inside(&normalized, &self.config.join("plugins")) {
            return Err(invalid("installed plugins are read-only; copy the item to your user or project scope to change it"));
        }
        let in_project = self.project.as_deref().is_some_and(|project| {
            inside(&normalized, &project.join(".claude")) || PROJECT_MEMORY_FILES.iter().any(|file| normalized == normalized_lossy(&project.join(file)))
        });
        (inside(&normalized, &self.config) || in_project)
            .then_some(())
            .ok_or_else(|| invalid(format!("{} is not in a scope CuciCode can write to", path.display())))
    }

    fn scope_dir(&self, scope: ItemScope) -> AppResult<PathBuf> {
        match scope {
            ItemScope::User => Ok(self.config.clone()),
            ItemScope::Project => self.project.as_ref().map(|project| project.join(".claude")).ok_or_else(|| invalid("select a project to use the project scope")),
            _ => Err(invalid("items can only be created in the user or project scope")),
        }
    }
}

fn valid_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        && !segment.starts_with('.')
        && !segment.ends_with('.')
}

/// The file an item of this kind and name lives in, relative to its scope directory.
pub fn item_file(kind: ItemKind, name: &str) -> AppResult<PathBuf> {
    let folder = kind.folder().ok_or_else(|| invalid("hooks and MCP servers are not stored as separate files"))?;
    let separator = match kind {
        ItemKind::Command => ':',
        ItemKind::Rule => '/',
        _ => '\0',
    };
    let name = name.strip_suffix(".md").unwrap_or(name);
    let segments: Vec<&str> = if separator == '\0' { vec![name] } else { name.split(separator).collect() };
    if !segments.iter().all(|segment| valid_segment(segment)) {
        return Err(invalid(format!("\"{name}\" is not a valid name: use letters, digits, - and _")));
    }
    let mut path = PathBuf::from(folder);
    path.extend(&segments);
    Ok(match kind {
        ItemKind::Skill => path.join("SKILL.md"),
        _ => path.with_extension("md"),
    })
}

pub fn read(roots: &Roots, path: &Path) -> AppResult<String> {
    roots.check_readable(path)?;
    Ok(fs::read_to_string(path)?)
}

pub fn write(roots: &Roots, path: &Path, content: &str) -> AppResult<()> {
    roots.check_writable(path)?;
    if !path.is_file() {
        return Err(invalid(format!("{} does not exist", path.display())));
    }
    let temporary = path.with_extension("md.tmp");
    fs::write(&temporary, content)?;
    fs::rename(&temporary, path)?;
    Ok(())
}

pub fn create(roots: &Roots, kind: ItemKind, scope: ItemScope, name: &str, content: &str) -> AppResult<PathBuf> {
    let path = roots.scope_dir(scope)?.join(item_file(kind, name)?);
    roots.check_writable(&path)?;
    if path.exists() {
        return Err(invalid(format!("{} already exists", path.display())));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, content)?;
    Ok(path)
}

/// What gets removed with an item: a skill is its whole folder, everything else one file.
fn unit(kind: ItemKind, path: &Path) -> AppResult<PathBuf> {
    match kind {
        ItemKind::Skill => path.parent().map(Path::to_path_buf).ok_or_else(|| invalid("a skill must be inside a folder")),
        ItemKind::Hook | ItemKind::Mcp => Err(invalid("hooks and MCP servers are edited through settings, not as files")),
        _ => Ok(path.to_path_buf()),
    }
}

pub fn delete(roots: &Roots, kind: ItemKind, path: &Path) -> AppResult<()> {
    roots.check_writable(path)?;
    let target = unit(kind, path)?;
    if target.is_dir() {
        fs::remove_dir_all(target)?;
    } else {
        fs::remove_file(target)?;
    }
    Ok(())
}

fn copy_dir(from: &Path, to: &Path) -> AppResult<()> {
    for entry in WalkDir::new(from).into_iter().filter_map(Result::ok) {
        let target = to.join(entry.path().strip_prefix(from).unwrap_or(entry.path()));
        if entry.file_type().is_dir() {
            fs::create_dir_all(&target)?;
        } else {
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

fn rename_in_frontmatter(content: &str, name: &str) -> String {
    let mut in_frontmatter = false;
    let mut done = false;
    let mut lines: Vec<String> = Vec::new();
    for (index, line) in content.lines().enumerate() {
        if line.trim_end() == "---" {
            in_frontmatter = index == 0;
            done = done || index > 0;
        } else if in_frontmatter && !done && line.starts_with("name:") {
            lines.push(format!("name: {name}"));
            done = true;
            continue;
        }
        lines.push(line.to_owned());
    }
    let mut result = lines.join("\n");
    if content.ends_with('\n') {
        result.push('\n');
    }
    result
}

/// Copies an item to another scope or name. With `remove_source` it is a move.
pub fn copy(roots: &Roots, kind: ItemKind, source: &Path, target_scope: ItemScope, new_name: &str, remove_source: bool) -> AppResult<PathBuf> {
    roots.check_readable(source)?;
    let target = roots.scope_dir(target_scope)?.join(item_file(kind, new_name)?);
    roots.check_writable(&target)?;
    if target.exists() {
        return Err(invalid(format!("{} already exists", target.display())));
    }
    if remove_source {
        roots.check_writable(source)?;
    }
    if kind == ItemKind::Skill {
        copy_dir(&unit(kind, source)?, &unit(kind, &target)?)?;
    } else {
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let content = fs::read_to_string(source)?;
        let content = if matches!(kind, ItemKind::Agent | ItemKind::OutputStyle) { rename_in_frontmatter(&content, new_name) } else { content };
        fs::write(&target, content)?;
    }
    if remove_source {
        delete(roots, kind, source)?;
    }
    Ok(target)
}

#[cfg(test)]
#[path = "../../tests/unit/toolkit/edit.rs"]
mod tests;
