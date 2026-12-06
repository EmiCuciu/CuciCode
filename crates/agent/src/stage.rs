//! One-shot stage sessions: a short `claude` session that runs one prompt as a plugin agent, optionally with
//! a JSON schema for its result, and ends with the turn. Pipeline stages run this way.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Map, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

use crate::protocol::{allow, deny, parse_line, user_message, Incoming};
use crate::session::Launcher;
use crate::stop::{kill_tree, prepare_tree_kill, StopSignal};

/// Stages run in Claude Code's `auto` mode: its classifier approves routine calls and asks when it cannot decide.
pub const STAGE_PERMISSION_MODE: &str = "auto";
/// A stage never asks the user a question through the model; its questions are the pipeline's own.
pub const ALWAYS_DENIED_TOOLS: [&str; 1] = ["AskUserQuestion"];
/// Tools that change files, left out of a read-only stage.
pub const EDIT_TOOLS: [&str; 4] = ["Edit", "MultiEdit", "Write", "NotebookEdit"];

const SETTING_SOURCES: &str = "project,local";
const STDERR_TAIL_LINES: usize = 20;
const EXIT_GRACE: Duration = Duration::from_secs(10);
const CLIENT_APP: &str = "cucicode/0.1.0";
const CREDENTIAL_OVERRIDES: [&str; 3] = ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "CLAUDE_CODE_OAUTH_TOKEN"];

/// What a stage session runs.
#[derive(Debug, Clone, Default)]
pub struct StageRequest {
    pub cwd: PathBuf,
    pub additional_dirs: Vec<PathBuf>,
    pub prompt: String,
    pub agent: Option<String>,
    pub model: Option<String>,
    pub resume: Option<String>,
    pub json_schema: Option<Value>,
    pub read_only: bool,
    pub plugin_dir: Option<PathBuf>,
    pub env: HashMap<String, String>,
    /// `opencode` runs the stage in OpenCode; anything else runs it in Claude Code.
    pub provider: Option<String>,
}

/// How a stage session ended.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StageOutcome {
    pub ok: bool,
    pub report: String,
    pub result: Option<Map<String, Value>>,
    pub session_id: Option<String>,
    pub turns: u64,
    pub cost: f64,
}

/// A boxed future, so permission handlers can be plain closures.
pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// Decides a `can_use_tool` request: allow with the (possibly edited) input, or deny with a message Claude reads.
pub type PermissionHandler = Arc<dyn Fn(Value) -> BoxFuture<Result<Value, String>> + Send + Sync>;

/// Told each tool call the agent makes, with its name and input.
pub type ToolCallHandler = Arc<dyn Fn(&str, &Map<String, Value>) + Send + Sync>;

/// Told each session id the CLI reports.
pub type SessionHandler = Arc<dyn Fn(&str) + Send + Sync>;

/// Told what the CLI writes to its standard error.
pub type LogHandler = Arc<dyn Fn(&str) + Send + Sync>;

/// What a running stage reports to its host.
#[derive(Clone, Default)]
pub struct StageHooks {
    pub on_tool: Option<ToolCallHandler>,
    pub on_session: Option<SessionHandler>,
    pub on_permission: Option<PermissionHandler>,
    pub on_log: Option<LogHandler>,
}

/// The CLI arguments of a stage session.
pub fn stage_args(request: &StageRequest) -> Vec<String> {
    let mut args: Vec<String> = ["--output-format", "stream-json", "--verbose", "--input-format", "stream-json", "--permission-prompt-tool", "stdio"].map(str::to_owned).to_vec();
    let mut pair = |flag: &str, value: Option<String>| {
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            args.push(flag.to_owned());
            args.push(value);
        }
    };
    pair("--permission-mode", Some(STAGE_PERMISSION_MODE.to_owned()));
    pair("--agent", request.agent.clone());
    pair("--json-schema", request.json_schema.as_ref().map(Value::to_string));
    pair("--model", request.model.clone());
    pair("--resume", request.resume.clone());
    pair("--setting-sources", Some(SETTING_SOURCES.to_owned()));
    pair("--plugin-dir", request.plugin_dir.as_ref().map(|path| path.to_string_lossy().into_owned()));
    let mut denied: Vec<&str> = ALWAYS_DENIED_TOOLS.to_vec();
    if request.read_only {
        denied.extend(EDIT_TOOLS);
    }
    pair("--disallowedTools", Some(denied.join(",")));
    for dir in &request.additional_dirs {
        args.push("--add-dir".to_owned());
        args.push(dir.to_string_lossy().into_owned());
    }
    args
}

/// The environment of a stage's process: the host's variables and the request's, without credential overrides.
pub fn stage_env(request: &StageRequest) -> HashMap<String, String> {
    let mut env = request.env.clone();
    for name in CREDENTIAL_OVERRIDES {
        env.remove(name);
    }
    env.insert("CLAUDE_AGENT_SDK_CLIENT_APP".to_owned(), CLIENT_APP.to_owned());
    env
}

fn failed(report: impl Into<String>, session_id: Option<String>, turns: u64, cost: f64) -> StageOutcome {
    StageOutcome { ok: false, report: report.into(), result: None, session_id, turns, cost }
}

struct Tally {
    session_id: Option<String>,
    turns: u64,
    cost: f64,
    outcome: Option<StageOutcome>,
}

fn tool_calls(message: &Value) -> Vec<(String, Map<String, Value>)> {
    message
        .pointer("/message/content")
        .and_then(Value::as_array)
        .map(|blocks| {
            blocks
                .iter()
                .filter(|block| block.get("type").and_then(Value::as_str) == Some("tool_use"))
                .map(|block| (block.get("name").and_then(Value::as_str).unwrap_or_default().to_owned(), block.get("input").and_then(Value::as_object).cloned().unwrap_or_default()))
                .collect()
        })
        .unwrap_or_default()
}

fn note_message(message: &Value, tally: &mut Tally, hooks: &StageHooks) {
    if let Some(id) = message.get("session_id").and_then(Value::as_str) {
        if tally.session_id.as_deref() != Some(id) {
            tally.session_id = Some(id.to_owned());
            if let Some(on_session) = &hooks.on_session {
                on_session(id);
            }
        }
    }
    match message.get("type").and_then(Value::as_str) {
        Some("assistant") => {
            if let Some(on_tool) = &hooks.on_tool {
                for (name, input) in tool_calls(message) {
                    on_tool(&name, &input);
                }
            }
        }
        Some("result") => {
            tally.turns += message.get("num_turns").and_then(Value::as_u64).unwrap_or(0);
            tally.cost += message.get("total_cost_usd").and_then(Value::as_f64).unwrap_or(0.0);
            let ok = message.get("is_error").and_then(Value::as_bool) != Some(true);
            let subtype = message.get("subtype").and_then(Value::as_str).unwrap_or_default();
            let report = if subtype == "success" { message.get("result").and_then(Value::as_str).unwrap_or_default().to_owned() } else { format!("Stopped: {}", subtype.replace('_', " ")) };
            let result = message.get("structured_output").and_then(Value::as_object).cloned();
            tally.outcome = Some(StageOutcome { ok, report: report.trim().to_owned(), result, session_id: tally.session_id.clone(), turns: tally.turns, cost: tally.cost });
        }
        _ => {}
    }
}

async fn answer_permission(request: &Value, request_id: &str, hooks: &StageHooks, stop: &StopSignal) -> Value {
    let input = request.get("input").cloned().unwrap_or_else(|| json!({}));
    let Some(handler) = &hooks.on_permission else {
        return deny(request_id, "No one is there to approve this tool call.");
    };
    tokio::select! {
        decision = handler(request.clone()) => match decision {
            Ok(updated) => allow(request_id, if updated.is_null() { input } else { updated }),
            Err(message) => deny(request_id, &message),
        },
        () = stop.stopped() => deny(request_id, "The run was stopped."),
    }
}

/// Runs one stage session to its result, in OpenCode when the request asks for it. Never fails: a session that could not start or ended without a result is a failed outcome with the reason as its report.
pub async fn run_stage(launcher: &Launcher, request: &StageRequest, hooks: &StageHooks, stop: &StopSignal) -> StageOutcome {
    if crate::opencode_stage::wants_opencode(request) {
        return crate::opencode_stage::run_opencode_stage(&Launcher::opencode(), request, hooks, stop).await;
    }
    let mut command = Command::new(&launcher.program);
    command
        .args(&launcher.args)
        .args(stage_args(request))
        .current_dir(&request.cwd)
        .env_clear()
        .envs(stage_env(request))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    prepare_tree_kill(&mut command);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return failed(format!("cannot start Claude Code ({}): {error}", launcher.program.to_string_lossy()), None, 0, 0.0),
    };
    let (Some(mut stdin), Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
        return failed("Claude Code has no standard streams", None, 0, 0.0);
    };
    let tail: Arc<std::sync::Mutex<VecDeque<String>>> = Arc::default();
    let tail_writer = Arc::clone(&tail);
    let log = hooks.on_log.clone();
    let stderr_task = tokio::spawn(async move {
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if let Some(log) = &log {
                log(line.trim_end());
            }
            let mut tail = tail_writer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            tail.push_back(line);
            if tail.len() > STDERR_TAIL_LINES {
                tail.pop_front();
            }
        }
    });
    let mut first = user_message(&request.prompt).to_string();
    first.push('\n');
    if stdin.write_all(first.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
        kill_tree(&mut child).await;
        return failed("cannot write to Claude Code", None, 0, 0.0);
    }
    let mut lines = BufReader::new(stdout).lines();
    let mut tally = Tally { session_id: None, turns: 0, cost: 0.0, outcome: None };
    let mut stopped = false;
    loop {
        let line = tokio::select! {
            line = lines.next_line() => line,
            () = stop.stopped() => {
                stopped = true;
                break;
            }
        };
        let Ok(Some(line)) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        match parse_line(&line) {
            Incoming::Message(message) => {
                note_message(&message, &mut tally, hooks);
                if tally.outcome.is_some() {
                    break;
                }
            }
            Incoming::ControlRequest { request_id, request: control } => {
                let reply = if control.get("subtype").and_then(Value::as_str) == Some("can_use_tool") {
                    answer_permission(&control, &request_id, hooks, stop).await
                } else {
                    let subtype = control.get("subtype").and_then(Value::as_str).unwrap_or("unknown");
                    json!({ "type": "control_response", "response": { "subtype": "error", "request_id": request_id, "error": format!("CuciCode does not handle {subtype}") } })
                };
                let mut text = reply.to_string();
                text.push('\n');
                if stdin.write_all(text.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
                    break;
                }
            }
            Incoming::ControlResponse { .. } | Incoming::Unparsed(_) => {}
        }
    }
    if stopped || stop.is_stopped() {
        kill_tree(&mut child).await;
        let _ = child.wait().await;
        stderr_task.abort();
        return failed("Stopped.", tally.session_id, tally.turns, tally.cost);
    }
    let _ = stdin.shutdown().await;
    drop(stdin);
    if tokio::time::timeout(EXIT_GRACE, child.wait()).await.is_err() {
        kill_tree(&mut child).await;
        let _ = child.wait().await;
    }
    let _ = stderr_task.await;
    match tally.outcome {
        Some(outcome) => outcome,
        None => {
            let detail = tail.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().cloned().collect::<Vec<_>>().join("\n");
            let report = if detail.trim().is_empty() { "Claude Code exited".to_owned() } else { format!("Claude Code exited: {detail}") };
            failed(report, tally.session_id, tally.turns, tally.cost)
        }
    }
}
