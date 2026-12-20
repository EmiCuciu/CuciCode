//! How each kind of stage runs: branches, asks, scripts, agent sessions and reviews.

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};

use regex::Regex;
use serde_json::{json, Map, Value};

use cucicode_core::error::{AppError, AppResult};

use crate::definition::{OnBlocking, PipelineDef, ScriptArgs, Stage, StageKind, StageScope};
use crate::diff_excerpt::{diff_excerpt, EXCERPT_CONTEXT_LINES};
use crate::engine::{clip, js_string, pending_items, tail, Outcome, PipelineEngine, AGENT_REPORT_MAX, REPORT_MAX, SCRIPT_UNAVAILABLE_EXIT, TAIL_DEFAULT};
use crate::executors::{AgentOutcome, AgentRequest, ScriptRequest};
use crate::naming::{branch_name, result_in_text, script_result};
use crate::ordered::OrderedMap;
use crate::protocol::{AskFieldView, RunWaiting, StageStatus};
use crate::repos::{base_name, RepoInfo};
use crate::review::{allowed_target, draft, folder_prefix, in_folder, repo_path, result_schema, review_schema, review_targets, unknown_components, Component, ReviewTarget, MAX_EXCERPTS};
use crate::state::{BranchState, RunState};
use crate::template::{fill, fill_args, lookup, truthy, TemplateScope};

const SUMMARY_PLACEHOLDER_PATTERN: &str = r"\{\{\s*summary\s*\}\}";
const JSON_FILE_PATTERN: &str = r"^\{\{\s*json_file:([\w.-]+)\s*\}\}$";
const SCRIPT_TAIL: usize = 1500;
const PROBLEM_TAIL: usize = 600;
const FINDINGS_TAIL: usize = 2000;
const REVIEW_INSTRUCTIONS: &str = "Report findings briefly; set blocking to true only for findings that must be fixed before merging. Tie each finding to its file and line in comments.";
const RESULT_REMINDER: &str = "You finished without returning the structured result. Return it now";
const RESULT_FALLBACK: &str = "from the work above; don't explore again. If you can't call the structured output tool, end your reply with the result as a ```json block.";

static SUMMARY_PLACEHOLDER: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(SUMMARY_PLACEHOLDER_PATTERN).ok());
static JSON_FILE: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(JSON_FILE_PATTERN).ok());

struct ScriptTarget {
    key: String,
    repo: RepoInfo,
    component: Option<Component>,
}

struct AgentCall {
    who: String,
    agent: Option<String>,
    prompt: String,
    cwd: String,
    additional: Vec<String>,
    read_only: bool,
    schema: Option<Value>,
    resume: Option<String>,
}

struct ReviewUnit {
    key: String,
    component: Component,
    dir: String,
    base: String,
    base_env: Option<String>,
    target: Option<ReviewTarget>,
    files: Option<Vec<String>>,
}

fn invalid<T>(message: impl Into<String>) -> AppResult<T> {
    Err(AppError::Invalid(message.into()))
}

fn is_blank(text: &Option<String>) -> bool {
    text.as_ref().is_none_or(|text| text.is_empty())
}

fn component_ids(repos: &[RepoInfo]) -> Vec<String> {
    repos.iter().flat_map(|repo| repo.components.iter().map(|component| component.id.clone())).collect()
}

fn agent_name(stage: &Stage, component: Option<&Component>) -> Option<String> {
    match &stage.kind {
        StageKind::Agent { agent, .. } => Some(agent.clone()),
        StageKind::AgentByKind { by_kind, .. } => component.and_then(|component| by_kind.get(&component.kind).cloned()),
        _ => None,
    }
}

fn as_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::Array(items)) => items.iter().map(js_string).collect::<Vec<_>>().join(","),
        Some(Value::Object(record)) => record.iter().map(|(key, item)| format!("{key}={}", js_string(item))).collect::<Vec<_>>().join(","),
        Some(other) => js_string(other),
        None => String::new(),
    }
}

impl PipelineEngine {
    pub(crate) async fn run_stage(&self, run_id: &str, def: &PipelineDef, stage: &Stage) -> AppResult<Outcome> {
        let run = self.snapshot(run_id)?;
        let repos = self.x().repos(&run.scope).await?;
        let scope = self.scope(run_id, def, None);
        if let Some(note) = self.conditions_skip(run_id, stage, &repos, &scope).await {
            return Ok(self.skip(run_id, &stage.id, note));
        }
        let state = run.stages.get(&stage.id).cloned();
        let confirmed = state.as_ref().and_then(|state| state.confirmed) == Some(true);
        if let Some(confirm) = stage.confirm.as_ref().filter(|confirm| !confirmed && confirm.unless_mode.as_deref() != Some(run.mode.as_str())) {
            let waiting = self.confirm_wait(&run, stage, confirm.edit.as_deref(), &scope)?;
            return Ok(self.wait(run_id, &stage.id, waiting));
        }
        self.edit_stage(run_id, &stage.id, |state| {
            state.status = StageStatus::Running;
            state.note = None;
        });
        self.changed(run_id);
        let ok = match &stage.kind {
            StageKind::Branch { ticket, hotfix, name, from } => self.branch_stage(run_id, stage, &run, &repos, &scope, (ticket, hotfix, name, from)),
            StageKind::SyncBase { from } => self.sync_base_stage(run_id, stage, &repos, &scope, from).await,
            StageKind::Ask { title, fields, prefill } => {
                let Some(answers) = state.and_then(|state| state.answers) else {
                    let fields = self.prefilled_fields(fields, prefill.as_deref(), &scope);
                    return Ok(self.wait(run_id, &stage.id, RunWaiting::Ask { stage_id: stage.id.clone(), title: title.clone(), fields }));
                };
                let result: Map<String, Value> = answers.iter().map(|(key, value)| (key.clone(), Value::String(value.clone()))).collect();
                let report = answers.iter().map(|(key, value)| format!("{key}: {value}")).collect::<Vec<_>>().join("\n");
                self.edit_stage(run_id, &stage.id, |state| {
                    state.result = Some(result);
                    state.report = report;
                });
                true
            }
            StageKind::Script { script, args } => self.script_stage(run_id, def, stage, script, args, &repos).await?,
            StageKind::Review { always, when } => self.review_stage(run_id, def, stage, always, when, &repos).await?,
            _ => self.agent_stage(run_id, def, stage, &repos).await?,
        };
        if self.run_status(run_id) != Some(crate::protocol::RunStatus::Running) {
            return Ok(Outcome::Wait);
        }
        let fresh = self.snapshot(run_id)?.stages.get(&stage.id).cloned();
        if !ok {
            let text = fresh.and_then(|state| state.note).unwrap_or_else(|| format!("{} failed.", stage.id));
            return Ok(self.wait(run_id, &stage.id, RunWaiting::Failed { stage_id: stage.id.clone(), text }));
        }
        if stage.gate && fresh.as_ref().and_then(|state| state.approved) != Some(true) {
            let report = fresh.map(|state| state.report).unwrap_or_default();
            return Ok(self.wait(run_id, &stage.id, RunWaiting::Gate { stage_id: stage.id.clone(), report }));
        }
        self.edit_stage(run_id, &stage.id, |state| state.status = StageStatus::Done);
        Ok(Outcome::Next)
    }

    async fn conditions_skip(&self, run_id: &str, stage: &Stage, repos: &[RepoInfo], scope: &TemplateScope) -> Option<String> {
        if let Some(run_if) = stage.run_if.as_ref().filter(|run_if| !truthy(scope, run_if)) {
            return Some(format!("skipped: {run_if} is not true"));
        }
        if let Some(set) = stage.skip_if_set.as_ref().filter(|set| repos.iter().all(|repo| repo.sections.contains(set))) {
            return Some(format!("skipped: {set} is already set"));
        }
        let script = stage.run_if_script.as_ref()?;
        for repo in repos {
            let request = ScriptRequest { repo: repo.path.clone(), script: script.clone(), args: BTreeMap::new(), env: self.env(run_id), signal: Some(self.signal(run_id)) };
            if self.x().script(request).await.output.trim() == "true" {
                return None;
            }
        }
        Some("skipped: not needed".to_owned())
    }

    fn confirm_wait(&self, run: &RunState, stage: &Stage, edit: Option<&str>, scope: &TemplateScope) -> AppResult<RunWaiting> {
        let Some(confirm) = stage.confirm.as_ref() else {
            return invalid(format!("{} has nothing to confirm.", stage.id));
        };
        let shown = confirm.show.as_ref().and_then(|show| run.stages.get(show)).map(|state| state.report.clone()).filter(|report| !report.is_empty());
        let skippable = confirm.skippable.then_some(true);
        let Some(edit) = edit else {
            return Ok(RunWaiting::Confirm { stage_id: stage.id.clone(), text: confirm.text.clone(), report: shown, skippable, again: confirm.again.clone() });
        };
        let Some(Value::Array(list)) = lookup(scope, edit) else {
            return invalid(format!("{edit} is missing: the stage before didn't return it."));
        };
        Ok(RunWaiting::Edit {
            stage_id: stage.id.clone(),
            text: confirm.text.clone(),
            comments: list.iter().map(draft).collect(),
            report: shown,
            skippable,
            purpose: (confirm.purpose == crate::definition::ConfirmPurpose::Fix).then(|| "fix".to_owned()),
        })
    }

    fn prefilled_fields(&self, fields: &[crate::definition::AskField], prefill: Option<&str>, scope: &TemplateScope) -> Vec<AskFieldView> {
        let values = prefill.and_then(|path| lookup(scope, path)).and_then(|value| value.as_object().cloned()).unwrap_or_default();
        fields.iter().map(|field| AskFieldView { name: field.name.clone(), label: field.label.clone(), required: field.required, value: as_text(values.get(&field.name)) }).collect()
    }

    async fn sync_base_stage(&self, run_id: &str, stage: &Stage, repos: &[RepoInfo], scope: &TemplateScope, from_template: &Option<String>) -> bool {
        let from = from_template.as_ref().map(|template| fill(template, scope).trim().to_owned()).filter(|from| !from.is_empty());
        let mut lines = Vec::new();
        for repo in repos {
            let base = from.clone().or_else(|| repo.branches.as_ref().map(|flow| flow.base.clone()));
            let switching = self.gate(&format!("switch\n{}", repo.path));
            let done = {
                let _turn = switching.lock().await;
                self.x().sync_base(&repo.path, base.as_deref()).await
            };
            let text = done.unwrap_or_else(|error| error.to_string());
            if !text.is_empty() {
                lines.push(format!("{}: {text}", repo.name));
            }
        }
        let report = lines.join("\n");
        self.edit_stage(run_id, &stage.id, |state| {
            state.note = lines.first().cloned().filter(|_| lines.len() == 1);
            state.report = report;
        });
        true
    }

    fn branch_stage(
        &self,
        run_id: &str,
        stage: &Stage,
        run: &RunState,
        repos: &[RepoInfo],
        scope: &TemplateScope,
        parts: (&Option<String>, &Option<String>, &Option<String>, &Option<String>),
    ) -> bool {
        let (ticket_template, hotfix_template, name_template, from_template) = parts;
        let hotfix = hotfix_template.as_ref().is_some_and(|template| ["true", "yes"].contains(&fill(template, scope).to_lowercase().as_str()));
        let name = match name_template {
            Some(template) => fill(template, scope),
            None => {
                let ticket = ticket_template.as_ref().map(|template| fill(template, scope)).unwrap_or_default();
                let words = ["requirement", "bug", "title"].iter().find_map(|key| run.inputs.get(*key).filter(|value| !value.is_null())).map(js_string).unwrap_or_else(|| {
                    if ticket.is_empty() {
                        run.title.clone()
                    } else {
                        ticket.clone()
                    }
                });
                branch_name(if ticket.is_empty() { None } else { Some(&ticket) }, &words, repos.first().and_then(|repo| repo.branches.as_ref()).and_then(|branches| branches.naming.as_ref()))
            }
        };
        if name.trim().is_empty() {
            self.edit_stage(run_id, &stage.id, |state| state.note = Some(format!("no branch name: {} is empty.", name_template.clone().unwrap_or_else(|| "the ticket".to_owned()))));
            return false;
        }
        let from = from_template.as_ref().map(|template| fill(template, scope).trim().to_owned()).filter(|from| !from.is_empty());
        let report = format!("Branch {name}{}, created {}in each repo the run works in.", if hotfix { " (hotfix)" } else { "" }, from.as_ref().map(|from| format!("from {from} ")).unwrap_or_default());
        self.edit(run_id, |run| run.branch = Some(BranchState { name: name.clone(), hotfix, from: from.clone() }));
        self.edit_stage(run_id, &stage.id, |state| {
            state.report = report;
            state.note = Some(name);
        });
        true
    }

    /// Switches a repo to the run's branch once per pickup, even when parallel agents of one stage reach it together, and one switch at a time per repo, whichever run asks.
    pub(crate) async fn touch(&self, run_id: &str, repo: &RepoInfo) -> AppResult<()> {
        let key = format!("{run_id}\n{}", repo.path);
        let Some(branch) = self.snapshot(run_id)?.branch else { return Ok(()) };
        if self.lock().on_branch.contains(&key) {
            return Ok(());
        }
        let pickup = Arc::clone(self.lock().pickups.entry(key.clone()).or_default());
        let shared = pickup.get_or_init(|| self.switch_once(run_id, repo, &branch, &key)).await.clone();
        let mut state = self.lock();
        if state.pickups.get(&key).is_some_and(|current| Arc::ptr_eq(current, &pickup)) {
            state.pickups.remove(&key);
        }
        drop(state);
        shared.map_err(AppError::Invalid)
    }

    async fn switch_once(&self, run_id: &str, repo: &RepoInfo, branch: &BranchState, key: &str) -> Result<(), String> {
        let flow = repo.branches.as_ref();
        let from = branch.from.clone().filter(|from| !from.is_empty()).or_else(|| {
            if branch.hotfix {
                flow.and_then(|flow| flow.hotfix_base.clone().or_else(|| Some(flow.base.clone())))
            } else {
                flow.map(|flow| flow.base.clone())
            }
        });
        let switching = self.gate(&format!("switch\n{}", repo.path));
        {
            let _turn = switching.lock().await;
            self.x().ensure_branch(&repo.path, &branch.name, from.as_deref(), !is_blank(&branch.from)).await.map_err(|error| error.to_string())?;
        }
        self.lock().on_branch.insert(key.to_owned());
        let added = self.edit(run_id, |run| {
            let new = !run.branched.contains(&repo.path);
            if new {
                run.branched.push(repo.path.clone());
            }
            new
        });
        if added == Some(true) {
            self.changed(run_id);
        }
        Ok(())
    }

    fn base_of(run: &RunState, repo: Option<&RepoInfo>) -> Option<String> {
        run.branch.as_ref().and_then(|branch| branch.from.clone()).filter(|from| !from.is_empty()).or_else(|| repo.and_then(|repo| repo.branches.as_ref()).map(|flow| flow.base.clone()))
    }

    async fn changed_components(&self, run: &RunState, repos: &[RepoInfo], all: &[Component]) -> AppResult<Vec<Component>> {
        let mut out = Vec::new();
        for repo in repos {
            let files = self.x().changed_files(&repo.path, Self::base_of(run, Some(repo)).as_deref()).await?;
            for component in all.iter().filter(|item| item.repo == repo.path) {
                let prefix = folder_prefix(&component.path);
                if files.iter().any(|file| file.starts_with(&prefix)) {
                    out.push(component.clone());
                }
            }
        }
        Ok(out)
    }

    async fn components(&self, run_id: &str, def: &PipelineDef, stage: &Stage, repos: &[RepoInfo]) -> AppResult<Option<Vec<Component>>> {
        let all: Vec<Component> = repos
            .iter()
            .flat_map(|repo| {
                repo.components.iter().map(|component| Component {
                    id: component.id.clone(),
                    kind: component.kind.clone(),
                    stack: component.stack.clone(),
                    path: component.path.clone(),
                    repo: repo.path.clone(),
                })
            })
            .collect();
        let scope = self.scope(run_id, def, None);
        if stage.for_each.as_deref() == Some("changed_components") {
            let run = self.snapshot(run_id)?;
            return Ok(Some(self.changed_components(&run, repos, &all).await?));
        }
        if let Some(for_each) = &stage.for_each {
            let wanted: Vec<String> = match lookup(&scope, for_each) {
                Some(Value::Array(ids)) => ids.iter().map(js_string).collect(),
                _ => Vec::new(),
            };
            let missing: Vec<&String> = wanted.iter().filter(|id| !all.iter().any(|component| &component.id == *id)).collect();
            if !missing.is_empty() {
                let known = if all.is_empty() { "is the file missing?".to_owned() } else { format!("it has {}", all.iter().map(|component| component.id.as_str()).collect::<Vec<_>>().join(", ")) };
                return invalid(format!(
                    "stage {}: {for_each} names {}, which no .claude/repo.json in the run lists ({known}).",
                    stage.id,
                    missing.iter().map(|id| id.as_str()).collect::<Vec<_>>().join(", ")
                ));
            }
            return Ok(Some(wanted.iter().filter_map(|id| all.iter().find(|component| &component.id == id).cloned()).collect()));
        }
        if let Some(template) = &stage.component {
            let id = fill(template, &scope);
            return match all.iter().find(|component| component.id == id) {
                Some(found) => Ok(Some(vec![found.clone()])),
                None => invalid(format!("stage {}: no component \"{id}\" in the project's repo.json files", stage.id)),
            };
        }
        Ok(None)
    }

    async fn changed_repos(&self, run: &RunState, repos: &[RepoInfo]) -> AppResult<Vec<RepoInfo>> {
        let mut out = Vec::new();
        for repo in repos {
            if !self.x().changed_files(&repo.path, Self::base_of(run, Some(repo)).as_deref()).await?.is_empty() {
                out.push(repo.clone());
            }
        }
        Ok(out)
    }

    async fn script_targets(&self, run_id: &str, def: &PipelineDef, stage: &Stage, repos: &[RepoInfo]) -> AppResult<Vec<ScriptTarget>> {
        if let Some(components) = self.components(run_id, def, stage, repos).await? {
            return Ok(components
                .into_iter()
                .filter_map(|component| {
                    let repo = repos.iter().find(|item| item.path == component.repo)?.clone();
                    Some(ScriptTarget { key: component.id.clone(), repo, component: Some(component) })
                })
                .collect());
        }
        if stage.per_project {
            return Ok(repos.first().map(|first| vec![ScriptTarget { key: stage.id.clone(), repo: first.clone(), component: None }]).unwrap_or_default());
        }
        let run = self.snapshot(run_id)?;
        if stage.per_repo {
            let touched: Vec<RepoInfo> =
                if run.branched.is_empty() { self.changed_repos(&run, repos).await? } else { repos.iter().filter(|repo| run.branched.contains(&repo.path)).cloned().collect() };
            return Ok(touched.into_iter().map(|repo| ScriptTarget { key: repo.name.clone(), repo, component: None }).collect());
        }
        Ok(repos.iter().map(|repo| ScriptTarget { key: repo.name.clone(), repo: repo.clone(), component: None }).collect())
    }

    fn json_files(&self, run_id: &str, stage_id: &str, args: &OrderedMap<String>, scope: &TemplateScope) -> AppResult<OrderedMap<String>> {
        let mut out = Vec::new();
        for (key, template) in args.iter() {
            let path = JSON_FILE.as_ref().and_then(|pattern| pattern.captures(template.trim())).and_then(|captures| captures.get(1).map(|found| found.as_str().to_owned()));
            let value = match path {
                Some(path) => {
                    let body = serde_json::to_string(&lookup(scope, &path).unwrap_or(Value::Null)).map_err(|error| AppError::Invalid(error.to_string()))?;
                    self.x().write_file(run_id, &format!("{stage_id}-{key}.json"), &body)?
                }
                None => template.clone(),
            };
            out.push((key.clone(), value));
        }
        Ok(OrderedMap(out))
    }

    async fn script_stage(&self, run_id: &str, def: &PipelineDef, stage: &Stage, script: &str, args: &ScriptArgs, repos: &[RepoInfo]) -> AppResult<bool> {
        let targets = self.script_targets(run_id, def, stage, repos).await?;
        if targets.is_empty() {
            self.edit_stage(run_id, &stage.id, |state| {
                state.note = Some("nothing to do".to_owned());
                state.report = "Nothing to do.".to_owned();
            });
            return Ok(true);
        }
        self.edit_stage(run_id, &stage.id, |state| state.items = pending_items(targets.iter().map(|target| target.key.clone())));
        let wants_summary = SUMMARY_PLACEHOLDER.as_ref().is_some_and(|pattern| pattern.is_match(&serde_json::to_string(args).unwrap_or_default()));
        let mut reports: Vec<String> = Vec::new();
        let mut all_ok = true;
        for (index, target) in targets.iter().enumerate() {
            self.set_item(run_id, &stage.id, index, StageStatus::Running);
            self.changed(run_id);
            if !stage.per_project {
                self.touch(run_id, &target.repo).await?;
            }
            let mut rounds = 0;
            loop {
                let mut scope = self.scope(run_id, def, target.component.as_ref());
                if wants_summary {
                    let run = self.snapshot(run_id)?;
                    scope.summary = Some(self.x().write_summary(run_id, &target.repo.path, &self.summary(&run, def))?);
                }
                let given = match args {
                    ScriptArgs::Whole(template) => ScriptArgs::Whole(template.clone()),
                    ScriptArgs::Fields(fields) => ScriptArgs::Fields(self.json_files(run_id, &stage.id, fields, &scope)?),
                };
                let request = ScriptRequest {
                    repo: target.repo.path.clone(),
                    script: script.to_owned(),
                    args: fill_args(&given, &scope).0.into_iter().collect(),
                    env: self.env(run_id),
                    signal: Some(self.signal(run_id)),
                };
                let result = self.x().script(request).await;
                if result.exit_code == Some(0) {
                    self.set_item(run_id, &stage.id, index, StageStatus::Done);
                    let (shown_text, shown_result) = script_result(&result.output);
                    let whole = if shown_result.is_some() { None } else { result.stdout.as_ref().map(|stdout| script_result(stdout)) };
                    let (text, parsed) = match whole {
                        Some((text, Some(parsed))) => (text, Some(parsed)),
                        _ => (shown_text, shown_result),
                    };
                    reports.push(if targets.len() > 1 { format!("### {}\n{}", target.key, tail(&text, SCRIPT_TAIL)) } else { tail(&text, SCRIPT_TAIL) });
                    if targets.len() == 1 {
                        self.edit_stage(run_id, &stage.id, |state| state.result = parsed);
                    }
                    break;
                }
                let fixable = result.exit_code != Some(SCRIPT_UNAVAILABLE_EXIT);
                if let (Some(rule), true, Some(component)) = (stage.on_fail.as_ref(), fixable, target.component.as_ref()) {
                    if rounds < rule.max_rounds {
                        rounds += 1;
                        self.edit_stage(run_id, &stage.id, |state| state.note = Some(format!("fix round {rounds} for {}", target.key)));
                        self.changed(run_id);
                        let what =
                            format!("This failed ({script}, exit {}). Fix it:\n```\n{}\n```", result.exit_code.map_or("null".to_owned(), |code| code.to_string()), tail(&result.output, TAIL_DEFAULT));
                        self.fix(run_id, def, &rule.fix_with, component, repos, &what).await?;
                        continue;
                    }
                }
                self.set_item(run_id, &stage.id, index, StageStatus::Failed);
                let why = if fixable { "" } else { " It could not run on this machine; fix that, then retry." };
                let note = format!("{}: {script} failed (exit {}).{why}\n{}", target.key, result.exit_code.map_or("-".to_owned(), |code| code.to_string()), tail(&result.output, SCRIPT_TAIL));
                self.edit_stage(run_id, &stage.id, |state| state.note = Some(note));
                all_ok = false;
                break;
            }
            self.changed(run_id);
            if !all_ok {
                break;
            }
        }
        let report = clip(&reports.join("\n\n"), REPORT_MAX);
        self.edit_stage(run_id, &stage.id, |state| state.report = report);
        Ok(all_ok)
    }

    pub(crate) fn set_item(&self, run_id: &str, stage_id: &str, index: usize, status: StageStatus) {
        self.edit_stage(run_id, stage_id, |state| {
            if let Some(item) = state.items.get_mut(index) {
                item.status = status;
            }
        });
    }

    async fn agent_stage(&self, run_id: &str, def: &PipelineDef, stage: &Stage, repos: &[RepoInfo]) -> AppResult<bool> {
        let components = if stage.scope == StageScope::Product { None } else { self.components(run_id, def, stage, repos).await? };
        if components.as_ref().is_some_and(Vec::is_empty) {
            self.edit_stage(run_id, &stage.id, |state| {
                state.note = Some("nothing to do".to_owned());
                state.report = String::new();
            });
            return Ok(true);
        }
        let targets: Vec<Option<Component>> = match &components {
            Some(components) => components.iter().cloned().map(Some).collect(),
            None => vec![None],
        };
        let keys: Vec<String> = components.iter().flatten().map(|component| component.id.clone()).collect();
        self.edit_stage(run_id, &stage.id, |state| state.items = pending_items(keys));
        let steer = self.take_steer(run_id);
        let work = targets.iter().enumerate().map(|(index, component)| {
            let steer = steer.clone();
            async move {
                if component.is_some() {
                    self.set_item(run_id, &stage.id, index, StageStatus::Running);
                }
                self.changed(run_id);
                let mut outcome = self.run_agent(run_id, def, stage, component.as_ref(), repos, &steer).await?;
                self.check_result(run_id, def, stage, component.as_ref(), repos, &mut outcome).await?;
                self.check_changes(run_id, stage, component.as_ref(), repos, &mut outcome).await?;
                if component.is_some() {
                    self.set_item(run_id, &stage.id, index, if outcome.ok { StageStatus::Done } else { StageStatus::Failed });
                }
                self.changed(run_id);
                Ok::<_, AppError>((component.clone(), outcome))
            }
        });
        let mut results = Vec::new();
        let mut first_error = None;
        for settled in futures_util::future::join_all(work).await {
            match settled {
                Ok(done) => results.push(done),
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
        }
        if let Some(error) = first_error {
            return Err(error);
        }
        let many = results.len() > 1;
        let report = clip(
            &results
                .iter()
                .map(|(component, outcome)| if let (Some(component), true) = (component, many) { format!("### {}\n{}", component.id, outcome.report) } else { outcome.report.clone() })
                .collect::<Vec<_>>()
                .join("\n\n"),
            AGENT_REPORT_MAX,
        );
        let single = if results.len() == 1 { results.first().map(|(_, outcome)| outcome.result.clone()) } else { None };
        let failed: Vec<&(Option<Component>, AgentOutcome)> = results.iter().filter(|(_, outcome)| !outcome.ok).collect();
        let note = (!failed.is_empty()).then(|| {
            failed
                .iter()
                .map(|(component, outcome)| {
                    let id = component.as_ref().map(|component| component.id.clone());
                    if id.as_ref().is_some_and(|id| outcome.report.starts_with(&format!("{id}: made no changes."))) {
                        clip(&outcome.report, SCRIPT_TAIL)
                    } else {
                        format!("{}: {}", id.unwrap_or_else(|| stage.id.clone()), tail(&outcome.report, PROBLEM_TAIL))
                    }
                })
                .collect::<Vec<_>>()
                .join("\n")
        });
        self.edit_stage(run_id, &stage.id, |state| {
            state.report = report;
            if let Some(result) = single {
                state.result = result;
            }
            if note.is_some() {
                state.note = note;
            }
        });
        Ok(failed.is_empty())
    }

    async fn check_result(&self, run_id: &str, def: &PipelineDef, stage: &Stage, component: Option<&Component>, repos: &[RepoInfo], outcome: &mut AgentOutcome) -> AppResult<()> {
        let Some(spec) = stage.result.as_ref().filter(|_| outcome.ok) else { return Ok(()) };
        let keys: Vec<String> = spec.keys().cloned().collect();
        if outcome.result.is_none() {
            outcome.result = result_in_text(&outcome.report, &keys);
            if let (None, Some(session)) = (&outcome.result, outcome.session_id.clone()) {
                outcome.result = self.ask_for_result(run_id, def, stage, component, repos, &session).await?;
            }
        }
        let Some(result) = &outcome.result else {
            outcome.ok = false;
            outcome.report = format!("{}\n\n{} didn't return its structured result ({}), which the next stages need. Run it again.", outcome.report, stage.id, keys.join(", "));
            return Ok(());
        };
        let ids = component_ids(repos);
        let unknown = unknown_components(result, spec, &ids);
        if !unknown.is_empty() {
            outcome.report = format!(
                "{}\n\n{} named {}, which no .claude/repo.json in the run lists (it has {}).",
                outcome.report,
                stage.id,
                unknown.join(", "),
                if ids.is_empty() { "none".to_owned() } else { ids.join(", ") }
            );
            outcome.ok = false;
        }
        Ok(())
    }

    async fn check_changes(&self, run_id: &str, stage: &Stage, component: Option<&Component>, repos: &[RepoInfo], outcome: &mut AgentOutcome) -> AppResult<()> {
        let (true, true, Some(component)) = (outcome.ok, stage.require_changes, component) else { return Ok(()) };
        let run = self.snapshot(run_id)?;
        let repo = repos.iter().find(|item| item.path == component.repo);
        let prefix = folder_prefix(&component.path);
        let files = self.x().changed_files(&component.repo, Self::base_of(&run, repo).as_deref()).await?;
        if !files.iter().any(|file| file.starts_with(&prefix)) {
            outcome.ok = false;
            outcome.report = format!("{}: made no changes.\n\n{}", component.id, outcome.report);
        }
        Ok(())
    }

    fn run_picks_model(&self, run_id: &str) -> bool {
        self.snapshot(run_id).ok().and_then(|run| run.model).is_some_and(|pick| pick.model.is_some())
    }

    fn request_for(&self, run_id: &str, stage: &Stage, call: AgentCall) -> AgentRequest {
        let AgentCall { who, agent, prompt, cwd, additional, read_only, schema, resume } = call;
        let engine = self.clone();
        let (run, stage_id, owner) = (run_id.to_owned(), stage.id.clone(), who);
        let snapshot = self.snapshot(run_id).ok();
        let chat_id = snapshot.as_ref().map(|run| run.chat_id.clone()).unwrap_or_default();
        let pick = snapshot.and_then(|run| run.model);
        let model = pick.as_ref().and_then(|pick| pick.model.clone()).or_else(|| stage.model.clone());
        AgentRequest {
            run_id: run_id.to_owned(),
            chat_id,
            stage_id: stage.id.clone(),
            agent: agent.map(|agent| format!("{}:{agent}", self.x().plugin_name())),
            prompt,
            cwd,
            additional,
            read_only,
            schema,
            model,
            provider: pick.map(|pick| pick.provider),
            resume,
            signal: self.signal(run_id),
            activity: Some(Arc::new(move |line: &str| engine.activity(&run, &stage_id, &owner, line))),
        }
    }

    async fn run_agent(&self, run_id: &str, def: &PipelineDef, stage: &Stage, component: Option<&Component>, repos: &[RepoInfo], extra: &str) -> AppResult<AgentOutcome> {
        let scope = self.scope(run_id, def, component);
        let agent = agent_name(stage, component);
        let mut prompt = fill(stage.prompt(), &scope);
        if matches!(stage.kind, StageKind::AgentByKind { .. }) && agent.is_none() {
            return Ok(AgentOutcome::failure(format!("No agent for components of kind \"{}\" in stage {}.", component.map_or("?", |component| component.kind.as_str()), stage.id)));
        }
        if let StageKind::Skill { skill, .. } = &stage.kind {
            prompt = format!("/{}:{skill}{}", self.x().plugin_name(), if prompt.is_empty() { String::new() } else { format!(" {prompt}") });
        }
        if !extra.is_empty() {
            prompt = format!("{prompt}\n\n{extra}");
        }
        let product = stage.scope == StageScope::Product || component.is_none();
        let repo = match component {
            Some(component) => repos.iter().find(|item| item.path == component.repo),
            None => repos.first(),
        };
        let Some(repo) = repo else {
            return Ok(AgentOutcome::failure("The project has no git repo to work in."));
        };
        if !product || matches!(stage.kind, StageKind::Skill { .. }) {
            self.touch(run_id, repo).await?;
        }
        let key = component.map_or_else(|| stage.id.clone(), |component| component.id.clone());
        let resume = if extra.is_empty() { None } else { self.snapshot(run_id)?.stages.get(&stage.id).and_then(|state| state.sessions.as_ref()).and_then(|sessions| sessions.get(&key)).cloned() };
        let ids = component_ids(repos);
        let call = AgentCall {
            who: component.map_or_else(String::new, |component| component.id.clone()),
            agent,
            prompt: if resume.is_some() { extra.to_owned() } else { prompt },
            cwd: component.map_or_else(|| repo.path.clone(), |component| in_folder(&component.repo, &component.path)),
            additional: if product { repos.iter().skip(1).map(|item| item.path.clone()).collect() } else { Vec::new() },
            read_only: stage.scope == StageScope::Product,
            schema: stage.result.as_ref().map(|spec| result_schema(spec, &ids)),
            resume,
        };
        let request = self.request_for(run_id, stage, call);
        let outcome = self.x().agent(request).await;
        if let Some(session) = &outcome.session_id {
            self.edit_stage(run_id, &stage.id, |state| {
                state.sessions.get_or_insert_with(BTreeMap::new).insert(key, session.clone());
            });
        }
        self.count(run_id, &stage.id, outcome.turns, outcome.cost);
        Ok(outcome)
    }

    async fn ask_for_result(&self, run_id: &str, def: &PipelineDef, stage: &Stage, component: Option<&Component>, repos: &[RepoInfo], session: &str) -> AppResult<Option<Map<String, Value>>> {
        let _ = def;
        let keys: Vec<String> = stage.result.as_ref().map(|spec| spec.keys().cloned().collect()).unwrap_or_default();
        let product = stage.scope == StageScope::Product || component.is_none();
        let ids = component_ids(repos);
        let call = AgentCall {
            who: component.map_or_else(String::new, |component| component.id.clone()),
            agent: agent_name(stage, component),
            prompt: format!("{RESULT_REMINDER} ({}), {RESULT_FALLBACK}", keys.join(", ")),
            cwd: component.map_or_else(|| repos.first().map(|repo| repo.path.clone()).unwrap_or_default(), |component| in_folder(&component.repo, &component.path)),
            additional: if product { repos.iter().skip(1).map(|item| item.path.clone()).collect() } else { Vec::new() },
            read_only: true,
            schema: stage.result.as_ref().map(|spec| result_schema(spec, &ids)),
            resume: Some(session.to_owned()),
        };
        let request = self.request_for(run_id, stage, call);
        let outcome = self.x().agent(request).await;
        self.count(run_id, &stage.id, outcome.turns, outcome.cost);
        Ok(outcome.result.clone().or_else(|| result_in_text(&outcome.report, &keys)))
    }

    pub(crate) async fn fix(&self, run_id: &str, def: &PipelineDef, fix_with: &str, component: &Component, repos: &[RepoInfo], what: &str) -> AppResult<()> {
        let Some(fix_stage) = def.stages.iter().find(|stage| stage.id == fix_with).filter(|stage| stage.is_agent()) else {
            return invalid(format!("stage \"{fix_with}\" can't fix: it isn't an agent stage"));
        };
        let steer = self.take_steer(run_id);
        let extra = if steer.is_empty() { what.to_owned() } else { format!("{what}\n\n{steer}") };
        self.run_agent(run_id, def, fix_stage, Some(component), repos, &extra).await?;
        Ok(())
    }

    async fn review_units(&self, run_id: &str, def: &PipelineDef, stage: &Stage, repos: &[RepoInfo]) -> AppResult<Vec<ReviewUnit>> {
        let run = self.snapshot(run_id)?;
        let Some(targets) = &stage.targets else {
            let components = match self.components(run_id, def, stage, repos).await? {
                Some(components) => components,
                None => {
                    let mut changed = stage.clone();
                    changed.for_each = Some("changed_components".to_owned());
                    self.components(run_id, def, &changed, repos).await?.unwrap_or_default()
                }
            };
            return Ok(components
                .into_iter()
                .map(|component| {
                    let base = Self::base_of(&run, repos.iter().find(|repo| repo.path == component.repo)).unwrap_or_else(|| "the base branch".to_owned());
                    ReviewUnit { key: component.id.clone(), dir: component.repo.clone(), component, base, base_env: None, target: None, files: None }
                })
                .collect());
        };
        let scope = self.scope(run_id, def, None);
        let temp = self.x().temp_dir();
        let mut units = Vec::new();
        for target in review_targets(lookup(&scope, targets).as_ref()).into_iter().filter(|item| allowed_target(item, &run.scope, &temp)) {
            if !self.x().exists(&target.dir) {
                return invalid(format!("{}'s checkout ({}) is gone, removed by a later review. Start the review again.", target.label, target.dir));
            }
            let repo = repos.iter().find(|item| item.path == target.repo);
            let name = repo.map_or_else(|| base_name(&target.repo), |repo| repo.name.clone());
            let components: Vec<Component> = match repo.filter(|repo| !repo.components.is_empty()) {
                Some(repo) => repo
                    .components
                    .iter()
                    .map(|component| Component { id: component.id.clone(), kind: component.kind.clone(), stack: component.stack.clone(), path: component.path.clone(), repo: target.repo.clone() })
                    .collect(),
                None => vec![Component { id: name, kind: "other".to_owned(), stack: String::new(), path: ".".to_owned(), repo: target.repo.clone() }],
            };
            let files = self.x().changed_files(&target.dir, Some(&target.base)).await?;
            for component in components {
                let prefix = folder_prefix(&component.path);
                if files.iter().any(|file| file.starts_with(&prefix)) {
                    units.push(ReviewUnit {
                        key: format!("{} · {}", target.label, component.id),
                        component,
                        dir: target.dir.clone(),
                        base: target.base.clone(),
                        base_env: Some(target.base.clone()),
                        target: Some(target.clone()),
                        files: Some(files.clone()),
                    });
                }
            }
        }
        Ok(units)
    }

    async fn review_comments(&self, raw: Option<&Value>, unit: &ReviewUnit, reviewer: &str, comments: &mut Vec<Value>) -> AppResult<()> {
        for entry in raw.and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default() {
            let Some(text) = entry.get("text").and_then(Value::as_str).filter(|text| !text.trim().is_empty()) else { continue };
            let file = repo_path(&entry.get("file").map(js_string).unwrap_or_default(), &unit.component.path, unit.files.as_deref());
            let line = entry.get("line").and_then(|line| line.as_i64().or_else(|| line.as_f64().filter(|float| float.fract() == 0.0).map(|float| float as i64))).filter(|line| *line > 0).unwrap_or(0);
            let mut comment = Map::new();
            comment.insert("id".into(), json!(format!("c{}", comments.len() + 1)));
            comment.insert("repo".into(), json!(unit.component.repo));
            comment.insert("pr".into(), unit.target.as_ref().and_then(|target| target.pr.clone()).map_or(Value::Null, Value::String));
            comment.insert("file".into(), json!(file));
            comment.insert("line".into(), json!(line));
            comment.insert("text".into(), json!(text));
            comment.insert("blocking".into(), json!(entry.get("blocking") == Some(&Value::Bool(true))));
            comment.insert("reviewer".into(), json!(reviewer));
            if unit.target.is_some() && !file.is_empty() && comments.len() < MAX_EXCERPTS {
                let diff = self.x().file_diff(&unit.dir, &unit.base, &file).await?;
                let excerpt = diff_excerpt(&diff, line, EXCERPT_CONTEXT_LINES);
                let outside = excerpt.as_ref().is_some_and(|excerpt| !excerpt.in_diff);
                comment.insert("excerpt".into(), serde_json::to_value(&excerpt).map_err(|error| AppError::Invalid(error.to_string()))?);
                if outside {
                    comment.insert("inline".into(), json!(false));
                }
            }
            comments.push(Value::Object(comment));
        }
        Ok(())
    }

    async fn review_stage(&self, run_id: &str, def: &PipelineDef, stage: &Stage, always: &[String], when: &OrderedMap<Vec<String>>, repos: &[RepoInfo]) -> AppResult<bool> {
        let units = self.review_units(run_id, def, stage, repos).await?;
        if units.is_empty() {
            self.edit_stage(run_id, &stage.id, |state| {
                state.note = Some("no changes to review".to_owned());
                state.result = json!({ "comments": [], "has_comments": false, "blocking": false }).as_object().cloned();
            });
            return Ok(true);
        }
        self.edit_stage(run_id, &stage.id, |state| state.items = pending_items(units.iter().map(|unit| unit.key.clone())));
        let mut reports: Vec<String> = Vec::new();
        let mut comments: Vec<Value> = Vec::new();
        let mut any_blocking = false;
        let mut ok = true;
        for (index, unit) in units.iter().enumerate() {
            self.set_item(run_id, &stage.id, index, StageStatus::Running);
            self.changed(run_id);
            let component = &unit.component;
            let mut env = self.env(run_id);
            if let Some(base) = &unit.base_env {
                env.insert("BASE_REF".to_owned(), base.clone());
            }
            let mut reviewers: Vec<String> = always.to_vec();
            for (reviewer, checks) in when.iter() {
                for check in checks {
                    let request = ScriptRequest {
                        repo: unit.dir.clone(),
                        script: check.clone(),
                        args: BTreeMap::from([("component".to_owned(), component.id.clone())]),
                        env: env.clone(),
                        signal: Some(self.signal(run_id)),
                    };
                    if self.x().script(request).await.output.trim() == "true" {
                        reviewers.push(reviewer.clone());
                        break;
                    }
                }
            }
            let prompt = match &unit.target {
                Some(target) => {
                    let ticket =
                        if target.context.is_empty() { String::new() } else { format!("\n\n{}\n\nCheck that the change does what the ticket asks, as well as the code itself.", target.context) };
                    format!(
                        "Review pull request {}: the changes in {} ({}). Its branch is checked out here, read-only; see the change with `git diff {}...HEAD`.{ticket}\n\n{REVIEW_INSTRUCTIONS}",
                        target.label, component.id, component.path, unit.base
                    )
                }
                None => format!("Review the changes in {} ({}) on this branch against {}. {REVIEW_INSTRUCTIONS}", component.id, component.path, unit.base),
            };
            let mut rounds = 0;
            loop {
                let mut findings: Vec<String> = Vec::new();
                for reviewer in &reviewers {
                    let call = AgentCall {
                        who: format!("{} · {reviewer}", unit.key),
                        agent: Some(reviewer.clone()),
                        prompt: prompt.clone(),
                        cwd: in_folder(&unit.dir, &component.path),
                        additional: Vec::new(),
                        read_only: true,
                        schema: Some(review_schema()),
                        resume: None,
                    };
                    let mut request = self.request_for(run_id, stage, call);
                    if !self.run_picks_model(run_id) {
                        request.model = None;
                    }
                    let outcome = self.x().agent(request).await;
                    self.count(run_id, &stage.id, outcome.turns, outcome.cost);
                    let result = outcome.result.as_ref();
                    let blocking = result.and_then(|result| result.get("blocking")) == Some(&Value::Bool(true));
                    let findings_text = result.and_then(|result| result.get("findings")).filter(|value| !value.is_null()).map_or_else(|| outcome.report.clone(), js_string);
                    reports.push(format!("### {} · {reviewer}{}\n{}", unit.key, if blocking { " · blocking" } else { "" }, tail(&findings_text, SCRIPT_TAIL)));
                    if blocking {
                        findings.push(format!("{reviewer}: {findings_text}"));
                    }
                    self.review_comments(result.and_then(|result| result.get("comments")), unit, reviewer, &mut comments).await?;
                }
                if !findings.is_empty() {
                    any_blocking = true;
                }
                if findings.is_empty() || matches!(stage.on_blocking, Some(OnBlocking::Report)) {
                    self.set_item(run_id, &stage.id, index, StageStatus::Done);
                    break;
                }
                if let (Some(OnBlocking::Fix(rule)), None) = (&stage.on_blocking, &unit.target) {
                    if rounds < rule.max_rounds {
                        rounds += 1;
                        self.edit_stage(run_id, &stage.id, |state| state.note = Some(format!("fix round {rounds} for {}", component.id)));
                        self.changed(run_id);
                        self.fix(run_id, def, &rule.fix_with, component, repos, &format!("Reviewers found blocking problems. Fix them:\n{}", findings.join("\n\n"))).await?;
                        continue;
                    }
                }
                self.set_item(run_id, &stage.id, index, StageStatus::Failed);
                let note = format!("Blocking review findings in {}:\n{}", component.id, tail(&findings.join("\n\n"), FINDINGS_TAIL));
                self.edit_stage(run_id, &stage.id, |state| state.note = Some(note));
                ok = false;
                break;
            }
            self.changed(run_id);
            if !ok {
                break;
            }
        }
        let report = clip(&reports.join("\n\n"), REPORT_MAX);
        let count = comments.len();
        let result = json!({ "comments": comments, "has_comments": count > 0, "blocking": any_blocking }).as_object().cloned();
        let reported = ok && matches!(stage.on_blocking, Some(OnBlocking::Report));
        self.edit_stage(run_id, &stage.id, |state| {
            state.report = report;
            state.result = result;
            if reported {
                state.note = Some(format!("{count} finding{}{}", if count == 1 { "" } else { "s" }, if any_blocking { ", some blocking" } else { "" }));
            }
        });
        Ok(ok)
    }
}
