mod agent_engine;
mod desktop_notify;
mod rust_pipelines;
mod sidecar;
mod toolkit_watch;

use cucicode_core::{activity, checks, claude_cli, error, git_host, git_ops, memory, opencode_usage, paths, project_files, projects, scaffold, secrets, settings, stories, system_env, toolkit, usage};
use cucicode_orchestration as orchestration;
use cucicode_orchestration::mockups;

use std::path::PathBuf;
use std::sync::Arc;

use cucicode_terminal::{TerminalEvent, Terminals};
use cucicode_voice::{Voice, VoiceStatus};
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, State};

use claude_cli::{CliScope, PluginAction};
use error::{AppError, AppResult};
use projects::Project;
use settings::claude::{ResolvedSetting, Scope, ScopeFile, SettingsLocations};
use settings::cucicode::{ProjectSettings, ProjectUiSettings};
use sidecar::Sidecar;
use stories::{FolderTarget, StoriesTarget, Story};
use toolkit::model::{ItemKind, ItemScope};

const BUNDLED_MARKETPLACE: &str = "marketplace";

async fn blocking<T, F>(work: F) -> AppResult<T>
where
    T: Send + 'static,
    F: FnOnce() -> AppResult<T> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(work).await.map_err(|error| AppError::Invalid(format!("background task failed: {error}")))?
}

const PROJECT_PIPELINE_METHODS: [&str; 7] = ["pipeline.list", "pipeline.start", "pipeline.answer", "pipeline.stop", "pipeline.dismiss", "pipeline.proposalRespond", "pipeline.resume"];
/// A Write Stories chat writes plain prose whatever answer style the user picked, so caveman stays off in it.
const STYLE_MODE_VARIABLE: &str = "CAVEMAN_DEFAULT_MODE";
const STYLE_MODE_OFF: &str = "off";

async fn orchestration_context(project: PathBuf) -> AppResult<Option<orchestration::SidecarContext>> {
    blocking(move || orchestration::sidecar_context(&project)).await
}

async fn required_context(project: PathBuf) -> AppResult<Value> {
    let context = orchestration_context(project).await?.ok_or_else(|| AppError::Invalid("this project has no orchestration plugin: install and enable one that ships orchestration.json".into()))?;
    Ok(serde_json::json!(context))
}

fn param_path(params: &Value, key: &str) -> Option<PathBuf> {
    params.get(key).and_then(Value::as_str).map(PathBuf::from)
}

/// Adds a folder to a chat's `permissions.additionalDirectories`, kept beside any settings the chat already has.
fn add_directory(params: &mut Value, dir: &std::path::Path) {
    let Some(object) = params.as_object_mut() else { return };
    let settings = object.entry("settings").or_insert_with(|| serde_json::json!({}));
    let Some(settings) = settings.as_object_mut() else { return };
    let permissions = settings.entry("permissions").or_insert_with(|| serde_json::json!({}));
    let Some(permissions) = permissions.as_object_mut() else { return };
    let directories = permissions.entry("additionalDirectories").or_insert_with(|| serde_json::json!([]));
    if let Some(directories) = directories.as_array_mut() {
        directories.push(Value::String(dir.display().to_string()));
    }
}

/// Adds what only the core may add to a sidecar request: the environment with stored keys and, for a project
/// that uses an orchestration plugin, its context. The UI never sees either.
#[tauri::command]
#[specta::specta]
async fn sidecar_request(sidecar: State<'_, Sidecar>, engine: State<'_, agent_engine::AgentEngine>, method: String, params: Option<Value>) -> AppResult<Value> {
    let mut params = params.unwrap_or(Value::Null);
    if let Some(object) = params.as_object_mut() {
        object.remove("orchestration");
    }
    if method == "chat.open" {
        let cwd = param_path(&params, "cwd");
        let story_writer = params.get(orchestration::story_tools::STORY_WRITER_FLAG).and_then(Value::as_bool).unwrap_or(false);
        let environment = blocking(move || {
            let mut environment: std::collections::HashMap<String, String> = system_env::current().into_iter().collect();
            environment.extend(secrets::environment());
            if let Some(dir) = orchestration::shim::python_shim_dir() {
                orchestration::shim::prepend_path(&mut environment, &dir);
            }
            if story_writer {
                environment.insert(STYLE_MODE_VARIABLE.to_owned(), STYLE_MODE_OFF.to_owned());
            }
            Ok(environment)
        })
        .await?;
        let extra_directory = match cwd.clone() {
            Some(cwd) => blocking(move || mockups::extra_directory(&cwd)).await.unwrap_or_else(|error| {
                log::warn!("no mockups folder for the chat: {error}");
                None
            }),
            None => None,
        };
        if let Some(dir) = extra_directory {
            add_directory(&mut params, &dir);
        }
        let context = match cwd {
            Some(cwd) => orchestration_context(cwd).await.unwrap_or_else(|error| {
                log::warn!("no orchestration context for the chat: {error}");
                None
            }),
            None => None,
        };
        if let Some(object) = params.as_object_mut() {
            object.insert("env".into(), serde_json::json!(environment));
            if let Some(context) = context {
                object.insert("orchestration".into(), serde_json::json!(context));
            }
        }
    } else if PROJECT_PIPELINE_METHODS.contains(&method.as_str()) {
        let project = param_path(&params, "projectPath").ok_or_else(|| AppError::Invalid(format!("{method} needs projectPath")))?;
        let context = required_context(project).await?;
        if let Some(object) = params.as_object_mut() {
            object.insert("orchestration".into(), context);
        }
    } else if method.starts_with("orchestration.") {
        return Err(AppError::Invalid(format!("{method} is only called by the core")));
    }
    if let Some(answer) = engine.route(&method, &params).await {
        return answer;
    }
    engine.prepare_for_node(&method, &mut params).await;
    let answer = sidecar.request(&method, params.clone()).await?;
    Ok(engine.with_opencode_sessions(&method, &params, answer).await)
}

#[derive(serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
struct OrchestrationOverview {
    #[serde(flatten)]
    view: orchestration::OrchestrationView,
    catalog: Value,
}

/// The project's tickets and their links from its tracker (Kaneo through the plugin's stored keys, or GitHub Issues),
/// laid out for the Ticket graph; `project` picks one of the tracker's projects.
#[tauri::command]
#[specta::specta]
async fn ticket_graph(project_path: PathBuf, project: Option<String>) -> AppResult<cucicode_core::tracker::TicketGraph> {
    blocking(move || orchestration::ticket_graph(&project_path, project.as_deref())).await
}

/// The tickets of `graph` that `filter` keeps and the links between them, laid out again so hidden tickets leave no
/// gaps.
#[tauri::command]
#[specta::specta]
fn filter_ticket_graph(graph: cucicode_core::tracker::TicketGraph, filter: cucicode_core::tracker::TicketFilter) -> cucicode_core::tracker::TicketGraph {
    cucicode_core::tracker::filtered(&graph, &filter)
}

/// A story document checked and drawn over the project's tickets: its stories, problems and the graph with the
/// stories as draft nodes.
#[derive(serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
struct StoriesPreview {
    draft: cucicode_core::tracker::draft::Draft,
    graph: cucicode_core::tracker::TicketGraph,
}

/// Checks the Write Stories document against the tickets in `base` and lays it out over them.
#[tauri::command]
#[specta::specta]
fn stories_preview(base: cucicode_core::tracker::TicketGraph, text: String) -> StoriesPreview {
    let known = base.nodes.iter().map(|node| node.id.clone()).collect();
    let draft = cucicode_core::tracker::draft::parse(&text, &known);
    let graph = cucicode_core::tracker::draft::preview(&base, &draft);
    StoriesPreview { draft, graph }
}

/// Creates and updates the document's tickets in the project's tracker, then links them; the outcome carries the
/// document with the new ids in place of S1, S2.
#[tauri::command]
#[specta::specta]
async fn stories_publish(project_path: PathBuf, project: Option<String>, text: String) -> AppResult<cucicode_core::tracker::publish::PublishOutcome> {
    blocking(move || orchestration::publish_stories(&project_path, project.as_deref(), &text)).await
}

/// The given tickets as a story document, ready to edit and publish back.
#[tauri::command]
#[specta::specta]
async fn stories_load(project_path: PathBuf, project: Option<String>, ids: Vec<String>) -> AppResult<String> {
    blocking(move || orchestration::load_stories(&project_path, project.as_deref(), &ids)).await
}

/// The project's unpublished story tabs saved by an earlier run, one section each.
#[tauri::command]
#[specta::specta]
async fn stories_saved(project: PathBuf) -> AppResult<Vec<String>> {
    blocking(move || cucicode_core::tracker::saved_drafts::load(&cucicode_core::tracker::saved_drafts::drafts_file(&project)?)).await
}

/// Keeps the project's unpublished story tabs outside the repository; an empty list forgets them.
#[tauri::command]
#[specta::specta]
async fn stories_save(project: PathBuf, sections: Vec<String>) -> AppResult<()> {
    blocking(move || cucicode_core::tracker::saved_drafts::save(&cucicode_core::tracker::saved_drafts::drafts_file(&project)?, &sections)).await
}

/// The project's orchestration plugin as the UI shows it: commands, settings, keys (names only), repos and pipelines.
#[tauri::command]
#[specta::specta]
async fn orchestration_view(sidecar: State<'_, Sidecar>, project_path: Option<PathBuf>) -> AppResult<Option<OrchestrationOverview>> {
    let lookup = project_path.clone();
    let Some(view) = blocking(move || orchestration::view(lookup.as_deref())).await? else {
        return Ok(None);
    };
    let catalog = match project_path {
        Some(project) => match orchestration_context(project).await? {
            Some(context) => sidecar.request("orchestration.catalog", serde_json::json!({ "orchestration": context })).await?,
            None => serde_json::json!({ "pipelines": [], "problems": [] }),
        },
        None => serde_json::json!({ "pipelines": [], "problems": [] }),
    };
    Ok(Some(OrchestrationOverview { view, catalog }))
}

#[tauri::command]
#[specta::specta]
async fn orchestration_set_value(project_path: PathBuf, id: String, value: Option<Value>) -> AppResult<()> {
    blocking(move || orchestration::set_choice(&project_path, &id, value)).await
}

/// Whether the project uses the personal GitHub workflow of cucicode-extras instead of a team plugin.
#[tauri::command]
#[specta::specta]
async fn orchestration_personal(project_path: PathBuf) -> AppResult<bool> {
    blocking(move || orchestration::personal_workflow(&project_path)).await
}

/// Turns the personal GitHub workflow on or off for the project.
#[tauri::command]
#[specta::specta]
async fn orchestration_set_personal(project_path: PathBuf, on: bool) -> AppResult<()> {
    blocking(move || orchestration::set_personal_workflow(&project_path, on)).await
}

/// Lets the user pick a local plugin folder in a native dialog opened by the core, so the UI cannot set one by itself.
/// Returns false when the dialog was cancelled.
#[tauri::command]
#[specta::specta]
async fn orchestration_choose_folder(app: AppHandle) -> AppResult<bool> {
    use tauri_plugin_dialog::DialogExt;
    blocking(move || {
        let Some(picked) = app.dialog().file().set_title("Choose the plugin folder (the one with orchestration.json)").blocking_pick_folder() else {
            return Ok(false);
        };
        let folder = picked.into_path().map_err(|error| AppError::Invalid(format!("cannot use that folder: {error}")))?;
        orchestration::set_folder_override(Some(&folder))?;
        Ok(true)
    })
    .await
}

fn memory_roots(project_path: Option<PathBuf>) -> AppResult<memory::Roots> {
    Ok(memory::Roots { config: paths::claude_config_dir()?, managed: paths::managed_settings_dir(), project: project_path })
}

/// The project's memory, CLAUDE.md files and rules, with the tokens each adds to every session.
#[tauri::command]
#[specta::specta]
async fn memory_overview(project_path: Option<PathBuf>) -> AppResult<memory::MemoryOverview> {
    blocking(move || Ok(memory::overview(&memory_roots(project_path)?))).await
}

/// Saves one of the files the memory overview lists as editable.
#[tauri::command]
#[specta::specta]
async fn memory_write(project_path: Option<PathBuf>, path: PathBuf, text: String) -> AppResult<()> {
    blocking(move || memory::write(&memory_roots(project_path)?, &path, &text)).await
}

/// Adds a memory to the project's memory folder and its MEMORY.md index.
#[tauri::command]
#[specta::specta]
async fn memory_create(project_path: PathBuf, name: String, text: String) -> AppResult<PathBuf> {
    blocking(move || memory::create(&memory_roots(Some(project_path))?, &name, &text)).await
}

/// Deletes one memory and its line in MEMORY.md.
#[tauri::command]
#[specta::specta]
async fn memory_delete(project_path: PathBuf, path: PathBuf) -> AppResult<()> {
    blocking(move || memory::delete(&memory_roots(Some(project_path))?, &path)).await
}

/// The project's files for the chat's `@` picker, relative to the project folder.
#[tauri::command]
#[specta::specta]
async fn project_files(project_path: PathBuf) -> AppResult<Vec<String>> {
    blocking(move || Ok(project_files::list(&project_path, project_files::MAX_PROJECT_FILES))).await
}

/// The branch and uncommitted mark of each repo the project works in.
#[tauri::command]
#[specta::specta]
async fn orchestration_repo_status(project_path: PathBuf) -> AppResult<Vec<orchestration::RepoStatus>> {
    blocking(move || Ok(orchestration::repo_status(&project_path))).await
}

/// Keeps or removes one of the project's folders from the repos its pipelines and sessions work in.
#[tauri::command]
#[specta::specta]
async fn orchestration_set_repo(project_path: PathBuf, repo: PathBuf, included: bool) -> AppResult<()> {
    blocking(move || orchestration::set_repo_included(&project_path, &repo, included)).await
}

/// Adds a git repo from anywhere on disk to the project, picked in a native dialog. Returns false when cancelled.
#[tauri::command]
#[specta::specta]
async fn orchestration_add_repo(app: AppHandle, project_path: PathBuf) -> AppResult<bool> {
    use tauri_plugin_dialog::DialogExt;
    blocking(move || {
        let Some(picked) = app.dialog().file().set_title("Choose a git repository to add to this project").set_directory(&project_path).blocking_pick_folder() else {
            return Ok(false);
        };
        let folder = picked.into_path().map_err(|error| AppError::Invalid(format!("cannot use that folder: {error}")))?;
        orchestration::add_repo(&project_path, &folder)?;
        Ok(true)
    })
    .await
}

/// Saves a pipeline stage's report as a Markdown file where the user chooses in a native save dialog opened by the core,
/// so the UI cannot write anywhere by itself. Returns false when the dialog was cancelled.
#[tauri::command]
#[specta::specta]
async fn orchestration_export_report(app: AppHandle, file_name: String, text: String) -> AppResult<bool> {
    use tauri_plugin_dialog::DialogExt;
    blocking(move || {
        let Some(picked) = app.dialog().file().set_title("Save the report").set_file_name(&file_name).add_filter("Markdown", &["md"]).blocking_save_file() else {
            return Ok(false);
        };
        let path = picked.into_path().map_err(|error| AppError::Invalid(format!("cannot save there: {error}")))?;
        std::fs::write(path, text)?;
        Ok(true)
    })
    .await
}

/// Goes back to the installed plugin.
#[tauri::command]
#[specta::specta]
async fn orchestration_clear_folder() -> AppResult<()> {
    blocking(|| orchestration::set_folder_override(None)).await
}

fn first_repo(context: &Value, project: &std::path::Path) -> String {
    context.pointer("/repos/0").and_then(Value::as_str).map_or_else(|| project.display().to_string(), str::to_owned)
}

/// Runs a script the plugin names for a select's options or a picker; it answers with JSON.
#[tauri::command]
#[specta::specta]
async fn orchestration_json_script(sidecar: State<'_, Sidecar>, project_path: PathBuf, script: String, args: Value) -> AppResult<Value> {
    let lookup = project_path.clone();
    let declared = blocking(move || orchestration::declared_json_scripts(&lookup)).await?;
    if !declared.contains(&script) {
        return Err(AppError::Invalid(format!("{script} is not a script the plugin declares for options or pickers")));
    }
    let context = required_context(project_path.clone()).await?;
    let cwd = first_repo(&context, &project_path);
    sidecar.request("orchestration.script", serde_json::json!({ "orchestration": context, "script": script, "cwd": cwd, "args": args, "json": true })).await
}

/// Runs one of the plugin's script commands directly, without a model, in the chosen repo (default: the first).
#[tauri::command]
#[specta::specta]
async fn orchestration_run_command(sidecar: State<'_, Sidecar>, project_path: PathBuf, command_id: String, args: Value, repo: Option<String>) -> AppResult<Value> {
    let lookup = project_path.clone();
    let view = blocking(move || orchestration::view(Some(&lookup))).await?.ok_or_else(|| AppError::Invalid("this project has no orchestration plugin".into()))?;
    let command = view.manifest.commands.iter().find(|command| command.id == command_id).ok_or_else(|| AppError::Invalid(format!("the plugin has no command \"{command_id}\"")))?;
    if command.kind != orchestration::manifest::CommandKind::Script {
        return Err(AppError::Invalid(format!("\"{}\" is not a script command", command.label)));
    }
    let context = required_context(project_path.clone()).await?;
    let known_repo = repo.filter(|repo| context.get("repos").and_then(Value::as_array).is_some_and(|repos| repos.iter().any(|known| known.as_str() == Some(repo))));
    let cwd = known_repo.unwrap_or_else(|| first_repo(&context, &project_path));
    sidecar.request("orchestration.script", serde_json::json!({ "orchestration": context, "script": command.target, "cwd": cwd, "args": args })).await
}

fn listed_mockup(project: &std::path::Path, file: &std::path::Path) -> AppResult<PathBuf> {
    let listed = mockups::list(project)?.into_iter().flat_map(|section| section.mockups).any(|mockup| mockup.file == file);
    if listed {
        Ok(file.to_path_buf())
    } else {
        Err(AppError::Invalid("That mockup is not one of the project's.".into()))
    }
}

/// The project's mockup folders: its mockups location and its import location.
#[tauri::command]
#[specta::specta]
async fn mockups_settings(project_path: PathBuf) -> AppResult<mockups::MockupSettings> {
    blocking(move || mockups::settings(&project_path)).await
}

/// Saves the project's mockups location and import location, each a local folder or a Bitbucket folder link.
#[tauri::command]
#[specta::specta]
async fn mockups_save_settings(project_path: PathBuf, settings: mockups::MockupSettings) -> AppResult<()> {
    blocking(move || mockups::save_settings(&project_path, &settings)).await
}

/// The project's mockups, one section per folder, newest first; linked folders as last downloaded.
#[tauri::command]
#[specta::specta]
async fn mockups_list(project_path: PathBuf) -> AppResult<Vec<mockups::MockupSection>> {
    blocking(move || mockups::list(&project_path)).await
}

/// Puts back the version of a mockup before its last change and returns how many earlier versions are left.
#[tauri::command]
#[specta::specta]
async fn mockups_undo(project_path: PathBuf, file: PathBuf) -> AppResult<u32> {
    blocking(move || Ok(u32::try_from(mockups::undo(&project_path, &file)?).unwrap_or(u32::MAX))).await
}

/// Imports an HTML file, or a folder with an index.html, picked in a native dialog, as a new mockup. None when cancelled.
#[tauri::command]
#[specta::specta]
async fn mockups_import(app: AppHandle, project_path: PathBuf, folder: bool) -> AppResult<Option<mockups::Mockup>> {
    use tauri_plugin_dialog::DialogExt;
    blocking(move || {
        let dialog = app.dialog().file().set_directory(&project_path);
        let picked = if folder {
            dialog.set_title("Choose a mockup folder (the one with index.html)").blocking_pick_folder()
        } else {
            dialog.set_title("Choose a mockup").add_filter("HTML", &["html", "htm"]).blocking_pick_file()
        };
        let Some(picked) = picked else { return Ok(None) };
        let source = picked.into_path().map_err(|error| AppError::Invalid(format!("cannot use that: {error}")))?;
        mockups::import(&project_path, &source, None).map(Some)
    })
    .await
}

/// Saves a copy of one of the project's mockups where the user chooses in a native save dialog. False when cancelled.
#[tauri::command]
#[specta::specta]
async fn mockups_save_copy(app: AppHandle, project_path: PathBuf, file: PathBuf) -> AppResult<bool> {
    use tauri_plugin_dialog::DialogExt;
    blocking(move || {
        let file = listed_mockup(&project_path, &file)?;
        let name = file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let Some(picked) = app.dialog().file().set_title("Save a copy of the mockup").set_file_name(&name).add_filter("HTML", &["html", "htm"]).blocking_save_file() else {
            return Ok(false);
        };
        let target = picked.into_path().map_err(|error| AppError::Invalid(format!("cannot save there: {error}")))?;
        mockups::save_copy(&file, &target)?;
        Ok(true)
    })
    .await
}

/// Opens one of the project's mockups in the default browser.
#[tauri::command]
#[specta::specta]
async fn mockups_open(app: AppHandle, project_path: PathBuf, file: PathBuf) -> AppResult<()> {
    use tauri_plugin_opener::OpenerExt;
    blocking(move || {
        let file = listed_mockup(&project_path, &file)?;
        app.opener().open_path(file.display().to_string(), None::<&str>).map_err(|error| AppError::Invalid(format!("cannot open the mockup: {error}")))
    })
    .await
}

/// Brings the project's linked mockup folders up to date from Bitbucket; each status carries its failure.
#[tauri::command]
#[specta::specta]
async fn mockups_update(project_path: PathBuf) -> AppResult<Vec<mockups::remote::RemoteStatus>> {
    blocking(move || mockups::update(&project_path)).await
}

/// Commits and pushes the linked mockups location's changes with the user's message.
#[tauri::command]
#[specta::specta]
async fn mockups_publish(project_path: PathBuf, message: String) -> AppResult<mockups::remote::RemoteStatus> {
    blocking(move || mockups::publish(&project_path, &message)).await
}

/// Downloads a ticket's HTML mockups with the plugin's pull script.
#[tauri::command]
#[specta::specta]
async fn mockups_pull(project_path: PathBuf, ticket: String) -> AppResult<mockups::PullOutcome> {
    mockups::pull(&project_path, &ticket, None).await
}

/// Attaches one of the project's mockups to a ticket with the plugin's attach script.
#[tauri::command]
#[specta::specta]
async fn mockups_attach(project_path: PathBuf, file: PathBuf, ticket: String) -> AppResult<mockups::AttachOutcome> {
    let lookup = project_path.clone();
    let file = blocking(move || listed_mockup(&lookup, &file)).await?;
    mockups::attach(&project_path, &file, &ticket).await
}

#[tauri::command]
#[specta::specta]
async fn projects_list() -> AppResult<Vec<Project>> {
    blocking(projects::list).await
}

#[tauri::command]
#[specta::specta]
async fn projects_add(path: PathBuf) -> AppResult<Project> {
    blocking(move || projects::add(&path)).await
}

#[tauri::command]
#[specta::specta]
async fn projects_remove(id: String) -> AppResult<()> {
    blocking(move || projects::remove(&id)).await
}

#[tauri::command]
#[specta::specta]
async fn claude_settings_resolve(project_path: Option<PathBuf>) -> AppResult<Vec<ResolvedSetting>> {
    blocking(move || settings::claude::resolve_for_project(project_path.as_deref())).await
}

#[tauri::command]
#[specta::specta]
async fn claude_settings_files(project_path: Option<PathBuf>) -> AppResult<Vec<ScopeFile>> {
    blocking(move || settings::claude::scope_files(&SettingsLocations::system()?, project_path.as_deref())).await
}

#[tauri::command]
#[specta::specta]
async fn claude_settings_set(scope: Scope, project_path: Option<PathBuf>, key: String, value: Option<Value>) -> AppResult<()> {
    blocking(move || settings::claude::set_value(&SettingsLocations::system()?, scope, project_path.as_deref(), &key, value)).await
}

#[tauri::command]
#[specta::specta]
async fn cucicode_project_ui_get(project_path: PathBuf) -> AppResult<ProjectUiSettings> {
    blocking(move || settings::cucicode::read_project_ui(&project_path)).await
}

#[tauri::command]
#[specta::specta]
async fn cucicode_project_ui_set(project_path: PathBuf, settings: ProjectUiSettings) -> AppResult<()> {
    blocking(move || settings::cucicode::write_project_ui(&project_path, &settings)).await
}

fn stories_target(project: &std::path::Path) -> AppResult<FolderTarget> {
    let settings = settings::cucicode::read_project_settings(project)?;
    let folder = settings::cucicode::effective_setting(&settings, &["stories", "folder"]);
    FolderTarget::new(project, folder.as_ref().and_then(Value::as_str))
}

#[tauri::command]
#[specta::specta]
async fn cucicode_settings_get(project_path: PathBuf) -> AppResult<ProjectSettings> {
    blocking(move || settings::cucicode::read_project_settings(&project_path)).await
}

#[tauri::command]
#[specta::specta]
async fn cucicode_settings_set(project_path: PathBuf, local: bool, key: String, value: Option<Value>) -> AppResult<()> {
    blocking(move || settings::cucicode::set_project_setting(&project_path, local, &key, value)).await
}

#[tauri::command]
#[specta::specta]
async fn cucicode_user_settings_get() -> AppResult<serde_json::Map<String, Value>> {
    blocking(|| settings::cucicode::read_user_settings(&settings::cucicode::user_settings_path()?)).await
}

#[tauri::command]
#[specta::specta]
async fn cucicode_user_settings_set(key: String, value: Value) -> AppResult<()> {
    blocking(move || settings::cucicode::set_user_setting(&settings::cucicode::user_settings_path()?, &key, value)).await
}

#[tauri::command]
#[specta::specta]
async fn pipeline_state_get(project_path: PathBuf) -> AppResult<Value> {
    blocking(move || settings::cucicode::read_pipeline_state(&project_path)).await
}

#[tauri::command]
#[specta::specta]
async fn pipeline_state_set(project_path: PathBuf, state: Value) -> AppResult<()> {
    blocking(move || settings::cucicode::write_pipeline_state(&project_path, state)).await
}

#[tauri::command]
#[specta::specta]
async fn stories_list(project_path: PathBuf) -> AppResult<Vec<Story>> {
    blocking(move || stories_target(&project_path)?.list()).await
}

#[tauri::command]
#[specta::specta]
async fn story_set_field(project_path: PathBuf, story_id: String, key: String, value: Option<String>) -> AppResult<()> {
    blocking(move || stories_target(&project_path)?.set_field(&story_id, &key, value.as_deref())).await
}

#[tauri::command]
#[specta::specta]
async fn story_archive(project_path: PathBuf, story_id: String) -> AppResult<PathBuf> {
    blocking(move || stories_target(&project_path)?.archive(&story_id)).await
}

#[tauri::command]
#[specta::specta]
async fn worktree_list(project_path: PathBuf) -> AppResult<Vec<git_ops::Worktree>> {
    blocking(move || git_ops::worktree_list(&project_path)).await
}

#[tauri::command]
#[specta::specta]
async fn worktree_add(project_path: PathBuf, story_id: String) -> AppResult<git_ops::Worktree> {
    blocking(move || git_ops::worktree_add(&project_path, &story_id)).await
}

#[tauri::command]
#[specta::specta]
async fn worktree_remove(project_path: PathBuf, story_id: String, delete_branch: bool) -> AppResult<()> {
    blocking(move || git_ops::worktree_remove(&project_path, &story_id, delete_branch)).await
}

#[tauri::command]
#[specta::specta]
async fn worktree_commit(project_path: PathBuf, story_id: String, message: String) -> AppResult<bool> {
    blocking(move || git_ops::commit_worktree(&project_path, &story_id, &message)).await
}

#[tauri::command]
#[specta::specta]
async fn story_commits(project_path: PathBuf, story_id: String) -> AppResult<Vec<git_ops::StoryCommit>> {
    blocking(move || git_ops::story_commits(&project_path, &story_id)).await
}

#[tauri::command]
#[specta::specta]
async fn story_reset(project_path: PathBuf, story_id: String, sha: String) -> AppResult<()> {
    blocking(move || git_ops::story_reset(&project_path, &story_id, &sha)).await
}

#[tauri::command]
#[specta::specta]
async fn story_diff(project_path: PathBuf, story_id: String) -> AppResult<git_ops::StoryDiff> {
    blocking(move || git_ops::story_diff(&project_path, &story_id)).await
}

#[tauri::command]
#[specta::specta]
async fn story_merge(project_path: PathBuf, story_id: String) -> AppResult<String> {
    blocking(move || git_ops::merge_story(&project_path, &story_id)).await
}

#[derive(serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
struct FinishedStory {
    commit: String,
    archived: bool,
    pushed: bool,
    warnings: Vec<String>,
}

/// Merges a story, archives its file, removes its worktree and optionally pushes.
/// Only the merge can fail the whole operation; later steps are reported as warnings.
#[tauri::command]
#[specta::specta]
async fn story_finish(project_path: PathBuf, story_id: String, push: bool) -> AppResult<FinishedStory> {
    blocking(move || {
        let commit = git_ops::merge_story(&project_path, &story_id)?;
        let mut warnings = Vec::new();
        let target = stories_target(&project_path)?;
        let archived = match target.archive(&story_id) {
            Ok(_) => {
                let folder = target.folder_name();
                match git_ops::commit_folder(&project_path, &folder, &format!("{story_id}: archive story")) {
                    Ok(_) => true,
                    Err(error) => {
                        warnings.push(format!("the story was archived but not committed: {error}"));
                        true
                    }
                }
            }
            Err(error) => {
                warnings.push(format!("the story file was not archived: {error}"));
                false
            }
        };
        if let Err(error) = git_ops::worktree_remove(&project_path, &story_id, true) {
            warnings.push(format!("the worktree was not removed: {error}"));
        }
        let pushed = push
            && match git_ops::push(&project_path) {
                Ok(_) => true,
                Err(error) => {
                    warnings.push(format!("not pushed: {error}"));
                    false
                }
            };
        Ok(FinishedStory { commit, archived, pushed, warnings })
    })
    .await
}

#[derive(serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
struct GitHostInfo {
    remote: Option<git_host::Remote>,
    token_name: Option<&'static str>,
    has_token: bool,
}

/// Which host the project's origin points at and whether a token for it is stored.
#[tauri::command]
#[specta::specta]
async fn git_host_info(project_path: PathBuf) -> AppResult<GitHostInfo> {
    blocking(move || {
        let remote = git_host::origin(&project_path).ok();
        let token_name = remote.as_ref().and_then(|remote| match remote.kind {
            git_host::HostKind::GitHub => Some(git_host::GITHUB_TOKEN),
            git_host::HostKind::Bitbucket => Some(git_host::BITBUCKET_TOKEN),
            git_host::HostKind::Other => None,
        });
        let has_token = token_name.is_some_and(|name| secrets::names().unwrap_or_default().iter().any(|stored| stored == name));
        Ok(GitHostInfo { remote, token_name, has_token })
    })
    .await
}

/// Pushes a story's branch, opens a pull request for it and removes the local worktree.
#[tauri::command]
#[specta::specta]
async fn story_pull_request(project_path: PathBuf, story_id: String) -> AppResult<git_host::OpenedPullRequest> {
    blocking(move || {
        let story = stories_target(&project_path)?.find(&story_id).ok();
        let title = story.as_ref().map_or_else(|| story_id.clone(), |story| format!("{}: {}", story.id, story.title));
        let criteria = story.as_ref().map(|story| story.acceptance_criteria.iter().map(|item| format!("- {item}")).collect::<Vec<_>>().join("\n")).unwrap_or_default();
        let description = format!("Story {story_id}, built and reviewed with the CuciCode pipeline.\n\n## Acceptance criteria\n\n{criteria}\n");
        let opened = git_host::open_pull_request(&project_path, &story_id, &title, &description)?;
        if let Err(error) = git_ops::worktree_remove(&project_path, &story_id, false) {
            log::warn!("worktree for {story_id} was not removed: {error}");
        }
        Ok(opened)
    })
    .await
}

/// Commits the plan and story files so that worktrees, which start from the last commit, contain them.
#[tauri::command]
#[specta::specta]
async fn pipeline_commit_docs(project_path: PathBuf, message: String) -> AppResult<bool> {
    blocking(move || {
        let stories = stories_target(&project_path)?.folder_name();
        let mut committed = false;
        for folder in ["Plans", stories.as_str()] {
            if project_path.join(folder).is_dir() {
                committed |= git_ops::commit_folder(&project_path, folder, &message)?;
            }
        }
        Ok(committed)
    })
    .await
}

/// Where the CuciCode plugin marketplace lives, so the app can offer to install it.
#[tauri::command]
#[specta::specta]
fn plugin_source(app: AppHandle) -> String {
    std::env::var("CUCICODE_PLUGIN_SOURCE").unwrap_or_else(|_| {
        let bundled = app.path().resource_dir().ok().map(|dir| dir.join(BUNDLED_MARKETPLACE)).filter(|dir| dir.is_dir());
        let root = bundled.unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join(".."));
        root.canonicalize().unwrap_or(root).display().to_string().trim_start_matches(r"\\?\").to_owned()
    })
}

#[tauri::command]
#[specta::specta]
async fn checks_commands(project_path: PathBuf) -> AppResult<Vec<String>> {
    blocking(move || checks::project_commands(&project_path)).await
}

/// Whether the project works in Rust Mode (Settings → Workflow → Rust Mode) and why.
#[tauri::command]
#[specta::specta]
async fn rust_mode_get(project_path: PathBuf) -> AppResult<cucicode_core::rust_mode::RustMode> {
    blocking(move || Ok(cucicode_core::rust_mode::resolve(&project_path, &settings::cucicode::read_project_settings(&project_path)?))).await
}

/// Runs the project's checks in a story's worktree, or in the project itself when no story is given.
#[tauri::command]
#[specta::specta]
async fn checks_run(project_path: PathBuf, story_id: Option<String>) -> AppResult<checks::CheckRun> {
    let project = project_path.clone();
    let commands = blocking(move || checks::project_commands(&project)).await?;
    let dir = match &story_id {
        Some(id) => {
            git_ops::check_story_id(id)?;
            let worktree = git_ops::worktree_path(&project_path, id);
            if !worktree.is_dir() {
                return Err(AppError::Invalid(format!("there is no worktree for {id}")));
            }
            worktree
        }
        None => project_path,
    };
    checks::run(&dir, &commands).await
}

#[derive(serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
struct UsageReport {
    limits: Option<usage::ReportedLimits>,
    rows: Vec<usage::UsageRow>,
}

/// Reported window figures plus token usage counted from transcripts since a point in time.
fn activity_file() -> AppResult<PathBuf> {
    Ok(paths::claude_config_dir()?.join(paths::CUCICODE_DIR).join("activity.local.jsonl"))
}

#[tauri::command]
#[specta::specta]
async fn activity_append(entry: activity::ActivityEntry) -> AppResult<()> {
    blocking(move || activity::append(&activity_file()?, &entry)).await
}

#[tauri::command]
#[specta::specta]
async fn activity_list(limit: usize) -> AppResult<Vec<activity::ActivityEntry>> {
    blocking(move || activity::list(&activity_file()?, limit)).await
}

const PTY_OUTPUT_EVENT: &str = "pty://output";
const PTY_EXIT_EVENT: &str = "pty://exit";
const VOICE_DOWNLOAD_EVENT: &str = "voice://download";

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PtyOutput {
    id: String,
    data: String,
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PtyExit {
    id: String,
    code: Option<u32>,
}

fn emit_terminal_event(app: &AppHandle, event: TerminalEvent) {
    let _ = match event {
        TerminalEvent::Output { id, data } => app.emit(PTY_OUTPUT_EVENT, PtyOutput { id, data }),
        TerminalEvent::Exit { id, code } => app.emit(PTY_EXIT_EVENT, PtyExit { id, code }),
    };
}

#[tauri::command]
#[specta::specta]
fn pty_open(app: AppHandle, terminals: State<'_, Terminals>, id: String, cwd: PathBuf, cols: u16, rows: u16, command: Option<String>) -> AppResult<()> {
    terminals.open(&id, &cwd, cols, rows, command.as_deref(), Arc::new(move |event| emit_terminal_event(&app, event)))
}

#[tauri::command]
#[specta::specta]
fn pty_write(terminals: State<'_, Terminals>, id: String, data: String) -> AppResult<()> {
    terminals.write(&id, &data)
}

#[tauri::command]
#[specta::specta]
fn pty_resize(terminals: State<'_, Terminals>, id: String, cols: u16, rows: u16) -> AppResult<()> {
    terminals.resize(&id, cols, rows)
}

#[tauri::command]
#[specta::specta]
fn pty_close(terminals: State<'_, Terminals>, id: String) {
    terminals.close(&id);
}

#[derive(serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
struct ScaffoldResult {
    path: PathBuf,
    steps: Vec<scaffold::StepResult>,
}

#[tauri::command]
#[specta::specta]
async fn project_scaffold(spec: scaffold::ScaffoldSpec) -> AppResult<ScaffoldResult> {
    blocking(move || scaffold::scaffold(&spec).map(|(path, steps)| ScaffoldResult { path, steps })).await
}

#[tauri::command]
#[specta::specta]
async fn project_create_remote(project_path: PathBuf, host: git_host::NewRepoHost, owner: String, name: String) -> AppResult<String> {
    blocking(move || git_host::create_remote(&project_path, host, &owner, &name)).await
}

#[tauri::command]
#[specta::specta]
async fn usage_report(since_ms: u64) -> AppResult<UsageReport> {
    blocking(move || {
        let limits = live_limits()?;
        let rows = usage::scan(&paths::claude_config_dir()?.join("projects"), since_ms);
        Ok(UsageReport { limits, rows })
    })
    .await
}

fn live_limits() -> AppResult<Option<usage::ReportedLimits>> {
    usage::reported_limits(&paths::claude_user_state_file()?, &usage::LiveSource::from_environment(paths::claude_credentials_file()?))
}

#[tauri::command]
#[specta::specta]
async fn usage_opencode(days: u32) -> AppResult<Option<opencode_usage::OpenCodeUsage>> {
    blocking(move || opencode_usage::opencode_usage(&cucicode_agent::Launcher::opencode().program, days)).await
}

#[tauri::command]
#[specta::specta]
async fn usage_limits() -> AppResult<Option<usage::ReportedLimits>> {
    blocking(live_limits).await
}

#[tauri::command]
#[specta::specta]
async fn toolkit_scan(project_path: Option<PathBuf>) -> AppResult<toolkit::model::ToolkitScan> {
    blocking(move || toolkit::scan(project_path.as_deref())).await
}

#[tauri::command]
#[specta::specta]
async fn mcp_health(project_path: Option<PathBuf>) -> AppResult<Vec<claude_cli::McpHealth>> {
    blocking(move || claude_cli::mcp_health(project_path.as_deref())).await
}

#[tauri::command]
#[specta::specta]
async fn mcp_add(scope: CliScope, name: String, config: Value, project_path: Option<PathBuf>) -> AppResult<()> {
    blocking(move || claude_cli::mcp_add(scope, &name, &config, project_path.as_deref())).await
}

#[tauri::command]
#[specta::specta]
async fn mcp_remove(scope: CliScope, name: String, project_path: Option<PathBuf>) -> AppResult<()> {
    blocking(move || claude_cli::mcp_remove(scope, &name, project_path.as_deref())).await
}

#[tauri::command]
#[specta::specta]
async fn plugin_action(action: PluginAction, plugin: String, scope: CliScope, project_path: Option<PathBuf>) -> AppResult<String> {
    blocking(move || claude_cli::plugin(action, &plugin, scope, project_path.as_deref())).await
}

#[tauri::command]
#[specta::specta]
async fn marketplace_add(source: String, scope: CliScope, project_path: Option<PathBuf>) -> AppResult<String> {
    blocking(move || claude_cli::marketplace_add(&source, scope, project_path.as_deref())).await
}

#[tauri::command]
#[specta::specta]
async fn marketplace_update(name: String) -> AppResult<String> {
    blocking(move || claude_cli::marketplace_update(&name)).await
}

#[tauri::command]
#[specta::specta]
async fn marketplace_remove(name: String) -> AppResult<String> {
    blocking(move || claude_cli::marketplace_remove(&name)).await
}

#[tauri::command]
#[specta::specta]
async fn secrets_names() -> AppResult<Vec<String>> {
    blocking(secrets::names).await
}

#[tauri::command]
#[specta::specta]
async fn secrets_set(name: String, value: String) -> AppResult<()> {
    blocking(move || secrets::set(&name, &value)).await
}

#[tauri::command]
#[specta::specta]
async fn secrets_delete(name: String) -> AppResult<()> {
    blocking(move || secrets::delete(&name)).await
}

#[tauri::command]
#[specta::specta]
fn toolkit_watch(app: AppHandle, watcher: State<'_, toolkit_watch::ToolkitWatcher>, project_path: Option<PathBuf>) -> AppResult<()> {
    let config = SettingsLocations::system()?.config_dir;
    watcher.watch(app, &config, project_path.as_deref())
}

#[tauri::command]
#[specta::specta]
async fn toolkit_read(path: PathBuf, project_path: Option<PathBuf>) -> AppResult<String> {
    blocking(move || toolkit::edit::read(&toolkit::system_roots(project_path)?, &path)).await
}

#[tauri::command]
#[specta::specta]
async fn toolkit_write(path: PathBuf, content: String, project_path: Option<PathBuf>) -> AppResult<()> {
    blocking(move || toolkit::edit::write(&toolkit::system_roots(project_path)?, &path, &content)).await
}

#[tauri::command]
#[specta::specta]
async fn toolkit_create(kind: ItemKind, scope: ItemScope, name: String, content: String, project_path: Option<PathBuf>) -> AppResult<PathBuf> {
    blocking(move || toolkit::edit::create(&toolkit::system_roots(project_path)?, kind, scope, &name, &content)).await
}

#[tauri::command]
#[specta::specta]
async fn toolkit_delete(kind: ItemKind, path: PathBuf, project_path: Option<PathBuf>) -> AppResult<()> {
    blocking(move || toolkit::edit::delete(&toolkit::system_roots(project_path)?, kind, &path)).await
}

#[tauri::command]
#[specta::specta]
async fn toolkit_copy(kind: ItemKind, path: PathBuf, target_scope: ItemScope, new_name: String, remove_source: bool, project_path: Option<PathBuf>) -> AppResult<PathBuf> {
    blocking(move || toolkit::edit::copy(&toolkit::system_roots(project_path)?, kind, &path, target_scope, &new_name, remove_source)).await
}

#[tauri::command]
#[specta::specta]
fn toolkit_validate(kind: ItemKind, content: String) -> Vec<toolkit::validate::Problem> {
    toolkit::validate::validate(kind, &content)
}

#[tauri::command]
#[specta::specta]
fn voice_status(voice: State<'_, Arc<Voice>>) -> VoiceStatus {
    voice.status()
}

#[tauri::command]
#[specta::specta]
async fn voice_download_model(app: AppHandle, voice: State<'_, Arc<Voice>>) -> AppResult<()> {
    let voice = Arc::clone(&voice);
    blocking(move || {
        voice.download_model(&|progress| {
            let _ = app.emit(VOICE_DOWNLOAD_EVENT, progress);
        })
    })
    .await
}

#[tauri::command]
#[specta::specta]
async fn voice_start(voice: State<'_, Arc<Voice>>) -> AppResult<()> {
    let voice = Arc::clone(&voice);
    blocking(move || voice.start()).await
}

#[tauri::command]
#[specta::specta]
async fn voice_stop(voice: State<'_, Arc<Voice>>) -> AppResult<String> {
    let voice = Arc::clone(&voice);
    blocking(move || voice.stop_and_transcribe()).await
}

/// Every command the UI may call; also the source of the generated `bindings.ts`.
fn specta_builder() -> tauri_specta::Builder<tauri::Wry> {
    tauri_specta::Builder::<tauri::Wry>::new().dangerously_cast_bigints_to_number().disable_serde_phases().commands(tauri_specta::collect_commands![
        sidecar_request,
        ticket_graph,
        filter_ticket_graph,
        stories_preview,
        stories_publish,
        stories_load,
        stories_saved,
        stories_save,
        orchestration_view,
        orchestration_set_value,
        orchestration_personal,
        orchestration_set_personal,
        orchestration_choose_folder,
        orchestration_clear_folder,
        orchestration_set_repo,
        orchestration_repo_status,
        project_files,
        memory_overview,
        memory_write,
        memory_create,
        memory_delete,
        orchestration_add_repo,
        orchestration_export_report,
        orchestration_json_script,
        orchestration_run_command,
        mockups_settings,
        mockups_save_settings,
        mockups_list,
        mockups_undo,
        mockups_import,
        mockups_save_copy,
        mockups_open,
        mockups_update,
        mockups_publish,
        mockups_pull,
        mockups_attach,
        projects_list,
        projects_add,
        projects_remove,
        claude_settings_resolve,
        claude_settings_files,
        claude_settings_set,
        cucicode_project_ui_get,
        cucicode_project_ui_set,
        cucicode_settings_get,
        cucicode_settings_set,
        cucicode_user_settings_get,
        cucicode_user_settings_set,
        pipeline_state_get,
        pipeline_state_set,
        stories_list,
        story_set_field,
        story_archive,
        worktree_list,
        worktree_add,
        worktree_remove,
        worktree_commit,
        story_commits,
        story_reset,
        story_diff,
        story_merge,
        story_finish,
        story_pull_request,
        git_host_info,
        pipeline_commit_docs,
        plugin_source,
        checks_commands,
        rust_mode_get,
        checks_run,
        usage_report,
        project_scaffold,
        project_create_remote,
        pty_open,
        pty_write,
        pty_resize,
        pty_close,
        activity_append,
        activity_list,
        usage_limits,
        usage_opencode,
        desktop_notify::notify_user,
        toolkit_scan,
        toolkit_watch,
        mcp_health,
        mcp_add,
        mcp_remove,
        plugin_action,
        marketplace_add,
        marketplace_update,
        marketplace_remove,
        secrets_names,
        secrets_set,
        secrets_delete,
        toolkit_read,
        toolkit_write,
        toolkit_create,
        toolkit_delete,
        toolkit_copy,
        toolkit_validate,
        voice_status,
        voice_download_model,
        voice_start,
        voice_stop,
    ])
}

/// Writes the TypeScript bindings for every command to `path`.
pub fn export_bindings(path: &std::path::Path) -> Result<(), String> {
    specta_builder().export(specta_typescript::Typescript::default(), path).map_err(|error| error.to_string())
}

pub fn run() {
    let path_fix = cucicode_core::system_env::adopt_login_shell_path();
    let commands = specta_builder();
    let outcome = tauri::Builder::default()
        .plugin(tauri_plugin_log::Builder::new().level(log::LevelFilter::Info).build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .setup(move |app| {
            if let Err(reason) = &path_fix {
                log::warn!("{reason}; keeping the inherited PATH");
            }
            app.manage(Sidecar::new(app.handle().clone()));
            app.manage(agent_engine::AgentEngine::new(app.handle().clone()));
            app.manage(toolkit_watch::ToolkitWatcher::default());
            app.manage(Terminals::default());
            let models = app.path().app_data_dir()?.join("models");
            app.manage(Arc::new(Voice::new(models)));
            Ok(())
        })
        .invoke_handler(commands.invoke_handler())
        .run(tauri::generate_context!());
    if let Err(error) = outcome {
        log::error!("CuciCode stopped: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
#[path = "../tests/unit/lib.rs"]
mod tests;
