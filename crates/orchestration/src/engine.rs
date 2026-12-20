//! The pipeline engine: runs a plugin pipeline's stages in plain code, with no model between steps. Agent stages
//! are short sessions, scripts are processes. State is saved after every change, so a run survives a restart.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::Value;

use cucicode_agent::stop::{StopHandle, StopSignal};
use cucicode_core::error::{AppError, AppResult};
use cucicode_core::settings::cucicode::ModelPick;

use crate::definition::{PipelineDef, Stage, StageKind};
use crate::executors::Executors;
use crate::naming::chat_title;
use crate::protocol::{PostedComment, PostedEntry, RunAnswer, RunStatus, RunView, RunWaiting, StageItem, StageStatus, StageView};
use crate::review::draft;
use crate::state::{RunState, StageState, StartRequest};
use crate::template::{StageScope as StageResult, TemplateScope};

/// The longest a script or review report kept on a stage is.
pub const REPORT_MAX: usize = 6000;
/// The longest an agent stage's report is kept.
pub const AGENT_REPORT_MAX: usize = 200_000;
/// The longest a stage's report is in a run view.
pub const VIEW_REPORT_MAX: usize = 3000;
/// The longest a failed stage's report is in a run's status text.
pub const STATUS_REPORT_MAX: usize = 4000;
/// The longest an input is in a run's status text.
pub const STATUS_INPUT_MAX: usize = 200;
/// How often a running stage's live activity reaches the UI at most.
pub const ACTIVITY_EMIT_MS: u64 = 1000;
/// The exit code a script gives when the machine, not the code, is to blame.
pub const SCRIPT_UNAVAILABLE_EXIT: i32 = 3;

pub(crate) const TAIL_DEFAULT: usize = 3000;
const SUMMARY_POINTS_MAX: usize = 5;
const SUMMARY_POINT_MAX: usize = 180;
const SUMMARY_SKIPPED_STAGES: [&str; 4] = ["commit", "pr", "merge", "refresh"];
const LINK_SCHEMES: [&str; 2] = ["https://", "http://"];
const LINK_TRAILING: [char; 6] = [')', '>', ']', '.', ',', ';'];
const MINUTE_MS: u64 = 60_000;
const SECOND_MS: u64 = 1000;

/// Saves every run after a change.
pub type SaveFn = Arc<dyn Fn(&[RunState]) + Send + Sync>;
/// Shows a run after a change.
pub type EmitFn = Arc<dyn Fn(RunView) + Send + Sync>;
/// Told when a run ends, with the text for the chat.
pub type EndedFn = Arc<dyn Fn(&RunState, &str) + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    Next,
    Wait,
}

pub(crate) struct Live {
    pub lines: Vec<(String, String)>,
    pub steps: u64,
}

pub(crate) struct State {
    pub runs: HashMap<String, RunState>,
    pub defs: HashMap<String, PipelineDef>,
    pub active: HashSet<String>,
    pub rerun: HashSet<String>,
    pub on_branch: HashSet<String>,
    pub controllers: HashMap<String, StopHandle>,
    pub live: HashMap<String, HashMap<String, Live>>,
    pub live_timers: HashSet<String>,
    pub gates: HashMap<String, Arc<tokio::sync::Mutex<()>>>,
    pub pickups: HashMap<String, Arc<tokio::sync::OnceCell<Result<(), String>>>>,
}

pub(crate) struct Inner {
    pub executors: Arc<dyn Executors>,
    pub save: SaveFn,
    pub emit: EmitFn,
    pub ended: EndedFn,
    pub activity_interval: Duration,
    pub state: Mutex<State>,
}

/// Runs plugin pipelines for one project.
#[derive(Clone)]
pub struct PipelineEngine {
    pub(crate) inner: Arc<Inner>,
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok()).unwrap_or(0)
}

pub(crate) fn clip(text: &str, max: usize) -> String {
    if text.chars().count() > max {
        format!("{}\n…", text.chars().take(max).collect::<String>())
    } else {
        text.to_owned()
    }
}

/// The last link in the run's inputs that names `ticket`, such as the tracker URL a picked ticket fills in.
fn ticket_link(run: &RunState, ticket: &str) -> Option<String> {
    let wanted = ticket.to_lowercase();
    run.inputs
        .values()
        .map(js_string)
        .flat_map(|text| text.split_whitespace().map(str::to_owned).collect::<Vec<_>>())
        .filter(|word| LINK_SCHEMES.iter().any(|scheme| word.starts_with(scheme)))
        .map(|word| word.trim_end_matches(LINK_TRAILING).to_owned())
        .rfind(|link| link.to_lowercase().contains(&wanted))
}

/// The first sentence of a report's first line of text, on one line and clipped.
fn first_sentence(report: &str) -> String {
    let line = report.lines().map(|line| line.trim().trim_start_matches(['#', '-', '*', '>', ' ']).trim()).find(|line| !line.is_empty()).unwrap_or_default();
    let sentence = line.find(". ").map_or(line, |end| &line[..=end]);
    if sentence.chars().count() > SUMMARY_POINT_MAX {
        format!("{}…", sentence.chars().take(SUMMARY_POINT_MAX).collect::<String>().trim_end())
    } else {
        sentence.to_owned()
    }
}

pub(crate) fn tail(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count > max {
        format!("…\n{}", text.chars().skip(count - max).collect::<String>())
    } else {
        text.to_owned()
    }
}

pub(crate) fn js_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn duration_text(ms: u64) -> String {
    if ms >= MINUTE_MS {
        format!("{} min", (ms as f64 / MINUTE_MS as f64).round())
    } else {
        format!("{} s", (ms as f64 / SECOND_MS as f64).round())
    }
}

fn invalid<T>(message: impl Into<String>) -> AppResult<T> {
    Err(AppError::Invalid(message.into()))
}

fn view_stage(def: Option<&PipelineDef>, state: Option<&StageState>, id: &str, live: Option<&Live>) -> StageView {
    let running = state.is_some_and(|state| state.status == StageStatus::Running);
    let (activity, steps) = match live.filter(|_| running) {
        Some(entry) => {
            let lines: Vec<String> = entry.lines.iter().map(|(who, line)| if !who.is_empty() && entry.lines.len() > 1 { format!("{who}: {line}") } else { line.clone() }).collect();
            let joined = lines.join("\n");
            (if joined.is_empty() { None } else { Some(joined) }, entry.steps)
        }
        None => (None, 0),
    };
    StageView {
        id: id.to_owned(),
        status: state.map_or(StageStatus::Pending, |state| state.status),
        note: state.and_then(|state| state.note.clone()),
        report: clip(state.map_or("", |state| state.report.as_str()), VIEW_REPORT_MAX),
        items: state.map(|state| state.items.clone()).unwrap_or_default(),
        quiet: def.and_then(|def| def.stages.iter().find(|stage| stage.id == id)).is_some_and(|stage| stage.quiet),
        ms: state.and_then(|state| state.ms).unwrap_or(0),
        turns: state.and_then(|state| state.turns).unwrap_or(0),
        cost: state.and_then(|state| state.cost).unwrap_or(0.0),
        activity,
        steps,
    }
}

fn edit_path(def: Option<&PipelineDef>, stage_id: &str) -> Option<(String, String)> {
    let path = def?.stages.iter().find(|stage| stage.id == stage_id)?.confirm.as_ref()?.edit.clone()?;
    let mut parts = path.split('.');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(from), Some(key), None) if !from.is_empty() && !key.is_empty() => Some((from.to_owned(), key.to_owned())),
        _ => None,
    }
}

fn edited_list(run: &RunState, def: Option<&PipelineDef>, stage_id: &str) -> Option<(String, String, Vec<Value>)> {
    let (from, key) = edit_path(def, stage_id)?;
    let list = run.stages.get(&from)?.result.as_ref()?.get(&key)?.as_array()?.clone();
    Some((from, key, list))
}

fn posted_comments(run: &RunState, def: Option<&PipelineDef>) -> Option<Vec<PostedEntry>> {
    let mut out = Vec::new();
    for stage in def.map(|def| def.stages.as_slice()).unwrap_or_default() {
        let Some(state) = run.stages.get(&stage.id) else { continue };
        if !stage.confirm.as_ref().is_some_and(|confirm| confirm.edit.is_some() && confirm.purpose != crate::definition::ConfirmPurpose::Fix) {
            continue;
        }
        if state.confirmed != Some(true) || !matches!(state.status, StageStatus::Done | StageStatus::Failed) {
            continue;
        }
        let results: Vec<Value> = state.result.as_ref().and_then(|result| result.get("results")).and_then(Value::as_array).cloned().unwrap_or_default();
        for comment in edited_list(run, def, &stage.id).map(|(_, _, list)| list).unwrap_or_default() {
            let id = comment.get("id");
            let result = results.iter().find(|entry| entry.is_object() && entry.get("id") == id);
            out.push(PostedEntry {
                draft: draft(&comment),
                result: result.map(|entry| PostedComment {
                    ok: entry.get("ok") == Some(&Value::Bool(true)),
                    url: entry.get("url").and_then(Value::as_str).map(str::to_owned),
                    error: entry.get("error").and_then(Value::as_str).map(str::to_owned),
                    duplicate: entry.get("duplicate").and_then(Value::as_str).map(str::to_owned),
                }),
            });
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

pub(crate) fn build_view(st: &State, run: &RunState) -> RunView {
    let def = run.def.as_ref().or_else(|| st.defs.get(&run.pipeline));
    let ids: Vec<String> = def.map_or_else(|| run.stages.keys().cloned().collect(), |def| def.stages.iter().map(|stage| stage.id.clone()).collect());
    let live = st.live.get(&run.id);
    RunView {
        id: run.id.clone(),
        pipeline: run.pipeline.clone(),
        title: run.title.clone(),
        project_path: run.project_path.clone(),
        chat_id: run.chat_id.clone(),
        scope: run.scope.clone(),
        repos: run.scope.clone(),
        chat_title: chat_title(&run.title, &run.inputs),
        ended_at: if run.status.is_ended() { Some(run.ended_at.unwrap_or(run.updated_at)) } else { None },
        inputs: run.inputs.clone(),
        status: run.status,
        stages: ids.iter().map(|id| view_stage(def, run.stages.get(id), id, live.and_then(|stages| stages.get(id)))).collect(),
        waiting: run.waiting.clone(),
        posted: posted_comments(run, def),
        branch: run.branch.as_ref().map(|branch| branch.name.clone()),
        target: run.branch.as_ref().and_then(|branch| branch.from.clone()),
        error: run.error.clone(),
        steer: run.steer.clone(),
        created_at: run.created_at,
        updated_at: run.updated_at,
    }
}

impl PipelineEngine {
    /// An engine over its executors and callbacks, with the runs saved earlier; a run that was running when the app
    /// closed waits for the user to run its stage again.
    pub fn new(executors: Arc<dyn Executors>, save: SaveFn, emit: EmitFn, ended: EndedFn, saved: Vec<RunState>) -> Self {
        Self::with_activity_interval(executors, save, emit, ended, saved, Duration::from_millis(ACTIVITY_EMIT_MS))
    }

    /// Like [`PipelineEngine::new`], with the interval a running stage's activity is shown at most once per.
    pub fn with_activity_interval(executors: Arc<dyn Executors>, save: SaveFn, emit: EmitFn, ended: EndedFn, saved: Vec<RunState>, activity_interval: Duration) -> Self {
        let mut runs = HashMap::new();
        for mut run in saved {
            if run.status == RunStatus::Running {
                let stage = run.stages.iter().find(|(_, state)| state.status == StageStatus::Running).map(|(id, _)| id.clone());
                run.status = RunStatus::Waiting;
                run.waiting = Some(RunWaiting::Failed { stage_id: stage.clone().unwrap_or_default(), text: "CuciCode closed while this ran. Run the stage again?".to_owned() });
                if let Some(state) = stage.and_then(|stage| run.stages.get_mut(&stage)) {
                    state.status = StageStatus::Waiting;
                }
            }
            runs.insert(run.id.clone(), run);
        }
        let state = State {
            runs,
            defs: HashMap::new(),
            active: HashSet::new(),
            rerun: HashSet::new(),
            on_branch: HashSet::new(),
            controllers: HashMap::new(),
            live: HashMap::new(),
            live_timers: HashSet::new(),
            gates: HashMap::new(),
            pickups: HashMap::new(),
        };
        Self { inner: Arc::new(Inner { executors, save, emit, ended, activity_interval, state: Mutex::new(state) }) }
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, State> {
        self.inner.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn x(&self) -> &dyn Executors {
        self.inner.executors.as_ref()
    }

    /// Whether no run's stages are being worked through right now (runs may still wait for the user).
    pub fn is_idle(&self) -> bool {
        self.lock().active.is_empty()
    }

    /// The pipelines runs can start from; a run in progress keeps the stages it started with.
    pub fn set_defs(&self, defs: Vec<PipelineDef>) {
        self.lock().defs = defs.into_iter().map(|def| (def.name.clone(), def)).collect();
    }

    /// Every run, newest first.
    pub fn list(&self) -> Vec<RunView> {
        let st = self.lock();
        let mut runs: Vec<&RunState> = st.runs.values().collect();
        runs.sort_by_key(|run| std::cmp::Reverse(run.created_at));
        runs.into_iter().map(|run| build_view(&st, run)).collect()
    }

    /// One run as the UI shows it.
    pub fn find(&self, run_id: &str) -> AppResult<RunView> {
        let st = self.lock();
        st.runs.get(run_id).map(|run| build_view(&st, run)).ok_or_else(|| AppError::Invalid("No such run.".to_owned()))
    }

    /// The view of a run state.
    pub fn view(&self, run: &RunState) -> RunView {
        build_view(&self.lock(), run)
    }

    /// A chat's runs, latest first; with an id, only that one.
    pub fn chat_runs(&self, chat_id: &str, run_id: Option<&str>) -> Vec<RunView> {
        let mut runs: Vec<RunView> = self.list().into_iter().filter(|run| run.chat_id == chat_id && run_id.is_none_or(|id| run.id == id)).collect();
        runs.sort_by_key(|run| std::cmp::Reverse(run.updated_at));
        runs
    }

    /// The repos running or waiting runs work in, with the title of the run.
    pub fn busy_repos(&self) -> HashMap<String, String> {
        let st = self.lock();
        let mut busy = HashMap::new();
        for run in st.runs.values().filter(|run| matches!(run.status, RunStatus::Running | RunStatus::Waiting)) {
            for repo in &run.scope {
                busy.insert(repo.clone(), run.title.clone());
            }
        }
        busy
    }

    pub(crate) fn snapshot(&self, run_id: &str) -> AppResult<RunState> {
        self.lock().runs.get(run_id).cloned().ok_or_else(|| AppError::Invalid("No such run.".to_owned()))
    }

    pub(crate) fn edit<R>(&self, run_id: &str, change: impl FnOnce(&mut RunState) -> R) -> Option<R> {
        self.lock().runs.get_mut(run_id).map(change)
    }

    pub(crate) fn edit_stage<R>(&self, run_id: &str, stage_id: &str, change: impl FnOnce(&mut StageState) -> R) -> Option<R> {
        self.edit(run_id, |run| change(run.stages.entry(stage_id.to_owned()).or_insert_with(StageState::blank)))
    }

    pub(crate) fn run_status(&self, run_id: &str) -> Option<RunStatus> {
        self.lock().runs.get(run_id).map(|run| run.status)
    }

    pub(crate) fn changed(&self, run_id: &str) {
        let (runs, view) = {
            let mut st = self.lock();
            let Some(run) = st.runs.get_mut(run_id) else { return };
            run.updated_at = now_ms();
            let view = st.runs.get(run_id).map(|run| build_view(&st, run));
            (st.runs.values().cloned().collect::<Vec<_>>(), view)
        };
        (self.inner.save)(&runs);
        if let Some(view) = view {
            (self.inner.emit)(view);
        }
    }

    fn refuse_busy(&self, scope: &[String], verb: &str) -> AppResult<()> {
        let busy = self.busy_repos();
        match scope.iter().find(|repo| busy.contains_key(*repo)) {
            Some(clash) => invalid(format!("\"{}\" {verb} in {}. Finish or stop it first.", busy.get(clash).cloned().unwrap_or_default(), crate::repos::base_name(clash))),
            None => Ok(()),
        }
    }

    /// Starts a run of a pipeline; its stages go on in the background.
    pub fn start(&self, request: StartRequest) -> AppResult<RunState> {
        self.start_with_model(request, None)
    }

    /// Starts a run whose agent stages all use `model` (its provider and, when given, its model).
    pub fn start_with_model(&self, request: StartRequest, model: Option<ModelPick>) -> AppResult<RunState> {
        let def = self.lock().defs.get(&request.pipeline).cloned().ok_or_else(|| AppError::Invalid(format!("The plugin has no pipeline \"{}\".", request.pipeline)))?;
        for input in &def.inputs {
            let given = request.inputs.get(&input.name).map(js_string).unwrap_or_default();
            if input.required && given.trim().is_empty() {
                return invalid(format!("{} needs {}.", def.title, input.label));
            }
        }
        self.refuse_busy(&request.scope, "is still running")?;
        let now = now_ms();
        let run = RunState {
            id: uuid::Uuid::new_v4().to_string(),
            pipeline: def.name.clone(),
            title: def.title.clone(),
            project_path: request.project_path,
            chat_id: request.chat_id,
            inputs: def.inputs.iter().map(|input| (input.name.clone(), request.inputs.get(&input.name).filter(|value| !value.is_null()).cloned().unwrap_or_else(|| input.default.clone()))).collect(),
            scope: request.scope,
            mode: request.mode,
            status: RunStatus::Running,
            index: 0,
            stages: def.stages.iter().map(|stage| (stage.id.clone(), StageState::blank())).collect(),
            branch: None,
            branched: Vec::new(),
            def: Some(def),
            waiting: None,
            error: None,
            steer: None,
            ended_at: None,
            model,
            created_at: now,
            updated_at: now,
        };
        let id = run.id.clone();
        self.lock().runs.insert(id.clone(), run.clone());
        self.changed(&id);
        self.spawn_loop(&id);
        Ok(run)
    }

    pub(crate) fn spawn_loop(&self, run_id: &str) {
        {
            let mut st = self.lock();
            if !st.active.insert(run_id.to_owned()) {
                st.rerun.insert(run_id.to_owned());
                return;
            }
        }
        let engine = self.clone();
        let id = run_id.to_owned();
        tokio::spawn(async move { engine.run_loop(&id).await });
    }

    /// Answers what a run waits for.
    pub fn answer(&self, run_id: &str, answer: RunAnswer) -> AppResult<()> {
        let (title, waiting) = {
            let mut st = self.lock();
            let run = st.runs.get_mut(run_id).ok_or_else(|| AppError::Invalid("No such run.".to_owned()))?;
            match run.waiting.clone() {
                Some(waiting) if waiting.kind() == answer.kind() => {
                    run.waiting = None;
                    (run.title.clone(), waiting)
                }
                _ => return invalid("The run is not waiting for that."),
            }
        };
        let stage_id = waiting.stage_id().to_owned();
        let has_state = self.snapshot(run_id)?.stages.contains_key(&stage_id);
        if let RunAnswer::Gate { approve: false } = answer {
            self.finish(run_id, RunStatus::Stopped, &format!("{title} stopped: you didn't approve {stage_id}."));
            return Ok(());
        }
        let declined = match &answer {
            RunAnswer::Confirm { yes } => !yes,
            RunAnswer::Edit { comments } => comments.as_ref().is_none_or(Vec::is_empty),
            _ => false,
        };
        if declined {
            let skippable = matches!(&waiting, RunWaiting::Confirm { skippable: Some(true), .. } | RunWaiting::Edit { skippable: Some(true), .. });
            if !skippable || !has_state {
                self.finish(run_id, RunStatus::Stopped, &format!("{title} stopped before {stage_id}."));
                return Ok(());
            }
            let note = if matches!(answer, RunAnswer::Edit { .. }) { "skipped: nothing sent" } else { "skipped: you said no" };
            self.edit_stage(run_id, &stage_id, |state| {
                state.status = StageStatus::Skipped;
                state.note = Some(note.to_owned());
            });
        } else if let RunAnswer::Edit { comments: Some(comments) } = &answer {
            self.keep_edits(run_id, &stage_id, comments);
        }
        if let RunAnswer::Failed { action: crate::protocol::FailedAction::Stop } = answer {
            self.finish(run_id, RunStatus::Stopped, &format!("{title} stopped at {stage_id}."));
            return Ok(());
        }
        if has_state && !declined {
            self.edit_stage(run_id, &stage_id, |state| apply_answer(state, &answer));
        }
        self.edit(run_id, |run| run.status = RunStatus::Running);
        self.changed(run_id);
        self.spawn_loop(run_id);
        Ok(())
    }

    /// Picks a failed or stopped run up again at the stage it ended on; finished stages are not repeated, and stages the
    /// plugin added since are run when reached. `instructions` go once to the next agent stage or fix round.
    pub fn resume(&self, run_id: &str, instructions: &str) -> AppResult<RunState> {
        let run = self.snapshot(run_id)?;
        if !matches!(run.status, RunStatus::Failed | RunStatus::Stopped) {
            return invalid(format!("{} is {}; only a failed or stopped run can be resumed.", run.title, run.status.as_str()));
        }
        let Some(def) = self.lock().defs.get(&run.pipeline).cloned() else {
            return invalid(format!("The plugin no longer has the pipeline \"{}\".", run.pipeline));
        };
        let ran = run.def.clone().unwrap_or_else(|| def.clone());
        self.refuse_busy(&run.scope, "is running")?;
        let ended_on = ran.stages.get(run.index).map(|stage| stage.id.clone());
        self.edit(run_id, |run| {
            for stage in &def.stages {
                run.stages.entry(stage.id.clone()).or_insert_with(StageState::blank);
            }
            let at = def.stages.iter().position(|stage| {
                let status = run.stages.get(&stage.id).map(|state| state.status);
                if Some(&stage.id) == ended_on.as_ref() {
                    status != Some(StageStatus::Done)
                } else {
                    status != Some(StageStatus::Done) && status != Some(StageStatus::Skipped)
                }
            });
            run.index = at.unwrap_or(def.stages.len());
            run.def = Some(def.clone());
            if let Some(state) = at.and_then(|at| def.stages.get(at)).and_then(|stage| run.stages.get_mut(&stage.id)) {
                state.status = StageStatus::Pending;
                state.note = None;
                state.items = Vec::new();
                state.confirmed = None;
            }
            if !instructions.trim().is_empty() {
                run.steer = Some(instructions.trim().to_owned());
            }
            run.status = RunStatus::Running;
            run.waiting = None;
            run.error = None;
            run.ended_at = None;
        });
        self.forget_branch_checks(run_id);
        self.changed(run_id);
        self.spawn_loop(run_id);
        self.snapshot(run_id)
    }

    /// Runs the stage a run is paused on (it failed) again, with instructions for its agents.
    pub fn retry(&self, run_id: &str, instructions: &str) -> AppResult<()> {
        let run = self.snapshot(run_id)?;
        if !matches!(run.waiting, Some(RunWaiting::Failed { .. })) {
            return invalid(format!("{} isn't paused on a failed stage.", run.title));
        }
        if !instructions.trim().is_empty() {
            self.edit(run_id, |run| run.steer = Some(instructions.trim().to_owned()));
        }
        self.forget_branch_checks(run_id);
        self.answer(run_id, RunAnswer::Failed { action: crate::protocol::FailedAction::Retry })
    }

    /// The run as text for the chat's agent: each stage, what it waits for, and why a stage failed.
    pub fn describe(&self, run_id: &str) -> AppResult<String> {
        let run = self.snapshot(run_id)?;
        let view = self.view(&run);
        let branch = run.branch.as_ref().map(|branch| format!(", on branch {}", branch.name)).unwrap_or_default();
        let mut out = vec![format!("{} (run {}): {}{branch}.", run.title, run.id, view.status.as_str())];
        let inputs: Vec<String> = run.inputs.iter().filter(|(_, value)| !js_string(value).is_empty()).map(|(key, value)| format!("{key}={}", clip(&js_string(value), STATUS_INPUT_MAX))).collect();
        if !inputs.is_empty() {
            out.push(format!("Inputs: {}", inputs.join("; ")));
        }
        if let Some(pick) = &run.model {
            out.push(format!("Model: {} on {}", pick.model.as_deref().unwrap_or("each stage's own"), pick.provider));
        }
        out.push("Stages:".to_owned());
        for stage in &view.stages {
            let items =
                if stage.items.len() > 1 { format!(" [{}]", stage.items.iter().map(|item| format!("{} {}", item.key, item.status.as_str())).collect::<Vec<_>>().join(", ")) } else { String::new() };
            let turns = if stage.turns > 0 { format!(", {} turns", stage.turns) } else { String::new() };
            let time = if stage.ms > 0 { format!(" ({}{turns})", duration_text(stage.ms)) } else { String::new() };
            let note = stage.note.as_ref().filter(|note| !note.is_empty()).map(|note| format!("\n  note: {}", note.replace('\n', "\n  "))).unwrap_or_default();
            out.push(format!("- {}: {}{time}{items}{note}", stage.id, stage.status.as_str()));
        }
        match &run.waiting {
            Some(RunWaiting::Failed { text, .. }) => out.push(format!("Paused: {text}\nIt waits for Retry, Skip or Stop on its card, or resume_pipeline with instructions.")),
            Some(RunWaiting::Gate { stage_id, .. }) => out.push(format!("Waiting for the user to approve {stage_id} on its card.")),
            Some(other) => out.push(format!("Waiting for the user's answer on {}, on its card.", other.stage_id())),
            None => {}
        }
        if let Some(error) = &run.error {
            out.push(format!("Error: {error}"));
        }
        if let Some(steer) = run.steer.as_ref().filter(|steer| !steer.is_empty()) {
            out.push(format!("Instructions waiting for the next agent: {steer}"));
        }
        for stage in &view.stages {
            let report = run.stages.get(&stage.id).map(|state| state.report.trim().to_owned()).unwrap_or_default();
            let paused_here = matches!(&run.waiting, Some(RunWaiting::Failed { stage_id, .. }) if *stage_id == stage.id);
            if !report.is_empty() && (stage.status == StageStatus::Failed || paused_here) {
                out.push(format!("{}'s report:\n{}", stage.id, tail(&report, STATUS_REPORT_MAX)));
            }
        }
        Ok(out.join("\n"))
    }

    /// The run as [`PipelineEngine::describe`] gives it, followed by the reports of the stages that finished, so a chat
    /// about the run knows what its agents did.
    pub fn brief(&self, run_id: &str) -> AppResult<String> {
        let run = self.snapshot(run_id)?;
        let mut out = vec![self.describe(run_id)?];
        for stage in self.view(&run).stages.iter().filter(|stage| stage.status == StageStatus::Done) {
            let report = run.stages.get(&stage.id).map(|state| state.report.trim()).unwrap_or_default();
            if !report.is_empty() {
                out.push(format!("{}'s report:\n{}", stage.id, tail(report, STATUS_REPORT_MAX)));
            }
        }
        Ok(out.join("\n"))
    }

    /// Stops a running or waiting run.
    pub fn stop(&self, run_id: &str) -> AppResult<()> {
        let run = self.snapshot(run_id)?;
        if matches!(run.status, RunStatus::Running | RunStatus::Waiting) {
            self.finish(run_id, RunStatus::Stopped, &format!("{} stopped.", run.title));
        }
        Ok(())
    }

    /// Forgets a run that has ended.
    pub fn dismiss(&self, run_id: &str) -> AppResult<()> {
        let run = self.snapshot(run_id)?;
        if matches!(run.status, RunStatus::Running | RunStatus::Waiting) {
            return invalid("Stop the run before removing it.");
        }
        let runs = {
            let mut st = self.lock();
            st.runs.remove(run_id);
            st.runs.values().cloned().collect::<Vec<_>>()
        };
        (self.inner.save)(&runs);
        Ok(())
    }

    fn def_of(&self, run_id: &str) -> Option<PipelineDef> {
        let mut st = self.lock();
        let run = st.runs.get(run_id)?;
        if let Some(def) = &run.def {
            return Some(def.clone());
        }
        let def = st.defs.get(&run.pipeline)?.clone();
        let run = st.runs.get_mut(run_id)?;
        for stage in &def.stages {
            run.stages.entry(stage.id.clone()).or_insert_with(StageState::blank);
        }
        let at = def.stages.iter().position(|stage| !matches!(run.stages.get(&stage.id).map(|state| state.status), Some(StageStatus::Done | StageStatus::Skipped)));
        run.index = at.unwrap_or(def.stages.len());
        run.def = Some(def.clone());
        Some(def)
    }

    async fn run_loop(&self, run_id: &str) {
        loop {
            if let Err(error) = self.work_through(run_id).await {
                let title = self.snapshot(run_id).map(|run| run.title).unwrap_or_default();
                self.finish(run_id, RunStatus::Failed, &format!("{title} failed: {error}"));
            }
            let mut st = self.lock();
            if st.rerun.remove(run_id) {
                continue;
            }
            st.active.remove(run_id);
            return;
        }
    }

    async fn work_through(&self, run_id: &str) -> AppResult<()> {
        let Some(def) = self.def_of(run_id) else {
            let run = self.snapshot(run_id)?;
            self.finish(run_id, RunStatus::Failed, &format!("The plugin no longer has the pipeline \"{}\".", run.pipeline));
            return Ok(());
        };
        loop {
            let (status, index) = {
                let run = self.snapshot(run_id)?;
                (run.status, run.index)
            };
            if status != RunStatus::Running || index >= def.stages.len() {
                break;
            }
            let stage = def.stages[index].clone();
            let state_status = self.lock().runs.get(run_id).and_then(|run| run.stages.get(&stage.id)).map(|state| state.status);
            if matches!(state_status, None | Some(StageStatus::Done | StageStatus::Skipped)) {
                self.edit(run_id, |run| run.index += 1);
                continue;
            }
            let outcome = self.timed_stage(run_id, &def, &stage).await;
            if self.run_status(run_id) != Some(RunStatus::Running) || outcome == Outcome::Wait {
                return Ok(());
            }
            self.edit(run_id, |run| run.index += 1);
            self.changed(run_id);
        }
        if self.run_status(run_id) == Some(RunStatus::Running) {
            let run = self.snapshot(run_id)?;
            let text = self.done_text(&run, &def);
            self.finish(run_id, RunStatus::Done, &text);
        }
        Ok(())
    }

    async fn timed_stage(&self, run_id: &str, def: &PipelineDef, stage: &Stage) -> Outcome {
        let started = Instant::now();
        let outcome = match self.run_stage(run_id, def, stage).await {
            Ok(outcome) => outcome,
            Err(error) => {
                if self.run_status(run_id) != Some(RunStatus::Running) {
                    Outcome::Wait
                } else {
                    let message = error.to_string();
                    self.edit_stage(run_id, &stage.id, |state| {
                        for item in state.items.iter_mut().filter(|item| item.status == StageStatus::Running) {
                            item.status = StageStatus::Failed;
                        }
                        state.note = Some(message.clone());
                    });
                    self.wait(run_id, &stage.id, RunWaiting::Failed { stage_id: stage.id.clone(), text: format!("{}: {message}", stage.id) })
                }
            }
        };
        let elapsed = u64::try_from(started.elapsed().as_millis()).unwrap_or(0);
        self.edit_stage(run_id, &stage.id, |state| state.ms = Some(state.ms.unwrap_or(0) + elapsed));
        if let Some(stages) = self.lock().live.get_mut(run_id) {
            stages.remove(&stage.id);
        }
        outcome
    }

    pub(crate) fn scope(&self, run_id: &str, def: &PipelineDef, component: Option<&crate::review::Component>) -> TemplateScope {
        let st = self.lock();
        let Some(run) = st.runs.get(run_id) else { return TemplateScope::default() };
        TemplateScope {
            inputs: run.inputs.clone(),
            stages: def
                .stages
                .iter()
                .map(|stage| {
                    let state = run.stages.get(&stage.id);
                    (stage.id.clone(), StageResult { report: Some(state.map(|state| state.report.clone()).unwrap_or_default()), result: state.and_then(|state| state.result.clone()) })
                })
                .collect(),
            component: component.and_then(|component| serde_json::to_value(component).ok()),
            summary: None,
        }
    }

    pub(crate) fn skip(&self, run_id: &str, stage_id: &str, note: String) -> Outcome {
        self.edit_stage(run_id, stage_id, |state| {
            state.status = StageStatus::Skipped;
            state.note = Some(note);
        });
        self.changed(run_id);
        Outcome::Next
    }

    pub(crate) fn wait(&self, run_id: &str, stage_id: &str, waiting: RunWaiting) -> Outcome {
        self.edit_stage(run_id, stage_id, |state| state.status = StageStatus::Waiting);
        self.edit(run_id, |run| {
            run.status = RunStatus::Waiting;
            run.waiting = Some(waiting);
        });
        self.changed(run_id);
        Outcome::Wait
    }

    pub(crate) fn finish(&self, run_id: &str, status: RunStatus, text: &str) {
        let finished = {
            let mut st = self.lock();
            if let Some(controller) = st.controllers.remove(run_id) {
                controller.stop();
            }
            st.live.remove(run_id);
            st.live_timers.remove(run_id);
            for repo in st.runs.get(run_id).map(|run| run.scope.clone()).unwrap_or_default() {
                st.on_branch.remove(&format!("{run_id}\n{repo}"));
            }
            let Some(run) = st.runs.get_mut(run_id) else { return };
            run.status = status;
            run.waiting = None;
            run.ended_at = Some(now_ms());
            if status == RunStatus::Failed {
                run.error = Some(text.to_owned());
            }
            for state in run.stages.values_mut().filter(|state| matches!(state.status, StageStatus::Running | StageStatus::Waiting)) {
                state.status = if status == RunStatus::Stopped { StageStatus::Skipped } else { StageStatus::Failed };
            }
            run.clone()
        };
        self.changed(run_id);
        let run = self.snapshot(run_id).unwrap_or(finished);
        (self.inner.ended)(&run, text);
    }

    pub(crate) fn forget_branch_checks(&self, run_id: &str) {
        let mut st = self.lock();
        for repo in st.runs.get(run_id).map(|run| run.scope.clone()).unwrap_or_default() {
            st.on_branch.remove(&format!("{run_id}\n{repo}"));
        }
    }

    /// The signal that stops the run's running sessions and scripts.
    pub(crate) fn signal(&self, run_id: &str) -> StopSignal {
        let mut st = self.lock();
        let handle = st.controllers.get(run_id).filter(|handle| !handle.is_stopped()).cloned().unwrap_or_else(StopHandle::new);
        st.controllers.insert(run_id.to_owned(), handle.clone());
        handle.signal()
    }

    pub(crate) fn gate(&self, key: &str) -> Arc<tokio::sync::Mutex<()>> {
        Arc::clone(self.lock().gates.entry(key.to_owned()).or_default())
    }

    /// Notes an agent's tool call on the stage running now and shows it, at most once per activity interval per run.
    pub(crate) fn activity(&self, run_id: &str, fallback: &str, who: &str, line: &str) {
        let interval = self.inner.activity_interval;
        {
            let mut st = self.lock();
            let Some(run) = st.runs.get(run_id).filter(|run| run.status == RunStatus::Running) else { return };
            let stage_id = run.def.as_ref().and_then(|def| def.stages.get(run.index)).map_or_else(|| fallback.to_owned(), |stage| stage.id.clone());
            let entry = st.live.entry(run_id.to_owned()).or_default().entry(stage_id).or_insert_with(|| Live { lines: Vec::new(), steps: 0 });
            match entry.lines.iter_mut().find(|(name, _)| name == who) {
                Some(existing) => existing.1 = line.to_owned(),
                None => entry.lines.push((who.to_owned(), line.to_owned())),
            }
            entry.steps += 1;
            if !st.live_timers.insert(run_id.to_owned()) {
                return;
            }
        }
        let engine = self.clone();
        let id = run_id.to_owned();
        tokio::spawn(async move {
            tokio::time::sleep(interval).await;
            let view = {
                let mut st = engine.lock();
                st.live_timers.remove(&id);
                st.runs.get(&id).map(|run| build_view(&st, run))
            };
            if let Some(view) = view {
                (engine.inner.emit)(view);
            }
        });
    }

    /// Turns and cost count where the time goes: on the stage running now (verify, for a fix round).
    pub(crate) fn count(&self, run_id: &str, fallback: &str, turns: u64, cost: f64) {
        self.edit(run_id, |run| {
            let owner = run.def.as_ref().and_then(|def| def.stages.get(run.index)).map_or_else(|| fallback.to_owned(), |stage| stage.id.clone());
            if let Some(state) = run.stages.get_mut(&owner) {
                state.turns = Some(state.turns.unwrap_or(0) + turns);
                state.cost = Some(state.cost.unwrap_or(0.0) + cost);
            }
        });
    }

    /// The chat's instructions, once, for the agents starting now; with them an agent that ran before continues its own session.
    pub(crate) fn take_steer(&self, run_id: &str) -> String {
        let text = self.edit(run_id, |run| run.steer.take()).flatten().map(|steer| steer.trim().to_owned()).unwrap_or_default();
        if text.is_empty() {
            return String::new();
        }
        self.changed(run_id);
        format!("The developer's instructions for this:\n{text}")
    }

    fn keep_edits(&self, run_id: &str, stage_id: &str, edits: &[crate::protocol::CommentEdit]) {
        self.edit(run_id, |run| {
            let def = run.def.clone();
            let Some((from, key, list)) = edited_list(run, def.as_ref(), stage_id) else { return };
            let kept: Vec<Value> = list
                .into_iter()
                .filter_map(|comment| {
                    let edit = edits.iter().find(|edit| Some(edit.id.as_str()) == comment.get("id").and_then(Value::as_str))?;
                    let mut comment = comment;
                    if let Some(record) = comment.as_object_mut() {
                        record.insert("text".to_owned(), Value::String(edit.text.trim().to_owned()));
                        record.insert("blocking".to_owned(), Value::Bool(edit.blocking));
                    }
                    Some(comment)
                })
                .collect();
            if let Some(result) = run.stages.get_mut(&from).and_then(|state| state.result.as_mut()) {
                result.insert(key, Value::Array(kept));
            }
        });
    }

    /// The comments the posting stage was handed, for tests and cards.
    pub fn edited_comments(&self, run_id: &str, stage_id: &str) -> Vec<Value> {
        let st = self.lock();
        st.runs.get(run_id).and_then(|run| edited_list(run, run.def.as_ref().or_else(|| st.defs.get(&run.pipeline)), stage_id)).map(|(_, _, list)| list).unwrap_or_default()
    }

    pub(crate) fn env(&self, run_id: &str) -> std::collections::BTreeMap<String, String> {
        let run = self.snapshot(run_id).ok();
        let mut env = std::collections::BTreeMap::new();
        if let Some(run) = run {
            env.insert("ORCH_REPOS".to_owned(), serde_json::to_string(&run.scope).unwrap_or_else(|_| "[]".to_owned()));
            if let Some(from) = run.branch.as_ref().and_then(|branch| branch.from.clone()).filter(|from| !from.is_empty()) {
                env.insert("ORCH_BASE".to_owned(), from);
            }
        }
        env
    }

    /// The PR description, built from the stage reports in plain code: the ticket and its title, a link to the ticket
    /// when an input holds one, and the first sentence of each stage's report, short enough to read at a glance.
    pub fn summary(&self, run: &RunState, def: &PipelineDef) -> String {
        let ticket = run.inputs.get("ticket").map(js_string).filter(|ticket| !ticket.is_empty());
        let plan_title = run.stages.get("plan").and_then(|state| state.result.as_ref()).and_then(|result| result.get("title")).map(js_string).filter(|title| !title.is_empty());
        let heading = match (&ticket, plan_title) {
            (Some(ticket), Some(title)) => format!("{ticket}: {title}"),
            (None, Some(title)) => title,
            _ => run.title.clone(),
        };
        let mut lines = vec![format!("**{heading}**")];
        if let Some(link) = ticket.as_deref().and_then(|ticket| ticket_link(run, ticket)) {
            lines.push(format!("Ticket: {link}"));
        }
        lines.push(String::new());
        let points = def.stages.iter().filter_map(|stage| {
            let state = run.stages.get(&stage.id)?;
            let shown = state.status == StageStatus::Done
                && !state.report.trim().is_empty()
                && !matches!(stage.kind, StageKind::Branch { .. } | StageKind::Ask { .. } | StageKind::SyncBase { .. })
                && !stage.quiet;
            (shown && !SUMMARY_SKIPPED_STAGES.contains(&stage.id.as_str())).then(|| format!("- **{}**: {}", stage.id, first_sentence(&state.report)))
        });
        lines.extend(points.take(SUMMARY_POINTS_MAX));
        lines.join("\n")
    }

    fn done_text(&self, run: &RunState, def: &PipelineDef) -> String {
        let chosen = def.report.as_ref().and_then(|report| run.stages.get(report)).filter(|state| !state.report.trim().is_empty());
        if let Some(chosen) = chosen {
            return format!("{} finished.\n\n{}", run.title, tail(&chosen.report, REPORT_MAX));
        }
        let last_report =
            def.stages.iter().rev().find_map(|stage| run.stages.get(&stage.id).filter(|state| state.status == StageStatus::Done && !state.report.trim().is_empty())).map(|state| state.report.clone());
        let on = run.branch.as_ref().map(|branch| format!(" on {}", branch.name)).unwrap_or_default();
        let body = last_report.map(|report| format!("\n\n{}", tail(&report, 1500))).unwrap_or_default();
        format!("{} finished{on}.{body}", run.title)
    }
}

fn apply_answer(state: &mut StageState, answer: &RunAnswer) {
    match answer {
        RunAnswer::Gate { .. } => state.approved = Some(true),
        RunAnswer::Confirm { .. } | RunAnswer::Edit { .. } => state.confirmed = Some(true),
        RunAnswer::Ask { values } => state.answers = Some(values.clone()),
        RunAnswer::Failed { action } => state.status = if *action == crate::protocol::FailedAction::Skip { StageStatus::Skipped } else { StageStatus::Pending },
    }
    if state.status == StageStatus::Waiting {
        state.status = if matches!(answer, RunAnswer::Gate { .. }) { StageStatus::Done } else { StageStatus::Pending };
    }
}

/// An item key and where it stands, for stage items.
pub(crate) fn pending_items(keys: impl IntoIterator<Item = String>) -> Vec<StageItem> {
    keys.into_iter().map(|key| StageItem { key, status: StageStatus::Pending }).collect()
}
