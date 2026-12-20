#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use cucicode_agent::session::Launcher;
use cucicode_core::error::AppResult;
use cucicode_orchestration::executors::Executors;
use cucicode_orchestration::orchestrator::{deny_all, Orchestrator, OrchestratorDeps, ProposalResponse, Proposed};
use cucicode_orchestration::protocol::{OrchestrationContext, RunView};
use cucicode_orchestration::repos::RepoInfo;
use cucicode_orchestration::run_store::{RunStore, StageSessions};
use cucicode_orchestration::state::RunState;
use support::*;

struct Rig {
    orchestrator: Orchestrator,
    events: Arc<Mutex<Vec<Value>>>,
    added: Arc<Mutex<Vec<String>>>,
    cancelled: Arc<Mutex<Vec<String>>>,
    root: PathBuf,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn temp_root(label: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("cucicode-{label}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn monorepo() -> RepoInfo {
    repo("/w/shop", "shop", &[("shop-api", "backend", "java-maven", "backend"), ("shop-web", "frontend", "angular", "frontend")], "development", None, &["branches", "components"])
}

fn shop_context() -> OrchestrationContext {
    context(
        &["/w/shop"],
        vec![(
            "pipelines/ship.yaml",
            json!({ "name": "ship", "title": "Ship", "inputs": { "title": { "label": "Title", "required": true } }, "stages": [{ "id": "commit", "script": "scripts/commit.py" }] }),
        )],
    )
}

fn rig() -> Rig {
    let root = temp_root("runs");
    let events: Arc<Mutex<Vec<Value>>> = Arc::default();
    let added: Arc<Mutex<Vec<String>>> = Arc::default();
    let cancelled: Arc<Mutex<Vec<String>>> = Arc::default();
    let (seen, told, stopped) = (Arc::clone(&events), Arc::clone(&added), Arc::clone(&cancelled));
    let fake = Fake::new(vec![monorepo()], script_fn(|_| script_ok("ok")), agent_fn(|_| agent_ok("done", None)));
    let deps = OrchestratorDeps {
        emit: Arc::new(move |_, event| seen.lock().unwrap().push(event)),
        permissions: Arc::new(|_, _, _| deny_all()),
        cancel_approvals: Arc::new(move |owner| stopped.lock().unwrap().push(owner.to_owned())),
        add_chat_context: Arc::new(move |_, text| told.lock().unwrap().push(text.to_owned())),
        ask_user: Arc::new(|_, _, _| Box::pin(async { true })),
        log: Arc::new(|_| {}),
        launcher: Launcher::claude(),
        root: Some(root.clone()),
        executors: Some(Arc::new(move |_| Arc::clone(&fake) as Arc<dyn Executors>)),
    };
    Rig { orchestrator: Orchestrator::new(deps).unwrap(), events, added, cancelled, root }
}

impl Rig {
    fn outcomes(&self) -> Vec<String> {
        self.events.lock().unwrap().iter().filter(|event| event["kind"] == "pipeline_proposal").map(|event| event["outcome"].as_str().unwrap_or_default().to_owned()).collect()
    }

    fn last_proposal(&self) -> String {
        self.events.lock().unwrap().iter().rev().find(|event| event["kind"] == "pipeline_proposal").and_then(|event| event["proposal"]["proposalId"].as_str().map(str::to_owned)).unwrap_or_default()
    }

    fn respond(&self, accept: bool) -> AppResult<Option<RunView>> {
        self.orchestrator.respond_proposal(&ProposalResponse { project_path: "/w".into(), orchestration: shop_context(), proposal_id: self.last_proposal(), accept, inputs: None, model: None })
    }

    fn propose(&self, inputs: Value) -> Proposed {
        self.orchestrator.propose("/w", "/w", &shop_context(), "ship", object(inputs), None).unwrap()
    }
}

#[tokio::test]
async fn starts_a_proposed_pipeline_only_when_the_user_accepts_and_tells_the_chat_the_outcome() {
    let rig = rig();
    let answer = rig.propose(json!({ "title": "NEX-1: move field" }));
    assert_eq!(rig.outcomes(), ["pending"]);
    let view = rig.respond(true).unwrap().unwrap();
    assert_eq!(view.pipeline, "ship");
    assert!(answer.answer().await.contains("started \"Ship\""));
    pause(300).await;
    assert_eq!(rig.outcomes(), ["pending", "started"]);
    assert!(rig.added.lock().unwrap().last().unwrap().contains("Ship finished"));
    assert!(rig.cancelled.lock().unwrap().contains(&format!("pipeline:{}", view.id)));
}

#[tokio::test]
async fn closes_a_declined_proposal_a_failed_start_and_a_closed_chat() {
    let rig = rig();
    let declined = rig.propose(json!({ "title": "x" }));
    rig.respond(false).unwrap();
    assert!(declined.answer().await.contains("declined"));

    let failing = rig.propose(json!({}));
    assert!(rig.respond(true).unwrap_err().to_string().contains("needs Title"));
    assert!(failing.answer().await.contains("Not started"));

    let orphaned = rig.propose(json!({ "title": "y" }));
    rig.orchestrator.cancel_chat("/w");
    assert!(orphaned.answer().await.contains("chat closed"));
    assert_eq!(rig.outcomes(), ["pending", "declined", "pending", "declined", "pending", "declined"]);
    let ghost = rig.orchestrator.propose("/w", "/w", &shop_context(), "ghost", object(json!({})), None);
    assert!(ghost.err().unwrap().to_string().contains("no pipeline \"ghost\""));
}

#[tokio::test]
async fn answers_the_pipeline_methods_with_the_protocol_json() {
    let rig = rig();
    let params = json!({ "projectPath": "/w", "chatId": "c", "pipeline": "ship", "inputs": { "title": "T" }, "orchestration": shop_context() });
    let started = rig.orchestrator.handle("pipeline.start", params).await.unwrap();
    assert_eq!(started["pipeline"], "ship");
    assert_eq!(started["chatId"], "c");
    pause(300).await;
    let listed = rig.orchestrator.handle("pipeline.list", json!({ "projectPath": "/w", "orchestration": shop_context() })).await.unwrap();
    assert_eq!(listed[0]["status"], "done");
    let catalog = rig.orchestrator.handle("orchestration.catalog", json!({ "orchestration": shop_context() })).await.unwrap();
    assert_eq!(catalog["pipelines"][0]["name"], "ship");
    assert!(rig.orchestrator.handle("pipeline.nothing", json!({})).await.is_err());
    let outside = rig.orchestrator.handle("orchestration.script", json!({ "orchestration": shop_context(), "script": "../x.py", "cwd": "/w", "args": {} })).await;
    assert!(outside.unwrap_err().to_string().contains("inside the plugin"));
}

#[test]
fn keeps_runs_per_project_across_restarts() {
    let root = temp_root("store");
    let run: RunState = serde_json::from_value(json!({
        "id": "r1", "pipeline": "ship", "title": "Ship", "projectPath": "C:\\Work\\Shop", "chatId": "c", "inputs": {}, "scope": [], "mode": "normal",
        "status": "done", "index": 0, "stages": {}, "branch": null, "branched": [], "waiting": null, "error": null, "createdAt": 1, "updatedAt": 1
    }))
    .unwrap();
    RunStore::new(&root, "C:\\Work\\Shop").save(std::slice::from_ref(&run)).unwrap();
    assert_eq!(RunStore::new(&root, "c:/work/shop").load(), vec![run]);
    assert!(RunStore::new(&root, "C:\\Work\\Other").load().is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn remembers_stage_sessions_across_instances_and_keeps_only_the_newest() {
    let root = temp_root("sessions");
    StageSessions::new(&root, 5000).add("stage-1").unwrap();
    let reloaded = StageSessions::new(&root, 5000);
    assert!(reloaded.has("stage-1"));
    assert!(!reloaded.has("chat-1"));
    let empty = temp_root("empty");
    assert!(!StageSessions::new(&empty, 5000).has("anything"));

    let small = temp_root("small");
    let sessions = StageSessions::new(&small, 2);
    for id in ["stage-0", "stage-1", "stage-2"] {
        sessions.add(id).unwrap();
    }
    let again = StageSessions::new(&small, 2);
    assert!(!again.has("stage-0"));
    assert!(again.has("stage-2"));
    for dir in [root, empty, small] {
        let _ = std::fs::remove_dir_all(&dir);
    }
}
