//! What an Edit, MultiEdit or Write tool call changes, as the lines a red and green diff shows.

use serde_json::Value;

/// The most diff lines a row shows; the rest is counted.
pub const MAX_DIFF_LINES: usize = 400;
/// The largest table the line matching may fill; bigger edits fall back to "all removed, all added".
pub const MAX_MATCH_CELLS: usize = 4_000_000;
const EDIT_TOOL: &str = "Edit";
const MULTI_EDIT_TOOL: &str = "MultiEdit";
const WRITE_TOOL: &str = "Write";

/// How a diff line relates to the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffKind {
    Context,
    Removed,
    Added,
    Gap,
}

/// One line of a diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub text: String,
}

/// The change a tool call makes to one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffPreview {
    pub path: String,
    pub lines: Vec<DiffLine>,
    pub hidden: usize,
}

impl DiffPreview {
    /// How many of the shown lines were added and removed.
    pub fn counts(&self) -> (usize, usize) {
        let count = |kind| self.lines.iter().filter(|line| line.kind == kind).count();
        (count(DiffKind::Added), count(DiffKind::Removed))
    }
}

fn line(kind: DiffKind, text: &str) -> DiffLine {
    DiffLine { kind, text: text.to_owned() }
}

fn lines_of(text: &str) -> Vec<&str> {
    if text.is_empty() {
        Vec::new()
    } else {
        text.lines().collect()
    }
}

/// The line difference between two texts: shared lines stay as context, the rest is removed or added.
pub fn line_diff(old: &str, new: &str) -> Vec<DiffLine> {
    let before = lines_of(old);
    let after = lines_of(new);
    let prefix = before.iter().zip(&after).take_while(|(left, right)| left == right).count();
    let suffix = before[prefix..].iter().rev().zip(after[prefix..].iter().rev()).take_while(|(left, right)| left == right).count();
    let old_middle = &before[prefix..before.len() - suffix];
    let new_middle = &after[prefix..after.len() - suffix];
    let mut lines: Vec<DiffLine> = before[..prefix].iter().map(|text| line(DiffKind::Context, text)).collect();
    lines.extend(diff_middle(old_middle, new_middle));
    lines.extend(before[before.len() - suffix..].iter().map(|text| line(DiffKind::Context, text)));
    lines
}

fn removed_then_added(old: &[&str], new: &[&str]) -> Vec<DiffLine> {
    old.iter().map(|text| line(DiffKind::Removed, text)).chain(new.iter().map(|text| line(DiffKind::Added, text))).collect()
}

fn diff_middle(old: &[&str], new: &[&str]) -> Vec<DiffLine> {
    if old.is_empty() || new.is_empty() || old.len().saturating_mul(new.len()) > MAX_MATCH_CELLS {
        return removed_then_added(old, new);
    }
    let width = new.len() + 1;
    let mut common = vec![0_u32; (old.len() + 1) * width];
    for row in (0..old.len()).rev() {
        for column in (0..new.len()).rev() {
            common[row * width + column] = if old[row] == new[column] { common[(row + 1) * width + column + 1] + 1 } else { common[(row + 1) * width + column].max(common[row * width + column + 1]) };
        }
    }
    let (mut row, mut column) = (0, 0);
    let mut lines = Vec::new();
    while row < old.len() && column < new.len() {
        if old[row] == new[column] {
            lines.push(line(DiffKind::Context, old[row]));
            row += 1;
            column += 1;
        } else if common[(row + 1) * width + column] >= common[row * width + column + 1] {
            lines.push(line(DiffKind::Removed, old[row]));
            row += 1;
        } else {
            lines.push(line(DiffKind::Added, new[column]));
            column += 1;
        }
    }
    lines.extend(old[row..].iter().map(|text| line(DiffKind::Removed, text)));
    lines.extend(new[column..].iter().map(|text| line(DiffKind::Added, text)));
    lines
}

fn text_of<'a>(input: &'a Value, key: &str) -> &'a str {
    input.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn capped(path: String, mut lines: Vec<DiffLine>) -> DiffPreview {
    let hidden = lines.len().saturating_sub(MAX_DIFF_LINES);
    lines.truncate(MAX_DIFF_LINES);
    DiffPreview { path, lines, hidden }
}

/// The diff of an Edit, MultiEdit or Write call from its input; `None` for other tools or inputs without a file.
pub fn preview_for(tool: &str, input: &Value) -> Option<DiffPreview> {
    let path = input.get("file_path").and_then(Value::as_str)?.to_owned();
    let lines = match tool {
        EDIT_TOOL => line_diff(text_of(input, "old_string"), text_of(input, "new_string")),
        MULTI_EDIT_TOOL => {
            let edits = input.get("edits").and_then(Value::as_array)?;
            let mut lines = Vec::new();
            for edit in edits {
                if !lines.is_empty() {
                    lines.push(line(DiffKind::Gap, ""));
                }
                lines.extend(line_diff(text_of(edit, "old_string"), text_of(edit, "new_string")));
            }
            lines
        }
        WRITE_TOOL => lines_of(text_of(input, "content")).into_iter().map(|text| line(DiffKind::Added, text)).collect(),
        _ => return None,
    };
    Some(capped(path, lines))
}
