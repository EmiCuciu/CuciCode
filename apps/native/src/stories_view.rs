//! The Stories screen's logic: how stories are grouped by status, how the edit form's text becomes a draft, and why Run is off.

use cucicode_core::stories::{NewStory, Story};

/// The statuses a story moves through, in board order.
pub const STATUSES: [&str; 4] = ["todo", "in_progress", "review", "done"];
/// Shown beside the disabled Run button: CuciCode's own story pipeline has no Rust engine yet.
pub const RUN_UNAVAILABLE: &str = "Running a story needs CuciCode's own story pipeline, which has no definition for the Rust pipeline engine yet. Stories run in the Tauri app for now.";

/// A status as the person reads it.
pub fn status_label(status: &str) -> String {
    status.replace('_', " ")
}

/// The stories of one status, in the order they were listed; archived stories count as done.
pub fn with_status<'a>(stories: &'a [Story], status: &str) -> Vec<&'a Story> {
    stories.iter().filter(|story| (if story.archived { "done" } else { story.status.as_str() }) == status).collect()
}

/// Stories whose status is not one of the board's, so they are not lost from the list.
pub fn with_other_status(stories: &[Story]) -> Vec<&Story> {
    stories.iter().filter(|story| !story.archived && !STATUSES.contains(&story.status.as_str())).collect()
}

/// Stories matching a search over their id, title and feature; an empty query matches all.
pub fn matching<'a>(stories: &'a [Story], query: &str) -> Vec<&'a Story> {
    let needle = query.trim().to_lowercase();
    stories.iter().filter(|story| needle.is_empty() || [&story.id, &story.title, &story.feature].iter().any(|field| field.to_lowercase().contains(&needle))).collect()
}

/// Lines of a multi-line field as a list, without blank lines.
pub fn lines_of(text: &str) -> Vec<String> {
    text.lines().map(str::trim).filter(|line| !line.is_empty()).map(str::to_owned).collect()
}

/// A multi-line field's text for a list.
pub fn text_of(lines: &[String]) -> String {
    lines.join("\n")
}

/// The draft an edit form describes.
pub fn draft_from_form(title: &str, feature: &str, criteria: &str, owned_files: &str, body: &str) -> Result<NewStory, &'static str> {
    if title.trim().is_empty() {
        return Err("A story needs a title.");
    }
    Ok(NewStory { title: title.trim().to_owned(), feature: feature.trim().to_owned(), acceptance_criteria: lines_of(criteria), owned_files: lines_of(owned_files), body: body.to_owned() })
}

/// The form's text for an existing story.
pub fn form_from(story: &Story) -> [String; 5] {
    [story.title.clone(), story.feature.clone(), text_of(&story.acceptance_criteria), text_of(&story.owned_files), story.body.trim().to_owned()]
}

/// Whether a status value can be written by `set_field`: one plain word.
pub fn is_plain_status(value: &str) -> bool {
    !value.is_empty() && value.chars().all(|character| character.is_ascii_alphanumeric() || character == '_' || character == '-')
}
