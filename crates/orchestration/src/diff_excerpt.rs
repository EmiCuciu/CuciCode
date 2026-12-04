//! The part of a file's diff around a review comment's line.

use std::sync::LazyLock;

use regex::Regex;

use crate::protocol::{DiffExcerpt, DiffLine};

/// Lines kept on each side of the comment's line.
pub const EXCERPT_CONTEXT_LINES: usize = 30;

const HUNK_HEADER_PATTERN: &str = r"^@@ -([0-9]+)(?:,[0-9]+)? \+([0-9]+)(?:,[0-9]+)? @@";

static HUNK_HEADER: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(HUNK_HEADER_PATTERN).ok());

fn hunks(diff: &str) -> Vec<Vec<DiffLine>> {
    let mut out: Vec<Vec<DiffLine>> = Vec::new();
    let mut open = false;
    let mut old_line = 0_i64;
    let mut new_line = 0_i64;
    for raw in diff.split('\n') {
        if let Some(head) = HUNK_HEADER.as_ref().and_then(|pattern| pattern.captures(raw)) {
            out.push(Vec::new());
            open = true;
            old_line = head.get(1).and_then(|found| found.as_str().parse().ok()).unwrap_or(0);
            new_line = head.get(2).and_then(|found| found.as_str().parse().ok()).unwrap_or(0);
            continue;
        }
        if !open {
            continue;
        }
        let Some(current) = out.last_mut() else { continue };
        let text = raw.get(1..).unwrap_or_default().to_owned();
        match raw.chars().next() {
            Some('+') => {
                current.push(DiffLine { kind: "+".into(), old: None, new: Some(new_line), text });
                new_line += 1;
            }
            Some('-') => {
                current.push(DiffLine { kind: "-".into(), old: Some(old_line), new: None, text });
                old_line += 1;
            }
            Some(' ') => {
                current.push(DiffLine { kind: " ".into(), old: Some(old_line), new: Some(new_line), text });
                old_line += 1;
                new_line += 1;
            }
            _ if !raw.starts_with('\\') => open = false,
            _ => {}
        }
    }
    out
}

/// The hunk of a one-file unified diff that holds `line` of the changed file, clipped to a few lines around it.
/// A line outside every hunk is not part of the change: no lines and `in_diff` false. Line 0 (the whole file): None.
pub fn diff_excerpt(diff: &str, line: i64, keep: usize) -> Option<DiffExcerpt> {
    if line <= 0 {
        return None;
    }
    for hunk in hunks(diff) {
        let Some(focus) = hunk.iter().position(|entry| entry.new == Some(line)) else { continue };
        let from = focus.saturating_sub(keep);
        let to = (focus + keep + 1).min(hunk.len());
        return Some(DiffExcerpt { lines: hunk[from..to].to_vec(), focus: i64::try_from(focus - from).unwrap_or(0), in_diff: true });
    }
    Some(DiffExcerpt { lines: Vec::new(), focus: -1, in_diff: false })
}

#[cfg(test)]
#[path = "../tests/unit/diff_excerpt.rs"]
mod tests;
