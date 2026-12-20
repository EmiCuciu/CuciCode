#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::mpsc;

use cucicode_agent::chat::Emit;
use cucicode_agent::engine::{Engine, EngineConfig};
use cucicode_agent::events::EngineMessage;
use cucicode_agent::session::Launcher;
use cucicode_orchestration::executors::Executors;
use cucicode_orchestration::orchestrator::{deny_all, Orchestrator, OrchestratorDeps, ProposalResponse};
use cucicode_orchestration::pipeline_tools::{ChatContexts, PipelineTools};
use support::*;

const WAIT: Duration = Duration::from_secs(120);

struct Rig {
    orchestrator: Arc<Orchestrator>,
    contexts: Arc<ChatContexts>,
    pipeline_events: Arc<Mutex<Vec<Value>>>,
    engine: Engine,
    chat_events: mpsc::UnboundedReceiver<Value>,
    root: PathBuf,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn fake_cli() -> Launcher {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("agent").join("tests").join("fixtures").join("fake-mcp-claude.mjs");
    Launcher { program: OsString::from("node"), args: vec![script.into_os_string()] }
}

fn shop_context() -> cucicode_orchestration::protocol::OrchestrationContext {
    context(
        &["/w/shop"],
        vec![(
            "pipelines/ship.yaml",
            json!({ "name": "ship", "title": "Ship", "description": "Ship it", "inputs": { "title": { "label": "Title", "required": true } }, "stages": [{ "id": "commit", "script": "scripts/commit.py" }] }),
        )],
    )
}

fn rig() -> Rig {
    let root = std::env::temp_dir().join(format!("cucicode-chat-tools-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let pipeline_events: Arc<Mutex<Vec<Value>>> = Arc::default();
    let seen = Arc::clone(&pipeline_events);
    let contexts = ChatContexts::new();
    let repo = repo("/w/shop", "shop", &[("shop", "backend", "java-maven", ".")], "development", None, &["branches", "components"]);
    let fake = Fake::new(vec![repo], script_fn(|_| script_ok("ok")), agent_fn(|_| agent_ok("done", None)));
    let deps = OrchestratorDeps {
        emit: Arc::new(move |_, event| seen.lock().unwrap().push(event)),
        permissions: Arc::new(|_, _, _| deny_all()),
        cancel_approvals: Arc::new(|_| {}),
        add_chat_context: contexts.adder(),
        ask_user: Arc::new(|_, _, _| Box::pin(async { true })),
        log: Arc::new(|_| {}),
        launcher: Launcher::claude(),
        root: Some(root.clone()),
        executors: Some(Arc::new(move |_| Arc::clone(&fake) as Arc<dyn Executors>)),
    };
    let orchestrator = Arc::new(Orchestrator::new(deps).unwrap());
    let (sender, chat_events) = mpsc::unbounded_channel();
    let emit: Emit = Arc::new(move |message| {
        if let EngineMessage::Event { event, .. } = message {
            let _ = sender.send(serde_json::to_value(&*event).unwrap());
        }
    });
    let engine =
        Engine::new(EngineConfig { launcher: fake_cli(), host_env: Vec::new(), projects_root: None }, emit).with_tools(PipelineTools::provider(Arc::clone(&orchestrator), Arc::clone(&contexts)));
    Rig { orchestrator, contexts, pipeline_events, engine, chat_events, root }
}

impl Rig {
    async fn open(&self, orchestration: Value) {
        let params = json!({ "chatId": "c1", "cwd": std::env::temp_dir(), "allowedTools": ["Read"], "orchestration": orchestration });
        self.engine.request("chat.open", params).await.unwrap();
    }

    async fn assistant_summary(&mut self) -> Value {
        let found = tokio::time::timeout(WAIT, async {
            while let Some(event) = self.chat_events.recv().await {
                if event["kind"] == "assistant_text" {
                    return serde_json::from_str::<Value>(event["text"].as_str().unwrap()).unwrap();
                }
            }
            Value::Null
        })
        .await
        .unwrap();
        assert_ne!(found, Value::Null, "no assistant text arrived");
        found
    }

    async fn pending_proposal(&self) -> String {
        for _ in 0..600 {
            let found = self
                .pipeline_events
                .lock()
                .unwrap()
                .iter()
                .find(|event| event["kind"] == "pipeline_proposal" && event["outcome"] == "pending")
                .map(|event| event["proposal"]["proposalId"].as_str().unwrap().to_owned());
            if let Some(id) = found {
                return id;
            }
            pause(50).await;
        }
        panic!("no proposal arrived");
    }
}

#[tokio::test]
async fn serves_the_pipeline_tools_to_the_cli_and_turns_a_call_into_a_proposal() {
    let mut rig = rig();
    let orchestration = serde_json::to_value(shop_context()).unwrap();
    rig.open(orchestration.clone()).await;
    rig.contexts.add("c1", "(A pipeline ran beside this chat.) Ship finished on feature/x.");
    let calls = json!([{ "name": "run_pipeline", "arguments": { "name": "ship", "inputs": { "title": "Move field" } } }, { "name": "pipeline_status", "arguments": {} }]);
    rig.engine.request("chat.send", json!({ "chatId": "c1", "text": format!("go CALLS={calls}") })).await.unwrap();

    let id = rig.pending_proposal().await;
    let started = rig
        .orchestrator
        .respond_proposal(&ProposalResponse {
            project_path: std::env::temp_dir().to_string_lossy().into_owned(),
            orchestration: shop_context(),
            proposal_id: id,
            accept: true,
            inputs: None,
            model: None,
        })
        .unwrap();
    assert_eq!(started.unwrap().pipeline, "ship");
    let summary = rig.assistant_summary().await;

    let args: Vec<String> = serde_json::from_value(summary["args"].clone()).unwrap();
    let config = args.iter().position(|arg| arg == "--mcp-config").map(|at| args[at + 1].clone()).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&config).unwrap(), json!({ "mcpServers": { "cucicode_pipelines": { "type": "sdk", "name": "cucicode_pipelines" } } }));
    let allowed = args.iter().position(|arg| arg == "--allowedTools").map(|at| args[at + 1].clone()).unwrap();
    assert_eq!(allowed, "Read,mcp__cucicode_pipelines__run_pipeline,mcp__cucicode_pipelines__pipeline_status,mcp__cucicode_pipelines__resume_pipeline");
    assert_eq!(summary["initialize"]["sdkMcpServers"], json!(["cucicode_pipelines"]));

    assert_eq!(summary["started"]["result"]["serverInfo"], json!({ "name": "cucicode_pipelines", "version": "1.0.0" }));
    assert_eq!(summary["started"]["result"]["capabilities"], json!({ "tools": {} }));
    assert_eq!(summary["acknowledged"], json!({ "jsonrpc": "2.0", "result": {}, "id": 0 }));
    let tools = summary["listed"]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.iter().map(|tool| tool["name"].as_str().unwrap()).collect::<Vec<_>>(), ["run_pipeline", "pipeline_status", "resume_pipeline"]);
    assert!(tools[0]["description"].as_str().unwrap().contains("- ship: Ship it Inputs: title (text): Title."));
    assert_eq!(tools[0]["inputSchema"]["required"], json!(["name", "inputs"]));

    let proposed = &summary["calls"][0]["result"];
    assert!(proposed["content"][0]["text"].as_str().unwrap().contains("The user started \"Ship\""));
    assert!(proposed.get("isError").is_none());
    let status = &summary["calls"][1]["result"];
    assert!(status["content"][0]["text"].as_str().unwrap().contains("Ship"), "{status}");
    assert_eq!(summary["unknown"]["error"]["code"], -32601);

    let sent = summary["text"].as_str().unwrap();
    assert!(sent.starts_with("(A pipeline ran beside this chat.) Ship finished on feature/x.\n\ngo CALLS="), "{sent}");
    pause(400).await;
    let later = rig.contexts.take("c1").unwrap();
    assert!(later.starts_with("(A pipeline ran beside this chat.) Ship finished"), "{later}");
    assert_eq!(rig.contexts.take("c1"), None);
}

#[tokio::test]
async fn answers_a_bad_call_as_a_tool_error_and_an_unknown_tool_as_a_protocol_error() {
    let mut rig = rig();
    rig.open(serde_json::to_value(shop_context()).unwrap()).await;
    let calls = json!([{ "name": "run_pipeline", "arguments": { "name": "ghost", "inputs": {} } }, { "name": "teleport", "arguments": {} }, { "name": "resume_pipeline", "arguments": {} }]);
    rig.engine.request("chat.send", json!({ "chatId": "c1", "text": format!("/go CALLS={calls}") })).await.unwrap();
    let summary = rig.assistant_summary().await;
    let ghost = &summary["calls"][0]["result"];
    assert_eq!(ghost["isError"], true);
    assert!(ghost["content"][0]["text"].as_str().unwrap().contains("Not started: there is no pipeline \"ghost\""));
    assert_eq!(summary["calls"][1]["error"]["code"], -32602);
    let resume = &summary["calls"][2]["result"];
    assert_eq!(resume["isError"], true);
    assert!(resume["content"][0]["text"].as_str().unwrap().starts_with("Not resumed:"));
}

#[tokio::test]
async fn offers_no_tools_without_pipelines_or_to_a_lean_chat() {
    let mut rig = rig();
    let empty = serde_json::to_value(context(&["/w/shop"], Vec::new())).unwrap();
    rig.open(empty).await;
    rig.engine.request("chat.send", json!({ "chatId": "c1", "text": "hello" })).await.unwrap();
    let summary = rig.assistant_summary().await;
    assert!(summary["initialize"].get("sdkMcpServers").is_none());
    assert!(!summary["args"].as_array().unwrap().iter().any(|arg| arg == "--mcp-config"));
    assert!(summary["started"]["error"].is_string());

    let params = json!({ "chatId": "c2", "cwd": std::env::temp_dir(), "lean": true, "orchestration": serde_json::to_value(shop_context()).unwrap() });
    rig.engine.request("chat.open", params).await.unwrap();
    rig.engine.request("chat.send", json!({ "chatId": "c2", "text": "hello" })).await.unwrap();
    let lean = rig.assistant_summary().await;
    assert!(lean["initialize"].get("sdkMcpServers").is_none());
}
