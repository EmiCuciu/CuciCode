use std::ffi::OsString;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cucicode_agent::session::Launcher;
use cucicode_agent::stage::{run_stage, StageHooks, StageRequest};
use cucicode_agent::stop::StopHandle;
use serde_json::{json, Value};

fn fake() -> Launcher {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("fake-stage.mjs");
    Launcher { program: OsString::from("node"), args: vec![script.into_os_string()] }
}

fn request(prompt: &str) -> StageRequest {
    StageRequest { cwd: std::env::temp_dir(), prompt: prompt.to_owned(), env: std::env::vars().collect(), ..StageRequest::default() }
}

#[tokio::test]
async fn returns_the_structured_result_with_session_turns_and_cost() {
    let tools: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = Arc::clone(&tools);
    let sessions: Arc<Mutex<Vec<String>>> = Arc::default();
    let known = Arc::clone(&sessions);
    let hooks = StageHooks {
        on_tool: Some(Arc::new(move |name, input| seen.lock().unwrap().push(format!("{name} {}", input["file_path"].as_str().unwrap_or_default())))),
        on_session: Some(Arc::new(move |id| known.lock().unwrap().push(id.to_owned()))),
        ..StageHooks::default()
    };
    let schema = json!({ "type": "object" });
    let outcome = run_stage(&fake(), &StageRequest { json_schema: Some(schema), agent: Some("kit:planner".into()), ..request("STRUCTURED") }, &hooks, &StopHandle::new().signal()).await;
    assert!(outcome.ok);
    assert_eq!(outcome.report, "The plan.");
    assert_eq!(outcome.result.unwrap()["title"], "Plan");
    assert_eq!((outcome.session_id.as_deref(), outcome.turns, outcome.cost), (Some("stage-session-1"), 2, 0.25));
    assert_eq!(*tools.lock().unwrap(), ["Read src/a.ts"]);
    assert_eq!(*sessions.lock().unwrap(), ["stage-session-1"]);
}

#[tokio::test]
async fn leaves_the_result_in_the_text_when_the_session_returns_none_structured() {
    let outcome = run_stage(&fake(), &request("TEXT"), &StageHooks::default(), &StopHandle::new().signal()).await;
    assert!(outcome.ok);
    assert!(outcome.result.is_none());
    assert!(outcome.report.contains("```json"));
    assert!(outcome.report.contains("\"components\":[\"api\"]"));
}

#[tokio::test]
async fn resumes_the_session_to_ask_again_for_the_result() {
    let first = run_stage(&fake(), &request("TEXT"), &StageHooks::default(), &StopHandle::new().signal()).await;
    assert!(first.result.is_none());
    let again = run_stage(&fake(), &StageRequest { resume: first.session_id.clone(), read_only: true, ..request("Return the result.") }, &StageHooks::default(), &StopHandle::new().signal()).await;
    assert!(again.ok);
    assert_eq!(again.session_id, first.session_id);
    assert_eq!(again.result.unwrap()["title"], "Resumed");
}

#[tokio::test]
async fn passes_the_flags_the_request_asks_for() {
    let mut asked = request("ARGS");
    asked.agent = Some("kit:dev".into());
    asked.model = Some("sonnet".into());
    asked.read_only = true;
    asked.additional_dirs = vec!["/extra".into()];
    let outcome = run_stage(&fake(), &asked, &StageHooks::default(), &StopHandle::new().signal()).await;
    let args: Vec<String> = serde_json::from_str(&outcome.report).unwrap();
    let after = |flag: &str| args.iter().position(|arg| arg == flag).and_then(|at| args.get(at + 1)).cloned();
    assert_eq!(after("--permission-mode").as_deref(), Some("auto"));
    assert_eq!(after("--agent").as_deref(), Some("kit:dev"));
    assert_eq!(after("--model").as_deref(), Some("sonnet"));
    assert_eq!(after("--add-dir").as_deref(), Some("/extra"));
    assert!(after("--disallowedTools").unwrap().contains("Edit"));
    assert!(after("--disallowedTools").unwrap().contains("AskUserQuestion"));
}

#[tokio::test]
async fn asks_the_permission_handler_and_lets_the_session_go_on() {
    let hooks = StageHooks { on_permission: Some(Arc::new(|request: Value| Box::pin(async move { Ok(request["input"].clone()) }))), ..StageHooks::default() };
    let allowed = run_stage(&fake(), &request("PERMISSION"), &hooks, &StopHandle::new().signal()).await;
    assert_eq!(allowed.report, "permission allow");
    let nobody = run_stage(&fake(), &request("PERMISSION"), &StageHooks::default(), &StopHandle::new().signal()).await;
    assert_eq!(nobody.report, "permission deny");
}

#[tokio::test]
async fn reports_a_session_that_stopped_early_or_crashed_as_a_failed_stage() {
    let early = run_stage(&fake(), &request("FAIL"), &StageHooks::default(), &StopHandle::new().signal()).await;
    assert!(!early.ok);
    assert_eq!(early.report, "Stopped: error max turns");
    let crashed = run_stage(&fake(), &request("CRASH"), &StageHooks::default(), &StopHandle::new().signal()).await;
    assert!(!crashed.ok);
    assert!(crashed.report.contains("boom: model unavailable"), "{}", crashed.report);
    let missing = run_stage(&Launcher { program: OsString::from("cucicode-no-such-program"), args: Vec::new() }, &request("x"), &StageHooks::default(), &StopHandle::new().signal()).await;
    assert!(!missing.ok);
    assert!(missing.report.starts_with("cannot start Claude Code"));
}

#[tokio::test]
async fn stops_a_hung_session_when_asked() {
    let handle = StopHandle::new();
    let stopper = handle.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        stopper.stop();
    });
    let outcome = run_stage(&fake(), &request("HANG"), &StageHooks::default(), &handle.signal()).await;
    assert!(!outcome.ok);
    assert_eq!(outcome.report, "Stopped.");
}
