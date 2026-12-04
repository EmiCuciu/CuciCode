//! Small text helpers for what the screens print: ages, costs, durations and context shares.

const MINUTE_MS: f64 = 60_000.0;
const HOUR_MS: f64 = 60.0 * MINUTE_MS;
const DAY_MS: f64 = 24.0 * HOUR_MS;
const WEEK_MS: f64 = 7.0 * DAY_MS;
const MONTH_MS: f64 = 30.0 * DAY_MS;
const YEAR_MS: f64 = 365.0 * DAY_MS;
const JUST_NOW_MS: f64 = 45_000.0;
const CENT: f64 = 0.01;

/// How long ago `then_ms` was, as a short phrase such as `5m ago`; both are milliseconds since the epoch.
pub fn relative_age(now_ms: f64, then_ms: f64) -> String {
    let elapsed = (now_ms - then_ms).max(0.0);
    let (count, unit) = if elapsed < JUST_NOW_MS {
        return "just now".to_owned();
    } else if elapsed < HOUR_MS {
        (elapsed / MINUTE_MS, "m")
    } else if elapsed < DAY_MS {
        (elapsed / HOUR_MS, "h")
    } else if elapsed < WEEK_MS {
        (elapsed / DAY_MS, "d")
    } else if elapsed < MONTH_MS {
        (elapsed / WEEK_MS, "w")
    } else if elapsed < YEAR_MS {
        (elapsed / MONTH_MS, "mo")
    } else {
        (elapsed / YEAR_MS, "y")
    };
    format!("{}{unit} ago", count.floor().max(1.0))
}

/// The first `max_chars` characters of `text`, and whether anything was left out.
pub fn clip(text: &str, max_chars: usize) -> (&str, bool) {
    match text.char_indices().nth(max_chars) {
        Some((end, _)) => (&text[..end], true),
        None => (text, false),
    }
}

/// The first line of `text`, cut to `max_chars` characters with an ellipsis.
pub fn shorten(text: &str, max_chars: usize) -> String {
    let line = text.lines().next().unwrap_or_default().trim();
    if line.chars().count() > max_chars {
        format!("{}…", line.chars().take(max_chars).collect::<String>())
    } else {
        line.to_owned()
    }
}

/// A cost in dollars: four decimals below a cent, two above.
pub fn format_cost(usd: f64) -> String {
    if usd > 0.0 && usd < CENT {
        format!("${usd:.4}")
    } else {
        format!("${usd:.2}")
    }
}

/// A duration: `0.9s` under a minute, `1m 05s` above.
pub fn format_duration(ms: f64) -> String {
    let seconds = (ms / 1000.0).max(0.0);
    if seconds < 60.0 {
        format!("{seconds:.1}s")
    } else {
        let whole = seconds.floor() as u64;
        format!("{}m {:02}s", whole / 60, whole % 60)
    }
}

const KIBIBYTE: f64 = 1024.0;
const MEBIBYTE: f64 = KIBIBYTE * 1024.0;

/// A file size: bytes below a kilobyte, then `1.5 KB` and `2.0 MB`.
pub fn format_size(bytes: u64) -> String {
    let size = bytes as f64;
    if size < KIBIBYTE {
        format!("{bytes} B")
    } else if size < MEBIBYTE {
        format!("{:.1} KB", size / KIBIBYTE)
    } else {
        format!("{:.1} MB", size / MEBIBYTE)
    }
}

/// A count with its noun, such as `1 attachment` or `3 attachments`.
pub fn pluralize(count: usize, singular: &str) -> String {
    if count == 1 {
        format!("1 {singular}")
    } else {
        format!("{count} {singular}s")
    }
}

/// A context share as a whole percentage.
pub fn format_share(share: f64) -> String {
    format!("{}%", (share * 100.0).round() as u64)
}
