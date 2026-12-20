//! The engine's real hands: plugin scripts as processes, agent stages as `claude` sessions, git for branches.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;

use cucicode_agent::session::Launcher;
use cucicode_agent::stage::{run_stage, PermissionHandler, SessionHandler, StageHooks, StageRequest};
use cucicode_core::error::AppResult;
use cucicode_core::settings::cucicode::{read_chat_provider, ChatProviderChoice};

use crate::executors::{AgentOutcome, AgentRequest, Executors, ScriptOutcome, ScriptRequest};
use crate::protocol::OrchestrationContext;
use crate::repos::{base_name, changed_files, ensure_branch, file_diff, read_repo, sync_base, RepoInfo};
use crate::reserved_env::allowed_plugin_env;
use crate::scripts::{arg_env, run_script, SCRIPT_TIMEOUT};
use crate::step_line::step_line;

const CAVEMAN_SUBAGENT_MATCHER: &str = "CAVEMAN_SUBAGENT_MATCHER";
const PONYTAIL_SUBAGENT_MATCHER: &str = "PONYTAIL_SUBAGENT_MATCHER";
const CAVEMAN_DEFAULT_MODE: &str = "CAVEMAN_DEFAULT_MODE";
const TEAM_AGENTS_KEEP_THEIR_VOICE: &str = "^(?!nexttech-toolkit:|cucicode:|cucicode-extras:)";
const STAGES_STAY_IN_PROSE: &str = "off";
const CREDENTIAL_OVERRIDES: [&str; 3] = ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "CLAUDE_CODE_OAUTH_TOKEN"];
const ORCH_REPOS: &str = "ORCH_REPOS";

/// Who owns a pipeline stage's permission requests: the run, not the chat that shows them.
pub fn run_owner(run_id: &str) -> String {
    format!("pipeline:{run_id}")
}

/// Answers a stage's permission requests for a chat, with the label the card shows and the owner that can cancel them.
pub type PermissionFactory = Arc<dyn Fn(&str, &str, &str) -> PermissionHandler + Send + Sync>;

/// What the real executors need from their host.
#[derive(Clone)]
pub struct RealExecutorsDeps {
    pub context: Arc<dyn Fn() -> OrchestrationContext + Send + Sync>,
    /// The project the runs belong to, whose chat provider its stages use.
    pub project: PathBuf,
    pub runs_dir: PathBuf,
    pub launcher: Launcher,
    pub permissions: PermissionFactory,
    pub log: Arc<dyn Fn(&str) + Send + Sync>,
    pub on_session: Option<SessionHandler>,
}

fn put(env: &mut HashMap<String, String>, name: &str, value: &str) {
    if cfg!(windows) {
        env.retain(|existing, _| !existing.eq_ignore_ascii_case(name));
    }
    env.insert(name.to_owned(), value.to_owned());
}

/// The environment of every process and session a pipeline starts: the host's variables, the plugin's settings and keys,
/// answer styles that keep stages in plain prose, and no credential overrides.
pub fn plugin_environment(context: &OrchestrationContext, extra: &BTreeMap<String, String>) -> HashMap<String, String> {
    process_environment(&context.env, extra)
}

/// [`plugin_environment`] from the plugin context's variables alone.
pub fn process_environment(plugin_env: &BTreeMap<String, String>, extra: &BTreeMap<String, String>) -> HashMap<String, String> {
    let mut env: HashMap<String, String> = HashMap::new();
    for (name, value) in [(CAVEMAN_SUBAGENT_MATCHER, TEAM_AGENTS_KEEP_THEIR_VOICE), (PONYTAIL_SUBAGENT_MATCHER, TEAM_AGENTS_KEEP_THEIR_VOICE), (CAVEMAN_DEFAULT_MODE, STAGES_STAY_IN_PROSE)] {
        env.insert(name.to_owned(), value.to_owned());
    }
    for (name, value) in std::env::vars() {
        put(&mut env, &name, &value);
    }
    let plugin_env = allowed_plugin_env(plugin_env);
    for (name, value) in plugin_env.iter().chain(extra) {
        put(&mut env, name, value);
    }
    for name in CREDENTIAL_OVERRIDES {
        env.remove(name);
    }
    env
}

/// The engine's real executors.
pub struct RealExecutors {
    deps: RealExecutorsDeps,
}

impl RealExecutors {
    /// Real executors over their host's context, folders and callbacks.
    pub fn new(deps: RealExecutorsDeps) -> Self {
        Self { deps }
    }

    fn run_file(&self, run_id: &str, name: &str, text: &str) -> AppResult<String> {
        std::fs::create_dir_all(&self.deps.runs_dir)?;
        let safe: String = name.chars().map(|character| if character.is_ascii_alphanumeric() || matches!(character, '_' | '.' | '-') { character } else { '_' }).collect();
        let file = self.deps.runs_dir.join(format!("{run_id}-{safe}"));
        std::fs::write(&file, text)?;
        Ok(file.to_string_lossy().into_owned())
    }
}

/// The chat provider of the project a stage works in: the first stored choice found in the run's project, the stage's
/// folder and its parents, then the project's repositories. The project comes first because a stage may work in a
/// worktree outside it, such as a pull request's checkout.
pub fn stage_provider(project: &Path, cwd: &str, repos: &[String]) -> ChatProviderChoice {
    std::iter::once(project.to_path_buf())
        .chain(Path::new(cwd).ancestors().map(Path::to_path_buf))
        .chain(repos.iter().map(PathBuf::from))
        .find_map(|folder| read_chat_provider(&folder).ok().filter(|choice| choice.provider.is_some()))
        .unwrap_or_default()
}

#[async_trait]
impl Executors for RealExecutors {
    fn plugin_name(&self) -> String {
        (self.deps.context)().plugin_name
    }

    fn temp_dir(&self) -> String {
        std::env::temp_dir().to_string_lossy().into_owned()
    }

    async fn repos(&self, scope: &[String]) -> AppResult<Vec<RepoInfo>> {
        Ok(scope.iter().map(|path| read_repo(path)).collect())
    }

    async fn script(&self, request: ScriptRequest) -> ScriptOutcome {
        let context = (self.deps.context)();
        let mut extra = arg_env(&request.args).into_iter().collect::<BTreeMap<_, _>>();
        extra.extend(request.env);
        let result = run_script(&context.plugin_path, &request.script, &request.repo, &plugin_environment(&context, &extra), SCRIPT_TIMEOUT, request.signal.as_ref()).await;
        ScriptOutcome { output: result.output, exit_code: result.exit_code, stdout: Some(result.stdout) }
    }

    async fn agent(&self, request: AgentRequest) -> AgentOutcome {
        let context = (self.deps.context)();
        let label = format!("{} (pipeline stage {})", request.agent.as_deref().unwrap_or("skill"), request.stage_id);
        let mut repos: Vec<&str> = vec![request.cwd.as_str()];
        repos.extend(request.additional.iter().map(String::as_str));
        let extra = BTreeMap::from([(ORCH_REPOS.to_owned(), serde_json::to_string(&repos).unwrap_or_else(|_| "[]".to_owned()))]);
        let prompt = if context.context.is_empty() { request.prompt.clone() } else { format!("{}\n\n{}", context.context, request.prompt) };
        let picked = request.provider.is_some();
        let choice = match &request.provider {
            Some(provider) => ChatProviderChoice { provider: Some(provider.clone()), model: request.model.clone() },
            None => stage_provider(&self.deps.project, &request.cwd, &context.repos),
        };
        let opencode = cucicode_agent::opencode::wants_opencode(choice.provider.as_deref());
        let stage = StageRequest {
            cwd: PathBuf::from(&request.cwd),
            additional_dirs: request.additional.iter().map(PathBuf::from).collect(),
            prompt,
            agent: request.agent.clone(),
            model: if opencode && !picked { choice.model.clone() } else { request.model.clone() },
            resume: request.resume.clone(),
            json_schema: request.schema.clone(),
            read_only: request.read_only,
            plugin_dir: Some(PathBuf::from(&context.plugin_path)),
            env: plugin_environment(&context, &extra),
            provider: choice.provider.clone(),
        };
        let activity = request.activity.clone();
        let cwd = request.cwd.clone();
        let log = Arc::clone(&self.deps.log);
        let stage_id = request.stage_id.clone();
        let hooks = StageHooks {
            on_tool: Some(Arc::new(move |name, input| {
                if let Some(activity) = &activity {
                    activity(&step_line(name, input, &cwd));
                }
            })),
            on_session: self.deps.on_session.clone(),
            on_permission: Some((self.deps.permissions)(&request.chat_id, &label, &run_owner(&request.run_id))),
            on_log: Some(Arc::new(move |line| log(&format!("[stage {stage_id}] {line}")))),
        };
        let outcome = run_stage(&self.deps.launcher, &stage, &hooks, &request.signal).await;
        AgentOutcome { ok: outcome.ok, report: outcome.report, result: outcome.result, session_id: outcome.session_id, turns: outcome.turns, cost: outcome.cost }
    }

    async fn ensure_branch(&self, repo: &str, name: &str, from: Option<&str>, strict: bool) -> AppResult<()> {
        ensure_branch(repo, name, from, strict).await
    }

    async fn sync_base(&self, repo: &str, base: Option<&str>) -> AppResult<String> {
        sync_base(repo, base).await
    }

    async fn changed_files(&self, repo: &str, base: Option<&str>) -> AppResult<Vec<String>> {
        changed_files(repo, base).await
    }

    async fn file_diff(&self, repo: &str, base: &str, file: &str) -> AppResult<String> {
        file_diff(repo, base, file).await
    }

    fn exists(&self, path: &str) -> bool {
        Path::new(path).exists()
    }

    fn write_summary(&self, run_id: &str, repo: &str, text: &str) -> AppResult<String> {
        self.run_file(run_id, &format!("{}.md", base_name(repo)), text)
    }

    fn write_file(&self, run_id: &str, name: &str, text: &str) -> AppResult<String> {
        self.run_file(run_id, name, text)
    }
}
