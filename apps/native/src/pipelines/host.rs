//! The native client's pipeline engine: the orchestrator of `crates/orchestration` over the project's team plugin, the
//! pipeline tools the chats offer, and the plugin context that `chat.open` and every `pipeline.*` request carry.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cucicode_agent::stage::{BoxFuture, PermissionHandler};
use cucicode_agent::tools::ToolProvider;
use cucicode_agent::Launcher;
use cucicode_core::error::{AppError, AppResult};
use cucicode_orchestration::definition::catalog;
use cucicode_orchestration::mockups::extra_directory;
use cucicode_orchestration::orchestrator::{ExecutorsFactory, Orchestrator, OrchestratorDeps, UserQuestion, METHODS, PROPOSAL_METHOD};
use cucicode_orchestration::pipeline_tools::{ChatContexts, PipelineTools};
use cucicode_orchestration::protocol::{JsonScriptResult, OrchestrationContext, ScriptResult};
use cucicode_orchestration::RepoStatus;
use serde_json::{json, Map, Value};
use tokio::sync::{mpsc, oneshot};

use super::logic::{add_chat_directory, declared_scripts, ArgValues};
use super::model::{tool_summary, AskPrompt, PermissionPrompt, PipelineMessage, PluginOverview};

const CHAT_OPEN_METHOD: &str = "chat.open";
const SCRIPT_METHOD: &str = "orchestration.script";
const NO_PLUGIN_MESSAGE: &str = "This project has no team plugin.";
const WITHDRAWN_MESSAGE: &str = "The request was withdrawn before the user answered.";
const BLOCKING_FAILED: &str = "reading the plugin failed";

/// Where a project's team plugin, repos and their state come from.
pub trait PluginSource: Send + Sync {
    /// The plugin the project uses with its context, or None when it uses none.
    fn overview(&self, project: &Path) -> AppResult<Option<PluginOverview>>;

    /// Each kept repo's branch and uncommitted changes.
    fn repo_status(&self, project: &Path) -> Vec<RepoStatus>;
}

/// The plugins installed for Claude Code, read the way the Tauri app reads them.
pub struct InstalledPlugins;

impl PluginSource for InstalledPlugins {
    fn overview(&self, project: &Path) -> AppResult<Option<PluginOverview>> {
        let Some(view) = cucicode_orchestration::view(Some(project))? else {
            return Ok(None);
        };
        let Some(sidecar) = cucicode_orchestration::sidecar_context(project)? else {
            return Ok(None);
        };
        let context: OrchestrationContext =
            serde_json::from_value(serde_json::to_value(&sidecar).map_err(|error| AppError::Invalid(error.to_string()))?).map_err(|error| AppError::Invalid(error.to_string()))?;
        let missing_keys = view.manifest.secrets.iter().filter(|secret| !view.secrets_set.contains(&secret.env)).map(|secret| secret.label.clone()).collect();
        Ok(Some(PluginOverview {
            plugin_name: view.plugin.name.clone(),
            plugin_version: view.plugin.version.clone(),
            plugin_path: view.plugin.path.display().to_string(),
            mode: view.mode.clone(),
            catalog: catalog(&context),
            manifest: view.manifest,
            repos: view.repos,
            missing_keys,
            context,
        }))
    }

    fn repo_status(&self, project: &Path) -> Vec<RepoStatus> {
        cucicode_orchestration::repo_status(project)
    }
}

/// What the host is built from.
#[derive(Clone)]
pub struct HostConfig {
    pub launcher: Launcher,
    pub source: Arc<dyn PluginSource>,
    pub executors: Option<ExecutorsFactory>,
    pub root: Option<PathBuf>,
}

/// The native client's pipelines: one orchestrator for every project, and the pipeline tools of the chats.
pub struct PipelineHost {
    orchestrator: Arc<Orchestrator>,
    contexts: Arc<ChatContexts>,
    source: Arc<dyn PluginSource>,
}

fn stage_permissions(sink: mpsc::UnboundedSender<PipelineMessage>) -> cucicode_orchestration::real_executors::PermissionFactory {
    Arc::new(move |chat_id: &str, label: &str, owner: &str| -> PermissionHandler {
        let (sink, chat_id, label, owner) = (sink.clone(), chat_id.to_owned(), label.to_owned(), owner.to_owned());
        Arc::new(move |request: Value| {
            let (reply, answer) = oneshot::channel();
            let tool_name = request.get("tool_name").and_then(Value::as_str).unwrap_or_default().to_owned();
            let input = request.get("input").cloned().unwrap_or_else(|| json!({}));
            let text = |key: &str| request.get(key).and_then(Value::as_str).map(str::to_owned);
            let prompt = PermissionPrompt {
                id: uuid::Uuid::new_v4().to_string(),
                chat_id: chat_id.clone(),
                label: label.clone(),
                owner: owner.clone(),
                summary: tool_summary(&tool_name, &input),
                description: text("description").or_else(|| text("decision_reason")),
                tool_name,
                input,
                reply: Some(reply),
            };
            let delivered = sink.send(PipelineMessage::Permission(prompt)).is_ok();
            Box::pin(async move {
                if !delivered {
                    return Err(WITHDRAWN_MESSAGE.to_owned());
                }
                answer.await.unwrap_or_else(|_| Err(WITHDRAWN_MESSAGE.to_owned()))
            })
        })
    })
}

fn user_questions(sink: mpsc::UnboundedSender<PipelineMessage>) -> cucicode_orchestration::orchestrator::AskUserFn {
    Arc::new(move |chat_id: &str, question: UserQuestion, signal| -> BoxFuture<bool> {
        let (reply, answer) = oneshot::channel();
        let delivered = sink.send(PipelineMessage::Ask(AskPrompt { id: uuid::Uuid::new_v4().to_string(), chat_id: chat_id.to_owned(), question, reply: Some(reply) })).is_ok();
        Box::pin(async move {
            if !delivered {
                return false;
            }
            tokio::select! {
                decided = answer => decided.unwrap_or(false),
                () = signal.stopped() => false,
            }
        })
    })
}

impl PipelineHost {
    /// A host whose runs, events and questions go to `sink`.
    pub fn new(config: HostConfig, sink: mpsc::UnboundedSender<PipelineMessage>) -> AppResult<Self> {
        let contexts = ChatContexts::new();
        let emit_sink = sink.clone();
        let cancel_sink = sink.clone();
        let deps = OrchestratorDeps {
            emit: Arc::new(move |chat_id, event| {
                if let Some(message) = super::model::parse_event(chat_id, &event) {
                    let _ = emit_sink.send(message);
                }
            }),
            permissions: stage_permissions(sink.clone()),
            cancel_approvals: Arc::new(move |owner| {
                let _ = cancel_sink.send(PipelineMessage::CancelPermissions { owner: owner.to_owned() });
            }),
            add_chat_context: contexts.adder(),
            ask_user: user_questions(sink),
            log: Arc::new(|line| log::debug!("pipelines: {line}")),
            launcher: config.launcher,
            root: config.root,
            executors: config.executors,
        };
        Ok(Self { orchestrator: Arc::new(Orchestrator::new(deps)?), contexts, source: config.source })
    }

    /// The tools a chat that opens with a plugin context gets: `run_pipeline`, `pipeline_status` and `resume_pipeline`.
    pub fn tool_provider(&self) -> ToolProvider {
        PipelineTools::provider(Arc::clone(&self.orchestrator), Arc::clone(&self.contexts))
    }

    /// Tells a chat's next message what a pipeline did, as when a run ends.
    pub fn add_chat_context(&self, chat_id: &str, text: &str) {
        self.contexts.add(chat_id, text);
    }

    /// Whether a stored session is one a pipeline stage ran in, which the project's session list leaves out.
    pub fn is_stage_session(&self, session_id: &str) -> bool {
        self.orchestrator.is_stage_session(session_id)
    }

    /// Whether the host, not the chat engine, answers `method`.
    pub fn handles(method: &str) -> bool {
        (METHODS.contains(&method) && method.starts_with("pipeline.")) || method == PROPOSAL_METHOD
    }

    async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
        tokio::task::spawn_blocking(work).await.map_err(|error| format!("{BLOCKING_FAILED}: {error}"))
    }

    /// The team plugin of a project, read off the async threads.
    pub async fn overview(&self, project: &str) -> Result<Option<PluginOverview>, String> {
        let source = Arc::clone(&self.source);
        let path = PathBuf::from(project);
        Self::blocking(move || source.overview(&path)).await?.map_err(|error| error.to_string())
    }

    async fn required_overview(&self, project: &str) -> Result<PluginOverview, String> {
        self.overview(project).await?.ok_or_else(|| NO_PLUGIN_MESSAGE.to_owned())
    }

    /// Each kept repo's branch and uncommitted changes.
    pub async fn repo_status(&self, project: &str) -> Result<Vec<RepoStatus>, String> {
        let source = Arc::clone(&self.source);
        let path = PathBuf::from(project);
        Self::blocking(move || source.repo_status(&path)).await
    }

    /// Adds the project's plugin context to the parameters of `chat.open`, so the chat gets the plugin's system prompt, keys and pipeline tools.
    pub async fn with_chat_context(&self, method: &str, mut params: Value) -> Value {
        if method != CHAT_OPEN_METHOD {
            return params;
        }
        let Some(cwd) = params.get("cwd").and_then(Value::as_str).map(str::to_owned) else {
            return params;
        };
        match self.overview(&cwd).await {
            Ok(Some(overview)) => {
                if let (Some(object), Ok(context)) = (params.as_object_mut(), serde_json::to_value(&overview.context)) {
                    object.insert("orchestration".into(), context);
                }
                let project = PathBuf::from(&cwd);
                match Self::blocking(move || extra_directory(&project).map_err(|error| error.to_string())).await.and_then(|found| found) {
                    Ok(Some(dir)) => add_chat_directory(&mut params, &dir.display().to_string()),
                    Ok(None) => {}
                    Err(error) => log::warn!("no mockups folder for the chat: {error}"),
                }
            }
            Ok(None) => {}
            Err(error) => log::warn!("no plugin context for the chat: {error}"),
        }
        params
    }

    /// Answers a `pipeline.*` request; the plugin context of `projectPath` is added to the parameters.
    pub async fn request(&self, method: &str, mut params: Value) -> Result<Value, String> {
        let project = params.get("projectPath").and_then(Value::as_str).map(str::to_owned).ok_or_else(|| format!("{method} needs projectPath"))?;
        let overview = self.required_overview(&project).await?;
        if let (Some(object), Ok(context)) = (params.as_object_mut(), serde_json::to_value(&overview.context)) {
            object.insert("orchestration".into(), context);
        }
        self.orchestrator.handle(method, params).await.map_err(|error| error.to_string())
    }

    async fn script(&self, overview: &PluginOverview, project: &str, script: &str, args: &ArgValues, repo: Option<&str>, json: bool) -> Result<Value, String> {
        let cwd = repo.filter(|repo| overview.context.repos.iter().any(|known| known == repo)).or_else(|| overview.context.repos.first().map(String::as_str)).unwrap_or(project).to_owned();
        let params = json!({ "orchestration": overview.context, "script": script, "cwd": cwd, "args": args, "json": json });
        self.orchestrator.handle(SCRIPT_METHOD, params).await.map_err(|error| error.to_string())
    }

    /// Runs a script the plugin names for a picker, the tasks or the pull requests; it answers with JSON.
    pub async fn json_script(&self, project: &str, script: &str, args: &ArgValues) -> Result<JsonScriptResult, String> {
        let overview = self.required_overview(project).await?;
        if !declared_scripts(&overview).iter().any(|declared| declared == script) {
            return Err(format!("{script} is not a script the plugin declares for options or pickers"));
        }
        let value = self.script(&overview, project, script, args, None, true).await?;
        serde_json::from_value(value).map_err(|error| error.to_string())
    }

    /// Runs one of the plugin's script commands directly, without a model, in the chosen repo (default: the first).
    pub async fn run_command(&self, project: &str, command_id: &str, args: &ArgValues, repo: Option<&str>) -> Result<ScriptResult, String> {
        let overview = self.required_overview(project).await?;
        let command = overview.manifest.commands.iter().find(|command| command.id == command_id).ok_or_else(|| format!("the plugin has no command \"{command_id}\""))?;
        if command.kind != cucicode_orchestration::manifest::CommandKind::Script {
            return Err(format!("\"{}\" is not a script command", command.label));
        }
        let value = self.script(&overview, project, &command.target, args, repo, false).await?;
        serde_json::from_value(value).map_err(|error| error.to_string())
    }

    /// Declines the open proposals of a chat that closes.
    pub fn close_chat(&self, chat_id: &str) {
        self.orchestrator.cancel_chat(chat_id);
    }
}

/// The text map of a script's arguments, as the plugin's `args` declare them.
pub fn args_of(args: &std::collections::BTreeMap<String, String>) -> ArgValues {
    args.iter().map(|(key, value)| (key.clone(), Value::String(value.clone()))).collect::<Map<String, Value>>()
}
