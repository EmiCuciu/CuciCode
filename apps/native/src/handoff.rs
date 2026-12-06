//! The conversation a chat hands to the other provider when it switches between Claude and OpenCode, so the new
//! model knows what was said and done; the newest part is kept when the conversation is long.

use crate::timeline::Row;

/// The most characters of conversation handed over.
pub const HANDOFF_LIMIT: usize = 24_000;

/// The most characters of one tool result handed over.
pub const TOOL_RESULT_LIMIT: usize = 400;

fn shortened(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let kept: String = text.chars().take(limit).collect();
    format!("{kept}…")
}

fn entry(row: &Row) -> Option<String> {
    match row {
        Row::User { text, .. } => Some(format!("User: {}", text.trim())),
        Row::Assistant { text } => Some(format!("Assistant: {}", text.trim())),
        Row::Tool { name, summary, result, failed, .. } => {
            let outcome = result.as_deref().map(|result| format!(" → {}{}", if *failed { "failed: " } else { "" }, shortened(result.trim(), TOOL_RESULT_LIMIT))).unwrap_or_default();
            Some(format!("Tool {name}({summary}){outcome}"))
        }
        _ => None,
    }
}

/// The text handed to the new provider, or `None` when nothing was said yet. `from` names the provider that had the
/// conversation until now.
pub fn handoff(rows: &[Row], from: &str) -> Option<String> {
    let mut kept: Vec<String> = Vec::new();
    let mut size = 0;
    for text in rows.iter().rev().filter_map(entry) {
        if size + text.len() > HANDOFF_LIMIT && !kept.is_empty() {
            break;
        }
        size += text.len();
        kept.push(shortened(&text, HANDOFF_LIMIT));
    }
    if kept.is_empty() {
        return None;
    }
    kept.reverse();
    Some(format!(
        "This conversation started with {from} in CuciCode and now continues with you. Here is what was said and done so far, oldest first; continue from it and do not repeat finished work.\n\n<previous-conversation>\n{}\n</previous-conversation>",
        kept.join("\n\n")
    ))
}

/// The line shown in the chat when it switches provider.
pub fn switch_notice(to: &str) -> String {
    format!("Switched to {to}. The conversation so far goes along with your next message.")
}
