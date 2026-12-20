use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::error::{AppError, AppResult};
use crate::jsonfile::{read_optional, write_atomic};
use crate::paths::{claude_config_dir, CUCICODE_DIR};

pub const SETTINGS_VERSION: u64 = 1;
const LOCAL_IGNORE_ENTRY: &str = ".claude/cucicode/*.local.json";
const RESERVED_USER_KEYS: [&str; 3] = ["version", "projects", "secretNames"];

/// A kind of chat timeline event the user can hide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum EventCategory {
    Message,
    Thinking,
    Tool,
    Subagent,
    Skill,
    Mcp,
    Hook,
    Permission,
    Compaction,
    System,
    Result,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ProjectUiSettings {
    pub hidden_categories: Vec<EventCategory>,
}

pub fn user_settings_path() -> AppResult<PathBuf> {
    Ok(claude_config_dir()?.join(CUCICODE_DIR).join("settings.json"))
}

pub fn project_local_settings_path(project_path: &Path) -> PathBuf {
    project_path.join(".claude").join(CUCICODE_DIR).join("settings.local.json")
}

pub fn project_shared_settings_path(project_path: &Path) -> PathBuf {
    project_path.join(".claude").join(CUCICODE_DIR).join("settings.json")
}

pub fn pipeline_state_path(project_path: &Path) -> PathBuf {
    project_path.join(".claude").join(CUCICODE_DIR).join("pipeline.local.json")
}

/// The project's shared and personal CuciCode settings, as stored.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
pub struct ProjectSettings {
    pub shared: Map<String, Value>,
    pub local: Map<String, Value>,
}

pub fn read_project_settings(project_path: &Path) -> AppResult<ProjectSettings> {
    Ok(ProjectSettings { shared: load_document(&project_shared_settings_path(project_path))?, local: load_document(&project_local_settings_path(project_path))? })
}

/// Sets or removes one top-level section (for example "pipeline" or "git") in the shared or personal file.
pub fn set_project_setting(project_path: &Path, local: bool, key: &str, value: Option<Value>) -> AppResult<()> {
    if key.is_empty() || key == "version" {
        return Err(AppError::Invalid("a settings section name is required".into()));
    }
    let path = if local { project_local_settings_path(project_path) } else { project_shared_settings_path(project_path) };
    let mut document = load_document(&path)?;
    match value {
        Some(value) => {
            document.insert(key.to_owned(), value);
        }
        None => {
            document.shift_remove(key);
        }
    }
    save_document(&path, document)?;
    if local {
        ensure_git_ignored(project_path)?;
    }
    Ok(())
}

/// Looks a value up by path, preferring the personal file over the shared one.
pub fn effective_setting(settings: &ProjectSettings, path: &[&str]) -> Option<Value> {
    let lookup = |document: &Map<String, Value>| {
        let mut current = document.get(*path.first()?)?;
        for key in &path[1..] {
            current = current.get(key)?;
        }
        Some(current.clone())
    };
    lookup(&settings.local).or_else(|| lookup(&settings.shared))
}

/// Returns the app-wide sections of the user-level file, leaving out the keys owned by other modules.
pub fn read_user_settings(path: &Path) -> AppResult<Map<String, Value>> {
    let mut document = load_document(path)?;
    document.retain(|key, _| !RESERVED_USER_KEYS.contains(&key.as_str()));
    Ok(document)
}

/// Writes one app-wide section into the user-level file, reloading it first so every other key stays as stored.
pub fn set_user_setting(path: &Path, key: &str, value: Value) -> AppResult<()> {
    if key.is_empty() || RESERVED_USER_KEYS.contains(&key) {
        return Err(AppError::Invalid(format!("\"{key}\" cannot be written as an app setting")));
    }
    let mut document = load_document(path)?;
    document.insert(key.to_owned(), value);
    save_document(path, document)
}

const CHAT_PROVIDER_SECTION: &str = "chatProvider";
const PROVIDER_KEY: &str = "provider";
const MODEL_KEY: &str = "model";

/// Who runs a project's new chats (`claude` or `opencode`) and the OpenCode model picked last; `None` is not chosen yet.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChatProviderChoice {
    pub provider: Option<String>,
    pub model: Option<String>,
}

/// The chat provider chosen for a project, from the personal settings file, which is never committed.
pub fn read_chat_provider(project_path: &Path) -> AppResult<ChatProviderChoice> {
    let document = load_document(&project_local_settings_path(project_path))?;
    let section = document.get(CHAT_PROVIDER_SECTION);
    let text = |key: &str| section.and_then(|section| section.get(key)).and_then(Value::as_str).filter(|value| !value.is_empty()).map(str::to_owned);
    Ok(ChatProviderChoice { provider: text(PROVIDER_KEY), model: text(MODEL_KEY) })
}

/// Stores the chat provider chosen for a project in its personal settings file.
pub fn write_chat_provider(project_path: &Path, choice: &ChatProviderChoice) -> AppResult<()> {
    let mut section = Map::new();
    if let Some(provider) = &choice.provider {
        section.insert(PROVIDER_KEY.to_owned(), json!(provider));
    }
    if let Some(model) = &choice.model {
        section.insert(MODEL_KEY.to_owned(), json!(model));
    }
    set_project_setting(project_path, true, CHAT_PROVIDER_SECTION, Some(Value::Object(section)))
}

const PIPELINE_MODELS_SECTION: &str = "pipelineModels";
const CHAT_DEFAULT_SECTION: &str = "chatDefault";
const OPENCODE_MODELS_SECTION: &str = "opencodeModels";

/// A provider (`claude` or `opencode`) and one of its models; no model leaves the choice to the provider, or for a
/// pipeline on Claude Code, to the plugin's stages and agents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ModelPick {
    pub provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// A model an OpenCode session offered, as its model picker lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OpenCodeModel {
    pub value: String,
    pub name: String,
}

const PICK_KEY_SEPARATOR: char = '|';

impl ModelPick {
    /// One string for a picker's value: the provider and the model, apart by `|`, which no model name holds.
    pub fn key(&self) -> String {
        format!("{}{PICK_KEY_SEPARATOR}{}", self.provider, self.model.as_deref().unwrap_or_default())
    }

    /// The pick a picker's value stands for; `None` for an empty or malformed value.
    pub fn from_key(key: &str) -> Option<Self> {
        let (provider, model) = key.split_once(PICK_KEY_SEPARATOR)?;
        (!provider.is_empty()).then(|| Self { provider: provider.to_owned(), model: (!model.is_empty()).then(|| model.to_owned()) })
    }
}

/// A model a picker offers: the pick it stands for and the name it shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ModelEntry {
    pub pick: ModelPick,
    pub key: String,
    pub name: String,
}

/// The models of one provider, under one heading.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ModelGroup {
    pub label: String,
    pub models: Vec<ModelEntry>,
}

fn pick_of(value: &Value) -> Option<ModelPick> {
    serde_json::from_value::<ModelPick>(value.clone()).ok().filter(|pick| !pick.provider.is_empty())
}

fn set_or_remove_user_section(path: &Path, key: &str, value: Option<Value>) -> AppResult<()> {
    let mut document = load_document(path)?;
    match value {
        Some(value) => {
            document.insert(key.to_owned(), value);
        }
        None => {
            document.shift_remove(key);
        }
    }
    save_document(path, document)
}

/// The model each pipeline runs with, by pipeline name, from the user-level file; a pipeline missing here runs as its
/// plugin and the project's chat provider decide.
pub fn read_pipeline_models(path: &Path) -> AppResult<std::collections::BTreeMap<String, ModelPick>> {
    let document = load_document(path)?;
    Ok(document
        .get(PIPELINE_MODELS_SECTION)
        .and_then(Value::as_object)
        .map(|section| section.iter().filter_map(|(name, value)| pick_of(value).map(|pick| (name.clone(), pick))).collect())
        .unwrap_or_default())
}

/// The model one pipeline runs with, if one is set.
pub fn read_pipeline_model(path: &Path, pipeline: &str) -> AppResult<Option<ModelPick>> {
    Ok(read_pipeline_models(path)?.remove(pipeline))
}

/// Sets (or with `None` clears) the model a pipeline runs with, keeping the other pipelines' choices.
pub fn write_pipeline_model(path: &Path, pipeline: &str, pick: Option<&ModelPick>) -> AppResult<()> {
    if pipeline.trim().is_empty() {
        return Err(AppError::Invalid("a pipeline name is required".into()));
    }
    let mut document = load_document(path)?;
    let mut section = document.get(PIPELINE_MODELS_SECTION).and_then(Value::as_object).cloned().unwrap_or_default();
    match pick {
        Some(pick) => {
            section.insert(pipeline.to_owned(), json!(pick));
        }
        None => {
            section.shift_remove(pipeline);
        }
    }
    if section.is_empty() {
        document.shift_remove(PIPELINE_MODELS_SECTION);
    } else {
        document.insert(PIPELINE_MODELS_SECTION.to_owned(), Value::Object(section));
    }
    save_document(path, document)
}

/// The provider and model new chats start with when their project has not chosen one; `None` is Claude Code with its own model setting.
pub fn read_chat_default(path: &Path) -> AppResult<Option<ModelPick>> {
    Ok(load_document(path)?.get(CHAT_DEFAULT_SECTION).and_then(pick_of))
}

/// Sets (or with `None` clears) the provider and model new chats start with.
pub fn write_chat_default(path: &Path, pick: Option<&ModelPick>) -> AppResult<()> {
    set_or_remove_user_section(path, CHAT_DEFAULT_SECTION, pick.map(|pick| json!(pick)))
}

/// The models the last OpenCode session offered, so settings can list them without starting OpenCode.
pub fn read_opencode_models(path: &Path) -> AppResult<Vec<OpenCodeModel>> {
    Ok(load_document(path)?.get(OPENCODE_MODELS_SECTION).and_then(|value| serde_json::from_value::<Vec<OpenCodeModel>>(value.clone()).ok()).unwrap_or_default())
}

/// Keeps the models an OpenCode session offered; nothing is written when they did not change.
pub fn write_opencode_models(path: &Path, models: &[OpenCodeModel]) -> AppResult<()> {
    if models.is_empty() || read_opencode_models(path)? == models {
        return Ok(());
    }
    set_or_remove_user_section(path, OPENCODE_MODELS_SECTION, Some(json!(models)))
}

pub fn read_pipeline_state(project_path: &Path) -> AppResult<Value> {
    Ok(Value::Object(load_document(&pipeline_state_path(project_path))?))
}

pub fn write_pipeline_state(project_path: &Path, state: Value) -> AppResult<()> {
    let Value::Object(document) = state else {
        return Err(AppError::Invalid("pipeline state must be a JSON object".into()));
    };
    save_document(&pipeline_state_path(project_path), document)?;
    ensure_git_ignored(project_path)
}

/// Reads a CuciCode settings file as a JSON object, rejecting files written by a newer version.
pub fn load_document(path: &Path) -> AppResult<Map<String, Value>> {
    let document = match read_optional(path)? {
        None => Map::new(),
        Some(Value::Object(object)) => object,
        Some(_) => return Err(AppError::Invalid(format!("{} must contain a JSON object", path.display()))),
    };
    let version = document.get("version").and_then(Value::as_u64).unwrap_or(SETTINGS_VERSION);
    if version > SETTINGS_VERSION {
        return Err(AppError::Invalid(format!("{} was written by a newer CuciCode (version {version}); this build understands version {SETTINGS_VERSION}", path.display())));
    }
    Ok(document)
}

pub fn save_document(path: &Path, mut document: Map<String, Value>) -> AppResult<()> {
    document.insert("version".into(), json!(SETTINGS_VERSION));
    write_atomic(path, &Value::Object(document))
}

pub fn read_project_ui(project_path: &Path) -> AppResult<ProjectUiSettings> {
    let document = load_document(&project_local_settings_path(project_path))?;
    let hidden_categories = document
        .get("timeline")
        .and_then(|timeline| timeline.get("hiddenCategories"))
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|item| EventCategory::deserialize(item).ok()).collect())
        .unwrap_or_default();
    Ok(ProjectUiSettings { hidden_categories })
}

pub fn write_project_ui(project_path: &Path, settings: &ProjectUiSettings) -> AppResult<()> {
    let path = project_local_settings_path(project_path);
    let mut document = load_document(&path)?;
    let timeline = document.entry("timeline").or_insert_with(|| json!({}));
    if !timeline.is_object() {
        *timeline = json!({});
    }
    timeline["hiddenCategories"] = json!(settings.hidden_categories);
    save_document(&path, document)?;
    ensure_git_ignored(project_path)
}

fn ensure_git_ignored(project_path: &Path) -> AppResult<()> {
    if !project_path.join(".git").exists() {
        return Ok(());
    }
    let gitignore = project_path.join(".gitignore");
    let existing = fs::read_to_string(&gitignore).unwrap_or_default();
    if existing.lines().any(|line| line.trim() == LOCAL_IGNORE_ENTRY) {
        return Ok(());
    }
    let separator = if existing.is_empty() || existing.ends_with('\n') { "" } else { "\n" };
    fs::write(&gitignore, format!("{existing}{separator}{LOCAL_IGNORE_ENTRY}\n"))?;
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/settings/cucicode.rs"]
mod tests;
