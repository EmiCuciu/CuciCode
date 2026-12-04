use std::ffi::OsString;
use std::path::Path;

use cucicode_agent::{AgentSession, Incoming, Launcher, SessionOptions};
use serde_json::{json, Value};

fn fake() -> Launcher {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("fake-claude.mjs");
    Launcher { program: OsString::from("node"), args: vec![script.into_os_string()] }
}

async fn message(session: &mut AgentSession) -> Value {
    let next = session.next().await;
    assert!(matches!(next, Some(Incoming::Message(_))), "expected a message, got {next:?}");
    match next {
        Some(Incoming::Message(value)) => value,
        _ => Value::Null,
    }
}

#[tokio::test]
async fn a_turn_asks_permission_and_ends_with_a_result() {
    let options = SessionOptions { model: Some("haiku".into()), ..SessionOptions::default() };
    let mut session = AgentSession::start(&fake(), &std::env::temp_dir(), &options).unwrap();
    let init = message(&mut session).await;
    assert_eq!(init["subtype"], "init");
    assert!(init["args"].as_array().unwrap().iter().any(|arg| arg == "stream-json"));
    assert!(init["args"].as_array().unwrap().iter().any(|arg| arg == "haiku"));

    session.send("list the files").await.unwrap();
    let Some(Incoming::ControlRequest { request_id, request }) = session.next().await else {
        panic!("expected a permission request");
    };
    assert_eq!(request["subtype"], "can_use_tool");
    session.answer_permission(&request_id, Ok(request["input"].clone())).await.unwrap();
    assert_eq!(message(&mut session).await["type"], "assistant");
    let result = message(&mut session).await;
    assert_eq!(result["result"], "allow: list the files");

    let id = session.interrupt().await.unwrap();
    assert_eq!(session.next().await, Some(Incoming::ControlResponse { request_id: id, response: Ok(json!({ "subtype": "interrupt" })) }));
    assert!(session.close().await.unwrap().success());
}

#[tokio::test]
async fn a_refused_tool_reaches_claude_as_a_denial() {
    let mut session = AgentSession::start(&fake(), &std::env::temp_dir(), &SessionOptions::default()).unwrap();
    message(&mut session).await;
    session.send("delete everything").await.unwrap();
    let Some(Incoming::ControlRequest { request_id, .. }) = session.next().await else {
        panic!("expected a permission request");
    };
    session.answer_permission(&request_id, Err("not in this project".into())).await.unwrap();
    message(&mut session).await;
    assert_eq!(message(&mut session).await["result"], "deny: delete everything");
    session.close().await.unwrap();
}

/// Runs one real turn with the installed `claude` on Haiku; it uses a little of the plan's usage.
/// `cargo test -p cucicode-agent real_cli -- --ignored --nocapture`
#[tokio::test]
#[ignore = "starts the real claude CLI and spends tokens"]
async fn real_cli_answers_one_turn() {
    let options = SessionOptions { model: Some("haiku".into()), max_turns: Some(1), ..SessionOptions::default() };
    let mut session = AgentSession::start(&Launcher::claude(), &std::env::temp_dir(), &options).unwrap();
    session.send("Reply with the single word OK and nothing else.").await.unwrap();
    let mut seen = Vec::new();
    while let Some(incoming) = session.next().await {
        if let Incoming::Message(value) = &incoming {
            seen.push(value["type"].as_str().unwrap_or_default().to_owned());
            if value["type"] == "result" {
                assert_eq!(value["is_error"], false, "{value}");
                assert!(value["result"].as_str().unwrap_or_default().contains("OK"), "{value}");
                break;
            }
        }
    }
    println!("message types: {seen:?}");
    assert!(seen.contains(&"system".to_owned()) && seen.contains(&"assistant".to_owned()));
    session.close().await.unwrap();
}

/// Checks that the real CLI asks the host before running a tool, and that a refusal reaches Claude.
/// `cargo test -p cucicode-agent real_cli -- --ignored --nocapture`
#[tokio::test]
#[ignore = "starts the real claude CLI and spends tokens"]
async fn real_cli_asks_before_running_a_tool() {
    let options = SessionOptions { model: Some("haiku".into()), max_turns: Some(2), permission_mode: Some("default".into()), ..SessionOptions::default() };
    let mut session = AgentSession::start(&Launcher::claude(), &std::env::temp_dir(), &options).unwrap();
    session.send("Run the shell command `git --version` with the Bash tool, then tell me what it printed.").await.unwrap();
    let mut asked = None;
    while let Some(incoming) = session.next().await {
        match incoming {
            Incoming::ControlRequest { request_id, request } if request["subtype"] == "can_use_tool" => {
                asked = request["tool_name"].as_str().map(str::to_owned);
                session.answer_permission(&request_id, Err("The user does not allow shell commands here.".into())).await.unwrap();
            }
            Incoming::Message(value) if value["type"] == "result" => {
                println!("result: {}", value["result"]);
                break;
            }
            _ => {}
        }
    }
    assert_eq!(asked.as_deref(), Some("Bash"));
    session.close().await.unwrap();
}

/// Sends `initialize`, `get_context_usage` and `mcp_status` to the real CLI and checks the parsers accept the answers; no user message is sent.
/// `cargo test -p cucicode-agent real_cli_control -- --ignored --nocapture`
#[tokio::test]
#[ignore = "starts the real claude CLI"]
async fn real_cli_control_answers_parse() {
    use cucicode_agent::control;
    let options = SessionOptions { model: Some("haiku".into()), ..SessionOptions::default() };
    let mut session = AgentSession::start(&Launcher::claude(), &std::env::temp_dir(), &options).unwrap();
    let init_id = session.control(control::initialize(&control::InitializeOptions { forward_subagent_text: true, ..Default::default() })).await.unwrap();
    let usage_id = session.control(control::context_usage_request()).await.unwrap();
    let mcp_id = session.control(control::mcp_status()).await.unwrap();
    let mut answers = std::collections::HashMap::new();
    while answers.len() < 3 {
        match tokio::time::timeout(std::time::Duration::from_secs(60), session.next()).await {
            Ok(Some(Incoming::ControlResponse { request_id, response })) => {
                answers.insert(request_id, response);
            }
            Ok(Some(_)) => {}
            other => panic!("no answer: {other:?}"),
        }
    }
    let init = answers.remove(&init_id).unwrap().unwrap();
    let usage = answers.remove(&usage_id).unwrap();
    let mcp = answers.remove(&mcp_id).unwrap();
    println!("initialize keys: {:?}", init.as_object().map(|map| map.keys().collect::<Vec<_>>()));
    println!("usage: {usage:?}\nmcp: {mcp:?}");
    let info = control::chat_info(Some(&init), None, usage.as_ref().ok(), mcp.as_ref().ok());
    println!("{}", serde_json::to_string_pretty(&info).unwrap());
    assert!(!info.models.is_empty());
    session.close().await.unwrap();
}
