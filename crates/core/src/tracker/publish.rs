//! Publishes a Write Stories document to the project's tracker: new stories become tickets in dependency order,
//! existing tickets get their new title, description and labels, and the declared links are created. Loading goes the
//! other way: existing tickets become story sections to edit.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::draft::{self, DraftStory};
use super::kaneo::{self, Board, Write};
use super::{github, KaneoSource, RelationKind, TicketEdge, TicketGraph, TrackerSource};
use crate::error::{AppError, AppResult};

const KANEO_PRIORITY: &str = "no-priority";
const KANEO_LABEL_COLOR: &str = "#6b7280";
const LABEL_LIST_LIMIT: &str = "500";
const RELATED_ON_GITHUB: &str = "GitHub has no related link between issues; mention the related issue in the description instead.";
const ADD_BLOCKED_BY: &str = "mutation($issue: ID!, $blocker: ID!) { addBlockedBy(input: { issueId: $issue, blockingIssueId: $blocker }) { clientMutationId } }";
const ADD_SUB_ISSUE: &str = "mutation($issue: ID!, $child: ID!) { addSubIssue(input: { issueId: $issue, subIssueId: $child }) { clientMutationId } }";

/// A new story and the ticket it became.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CreatedTicket {
    pub draft_id: String,
    pub ticket_id: String,
}

/// What publishing did. `document` is the text to keep editing, with the new stories' real ids; when `error` is set,
/// publishing stopped there and what is listed was done before it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PublishOutcome {
    pub document: String,
    pub created: Vec<CreatedTicket>,
    pub updated: Vec<String>,
    pub linked: u32,
    pub notes: Vec<String>,
    pub error: Option<String>,
}

/// A tracker the stories are written to.
pub trait StoryWriter {
    /// The links the tracker already has, by ticket id.
    fn existing_edges(&self) -> HashSet<TicketEdge>;
    /// Creates a ticket for a new story and returns its ticket id.
    fn create(&mut self, story: &DraftStory) -> AppResult<String>;
    /// Updates an existing ticket's title, labels and, when the story has one, description.
    fn update(&mut self, story: &DraftStory) -> AppResult<()>;
    /// Creates a link; `Ok(false)` when the tracker has no such kind of link.
    fn link(&mut self, edge: &TicketEdge) -> AppResult<bool>;
}

/// Publishes `text` through `writer`. A document with blocking problems is refused before anything is written.
pub fn publish_with(writer: &mut dyn StoryWriter, text: &str) -> AppResult<PublishOutcome> {
    let parsed = draft::parse(text, &HashSet::new());
    if let Some(problem) = parsed.problems.iter().find(|problem| problem.blocking) {
        return Err(AppError::Invalid(format!("Fix the document first: line {}: {}", problem.line, problem.message)));
    }
    let mut outcome = PublishOutcome::default();
    let mut created: HashMap<String, String> = HashMap::new();
    let result = write_all(writer, &parsed, &mut created, &mut outcome);
    outcome.error = result.err().map(|error| error.to_string());
    outcome.document = draft::replace_ids(text, &created);
    let mut order: Vec<CreatedTicket> = created.into_iter().map(|(draft_id, ticket_id)| CreatedTicket { draft_id, ticket_id }).collect();
    order.sort_by_key(|ticket| parsed.stories.iter().position(|story| story.id == ticket.draft_id));
    outcome.created = order;
    Ok(outcome)
}

fn write_all(writer: &mut dyn StoryWriter, parsed: &draft::Draft, created: &mut HashMap<String, String>, outcome: &mut PublishOutcome) -> AppResult<()> {
    for id in draft::creation_order(parsed) {
        if let Some(story) = parsed.stories.iter().find(|story| story.id == id) {
            let ticket = writer.create(story)?;
            created.insert(id, ticket);
        }
    }
    for story in parsed.stories.iter().filter(|story| !story.new) {
        writer.update(story)?;
        outcome.updated.push(story.id.clone());
    }
    let existing = writer.existing_edges();
    let real = |id: &str| created.get(id).cloned().unwrap_or_else(|| id.to_owned());
    for edge in &parsed.edges {
        let edge = TicketEdge { from: real(&edge.from), to: real(&edge.to), kind: edge.kind };
        let reversed = TicketEdge { from: edge.to.clone(), to: edge.from.clone(), kind: edge.kind };
        if existing.contains(&edge) || (edge.kind == RelationKind::Related && existing.contains(&reversed)) {
            continue;
        }
        if writer.link(&edge)? {
            outcome.linked += 1;
        } else if !outcome.notes.iter().any(|note| note == RELATED_ON_GITHUB) {
            outcome.notes.push(RELATED_ON_GITHUB.to_owned());
        }
    }
    Ok(())
}

struct KaneoWriter<'a> {
    source: &'a KaneoSource,
    board: Board,
    task_ids: HashMap<String, String>,
}

impl KaneoWriter<'_> {
    fn task_id(&mut self, ticket: &str) -> AppResult<String> {
        if let Some(id) = self.task_ids.get(ticket) {
            return Ok(id.clone());
        }
        let found = kaneo::get(self.source, &format!("/api/task/by-ticket-id/{}?workspaceId={}", kaneo::encode(ticket), kaneo::encode(&self.source.workspace)))?;
        let id = kaneo::field(&found, "id");
        if id.is_empty() {
            return Err(AppError::Invalid(format!("Kaneo has no ticket {ticket}.")));
        }
        self.task_ids.insert(ticket.to_owned(), id.clone());
        Ok(id)
    }

    fn label(&self, task_id: &str, labels: &[String], present: &[String]) -> AppResult<()> {
        for name in labels.iter().filter(|name| !present.iter().any(|known| known.eq_ignore_ascii_case(name))) {
            kaneo::send(self.source, Write::Create, "/api/label/", &json!({ "name": name, "color": KANEO_LABEL_COLOR, "workspaceId": self.source.workspace, "taskId": task_id }))?;
        }
        Ok(())
    }
}

impl StoryWriter for KaneoWriter<'_> {
    fn existing_edges(&self) -> HashSet<TicketEdge> {
        kaneo::graph_of(&self.board).edges.into_iter().collect()
    }

    fn create(&mut self, story: &DraftStory) -> AppResult<String> {
        let status = self.board.first_open_status().ok_or_else(|| AppError::Invalid("The Kaneo board has no open column for new tasks.".to_owned()))?;
        let body = json!({ "title": story.title, "description": story.body, "priority": KANEO_PRIORITY, "status": status });
        let task = kaneo::send(self.source, Write::Create, &format!("/api/task/{}", kaneo::encode(&self.board.project.id)), &body)?;
        let ticket = kaneo::ticket_id(&self.board.project_slug, &task);
        let id = kaneo::field(&task, "id");
        self.task_ids.insert(ticket.clone(), id.clone());
        self.label(&id, &story.labels, &[])?;
        Ok(ticket)
    }

    fn update(&mut self, story: &DraftStory) -> AppResult<()> {
        let id = self.task_id(&story.id)?;
        let mut body = json!({ "title": story.title });
        if !story.body.is_empty() {
            body["description"] = Value::String(story.body.clone());
        }
        kaneo::send(self.source, Write::Update, &format!("/api/task/{}", kaneo::encode(&id)), &body)?;
        let present: Vec<String> = self.board.task(&story.id).map(|task| kaneo::node(task, &self.board.project_slug, &self.board.columns, None).labels).unwrap_or_default();
        self.label(&id, &story.labels, &present)
    }

    fn link(&mut self, edge: &TicketEdge) -> AppResult<bool> {
        let kind = match edge.kind {
            RelationKind::Blocks => "blocks",
            RelationKind::Subtask => "subtask",
            RelationKind::Related => "related",
        };
        let (source_task, target_task) = (self.task_id(&edge.from)?, self.task_id(&edge.to)?);
        kaneo::send(self.source, Write::Create, "/api/task-relation", &json!({ "sourceTaskId": source_task, "targetTaskId": target_task, "relationType": kind }))?;
        Ok(true)
    }
}

struct GitHubWriter<'a> {
    repo: &'a Path,
    graph: TicketGraph,
    node_ids: HashMap<String, String>,
    labels: Option<HashSet<String>>,
}

fn issue_number(ticket: &str) -> AppResult<&str> {
    ticket.strip_prefix('#').filter(|number| !number.is_empty()).ok_or_else(|| AppError::Invalid(format!("{ticket} is not a GitHub issue number such as #12.")))
}

impl GitHubWriter<'_> {
    fn node_id(&mut self, ticket: &str) -> AppResult<String> {
        if let Some(id) = self.node_ids.get(ticket) {
            return Ok(id.clone());
        }
        let id = github::gh(self.repo, &["issue", "view", issue_number(ticket)?, "--json", "id", "--jq", ".id"])?.trim().to_owned();
        self.node_ids.insert(ticket.to_owned(), id.clone());
        Ok(id)
    }

    fn ensure_labels(&mut self, labels: &[String]) -> AppResult<()> {
        if labels.is_empty() {
            return Ok(());
        }
        if self.labels.is_none() {
            let listed: Value = serde_json::from_str(&github::gh(self.repo, &["label", "list", "--json", "name", "--limit", LABEL_LIST_LIMIT])?)
                .map_err(|source| AppError::Json { path: "gh label list".to_owned(), source })?;
            let names = listed.as_array().map(|labels| labels.iter().filter_map(|label| label.get("name").and_then(Value::as_str).map(str::to_lowercase)).collect()).unwrap_or_default();
            self.labels = Some(names);
        }
        for label in labels {
            let known = self.labels.as_ref().is_some_and(|names| names.contains(&label.to_lowercase()));
            if !known {
                github::gh(self.repo, &["label", "create", label])?;
                if let Some(names) = self.labels.as_mut() {
                    names.insert(label.to_lowercase());
                }
            }
        }
        Ok(())
    }
}

impl StoryWriter for GitHubWriter<'_> {
    fn existing_edges(&self) -> HashSet<TicketEdge> {
        self.graph.edges.iter().cloned().collect()
    }

    fn create(&mut self, story: &DraftStory) -> AppResult<String> {
        self.ensure_labels(&story.labels)?;
        let mut args = vec!["issue".to_owned(), "create".to_owned(), "--title".to_owned(), story.title.clone(), "--body".to_owned(), story.body.clone()];
        for label in &story.labels {
            args.extend(["--label".to_owned(), label.clone()]);
        }
        let arguments: Vec<&str> = args.iter().map(String::as_str).collect();
        let url = github::gh(self.repo, &arguments)?;
        let number = url.trim().rsplit('/').next().unwrap_or_default().to_owned();
        if number.is_empty() || !number.chars().all(|character| character.is_ascii_digit()) {
            return Err(AppError::Invalid(format!("gh did not print the new issue's address: {}", url.trim())));
        }
        Ok(format!("#{number}"))
    }

    fn update(&mut self, story: &DraftStory) -> AppResult<()> {
        self.ensure_labels(&story.labels)?;
        let mut args = vec!["issue".to_owned(), "edit".to_owned(), issue_number(&story.id)?.to_owned(), "--title".to_owned(), story.title.clone()];
        if !story.body.is_empty() {
            args.extend(["--body".to_owned(), story.body.clone()]);
        }
        for label in &story.labels {
            args.extend(["--add-label".to_owned(), label.clone()]);
        }
        let arguments: Vec<&str> = args.iter().map(String::as_str).collect();
        github::gh(self.repo, &arguments).map(|_| ())
    }

    fn link(&mut self, edge: &TicketEdge) -> AppResult<bool> {
        let (query, issue, other, other_name) = match edge.kind {
            RelationKind::Blocks => (ADD_BLOCKED_BY, self.node_id(&edge.to)?, self.node_id(&edge.from)?, "blocker"),
            RelationKind::Subtask => (ADD_SUB_ISSUE, self.node_id(&edge.from)?, self.node_id(&edge.to)?, "child"),
            RelationKind::Related => return Ok(false),
        };
        github::gh(self.repo, &["api", "graphql", "-f", &format!("query={query}"), "-f", &format!("issue={issue}"), "-f", &format!("{other_name}={other}")])?;
        Ok(true)
    }
}

/// Publishes `text` to the project's tracker; `project` picks the Kaneo project, as for the graph.
pub fn publish(source: &TrackerSource, project: Option<&str>, text: &str) -> AppResult<PublishOutcome> {
    match source {
        TrackerSource::Kaneo(kaneo_source) => {
            let board = kaneo::board(kaneo_source, project)?;
            let task_ids = board.tasks.iter().map(|task| (kaneo::ticket_id(&board.project_slug, task), kaneo::field(task, "id"))).collect();
            publish_with(&mut KaneoWriter { source: kaneo_source, board, task_ids }, text)
        }
        TrackerSource::GitHub { repo } => {
            let graph = github::read(repo)?;
            publish_with(&mut GitHubWriter { repo, graph, node_ids: HashMap::new(), labels: None }, text)
        }
    }
}

fn story_of(id: &str, title: String, labels: Vec<String>, body: String, edges: &[TicketEdge]) -> DraftStory {
    let targets = |kind: RelationKind| edges.iter().filter(|edge| edge.kind == kind && edge.from == id).map(|edge| edge.to.clone()).collect::<Vec<_>>();
    let sources = |kind: RelationKind| edges.iter().filter(|edge| edge.kind == kind && edge.to == id).map(|edge| edge.from.clone()).collect::<Vec<_>>();
    let mut related = targets(RelationKind::Related);
    related.extend(sources(RelationKind::Related));
    DraftStory {
        id: id.to_owned(),
        new: false,
        title,
        labels,
        blocks: targets(RelationKind::Blocks),
        blocked_by: sources(RelationKind::Blocks),
        parent: sources(RelationKind::Subtask).into_iter().next(),
        related,
        body,
        line: 0,
    }
}

/// The existing tickets `ids` as story sections to edit, with their description, labels and links.
pub fn load(source: &TrackerSource, project: Option<&str>, ids: &[String]) -> AppResult<String> {
    let mut sections = Vec::new();
    match source {
        TrackerSource::Kaneo(kaneo_source) => {
            let board = kaneo::board(kaneo_source, project)?;
            let edges = kaneo::graph_of(&board).edges;
            for id in ids {
                let task = board.task(id).ok_or_else(|| AppError::Invalid(format!("{id} is not in the Kaneo project {}.", board.project.name)))?;
                let node = kaneo::node(task, &board.project_slug, &board.columns, None);
                let body = kaneo::description(kaneo_source, &kaneo::field(task, "id"))?;
                sections.push(draft::render_story(&story_of(id, node.title, node.labels, body, &edges)));
            }
        }
        TrackerSource::GitHub { repo } => {
            let edges = github::read(repo)?.edges;
            for id in ids {
                let answer: Value = serde_json::from_str(&github::gh(repo, &["issue", "view", issue_number(id)?, "--json", "title,body,labels"])?)
                    .map_err(|source| AppError::Json { path: "gh issue view".to_owned(), source })?;
                let labels = answer
                    .get("labels")
                    .and_then(Value::as_array)
                    .map(|labels| labels.iter().filter_map(|label| label.get("name").and_then(Value::as_str).map(str::to_owned)).collect())
                    .unwrap_or_default();
                let text = |key: &str| answer.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
                sections.push(draft::render_story(&story_of(id, text("title"), labels, text("body"), &edges)));
            }
        }
    }
    Ok(sections.join("\n"))
}

#[cfg(test)]
#[path = "../../tests/unit/tracker/publish.rs"]
mod tests;
