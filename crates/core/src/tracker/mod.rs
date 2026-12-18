//! A project's tickets and how they depend on each other, read straight from its tracker (Kaneo or GitHub Issues),
//! laid out as a directed graph both apps draw the same way. Every ticket is kept, finished ones included; a
//! [`TicketFilter`] picks the states and labels a screen shows and lays out only those.

pub mod draft;
pub mod github;
pub mod kaneo;
pub mod layout;
pub mod publish;
pub mod saved_drafts;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};

const TRACKER_VARIABLE: &str = "TRACKER";
const KANEO_TRACKER: &str = "kaneo";
const KANEO_URL_VARIABLE: &str = "KANEO_API_URL";
const KANEO_KEY_VARIABLE: &str = "KANEO_API_KEY";
const KANEO_WORKSPACE_VARIABLE: &str = "KANEO_WORKSPACE";
const KANEO_PROJECT_VARIABLE: &str = "KANEO_PROJECT";
const KANEO_STORIES_STATUS_VARIABLE: &str = "KANEO_STATUS_STORIES";
const UNASSIGNED: &str = "Unassigned";
const STATUS_SEPARATOR: &str = " · ";

/// Where a ticket is in its life: not started, being worked on, or finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum TicketStage {
    Open,
    Started,
    Done,
}

/// How two tickets are linked; `from` blocks `to`, is the parent of `to`, or is related to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum RelationKind {
    Blocks,
    Subtask,
    Related,
}

/// One ticket of the graph and where the layout puts it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TicketNode {
    pub id: String,
    pub title: String,
    pub state: String,
    pub stage: TicketStage,
    pub url: Option<String>,
    pub labels: Vec<String>,
    pub ready: bool,
    #[serde(default)]
    pub draft: bool,
    /// Who the ticket is assigned to, by the short name the card shows ("Tudor I"); empty when nobody is.
    #[serde(default)]
    pub assignees: Vec<String>,
    /// The same people by the full name (or login) the tracker gives, for searching.
    #[serde(default)]
    pub assignee_names: Vec<String>,
    pub layer: u32,
    pub row: u32,
}

impl TicketNode {
    /// The line under a ticket's id: its state and who it is assigned to, or "Unassigned"; a draft story shows only
    /// its state.
    pub fn status_line(&self) -> String {
        if self.draft && self.url.is_none() {
            return self.state.clone();
        }
        let who = if self.assignees.is_empty() { UNASSIGNED.to_owned() } else { self.assignees.join(", ") };
        format!("{}{STATUS_SEPARATOR}{who}", self.state)
    }
}

/// A link between two tickets of the graph, by their ids.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TicketEdge {
    pub from: String,
    pub to: String,
    pub kind: RelationKind,
}

/// A project of the tracker that the graph can show.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TrackerProject {
    pub id: String,
    pub name: String,
}

/// The tickets of one project and their links, laid out in layers from left to right.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TicketGraph {
    pub tracker: String,
    pub project: Option<TrackerProject>,
    pub projects: Vec<TrackerProject>,
    pub nodes: Vec<TicketNode>,
    pub edges: Vec<TicketEdge>,
    /// The tracker's states in board order, so a state with no ticket loaded can still be picked in the filter.
    #[serde(default)]
    pub states: Vec<BoardState>,
}

/// A state of the tracker's board and whether a ticket in it is finished.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BoardState {
    pub name: String,
    pub finished: bool,
}

/// The connection to a Kaneo instance, from the keys and settings CuciCode already holds for the project.
#[derive(Debug, Clone, PartialEq)]
pub struct KaneoSource {
    pub url: String,
    pub key: String,
    pub workspace: String,
    pub project: Option<String>,
    /// The column new stories go to, by name or slug, as the plugin's Column for new stories setting names it.
    pub stories_status: Option<String>,
}

/// Where a project's tickets live.
#[derive(Debug, Clone, PartialEq)]
pub enum TrackerSource {
    Kaneo(KaneoSource),
    GitHub { repo: PathBuf },
}

impl TrackerSource {
    /// The tracker of a project: Kaneo when the project's settings choose it and its address, key and workspace are
    /// set, otherwise the GitHub repository of its first repo, if it has one.
    pub fn of_project(env: &BTreeMap<String, String>, repos: &[PathBuf]) -> Option<Self> {
        let value = |name: &str| env.get(name).map(|value| value.trim().to_owned()).filter(|value| !value.is_empty());
        if value(TRACKER_VARIABLE).is_some_and(|tracker| tracker.eq_ignore_ascii_case(KANEO_TRACKER)) {
            if let (Some(url), Some(key), Some(workspace)) = (value(KANEO_URL_VARIABLE), value(KANEO_KEY_VARIABLE), value(KANEO_WORKSPACE_VARIABLE)) {
                return Some(Self::Kaneo(KaneoSource { url, key, workspace, project: value(KANEO_PROJECT_VARIABLE), stories_status: value(KANEO_STORIES_STATUS_VARIABLE) }));
            }
        }
        repos.iter().find(|repo| github::is_github_repo(repo)).map(|repo| Self::GitHub { repo: repo.clone() })
    }
}

/// Reads the project's tickets and links from its tracker and lays them out; `project` picks one of the tracker's
/// projects when it has several (Kaneo), otherwise the one the settings name, or the first.
pub fn graph(source: &TrackerSource, project: Option<&str>) -> AppResult<TicketGraph> {
    let mut raw = match source {
        TrackerSource::Kaneo(kaneo) => kaneo::read(kaneo, project)?,
        TrackerSource::GitHub { repo } => github::read(repo)?,
    };
    let everyone: Vec<String> = raw.nodes.iter().flat_map(|node| node.assignees.iter().cloned()).collect();
    let short = short_names(&everyone);
    for node in &mut raw.nodes {
        node.assignee_names.clone_from(&node.assignees);
        for name in &mut node.assignees {
            if let Some(shown) = short.get(name.as_str()) {
                name.clone_from(shown);
            }
        }
    }
    Ok(finish(raw))
}

/// The name to show for each of `names` (full names or logins): the first name when no one else has it, the first
/// name and the last name's initial ("Tudor P") when several share the first name, and the full name when they share
/// the initial too. A login or a one-word name stays as it is.
pub fn short_names(names: &[String]) -> HashMap<String, String> {
    let distinct: BTreeSet<&str> = names.iter().map(|name| name.trim()).filter(|name| !name.is_empty()).collect();
    let first_of = |name: &str| name.split_whitespace().next().unwrap_or_default().to_owned();
    let last_of = |name: &str| if name.split_whitespace().count() > 1 { name.split_whitespace().last().map(str::to_owned) } else { None };
    let initial_of = |name: &str| last_of(name).and_then(|last| last.chars().next()).map(|initial| initial.to_uppercase().to_string());
    distinct
        .iter()
        .map(|&name| {
            let first = first_of(name);
            let namesakes: Vec<&str> = distinct.iter().copied().filter(|other| first_of(other) == first).collect();
            let shown = match initial_of(name) {
                _ if namesakes.len() == 1 => first,
                None => name.to_owned(),
                Some(initial) if namesakes.iter().filter(|other| initial_of(other).as_deref() == Some(initial.as_str())).count() == 1 => format!("{first} {initial}"),
                Some(_) => name.to_owned(),
            };
            (name.to_owned(), shown)
        })
        .collect()
}

/// Which tickets a graph shows: those whose state is one of `states`, and, when `labels` is not empty, that carry at
/// least one of `labels`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TicketFilter {
    pub states: Vec<String>,
    pub labels: Vec<String>,
}

fn state_list(graph: &TicketGraph) -> Vec<(bool, String)> {
    let mut found: Vec<(bool, String)> = graph.states.iter().map(|state| (state.finished, state.name.clone())).collect();
    for node in &graph.nodes {
        if !found.iter().any(|(_, state)| *state == node.state) {
            found.push((node.stage == TicketStage::Done, node.state.clone()));
        }
    }
    found.sort_by_key(|(finished, _)| *finished);
    found
}

/// Every state of the board, in board order, then any other state a ticket has, unfinished ones first, each once.
pub fn states(graph: &TicketGraph) -> Vec<String> {
    state_list(graph).into_iter().map(|(_, state)| state).collect()
}

/// The states shown until the user picks others: every state that is not finished.
pub fn unfinished_states(graph: &TicketGraph) -> Vec<String> {
    state_list(graph).into_iter().filter(|(finished, _)| !finished).map(|(_, state)| state).collect()
}

/// Every label of the graph's tickets, sorted, each once.
pub fn labels(graph: &TicketGraph) -> Vec<String> {
    graph.nodes.iter().flat_map(|node| node.labels.iter().cloned()).collect::<BTreeSet<_>>().into_iter().collect()
}

/// The tickets `filter` keeps and the links between them, laid out again so hidden tickets leave no gaps.
pub fn filtered(graph: &TicketGraph, filter: &TicketFilter) -> TicketGraph {
    let mut shown = graph.clone();
    shown.nodes.retain(|node| filter.states.contains(&node.state) && (filter.labels.is_empty() || node.labels.iter().any(|label| filter.labels.contains(label))));
    let kept: HashSet<&str> = shown.nodes.iter().map(|node| node.id.as_str()).collect();
    let edges: Vec<TicketEdge> = shown.edges.iter().filter(|edge| kept.contains(edge.from.as_str()) && kept.contains(edge.to.as_str())).cloned().collect();
    shown.edges = edges;
    layout::place(&mut shown);
    shown
}

/// The tickets of `graph` that `text` finds, best first: the ticket whose id or number is `text` (ignoring case, so
/// "698" finds NEX-698), then those whose id or number starts with it in natural order (NEX-7 before NEX-70), then those assigned to someone whose full or short
/// name contains it, then those whose title contains it. Blank text finds none.
pub fn search(graph: &TicketGraph, text: &str) -> Vec<String> {
    let wanted = text.trim().to_lowercase();
    if wanted.is_empty() {
        return Vec::new();
    }
    let rank = |node: &TicketNode| {
        let id = node.id.to_lowercase();
        let number = id.trim_start_matches(|character: char| !character.is_ascii_digit());
        if id == wanted || number == wanted {
            Some(0)
        } else if id.starts_with(&wanted) || number.starts_with(&wanted) {
            Some(1)
        } else if node.assignees.iter().chain(&node.assignee_names).any(|name| name.to_lowercase().contains(&wanted)) {
            Some(2)
        } else if node.title.to_lowercase().contains(&wanted) {
            Some(3)
        } else {
            None
        }
    };
    let mut found: Vec<(u8, (String, Option<u64>, String))> = graph.nodes.iter().filter_map(|node| Some((rank(node)?, natural_key(&node.id)))).collect();
    found.sort();
    found.into_iter().map(|(_, (_, _, id))| id).collect()
}

fn natural_key(id: &str) -> (String, Option<u64>, String) {
    let prefix = id.trim_end_matches(|character: char| character.is_ascii_digit());
    (prefix.to_lowercase(), id[prefix.len()..].parse().ok(), id.to_owned())
}

/// The open tickets and the finished ones linked to an open ticket, with the links between them.
pub fn open_part(mut graph: TicketGraph) -> TicketGraph {
    let finished: HashSet<String> = graph.nodes.iter().filter(|node| node.stage == TicketStage::Done).map(|node| node.id.clone()).collect();
    let linked_to_open: HashSet<String> =
        graph.edges.iter().filter(|edge| !finished.contains(&edge.from) || !finished.contains(&edge.to)).flat_map(|edge| [edge.from.clone(), edge.to.clone()]).collect();
    graph.nodes.retain(|node| !finished.contains(&node.id) || linked_to_open.contains(&node.id));
    let kept: HashSet<&str> = graph.nodes.iter().map(|node| node.id.as_str()).collect();
    let edges: Vec<TicketEdge> = graph.edges.iter().filter(|edge| kept.contains(edge.from.as_str()) && kept.contains(edge.to.as_str())).cloned().collect();
    graph.edges = edges;
    graph
}

/// Drops links to unknown tickets and repeated ones, marks which open tickets can start, and lays the graph out.
pub fn finish(mut graph: TicketGraph) -> TicketGraph {
    let stages: HashMap<String, TicketStage> = graph.nodes.iter().map(|node| (node.id.clone(), node.stage)).collect();
    let mut seen = HashSet::new();
    graph.edges.retain(|edge| stages.contains_key(&edge.from) && stages.contains_key(&edge.to) && edge.from != edge.to && seen.insert(edge.clone()));
    let open_blockers: HashSet<&str> = graph.edges.iter().filter(|edge| edge.kind == RelationKind::Blocks && stages.get(&edge.from) != Some(&TicketStage::Done)).map(|edge| edge.to.as_str()).collect();
    let ready: HashSet<String> = graph.nodes.iter().filter(|node| node.stage == TicketStage::Open && !open_blockers.contains(node.id.as_str())).map(|node| node.id.clone()).collect();
    for node in &mut graph.nodes {
        node.ready = ready.contains(&node.id);
    }
    layout::place(&mut graph);
    graph
}

fn invalid<T>(message: impl Into<String>) -> AppResult<T> {
    Err(AppError::Invalid(message.into()))
}

#[cfg(test)]
#[path = "../../tests/unit/tracker/mod.rs"]
mod tests;
