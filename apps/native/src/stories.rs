//! What the Write Stories screen works out without drawing: the ids to suggest while a relation header is typed, how
//! a suggestion goes into the line, which ticket ids a Load request names, the tickets the picker offers, which stored
//! sessions belong to Write Stories, and the chat that belongs to a project.

use std::collections::HashSet;

use cucicode_core::tracker::draft::{is_new_id, is_ticket_id, Draft};
use cucicode_core::tracker::{TicketGraph, TicketNode};
use cucicode_orchestration::story_tools::STORY_BRIEF;

/// The most ids the suggestion row shows.
pub const SUGGESTION_LIMIT: usize = 8;
const RELATION_KEYS: [&str; 4] = ["blocks", "blocked by", "parent", "related"];
const CHAT_SUFFIX: &str = "::stories";

/// An id the user can put in a relation header, and what it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub id: String,
    pub label: String,
}

/// The chat id of a project's Write Stories chat.
pub fn chat_id(project: &str) -> String {
    format!("{project}{CHAT_SUFFIX}")
}

fn is_id_char(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '-' || character == '#'
}

/// The partly typed id before `column` on `line`, when the line is a relation header and the caret is in its value.
pub fn typed_reference(line: &str, column: usize) -> Option<String> {
    let (key, _) = line.split_once(':')?;
    if !RELATION_KEYS.iter().any(|known| key.trim().eq_ignore_ascii_case(known)) {
        return None;
    }
    let before: String = line.chars().take(column).collect();
    if before.chars().count() <= key.chars().count() {
        return None;
    }
    let typed: String = before.chars().rev().take_while(|character| is_id_char(*character)).collect::<Vec<_>>().into_iter().rev().collect();
    Some(typed)
}

/// The story or ticket ids starting with what was typed, new stories first, leaving out the story being written.
pub fn suggestions(typed: &str, own_id: Option<&str>, draft: &Draft, base: Option<&TicketGraph>) -> Vec<Suggestion> {
    let wanted = typed.to_lowercase();
    let stories = draft.stories.iter().map(|story| Suggestion { id: story.id.clone(), label: story.title.clone() });
    let tickets = base
        .map(|graph| graph.nodes.iter().filter(|node| !node.draft && !is_new_id(&node.id)).map(|node| Suggestion { id: node.id.clone(), label: node.title.clone() }).collect::<Vec<_>>())
        .unwrap_or_default();
    let mut found: Vec<Suggestion> = Vec::new();
    for suggestion in stories.chain(tickets) {
        let fits = suggestion.id.to_lowercase().starts_with(&wanted) && Some(suggestion.id.as_str()) != own_id;
        if fits && !found.iter().any(|known| known.id == suggestion.id) {
            found.push(suggestion);
        }
        if found.len() == SUGGESTION_LIMIT {
            break;
        }
    }
    found
}

/// The line with the partly typed id before `column` replaced by `id`, and the column after it.
pub fn insert_suggestion(line: &str, column: usize, id: &str) -> (String, usize) {
    let characters: Vec<char> = line.chars().collect();
    let column = column.min(characters.len());
    let start = characters[..column].iter().rposition(|character| !is_id_char(*character)).map_or(0, |index| index + 1);
    let before: String = characters[..start].iter().collect();
    let after: String = characters[column..].iter().collect();
    let spaced = if before.ends_with(':') || before.ends_with(',') { format!("{before} ") } else { before };
    let caret = spaced.chars().count() + id.chars().count();
    (format!("{spaced}{id}{after}"), caret)
}

/// The id of the story whose section holds `line` (0-based), if any.
pub fn story_at_line(text: &str, line: usize) -> Option<String> {
    text.lines().take(line + 1).filter_map(|text| text.strip_prefix("## ")).last().and_then(|heading| heading.split_whitespace().next()).map(str::to_owned)
}

/// What the picker searches for: the part of `input` after the last comma, lowercased.
pub fn picker_query(input: &str) -> String {
    input.rsplit(',').next().unwrap_or_default().trim().to_lowercase()
}

/// The tickets the picker offers for `input`: the part after the last comma matches an id or a title, case ignored, and
/// tickets already open in a tab are left out. At most `limit`.
pub fn ticket_matches<'a>(input: &str, tickets: &'a [TicketNode], open: &HashSet<String>, limit: usize) -> Vec<&'a TicketNode> {
    let query = picker_query(input);
    tickets
        .iter()
        .filter(|ticket| !ticket.draft && !open.contains(&ticket.id))
        .filter(|ticket| query.is_empty() || ticket.id.to_lowercase().contains(&query) || ticket.title.to_lowercase().contains(&query))
        .take(limit)
        .collect()
}

/// Whether a stored session is a Write Stories chat: its first message starts with the story brief.
pub fn is_story_session(first_prompt: Option<&str>, title: &str) -> bool {
    let marker = STORY_BRIEF.split_once(". ").map_or(STORY_BRIEF, |(first, _)| first);
    first_prompt.into_iter().chain(Some(title)).any(|text| text.trim_start().starts_with(marker))
}

/// The ticket ids a Load request names, separated by commas or spaces, in order and without repeats.
pub fn requested_ids(input: &str) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for id in input.split(|character: char| character == ',' || character.is_whitespace()).map(str::trim).filter(|id| is_ticket_id(id)) {
        if !ids.iter().any(|known| known == id) {
            ids.push(id.to_owned());
        }
    }
    ids
}

/// The document with `sections` added after what is there, separated by a blank line.
pub fn appended(document: &str, sections: &str) -> String {
    let current = document.trim_end();
    if current.is_empty() {
        sections.to_owned()
    } else {
        format!("{current}\n\n{sections}")
    }
}

const HEADING: &str = "## ";
const SECTION_GAP: &str = "\n\n";
const NEW_STORY_TITLE: &str = "New story";

/// The document cut into one section per story; text before the first heading stays with the first story.
pub fn split_sections(document: &str) -> Vec<String> {
    let mut sections: Vec<String> = Vec::new();
    let mut current = String::new();
    for line in document.lines() {
        if line.starts_with(HEADING) && !current.trim().is_empty() && current.lines().any(|kept| kept.starts_with(HEADING)) {
            sections.push(current.trim_end().to_owned());
            current = String::new();
        }
        current.push_str(line);
        current.push('\n');
    }
    if !current.trim().is_empty() {
        sections.push(current.trim_end().to_owned());
    }
    sections
}

/// The whole document from its sections, a blank line between them.
pub fn join_sections(sections: &[String]) -> String {
    let joined = sections.iter().map(|section| section.trim_end()).collect::<Vec<_>>().join(SECTION_GAP);
    if joined.trim().is_empty() {
        String::new()
    } else {
        format!("{joined}\n")
    }
}

/// The 1-based line of the document on which each section starts, as [`join_sections`] lays them out.
pub fn section_starts(sections: &[String]) -> Vec<u32> {
    let mut starts = Vec::with_capacity(sections.len());
    let mut line: u32 = 1;
    for section in sections {
        starts.push(line);
        let height = u32::try_from(section.trim_end().split('\n').count()).unwrap_or(u32::MAX);
        line = line.saturating_add(height).saturating_add(1);
    }
    starts
}

/// The section holding a 1-based document line, and the line's 1-based number inside that section.
pub fn section_of_line(starts: &[u32], line: u32) -> (usize, u32) {
    let index = starts.iter().rposition(|start| *start <= line).unwrap_or(0);
    let start = starts.get(index).copied().unwrap_or(1);
    (index, line.saturating_sub(start) + 1)
}

/// The next free temporary id, one past the highest `S` id in the document.
pub fn next_story_id(document: &str) -> String {
    let highest = document
        .lines()
        .filter_map(|line| line.strip_prefix(HEADING))
        .filter_map(|heading| heading.split_whitespace().next())
        .filter_map(|id| id.strip_prefix('S'))
        .filter_map(|number| number.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    format!("S{}", highest + 1)
}

/// The heading of a new story with the next free id.
pub fn new_section(document: &str) -> String {
    format!("{HEADING}{} ", next_story_id(document))
}

/// What a story's tab is called: its heading, or a placeholder while the heading is empty.
pub fn section_title(section: &str) -> String {
    section.lines().find_map(|line| line.strip_prefix(HEADING)).map(str::trim).filter(|heading| !heading.is_empty()).unwrap_or(NEW_STORY_TITLE).to_owned()
}
