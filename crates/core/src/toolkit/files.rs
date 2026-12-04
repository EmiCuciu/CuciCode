use std::fs;
use std::path::Path;

use serde_json::{json, Map, Value};
use walkdir::WalkDir;

use super::frontmatter;
use super::model::{ItemKind, ItemScope, ToolkitItem};

const MAX_FILE_BYTES: u64 = 1024 * 1024;
const MAX_DEPTH: usize = 6;

pub struct Root<'a> {
    /// A `.claude`-style directory, or a plugin's root directory.
    pub dir: &'a Path,
    /// The directory `relative_path` is measured from.
    pub base: &'a Path,
    pub scope: ItemScope,
    pub plugin: Option<&'a str>,
}

fn relative(path: &Path, base: &Path) -> String {
    path.strip_prefix(base).unwrap_or(path).to_string_lossy().replace('\\', "/")
}

fn text_field(frontmatter: &Map<String, Value>, key: &str) -> Option<String> {
    frontmatter.get(key).and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned)
}

fn first_line(body: &str) -> Option<String> {
    body.lines()
        .map(|line| line.trim().trim_start_matches('#').trim())
        .find(|line| !line.is_empty())
        .map(|line| line.chars().take(160).collect())
}

fn command_name(file: &Path, commands_dir: &Path) -> String {
    relative(&file.with_extension(""), commands_dir).replace('/', ":")
}

pub fn item_from_file(kind: ItemKind, file: &Path, root: &Root, name_base: &Path) -> Option<ToolkitItem> {
    let metadata = fs::metadata(file).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_FILE_BYTES {
        return None;
    }
    let text = fs::read_to_string(file).ok()?;
    let document = frontmatter::parse(&text);
    let stem = file.file_stem()?.to_string_lossy().into_owned();
    let declared = text_field(&document.frontmatter, "name");
    let local_name = match kind {
        ItemKind::Skill => file.parent()?.file_name()?.to_string_lossy().into_owned(),
        ItemKind::Command => command_name(file, name_base),
        ItemKind::Rule => relative(file, name_base),
        ItemKind::Agent | ItemKind::OutputStyle => declared.clone().unwrap_or(stem),
        ItemKind::Hook | ItemKind::Mcp => return None,
    };
    let name = match (root.plugin, kind) {
        (Some(plugin), ItemKind::Agent | ItemKind::Skill | ItemKind::Command) => format!("{plugin}:{local_name}"),
        _ => local_name,
    };
    let description = text_field(&document.frontmatter, "description").or_else(|| match kind {
        ItemKind::Rule | ItemKind::Command => first_line(&document.body),
        _ => None,
    });
    let path = file.display().to_string();
    Some(ToolkitItem {
        id: format!("{}:{path}", kind.label()),
        kind,
        scope: root.scope,
        name,
        description,
        model: text_field(&document.frontmatter, "model"),
        relative_path: relative(file, root.base),
        path,
        plugin: root.plugin.map(str::to_owned),
        detail: Map::from_iter([("bodyLength".to_owned(), json!(document.body.len()))]),
        frontmatter: document.frontmatter,
        editable: !matches!(root.scope, ItemScope::Managed | ItemScope::Plugin),
        problem: document.error,
        conflict: None,
    })
}

fn markdown_files(dir: &Path) -> impl Iterator<Item = walkdir::DirEntry> {
    WalkDir::new(dir)
        .max_depth(MAX_DEPTH)
        .sort_by_file_name()
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
        .filter(|entry| entry.path().extension().is_some_and(|extension| extension.eq_ignore_ascii_case("md")))
}

/// Scans one `.claude`-style directory (or plugin root) for file-based items.
pub fn scan_root(root: &Root) -> Vec<ToolkitItem> {
    let mut items = Vec::new();
    for kind in [ItemKind::Agent, ItemKind::Command, ItemKind::OutputStyle, ItemKind::Rule] {
        if kind == ItemKind::Rule && root.plugin.is_some() {
            continue;
        }
        let Some(folder) = kind.folder() else { continue };
        let dir = root.dir.join(folder);
        let name_base = if kind == ItemKind::Rule { root.dir } else { dir.as_path() };
        items.extend(markdown_files(&dir).filter_map(|entry| item_from_file(kind, entry.path(), root, name_base)));
    }
    let skills = root.dir.join("skills");
    items.extend(
        markdown_files(&skills)
            .filter(|entry| entry.file_name() == "SKILL.md")
            .filter_map(|entry| item_from_file(ItemKind::Skill, entry.path(), root, &skills)),
    );
    items
}

/// A standalone memory file such as `CLAUDE.md` or `CLAUDE.local.md`.
pub fn memory_file(file: &Path, base: &Path, scope: ItemScope) -> Option<ToolkitItem> {
    let root = Root { dir: base, base, scope, plugin: None };
    item_from_file(ItemKind::Rule, file, &root, base)
}

#[cfg(test)]
#[path = "../../tests/unit/toolkit/files.rs"]
mod tests;
