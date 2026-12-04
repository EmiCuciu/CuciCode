use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::{AppError, AppResult};
use crate::git_ops::{base_branch, branch_name, check_story_id, git};
use crate::secrets;

pub const GITHUB_TOKEN: &str = "CUCICODE_GITHUB_TOKEN";
pub const BITBUCKET_TOKEN: &str = "CUCICODE_BITBUCKET_TOKEN";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum HostKind {
    GitHub,
    Bitbucket,
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Remote {
    pub kind: HostKind,
    pub domain: String,
    pub owner: String,
    pub repo: String,
}

fn invalid(message: impl Into<String>) -> AppError {
    AppError::Invalid(message.into())
}

/// Reads host, owner and repository from an `origin` URL in https, ssh or scp form.
pub fn parse_remote(url: &str) -> Option<Remote> {
    let url = url.trim().trim_end_matches('/');
    let url = url.strip_suffix(".git").unwrap_or(url);
    let (domain, path) = if let Some((_, rest)) = url.split_once("://") {
        let rest = rest.rsplit_once('@').map_or(rest, |(_, host)| host);
        let (authority, path) = rest.split_once('/')?;
        (authority.split(':').next()?, path)
    } else {
        let (authority, path) = url.split_once(':')?;
        (authority.rsplit_once('@').map_or(authority, |(_, host)| host), path)
    };
    let (owner, repo) = path.rsplit_once('/')?;
    if domain.is_empty() || owner.is_empty() || repo.is_empty() || !domain.contains('.') {
        return None;
    }
    let lowered = domain.to_lowercase();
    let kind = if lowered.contains("github") {
        HostKind::GitHub
    } else if lowered.contains("bitbucket") {
        HostKind::Bitbucket
    } else {
        HostKind::Other
    };
    Some(Remote { kind, domain: domain.to_owned(), owner: owner.to_owned(), repo: repo.to_owned() })
}

#[derive(Debug, Clone, PartialEq)]
pub struct PullRequestCall {
    pub url: String,
    pub body: Value,
    pub token_name: &'static str,
    pub accept: &'static str,
}

/// The API request that opens a pull request on the remote's host.
pub fn pull_request_call(remote: &Remote, head: &str, base: &str, title: &str, description: &str) -> AppResult<PullRequestCall> {
    match remote.kind {
        HostKind::GitHub => {
            let api = if remote.domain.eq_ignore_ascii_case("github.com") { "https://api.github.com".to_owned() } else { format!("https://{}/api/v3", remote.domain) };
            Ok(PullRequestCall {
                url: format!("{api}/repos/{}/{}/pulls", remote.owner, remote.repo),
                body: json!({ "title": title, "head": head, "base": base, "body": description }),
                token_name: GITHUB_TOKEN,
                accept: "application/vnd.github+json",
            })
        }
        HostKind::Bitbucket => Ok(PullRequestCall {
            url: format!("https://api.bitbucket.org/2.0/repositories/{}/{}/pullrequests", remote.owner, remote.repo),
            body: json!({ "title": title, "description": description, "source": { "branch": { "name": head } }, "destination": { "branch": { "name": base } } }),
            token_name: BITBUCKET_TOKEN,
            accept: "application/json",
        }),
        HostKind::Other => Err(invalid(format!("pull requests are supported for GitHub and Bitbucket; {} is neither", remote.domain))),
    }
}

/// The page of the created pull request, from either host's response.
pub fn pull_request_link(response: &Value) -> Option<String> {
    response.get("html_url").and_then(Value::as_str).or_else(|| response.pointer("/links/html/href").and_then(Value::as_str)).map(str::to_owned)
}

fn api_error(response: &Value) -> String {
    let message = response.get("message").and_then(Value::as_str).or_else(|| response.pointer("/error/message").and_then(Value::as_str)).unwrap_or("no message");
    let details: Vec<&str> = response.get("errors").and_then(Value::as_array).into_iter().flatten().filter_map(|error| error.get("message").and_then(Value::as_str)).collect();
    if details.is_empty() {
        message.to_owned()
    } else {
        format!("{message}: {}", details.join("; "))
    }
}

fn post(call: &PullRequestCall, token: &str) -> AppResult<Value> {
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
    let mut response = agent
        .post(&call.url)
        .header("Authorization", &format!("Bearer {token}"))
        .header("Accept", call.accept)
        .header("Content-Type", "application/json")
        .header("User-Agent", "cucicode")
        .send(call.body.to_string())
        .map_err(|error| invalid(format!("could not reach the git host: {error}")))?;
    let status = response.status().as_u16();
    let text = response.body_mut().read_to_string().unwrap_or_default();
    let parsed: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if (200..300).contains(&status) {
        return Ok(parsed);
    }
    Err(invalid(format!("the git host refused the pull request (HTTP {status}): {}", api_error(&parsed))))
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OpenedPullRequest {
    pub url: String,
    pub branch: String,
    pub base: String,
}

pub fn origin(project: &Path) -> AppResult<Remote> {
    let url = git(project, &["remote", "get-url", "origin"]).map_err(|_| invalid("the project has no remote named origin"))?;
    parse_remote(&url).ok_or_else(|| invalid(format!("cannot read host, owner and repository from the origin URL {}", url.trim())))
}

/// Pushes the story branch and opens a pull request for it against the base branch.
pub fn open_pull_request(project: &Path, story_id: &str, title: &str, description: &str) -> AppResult<OpenedPullRequest> {
    check_story_id(story_id)?;
    let remote = origin(project)?;
    let base = base_branch(project)?;
    let branch = branch_name(story_id);
    let call = pull_request_call(&remote, &branch, &base, title, description)?;
    let token = secrets::get(call.token_name)?.ok_or_else(|| invalid(format!("no token is stored for {}; add one in Settings → Workflow → Git", remote.domain)))?;
    git(project, &["push", "-u", "origin", &branch])?;
    let response = post(&call, &token)?;
    let url = pull_request_link(&response).ok_or_else(|| invalid("the git host created the pull request but did not return its address"))?;
    Ok(OpenedPullRequest { url, branch, base })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum NewRepoHost {
    GitHub,
    Bitbucket,
}

/// The API request that creates an empty private repository, and the clone URL to push to.
pub fn create_repo_call(host: NewRepoHost, owner: &str, name: &str) -> (PullRequestCall, String) {
    match host {
        NewRepoHost::GitHub => {
            let (url, body) = if owner.trim().is_empty() {
                ("https://api.github.com/user/repos".to_owned(), json!({ "name": name, "private": true }))
            } else {
                (format!("https://api.github.com/orgs/{owner}/repos"), json!({ "name": name, "private": true }))
            };
            let clone_owner = if owner.trim().is_empty() { "{login}" } else { owner };
            (PullRequestCall { url, body, token_name: GITHUB_TOKEN, accept: "application/vnd.github+json" }, format!("https://github.com/{clone_owner}/{name}.git"))
        }
        NewRepoHost::Bitbucket => (
            PullRequestCall {
                url: format!("https://api.bitbucket.org/2.0/repositories/{owner}/{}", name.to_lowercase()),
                body: json!({ "scm": "git", "is_private": true }),
                token_name: BITBUCKET_TOKEN,
                accept: "application/json",
            },
            format!("https://bitbucket.org/{owner}/{}.git", name.to_lowercase()),
        ),
    }
}

/// The https clone URL from either host's "repository created" response.
pub fn clone_url(response: &Value) -> Option<String> {
    response.get("clone_url").and_then(Value::as_str).map(str::to_owned).or_else(|| {
        response
            .pointer("/links/clone")
            .and_then(Value::as_array)?
            .iter()
            .find(|link| link.get("name").and_then(Value::as_str) == Some("https"))
            .and_then(|link| link.get("href"))
            .and_then(Value::as_str)
            .map(|href| match href.split_once('@') {
                Some((_, rest)) => format!("https://{rest}"),
                None => href.to_owned(),
            })
    })
}

/// Creates a private repository on the host, adds it as `origin` and pushes the current branch.
pub fn create_remote(project: &Path, host: NewRepoHost, owner: &str, name: &str) -> AppResult<String> {
    if owner.chars().any(|c| !(c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')) || (host == NewRepoHost::Bitbucket && owner.trim().is_empty()) {
        return Err(invalid("enter the GitHub organisation (or leave it empty for your own account), or the Bitbucket workspace"));
    }
    let (call, fallback) = create_repo_call(host, owner.trim(), name);
    let token = secrets::get(call.token_name)?.ok_or_else(|| invalid("no access token is stored for this host; add one in Settings → Workflow → Git"))?;
    let response = post(&call, &token)?;
    let url = clone_url(&response).unwrap_or(fallback);
    git(project, &["remote", "add", "origin", &url])?;
    let branch = base_branch(project)?;
    git(project, &["push", "-u", "origin", &branch])?;
    Ok(url)
}

#[cfg(test)]
#[path = "../tests/unit/git_host.rs"]
mod tests;
