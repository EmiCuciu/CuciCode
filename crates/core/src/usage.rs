use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::AppResult;
use crate::jsonfile::{read_optional, write_atomic};

const HOUR_MS: u64 = 3_600_000;
const LIVE_TIMEOUT_SECONDS: u64 = 8;
const LIVE_INTERVAL_MS: u64 = 180_000;
const SHARED_LIMITS_FILE: &str = "cucicode-usage-limits.json";
const USAGE_ENDPOINT_ENV: &str = "CUCICODE_USAGE_URL";
const USAGE_BETA_ENV: &str = "CUCICODE_USAGE_BETA";
const DEFAULT_USAGE_ENDPOINT: &str = "https://api.anthropic.com/api/oauth/usage";
const DEFAULT_USAGE_BETA: &str = "oauth-2025-04-20";

/// One usage window as Claude Code last fetched it from Anthropic.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct WindowUsage {
    pub utilization: f64,
    pub resets_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ReportedLimits {
    pub fetched_at_ms: u64,
    pub five_hour: Option<WindowUsage>,
    pub seven_day: Option<WindowUsage>,
}

fn window(utilization: &Value, key: &str) -> Option<WindowUsage> {
    let entry = utilization.get(key)?;
    Some(WindowUsage { utilization: entry.get("utilization")?.as_f64()?, resets_at: entry.get("resets_at").and_then(Value::as_str).map(str::to_owned) })
}

/// Reads the figures Claude Code caches in its state file. They are as fresh as its last fetch.
pub fn parse_limits(state: &Value) -> Option<ReportedLimits> {
    let cached = state.get("cachedUsageUtilization")?;
    let utilization = cached.get("utilization")?;
    Some(ReportedLimits { fetched_at_ms: cached.get("fetchedAtMs")?.as_u64()?, five_hour: window(utilization, "five_hour"), seven_day: window(utilization, "seven_day") })
}

pub fn cached_limits(state_file: &Path) -> AppResult<Option<ReportedLimits>> {
    Ok(read_optional(state_file)?.as_ref().and_then(parse_limits))
}

/// Where the live figures come from, so a changed endpoint needs no rebuild.
pub struct LiveSource {
    pub credentials_file: PathBuf,
    pub endpoint: String,
    pub beta_header: String,
    /// Shared by every CuciCode window, so together they ask Anthropic at most once per interval.
    pub shared_file: PathBuf,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SharedLimits {
    attempted_at_ms: u64,
    limits: Option<ReportedLimits>,
}

impl LiveSource {
    pub fn from_environment(credentials_file: PathBuf) -> Self {
        let setting = |name: &str, default: &str| std::env::var(name).ok().filter(|value| !value.is_empty()).unwrap_or_else(|| default.to_owned());
        Self {
            credentials_file,
            endpoint: setting(USAGE_ENDPOINT_ENV, DEFAULT_USAGE_ENDPOINT),
            beta_header: setting(USAGE_BETA_ENV, DEFAULT_USAGE_BETA),
            shared_file: std::env::temp_dir().join(SHARED_LIMITS_FILE),
        }
    }
}

/// The login token Claude Code stored, unless it has already expired (refreshing it is Claude Code's job).
pub fn access_token(credentials: &Value, now_ms: u64) -> Option<String> {
    let login = credentials.get("claudeAiOauth")?;
    let token = login.get("accessToken")?.as_str()?;
    let still_valid = login.get("expiresAt").and_then(Value::as_u64).is_none_or(|expires_at| expires_at > now_ms);
    (still_valid && !token.is_empty()).then(|| token.to_owned())
}

/// Parses the endpoint's answer, which has the same shape as the cached `utilization` object.
pub fn parse_live_limits(body: &Value, fetched_at_ms: u64) -> Option<ReportedLimits> {
    let (five_hour, seven_day) = (window(body, "five_hour"), window(body, "seven_day"));
    (five_hour.is_some() || seven_day.is_some()).then_some(ReportedLimits { fetched_at_ms, five_hour, seven_day })
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |duration| duration.as_millis() as u64)
}

fn fetch_live(source: &LiveSource, now: u64) -> Option<ReportedLimits> {
    let token = access_token(read_optional(&source.credentials_file).ok().flatten().as_ref()?, now)?;
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(LIVE_TIMEOUT_SECONDS))).build().into();
    let mut response = agent.get(&source.endpoint).header("Authorization", &format!("Bearer {token}")).header("anthropic-beta", &source.beta_header).header("User-Agent", "cucicode").call().ok()?;
    let body: Value = serde_json::from_str(&response.body_mut().read_to_string().ok()?).ok()?;
    parse_live_limits(&body, now)
}

/// The current figures from Anthropic, asked at most once per interval and kept when Anthropic refuses (it rate-limits this endpoint),
/// falling back to what Claude Code last cached.
pub fn reported_limits(state_file: &Path, source: &LiveSource) -> AppResult<Option<ReportedLimits>> {
    let now = now_ms();
    let shared: SharedLimits = read_optional(&source.shared_file).ok().flatten().and_then(|value| serde_json::from_value(value).ok()).unwrap_or_default();
    let limits = if now.saturating_sub(shared.attempted_at_ms) < LIVE_INTERVAL_MS {
        shared.limits
    } else {
        let limits = fetch_live(source, now).or(shared.limits);
        let attempt = SharedLimits { attempted_at_ms: now, limits: limits.clone() };
        if let Ok(value) = serde_json::to_value(&attempt) {
            write_atomic(&source.shared_file, &value).ok();
        }
        limits
    };
    match limits {
        Some(limits) => Ok(Some(limits)),
        None => cached_limits(state_file),
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UsageRow {
    /// The encoded project folder name under `~/.claude/projects`.
    pub project: String,
    pub session_id: String,
    /// `main` for the main thread, otherwise the subagent type.
    pub agent: String,
    pub model: String,
    pub hour_start_ms: u64,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub messages: u32,
}

#[derive(Deserialize, specta::Type)]
struct Line {
    #[serde(rename = "type")]
    kind: String,
    timestamp: Option<String>,
    message: Option<Message>,
}

#[derive(Deserialize, specta::Type)]
struct Message {
    id: Option<String>,
    model: Option<String>,
    usage: Option<Usage>,
}

#[derive(Deserialize, Clone, Copy, Default, specta::Type)]
struct Usage {
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
    #[serde(default)]
    cache_read_input_tokens: u64,
    #[serde(default)]
    cache_creation_input_tokens: u64,
}

/// Parses an RFC 3339 UTC timestamp such as `2026-11-16T11:05:15.675Z` to milliseconds since the epoch.
pub fn parse_timestamp_ms(text: &str) -> Option<u64> {
    let bytes = text.as_bytes();
    if bytes.len() < 19 || bytes[4] != b'-' || bytes[7] != b'-' || bytes[10] != b'T' {
        return None;
    }
    let number = |range: std::ops::Range<usize>| text.get(range)?.parse::<u64>().ok();
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let millis = text
        .get(19..)
        .and_then(|rest| rest.strip_prefix('.'))
        .map(|rest| rest.chars().take_while(char::is_ascii_digit).take(3).collect::<String>())
        .and_then(|digits| format!("{digits:0<3}").parse::<u64>().ok())
        .unwrap_or(0);
    // Days from the civil date (proleptic Gregorian), counted from 1970-01-01.
    let shifted_year = if month <= 2 { year - 1 } else { year };
    let era = shifted_year / 400;
    let year_of_era = shifted_year - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = (era * 146_097 + day_of_era).checked_sub(719_468)?;
    Some(((days * 24 + hour) * 60 + minute) * 60_000 + second * 1000 + millis)
}

/// Adds one transcript's usage to the totals. Each assistant message is counted once, however many lines repeat it.
pub fn read_transcript(reader: impl BufRead, project: &str, session_id: &str, agent: &str, since_ms: u64, rows: &mut HashMap<(String, String, String, String, u64), UsageRow>) {
    let mut seen: HashMap<String, (u64, String, Usage)> = HashMap::new();
    for line in reader.lines().map_while(Result::ok) {
        if !line.contains("\"assistant\"") || !line.contains("\"usage\"") {
            continue;
        }
        let Ok(parsed) = serde_json::from_str::<Line>(&line) else { continue };
        if parsed.kind != "assistant" {
            continue;
        }
        let Some(message) = parsed.message else { continue };
        let (Some(id), Some(usage)) = (message.id, message.usage) else { continue };
        let Some(timestamp) = parsed.timestamp.as_deref().and_then(parse_timestamp_ms) else { continue };
        seen.insert(id, (timestamp, message.model.unwrap_or_else(|| "unknown".into()), usage));
    }
    for (timestamp, model, usage) in seen.into_values() {
        if timestamp < since_ms || model.starts_with('<') {
            continue;
        }
        let hour = timestamp - timestamp % HOUR_MS;
        let key = (project.to_owned(), session_id.to_owned(), agent.to_owned(), model.clone(), hour);
        let row =
            rows.entry(key).or_insert_with(|| UsageRow { project: project.to_owned(), session_id: session_id.to_owned(), agent: agent.to_owned(), model, hour_start_ms: hour, ..UsageRow::default() });
        row.input += usage.input_tokens;
        row.output += usage.output_tokens;
        row.cache_read += usage.cache_read_input_tokens;
        row.cache_write += usage.cache_creation_input_tokens;
        row.messages += 1;
    }
}

fn modified_ms(path: &Path) -> u64 {
    fs::metadata(path).and_then(|metadata| metadata.modified()).ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map_or(0, |duration| duration.as_millis() as u64)
}

fn agent_type(meta_file: &Path) -> String {
    read_optional(meta_file).ok().flatten().and_then(|meta| meta.get("agentType").and_then(Value::as_str).map(str::to_owned)).unwrap_or_else(|| "subagent".into())
}

fn scan_project_dir(dir: &Path, project: &str, since_ms: u64, rows: &mut HashMap<(String, String, String, String, u64), UsageRow>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.is_file() && path.extension().is_some_and(|extension| extension == "jsonl") {
            if modified_ms(&path) < since_ms {
                continue;
            }
            let session = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
            if let Ok(file) = File::open(&path) {
                read_transcript(BufReader::new(file), project, &session, "main", since_ms, rows);
            }
        } else if path.is_dir() {
            let session = entry.file_name().to_string_lossy().into_owned();
            let Ok(subagents) = fs::read_dir(path.join("subagents")) else { continue };
            for subagent in subagents.filter_map(Result::ok).map(|item| item.path()).filter(|item| item.extension().is_some_and(|extension| extension == "jsonl")) {
                if modified_ms(&subagent) < since_ms {
                    continue;
                }
                let agent = agent_type(&subagent.with_extension("meta.json"));
                if let Ok(file) = File::open(&subagent) {
                    read_transcript(BufReader::new(file), project, &session, &agent, since_ms, rows);
                }
            }
        }
    }
}

/// Token usage counted from transcripts, grouped by project folder, session, agent, model and hour.
///
/// The transcript format is internal to Claude Code and may change, so this is the only
/// place that reads it; lines it does not understand are skipped.
pub fn scan(projects_dir: &Path, since_ms: u64) -> Vec<UsageRow> {
    let mut rows = HashMap::new();
    if let Ok(entries) = fs::read_dir(projects_dir) {
        for entry in entries.filter_map(Result::ok).filter(|entry| entry.path().is_dir()) {
            let project = entry.file_name().to_string_lossy().into_owned();
            scan_project_dir(&entry.path(), &project, since_ms, &mut rows);
        }
    }
    let mut list: Vec<UsageRow> = rows.into_values().collect();
    list.sort_by(|left, right| {
        (left.hour_start_ms, &left.project, &left.session_id, &left.agent, &left.model).cmp(&(right.hour_start_ms, &right.project, &right.session_id, &right.agent, &right.model))
    });
    list
}

#[cfg(test)]
#[path = "../tests/unit/usage.rs"]
mod tests;
