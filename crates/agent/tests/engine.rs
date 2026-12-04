use std::ffi::OsString;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use cucicode_agent::chat::Emit;
use cucicode_agent::engine::{Engine, EngineConfig};
use cucicode_agent::events::{EngineMessage, TimelineEvent};
use cucicode_agent::Launcher;
use serde_json::{json, Value};
use tokio::sync::mpsc;

const WAIT: Duration = Duration::from_secs(120);

fn engine(launcher: Launcher) -> (Engine, mpsc::UnboundedReceiver<TimelineEvent>) {
    let (sender, receiver) = mpsc::unbounded_channel();
    let emit: Emit = Arc::new(move |message| {
        if let EngineMessage::Event { event, .. } = message {
            let _ = sender.send(*event);
        }
    });
    (Engine::new(EngineConfig { launcher, host_env: Vec::new(), projects_root: None }, emit), receiver)
}

fn fake() -> Launcher {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("fake-claude.mjs");
    Launcher { program: OsString::from("node"), args: vec![script.into_os_string()] }
}

async fn until(events: &mut mpsc::UnboundedReceiver<TimelineEvent>, kind: &str) -> Value {
    let search = async {
        while let Some(event) = events.recv().await {
            let value = serde_json::to_value(&event).unwrap_or(Value::Null);
            if value["kind"] == kind {
                return value;
            }
        }
        Value::Null
    };
    let found = tokio::time::timeout(WAIT, search).await.unwrap_or(Value::Null);
    assert_ne!(found, Value::Null, "no {kind} event arrived");
    found
}

#[tokio::test]
async fn a_chat_turn_asks_permission_and_ends_with_a_result() {
    let (engine, mut events) = engine(fake());
    let cwd = std::env::temp_dir();
    engine.request("chat.open", json!({ "chatId": "c1", "cwd": cwd, "model": "haiku" })).await.unwrap();
    engine.request("chat.send", json!({ "chatId": "c1", "text": "list the files" })).await.unwrap();
    let sent = until(&mut events, "user_message").await;
    assert_eq!(sent["text"], "list the files");
    let prompt = until(&mut events, "permission_request").await;
    assert_eq!(prompt["toolName"], "Bash");
    let request_id = prompt["requestId"].as_str().unwrap().to_owned();
    assert!(engine.has_permission(&request_id));
    engine.request("permission.respond", json!({ "requestId": request_id, "behavior": "allow" })).await.unwrap();
    assert_eq!(until(&mut events, "permission_resolved").await["outcome"], "allowed");
    assert_eq!(until(&mut events, "assistant_text").await["text"], "allow: list the files");
    assert_eq!(until(&mut events, "result").await["subtype"], "success");
    assert!(!engine.has_permission(&request_id));
    let info = engine.request("chat.info", json!({ "chatId": "c1" })).await.unwrap();
    assert!(info["models"].is_array());
    engine.request("chat.interrupt", json!({ "chatId": "c1" })).await.unwrap();
    engine.request("chat.close", json!({ "chatId": "c1" })).await.unwrap();
    assert_eq!(until(&mut events, "session_state").await["state"], "idle");
    assert!(engine.request("chat.send", json!({ "chatId": "c1", "text": "again" })).await.is_err());
}

#[tokio::test]
async fn closing_a_chat_cancels_its_open_prompts() {
    let (engine, mut events) = engine(fake());
    engine.request("chat.open", json!({ "chatId": "c2", "cwd": std::env::temp_dir() })).await.unwrap();
    engine.request("chat.send", json!({ "chatId": "c2", "text": "x" })).await.unwrap();
    let prompt = until(&mut events, "permission_request").await;
    engine.request("chat.close", json!({ "chatId": "c2" })).await.unwrap();
    let resolved = until(&mut events, "permission_resolved").await;
    assert_eq!(resolved["outcome"], "cancelled");
    assert_eq!(resolved["requestId"], prompt["requestId"]);
}

#[tokio::test]
async fn unknown_methods_and_chats_are_refused() {
    let (engine, _events) = engine(fake());
    assert!(!Engine::handles("pipeline.start"));
    assert!(engine.request("pipeline.start", json!({})).await.is_err());
    assert!(engine.request("chat.info", json!({ "chatId": "missing" })).await.is_err());
}

#[tokio::test]
#[ignore = "runs the real claude CLI on Haiku and spends usage"]
async fn real_cli_answers_a_message_through_the_engine() {
    let (engine, mut events) = engine(Launcher::claude());
    let cwd = Path::new(env!("CARGO_MANIFEST_DIR"));
    engine.request("chat.open", json!({ "chatId": "real", "cwd": cwd, "model": "haiku", "permissionMode": "default" })).await.unwrap();
    engine.request("chat.send", json!({ "chatId": "real", "text": "Reply with the single word ok." })).await.unwrap();
    let init = until(&mut events, "system_init").await;
    assert!(!init["sessionId"].as_str().unwrap_or_default().is_empty());
    let text = until(&mut events, "assistant_text").await;
    assert!(text["text"].as_str().unwrap_or_default().to_lowercase().contains("ok"));
    let result = until(&mut events, "result").await;
    assert_eq!(result["isError"], false);
    let info = engine.request("chat.info", json!({ "chatId": "real" })).await.unwrap();
    assert!(!info["models"].as_array().unwrap().is_empty());
    assert!(info["context"]["usedTokens"].as_f64().unwrap_or_default() > 0.0);
    let sessions = engine.request("sessions.list", json!({ "cwd": cwd })).await.unwrap();
    let session_id = init["sessionId"].as_str().unwrap();
    assert!(sessions.as_array().unwrap().iter().any(|session| session["sessionId"] == session_id));
    let history = engine.request("sessions.messages", json!({ "cwd": cwd, "sessionId": session_id })).await.unwrap();
    assert!(history.as_array().unwrap().iter().any(|event| event["kind"] == "assistant_text"));
    engine.request("chat.close", json!({ "chatId": "real" })).await.unwrap();
    engine.request("sessions.delete", json!({ "cwd": cwd, "sessionId": session_id })).await.unwrap();
}
