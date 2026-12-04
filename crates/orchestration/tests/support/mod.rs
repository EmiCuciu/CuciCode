#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Map, Value};

use cucicode_agent::stage::BoxFuture;
use cucicode_core::error::{AppError, AppResult};
use cucicode_orchestration::definition::{parse_pipeline, PipelineDef};
use cucicode_orchestration::engine::PipelineEngine;
use cucicode_orchestration::executors::{AgentOutcome, AgentRequest, Executors, ScriptOutcome, ScriptRequest};
use cucicode_orchestration::naming::Naming;
use cucicode_orchestration::protocol::{OrchestrationContext, PipelineFile, RunView};
use cucicode_orchestration::repos::{BranchFlow, ComponentInfo, RepoInfo};
use cucicode_orchestration::state::{RunState, StartRequest};

pub type AgentFn = Arc<dyn Fn(AgentRequest) -> BoxFuture<AgentOutcome> + Send + Sync>;
pub type ScriptFn = Arc<dyn Fn(&ScriptRequest) -> ScriptOutcome + Send + Sync>;
pub type EnsureFn = Arc<dyn Fn(String, String, Option<String>, bool) -> BoxFuture<AppResult<()>> + Send + Sync>;
pub type EnsureCall = (String, String, Option<String>, bool);
pub type ChangedFn = Arc<dyn Fn(&str, Option<&str>) -> Vec<String> + Send + Sync>;

pub fn script_ok(output: &str) -> ScriptOutcome {
    ScriptOutcome { output: output.to_owned(), exit_code: Some(0), stdout: None }
}

pub fn script_exit(output: &str, code: i32) -> ScriptOutcome {
    ScriptOutcome { output: output.to_owned(), exit_code: Some(code), stdout: None }
}

pub fn agent_ok(report: &str, result: Option<Value>) -> AgentOutcome {
    AgentOutcome { ok: true, report: report.to_owned(), result: result.and_then(|value| value.as_object().cloned()), ..AgentOutcome::default() }
}

pub fn ready(outcome: AgentOutcome) -> BoxFuture<AgentOutcome> {
    Box::pin(async move { outcome })
}

pub fn agent_fn(handler: impl Fn(&AgentRequest) -> AgentOutcome + Send + Sync + 'static) -> AgentFn {
    Arc::new(move |request| ready(handler(&request)))
}

pub fn script_fn(handler: impl Fn(&ScriptRequest) -> ScriptOutcome + Send + Sync + 'static) -> ScriptFn {
    Arc::new(handler)
}

pub struct Fake {
    pub repos: Mutex<Vec<RepoInfo>>,
    pub script: Mutex<ScriptFn>,
    pub agent: Mutex<AgentFn>,
    pub ensure: Mutex<EnsureFn>,
    pub changed: Mutex<ChangedFn>,
    pub diff: Mutex<String>,
    pub exists: Mutex<bool>,
    pub scripts: Mutex<Vec<ScriptRequest>>,
    pub agents: Mutex<Vec<AgentRequest>>,
    pub ensures: Mutex<Vec<EnsureCall>>,
    pub changed_calls: Mutex<Vec<(String, Option<String>)>>,
    pub diffs: Mutex<Vec<(String, String, String)>>,
    pub files: Mutex<Vec<(String, String, String)>>,
}

impl Fake {
    pub fn new(repos: Vec<RepoInfo>, script: ScriptFn, agent: AgentFn) -> Arc<Self> {
        Arc::new(Self {
            repos: Mutex::new(repos),
            script: Mutex::new(script),
            agent: Mutex::new(agent),
            ensure: Mutex::new(Arc::new(|_, _, _, _| Box::pin(async { Ok(()) }))),
            changed: Mutex::new(Arc::new(|_, _| vec!["src/a.ts".to_owned()])),
            diff: Mutex::new("@@ -1,3 +1,4 @@\n a\n b\n+c\n d\n".to_owned()),
            exists: Mutex::new(true),
            scripts: Mutex::default(),
            agents: Mutex::default(),
            ensures: Mutex::default(),
            changed_calls: Mutex::default(),
            diffs: Mutex::default(),
            files: Mutex::default(),
        })
    }

    pub fn agent_calls(&self) -> Vec<AgentRequest> {
        self.agents.lock().unwrap().clone()
    }

    pub fn script_calls(&self) -> Vec<ScriptRequest> {
        self.scripts.lock().unwrap().clone()
    }

    pub fn agents_named(&self, name: &str) -> Vec<AgentRequest> {
        self.agent_calls().into_iter().filter(|request| request.agent.as_deref() == Some(name)).collect()
    }

    pub fn ran_script(&self, name: &str) -> bool {
        self.script_calls().iter().any(|request| request.script == name)
    }

    pub fn file_named(&self, name: &str) -> Option<String> {
        self.files.lock().unwrap().iter().find(|(_, file, _)| file == name).map(|(_, _, text)| text.clone())
    }

    pub fn set_repos(&self, repos: Vec<RepoInfo>) {
        *self.repos.lock().unwrap() = repos;
    }

    pub fn set_script(&self, script: ScriptFn) {
        *self.script.lock().unwrap() = script;
    }

    pub fn set_changed(&self, changed: impl Fn(&str, Option<&str>) -> Vec<String> + Send + Sync + 'static) {
        *self.changed.lock().unwrap() = Arc::new(changed);
    }

    pub fn set_ensure(&self, ensure: EnsureFn) {
        *self.ensure.lock().unwrap() = ensure;
    }
}

#[async_trait]
impl Executors for Fake {
    fn plugin_name(&self) -> String {
        "kit".to_owned()
    }

    fn temp_dir(&self) -> String {
        "/tmp".to_owned()
    }

    async fn repos(&self, scope: &[String]) -> AppResult<Vec<RepoInfo>> {
        Ok(self.repos.lock().unwrap().iter().filter(|repo| scope.contains(&repo.path)).cloned().collect())
    }

    async fn script(&self, request: ScriptRequest) -> ScriptOutcome {
        let handler = Arc::clone(&self.script.lock().unwrap());
        let outcome = handler(&request);
        self.scripts.lock().unwrap().push(request);
        outcome
    }

    async fn agent(&self, request: AgentRequest) -> AgentOutcome {
        let handler = Arc::clone(&self.agent.lock().unwrap());
        self.agents.lock().unwrap().push(request.clone());
        handler(request).await
    }

    async fn ensure_branch(&self, repo: &str, name: &str, from: Option<&str>, strict: bool) -> AppResult<()> {
        let handler = Arc::clone(&self.ensure.lock().unwrap());
        self.ensures.lock().unwrap().push((repo.to_owned(), name.to_owned(), from.map(str::to_owned), strict));
        handler(repo.to_owned(), name.to_owned(), from.map(str::to_owned), strict).await
    }

    async fn changed_files(&self, repo: &str, base: Option<&str>) -> AppResult<Vec<String>> {
        self.changed_calls.lock().unwrap().push((repo.to_owned(), base.map(str::to_owned)));
        let handler = Arc::clone(&self.changed.lock().unwrap());
        Ok(handler(repo, base))
    }

    async fn file_diff(&self, repo: &str, base: &str, file: &str) -> AppResult<String> {
        self.diffs.lock().unwrap().push((repo.to_owned(), base.to_owned(), file.to_owned()));
        Ok(self.diff.lock().unwrap().clone())
    }

    fn exists(&self, _path: &str) -> bool {
        *self.exists.lock().unwrap()
    }

    fn write_summary(&self, _run_id: &str, _repo: &str, _text: &str) -> AppResult<String> {
        Ok("/tmp/summary.md".to_owned())
    }

    fn write_file(&self, run_id: &str, name: &str, text: &str) -> AppResult<String> {
        self.files.lock().unwrap().push((run_id.to_owned(), name.to_owned(), text.to_owned()));
        Ok(format!("/tmp/{name}"))
    }
}

pub struct Harness {
    pub engine: PipelineEngine,
    pub x: Arc<Fake>,
    pub views: Arc<Mutex<Vec<RunView>>>,
    pub ended: Arc<Mutex<Vec<(RunState, String)>>>,
}

impl Harness {
    pub fn new(x: Arc<Fake>, defs: Vec<PipelineDef>) -> Self {
        Self::with(x, defs, Vec::new(), Duration::from_millis(5))
    }

    pub fn with(x: Arc<Fake>, defs: Vec<PipelineDef>, saved: Vec<RunState>, interval: Duration) -> Self {
        let views: Arc<Mutex<Vec<RunView>>> = Arc::default();
        let ended: Arc<Mutex<Vec<(RunState, String)>>> = Arc::default();
        let (shown, finished) = (Arc::clone(&views), Arc::clone(&ended));
        let engine = PipelineEngine::with_activity_interval(
            Arc::clone(&x) as Arc<dyn Executors>,
            Arc::new(|_| {}),
            Arc::new(move |view| shown.lock().unwrap().push(view)),
            Arc::new(move |run, text| finished.lock().unwrap().push((run.clone(), text.to_owned()))),
            saved,
            interval,
        );
        engine.set_defs(defs);
        Self { engine, x, views, ended }
    }

    pub fn last(&self) -> RunView {
        self.views.lock().unwrap().last().cloned().expect("no run view yet")
    }

    pub fn view_count(&self) -> usize {
        self.views.lock().unwrap().len()
    }

    pub fn ended_texts(&self) -> Vec<String> {
        self.ended.lock().unwrap().iter().map(|(_, text)| text.clone()).collect()
    }

    pub async fn settle(&self) {
        settle(&self.engine).await;
    }
}

pub async fn pause(millis: u64) {
    tokio::time::sleep(Duration::from_millis(millis)).await;
}

pub async fn settle(engine: &PipelineEngine) {
    pause(10).await;
    for _ in 0..600 {
        if engine.is_idle() {
            pause(10).await;
            if engine.is_idle() {
                return;
            }
        }
        pause(5).await;
    }
}

pub fn def(source: Value) -> PipelineDef {
    parse_pipeline(&source, "pipeline").unwrap()
}

pub fn start(pipeline: &str, scope: &[&str], mode: &str, inputs: Value) -> StartRequest {
    StartRequest {
        pipeline: pipeline.to_owned(),
        project_path: "/w".to_owned(),
        chat_id: "c".to_owned(),
        inputs: inputs.as_object().cloned().unwrap_or_default(),
        scope: scope.iter().map(|path| (*path).to_owned()).collect(),
        mode: mode.to_owned(),
    }
}

pub fn repo(path: &str, name: &str, components: &[(&str, &str, &str, &str)], base: &str, hotfix_base: Option<&str>, sections: &[&str]) -> RepoInfo {
    RepoInfo {
        path: path.to_owned(),
        name: name.to_owned(),
        components: components
            .iter()
            .map(|(id, kind, stack, folder)| ComponentInfo { id: (*id).to_owned(), kind: (*kind).to_owned(), stack: (*stack).to_owned(), path: (*folder).to_owned() })
            .collect(),
        branches: Some(BranchFlow { base: base.to_owned(), protected: vec!["main".to_owned()], hotfix_base: hotfix_base.map(str::to_owned), naming: None::<Naming> }),
        sections: sections.iter().map(|section| (*section).to_owned()).collect(),
    }
}

pub fn api() -> RepoInfo {
    repo("/w/api", "api", &[("api", "backend", "java-maven", ".")], "development", Some("main"), &["branches", "components"])
}

pub fn web() -> RepoInfo {
    repo("/w/web", "web", &[("web", "frontend", "angular", ".")], "development", None, &["components"])
}

pub fn context(repos: &[&str], pipelines: Vec<(&str, Value)>) -> OrchestrationContext {
    OrchestrationContext {
        plugin_name: "kit".to_owned(),
        plugin_path: "/plugin".to_owned(),
        load_explicitly: false,
        env: BTreeMap::new(),
        context: String::new(),
        repos: repos.iter().map(|path| (*path).to_owned()).collect(),
        mode: "normal".to_owned(),
        pipelines: pipelines.into_iter().map(|(file, definition)| PipelineFile { file: file.to_owned(), definition: Some(definition), error: None }).collect(),
    }
}

pub fn object(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

pub fn failing(message: &str) -> AppError {
    AppError::Invalid(message.to_owned())
}

pub fn ship_source() -> Value {
    json!({
        "name": "ship-ticket",
        "title": "Ship a ticket",
        "inputs": {
            "ticket": { "label": "Ticket", "required": true },
            "requirement": { "label": "Requirement", "type": "text", "required": true },
            "target": { "label": "Target branch" }
        },
        "stages": [
            { "id": "branch", "branch": { "ticket": "{{inputs.ticket}}", "from": "{{inputs.target}}" } },
            { "id": "plan", "agent": "planner", "scope": "product", "prompt": "Plan {{inputs.ticket}}: {{inputs.requirement}}", "result": { "title": "string", "components": { "array": "component" } }, "gate": "approve" },
            { "id": "implement", "for_each": "plan.components", "agent_by_kind": { "backend": "backend-dev", "frontend": "frontend-dev" }, "require_changes": true, "prompt": "Build {{component.id}}. {{plan.report}}" },
            { "id": "verify", "for_each": "plan.components", "script": "scripts/run-tests.py", "args": { "component": "{{component.id}}" }, "on_fail": { "fix_with": "implement", "max_rounds": 2 } },
            { "id": "review", "for_each": "plan.components", "review": { "always": ["code-reviewer"], "when": { "ui-reviewer": ["scripts/ui-changed.js"] } }, "on_blocking": { "fix_with": "implement", "max_rounds": 1 } }
        ]
    })
}

pub fn review_source() -> Value {
    json!({
        "name": "review-pr",
        "title": "Review a PR",
        "report": "review",
        "inputs": { "pr": { "label": "Pull request", "type": "pick", "source": "scripts/list-prs.py", "required": true } },
        "stages": [
            { "id": "checkout", "per": "project", "script": "scripts/pr-checkout.py", "args": { "prs": "{{inputs.pr}}" } },
            { "id": "review", "targets": "checkout.targets", "review": { "always": ["code-reviewer"], "when": { "ui-reviewer": ["scripts/ui-changed.js"] } }, "on_blocking": "report" },
            {
                "id": "comment",
                "run_if": "review.has_comments",
                "script": "scripts/pr-comment.py",
                "args": { "comments_file": "{{json_file:review.comments}}" },
                "per": "project",
                "confirm": { "text": "Post these findings on the PRs?", "show": "review", "edit": "review.comments", "skippable": true }
            },
            { "id": "cleanup", "per": "project", "script": "scripts/pr-cleanup.py" }
        ]
    })
}

pub fn fix_source() -> Value {
    json!({
        "name": "fix-pr-comments",
        "title": "Fix PR comments",
        "inputs": { "pr": { "label": "Pull request", "type": "pick", "source": "scripts/list-prs.py", "required": true } },
        "stages": [
            { "id": "comments", "per": "project", "script": "scripts/pr-comments.py", "args": { "prs": "{{inputs.pr}}" } },
            { "id": "picked", "per": "project", "script": "scripts/pr-picked.py", "args": { "comments_file": "{{json_file:comments.comments}}" }, "confirm": { "text": "Pick the comments to fix", "edit": "comments.comments", "purpose": "fix" } }
        ]
    })
}

pub fn planner_agent() -> AgentFn {
    agent_fn(planner_outcome)
}

pub fn planner_outcome(request: &AgentRequest) -> AgentOutcome {
    match request.agent.as_deref() {
        Some("kit:planner") => agent_ok("Plan", Some(json!({ "title": "Revoke", "components": ["api"] }))),
        Some("kit:code-reviewer") => agent_ok("", Some(json!({ "blocking": false, "findings": "" }))),
        _ => agent_ok("built", None),
    }
}
