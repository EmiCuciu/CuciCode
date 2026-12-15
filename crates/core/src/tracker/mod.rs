//! A project's tickets and how they depend on each other, read straight from its tracker (Kaneo or GitHub Issues),
//! laid out as a directed graph both apps draw the same way.

pub mod draft;
pub mod github;
pub mod kaneo;
pub mod layout;
pub mod publish;
pub mod saved_drafts;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};

const TRACKER_VARIABLE: &str = "TRACKER";
const KANEO_TRACKER: &str = "kaneo";
const KANEO_URL_VARIABLE: &str = "KANEO_API_URL";
const KANEO_KEY_VARIABLE: &str = "KANEO_API_KEY";
const KANEO_WORKSPACE_VARIABLE: &str = "KANEO_WORKSPACE";
const KANEO_PROJECT_VARIABLE: &str = "KANEO_PROJECT";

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
    pub layer: u32,
    pub row: u32,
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
}

/// The connection to a Kaneo instance, from the keys and settings CuciCode already holds for the project.
#[derive(Debug, Clone, PartialEq)]
pub struct KaneoSource {
    pub url: String,
    pub key: String,
    pub workspace: String,
    pub project: Option<String>,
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
                return Some(Self::Kaneo(KaneoSource { url, key, workspace, project: value(KANEO_PROJECT_VARIABLE) }));
            }
        }
        repos.iter().find(|repo| github::is_github_repo(repo)).map(|repo| Self::GitHub { repo: repo.clone() })
    }
}

/// Reads the project's tickets and links from its tracker and lays them out; `project` picks one of the tracker's
/// projects when it has several (Kaneo), otherwise the one the settings name, or the first.
pub fn graph(source: &TrackerSource, project: Option<&str>) -> AppResult<TicketGraph> {
    let raw = match source {
        TrackerSource::Kaneo(kaneo) => kaneo::read(kaneo, project)?,
        TrackerSource::GitHub { repo } => github::read(repo)?,
    };
    Ok(finish(raw))
}

/// Keeps the open tickets and the finished ones linked to them, marks which open tickets can start, and lays them out.
pub fn finish(mut graph: TicketGraph) -> TicketGraph {
    let stages: HashMap<String, TicketStage> = graph.nodes.iter().map(|node| (node.id.clone(), node.stage)).collect();
    let mut seen = HashSet::new();
    graph.edges.retain(|edge| stages.contains_key(&edge.from) && stages.contains_key(&edge.to) && edge.from != edge.to && seen.insert(edge.clone()));
    let linked_to_open: HashSet<&str> = graph
        .edges
        .iter()
        .flat_map(|edge| {
            let from_open = stages.get(&edge.from) != Some(&TicketStage::Done);
            let to_open = stages.get(&edge.to) != Some(&TicketStage::Done);
            [(from_open || to_open).then_some(edge.from.as_str()), (from_open || to_open).then_some(edge.to.as_str())]
        })
        .flatten()
        .collect();
    let kept: HashSet<String> = graph.nodes.iter().filter(|node| node.stage != TicketStage::Done || linked_to_open.contains(node.id.as_str())).map(|node| node.id.clone()).collect();
    graph.nodes.retain(|node| kept.contains(&node.id));
    graph.edges.retain(|edge| kept.contains(&edge.from) && kept.contains(&edge.to));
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
