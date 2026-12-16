//! The Write Stories document: one Markdown text holding many stories, each a `## <id> <title>` section with a header
//! block of relations and a body. New stories carry a temporary id (`S1`, `S2`…) until they are published; existing
//! tickets keep their tracker id. Nothing here touches the network or the disk.
//!
//! ```text
//! ## S1 [FE] Shared dialog component
//! labels: FrontendRework, Release 27/2
//! blocks: S2, NEX-12
//! parent: NEX-5
//!
//! ### Why
//! …
//! ```

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::{finish, open_part, RelationKind, TicketEdge, TicketGraph, TicketNode, TicketStage};

const HEADING: &str = "## ";
const NEW_PREFIX: char = 'S';
const LABELS_KEY: &str = "labels";
const BLOCKS_KEY: &str = "blocks";
const BLOCKED_BY_KEY: &str = "blocked by";
const PARENT_KEY: &str = "parent";
const RELATED_KEY: &str = "related";
const DRAFT_STATE: &str = "Draft";
const EDITED_STATE: &str = "Edited";

/// One story of the document.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DraftStory {
    pub id: String,
    pub new: bool,
    pub title: String,
    pub labels: Vec<String>,
    pub blocks: Vec<String>,
    pub blocked_by: Vec<String>,
    pub parent: Option<String>,
    pub related: Vec<String>,
    pub body: String,
    pub line: u32,
}

/// Something wrong with the document, on a 1-based line; a blocking problem stops publishing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DraftProblem {
    pub line: u32,
    pub message: String,
    pub blocking: bool,
}

/// The document read into stories, the links they declare, and what is wrong with it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub stories: Vec<DraftStory>,
    pub edges: Vec<TicketEdge>,
    pub problems: Vec<DraftProblem>,
}

/// Whether `id` is a temporary id of a new story, such as `S1`.
pub fn is_new_id(id: &str) -> bool {
    id.strip_prefix(NEW_PREFIX).is_some_and(|number| !number.is_empty() && number.chars().all(|character| character.is_ascii_digit()))
}

/// Whether `id` looks like a tracker ticket id: `NEX-12` (Kaneo) or `#12` (GitHub).
pub fn is_ticket_id(id: &str) -> bool {
    if let Some(number) = id.strip_prefix('#') {
        return !number.is_empty() && number.chars().all(|character| character.is_ascii_digit());
    }
    let Some((key, number)) = id.split_once('-') else {
        return false;
    };
    key.chars().next().is_some_and(|first| first.is_ascii_uppercase())
        && key.chars().all(|character| character.is_ascii_uppercase() || character.is_ascii_digit())
        && !number.is_empty()
        && number.chars().all(|character| character.is_ascii_digit())
}

fn list(value: &str) -> Vec<String> {
    value.split(',').map(str::trim).filter(|item| !item.is_empty()).map(str::to_owned).collect()
}

fn line_number(index: usize) -> u32 {
    u32::try_from(index + 1).unwrap_or(u32::MAX)
}

fn header_value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let (name, value) = line.split_once(':')?;
    name.trim().eq_ignore_ascii_case(key).then(|| value.trim())
}

fn read_story(heading: &str, index: usize, lines: &[&str], problems: &mut Vec<DraftProblem>) -> DraftStory {
    let line = line_number(index);
    let (id, title) = heading.trim().split_once(char::is_whitespace).map_or((heading.trim(), ""), |(id, title)| (id, title.trim()));
    let mut story = DraftStory { id: id.to_owned(), new: is_new_id(id), title: title.to_owned(), line, ..DraftStory::default() };
    if !story.new && !is_ticket_id(id) {
        problems.push(DraftProblem { line, message: format!("Start the heading with an id: S1, S2… for a new story, or an existing ticket's id; \"{id}\" is neither."), blocking: true });
    }
    if story.title.is_empty() {
        problems.push(DraftProblem { line, message: format!("{id} has no title after its id."), blocking: true });
    }
    let mut rest = lines.iter().enumerate().skip_while(|(_, text)| text.trim().is_empty()).peekable();
    while let Some((_, text)) = rest.peek() {
        let text = text.trim();
        if let Some(value) = header_value(text, LABELS_KEY) {
            story.labels = list(value);
        } else if let Some(value) = header_value(text, BLOCKED_BY_KEY) {
            story.blocked_by = list(value);
        } else if let Some(value) = header_value(text, BLOCKS_KEY) {
            story.blocks = list(value);
        } else if let Some(value) = header_value(text, PARENT_KEY) {
            story.parent = list(value).into_iter().next();
        } else if let Some(value) = header_value(text, RELATED_KEY) {
            story.related = list(value);
        } else {
            break;
        }
        rest.next();
    }
    story.body = rest.map(|(_, text)| *text).collect::<Vec<_>>().join("\n").trim().to_owned();
    if story.new && story.body.is_empty() {
        problems.push(DraftProblem { line, message: format!("{} has no description yet.", story.id), blocking: false });
    }
    story
}

/// The edges the stories declare, deduplicated, each read from its source to its target.
pub fn declared_edges(stories: &[DraftStory]) -> Vec<TicketEdge> {
    let mut seen = HashSet::new();
    let mut edges = Vec::new();
    let mut add = |from: &str, to: &str, kind: RelationKind| {
        let key = if kind == RelationKind::Related && to < from { (to.to_owned(), from.to_owned(), kind) } else { (from.to_owned(), to.to_owned(), kind) };
        if seen.insert(key.clone()) {
            edges.push(TicketEdge { from: key.0, to: key.1, kind });
        }
    };
    for story in stories {
        for target in &story.blocks {
            add(&story.id, target, RelationKind::Blocks);
        }
        for blocker in &story.blocked_by {
            add(blocker, &story.id, RelationKind::Blocks);
        }
        if let Some(parent) = &story.parent {
            add(parent, &story.id, RelationKind::Subtask);
        }
        for other in &story.related {
            add(&story.id, other, RelationKind::Related);
        }
    }
    edges
}

fn check_references(stories: &[DraftStory], known: &HashSet<String>, problems: &mut Vec<DraftProblem>) {
    let defined: HashSet<&str> = stories.iter().map(|story| story.id.as_str()).collect();
    for story in stories {
        let references = story.blocks.iter().chain(&story.blocked_by).chain(story.parent.iter()).chain(&story.related);
        for reference in references {
            let line = story.line;
            if *reference == story.id {
                problems.push(DraftProblem { line, message: format!("{} links to itself.", story.id), blocking: true });
            } else if is_new_id(reference) {
                if !defined.contains(reference.as_str()) {
                    problems.push(DraftProblem { line, message: format!("{} links to {reference}, which no story in the document has.", story.id), blocking: true });
                }
            } else if !is_ticket_id(reference) {
                problems.push(DraftProblem { line, message: format!("{} links to \"{reference}\", which is not a story or ticket id.", story.id), blocking: true });
            } else if !known.is_empty() && !known.contains(reference) && !defined.contains(reference.as_str()) {
                problems.push(DraftProblem { line, message: format!("{} links to {reference}, which the tracker does not show (it may be closed or in another project).", story.id), blocking: false });
            }
        }
    }
}

fn check_cycles(stories: &[DraftStory], edges: &[TicketEdge], problems: &mut Vec<DraftProblem>) {
    let mut next: HashMap<&str, Vec<&str>> = HashMap::new();
    for edge in edges.iter().filter(|edge| edge.kind != RelationKind::Related) {
        next.entry(edge.from.as_str()).or_default().push(edge.to.as_str());
    }
    let mut reported = HashSet::new();
    for story in stories {
        let mut stack = vec![(story.id.as_str(), 0_usize)];
        let mut seen = HashSet::new();
        while let Some((at, depth)) = stack.pop() {
            for &target in next.get(at).map(Vec::as_slice).unwrap_or_default() {
                if target == story.id {
                    if reported.insert(story.id.clone()) {
                        problems.push(DraftProblem { line: story.line, message: format!("{} ends up blocking or containing itself through its links.", story.id), blocking: true });
                    }
                } else if seen.insert(target) && depth < edges.len() {
                    stack.push((target, depth + 1));
                }
            }
        }
    }
}

/// Reads the document. `known` holds the tracker's ticket ids, to flag links to tickets it does not show; leave it
/// empty to skip that check.
pub fn parse(text: &str, known: &HashSet<String>) -> Draft {
    let lines: Vec<&str> = text.lines().collect();
    let starts: Vec<usize> = lines.iter().enumerate().filter(|(_, line)| line.starts_with(HEADING)).map(|(index, _)| index).collect();
    let mut problems = Vec::new();
    let mut stories = Vec::new();
    for (position, &start) in starts.iter().enumerate() {
        let end = starts.get(position + 1).copied().unwrap_or(lines.len());
        let heading = lines[start].trim_start_matches(HEADING);
        stories.push(read_story(heading, start, &lines[start + 1..end], &mut problems));
    }
    let mut counts: BTreeMap<&str, u32> = BTreeMap::new();
    for story in &stories {
        *counts.entry(story.id.as_str()).or_default() += 1;
    }
    for story in &stories {
        if counts.get(story.id.as_str()).copied().unwrap_or_default() > 1 {
            problems.push(DraftProblem { line: story.line, message: format!("{} is used by more than one story.", story.id), blocking: true });
        }
    }
    check_references(&stories, known, &mut problems);
    let edges = declared_edges(&stories);
    check_cycles(&stories, &edges, &mut problems);
    problems.sort_by_key(|problem| problem.line);
    Draft { stories, edges, problems }
}

/// The new stories in the order to create them: a story after the new stories that block or contain it, otherwise in
/// document order.
pub fn creation_order(draft: &Draft) -> Vec<String> {
    let new: Vec<&str> = draft.stories.iter().filter(|story| story.new).map(|story| story.id.as_str()).collect();
    let mut placed: Vec<String> = Vec::new();
    let mut waiting: Vec<&str> = new.clone();
    while !waiting.is_empty() {
        let ready = waiting
            .iter()
            .position(|id| draft.edges.iter().filter(|edge| edge.kind != RelationKind::Related && edge.to == *id && new.contains(&edge.from.as_str())).all(|edge| placed.contains(&edge.from)));
        let index = ready.unwrap_or(0);
        placed.push(waiting.remove(index).to_owned());
    }
    placed
}

/// The document with every temporary id replaced by the id the tracker gave it, as whole words only.
pub fn replace_ids(text: &str, created: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        out.push_str(created.get(word.as_str()).map_or(word.as_str(), String::as_str));
        word.clear();
    };
    for character in text.chars() {
        if character.is_ascii_alphanumeric() {
            word.push(character);
        } else {
            flush(&mut word, &mut out);
            out.push(character);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// The tracker's graph with the document's stories on it: new stories as draft nodes, edited tickets with their new
/// title, and the declared links added, laid out again.
pub fn preview(base: &TicketGraph, draft: &Draft) -> TicketGraph {
    let mut graph = base.clone();
    for story in &draft.stories {
        match graph.nodes.iter_mut().find(|node| node.id == story.id) {
            Some(node) => {
                node.title.clone_from(&story.title);
                node.draft = true;
                node.state = EDITED_STATE.to_owned();
            }
            None => graph.nodes.push(TicketNode {
                id: story.id.clone(),
                title: story.title.clone(),
                state: DRAFT_STATE.to_owned(),
                stage: TicketStage::Open,
                url: None,
                labels: story.labels.clone(),
                ready: false,
                draft: true,
                assignees: Vec::new(),
                assignee_names: Vec::new(),
                layer: 0,
                row: 0,
            }),
        }
    }
    let present: HashSet<String> = graph.nodes.iter().map(|node| node.id.clone()).collect();
    graph.edges.extend(draft.edges.iter().filter(|edge| present.contains(&edge.from) && present.contains(&edge.to)).cloned());
    finish(open_part(graph))
}

/// The text of a story section, as the document holds it.
pub fn render_story(story: &DraftStory) -> String {
    let mut text = format!("{HEADING}{} {}\n", story.id, story.title);
    let mut header = |key: &str, values: &[String]| {
        if !values.is_empty() {
            text.push_str(&format!("{key}: {}\n", values.join(", ")));
        }
    };
    header(LABELS_KEY, &story.labels);
    header(BLOCKS_KEY, &story.blocks);
    header(BLOCKED_BY_KEY, &story.blocked_by);
    header(PARENT_KEY, story.parent.as_slice());
    header(RELATED_KEY, &story.related);
    if !story.body.is_empty() {
        text.push('\n');
        text.push_str(story.body.trim());
        text.push('\n');
    }
    text
}

#[cfg(test)]
#[path = "../../tests/unit/tracker/draft.rs"]
mod tests;
