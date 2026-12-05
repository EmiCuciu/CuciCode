//! The arithmetic behind the Usage screen, ported from the Tauri app's `usageMath.ts`: totals by a key, the pace of a
//! limit window and what it means for the time left. The data itself comes from `cucicode_core::usage`.

use std::collections::HashMap;

use cucicode_core::usage::{UsageRow, WindowUsage};

/// One hour in milliseconds.
pub const HOUR_MS: u64 = 3_600_000;
/// The length of the short limit window.
pub const FIVE_HOURS_MS: u64 = 5 * HOUR_MS;
/// The length of the weekly limit window.
pub const SEVEN_DAYS_MS: u64 = 7 * 24 * HOUR_MS;
const WORKTREE_MARKER: &str = "--claude-worktrees-";
const FULL_PERCENT: f64 = 100.0;
const MILLION: f64 = 1_000_000.0;
const THOUSAND: f64 = 1_000.0;
const TEN_MILLION: f64 = 10_000_000.0;
const TEN_THOUSAND: f64 = 10_000.0;

/// How far back the screen counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsageRange {
    Day,
    Week,
    Month,
}

impl UsageRange {
    /// Every range, shortest first.
    pub const ALL: [UsageRange; 3] = [UsageRange::Day, UsageRange::Week, UsageRange::Month];

    /// The length of the range in milliseconds.
    pub fn millis(self) -> u64 {
        match self {
            Self::Day => 24 * HOUR_MS,
            Self::Week => SEVEN_DAYS_MS,
            Self::Month => 30 * 24 * HOUR_MS,
        }
    }

    /// The name shown on the range button.
    pub fn label(self) -> &'static str {
        match self {
            Self::Day => "24 hours",
            Self::Week => "7 days",
            Self::Month => "30 days",
        }
    }
}

/// Token totals of one group of rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Totals {
    pub key: String,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub messages: u64,
    pub fresh: u64,
}

/// Groups rows by a key, biggest by fresh tokens first. Fresh tokens are input, output and cache writes; cache reads are
/// listed apart because they re-read earlier input.
pub fn sum_by(rows: &[UsageRow], key_of: impl Fn(&UsageRow) -> String) -> Vec<Totals> {
    let mut groups: HashMap<String, Totals> = HashMap::new();
    for row in rows {
        let key = key_of(row);
        let total = groups.entry(key.clone()).or_insert_with(|| Totals { key, input: 0, output: 0, cache_read: 0, cache_write: 0, messages: 0, fresh: 0 });
        total.input += row.input;
        total.output += row.output;
        total.cache_read += row.cache_read;
        total.cache_write += row.cache_write;
        total.messages += u64::from(row.messages);
        total.fresh += row.input + row.output + row.cache_write;
    }
    let mut totals: Vec<Totals> = groups.into_values().collect();
    totals.sort_by(|left, right| right.fresh.cmp(&left.fresh).then_with(|| left.key.cmp(&right.key)));
    totals
}

/// The rows whose hour reaches past `start_ms`.
pub fn since(rows: &[UsageRow], start_ms: u64) -> Vec<UsageRow> {
    rows.iter().filter(|row| row.hour_start_ms + HOUR_MS > start_ms).cloned().collect()
}

/// The registered project a transcript folder belongs to; a story's worktree folder counts as its parent's. Other folders
/// keep their own name.
pub fn project_name(folder: &str, projects: &[(String, String)]) -> String {
    let lowered = folder.to_lowercase();
    if let Some((_, name)) = projects.iter().find(|(id, _)| id.to_lowercase() == lowered) {
        return name.clone();
    }
    let parent = projects.iter().find(|(id, _)| lowered.starts_with(&format!("{}{WORKTREE_MARKER}", id.to_lowercase())));
    parent.map_or_else(|| folder.to_owned(), |(_, name)| name.clone())
}

/// What a window's pace means for the time left in it.
#[derive(Debug, Clone, PartialEq)]
pub enum Outlook {
    Unknown(&'static str),
    Fine { rate_per_hour: f64, resets_at_ms: f64 },
    RunsOut { rate_per_hour: f64, resets_at_ms: f64, runs_out_at_ms: f64 },
    Exhausted { resets_at_ms: f64 },
}

/// The moment in a window's reset text, in milliseconds since the epoch.
pub fn resets_at_ms(window: &WindowUsage) -> Option<f64> {
    window.resets_at.as_deref().and_then(cucicode_core::usage::parse_timestamp_ms).map(|millis| millis as f64)
}

/// Projects a window forward at its average pace so far: utilisation divided by the time since it opened. An estimate.
pub fn outlook(window: Option<&WindowUsage>, fetched_at_ms: f64, window_ms: u64) -> Outlook {
    let Some(window) = window else {
        return Outlook::Unknown("Claude Code has not reported this window yet");
    };
    let Some(resets_at) = resets_at_ms(window) else {
        return Outlook::Unknown("no reset time was reported");
    };
    if window.utilization >= FULL_PERCENT {
        return Outlook::Exhausted { resets_at_ms: resets_at };
    }
    let elapsed = fetched_at_ms - (resets_at - window_ms as f64);
    if elapsed <= 0.0 || window.utilization <= 0.0 {
        return Outlook::Unknown("not enough usage in this window to project from");
    }
    let rate_per_hour = (window.utilization / elapsed) * HOUR_MS as f64;
    let runs_out_at_ms = fetched_at_ms + ((FULL_PERCENT - window.utilization) / rate_per_hour) * HOUR_MS as f64;
    if runs_out_at_ms < resets_at {
        Outlook::RunsOut { rate_per_hour, resets_at_ms: resets_at, runs_out_at_ms }
    } else {
        Outlook::Fine { rate_per_hour, resets_at_ms: resets_at }
    }
}

/// A window whose reset time has passed is stale: the real figure is back near zero.
pub fn is_stale(window: &WindowUsage, now_ms: f64) -> bool {
    resets_at_ms(window).is_some_and(|resets_at| resets_at <= now_ms)
}

/// The window's utilisation as a whole percentage.
pub fn percent_used(window: &WindowUsage) -> u32 {
    window.utilization.round().clamp(0.0, FULL_PERCENT) as u32
}

/// Fresh tokens per hour over the last `hours` hours.
pub fn burn_rate(rows: &[UsageRow], now_ms: u64, hours: u64) -> f64 {
    let start = now_ms.saturating_sub(hours * HOUR_MS);
    let fresh: u64 = since(rows, start).iter().map(|row| row.input + row.output + row.cache_write).sum();
    fresh as f64 / hours.max(1) as f64
}

/// A token count as `1.2k` or `3.4M`.
pub fn format_tokens(value: f64) -> String {
    if value >= MILLION {
        format!("{:.*}M", usize::from(value < TEN_MILLION), value / MILLION)
    } else if value >= THOUSAND {
        format!("{:.*}k", usize::from(value < TEN_THOUSAND), value / THOUSAND)
    } else {
        format!("{}", value.round())
    }
}
