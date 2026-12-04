use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;
use tokio::process::Command;

use crate::error::AppResult;
use crate::jsonfile::read_optional;
use crate::rust_mode;
use crate::settings::cucicode::{effective_setting, read_project_settings, ProjectSettings};

const MAX_OUTPUT_CHARS: usize = 20_000;
const COMMAND_TIMEOUT: Duration = Duration::from_secs(15 * 60);

fn package_manager(project: &Path) -> &'static str {
    if project.join("pnpm-lock.yaml").is_file() {
        "pnpm"
    } else if project.join("yarn.lock").is_file() {
        "yarn"
    } else if project.join("bun.lockb").is_file() || project.join("bun.lock").is_file() {
        "bun"
    } else {
        "npm"
    }
}

/// Guesses the commands that verify a project, from the build files at its root.
pub fn detect(project: &Path) -> Vec<String> {
    let mut commands = Vec::new();
    if let Ok(Some(package)) = read_optional(&project.join("package.json")) {
        let manager = package_manager(project);
        let scripts = package.get("scripts").and_then(Value::as_object);
        for script in ["typecheck", "lint", "test", "build"] {
            let defined = scripts.and_then(|scripts| scripts.get(script)).and_then(Value::as_str);
            if defined.is_some_and(|body| !body.contains("no test specified")) {
                commands.push(format!("{manager} run {script}"));
            }
        }
    }
    if project.join("Cargo.toml").is_file() {
        commands.push("cargo test".into());
    }
    if project.join("go.mod").is_file() {
        commands.push("go test ./...".into());
    }
    if project.join("pom.xml").is_file() {
        commands.push("mvn -q test".into());
    }
    if project.join("build.gradle").is_file() || project.join("build.gradle.kts").is_file() {
        let wrapper = if cfg!(windows) { "gradlew.bat" } else { "./gradlew" };
        let has_wrapper = project.join("gradlew").is_file() || project.join("gradlew.bat").is_file();
        commands.push(format!("{} test", if has_wrapper { wrapper } else { "gradle" }));
    }
    if project.join("pyproject.toml").is_file() || project.join("pytest.ini").is_file() {
        commands.push("pytest".into());
    }
    commands
}

const DETECTED_CARGO_TEST: &str = "cargo test";

/// The commands that verify a project: the ones it configures, otherwise the detected ones, with Rust Mode's cargo checks in place of a bare `cargo test`.
pub fn project_commands(project: &Path) -> AppResult<Vec<String>> {
    let settings = read_project_settings(project)?;
    Ok(commands_for(project, &settings))
}

fn commands_for(project: &Path, settings: &ProjectSettings) -> Vec<String> {
    let configured: Vec<String> = effective_setting(settings, &["checks", "commands"])
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|command| command.as_str().map(str::trim).filter(|command| !command.is_empty()).map(str::to_owned))
        .collect();
    if !configured.is_empty() {
        return configured;
    }
    let detected = detect(project);
    let mode = rust_mode::resolve(project, settings);
    if !(mode.active && mode.cargo) {
        return detected;
    }
    let mut commands: Vec<String> = detected.into_iter().filter(|command| command != DETECTED_CARGO_TEST).collect();
    commands.extend(rust_mode::check_commands(&mode));
    commands
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CheckResult {
    pub command: String,
    pub passed: bool,
    pub exit_code: Option<i32>,
    pub output: String,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CheckRun {
    pub passed: bool,
    pub results: Vec<CheckResult>,
}

/// Keeps the end of long output, where compilers and test runners print the failure.
pub fn tail(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_owned();
    }
    let kept: String = text.chars().skip(count - max_chars).collect();
    format!("[… {} earlier characters omitted …]\n{kept}", count - max_chars)
}

async fn run_one(dir: &Path, command_line: &str) -> CheckResult {
    let started = Instant::now();
    let mut command = if cfg!(windows) {
        let mut command = Command::new("cmd");
        command.args(["/D", "/S", "/C", command_line]);
        command
    } else {
        let mut command = Command::new("sh");
        command.args(["-c", command_line]);
        command
    };
    command.env_clear().envs(crate::system_env::current());
    command.current_dir(dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let finish = |passed: bool, exit_code: Option<i32>, output: String| CheckResult {
        command: command_line.to_owned(),
        passed,
        exit_code,
        output: tail(output.trim(), MAX_OUTPUT_CHARS),
        duration_ms: started.elapsed().as_millis() as u64,
    };
    let child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return finish(false, None, format!("could not start the command: {error}")),
    };
    match tokio::time::timeout(COMMAND_TIMEOUT, child.wait_with_output()).await {
        Ok(Ok(output)) => {
            let text = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
            finish(output.status.success(), output.status.code(), text)
        }
        Ok(Err(error)) => finish(false, None, format!("the command failed to run: {error}")),
        Err(_) => finish(false, None, format!("timed out after {} minutes", COMMAND_TIMEOUT.as_secs() / 60)),
    }
}

/// Runs the commands in order and stops at the first failure, so the output shown is the first thing to fix.
pub async fn run(dir: &Path, commands: &[String]) -> AppResult<CheckRun> {
    let mut results = Vec::new();
    for command in commands {
        let result = run_one(dir, command).await;
        let passed = result.passed;
        results.push(result);
        if !passed {
            break;
        }
    }
    Ok(CheckRun { passed: results.iter().all(|result| result.passed), results })
}

#[cfg(test)]
#[path = "../tests/unit/checks.rs"]
mod tests;
