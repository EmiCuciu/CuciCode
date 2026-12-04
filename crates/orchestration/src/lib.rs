//! The team plugin's side of a project: its `orchestration.json` manifest, settings, keys, repos and the context a chat or pipeline gets.

pub mod manifest;
pub mod shim;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{json, Map, Value};
use yaml_rust2::YamlLoader;

use cucicode_core::error::{AppError, AppResult};
use cucicode_core::jsonfile::read_optional;
use cucicode_core::settings::cucicode::{effective_setting, read_project_settings, read_user_settings, set_project_setting, user_settings_path};
use cucicode_core::toolkit::frontmatter::yaml_to_json;
use manifest::{active_settings, reserved_env, setting_value, Manifest, SettingValue, MANIFEST_FILE};

const SECTION: &str = "orchestration";
const REPOS_SECTION: &str = "orchestrationRepos";
const EXCLUDED_KEY: &str = "excluded";
const ADDED_KEY: &str = "added";
const PLUGIN_PATH_KEY: &str = "pluginPath";
const MODE_ENV: &str = "ORCH_MODE";
const DEFAULT_MODE: &str = "normal";
const REPO_SEARCH_DEPTH: usize = 2;
const SKIPPED_FOLDERS: [&str; 7] = ["node_modules", "dist", "build", "target", "out", ".idea", ".vscode"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum PluginSource {
    Installed,
    Folder,
}

/// The plugin CuciCode orchestrates for a project: an enabled, installed plugin that ships
/// `orchestration.json`, or a folder chosen in the app settings for working on a plugin.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Located {
    pub name: String,
    pub version: Option<String>,
    pub path: PathBuf,
    pub source: PluginSource,
    pub load_explicitly: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RepoState {
    pub path: PathBuf,
    pub name: String,
    pub onboarded: bool,
    pub components: Vec<String>,
    pub git: bool,
    pub included: bool,
    pub added: bool,
    pub stacks: Vec<String>,
    pub base: Option<String>,
    pub protected: Vec<String>,
    pub hotfix_base: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PipelineSource {
    pub file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub definition: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub error: Option<String>,
}

/// What the sidecar gets with every orchestration request. Built here so plugin keys never pass through the UI.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SidecarContext {
    pub plugin_name: String,
    pub plugin_path: String,
    pub load_explicitly: bool,
    pub env: HashMap<String, String>,
    pub context: String,
    pub repos: Vec<String>,
    pub mode: String,
    pub pipelines: Vec<PipelineSource>,
}

/// Everything the UI shows about a project's orchestration plugin; key values are never included.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OrchestrationView {
    pub plugin: Located,
    pub manifest: Manifest,
    pub repos: Vec<RepoState>,
    pub values: BTreeMap<String, SettingValue>,
    pub secrets_set: Vec<String>,
    pub mode: String,
}

fn plugin_name(path: &Path) -> String {
    read_optional(&path.join(".claude-plugin").join("plugin.json"))
        .ok()
        .flatten()
        .and_then(|manifest| manifest.get("name").and_then(Value::as_str).map(str::to_owned))
        .unwrap_or_else(|| path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default())
}

fn plugin_version(path: &Path) -> Option<String> {
    read_optional(&path.join(".claude-plugin").join("plugin.json")).ok().flatten()?.get("version")?.as_str().map(str::to_owned)
}

fn same_path(left: &Path, right: &Path) -> bool {
    let normalize = |path: &Path| path.to_string_lossy().replace('\\', "/").trim_end_matches('/').to_lowercase();
    normalize(left) == normalize(right)
}

/// The plugin folder chosen in the app settings, for working on a plugin; None means "use the installed one".
pub fn folder_override() -> AppResult<Option<PathBuf>> {
    let settings = read_user_settings(&user_settings_path()?)?;
    Ok(settings.get(SECTION).and_then(|section| section.get(PLUGIN_PATH_KEY)).and_then(Value::as_str).filter(|path| !path.trim().is_empty()).map(PathBuf::from))
}

pub fn set_folder_override(path: Option<&Path>) -> AppResult<()> {
    if let Some(path) = path {
        if !path.join(MANIFEST_FILE).is_file() {
            return Err(AppError::Invalid(format!("{} has no {MANIFEST_FILE}: choose the plugin folder itself", path.display())));
        }
    }
    let file = user_settings_path()?;
    let mut section = read_user_settings(&file)?.get(SECTION).and_then(Value::as_object).cloned().unwrap_or_default();
    match path {
        Some(path) => section.insert(PLUGIN_PATH_KEY.into(), json!(path.display().to_string())),
        None => section.shift_remove(PLUGIN_PATH_KEY),
    };
    cucicode_core::settings::cucicode::set_user_setting(&file, SECTION, Value::Object(section))
}

/// Finds the orchestration plugin for a project.
pub fn locate(project: Option<&Path>) -> AppResult<Option<Located>> {
    let enabled = cucicode_core::toolkit::enabled_plugins(project)?;
    if let Some(folder) = folder_override()?.filter(|folder| folder.join(MANIFEST_FILE).is_file()) {
        let installed = enabled.iter().any(|plugin| same_path(Path::new(&plugin.path), &folder));
        return Ok(Some(Located { name: plugin_name(&folder), version: plugin_version(&folder), source: PluginSource::Folder, load_explicitly: !installed, path: folder }));
    }
    Ok(enabled.into_iter().find(|plugin| Path::new(&plugin.path).join(MANIFEST_FILE).is_file()).map(|plugin| {
        let path = PathBuf::from(&plugin.path);
        Located { name: plugin.name, version: plugin.version, source: PluginSource::Installed, load_explicitly: false, path }
    }))
}

fn is_repo(folder: &Path) -> bool {
    folder.join(".git").exists()
}

fn repos_below(folder: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    if is_repo(folder) {
        found.push(folder.to_path_buf());
        return;
    }
    if depth == 0 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    let mut children: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            !name.starts_with('.') && !SKIPPED_FOLDERS.contains(&name.as_str())
        })
        .map(|entry| entry.path())
        .collect();
    children.sort();
    for child in children {
        repos_below(&child, depth - 1, found);
    }
}

/// The git repos inside a project folder: the folder itself, or the repos inside it for a multi-repo product folder.
pub fn discovered_repos(project: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    repos_below(project, REPO_SEARCH_DEPTH, &mut found);
    found
}

/// Top-level folders of a product folder that hold no git repo, so the user sees what pipelines can't work in.
fn folders_without_git(project: &Path, repos: &[PathBuf]) -> Vec<PathBuf> {
    if is_repo(project) {
        return Vec::new();
    }
    let Ok(entries) = std::fs::read_dir(project) else { return Vec::new() };
    let mut folders: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            !name.starts_with('.') && !SKIPPED_FOLDERS.contains(&name.as_str())
        })
        .map(|entry| entry.path())
        .filter(|folder| !repos.iter().any(|repo| repo.starts_with(folder)))
        .collect();
    folders.sort();
    folders
}

/// Which repos the user removed from a project or added to it (personal, not committed).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RepoChoice {
    pub excluded: Vec<PathBuf>,
    pub added: Vec<PathBuf>,
}

fn path_list(section: Option<&Value>, key: &str) -> Vec<PathBuf> {
    section.and_then(|value| value.get(key)).and_then(Value::as_array).map(|items| items.iter().filter_map(Value::as_str).map(PathBuf::from).collect()).unwrap_or_default()
}

pub fn repo_choice(project: &Path) -> AppResult<RepoChoice> {
    let settings = read_project_settings(project)?;
    let section = effective_setting(&settings, &[REPOS_SECTION]);
    Ok(RepoChoice { excluded: path_list(section.as_ref(), EXCLUDED_KEY), added: path_list(section.as_ref(), ADDED_KEY) })
}

fn save_repo_choice(project: &Path, choice: &RepoChoice) -> AppResult<()> {
    let list = |paths: &[PathBuf]| Value::Array(paths.iter().map(|path| Value::String(path.display().to_string())).collect());
    let empty = choice.excluded.is_empty() && choice.added.is_empty();
    set_project_setting(project, true, REPOS_SECTION, (!empty).then(|| json!({ EXCLUDED_KEY: list(&choice.excluded), ADDED_KEY: list(&choice.added) })))
}

fn contains_path(paths: &[PathBuf], path: &Path) -> bool {
    paths.iter().any(|known| same_path(known, path))
}

/// The repos pipelines and sessions work in: the ones found in the folder and the ones added, minus the ones removed.
pub fn repos(project: &Path) -> Vec<PathBuf> {
    let choice = repo_choice(project).unwrap_or_default();
    let mut selected: Vec<PathBuf> = discovered_repos(project).into_iter().filter(|repo| !contains_path(&choice.excluded, repo)).collect();
    for added in choice.added.iter().filter(|added| is_repo(added) && !contains_path(&choice.excluded, added)) {
        if !contains_path(&selected, added) {
            selected.push(added.clone());
        }
    }
    selected
}

/// Includes or removes a folder from the project's repos. An added folder that is removed is forgotten.
pub fn set_repo_included(project: &Path, repo: &Path, included: bool) -> AppResult<()> {
    let mut choice = repo_choice(project)?;
    choice.excluded.retain(|known| !same_path(known, repo));
    if !included {
        if contains_path(&choice.added, repo) {
            choice.added.retain(|known| !same_path(known, repo));
        } else {
            choice.excluded.push(repo.to_path_buf());
        }
    }
    save_repo_choice(project, &choice)
}

/// Adds a git repo from anywhere on disk to the project's repos.
pub fn add_repo(project: &Path, repo: &Path) -> AppResult<()> {
    if !is_repo(repo) {
        return Err(AppError::Invalid(format!("{} is not a git repository", repo.display())));
    }
    let mut choice = repo_choice(project)?;
    choice.excluded.retain(|known| !same_path(known, repo));
    if !contains_path(&discovered_repos(project), repo) && !contains_path(&choice.added, repo) {
        choice.added.push(repo.to_path_buf());
    }
    save_repo_choice(project, &choice)
}

fn texts(value: Option<&Value>) -> Vec<String> {
    value.and_then(Value::as_array).map(|items| items.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default()
}

/// Component ids and stacks of a `repo.json`, in the same order.
fn repo_summary(document: &Value) -> (Vec<String>, Vec<String>) {
    document
        .get("components")
        .and_then(Value::as_array)
        .map(|components| {
            components
                .iter()
                .filter_map(|component| Some((component.get("id")?.as_str()?.to_owned(), component.get("stack").and_then(Value::as_str).unwrap_or_default().to_owned())))
                .unzip()
        })
        .unwrap_or_default()
}

/// Every folder the project could work in, with whether it is a git repo and whether the user keeps it.
pub fn repo_states(project: &Path) -> Vec<RepoState> {
    let choice = repo_choice(project).unwrap_or_default();
    let found = discovered_repos(project);
    let added: Vec<PathBuf> = choice.added.iter().filter(|added| !contains_path(&found, added)).cloned().collect();
    let without_git = folders_without_git(project, &found);
    found
        .iter()
        .map(|path| (path, false))
        .chain(added.iter().map(|path| (path, true)))
        .chain(without_git.iter().map(|path| (path, false)))
        .map(|(path, is_added)| {
            let repo_json = path.join(".claude").join("repo.json");
            let document = read_optional(&repo_json).ok().flatten().unwrap_or(Value::Null);
            let (components, stacks) = repo_summary(&document);
            let branch = |key: &str| document.pointer(&format!("/branches/{key}")).and_then(Value::as_str).map(str::to_owned);
            let git = is_repo(path);
            RepoState {
                name: path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
                onboarded: repo_json.is_file(),
                components,
                stacks,
                base: branch("base"),
                protected: texts(document.pointer("/branches/protected")),
                hotfix_base: branch("hotfix_base"),
                git,
                included: git && !contains_path(&choice.excluded, path),
                added: is_added,
                path: path.clone(),
            }
        })
        .collect()
}

/// A kept repo's current branch and whether it has uncommitted changes, for the project header.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RepoStatus {
    pub path: PathBuf,
    pub name: String,
    pub branch: Option<String>,
    pub dirty: bool,
}

pub fn repo_status(project: &Path) -> Vec<RepoStatus> {
    repos(project)
        .into_iter()
        .map(|path| RepoStatus {
            name: path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
            branch: cucicode_core::git_ops::git_optional(&path, &["rev-parse", "--abbrev-ref", "HEAD"]).map(|branch| branch.trim().to_owned()).filter(|branch| !branch.is_empty()),
            dirty: cucicode_core::git_ops::git_optional(&path, &["status", "--porcelain"]).is_some_and(|status| !status.trim().is_empty()),
            path,
        })
        .collect()
}

/// The values the user chose for the plugin's settings in this project (personal, not committed).
pub fn chosen(project: &Path) -> AppResult<Map<String, Value>> {
    let settings = read_project_settings(project)?;
    Ok(effective_setting(&settings, &[SECTION]).and_then(|value| value.as_object().cloned()).unwrap_or_default())
}

pub fn set_choice(project: &Path, id: &str, value: Option<Value>) -> AppResult<()> {
    let mut values = chosen(project)?;
    match value {
        Some(value) => values.insert(id.to_owned(), value),
        None => values.shift_remove(id),
    };
    set_project_setting(project, true, SECTION, Some(Value::Object(values)))
}

pub fn base64(input: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let bytes = [chunk[0], chunk.get(1).copied().unwrap_or(0), chunk.get(2).copied().unwrap_or(0)];
        let triple = (u32::from(bytes[0]) << 16) | (u32::from(bytes[1]) << 8) | u32::from(bytes[2]);
        for (index, shift) in [18u32, 12, 6, 0].into_iter().enumerate() {
            if index <= chunk.len() {
                out.push(char::from(ALPHABET[((triple >> shift) & 0x3f) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The mode the plugin's hooks and pipelines follow: its ORCH_MODE setting, else "normal".
pub fn mode(manifest: &Manifest, chosen: &Map<String, Value>) -> String {
    manifest
        .settings
        .iter()
        .find(|setting| setting.env.as_deref() == Some(MODE_ENV) || setting.id == "mode")
        .map(|setting| setting_value(setting, chosen).text())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_MODE.to_owned())
}

/// The plugin's keys, derived values and settings as environment variables, plus ORCH_REPOS.
pub fn environment(manifest: &Manifest, chosen: &Map<String, Value>, secret: impl Fn(&str) -> Option<String>, repos: &[PathBuf], claude_env: &[(String, String)]) -> HashMap<String, String> {
    let mut env: HashMap<String, String> = claude_env.iter().filter(|(name, _)| !reserved_env(name)).cloned().collect();
    for declared in &manifest.secrets {
        if let Some(value) = secret(&declared.env).filter(|value| !value.is_empty()) {
            env.insert(declared.env.clone(), value);
        }
    }
    for derived in &manifest.derived {
        if let (Some(first), Some(second)) = (env.get(&derived.basic[0]), env.get(&derived.basic[1])) {
            let value = base64(format!("{first}:{second}").as_bytes());
            env.insert(derived.env.clone(), value);
        }
    }
    for setting in active_settings(manifest, chosen) {
        if let Some(name) = &setting.env {
            env.insert(name.clone(), setting_value(setting, chosen).text());
        }
    }
    let repo_list: Vec<String> = repos.iter().map(|repo| repo.display().to_string()).collect();
    env.insert("ORCH_REPOS".into(), serde_json::to_string(&repo_list).unwrap_or_else(|_| "[]".into()));
    env
}

fn read_pipeline(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    let documents = YamlLoader::load_from_str(text.trim_start_matches('\u{feff}')).map_err(|error| format!("not valid YAML ({error})"))?;
    documents.first().map(yaml_to_json).ok_or_else(|| "the file is empty".to_owned())
}

pub fn pipeline_sources(plugin_path: &Path, files: &[String]) -> Vec<PipelineSource> {
    files
        .iter()
        .map(|file| match read_pipeline(&plugin_path.join(file)) {
            Ok(definition) => PipelineSource { file: file.clone(), definition: Some(definition), error: None },
            Err(error) => PipelineSource { file: file.clone(), definition: None, error: Some(error) },
        })
        .collect()
}

/// Claude Code `env` settings that apply to the project, for the processes CuciCode starts itself.
fn claude_env(project: &Path) -> Vec<(String, String)> {
    cucicode_core::settings::claude::resolve_for_project(Some(project))
        .unwrap_or_default()
        .into_iter()
        .filter_map(|setting| Some((setting.key.strip_prefix("env.")?.to_owned(), setting.value.as_str()?.to_owned())))
        .collect()
}

fn plugin_secret(name: &str) -> Option<String> {
    cucicode_core::secrets::get(name).ok().flatten()
}

/// The sidecar context for a project, or None when no orchestration plugin applies to it.
pub fn sidecar_context(project: &Path) -> AppResult<Option<SidecarContext>> {
    let Some(plugin) = locate(Some(project))? else {
        return Ok(None);
    };
    let Some(manifest) = manifest::read(&plugin.path) else {
        return Ok(None);
    };
    let values = chosen(project)?;
    let project_repos = repos(project);
    let mut env = environment(&manifest, &values, plugin_secret, &project_repos, &claude_env(project));
    if let Some(dir) = shim::python_shim_dir() {
        let mut path_env: HashMap<String, String> = cucicode_core::system_env::current().into_iter().filter(|(key, _)| key.eq_ignore_ascii_case("PATH")).collect();
        shim::prepend_path(&mut path_env, &dir);
        env.extend(path_env);
    }
    Ok(Some(SidecarContext {
        plugin_name: plugin.name.clone(),
        plugin_path: plugin.path.display().to_string(),
        load_explicitly: plugin.load_explicitly,
        context: manifest::settings_context(&manifest, &values),
        repos: project_repos.iter().map(|repo| repo.display().to_string()).collect(),
        mode: mode(&manifest, &values),
        pipelines: pipeline_sources(&plugin.path, &manifest.pipelines),
        env,
    }))
}

/// Scripts the plugin itself names as a select's options or a picker's source; only these answer the UI with JSON.
pub fn declared_json_scripts(project: &Path) -> AppResult<Vec<String>> {
    let Some(plugin) = locate(Some(project))? else {
        return Ok(Vec::new());
    };
    let Some(manifest) = manifest::read(&plugin.path) else {
        return Ok(Vec::new());
    };
    let mut scripts: Vec<String> = manifest.settings.iter().filter_map(|setting| setting.options_script.as_ref().map(|reference| reference.script.clone())).collect();
    scripts.extend(manifest.tasks.iter().map(|tasks| tasks.list.script.clone()));
    scripts.extend(manifest.prs.iter().map(|prs| prs.script.clone()));
    for source in pipeline_sources(&plugin.path, &manifest.pipelines) {
        let inputs = source.definition.as_ref().and_then(|definition| definition.get("inputs")).and_then(Value::as_object).cloned().unwrap_or_default();
        scripts.extend(inputs.values().filter(|input| input.get("type").and_then(Value::as_str) == Some("pick")).filter_map(|input| input.get("source").and_then(Value::as_str).map(str::to_owned)));
    }
    Ok(scripts)
}

pub fn view(project: Option<&Path>) -> AppResult<Option<OrchestrationView>> {
    let Some(plugin) = locate(project)? else {
        return Ok(None);
    };
    let manifest = manifest::read(&plugin.path).unwrap_or_default();
    let values_chosen = project.map(chosen).transpose()?.unwrap_or_default();
    let values: BTreeMap<String, SettingValue> = manifest.settings.iter().map(|setting| (setting.id.clone(), setting_value(setting, &values_chosen))).collect();
    let stored = cucicode_core::secrets::names().unwrap_or_default();
    let secrets_set = manifest.secrets.iter().filter(|secret| stored.contains(&secret.env)).map(|secret| secret.env.clone()).collect();
    Ok(Some(OrchestrationView {
        mode: mode(&manifest, &values_chosen),
        repos: project.map(repo_states).unwrap_or_default(),
        plugin,
        manifest,
        values,
        secrets_set,
    }))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cucicode-orch-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn encodes_basic_auth_like_the_atlassian_header_expects() {
        assert_eq!(base64(b"me@x.ro:token"), "bWVAeC5ybzp0b2tlbg==");
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(base64(b"abc"), "YWJj");
        assert_eq!(base64(b""), "");
    }

    #[test]
    fn builds_keys_derived_values_settings_and_repos_without_reserved_names() {
        let manifest = manifest::parse(&json!({
            "secrets": [{ "env": "BITBUCKET_EMAIL" }, { "env": "BITBUCKET_API_TOKEN" }, { "env": "LINEAR_API_KEY" }],
            "derived": [{ "env": "ATLASSIAN_MCP_AUTH", "basic": ["BITBUCKET_EMAIL", "BITBUCKET_API_TOKEN"] }],
            "settings": [{ "id": "mode", "options": ["normal", "full-auto"], "default": "normal", "env": "ORCH_MODE" }]
        }));
        let stored = HashMap::from([("BITBUCKET_EMAIL", "me@x.ro"), ("BITBUCKET_API_TOKEN", "token")]);
        let chosen = json!({ "mode": "full-auto" }).as_object().cloned().unwrap_or_default();
        let claude_env = vec![("JAVA_HOME".to_owned(), "C:/jdk".to_owned()), ("ANTHROPIC_API_KEY".to_owned(), "sk".to_owned())];
        let env = environment(&manifest, &chosen, |name| stored.get(name).map(|value| (*value).to_owned()), &[PathBuf::from("/w/api")], &claude_env);
        assert_eq!(env.get("ATLASSIAN_MCP_AUTH").map(String::as_str), Some("bWVAeC5ybzp0b2tlbg=="));
        assert_eq!(env.get("ORCH_MODE").map(String::as_str), Some("full-auto"));
        assert_eq!(env.get("ORCH_REPOS").map(String::as_str), Some("[\"/w/api\"]"));
        assert_eq!(env.get("JAVA_HOME").map(String::as_str), Some("C:/jdk"));
        assert!(!env.contains_key("LINEAR_API_KEY"));
        assert!(!env.contains_key("ANTHROPIC_API_KEY"));
        assert_eq!(mode(&manifest, &chosen), "full-auto");
        assert_eq!(mode(&manifest, &Map::new()), "normal");
    }

    #[test]
    fn a_product_folder_stands_for_the_repos_inside_it() {
        let root = temp("repos");
        for repo in ["api", "web", "tools/scripts"] {
            fs::create_dir_all(root.join(repo).join(".git")).unwrap();
        }
        fs::create_dir_all(root.join("node_modules/pkg/.git")).unwrap();
        fs::create_dir_all(root.join("api/.claude")).unwrap();
        fs::write(root.join("api/.claude/repo.json"), r#"{"components":[{"id":"api-backend"}]}"#).unwrap();
        let states = repo_states(&root);
        let names: Vec<&str> = states.iter().map(|state| state.name.as_str()).collect();
        assert_eq!(names, ["api", "scripts", "web"]);
        assert!(states[0].onboarded && !states[2].onboarded);
        assert_eq!(states[0].components, ["api-backend"]);
        assert_eq!(repos(&root.join("api")), vec![root.join("api")]);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn the_user_keeps_only_the_repos_they_need_and_sees_folders_without_git() {
        let root = temp("choice");
        for repo in ["service", "ui", "mobile"] {
            fs::create_dir_all(root.join(repo).join(".git")).unwrap();
        }
        fs::create_dir_all(root.join("designs")).unwrap();
        let elsewhere = temp("choice-elsewhere");
        fs::create_dir_all(elsewhere.join(".git")).unwrap();

        set_repo_included(&root, &root.join("mobile"), false).unwrap();
        add_repo(&root, &elsewhere).unwrap();
        assert!(add_repo(&root, &root.join("designs")).is_err());

        assert_eq!(repos(&root), vec![root.join("service"), root.join("ui"), elsewhere.clone()]);
        let states = repo_states(&root);
        let summary: Vec<(&str, bool, bool, bool)> = states.iter().map(|state| (state.name.as_str(), state.git, state.included, state.added)).collect();
        let elsewhere_name = elsewhere.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(summary, vec![("mobile", true, false, false), ("service", true, true, false), ("ui", true, true, false), (elsewhere_name.as_str(), true, true, true), ("designs", false, false, false)]);

        set_repo_included(&root, &elsewhere, false).unwrap();
        set_repo_included(&root, &root.join("mobile"), true).unwrap();
        assert_eq!(repos(&root), vec![root.join("mobile"), root.join("service"), root.join("ui")]);
        assert_eq!(repo_choice(&root).unwrap(), RepoChoice::default());
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(elsewhere);
    }

    #[test]
    fn settings_for_the_other_tracker_reach_no_session() {
        let manifest = manifest::parse(&json!({
            "settings": [
                { "id": "tracker", "options": ["linear", "kaneo"], "default": "linear", "env": "TRACKER" },
                { "id": "linear-team", "type": "text", "env": "LINEAR_TEAM", "context": true, "label": "Linear team", "when": { "tracker": "linear" } },
                { "id": "kaneo-workspace", "type": "text", "env": "KANEO_WORKSPACE", "context": true, "label": "Kaneo workspace", "when": { "tracker": "kaneo" } }
            ]
        }));
        let chosen = json!({ "tracker": "kaneo", "linear-team": "NEX", "kaneo-workspace": "web" }).as_object().cloned().unwrap_or_default();
        let env = environment(&manifest, &chosen, |_| None, &[], &[]);
        assert_eq!(env.get("KANEO_WORKSPACE").map(String::as_str), Some("web"));
        assert!(!env.contains_key("LINEAR_TEAM"));
        let context = manifest::settings_context(&manifest, &chosen);
        assert!(context.contains("Kaneo workspace: web") && !context.contains("NEX"));
    }

    #[test]
    fn reads_pipeline_files_and_reports_broken_ones() {
        let plugin = temp("pipelines");
        fs::create_dir_all(plugin.join("pipelines")).unwrap();
        fs::write(plugin.join("pipelines/ship.yaml"), "name: ship\nstages:\n  - id: commit\n    script: scripts/commit.py\n    args: { message: \"{{inputs.title}}\" }\n").unwrap();
        fs::write(plugin.join("pipelines/broken.yaml"), "name: [unclosed\n").unwrap();
        let sources = pipeline_sources(&plugin, &["pipelines/ship.yaml".into(), "pipelines/broken.yaml".into(), "pipelines/missing.yaml".into()]);
        assert_eq!(sources[0].definition.as_ref().and_then(|value| value.pointer("/stages/0/args/message")).and_then(Value::as_str), Some("{{inputs.title}}"));
        assert!(sources[1].error.as_deref().is_some_and(|error| error.contains("YAML")));
        assert!(sources[2].error.is_some());
        let _ = fs::remove_dir_all(plugin);
    }
}
