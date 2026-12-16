//! Reads a GitHub repository's open issues, their sub-issues, parents and blocked-by links through the `gh` CLI and its
//! login, so no key is needed.

use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{json, Value};

use super::{invalid, BoardState, RelationKind, TicketEdge, TicketGraph, TicketNode, TicketStage, TrackerProject};
use crate::error::{AppError, AppResult};

const TRACKER_NAME: &str = "GitHub";
const GITHUB_HOST: &str = "github.com";
const CLOSED_STATE: &str = "CLOSED";
const STARTED_LABELS: [&str; 4] = ["in progress", "in review", "started", "doing"];
const OPEN_STATE_NAME: &str = "Open";
const STARTED_STATE_NAME: &str = "In progress";
const CLOSED_STATE_NAME: &str = "Closed";
const MAX_PAGES: usize = 10;
const ISSUES_QUERY: &str = "query($owner: String!, $name: String!, $cursor: String) { repository(owner: $owner, name: $name) { nameWithOwner issues(first: 50, after: $cursor, states: [OPEN], orderBy: { field: UPDATED_AT, direction: DESC }) { pageInfo { hasNextPage endCursor } nodes { ...Ticket parent { ...Ticket } subIssues(first: 50) { nodes { ...Ticket } } blockedBy(first: 25) { nodes { ...Ticket } } } } } } fragment Ticket on Issue { number title url state labels(first: 10) { nodes { name } } assignees(first: 10) { nodes { login } } }";

/// Runs `gh` with `args` in `repo` and returns what it printed.
pub fn gh(repo: &Path, args: &[&str]) -> AppResult<String> {
    let mut command = Command::new("gh");
    command.env_clear().envs(crate::system_env::current()).args(args).current_dir(repo).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command.output().map_err(|error| AppError::Invalid(format!("cannot run gh (install the GitHub CLI and sign in with gh auth login): {error}")))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(AppError::Invalid(format!("gh failed: {}", String::from_utf8_lossy(&output.stderr).trim())))
    }
}

/// Whether the folder is a git repository whose `origin` is on GitHub.
pub fn is_github_repo(repo: &Path) -> bool {
    let mut command = Command::new("git");
    command.args(["remote", "get-url", "origin"]).current_dir(repo).stdin(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.output().is_ok_and(|output| output.status.success() && String::from_utf8_lossy(&output.stdout).contains(GITHUB_HOST))
}

fn text(value: &Value, key: &str) -> String {
    value.get(key).and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn nodes_of(value: &Value, key: &str) -> Vec<Value> {
    value.get(key).and_then(|connection| connection.get("nodes")).and_then(Value::as_array).cloned().unwrap_or_default()
}

/// An issue as a node: closed issues are done, open ones with a started or review label are started.
pub fn node(issue: &Value) -> TicketNode {
    let labels: Vec<String> = nodes_of(issue, "labels").iter().map(|label| text(label, "name")).filter(|name| !name.is_empty()).collect();
    let stage = if text(issue, "state") == CLOSED_STATE {
        TicketStage::Done
    } else if labels.iter().any(|label| STARTED_LABELS.contains(&label.to_lowercase().as_str())) {
        TicketStage::Started
    } else {
        TicketStage::Open
    };
    let state = match stage {
        TicketStage::Done => CLOSED_STATE_NAME,
        TicketStage::Started => STARTED_STATE_NAME,
        TicketStage::Open => OPEN_STATE_NAME,
    };
    TicketNode {
        id: format!("#{}", issue.get("number").and_then(Value::as_i64).unwrap_or_default()),
        title: text(issue, "title"),
        state: state.to_owned(),
        stage,
        url: Some(text(issue, "url")).filter(|url| !url.is_empty()),
        labels,
        ready: false,
        draft: false,
        assignees: nodes_of(issue, "assignees").iter().map(|user| text(user, "login")).filter(|login| !login.is_empty()).collect(),
        assignee_names: Vec::new(),
        layer: 0,
        row: 0,
    }
}

/// The nodes and edges of one page of issues: each issue, the issues it links to, and the links.
pub fn parse_issues(issues: &[Value]) -> (Vec<TicketNode>, Vec<TicketEdge>) {
    fn add(issue: &Value, nodes: &mut Vec<TicketNode>) -> String {
        let found = node(issue);
        let id = found.id.clone();
        if !nodes.iter().any(|known| known.id == id) {
            nodes.push(found);
        }
        id
    }
    let mut nodes: Vec<TicketNode> = Vec::new();
    let mut edges = Vec::new();
    for issue in issues {
        let id = add(issue, &mut nodes);
        if let Some(parent) = issue.get("parent").filter(|parent| !parent.is_null()) {
            let parent = add(parent, &mut nodes);
            edges.push(TicketEdge { from: parent, to: id.clone(), kind: RelationKind::Subtask });
        }
        for child in nodes_of(issue, "subIssues") {
            let child = add(&child, &mut nodes);
            edges.push(TicketEdge { from: id.clone(), to: child, kind: RelationKind::Subtask });
        }
        for blocker in nodes_of(issue, "blockedBy") {
            let blocker = add(&blocker, &mut nodes);
            edges.push(TicketEdge { from: blocker, to: id.clone(), kind: RelationKind::Blocks });
        }
    }
    (nodes, edges)
}

/// Reads the open issues of the repository in `repo` and every issue linked to them.
pub fn read(repo: &Path) -> AppResult<TicketGraph> {
    let name_with_owner = gh(repo, &["repo", "view", "--json", "nameWithOwner", "--jq", ".nameWithOwner"])?.trim().to_owned();
    let Some((owner, name)) = name_with_owner.split_once('/') else {
        return invalid(format!("gh did not name the repository in {}", repo.display()));
    };
    let mut issues = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let mut args =
            vec!["api".to_owned(), "graphql".to_owned(), "-f".to_owned(), format!("query={ISSUES_QUERY}"), "-f".to_owned(), format!("owner={owner}"), "-f".to_owned(), format!("name={name}")];
        if let Some(cursor) = &cursor {
            args.extend(["-f".to_owned(), format!("cursor={cursor}")]);
        }
        let arguments: Vec<&str> = args.iter().map(String::as_str).collect();
        let answer: Value = serde_json::from_str(&gh(repo, &arguments)?).map_err(|source| AppError::Json { path: "gh api graphql".to_owned(), source })?;
        let connection = answer.pointer("/data/repository/issues").cloned().unwrap_or(json!({}));
        issues.extend(connection.get("nodes").and_then(Value::as_array).cloned().unwrap_or_default());
        let page = connection.get("pageInfo").cloned().unwrap_or(Value::Null);
        if page.get("hasNextPage").and_then(Value::as_bool) != Some(true) {
            break;
        }
        cursor = page.get("endCursor").and_then(Value::as_str).map(str::to_owned);
    }
    let (nodes, edges) = parse_issues(&issues);
    Ok(TicketGraph {
        tracker: TRACKER_NAME.to_owned(),
        project: Some(TrackerProject { id: name_with_owner.clone(), name: name_with_owner }),
        projects: Vec::new(),
        nodes,
        edges,
        states: vec![BoardState { name: OPEN_STATE_NAME.to_owned(), finished: false }, BoardState { name: CLOSED_STATE_NAME.to_owned(), finished: true }],
    })
}

#[cfg(test)]
#[path = "../../tests/unit/tracker/github.rs"]
mod tests;
