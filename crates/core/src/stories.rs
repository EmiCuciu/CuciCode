use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Map, Value};

use crate::error::{AppError, AppResult};
use crate::git_ops::worktree_path;
use crate::toolkit::frontmatter;

const DEFAULT_FOLDER: &str = "Stories";
const ARCHIVE: &str = "archive";

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Story {
    pub id: String,
    pub feature: String,
    pub title: String,
    pub status: String,
    pub acceptance_criteria: Vec<String>,
    pub owned_files: Vec<String>,
    pub depends_on: Vec<String>,
    pub worker: Option<String>,
    pub branch: Option<String>,
    pub review: Option<String>,
    pub path: String,
    pub archived: bool,
    pub body: String,
    /// The status in the story's own worktree, when a worker has changed it there.
    pub worktree_status: Option<String>,
    pub problem: Option<String>,
}

/// Where stories are kept. The pipeline talks only to this trait, so another
/// target (for example Linear through its MCP server) can be added beside the folder.
pub trait StoriesTarget {
    fn list(&self) -> AppResult<Vec<Story>>;
    fn set_field(&self, id: &str, key: &str, value: Option<&str>) -> AppResult<()>;
    fn archive(&self, id: &str) -> AppResult<PathBuf>;
}

fn text(fields: &Map<String, Value>, key: &str) -> Option<String> {
    match fields.get(key)? {
        Value::String(value) if !value.trim().is_empty() => Some(value.trim().to_owned()),
        Value::Number(value) => Some(value.to_string()),
        _ => None,
    }
}

fn list(fields: &Map<String, Value>, key: &str) -> Vec<String> {
    match fields.get(key) {
        Some(Value::Array(items)) => items.iter().filter_map(|item| item.as_str().map(str::to_owned)).collect(),
        Some(Value::String(item)) if !item.trim().is_empty() => vec![item.trim().to_owned()],
        _ => Vec::new(),
    }
}

fn id_from_file_name(path: &Path) -> String {
    let stem = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    let mut parts = stem.splitn(3, '-');
    match (parts.next(), parts.next()) {
        (Some(prefix), Some(number)) if number.chars().all(|c| c.is_ascii_digit()) && !number.is_empty() => format!("{prefix}-{number}"),
        _ => stem,
    }
}

pub fn parse_story(path: &Path, content: &str, archived: bool) -> Story {
    let document = frontmatter::parse(content);
    let fields = &document.frontmatter;
    let id = text(fields, "id").unwrap_or_else(|| id_from_file_name(path));
    Story {
        feature: text(fields, "feature").unwrap_or_default(),
        title: text(fields, "title").unwrap_or_else(|| id.clone()),
        status: text(fields, "status").unwrap_or_else(|| "todo".into()),
        acceptance_criteria: list(fields, "acceptance_criteria"),
        owned_files: list(fields, "owned_files"),
        depends_on: list(fields, "depends_on"),
        worker: text(fields, "worker"),
        branch: text(fields, "branch"),
        review: text(fields, "review"),
        path: path.display().to_string(),
        archived,
        body: document.body,
        worktree_status: None,
        problem: document.error,
        id,
    }
}

/// Sets one scalar key in the frontmatter, leaving every other line as it was.
pub fn update_frontmatter(content: &str, key: &str, value: Option<&str>) -> String {
    let line_ending = if content.contains("\r\n") { "\r\n" } else { "\n" };
    let rendered = format!("{key}: {}", value.unwrap_or("null"));
    let lines: Vec<&str> = content.lines().collect();
    let has_frontmatter = lines.first().is_some_and(|line| line.trim_end() == "---");
    let close = if has_frontmatter { lines.iter().skip(1).position(|line| line.trim_end() == "---").map(|index| index + 1) } else { None };
    let Some(close) = close else {
        return format!("---{line_ending}{rendered}{line_ending}---{line_ending}{content}");
    };
    let prefix = format!("{key}:");
    let mut output: Vec<String> = Vec::with_capacity(lines.len() + 1);
    let mut replaced = false;
    for (index, line) in lines.iter().enumerate() {
        if index > 0 && index < close && !replaced && line.starts_with(&prefix) {
            output.push(rendered.clone());
            replaced = true;
        } else {
            if index == close && !replaced {
                output.push(rendered.clone());
            }
            output.push((*line).to_owned());
        }
    }
    let mut result = output.join(line_ending);
    if content.ends_with('\n') {
        result.push_str(line_ending);
    }
    result
}

/// The parts of a story a person writes; the rest of its frontmatter is set by the pipeline.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NewStory {
    pub title: String,
    pub feature: String,
    pub acceptance_criteria: Vec<String>,
    pub owned_files: Vec<String>,
    pub body: String,
}

const DEFAULT_ID_PREFIX: &str = "S";
const ID_DIGITS: usize = 3;
const SLUG_MAX_CHARS: usize = 40;

fn slug(title: &str) -> String {
    let mut slug = String::new();
    for character in title.chars() {
        if character.is_ascii_alphanumeric() {
            slug.push(character.to_ascii_lowercase());
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    slug.truncate(SLUG_MAX_CHARS);
    slug.trim_end_matches('-').to_owned()
}

fn next_id(stories: &[Story]) -> String {
    let split = |id: &str| id.rsplit_once('-').and_then(|(prefix, number)| number.parse::<u64>().ok().map(|number| (prefix.to_owned(), number)));
    let prefix = stories.iter().find_map(|story| split(&story.id).map(|(prefix, _)| prefix)).unwrap_or_else(|| DEFAULT_ID_PREFIX.to_owned());
    let highest = stories.iter().filter_map(|story| split(&story.id)).filter(|(existing, _)| *existing == prefix).map(|(_, number)| number).max().unwrap_or(0);
    format!("{prefix}-{:0width$}", highest + 1, width = ID_DIGITS)
}

fn render_story(fields: &Map<String, Value>, body: &str) -> String {
    let mut text = String::from("---\n");
    for (key, value) in fields {
        text.push_str(&format!("{key}: {value}\n"));
    }
    text.push_str("---\n\n");
    text.push_str(body.trim());
    text.push('\n');
    text
}

fn apply_draft(fields: &mut Map<String, Value>, draft: &NewStory) {
    fields.insert("title".into(), Value::String(draft.title.trim().to_owned()));
    fields.insert("feature".into(), Value::String(draft.feature.trim().to_owned()));
    fields.insert("acceptance_criteria".into(), Value::Array(draft.acceptance_criteria.iter().map(|item| Value::String(item.trim().to_owned())).collect()));
    fields.insert("owned_files".into(), Value::Array(draft.owned_files.iter().map(|item| Value::String(item.trim().to_owned())).collect()));
}

fn check_draft(draft: &NewStory) -> AppResult<()> {
    if draft.title.trim().is_empty() {
        return Err(AppError::Invalid("a story needs a title".into()));
    }
    Ok(())
}

pub struct FolderTarget {
    project: PathBuf,
    folder: PathBuf,
}

impl FolderTarget {
    pub fn new(project: &Path, folder: Option<&str>) -> AppResult<Self> {
        let name = folder.map(str::trim).filter(|name| !name.is_empty()).unwrap_or(DEFAULT_FOLDER);
        let relative = Path::new(name);
        if relative.is_absolute() || relative.components().any(|component| !matches!(component, std::path::Component::Normal(_))) {
            return Err(AppError::Invalid(format!("the stories folder \"{name}\" must be a folder inside the project")));
        }
        Ok(Self { project: project.to_path_buf(), folder: project.join(relative) })
    }

    /// The stories folder relative to the project, with forward slashes, for git commands.
    pub fn folder_name(&self) -> String {
        self.folder.strip_prefix(&self.project).unwrap_or(&self.folder).to_string_lossy().replace('\\', "/")
    }

    fn read_dir(&self, dir: &Path, archived: bool) -> Vec<Story> {
        let Ok(entries) = fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut files: Vec<PathBuf> =
            entries.filter_map(Result::ok).map(|entry| entry.path()).filter(|path| path.is_file() && path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("md"))).collect();
        files.sort();
        files.iter().filter_map(|path| fs::read_to_string(path).ok().map(|content| parse_story(path, &content, archived))).collect()
    }

    pub fn find(&self, id: &str) -> AppResult<Story> {
        self.read_dir(&self.folder, false).into_iter().find(|story| story.id == id).ok_or_else(|| AppError::Invalid(format!("story {id} was not found in {}", self.folder.display())))
    }

    /// Writes a new story as `todo` into the stories folder, numbered after the stories already there.
    pub fn create(&self, draft: &NewStory) -> AppResult<Story> {
        check_draft(draft)?;
        let existing = self.list()?;
        let id = next_id(&existing);
        let mut fields = Map::new();
        fields.insert("id".into(), Value::String(id.clone()));
        fields.insert("status".into(), Value::String("todo".into()));
        apply_draft(&mut fields, draft);
        fields.insert("depends_on".into(), Value::Array(Vec::new()));
        for key in ["worker", "branch", "review"] {
            fields.insert(key.into(), Value::Null);
        }
        fs::create_dir_all(&self.folder)?;
        let name = match slug(&draft.title) {
            title if title.is_empty() => format!("{id}.md"),
            title => format!("{id}-{title}.md"),
        };
        let path = self.folder.join(name);
        fs::write(&path, render_story(&fields, &draft.body))?;
        self.find(&id)
    }

    /// Replaces a story's title, feature, criteria, owned files and body; every other frontmatter key stays as it was.
    pub fn update(&self, id: &str, draft: &NewStory) -> AppResult<Story> {
        check_draft(draft)?;
        let story = self.find(id)?;
        let content = fs::read_to_string(&story.path)?;
        let mut fields = frontmatter::parse(&content).frontmatter;
        apply_draft(&mut fields, draft);
        fs::write(&story.path, render_story(&fields, &draft.body))?;
        self.find(id)
    }

    fn worktree_status(&self, story: &Story) -> Option<String> {
        let relative = Path::new(&story.path).strip_prefix(&self.project).ok()?;
        let copy = worktree_path(&self.project, &story.id).join(relative);
        let content = fs::read_to_string(copy).ok()?;
        let status = parse_story(Path::new(&story.path), &content, false).status;
        (status != story.status).then_some(status)
    }
}

impl StoriesTarget for FolderTarget {
    fn list(&self) -> AppResult<Vec<Story>> {
        let mut stories = self.read_dir(&self.folder, false);
        for story in &mut stories {
            story.worktree_status = self.worktree_status(story);
        }
        stories.extend(self.read_dir(&self.folder.join(ARCHIVE), true));
        Ok(stories)
    }

    fn set_field(&self, id: &str, key: &str, value: Option<&str>) -> AppResult<()> {
        const EDITABLE: &[&str] = &["status", "worker", "branch", "review"];
        if !EDITABLE.contains(&key) {
            return Err(AppError::Invalid(format!("\"{key}\" cannot be changed here; edit the story file instead")));
        }
        if value.is_some_and(|value| value.contains(['\n', '\r', ':', '#'])) {
            return Err(AppError::Invalid("the value must be a single plain word".into()));
        }
        let story = self.find(id)?;
        let content = fs::read_to_string(&story.path)?;
        fs::write(&story.path, update_frontmatter(&content, key, value))?;
        Ok(())
    }

    fn archive(&self, id: &str) -> AppResult<PathBuf> {
        let story = self.find(id)?;
        let source = PathBuf::from(&story.path);
        let content = fs::read_to_string(&source)?;
        let archive = self.folder.join(ARCHIVE);
        fs::create_dir_all(&archive)?;
        let target = archive.join(source.file_name().unwrap_or_default());
        fs::write(&target, update_frontmatter(&content, "status", Some("done")))?;
        fs::remove_file(&source)?;
        Ok(target)
    }
}

#[cfg(test)]
#[path = "../tests/unit/stories.rs"]
mod tests;
