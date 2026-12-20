//! The orchestrator: one pipeline engine per project, the proposals chats make, and the `pipeline.*` and
//! `orchestration.*` methods with the parameters and results the sidecar's protocol describes.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::Deserialize;
use serde_json::{json, Map, Value};
use tokio::sync::oneshot;

use cucicode_agent::session::Launcher;
use cucicode_agent::stage::{BoxFuture, PermissionHandler};
use cucicode_agent::stop::StopSignal;
use cucicode_core::error::{AppError, AppResult};
use cucicode_core::settings::cucicode::{read_pipeline_model, user_settings_path, ModelPick};

use crate::definition::{catalog, inside_plugin, load_pipelines, with_sync_base};
use crate::engine::PipelineEngine;
use crate::executors::Executors;
use crate::pipeline_tool::RESUME_PIPELINE_TOOL;
use crate::protocol::{JsonScriptResult, OrchestrationContext, PipelineCatalog, PipelineProposal, RunAnswer, RunStatus, RunView, RunWaiting, ScriptResult};
use crate::real_executors::{plugin_environment, run_owner, PermissionFactory, RealExecutors, RealExecutorsDeps};
use crate::run_store::{runs_root, RunStore, StageSessions, KEPT_STAGE_SESSIONS};
use crate::scripts::{arg_env, run_json_script, run_script, SCRIPT_TIMEOUT};
use crate::state::{RunState, StartRequest};

/// How many earlier runs of a chat the status text lists.
pub const STATUS_EARLIER_RUNS: usize = 5;

/// The methods this orchestrator answers.
pub const METHODS: [&str; 8] = ["orchestration.catalog", "orchestration.script", "pipeline.list", "pipeline.start", "pipeline.answer", "pipeline.stop", "pipeline.dismiss", "pipeline.resume"];

/// The method that answers a chat's proposal.
pub const PROPOSAL_METHOD: &str = "pipeline.proposalRespond";

const PROPOSAL_DECLINED_TEXT: &str = "The user declined the pipeline. Ask what they want instead, or make the change directly if it is small.";
const CHAT_CLOSED_TEXT: &str = "The chat closed before the user decided.";

/// What the orchestrator asks the user through a chat, whatever its permission mode.
#[derive(Debug, Clone, PartialEq)]
pub struct UserQuestion {
    pub tool_name: String,
    pub input: Value,
    pub title: String,
    pub description: Option<String>,
}

/// Builds the executors of a project from the function that reads its current context.
pub type ExecutorsFactory = Arc<dyn Fn(Arc<dyn Fn() -> OrchestrationContext + Send + Sync>) -> Arc<dyn Executors> + Send + Sync>;

/// Shows a timeline event in a chat.
pub type EmitEventFn = Arc<dyn Fn(&str, Value) + Send + Sync>;

/// Tells a chat's session something with its next message.
pub type ChatContextFn = Arc<dyn Fn(&str, &str) + Send + Sync>;

/// Asks the user in a chat; true means yes.
pub type AskUserFn = Arc<dyn Fn(&str, UserQuestion, StopSignal) -> BoxFuture<bool> + Send + Sync>;

/// What the orchestrator needs from its host.
#[derive(Clone)]
pub struct OrchestratorDeps {
    /// Shows a timeline event in a chat; events have the JSON shape of the protocol's timeline events.
    pub emit: EmitEventFn,
    /// Answers a stage's permission requests for a chat, with a label and an owner.
    pub permissions: PermissionFactory,
    /// Denies the open permission requests of an owner.
    pub cancel_approvals: Arc<dyn Fn(&str) + Send + Sync>,
    /// Tells a chat's session what a pipeline did, with its next message, so no extra model turn is spent.
    pub add_chat_context: ChatContextFn,
    /// Asks the user in a chat, whatever its permission mode, with no way to remember the answer.
    pub ask_user: AskUserFn,
    pub log: Arc<dyn Fn(&str) + Send + Sync>,
    pub launcher: Launcher,
    pub root: Option<PathBuf>,
    pub executors: Option<ExecutorsFactory>,
}

/// The model set for a pipeline in Settings → Defaults, if any; a settings file that cannot be read sets none.
fn pipeline_model(pipeline: &str) -> Option<ModelPick> {
    user_settings_path().and_then(|path| read_pipeline_model(&path, pipeline)).ok().flatten()
}

/// `pipeline.start`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartParams {
    pub project_path: String,
    pub chat_id: String,
    pub pipeline: String,
    pub inputs: Map<String, Value>,
    pub repo: Option<String>,
    pub orchestration: OrchestrationContext,
    /// The provider and model for this run only; `None`: the model set for the pipeline in Settings, if any.
    #[serde(default)]
    pub model: Option<ModelPick>,
}

/// `pipeline.answer`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerParams {
    pub project_path: String,
    pub run_id: String,
    pub answer: RunAnswer,
    pub orchestration: OrchestrationContext,
}

/// `pipeline.stop` and `pipeline.dismiss`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunParams {
    pub project_path: String,
    pub run_id: String,
    pub orchestration: OrchestrationContext,
}

/// `pipeline.resume`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumeParams {
    pub project_path: String,
    pub run_id: String,
    pub instructions: Option<String>,
    pub orchestration: OrchestrationContext,
}

/// `pipeline.list`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListParams {
    pub project_path: String,
    pub orchestration: OrchestrationContext,
}

/// `pipeline.proposalRespond`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposalResponse {
    pub project_path: String,
    pub orchestration: OrchestrationContext,
    pub proposal_id: String,
    pub accept: bool,
    pub inputs: Option<Map<String, Value>>,
    /// The provider and model for the run only; `None`: the model set for the pipeline in Settings, if any.
    #[serde(default)]
    pub model: Option<ModelPick>,
}

/// `orchestration.script`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptParams {
    pub orchestration: OrchestrationContext,
    pub script: String,
    pub cwd: String,
    pub args: Map<String, Value>,
    pub json: Option<bool>,
}

/// `orchestration.catalog`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogParams {
    pub orchestration: OrchestrationContext,
}

struct ProjectEngine {
    engine: PipelineEngine,
    context: Arc<Mutex<OrchestrationContext>>,
}

struct Proposal {
    chat_id: String,
    project_path: String,
    proposal: PipelineProposal,
    context: OrchestrationContext,
    resolve: oneshot::Sender<String>,
}

/// A proposal the user has not answered yet; resolves with the text the chat's agent reads.
pub struct Proposed {
    answer: oneshot::Receiver<String>,
}

impl Proposed {
    /// Waits for the user to start or decline the pipeline.
    pub async fn answer(self) -> String {
        self.answer.await.unwrap_or_else(|_| CHAT_CLOSED_TEXT.to_owned())
    }
}

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn is_paused_on_failure(run: &RunView) -> bool {
    run.status == RunStatus::Waiting && matches!(run.waiting, Some(RunWaiting::Failed { .. }))
}

fn arg_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// Hosts one pipeline engine per project and the proposals chats make through run_pipeline.
pub struct Orchestrator {
    deps: OrchestratorDeps,
    projects: Mutex<HashMap<String, ProjectEngine>>,
    proposals: Mutex<HashMap<String, Proposal>>,
    root: PathBuf,
    stage_sessions: Arc<StageSessions>,
}

impl Orchestrator {
    /// An orchestrator keeping its runs under the host's root, or CuciCode's own runs folder.
    pub fn new(deps: OrchestratorDeps) -> AppResult<Self> {
        let root = match &deps.root {
            Some(root) => root.clone(),
            None => runs_root()?,
        };
        Ok(Self { stage_sessions: Arc::new(StageSessions::new(&root, KEPT_STAGE_SESSIONS)), deps, projects: Mutex::new(HashMap::new()), proposals: Mutex::new(HashMap::new()), root })
    }

    /// Whether a saved session is one a pipeline stage ran in, which the project's session list leaves out.
    pub fn is_stage_session(&self, session_id: &str) -> bool {
        self.stage_sessions.has(session_id)
    }

    /// The pipelines of a plugin context and the files that could not be read.
    pub fn catalog(&self, context: &OrchestrationContext) -> PipelineCatalog {
        catalog(context)
    }

    /// Runs a plugin script for the UI: a picker's or a setting's options (JSON), or a plain script.
    pub async fn script(&self, params: &ScriptParams) -> AppResult<Value> {
        if !inside_plugin(&params.script) {
            return Err(AppError::Invalid("The script must be inside the plugin.".to_owned()));
        }
        let mut extra: BTreeMap<String, String> = arg_env(&params.args.iter().map(|(key, value)| (key.clone(), arg_text(value))).collect()).into_iter().collect();
        extra.insert("ORCH_REPOS".to_owned(), serde_json::to_string(&params.orchestration.repos).unwrap_or_else(|_| "[]".to_owned()));
        let env = plugin_environment(&params.orchestration, &extra);
        let plugin = &params.orchestration.plugin_path;
        if params.json == Some(true) {
            let result: JsonScriptResult = run_json_script(plugin, &params.script, &params.cwd, &env).await;
            return serde_json::to_value(result).map_err(|error| AppError::Invalid(error.to_string()));
        }
        let result: ScriptResult = run_script(plugin, &params.script, &params.cwd, &env, SCRIPT_TIMEOUT, None).await;
        serde_json::to_value(result).map_err(|error| AppError::Invalid(error.to_string()))
    }

    /// A project's runs, newest first.
    pub fn list(&self, project_path: &str, context: &OrchestrationContext) -> Vec<RunView> {
        self.engine_for(project_path, context).list()
    }

    /// Starts a run.
    pub fn start(&self, params: &StartParams) -> AppResult<RunView> {
        let engine = self.engine_for(&params.project_path, &params.orchestration);
        let scope: Vec<String> = match &params.repo {
            Some(repo) => params.orchestration.repos.iter().filter(|item| *item == repo).cloned().collect(),
            None => params.orchestration.repos.clone(),
        };
        if scope.is_empty() {
            return Err(AppError::Invalid("The project has no git repo to run in.".to_owned()));
        }
        let model = params.model.clone().filter(|pick| !pick.provider.is_empty()).or_else(|| pipeline_model(&params.pipeline));
        let run = engine.start_with_model(
            StartRequest {
                pipeline: params.pipeline.clone(),
                project_path: params.project_path.clone(),
                chat_id: params.chat_id.clone(),
                inputs: params.inputs.clone(),
                scope,
                mode: params.orchestration.mode.clone(),
            },
            model,
        )?;
        Ok(engine.view(&run))
    }

    /// Answers what a run waits for.
    pub fn answer(&self, params: &AnswerParams) -> AppResult<()> {
        self.engine_for(&params.project_path, &params.orchestration).answer(&params.run_id, params.answer.clone())
    }

    /// Stops a run.
    pub fn stop(&self, params: &RunParams) -> AppResult<()> {
        self.engine_for(&params.project_path, &params.orchestration).stop(&params.run_id)
    }

    /// Forgets a run that has ended.
    pub fn dismiss(&self, params: &RunParams) -> AppResult<()> {
        self.engine_for(&params.project_path, &params.orchestration).dismiss(&params.run_id)
    }

    /// Goes on with a failed or stopped run, or retries the failed stage a run is paused on; instructions go once to the next agent.
    pub fn resume(&self, params: &ResumeParams) -> AppResult<RunView> {
        let engine = self.engine_for(&params.project_path, &params.orchestration);
        Self::go_on(&engine, &params.run_id, params.instructions.as_deref().unwrap_or_default())
    }

    fn go_on(engine: &PipelineEngine, run_id: &str, instructions: &str) -> AppResult<RunView> {
        if is_paused_on_failure(&engine.find(run_id)?) {
            engine.retry(run_id, instructions)?;
            return engine.find(run_id);
        }
        let run = engine.resume(run_id, instructions)?;
        Ok(engine.view(&run))
    }

    fn chat_runs(&self, chat_id: &str, project_path: &str, context: &OrchestrationContext, run_id: Option<&str>) -> Vec<(PipelineEngine, RunView)> {
        self.engine_for(project_path, context);
        let engines: Vec<PipelineEngine> = locked(&self.projects).values().map(|entry| entry.engine.clone()).collect();
        let mut runs: Vec<(PipelineEngine, RunView)> = engines.iter().flat_map(|engine| engine.chat_runs(chat_id, run_id).into_iter().map(|view| (engine.clone(), view))).collect();
        runs.sort_by_key(|(_, view)| std::cmp::Reverse(view.updated_at));
        runs
    }

    /// The pipeline_status tool: a chat's latest run (or the one named) as text, with its earlier runs listed.
    pub fn chat_status(&self, chat_id: &str, project_path: &str, context: &OrchestrationContext, run_id: Option<&str>) -> AppResult<String> {
        let runs = self.chat_runs(chat_id, project_path, context, run_id);
        let Some((engine, latest)) = runs.first() else {
            return Err(AppError::Invalid(if run_id.is_some() { "This chat has no such run." } else { "No pipeline has run in this chat." }.to_owned()));
        };
        let earlier: Vec<String> = runs.iter().skip(1).take(STATUS_EARLIER_RUNS).map(|(_, view)| format!("{} (run {}) {}", view.title, view.id, view.status.as_str())).collect();
        let tail = if earlier.is_empty() { String::new() } else { format!("\n\nEarlier runs in this chat: {}", earlier.join("; ")) };
        Ok(format!("{}{tail}", engine.describe(&latest.id)?))
    }

    /// A chat's latest run as its model reads it, with the reports its finished stages wrote; `None` when no run belongs
    /// to the chat.
    pub fn chat_brief(&self, chat_id: &str, project_path: &str, context: &OrchestrationContext) -> Option<String> {
        let (engine, latest) = self.chat_runs(chat_id, project_path, context, None).into_iter().next()?;
        engine.brief(&latest.id).ok()
    }

    /// The resume_pipeline tool: asks the user first, every time, then goes on with the chat's latest run that can.
    pub async fn chat_resume(&self, chat_id: &str, project_path: &str, context: &OrchestrationContext, instructions: &str, run_id: Option<&str>, signal: StopSignal) -> AppResult<String> {
        let found = self.chat_runs(chat_id, project_path, context, run_id).into_iter().find(|(_, view)| matches!(view.status, RunStatus::Failed | RunStatus::Stopped) || is_paused_on_failure(view));
        let Some((engine, view)) = found else {
            return Err(AppError::Invalid(
                if run_id.is_some() { "That run has neither ended nor paused on a failed stage." } else { "This chat has no failed, stopped or paused pipeline to go on with." }.to_owned(),
            ));
        };
        let at = if is_paused_on_failure(&view) { view.waiting.as_ref().map(|waiting| waiting.stage_id().to_owned()) } else { None };
        let question = UserQuestion {
            tool_name: RESUME_PIPELINE_TOOL.to_owned(),
            input: json!({ "run": view.id, "instructions": instructions }),
            title: format!(
                "{}?",
                match &at {
                    Some(stage) => format!("Retry {} at {stage}", view.title),
                    None => format!("Resume {}", view.title),
                }
            ),
            description: (!instructions.trim().is_empty()).then(|| format!("With these instructions for the next agent: {}", instructions.trim())),
        };
        if !(self.deps.ask_user)(chat_id, question, signal).await {
            return Ok(format!("The user did not resume {}. Ask what they want instead.", view.title));
        }
        let with_instructions = if instructions.trim().is_empty() { "" } else { ", with your instructions" };
        let resumed = Self::go_on(&engine, &view.id, instructions)?;
        let stage = resumed
            .waiting
            .as_ref()
            .map(|waiting| waiting.stage_id().to_owned())
            .or_else(|| resumed.stages.iter().find(|item| matches!(item.status, crate::protocol::StageStatus::Running | crate::protocol::StageStatus::Pending)).map(|item| item.id.clone()));
        let what = match &at {
            Some(stage) => format!("Retrying {}'s {stage}", view.title),
            None => format!("Resumed {}{}", view.title, stage.map(|stage| format!(" at {stage}")).unwrap_or_default()),
        };
        Ok(format!("{what}{with_instructions}. It shows in this chat; you'll hear how it ends."))
    }

    /// Called by a chat's run_pipeline tool; the answer resolves once the user starts or declines the pipeline.
    pub fn propose(&self, chat_id: &str, project_path: &str, context: &OrchestrationContext, pipeline: &str, inputs: Map<String, Value>, repo: Option<String>) -> AppResult<Proposed> {
        if !catalog(context).pipelines.iter().any(|item| item.name == pipeline) {
            return Err(AppError::Invalid(format!("there is no pipeline \"{pipeline}\"")));
        }
        let proposal = PipelineProposal { proposal_id: uuid::Uuid::new_v4().to_string(), pipeline: pipeline.to_owned(), inputs, repo };
        let (resolve, answer) = oneshot::channel();
        locked(&self.proposals)
            .insert(proposal.proposal_id.clone(), Proposal { chat_id: chat_id.to_owned(), project_path: project_path.to_owned(), proposal: proposal.clone(), context: context.clone(), resolve });
        self.emit_proposal(chat_id, &proposal, "pending");
        Ok(Proposed { answer })
    }

    /// The user's decision on a proposal: starts the run or declines.
    pub fn respond_proposal(&self, params: &ProposalResponse) -> AppResult<Option<RunView>> {
        let Some(mut entry) = locked(&self.proposals).remove(&params.proposal_id) else {
            return Err(AppError::Invalid("That proposal is no longer open.".to_owned()));
        };
        entry.context = params.orchestration.clone();
        entry.project_path = params.project_path.clone();
        if !params.accept {
            self.emit_proposal(&entry.chat_id, &entry.proposal, "declined");
            let _ = entry.resolve.send(PROPOSAL_DECLINED_TEXT.to_owned());
            return Ok(None);
        }
        let started = self.start(&StartParams {
            project_path: entry.project_path.clone(),
            chat_id: entry.chat_id.clone(),
            pipeline: entry.proposal.pipeline.clone(),
            inputs: params.inputs.clone().unwrap_or_else(|| entry.proposal.inputs.clone()),
            repo: entry.proposal.repo.clone(),
            model: params.model.clone(),
            orchestration: entry.context.clone(),
        });
        match started {
            Ok(view) => {
                self.emit_proposal(&entry.chat_id, &entry.proposal, "started");
                let _ = entry.resolve.send(format!("The user started \"{}\". It runs beside this chat; its outcome will be added to the conversation. Do not do the same work yourself.", view.title));
                Ok(Some(view))
            }
            Err(error) => {
                self.emit_proposal(&entry.chat_id, &entry.proposal, "declined");
                let _ = entry.resolve.send(format!("Not started: {error}"));
                Err(error)
            }
        }
    }

    /// Declines every open proposal of a chat that closes.
    pub fn cancel_chat(&self, chat_id: &str) {
        let closed: Vec<Proposal> = {
            let mut proposals = locked(&self.proposals);
            let ids: Vec<String> = proposals.iter().filter(|(_, entry)| entry.chat_id == chat_id).map(|(id, _)| id.clone()).collect();
            ids.into_iter().filter_map(|id| proposals.remove(&id)).collect()
        };
        for entry in closed {
            self.emit_proposal(&entry.chat_id, &entry.proposal, "declined");
            let _ = entry.resolve.send(CHAT_CLOSED_TEXT.to_owned());
        }
    }

    fn emit_proposal(&self, chat_id: &str, proposal: &PipelineProposal, outcome: &str) {
        let event = json!({
            "kind": "pipeline_proposal",
            "id": format!("proposal:{}", proposal.proposal_id),
            "ts": crate::engine::now_ms(),
            "category": "system",
            "parentToolUseId": null,
            "proposal": proposal,
            "outcome": outcome,
        });
        (self.deps.emit)(chat_id, event);
    }

    fn engine_for(&self, project_path: &str, context: &OrchestrationContext) -> PipelineEngine {
        let mut projects = locked(&self.projects);
        let entry = projects.entry(project_path.to_owned()).or_insert_with(|| self.new_engine(project_path, context));
        *locked(&entry.context) = context.clone();
        let (defs, problems) = load_pipelines(&context.pipelines);
        for problem in problems {
            (self.deps.log)(&format!("pipeline problem: {problem}"));
        }
        entry.engine.set_defs(defs.into_iter().map(with_sync_base).collect());
        entry.engine.clone()
    }

    fn new_engine(&self, project_path: &str, context: &OrchestrationContext) -> ProjectEngine {
        let shared = Arc::new(Mutex::new(context.clone()));
        let current: Arc<dyn Fn() -> OrchestrationContext + Send + Sync> = {
            let shared = Arc::clone(&shared);
            Arc::new(move || locked(&shared).clone())
        };
        let executors: Arc<dyn Executors> = match &self.deps.executors {
            Some(factory) => factory(current),
            None => {
                let sessions = Arc::clone(&self.stage_sessions);
                let log = Arc::clone(&self.deps.log);
                Arc::new(RealExecutors::new(RealExecutorsDeps {
                    context: current,
                    project: PathBuf::from(project_path),
                    runs_dir: self.root.clone(),
                    launcher: self.deps.launcher.clone(),
                    permissions: Arc::clone(&self.deps.permissions),
                    log: Arc::clone(&self.deps.log),
                    on_session: Some(Arc::new(move |id| {
                        if let Err(error) = sessions.add(id) {
                            log(&format!("stage session not remembered: {error}"));
                        }
                    })),
                }))
            }
        };
        let store = RunStore::new(&self.root, project_path);
        let saved = store.load();
        let log = Arc::clone(&self.deps.log);
        let emit = Arc::clone(&self.deps.emit);
        let ended_emit = Arc::clone(&self.deps.emit);
        let cancel = Arc::clone(&self.deps.cancel_approvals);
        let add_context = Arc::clone(&self.deps.add_chat_context);
        let engine = PipelineEngine::new(
            executors,
            Arc::new(move |runs: &[RunState]| {
                if let Err(error) = store.save(runs) {
                    log(&format!("pipeline runs not saved: {error}"));
                }
            }),
            Arc::new(move |view: RunView| {
                let chat_id = view.chat_id.clone();
                let event = json!({ "kind": "pipeline_run", "id": format!("run:{}", view.id), "ts": view.updated_at, "category": "system", "parentToolUseId": null, "run": view });
                emit(&chat_id, event);
            }),
            Arc::new(move |run: &RunState, text: &str| {
                cancel(&run_owner(&run.id));
                let level = match run.status {
                    RunStatus::Done => "info",
                    RunStatus::Stopped => "warning",
                    _ => "error",
                };
                let event = json!({
                    "kind": "notice",
                    "id": format!("run-ended:{}:{}", run.id, run.updated_at),
                    "ts": crate::engine::now_ms(),
                    "category": "system",
                    "parentToolUseId": null,
                    "level": level,
                    "text": text.lines().next().unwrap_or(text),
                });
                ended_emit(&run.chat_id, event);
                add_context(&run.chat_id, &format!("(A pipeline ran beside this chat.) {text}"));
            }),
            saved,
        );
        ProjectEngine { engine, context: shared }
    }

    /// Answers one `pipeline.*` or `orchestration.*` method with the sidecar's parameters and results.
    pub async fn handle(&self, method: &str, params: Value) -> AppResult<Value> {
        fn read<T: for<'de> Deserialize<'de>>(params: Value) -> AppResult<T> {
            serde_json::from_value(params).map_err(|error| AppError::Invalid(format!("bad parameters: {error}")))
        }
        fn write<T: serde::Serialize>(value: T) -> AppResult<Value> {
            serde_json::to_value(value).map_err(|error| AppError::Invalid(error.to_string()))
        }
        match method {
            "orchestration.catalog" => write(self.catalog(&read::<CatalogParams>(params)?.orchestration)),
            "orchestration.script" => self.script(&read(params)?).await,
            "pipeline.list" => {
                let params: ListParams = read(params)?;
                write(self.list(&params.project_path, &params.orchestration))
            }
            "pipeline.start" => write(self.start(&read(params)?)?),
            "pipeline.answer" => self.answer(&read(params)?).map(|()| Value::Null),
            "pipeline.stop" => self.stop(&read(params)?).map(|()| Value::Null),
            "pipeline.dismiss" => self.dismiss(&read(params)?).map(|()| Value::Null),
            "pipeline.resume" => write(self.resume(&read(params)?)?),
            PROPOSAL_METHOD => write(self.respond_proposal(&read(params)?)?),
            other => Err(AppError::Invalid(format!("unknown method {other}"))),
        }
    }
}

/// A permission handler that refuses every request, for hosts with no one to ask.
pub fn deny_all() -> PermissionHandler {
    Arc::new(|_| Box::pin(async { Err("No one is there to approve this tool call.".to_owned()) }))
}
