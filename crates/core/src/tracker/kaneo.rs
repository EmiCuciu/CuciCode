//! Reads a Kaneo project's tasks, columns and task relations over its REST API with the personal API key the project's
//! settings hold. A task's status is its column's slug; a column marked final, or named like a finished state such as
//! Implemented or Done, is a done state.

use std::collections::HashMap;
use std::time::Duration;

use serde_json::Value;

use super::{invalid, BoardState, KaneoSource, RelationKind, TicketEdge, TicketGraph, TicketNode, TicketStage, TrackerProject};
use crate::error::{AppError, AppResult};

const API_SUFFIX: &str = "/api";
const TRACKER_NAME: &str = "Kaneo";
const REQUEST_TIMEOUT_SECONDS: u64 = 30;
const PAGE_SIZE: u32 = 100;
const MAX_PAGES: u32 = 10;
const PLANNED_STATUS: &str = "planned";
const PLANNED_STATE: &str = "Planned";
const ASSIGNEE_NAME: &str = "assigneeName";
const ASSIGNEE_EMAIL: &str = "assigneeEmail";
const START_SLUGS: [&str; 3] = ["in-progress", "doing", "wip"];
const START_NAMES: [&str; 2] = ["in progress", "doing"];
const FINISHED_NAMES: [&str; 9] = ["implemented", "done", "closed", "completed", "merged", "released", "deployed", "resolved", "finished"];
const USER_AGENT: &str = "cucicode";
const BACKLOG: &str = "backlog";

/// The address of the instance without a trailing `/api`.
pub fn base(url: &str) -> String {
    let trimmed = url.trim().trim_end_matches('/');
    trimmed.strip_suffix(API_SUFFIX).unwrap_or(trimmed).to_owned()
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(REQUEST_TIMEOUT_SECONDS))).build().into()
}

fn answer(result: Result<ureq::http::Response<ureq::Body>, ureq::Error>, path: &str) -> AppResult<Value> {
    let mut response = result.map_err(|error| AppError::Invalid(format!("Kaneo did not answer {path}: {error}")))?;
    let text = response.body_mut().read_to_string().map_err(|error| AppError::Invalid(format!("cannot read Kaneo's answer to {path}: {error}")))?;
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).map_err(|source| AppError::Json { path: path.to_owned(), source })
}

/// Reads `path` from Kaneo and returns its answer.
pub fn get(source: &KaneoSource, path: &str) -> AppResult<Value> {
    let url = format!("{}{path}", base(&source.url));
    let result = agent().get(&url).header("Authorization", &format!("Bearer {}", source.key.trim())).header("Accept", "application/json").header("User-Agent", USER_AGENT).call();
    answer(result, path)
}

/// How a request changes Kaneo: it creates something, or updates some fields of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Write {
    Create,
    Update,
}

/// Sends `body` as JSON to `path` and returns Kaneo's answer.
pub fn send(source: &KaneoSource, write: Write, path: &str, body: &Value) -> AppResult<Value> {
    let url = format!("{}{path}", base(&source.url));
    let agent = agent();
    let request = match write {
        Write::Update => agent.patch(&url),
        Write::Create => agent.post(&url),
    };
    let result = request
        .header("Authorization", &format!("Bearer {}", source.key.trim()))
        .header("Accept", "application/json")
        .header("Content-Type", "application/json")
        .header("User-Agent", USER_AGENT)
        .send(body.to_string());
    answer(result, path)
}

/// Gives each task the labels the workspace's label list links to it, since the task list can leave them out.
pub fn attach_labels(tasks: &mut [Value], workspace_labels: &Value) {
    let mut by_task: HashMap<String, Vec<Value>> = HashMap::new();
    for label in items(workspace_labels) {
        let task = text(&label, "taskId");
        if !task.is_empty() {
            by_task.entry(task).or_default().push(label);
        }
    }
    for task in tasks {
        if let (Some(labels), Some(fields)) = (by_task.remove(&text(task, "id")), task.as_object_mut()) {
            fields.insert("labels".to_owned(), Value::Array(labels));
        }
    }
}

fn text(value: &Value, key: &str) -> String {
    value.get(key).and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn items(value: &Value) -> Vec<Value> {
    value.as_array().cloned().unwrap_or_default()
}

/// A column of a board, in board order.
#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    pub slug: String,
    pub name: String,
    pub position: i64,
    pub is_final: bool,
}

impl Column {
    /// Whether a task in this column is finished: the board marks it final, or its name says so.
    pub fn finished(&self) -> bool {
        self.is_final || FINISHED_NAMES.contains(&self.name.trim().to_lowercase().as_str())
    }
}

/// The columns of a board answer, sorted by position.
pub fn parse_columns(value: &Value) -> Vec<Column> {
    let mut columns: Vec<Column> = items(value)
        .iter()
        .map(|column| Column {
            slug: text(column, "slug"),
            name: text(column, "name"),
            position: column.get("position").and_then(Value::as_i64).unwrap_or_default(),
            is_final: column.get("isFinal").and_then(Value::as_bool).unwrap_or(false),
        })
        .collect();
    columns.sort_by_key(|column| column.position);
    columns
}

/// Where work starts on a board: a column called In progress or Doing, else the second open column.
pub fn start_index(columns: &[Column]) -> Option<usize> {
    let open: Vec<usize> = columns.iter().enumerate().filter(|(_, column)| !column.finished()).map(|(index, _)| index).collect();
    let named = open.iter().copied().find(|&index| {
        let column = &columns[index];
        START_SLUGS.contains(&column.slug.replace('_', "-").as_str()) || START_NAMES.contains(&column.name.trim().to_lowercase().as_str())
    });
    named.or_else(|| open.get(1).or_else(|| open.first()).copied())
}

/// The ticket id Kaneo shows for a task: the project's key and the task's number, e.g. NEX-12.
pub fn ticket_id(project_slug: &str, task: &Value) -> String {
    let number = task.get("number").map(|number| number.as_i64().map_or_else(|| number.as_str().unwrap_or_default().to_owned(), |number| number.to_string())).unwrap_or_default();
    format!("{}-{number}", project_slug.to_uppercase())
}

/// The tasks of a board answer page: every column's tasks and the planned ones, with the number of pages.
pub fn parse_task_page(value: &Value) -> (Vec<Value>, u32) {
    let board = value.get("data").cloned().unwrap_or(Value::Null);
    let mut tasks: Vec<Value> = board.get("columns").map(items).unwrap_or_default().iter().flat_map(|column| column.get("tasks").map(items).unwrap_or_default()).collect();
    tasks.extend(board.get("plannedTasks").map(items).unwrap_or_default());
    let pages = value.get("pagination").and_then(|pagination| pagination.get("totalPages")).and_then(Value::as_u64).and_then(|pages| u32::try_from(pages).ok()).unwrap_or(1);
    (tasks, pages)
}

/// A task as a node of the graph, with its column's name as its state.
pub fn node(task: &Value, project_slug: &str, columns: &[Column], url_base: Option<&str>) -> TicketNode {
    let status = text(task, "status");
    let start = start_index(columns);
    let column = columns.iter().position(|column| column.slug == status);
    let stage = match column {
        Some(index) if columns[index].finished() => TicketStage::Done,
        Some(index) if start.is_some_and(|start| index >= start) => TicketStage::Started,
        _ => TicketStage::Open,
    };
    let state = column.map(|index| columns[index].name.clone()).unwrap_or_else(|| if status == PLANNED_STATUS { PLANNED_STATE.to_owned() } else { status.clone() });
    let id = ticket_id(project_slug, task);
    TicketNode {
        url: url_base.map(|base| format!("{base}/task/{id}")),
        id,
        title: text(task, "title"),
        state,
        stage,
        labels: task.get("labels").map(items).unwrap_or_default().iter().map(|label| text(label, "name")).filter(|name| !name.is_empty()).collect(),
        ready: false,
        draft: false,
        assignees: [ASSIGNEE_NAME, ASSIGNEE_EMAIL].iter().map(|key| text(task, key)).find(|name| !name.is_empty()).into_iter().collect(),
        assignee_names: Vec::new(),
        layer: 0,
        row: 0,
    }
}

/// The relations of a project answer as edges between ticket ids; a subtask link points from the parent to the child.
pub fn edges(value: &Value, ticket_of_task: &HashMap<String, String>) -> Vec<TicketEdge> {
    items(value)
        .iter()
        .filter_map(|relation| {
            let kind = match text(relation, "relationType").as_str() {
                "blocks" => RelationKind::Blocks,
                "subtask" => RelationKind::Subtask,
                "related" => RelationKind::Related,
                _ => return None,
            };
            let from = ticket_of_task.get(&text(relation, "sourceTaskId"))?.clone();
            let to = ticket_of_task.get(&text(relation, "targetTaskId"))?.clone();
            Some(TicketEdge { from, to, kind })
        })
        .collect()
}

/// The value with only the characters a URL path or query keeps as they are.
pub fn encode(value: &str) -> String {
    value.chars().filter(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.' | '~')).collect()
}

/// One Kaneo project as read for the graph and for publishing stories.
pub struct Board {
    pub project: TrackerProject,
    pub projects: Vec<TrackerProject>,
    pub project_slug: String,
    pub columns: Vec<Column>,
    pub url_base: Option<String>,
    pub tasks: Vec<Value>,
    pub relations: Value,
}

impl Board {
    /// The ticket id of every task, by the task's internal id.
    pub fn ticket_of_task(&self) -> HashMap<String, String> {
        self.tasks.iter().map(|task| (text(task, "id"), ticket_id(&self.project_slug, task))).collect()
    }

    /// The task of a ticket id, such as NEX-12.
    pub fn task(&self, ticket: &str) -> Option<&Value> {
        self.tasks.iter().find(|task| ticket_id(&self.project_slug, task) == ticket)
    }

    /// The column new stories go to, as [`stories_column`] picks it.
    pub fn stories_status(&self, wanted: Option<&str>) -> AppResult<String> {
        stories_column(&self.columns, wanted)
    }
}

/// The slug of the column new stories go to, as the plugin's write-stories skill picks it: the column `wanted` names
/// by name (ignoring case) or slug, else the one called Backlog, else the board's first column.
pub fn stories_column(columns: &[Column], wanted: Option<&str>) -> AppResult<String> {
    let named = |name: &str| columns.iter().find(|column| column.name.trim().eq_ignore_ascii_case(name) || column.slug == name);
    if let Some(wanted) = wanted.map(str::trim).filter(|wanted| !wanted.is_empty()) {
        return named(wanted).map(|column| column.slug.clone()).ok_or_else(|| AppError::Invalid(format!("The Kaneo board has no column {wanted}, which the project's settings name for new stories.")));
    }
    named(BACKLOG).or_else(|| columns.first()).map(|column| column.slug.clone()).ok_or_else(|| AppError::Invalid("The Kaneo board has no column for new stories.".to_owned()))
}

/// The value of `key` in a Kaneo answer, as text.
pub fn field(value: &Value, key: &str) -> String {
    text(value, key)
}

/// Reads the Kaneo project `chosen`, else the one the settings name, else the workspace's first.
pub fn board(source: &KaneoSource, chosen: Option<&str>) -> AppResult<Board> {
    let workspace = encode(&source.workspace);
    let projects = items(&get(source, &format!("/api/project?workspaceId={workspace}"))?);
    let listed: Vec<TrackerProject> = projects.iter().map(|project| TrackerProject { id: text(project, "id"), name: text(project, "name") }).collect();
    let wanted = chosen.map(str::to_owned).or_else(|| source.project.clone());
    let project = match &wanted {
        Some(id) => projects.iter().find(|project| text(project, "id") == *id),
        None => projects.first(),
    };
    let Some(project) = project else {
        return invalid(if wanted.is_some() { "The Kaneo project is gone or not visible to this key." } else { "The Kaneo workspace has no projects this key can see." });
    };
    let project_id = text(project, "id");
    let project_slug = text(project, "slug");
    let columns = parse_columns(&get(source, &format!("/api/column/{}", encode(&project_id)))?);
    let workspace_slug = items(&get(source, "/api/auth/organization/list")?).iter().find(|entry| text(entry, "id") == source.workspace).map(|entry| text(entry, "slug"));
    let url_base = workspace_slug.map(|slug| format!("{}/{slug}", base(&source.url)));
    let mut tasks = Vec::new();
    for page in 1..=MAX_PAGES {
        let (found, pages) = parse_task_page(&get(source, &format!("/api/task/tasks/{}?limit={PAGE_SIZE}&page={page}&sortBy=createdAt&sortOrder=desc", encode(&project_id)))?);
        tasks.extend(found);
        if page >= pages {
            break;
        }
    }
    if let Ok(labels) = get(source, &format!("/api/label/workspace/{workspace}")) {
        attach_labels(&mut tasks, &labels);
    }
    let relations = get(source, &format!("/api/task-relation/project/{}", encode(&project_id)))?;
    Ok(Board { project: TrackerProject { id: project_id, name: text(project, "name") }, projects: listed, project_slug, columns, url_base, tasks, relations })
}

/// Reads the tasks and relations of the Kaneo project `chosen`, else the one the settings name, else the workspace's first.
pub fn read(source: &KaneoSource, chosen: Option<&str>) -> AppResult<TicketGraph> {
    let board = board(source, chosen)?;
    Ok(graph_of(&board))
}

/// The board's columns in order as states, with Planned after them when some tasks are planned.
pub fn board_states(board: &Board) -> Vec<BoardState> {
    let mut states: Vec<BoardState> = board.columns.iter().map(|column| BoardState { name: column.name.clone(), finished: column.finished() }).collect();
    if board.tasks.iter().any(|task| text(task, "status") == PLANNED_STATUS) {
        states.push(BoardState { name: PLANNED_STATE.to_owned(), finished: false });
    }
    states
}

/// The graph of a board, before the open tickets are picked and laid out.
pub fn graph_of(board: &Board) -> TicketGraph {
    TicketGraph {
        tracker: TRACKER_NAME.to_owned(),
        project: Some(board.project.clone()),
        projects: board.projects.clone(),
        nodes: board.tasks.iter().map(|task| node(task, &board.project_slug, &board.columns, board.url_base.as_deref())).collect(),
        edges: edges(&board.relations, &board.ticket_of_task()),
        states: board_states(board),
    }
}

/// The ticket's description, read from the task itself.
pub fn description(source: &KaneoSource, task_id: &str) -> AppResult<String> {
    Ok(text(&get(source, &format!("/api/task/{}", encode(task_id)))?, "description"))
}

#[cfg(test)]
#[path = "../../tests/unit/tracker/kaneo.rs"]
mod tests;
