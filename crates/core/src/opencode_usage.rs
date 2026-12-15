//! OpenCode's usage as `opencode stats` reports it, for the Usage screens beside Claude Code's.

use std::ffi::OsStr;
use std::io::ErrorKind;
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{AppError, AppResult};

/// Token counts as OpenCode reports them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OpenCodeTokens {
    pub input: u64,
    pub output: u64,
    pub reasoning: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

impl OpenCodeTokens {
    fn add(&mut self, other: Self) {
        self.input += other.input;
        self.output += other.output;
        self.reasoning += other.reasoning;
        self.cache_read += other.cache_read;
        self.cache_write += other.cache_write;
    }
}

/// One model's share of OpenCode usage; its variants are counted together.
#[derive(Debug, Clone, Default, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OpenCodeModelUsage {
    /// `provider/model`, such as `opencode/big-pickle`.
    pub model: String,
    pub steps: u64,
    pub tokens: OpenCodeTokens,
    pub cost: f64,
}

/// OpenCode's usage over its last days, from `opencode stats`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OpenCodeUsage {
    pub sessions: u64,
    pub prompts: u64,
    pub steps: u64,
    pub tokens: OpenCodeTokens,
    pub cost: f64,
    /// The most used model first.
    pub models: Vec<OpenCodeModelUsage>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawCache {
    read: u64,
    write: u64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawTokens {
    input: u64,
    output: u64,
    reasoning: u64,
    cache: RawCache,
}

impl From<RawTokens> for OpenCodeTokens {
    fn from(raw: RawTokens) -> Self {
        Self { input: raw.input, output: raw.output, reasoning: raw.reasoning, cache_read: raw.cache.read, cache_write: raw.cache.write }
    }
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawModelId {
    id: String,
    #[serde(rename = "providerID")]
    provider_id: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawModel {
    model: RawModelId,
    steps: u64,
    tokens: RawTokens,
    cost: f64,
}

#[derive(Deserialize)]
struct RawStats {
    sessions: u64,
    #[serde(default)]
    prompts: u64,
    #[serde(default)]
    steps: u64,
    #[serde(default)]
    tokens: RawTokens,
    #[serde(default)]
    cost: f64,
    #[serde(default)]
    models: Vec<RawModel>,
}

const OPENCODE_STATS_ARGS: [&str; 5] = ["stats", "--models", "--cost", "--json", "--days"];

/// Reads the JSON of `opencode stats --models --cost --json`; `None` when it does not have that shape.
pub fn parse_opencode_stats(stats: &Value) -> Option<OpenCodeUsage> {
    let raw: RawStats = serde_json::from_value(stats.clone()).ok()?;
    let mut models: Vec<OpenCodeModelUsage> = Vec::new();
    for entry in raw.models {
        let name = if entry.model.provider_id.is_empty() { entry.model.id } else { format!("{}/{}", entry.model.provider_id, entry.model.id) };
        let index = match models.iter().position(|model| model.model == name) {
            Some(index) => index,
            None => {
                models.push(OpenCodeModelUsage { model: name, ..OpenCodeModelUsage::default() });
                models.len() - 1
            }
        };
        let model = &mut models[index];
        model.steps += entry.steps;
        model.tokens.add(entry.tokens.into());
        model.cost += entry.cost;
    }
    models.sort_by(|a, b| b.steps.cmp(&a.steps));
    Some(OpenCodeUsage { sessions: raw.sessions, prompts: raw.prompts, steps: raw.steps, tokens: raw.tokens.into(), cost: raw.cost, models })
}

/// Runs `program stats` for the last `days` days; `None` when OpenCode is not installed.
pub fn opencode_usage(program: &OsStr, days: u32) -> AppResult<Option<OpenCodeUsage>> {
    let mut command = Command::new(program);
    command.env_clear().envs(crate::system_env::current());
    command.args(OPENCODE_STATS_ARGS).arg(days.to_string()).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = match command.output() {
        Ok(output) => output,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(AppError::Invalid(format!("cannot run opencode: {error}"))),
    };
    if !output.status.success() {
        return Err(AppError::Invalid(format!("opencode stats failed: {}", String::from_utf8_lossy(&output.stderr).trim())));
    }
    let stats: Value = serde_json::from_slice(&output.stdout).map_err(|error| AppError::Invalid(format!("cannot read opencode stats: {error}")))?;
    parse_opencode_stats(&stats).map(Some).ok_or_else(|| AppError::Invalid("opencode stats has an unknown shape".into()))
}

#[cfg(test)]
#[path = "../tests/unit/opencode_usage.rs"]
mod tests;
