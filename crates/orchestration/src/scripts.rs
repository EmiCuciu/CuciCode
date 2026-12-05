//! Plugin scripts run as plain processes: no model, arguments as ARG_* variables, the whole process tree stopped with the run.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::Value;
use tokio::io::AsyncReadExt;
use tokio::process::Command;

use cucicode_agent::stop::{kill_tree, prepare_tree_kill, StopSignal};

use crate::protocol::{JsonScriptResult, ScriptResult};

/// The longest a script's output is kept for showing; the whole standard output is kept apart.
pub const OUTPUT_LIMIT: usize = 60_000;
/// How long a pipeline script may run.
pub const SCRIPT_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// How long a script that answers with JSON (a picker, a setting's options) may run.
pub const JSON_SCRIPT_TIMEOUT: Duration = Duration::from_secs(60);
/// The exit code Windows gives a launcher it cannot find, or the Microsoft Store's python stub.
pub const WINDOWS_COMMAND_NOT_FOUND: i32 = 9009;

const PIPE_DRAIN: Duration = Duration::from_secs(2);
const NODE_PROGRAM: &str = "node";
const UNIX_SHELL: &str = "/bin/bash";
const FAILED_EXIT: i32 = 1;
const SECONDS_PER_MINUTE: u64 = 60;

/// The operating system family, as far as starting scripts cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Windows,
    Unix,
}

impl Platform {
    /// The platform this build runs on.
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else {
            Self::Unix
        }
    }
}

/// A program and its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub file: String,
    pub args: Vec<String>,
}

fn launch(file: &str, args: &[&str]) -> Launch {
    Launch { file: file.to_owned(), args: args.iter().map(|arg| (*arg).to_owned()).collect() }
}

/// Git Bash on Windows, for plugin `.sh` scripts.
pub fn find_git_bash(env: &HashMap<String, String>) -> Option<PathBuf> {
    let local_programs = env.get("LOCALAPPDATA").map(|root| Path::new(root).join("Programs"));
    let roots = [env.get("ProgramFiles").map(PathBuf::from), env.get("ProgramFiles(x86)").map(PathBuf::from), local_programs];
    roots.into_iter().flatten().map(|root| root.join("Git").join("bin").join("bash.exe")).find(|candidate| candidate.exists())
}

fn file_name(script: &str) -> String {
    Path::new(script).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| script.to_owned())
}

/// How a plugin script can be started, in order of preference: Python through the `py` launcher on Windows, then
/// python3 and python; JavaScript through Node; shell scripts through Git Bash.
pub fn script_launches(script: &str, platform: Platform, bash: impl FnOnce() -> Option<String>, node: &str) -> Result<Vec<Launch>, String> {
    let extension = Path::new(script).extension().map(|extension| extension.to_string_lossy().to_lowercase()).unwrap_or_default();
    match extension.as_str() {
        "py" => {
            let unix = [launch("python3", &[script]), launch("python", &[script])];
            Ok(if platform == Platform::Windows { std::iter::once(launch("py", &["-3", script])).chain(unix).collect() } else { unix.to_vec() })
        }
        "js" | "mjs" | "cjs" => Ok(vec![launch(node, &[script])]),
        "sh" => {
            let shell = if platform == Platform::Windows { bash() } else { Some(UNIX_SHELL.to_owned()) };
            shell.map(|shell| vec![launch(&shell, &[script])]).ok_or_else(|| "This script needs Git Bash on Windows.".to_owned())
        }
        _ => Err(format!("{}: CuciCode runs only .py, .js, .mjs, .cjs and .sh plugin scripts.", file_name(script))),
    }
}

/// ARG_<NAME> variables for a script; toggles become "true" or "false".
pub fn arg_env(args: &BTreeMap<String, String>) -> HashMap<String, String> {
    args.iter().map(|(key, value)| (format!("ARG_{}", key.to_uppercase()), value.clone())).collect()
}

fn clip_output(text: String) -> String {
    let count = text.chars().count();
    if count > OUTPUT_LIMIT {
        let tail: String = text.chars().skip(count - OUTPUT_LIMIT).collect();
        format!("…\n{tail}")
    } else {
        text
    }
}

/// Whether a launch failed because its interpreter isn't there: not on the PATH, or on Windows the Microsoft Store's
/// python stub, which exits 9009 instead of running the script.
pub fn launcher_missing(not_found: bool, exit_code: Option<i32>, platform: Platform) -> bool {
    not_found || (platform == Platform::Windows && exit_code == Some(WINDOWS_COMMAND_NOT_FOUND))
}

struct Attempt {
    result: ScriptResult,
    missing: bool,
}

async fn drain<R: tokio::io::AsyncRead + Unpin + Send + 'static>(mut pipe: R) -> Vec<u8> {
    let mut bytes = Vec::new();
    let _ = pipe.read_to_end(&mut bytes).await;
    bytes
}

async fn finished(task: tokio::task::JoinHandle<Vec<u8>>) -> String {
    match tokio::time::timeout(PIPE_DRAIN, task).await {
        Ok(Ok(bytes)) => String::from_utf8_lossy(&bytes).into_owned(),
        _ => String::new(),
    }
}

enum Ended {
    Exited(Option<i32>),
    Stopped,
    TimedOut,
}

async fn attempt(program: &Launch, cwd: &str, env: &HashMap<String, String>, timeout: Duration, stop: Option<&StopSignal>) -> Attempt {
    let missing = || Attempt { result: ScriptResult { output: String::new(), exit_code: None, stdout: String::new() }, missing: true };
    let mut command = Command::new(&program.file);
    command.args(&program.args).current_dir(cwd).env_clear().envs(env).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    prepare_tree_kill(&mut command);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) if launcher_missing(error.kind() == std::io::ErrorKind::NotFound, None, Platform::current()) => return missing(),
        Err(error) => return Attempt { result: ScriptResult { output: error.to_string(), exit_code: Some(FAILED_EXIT), stdout: String::new() }, missing: false },
    };
    let stdout_task = child.stdout.take().map(|pipe| tokio::spawn(drain(pipe)));
    let stderr_task = child.stderr.take().map(|pipe| tokio::spawn(drain(pipe)));
    let never = StopSignal::never();
    let signal = stop.unwrap_or(&never);
    let ended = tokio::select! {
        status = child.wait() => Ended::Exited(status.ok().map(|status| status.code().unwrap_or(FAILED_EXIT))),
        () = signal.stopped() => Ended::Stopped,
        () = tokio::time::sleep(timeout) => Ended::TimedOut,
    };
    if matches!(ended, Ended::Stopped | Ended::TimedOut) {
        kill_tree(&mut child).await;
        let _ = child.wait().await;
    }
    let stdout = match stdout_task {
        Some(task) => finished(task).await,
        None => String::new(),
    };
    let stderr = match stderr_task {
        Some(task) => finished(task).await,
        None => String::new(),
    };
    let joined = format!("{stdout}{}{stderr}", if stderr.is_empty() || stdout.is_empty() { "" } else { "\n" });
    let output = clip_output(joined.trim_end().to_owned());
    match ended {
        Ended::Stopped => Attempt { result: ScriptResult { output: format!("{output}\n(stopped with the run)").trim().to_owned(), exit_code: None, stdout }, missing: false },
        Ended::TimedOut => {
            let minutes = (timeout.as_secs_f64() / SECONDS_PER_MINUTE as f64).round();
            Attempt { result: ScriptResult { output: format!("{output}\n(stopped after {minutes} min)").trim().to_owned(), exit_code: None, stdout }, missing: false }
        }
        Ended::Exited(code) if launcher_missing(false, code, Platform::current()) => missing(),
        Ended::Exited(code) => Attempt { result: ScriptResult { output, exit_code: code, stdout }, missing: false },
    }
}

/// Runs a plugin script as a plain process in `cwd`: no model, arguments as ARG_* variables.
pub async fn run_script(plugin_path: &str, script: &str, cwd: &str, env: &HashMap<String, String>, timeout: Duration, stop: Option<&StopSignal>) -> ScriptResult {
    let path = Path::new(plugin_path).join(script).to_string_lossy().into_owned();
    let host: HashMap<String, String> = std::env::vars().collect();
    let launches = match script_launches(&path, Platform::current(), || find_git_bash(&host).map(|bash| bash.to_string_lossy().into_owned()), NODE_PROGRAM) {
        Ok(launches) => launches,
        Err(message) => return ScriptResult { output: message, exit_code: None, stdout: String::new() },
    };
    let mut environment = env.clone();
    environment.insert("CLAUDE_PLUGIN_ROOT".to_owned(), plugin_path.to_owned());
    for program in &launches {
        let tried = attempt(program, cwd, &environment, timeout, stop).await;
        if !tried.missing {
            return tried.result;
        }
    }
    let wanted = launches.iter().map(|program| file_name(&program.file)).collect::<Vec<_>>().join(" or ");
    ScriptResult { output: format!("{} needs {wanted} on the PATH; none was found.", file_name(&path)), exit_code: None, stdout: String::new() }
}

/// Runs a script that answers with one JSON object (pickers, setting options); its own `error` field wins.
pub async fn run_json_script(plugin_path: &str, script: &str, cwd: &str, env: &HashMap<String, String>) -> JsonScriptResult {
    let result = run_script(plugin_path, script, cwd, env, JSON_SCRIPT_TIMEOUT, None).await;
    let data = match serde_json::from_str::<Value>(if result.stdout.trim().is_empty() { "null" } else { result.stdout.trim() }) {
        Ok(Value::Object(record)) => Some(record),
        _ => None,
    };
    let own = data.as_ref().and_then(|record| record.get("error")).and_then(Value::as_str).filter(|error| !error.is_empty()).map(str::to_owned);
    if result.exit_code != Some(0) {
        let lines: Vec<&str> = result.output.trim().split('\n').collect();
        let last_lines = lines[lines.len().saturating_sub(3)..].join(" ");
        return JsonScriptResult { data, error: Some(own.unwrap_or(if last_lines.is_empty() { format!("{script} failed") } else { last_lines })) };
    }
    if data.is_none() {
        return JsonScriptResult { data: None, error: Some(format!("{script} didn't answer with JSON.")) };
    }
    JsonScriptResult { data, error: own }
}

#[cfg(test)]
#[path = "../tests/unit/scripts.rs"]
mod tests;
