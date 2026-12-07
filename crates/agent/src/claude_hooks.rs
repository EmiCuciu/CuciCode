//! Claude Code hooks run for OpenCode chats: the hook model, matching, Claude-compatible payloads and the runner that follows Claude Code's hook contract.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use regex::Regex;
use serde_json::{json, Map, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

use crate::stop::{kill_tree, prepare_tree_kill};

const DEFAULT_TIMEOUT_SECS: u64 = 60;
const BLOCKING_EXIT_CODE: i32 = 2;
const WILDCARD_MATCHER: &str = "*";
const GIT_BASH_ENV: &str = "CLAUDE_CODE_GIT_BASH_PATH";
const GIT_BASH_LOCATIONS: [&str; 2] = [r"C:\Program Files\Git\bin\bash.exe", r"C:\Program Files (x86)\Git\bin\bash.exe"];
const WINDOWS_BASH_PROGRAM: &str = "bash.exe";
const WSL_LAUNCHER_DIRECTORY: &str = "system32";
const WINDOWS_FALLBACK_SHELL: &str = "cmd";
const WINDOWS_FALLBACK_SHELL_FLAG: &str = "/C";
const UNIX_SHELL: &str = "sh";
const SHELL_COMMAND_FLAG: &str = "-c";
const PROJECT_DIR_ENV: &str = "CLAUDE_PROJECT_DIR";
const PLUGIN_ROOT_ENV: &str = "CLAUDE_PLUGIN_ROOT";
const PLUGIN_ROOT_BRACED: &str = "${CLAUDE_PLUGIN_ROOT}";
const PLUGIN_ROOT_PLAIN: &str = "$CLAUDE_PLUGIN_ROOT";
const COMMAND_HANDLER_TYPE: &str = "command";
const DEFAULT_BLOCK_REASON: &str = "Blocked by a hook";
const DEFAULT_STOP_REASON: &str = "Stopped by a hook";

/// The `PreToolUse` event name.
pub const PRE_TOOL_USE: &str = "PreToolUse";
/// The `PostToolUse` event name.
pub const POST_TOOL_USE: &str = "PostToolUse";
/// The `UserPromptSubmit` event name.
pub const USER_PROMPT_SUBMIT: &str = "UserPromptSubmit";
/// The `Stop` event name.
pub const STOP: &str = "Stop";
/// The `SessionStart` event name.
pub const SESSION_START: &str = "SessionStart";

const TOOL_EVENTS: [&str; 3] = [PRE_TOOL_USE, POST_TOOL_USE, "PermissionRequest"];
const CONTEXT_STDOUT_EVENTS: [&str; 2] = [USER_PROMPT_SUBMIT, SESSION_START];
const BLOCKING_EVENTS: [&str; 3] = [USER_PROMPT_SUBMIT, STOP, POST_TOOL_USE];

/// One hook command from a settings file or a plugin.
#[derive(Debug, Clone, PartialEq)]
pub struct HookCommand {
    /// The Claude Code event the hook listens to, such as `PreToolUse`.
    pub event: String,
    /// The matcher of the hook group the command belongs to.
    pub matcher: Option<String>,
    /// The shell command to run.
    pub command: String,
    /// The timeout in seconds; a default applies when missing.
    pub timeout_secs: Option<u64>,
    /// The plugin directory behind `CLAUDE_PLUGIN_ROOT`, for plugin hooks.
    pub plugin_root: Option<PathBuf>,
    /// Where the hook was defined, for display.
    pub source: String,
}

/// A permission decision a PreToolUse hook returned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookDecision {
    /// The tool call may run without asking.
    Allow,
    /// The tool call must not run.
    Deny,
    /// The user must be asked.
    Ask,
}

/// One hook that ran.
#[derive(Debug, Clone, PartialEq)]
pub struct HookRun {
    /// The command that ran.
    pub command: String,
    /// The exit code; missing when the hook timed out or could not start.
    pub exit_code: Option<i32>,
    /// Standard output, or standard error when the output was empty.
    pub output: String,
    /// Whether the hook blocked or denied.
    pub blocked: bool,
}

/// What the hooks of one event decided together.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HookOutcome {
    /// The reason to stop the turn, prompt or tool result.
    pub block: Option<String>,
    /// The strongest permission decision of a PreToolUse event.
    pub decision: Option<HookDecision>,
    /// The reasons behind the final decision.
    pub reason: Option<String>,
    /// Extra context hooks asked to add, in order.
    pub context: Vec<String>,
    /// Every hook that ran.
    pub runs: Vec<HookRun>,
}

/// What one hook's result means for its event.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HookVerdict {
    /// The reason to stop the turn, prompt or tool result.
    pub block: Option<String>,
    /// The permission decision, for PreToolUse.
    pub decision: Option<HookDecision>,
    /// The reason that goes with the decision.
    pub reason: Option<String>,
    /// Extra context to add.
    pub context: Vec<String>,
}

impl HookVerdict {
    /// Whether the hook blocked or denied.
    pub fn blocked(&self) -> bool {
        self.block.is_some() || self.decision == Some(HookDecision::Deny)
    }
}

/// Parses the `hooks` object of a Claude Code settings file or a plugin's hooks.json (the file's top-level `hooks` key, or the object itself). Only `type: "command"` handlers (or handlers without type) are kept.
pub fn hooks_from_settings(hooks: &Value, plugin_root: Option<&Path>, source: &str) -> Vec<HookCommand> {
    let events = hooks.get("hooks").filter(|nested| nested.is_object()).unwrap_or(hooks);
    let Some(events) = events.as_object() else { return Vec::new() };
    let mut found = Vec::new();
    for (event, groups) in events {
        let Some(groups) = groups.as_array() else { continue };
        for group in groups {
            let matcher = group.get("matcher").and_then(Value::as_str).map(str::to_owned);
            let Some(handlers) = group.get("hooks").and_then(Value::as_array) else { continue };
            for handler in handlers {
                let kind = handler.get("type").and_then(Value::as_str).unwrap_or(COMMAND_HANDLER_TYPE);
                let command = handler.get("command").and_then(Value::as_str).map(str::trim).filter(|command| !command.is_empty());
                let (COMMAND_HANDLER_TYPE, Some(command)) = (kind, command) else { continue };
                found.push(HookCommand {
                    event: event.clone(),
                    matcher: matcher.clone(),
                    command: command.to_owned(),
                    timeout_secs: handler.get("timeout").and_then(Value::as_u64),
                    plugin_root: plugin_root.map(Path::to_path_buf),
                    source: source.to_owned(),
                });
            }
        }
    }
    found
}

/// Whether a matcher matches a tool name the way Claude Code does: missing, empty or "*" matches everything; otherwise it is a regex anchored to the whole name (e.g. "Edit|Write", "mcp__github__.*", "Bash"). An invalid regex falls back to exact comparison.
pub fn matches(matcher: Option<&str>, target: &str) -> bool {
    let Some(matcher) = matcher.map(str::trim).filter(|matcher| !matcher.is_empty() && *matcher != WILDCARD_MATCHER) else { return true };
    match Regex::new(&format!("^(?:{matcher})$")) {
        Ok(pattern) => pattern.is_match(target),
        Err(_) => matcher == target,
    }
}

/// The hooks of `event` whose matcher matches `target` (events without a tool, like UserPromptSubmit/Stop/SessionStart, ignore the matcher except SessionStart which matches the source: startup|resume|clear|compact).
pub fn matching<'a>(hooks: &'a [HookCommand], event: &str, target: Option<&str>) -> Vec<&'a HookCommand> {
    let uses_matcher = TOOL_EVENTS.contains(&event) || event == SESSION_START;
    hooks
        .iter()
        .filter(|hook| hook.event == event)
        .filter(|hook| {
            if !uses_matcher {
                return true;
            }
            match target {
                Some(target) => matches(hook.matcher.as_deref(), target),
                None => matches(hook.matcher.as_deref(), ""),
            }
        })
        .collect()
}

/// Reads what one hook's exit code and output mean for its event, following Claude Code's hook contract.
pub fn interpret(event: &str, exit_code: Option<i32>, stdout: &str, stderr: &str) -> HookVerdict {
    let is_pre_tool_use = event == PRE_TOOL_USE;
    match exit_code {
        Some(BLOCKING_EXIT_CODE) => {
            let reason = Some(stderr.trim().to_owned()).filter(|reason| !reason.is_empty()).unwrap_or_else(|| DEFAULT_BLOCK_REASON.to_owned());
            if is_pre_tool_use {
                HookVerdict { decision: Some(HookDecision::Deny), reason: Some(reason), ..HookVerdict::default() }
            } else if BLOCKING_EVENTS.contains(&event) {
                HookVerdict { block: Some(reason), ..HookVerdict::default() }
            } else {
                HookVerdict::default()
            }
        }
        Some(0) => interpret_success(event, stdout),
        _ => HookVerdict::default(),
    }
}

fn interpret_success(event: &str, stdout: &str) -> HookVerdict {
    let trimmed = stdout.trim();
    let Some(json) = serde_json::from_str::<Value>(trimmed).ok().filter(Value::is_object) else {
        let mut verdict = HookVerdict::default();
        if CONTEXT_STDOUT_EVENTS.contains(&event) && !trimmed.is_empty() {
            verdict.context.push(trimmed.to_owned());
        }
        return verdict;
    };
    let is_pre_tool_use = event == PRE_TOOL_USE;
    let text = |value: Option<&Value>| value.and_then(Value::as_str).map(str::to_owned);
    let mut verdict = HookVerdict::default();
    let top_reason = text(json.get("reason"));
    match json.get("decision").and_then(Value::as_str) {
        Some("block") if is_pre_tool_use => {
            verdict.decision = Some(HookDecision::Deny);
            verdict.reason = Some(top_reason.clone().unwrap_or_else(|| DEFAULT_BLOCK_REASON.to_owned()));
        }
        Some("block") => verdict.block = Some(top_reason.clone().unwrap_or_else(|| DEFAULT_BLOCK_REASON.to_owned())),
        Some("approve") if is_pre_tool_use => {
            verdict.decision = Some(HookDecision::Allow);
            verdict.reason = top_reason;
        }
        _ => {}
    }
    if json.get("continue").and_then(Value::as_bool) == Some(false) {
        verdict.block = Some(text(json.get("stopReason")).unwrap_or_else(|| DEFAULT_STOP_REASON.to_owned()));
    }
    if let Some(specific) = json.get("hookSpecificOutput") {
        if is_pre_tool_use {
            let decision = match specific.get("permissionDecision").and_then(Value::as_str) {
                Some("allow") => Some(HookDecision::Allow),
                Some("deny") => Some(HookDecision::Deny),
                Some("ask") => Some(HookDecision::Ask),
                _ => None,
            };
            if decision.is_some() {
                verdict.decision = decision;
                verdict.reason = text(specific.get("permissionDecisionReason"));
            }
        }
        if let Some(context) = text(specific.get("additionalContext")).filter(|context| !context.trim().is_empty()) {
            verdict.context.push(context);
        }
    }
    verdict
}

fn severity(decision: HookDecision) -> u8 {
    match decision {
        HookDecision::Allow => 0,
        HookDecision::Ask => 1,
        HookDecision::Deny => 2,
    }
}

/// Combines the verdicts of several hooks: Deny beats Ask beats Allow, blocks and reasons join with newlines, contexts keep their order.
pub fn combine(verdicts: &[HookVerdict]) -> HookOutcome {
    let decision = verdicts.iter().filter_map(|verdict| verdict.decision).max_by_key(|decision| severity(*decision));
    let join = |parts: Vec<&str>| Some(parts.join("\n")).filter(|joined| !joined.is_empty());
    let block = join(verdicts.iter().filter_map(|verdict| verdict.block.as_deref()).collect());
    let reason = decision
        .and_then(|decision| join(verdicts.iter().filter(|verdict| verdict.decision == Some(decision)).filter_map(|verdict| verdict.reason.as_deref()).filter(|reason| !reason.is_empty()).collect()));
    let context = verdicts.iter().flat_map(|verdict| verdict.context.iter().cloned()).collect();
    HookOutcome { block, decision, reason, context, runs: Vec::new() }
}

struct RawResult {
    exit_code: Option<i32>,
    stdout: String,
    stderr: String,
}

/// Runs the matching hooks of `event` (concurrently, like Claude Code) with `payload` as JSON on stdin and returns their combined outcome.
pub async fn run_event(hooks: &[HookCommand], event: &str, target: Option<&str>, payload: &Value, cwd: &Path, env: &HashMap<String, String>) -> HookOutcome {
    let selected = matching(hooks, event, target);
    if selected.is_empty() {
        return HookOutcome::default();
    }
    let input = payload.to_string();
    let handles: Vec<_> = selected
        .into_iter()
        .map(|hook| {
            let hook = hook.clone();
            let input = input.clone();
            let cwd = cwd.to_path_buf();
            let env = env.clone();
            tokio::spawn(async move {
                let result = run_command(&hook, &input, &cwd, &env).await;
                (hook, result)
            })
        })
        .collect();
    let mut verdicts = Vec::new();
    let mut runs = Vec::new();
    for handle in handles {
        let Ok((hook, result)) = handle.await else { continue };
        let verdict = interpret(event, result.exit_code, &result.stdout, &result.stderr);
        let output = if result.stdout.trim().is_empty() { result.stderr.trim() } else { result.stdout.trim() };
        runs.push(HookRun { command: hook.command.clone(), exit_code: result.exit_code, output: output.to_owned(), blocked: verdict.blocked() });
        verdicts.push(verdict);
    }
    HookOutcome { runs, ..combine(&verdicts) }
}

fn failed(message: String) -> RawResult {
    RawResult { exit_code: None, stdout: String::new(), stderr: message }
}

async fn run_command(hook: &HookCommand, input: &str, cwd: &Path, env: &HashMap<String, String>) -> RawResult {
    let (program, args) = shell_launch(env, &expand_plugin_root(&hook.command, hook.plugin_root.as_deref()));
    let mut command = Command::new(&program);
    command.args(&args).current_dir(cwd).envs(env).env(PROJECT_DIR_ENV, cwd);
    if let Some(root) = &hook.plugin_root {
        command.env(PLUGIN_ROOT_ENV, root);
    }
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    prepare_tree_kill(&mut command);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return failed(format!("cannot start hook ({program}): {error}")),
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input.as_bytes()).await;
        let _ = stdin.shutdown().await;
    }
    let stdout = child.stdout.take().map(|pipe| tokio::spawn(read_all(pipe)));
    let stderr = child.stderr.take().map(|pipe| tokio::spawn(read_all(pipe)));
    let timeout = Duration::from_secs(hook.timeout_secs.unwrap_or(DEFAULT_TIMEOUT_SECS));
    let status = tokio::time::timeout(timeout, child.wait()).await;
    let timed_out = status.is_err();
    if timed_out {
        kill_tree(&mut child).await;
    }
    let collect = |task: Option<tokio::task::JoinHandle<String>>| async move {
        match task {
            Some(task) => task.await.unwrap_or_default(),
            None => String::new(),
        }
    };
    let stdout = collect(stdout).await;
    let mut stderr = collect(stderr).await;
    let exit_code = match status {
        Ok(Ok(status)) => status.code(),
        Ok(Err(error)) => {
            stderr = format!("{stderr}{error}");
            None
        }
        Err(_) => {
            stderr = format!("hook timed out after {} s\n{stderr}", timeout.as_secs());
            None
        }
    };
    RawResult { exit_code, stdout, stderr }
}

async fn read_all<R: tokio::io::AsyncRead + Unpin>(mut pipe: R) -> String {
    let mut bytes = Vec::new();
    let _ = pipe.read_to_end(&mut bytes).await;
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Replaces `${CLAUDE_PLUGIN_ROOT}` and `$CLAUDE_PLUGIN_ROOT` in a hook command with the plugin directory, written with forward slashes.
pub fn expand_plugin_root(command: &str, plugin_root: Option<&Path>) -> String {
    match plugin_root {
        Some(root) => {
            let root = root.to_string_lossy().replace('\\', "/");
            command.replace(PLUGIN_ROOT_BRACED, &root).replace(PLUGIN_ROOT_PLAIN, &root)
        }
        None => command.to_owned(),
    }
}

fn shell_launch(env: &HashMap<String, String>, command: &str) -> (String, Vec<String>) {
    if !cfg!(windows) {
        return (UNIX_SHELL.to_owned(), vec![SHELL_COMMAND_FLAG.to_owned(), command.to_owned()]);
    }
    match find_git_bash(env) {
        Some(bash) => (bash.to_string_lossy().into_owned(), vec![SHELL_COMMAND_FLAG.to_owned(), quoted_for_msys(command)]),
        None => (WINDOWS_FALLBACK_SHELL.to_owned(), vec![WINDOWS_FALLBACK_SHELL_FLAG.to_owned(), command.to_owned()]),
    }
}

/// The command with a trailing space, so Windows quotes the whole argument: Git Bash misreads the escaped quotes of an
/// argument that has quotes but no space, such as `"${CLAUDE_PLUGIN_ROOT}/hooks/run.sh"`.
pub fn quoted_for_msys(command: &str) -> String {
    format!("{command} ")
}

fn find_git_bash(env: &HashMap<String, String>) -> Option<PathBuf> {
    let configured = env.get(GIT_BASH_ENV).cloned().or_else(|| std::env::var(GIT_BASH_ENV).ok()).map(PathBuf::from);
    let known = GIT_BASH_LOCATIONS.iter().map(PathBuf::from);
    let on_path = std::env::var_os("PATH")
        .into_iter()
        .flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .filter(|directory| !directory.to_string_lossy().to_lowercase().contains(WSL_LAUNCHER_DIRECTORY))
        .map(|directory| directory.join(WINDOWS_BASH_PROGRAM));
    configured.into_iter().chain(known).chain(on_path).find(|candidate| candidate.is_file())
}

fn camel_to_snake(key: &str) -> String {
    let mut snake = String::with_capacity(key.len() + 2);
    let mut previous_lower = false;
    for character in key.chars() {
        if character.is_uppercase() {
            if previous_lower {
                snake.push('_');
            }
            snake.extend(character.to_lowercase());
        } else {
            snake.push(character);
        }
        previous_lower = character.is_lowercase() || character.is_ascii_digit();
    }
    snake
}

fn snake_case_keys(input: &Value) -> Map<String, Value> {
    input.as_object().map(|object| object.iter().map(|(key, value)| (camel_to_snake(key), value.clone())).collect()).unwrap_or_default()
}

fn claude_tool_name(name: &str, kind: Option<&str>) -> Option<&'static str> {
    let by_name = match name.to_lowercase().as_str() {
        "shell" | "bash" => Some("Bash"),
        "read" => Some("Read"),
        "edit" => Some("Edit"),
        "write" => Some("Write"),
        "patch" | "multiedit" | "apply_patch" => Some("MultiEdit"),
        "glob" => Some("Glob"),
        "grep" => Some("Grep"),
        "list" | "ls" => Some("LS"),
        "webfetch" => Some("WebFetch"),
        "websearch" => Some("WebSearch"),
        "todowrite" => Some("TodoWrite"),
        "task" | "subagent" => Some("Task"),
        "skill" => Some("Skill"),
        "question" => Some("AskUserQuestion"),
        _ => None,
    };
    by_name.or_else(|| match kind {
        Some("execute") => Some("Bash"),
        Some("read") => Some("Read"),
        Some("edit") => Some("Edit"),
        Some("fetch") => Some("WebFetch"),
        Some("search") => Some("Grep"),
        _ => None,
    })
}

/// The Claude Code name and input of an OpenCode tool call, so hooks see the tools they were written for.
pub fn claude_tool(name: &str, kind: Option<&str>, raw_input: &Value) -> (String, Value) {
    let Some(tool) = claude_tool_name(name, kind) else { return (name.to_owned(), raw_input.clone()) };
    let mut input = snake_case_keys(raw_input);
    if matches!(tool, "Read" | "Edit" | "Write") && !input.contains_key("file_path") {
        if let Some(path) = input.remove("path") {
            input.insert("file_path".to_owned(), path);
        }
    }
    (tool.to_owned(), Value::Object(input))
}

/// The JSON payload Claude Code sends a hook: session_id, transcript_path (empty string), cwd, hook_event_name, plus the event's own fields (merge `fields` in).
pub fn payload(event: &str, session_id: &str, cwd: &Path, fields: Value) -> Value {
    let mut base = json!({
        "session_id": session_id,
        "transcript_path": "",
        "cwd": cwd.to_string_lossy(),
        "hook_event_name": event,
    });
    if let (Some(base), Value::Object(fields)) = (base.as_object_mut(), fields) {
        base.extend(fields);
    }
    base
}

#[cfg(test)]
#[path = "../tests/unit/claude_hooks.rs"]
mod tests;
