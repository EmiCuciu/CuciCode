#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use cucicode_core::error::AppResult;
use cucicode_core::projects::Project;
use cucicode_native::bridge::PipelineSetup;
use cucicode_native::pipelines::host::PluginSource;
use cucicode_native::pipelines::model::PluginOverview;
use cucicode_orchestration::definition::catalog_of;
use cucicode_orchestration::executors::{AgentOutcome, AgentRequest, Executors, ScriptOutcome, ScriptRequest};
use cucicode_orchestration::manifest::{ArgKind, Command, CommandArg, CommandKind, Manifest, ScriptRef, TaskPipeline, Tasks};
use cucicode_orchestration::orchestrator::ExecutorsFactory;
use cucicode_orchestration::protocol::{OrchestrationContext, PipelineFile};
use cucicode_orchestration::repos::{BranchFlow, ComponentInfo, RepoInfo};
use cucicode_orchestration::{RepoState, RepoStatus};
use serde_json::{json, Value};

pub const PLUGIN_NAME: &str = "kit";
pub const PIPELINE: &str = "ship";
pub const ONBOARDING: &str = "onboarding";
pub const VERIFY_SCRIPT: &str = "scripts/run-tests.py";
pub const UNONBOARDED_REPO: &str = "/w/unonboarded";

pub fn plugin_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/plugin")
}

pub fn mcp_cli() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/agent/tests/fixtures/fake-mcp-claude.mjs")
}

/// What the fake stage executors do when a run asks them for something.
#[derive(Default)]
pub struct Behavior {
    pub verify_fails: AtomicBool,
    pub verify_runs: AtomicUsize,
    pub planned: AtomicUsize,
}

struct FakeExecutors {
    repos: Vec<RepoInfo>,
    behavior: Arc<Behavior>,
}

#[async_trait]
impl Executors for FakeExecutors {
    fn plugin_name(&self) -> String {
        PLUGIN_NAME.to_owned()
    }

    fn temp_dir(&self) -> String {
        std::env::temp_dir().display().to_string()
    }

    async fn repos(&self, scope: &[String]) -> AppResult<Vec<RepoInfo>> {
        Ok(self.repos.iter().filter(|repo| scope.contains(&repo.path)).cloned().collect())
    }

    async fn script(&self, request: ScriptRequest) -> ScriptOutcome {
        if request.script != VERIFY_SCRIPT {
            return ScriptOutcome { output: "ok".to_owned(), exit_code: Some(0), stdout: None };
        }
        self.behavior.verify_runs.fetch_add(1, Ordering::SeqCst);
        if self.behavior.verify_fails.load(Ordering::SeqCst) {
            ScriptOutcome { output: "2 tests failed".to_owned(), exit_code: Some(1), stdout: None }
        } else {
            ScriptOutcome { output: "PASS".to_owned(), exit_code: Some(0), stdout: None }
        }
    }

    async fn agent(&self, request: AgentRequest) -> AgentOutcome {
        if request.agent.as_deref() == Some("kit:planner") {
            self.behavior.planned.fetch_add(1, Ordering::SeqCst);
            return AgentOutcome { ok: true, report: "Plan: change the shop.".to_owned(), result: json!({ "title": "Fix", "components": ["shop"] }).as_object().cloned(), ..AgentOutcome::default() };
        }
        AgentOutcome { ok: true, report: "done".to_owned(), ..AgentOutcome::default() }
    }

    async fn ensure_branch(&self, _: &str, _: &str, _: Option<&str>, _: bool) -> AppResult<()> {
        Ok(())
    }

    async fn changed_files(&self, _: &str, _: Option<&str>) -> AppResult<Vec<String>> {
        Ok(vec!["src/a.ts".to_owned()])
    }

    async fn file_diff(&self, _: &str, _: &str, _: &str) -> AppResult<String> {
        Ok("@@ -1,3 +1,4 @@\n a\n b\n+c\n d\n".to_owned())
    }

    fn exists(&self, _: &str) -> bool {
        true
    }

    fn write_summary(&self, _: &str, _: &str, _: &str) -> AppResult<String> {
        Ok("summary.md".to_owned())
    }

    fn write_file(&self, _: &str, name: &str, _: &str) -> AppResult<String> {
        Ok(name.to_owned())
    }
}

struct FixtureSource {
    overview: PluginOverview,
    status: Vec<RepoStatus>,
}

impl PluginSource for FixtureSource {
    fn overview(&self, _: &Path) -> AppResult<Option<PluginOverview>> {
        Ok(Some(self.overview.clone()))
    }

    fn repo_status(&self, _: &Path) -> Vec<RepoStatus> {
        self.status.clone()
    }
}

struct NoPluginSource;

impl PluginSource for NoPluginSource {
    fn overview(&self, _: &Path) -> AppResult<Option<PluginOverview>> {
        Ok(None)
    }

    fn repo_status(&self, _: &Path) -> Vec<RepoStatus> {
        Vec::new()
    }
}

fn ship_definition() -> Value {
    json!({
        "name": PIPELINE,
        "title": "Ship a ticket",
        "inputs": { "ticket": { "label": "Ticket", "required": true }, "requirement": { "label": "Requirement", "type": "text", "required": true } },
        "stages": [
            { "id": "plan", "agent": "planner", "scope": "product", "prompt": "Plan {{inputs.ticket}}: {{inputs.requirement}}", "result": { "title": "string", "components": { "array": "component" } }, "gate": "approve" },
            { "id": "verify", "for_each": "plan.components", "script": VERIFY_SCRIPT, "args": { "component": "{{component.id}}" } }
        ]
    })
}

fn onboarding_definition() -> Value {
    json!({ "name": ONBOARDING, "title": "Onboard a repo", "inputs": {}, "stages": [{ "id": "detect", "script": "scripts/detect.py" }] })
}

fn repo_info(path: &str, name: &str, component: &str) -> RepoInfo {
    RepoInfo {
        path: path.to_owned(),
        name: name.to_owned(),
        components: vec![ComponentInfo { id: component.to_owned(), kind: "backend".to_owned(), stack: "java-maven".to_owned(), path: ".".to_owned() }],
        branches: Some(BranchFlow { base: "development".to_owned(), protected: vec!["main".to_owned()], hotfix_base: None, naming: None }),
        sections: vec!["branches".to_owned(), "components".to_owned()],
    }
}

fn repo_state(path: &str, name: &str, component: &str, onboarded: bool) -> RepoState {
    RepoState {
        path: PathBuf::from(path),
        name: name.to_owned(),
        onboarded,
        components: vec![component.to_owned()],
        git: true,
        included: true,
        added: true,
        stacks: vec!["java-maven".to_owned()],
        base: Some("development".to_owned()),
        protected: vec!["main".to_owned()],
        hotfix_base: None,
    }
}

fn command(id: &str, label: &str, kind: CommandKind, target: &str, args: Vec<CommandArg>) -> Command {
    Command { id: id.to_owned(), label: label.to_owned(), kind, target: target.to_owned(), prompt: None, args, confirm: None }
}

fn manifest(with_onboarding: bool) -> Manifest {
    let ticket = CommandArg { name: "ticket".to_owned(), label: "Ticket".to_owned(), kind: ArgKind::Line, placeholder: String::new(), required: true };
    Manifest {
        commands: vec![
            command("ship", "Ship", CommandKind::Pipeline, PIPELINE, vec![]),
            command("explain", "Explain", CommandKind::Skill, "explain", vec![ticket]),
            command("hello", "Hello", CommandKind::Script, "scripts/hello.mjs", vec![]),
        ],
        settings: vec![],
        secrets: vec![],
        derived: vec![],
        onboarding: with_onboarding.then(|| ONBOARDING.to_owned()),
        pipelines: vec!["pipelines/ship.yaml".to_owned(), "pipelines/onboarding.yaml".to_owned()],
        tasks: Some(Tasks {
            list: ScriptRef { script: "scripts/tasks.mjs".to_owned(), args: BTreeMap::new() },
            input: "ticket".to_owned(),
            pipelines: vec![TaskPipeline { kind: Some("bug".to_owned()), pipeline: PIPELINE.to_owned() }, TaskPipeline { kind: None, pipeline: PIPELINE.to_owned() }],
        }),
        prs: Some(ScriptRef { script: "scripts/prs.mjs".to_owned(), args: BTreeMap::new() }),
        mockups: None,
        problems: vec![],
    }
}

fn overview(project: &Path, with_onboarding: bool) -> PluginOverview {
    let repo = project.display().to_string();
    let files = vec![
        PipelineFile { file: "pipelines/ship.yaml".to_owned(), definition: Some(ship_definition()), error: None },
        PipelineFile { file: "pipelines/onboarding.yaml".to_owned(), definition: Some(onboarding_definition()), error: None },
    ];
    let context = OrchestrationContext {
        plugin_name: PLUGIN_NAME.to_owned(),
        plugin_path: plugin_folder().display().to_string(),
        load_explicitly: false,
        env: BTreeMap::new(),
        context: String::new(),
        repos: if with_onboarding { vec![repo.clone(), UNONBOARDED_REPO.to_owned()] } else { vec![repo.clone()] },
        mode: "normal".to_owned(),
        pipelines: files.clone(),
    };
    let mut repos = vec![repo_state(&repo, "shop", "shop", true)];
    if with_onboarding {
        repos.push(repo_state(UNONBOARDED_REPO, "unonboarded", "legacy", false));
    }
    PluginOverview {
        plugin_name: PLUGIN_NAME.to_owned(),
        plugin_version: Some("1.0.0".to_owned()),
        plugin_path: plugin_folder().display().to_string(),
        mode: "normal".to_owned(),
        manifest: manifest(with_onboarding),
        repos,
        missing_keys: vec![],
        catalog: catalog_of(&files),
        context,
    }
}

/// A project with a fixture team plugin, fake stage executors and a runs folder of its own.
pub struct Fixture {
    pub project: Project,
    pub setup: PipelineSetup,
    pub behavior: Arc<Behavior>,
    root: PathBuf,
    folder: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn temp_folder(name: &str, label: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("cucicode-native-{label}-{name}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

pub fn fixture(name: &str) -> Fixture {
    fixture_with(name, true)
}

pub fn fixture_with(name: &str, with_onboarding: bool) -> Fixture {
    let folder = temp_folder(name, "project");
    let root = temp_folder(name, "runs");
    let behavior = Arc::new(Behavior::default());
    let repos = vec![repo_info(&folder.display().to_string(), "shop", "shop"), repo_info(UNONBOARDED_REPO, "unonboarded", "legacy")];
    let shared = Arc::clone(&behavior);
    let executors: ExecutorsFactory = Arc::new(move |_| Arc::new(FakeExecutors { repos: repos.clone(), behavior: Arc::clone(&shared) }) as Arc<dyn Executors>);
    let status = vec![RepoStatus { path: folder.clone(), name: "shop".to_owned(), branch: Some("feature/x".to_owned()), dirty: true }];
    let source = Arc::new(FixtureSource { overview: overview(&folder, with_onboarding), status });
    let project = Project { id: format!("project-{name}"), name: name.to_owned(), path: folder.display().to_string(), branch: None, dirty: false, remote_host: None, last_activity: None };
    Fixture { project, setup: PipelineSetup { source, executors: Some(executors), root: Some(root.clone()) }, behavior, root, folder }
}

pub fn without_plugin(name: &str) -> Fixture {
    let mut made = fixture(name);
    made.setup.source = Arc::new(NoPluginSource);
    made
}
