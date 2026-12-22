//! The pipelines' controller: the state of every project's team plugin, runs, tasks and repo chips, the actions the
//! screens take (start, answer, stop, resume), and the events the app turns into tabs and messages.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use cucicode_agent::events::TimelineEvent;
use cucicode_core::settings::cucicode::ModelPick;
use cucicode_orchestration::manifest::{Command, CommandKind};
use cucicode_orchestration::protocol::{RunAnswer, RunView};
use gpui_kit::{AppContext, Context, Entity, EventEmitter, Window};
use serde_json::{json, Value};

use super::form::{FormTarget, StartForm};
use super::host::args_of;
use super::logic::{is_run_chat, needs_form, report_file_name, report_markdown, run_chat_id, run_label, session_text, work_repos, ArgValues};
use super::model::{Loaded, PipelineMessage, PipelineState, ProposalOutcome, ScriptOutput};
use crate::bridge::Bridge;

/// How often the pull requests of the repo chips are read again at most, unless something forces it.
pub const PR_REFRESH_MS: i64 = 30_000;
const NO_PIPELINES: &str = "Pipelines are off: the engine could not start them.";
const NO_PROJECT: &str = "That project is no longer open.";
const NO_PLUGIN: &str = "This project has no team plugin.";
const READING_PLUGIN: &str = "Reading the team plugin";
const READING_TASKS: &str = "Reading the tasks";
const STARTING: &str = "Starting the pipeline";
const ANSWERING: &str = "Answering the run";
const STOPPING: &str = "Stopping the run";
const RESUMING: &str = "Resuming the run";
const DISMISSING: &str = "Removing the run";
const DECIDING: &str = "Answering the proposal";
const EXPORTING: &str = "Saving the report";
const RUNNING_COMMAND: &str = "Running the command";

/// A project the hub knows by its id.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectRef {
    pub id: String,
    pub name: String,
    pub path: String,
}

/// The side panel that is open beside the chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawerTab {
    Pipelines,
    Tasks,
    Inbox,
    Subagents,
}

/// A stage's report shown whole in a large view.
#[derive(Debug, Clone, PartialEq)]
pub struct ReportView {
    pub run: RunView,
    pub stage_id: String,
    pub report: String,
}

/// What covers the screen until the user decides.
pub enum Overlay {
    Form(Entity<StartForm>),
    Report(Box<ReportView>),
}

/// What the hub tells the app to do.
#[derive(Debug, Clone, PartialEq)]
pub enum HubEvent {
    OpenRunChat { project_id: String, chat_id: String, title: String },
    SendMessage { project_id: String, text: String },
    Notice { chat_id: String, event: Box<TimelineEvent> },
    Failed { doing: String, error: String },
    DrawerChanged,
}

/// The pipelines of every project of the app.
pub struct Hub {
    bridge: Rc<Bridge>,
    pub(crate) state: PipelineState,
    projects: BTreeMap<String, ProjectRef>,
    overlay: Option<Overlay>,
    drawer: Option<DrawerTab>,
}

impl EventEmitter<HubEvent> for Hub {}

/// The current time in milliseconds since the epoch, as runs and loads are stamped.
pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
}

fn runs_of(value: &Value) -> Vec<RunView> {
    serde_json::from_value(value.clone()).unwrap_or_default()
}

impl Hub {
    /// A hub over the bridge's pipeline host; it drains the pipeline events for as long as it lives.
    pub fn new(bridge: Rc<Bridge>, cx: &mut Context<Self>) -> Self {
        if let Some(mut events) = bridge.take_pipeline_events() {
            cx.spawn(async move |this, cx| {
                while let Some(message) = events.recv().await {
                    if this.update(cx, |hub, cx| hub.apply(message, cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        Self { bridge, state: PipelineState::default(), projects: BTreeMap::new(), overlay: None, drawer: None }
    }

    /// Whether the engine runs pipelines at all.
    pub fn is_on(&self) -> bool {
        self.bridge.pipelines().is_some()
    }

    /// What the screens know about pipelines.
    pub fn state(&self) -> &PipelineState {
        &self.state
    }

    /// The projects the hub knows, by id.
    pub fn project_refs(&self) -> impl Iterator<Item = &ProjectRef> {
        self.projects.values()
    }

    /// One project by id.
    pub fn project_ref(&self, project_id: &str) -> Option<&ProjectRef> {
        self.projects.get(project_id)
    }

    /// The project's id for a chat id.
    pub fn project_of_chat(&self, chat_id: &str) -> Option<String> {
        super::logic::project_of_chat(self.projects.keys().map(String::as_str), chat_id).map(str::to_owned)
    }

    /// Replaces the project list; data of projects that left is dropped.
    pub fn set_projects(&mut self, list: Vec<ProjectRef>, cx: &mut Context<Self>) {
        self.projects = list.into_iter().map(|project| (project.id.clone(), project)).collect();
        self.state.projects.retain(|id, _| self.projects.contains_key(id));
        cx.notify();
    }

    /// What covers the screen, if anything.
    pub fn overlay(&self) -> Option<&Overlay> {
        self.overlay.as_ref()
    }

    /// Closes the form or the report.
    pub fn close_overlay(&mut self, cx: &mut Context<Self>) {
        if self.overlay.take().is_some() {
            cx.notify();
        }
    }

    /// The open side panel.
    pub fn drawer(&self) -> Option<DrawerTab> {
        self.drawer
    }

    /// Opens a side panel, or closes it when it is open already.
    pub fn toggle_drawer(&mut self, tab: DrawerTab, cx: &mut Context<Self>) {
        self.drawer = if self.drawer == Some(tab) { None } else { Some(tab) };
        cx.emit(HubEvent::DrawerChanged);
        cx.notify();
    }

    fn fail(&mut self, doing: &str, error: String, cx: &mut Context<Self>) {
        log::warn!("{doing} failed: {error}");
        cx.emit(HubEvent::Failed { doing: doing.to_owned(), error });
    }

    fn path_of(&self, project_id: &str) -> Option<String> {
        self.projects.get(project_id).map(|project| project.path.clone())
    }

    fn call(&mut self, doing: &'static str, method: &str, params: Value, cx: &mut Context<Self>, then: impl FnOnce(&mut Self, Value, &mut Context<Self>) + 'static) {
        if !self.is_on() {
            self.fail(doing, NO_PIPELINES.to_owned(), cx);
            return;
        }
        let request = self.bridge.request(method, params);
        cx.spawn(async move |this, cx| {
            let answer = request.await;
            this.update(cx, |hub, cx| match answer {
                Ok(value) => then(hub, value, cx),
                Err(error) => hub.fail(doing, error, cx),
            })
            .ok();
        })
        .detach();
    }

    /// Applies what the orchestrator or a stage told: a run's new view, a proposal, a notice, a question.
    pub fn apply(&mut self, message: PipelineMessage, cx: &mut Context<Self>) {
        match message {
            PipelineMessage::Run(run) => {
                let project = self.project_of_chat(&run.chat_id).or_else(|| self.project_of_path(&run.project_path));
                if let Some(project_id) = project {
                    let change = self.state.put_run(&project_id, *run);
                    if change.ended {
                        self.reload_after_run(&project_id, cx);
                    }
                }
            }
            PipelineMessage::Proposal { chat_id, proposal, outcome } => self.state.put_proposal(&chat_id, proposal, outcome),
            PipelineMessage::Notice { chat_id, event } => cx.emit(HubEvent::Notice { chat_id, event }),
            PipelineMessage::Permission(prompt) => self.state.permissions.push(prompt),
            PipelineMessage::Ask(prompt) => self.state.asks.push(prompt),
            PipelineMessage::CancelPermissions { owner } => self.state.cancel_permissions(&owner),
        }
        cx.notify();
    }

    fn project_of_path(&self, path: &str) -> Option<String> {
        self.projects.values().find(|project| project.path == path).map(|project| project.id.clone())
    }

    fn reload_after_run(&mut self, project_id: &str, cx: &mut Context<Self>) {
        self.load_header(project_id, true, cx);
        if self.state.project(project_id).is_some_and(|project| project.tasks.at.is_some()) {
            self.load_tasks(project_id, cx);
        }
    }

    /// Reads the project's team plugin and its runs, then its repo chips.
    pub fn load(&mut self, project_id: &str, cx: &mut Context<Self>) {
        let (Some(path), Some(host)) = (self.path_of(project_id), self.bridge.pipelines()) else {
            return;
        };
        let id = project_id.to_owned();
        let work = self.bridge.run(async move {
            let overview = host.overview(&path).await?;
            let runs = match &overview {
                Some(_) => runs_of(&host.request("pipeline.list", json!({ "projectPath": path })).await?),
                None => Vec::new(),
            };
            Ok::<_, String>((overview, runs))
        });
        cx.spawn(async move |this, cx| {
            let outcome = work.await.and_then(|loaded| loaded);
            this.update(cx, |hub, cx| {
                match outcome {
                    Ok((overview, runs)) => {
                        let has_plugin = overview.is_some();
                        let project = hub.state.project_mut(&id);
                        project.overview = overview;
                        project.loaded = true;
                        project.runs = runs.into_iter().map(|run| (run.id.clone(), run)).collect();
                        if has_plugin {
                            hub.load_header(&id, false, cx);
                            if hub.drawer == Some(DrawerTab::Tasks) && hub.state.project(&id).is_some_and(|project| project.tasks.at.is_none()) {
                                hub.load_tasks(&id, cx);
                            }
                        }
                    }
                    Err(error) => hub.fail(READING_PLUGIN, error, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Reads each repo's branch and uncommitted changes, and the open pull requests when the plugin declares `prs`.
    pub fn load_header(&mut self, project_id: &str, force: bool, cx: &mut Context<Self>) {
        let (Some(path), Some(host)) = (self.path_of(project_id), self.bridge.pipelines()) else {
            return;
        };
        let Some(project) = self.state.project(project_id) else {
            return;
        };
        let prs = project.overview.as_ref().and_then(|overview| overview.manifest.prs.clone());
        let fresh = project.prs.at.is_some_and(|at| now_ms() - at < PR_REFRESH_MS);
        let read_prs = prs.is_some() && !project.prs.loading && (force || !fresh);
        if read_prs {
            self.state.project_mut(project_id).prs.loading = true;
        }
        let id = project_id.to_owned();
        let work = self.bridge.run(async move {
            let status = host.repo_status(&path).await?;
            let prs = match prs.filter(|_| read_prs) {
                Some(source) => Some(host.json_script(&path, &source.script, &args_of(&source.args)).await),
                None => None,
            };
            Ok::<_, String>((status, prs))
        });
        cx.spawn(async move |this, cx| {
            let outcome = work.await.and_then(|loaded| loaded);
            this.update(cx, |hub, cx| {
                match outcome {
                    Ok((status, prs)) => {
                        let project = hub.state.project_mut(&id);
                        project.repo_status = status;
                        if let Some(answer) = prs {
                            project.prs = match answer {
                                Ok(result) => Loaded { items: super::logic::parse_branch_prs(result.data.as_ref()), error: result.error, loading: false, at: Some(now_ms()) },
                                Err(error) => Loaded { items: Default::default(), error: Some(error), loading: false, at: Some(now_ms()) },
                            };
                        }
                    }
                    Err(error) => {
                        hub.state.project_mut(&id).prs.loading = false;
                        hub.fail(READING_PLUGIN, error, cx);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Reads the tracker's open tasks through the plugin's `tasks` script.
    pub fn load_tasks(&mut self, project_id: &str, cx: &mut Context<Self>) {
        let (Some(path), Some(host)) = (self.path_of(project_id), self.bridge.pipelines()) else {
            return;
        };
        let Some(project) = self.state.project(project_id) else {
            return;
        };
        let Some(source) = project.overview.as_ref().and_then(|overview| overview.manifest.tasks.clone()) else {
            return;
        };
        if project.tasks.loading {
            return;
        }
        self.state.project_mut(project_id).tasks.loading = true;
        let id = project_id.to_owned();
        let work = self.bridge.run(async move { host.json_script(&path, &source.list.script, &args_of(&source.list.args)).await });
        cx.spawn(async move |this, cx| {
            let outcome = work.await.and_then(|loaded| loaded);
            this.update(cx, |hub, cx| {
                let at = Some(now_ms());
                hub.state.project_mut(&id).tasks = match outcome {
                    Ok(result) => Loaded { items: super::logic::parse_tasks(result.data.as_ref()), error: result.error, loading: false, at },
                    Err(error) => {
                        hub.fail(READING_TASKS, error.clone(), cx);
                        Loaded { items: Vec::new(), error: Some(error), loading: false, at }
                    }
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Runs a plugin command from the bar: opens its form when it needs one, else runs it at once.
    pub fn choose_command(&mut self, project_id: &str, command: &Command, window: &mut Window, cx: &mut Context<Self>) {
        let repo_count = self.state.project(project_id).and_then(|project| project.overview.as_ref()).map_or(0, |overview| work_repos(&overview.repos).len());
        if !needs_form(command, repo_count) {
            self.run_command(project_id, command, ArgValues::new(), None, cx);
            return;
        }
        let target = if command.kind == CommandKind::Pipeline {
            FormTarget::Pipeline { pipeline: command.target.clone(), repo: None, proposal_id: None, given: ArgValues::new(), alternatives: Vec::new() }
        } else {
            FormTarget::Command(Box::new(command.clone()))
        };
        self.open_form(project_id, target, window, cx);
    }

    /// Opens the form of a command or a pipeline over the screen.
    pub fn open_form(&mut self, project_id: &str, target: FormTarget, window: &mut Window, cx: &mut Context<Self>) {
        let Some(overview) = self.state.project(project_id).and_then(|project| project.overview.clone()) else {
            self.fail("Opening the form", NO_PLUGIN.to_owned(), cx);
            return;
        };
        let (hub, id) = (cx.entity(), project_id.to_owned());
        let form = cx.new(|cx| StartForm::new(hub, Rc::clone(&self.bridge), id, overview, target, window, cx));
        self.overlay = Some(Overlay::Form(form));
        cx.notify();
    }

    /// Runs a command that was chosen, with the arguments a form collected: a pipeline opens its form, a skill or an
    /// agent sends a message to the chat, a script runs and shows its output.
    pub fn run_command(&mut self, project_id: &str, command: &Command, args: ArgValues, repo: Option<String>, cx: &mut Context<Self>) {
        let Some(overview) = self.state.project(project_id).and_then(|project| project.overview.clone()) else {
            self.fail(RUNNING_COMMAND, NO_PLUGIN.to_owned(), cx);
            return;
        };
        match command.kind {
            CommandKind::Pipeline => self.start_pipeline(project_id, &command.target, args, repo, cx),
            CommandKind::Skill | CommandKind::Agent => cx.emit(HubEvent::SendMessage { project_id: project_id.to_owned(), text: session_text(&overview.plugin_name, command, &args) }),
            CommandKind::Script => self.run_script_command(project_id, command, args, repo, cx),
        }
    }

    fn run_script_command(&mut self, project_id: &str, command: &Command, args: ArgValues, repo: Option<String>, cx: &mut Context<Self>) {
        let (Some(path), Some(host)) = (self.path_of(project_id), self.bridge.pipelines()) else {
            self.fail(RUNNING_COMMAND, NO_PIPELINES.to_owned(), cx);
            return;
        };
        self.state.project_mut(project_id).busy = Some(command.label.clone());
        cx.notify();
        let (id, label, command_id) = (project_id.to_owned(), command.label.clone(), command.id.clone());
        let work = self.bridge.run(async move { host.run_command(&path, &command_id, &args, repo.as_deref()).await });
        cx.spawn(async move |this, cx| {
            let outcome = work.await.and_then(|result| result);
            this.update(cx, |hub, cx| {
                hub.state.project_mut(&id).busy = None;
                match outcome {
                    Ok(result) => {
                        hub.state.project_mut(&id).output = Some(ScriptOutput { command_label: label, result });
                        hub.load(&id, cx);
                    }
                    Err(error) => hub.fail(RUNNING_COMMAND, error, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Closes the script output of a project.
    pub fn clear_output(&mut self, project_id: &str, cx: &mut Context<Self>) {
        self.state.project_mut(project_id).output = None;
        cx.notify();
    }

    /// Starts a pipeline in a chat of its own, named after the run, and opens that chat as a tab.
    pub fn start_pipeline(&mut self, project_id: &str, pipeline: &str, inputs: ArgValues, repo: Option<String>, cx: &mut Context<Self>) {
        self.start_pipeline_with(project_id, pipeline, inputs, repo, None, cx);
    }

    /// Like [`Hub::start_pipeline`], with the provider and model for this run only (`None`: the pipeline's setting).
    pub fn start_pipeline_with(&mut self, project_id: &str, pipeline: &str, inputs: ArgValues, repo: Option<String>, model: Option<ModelPick>, cx: &mut Context<Self>) {
        let Some(path) = self.path_of(project_id) else {
            self.fail(STARTING, NO_PROJECT.to_owned(), cx);
            return;
        };
        let chat_id = run_chat_id(project_id, &uuid::Uuid::new_v4().to_string());
        let mut params = json!({ "projectPath": path, "chatId": chat_id, "pipeline": pipeline, "inputs": inputs });
        if let (Some(object), Some(repo)) = (params.as_object_mut(), repo) {
            object.insert("repo".into(), json!(repo));
        }
        if let (Some(object), Some(model)) = (params.as_object_mut(), model) {
            object.insert("model".into(), json!(model));
        }
        let id = project_id.to_owned();
        self.call(STARTING, "pipeline.start", params, cx, move |hub, value, cx| match serde_json::from_value::<RunView>(value) {
            Ok(run) => {
                hub.state.put_run_reply(&id, run.clone());
                hub.open_run_chat(&id, &run, cx);
                cx.notify();
            }
            Err(error) => hub.fail(STARTING, error.to_string(), cx),
        });
    }

    /// Opens the chat a run belongs to.
    pub fn open_run_chat(&mut self, project_id: &str, run: &RunView, cx: &mut Context<Self>) {
        cx.emit(HubEvent::OpenRunChat { project_id: project_id.to_owned(), chat_id: run.chat_id.clone(), title: if is_run_chat(&run.chat_id) { run_label(run) } else { String::new() } });
    }

    /// Brings the chat that shows something forward: its tab, or the run's chat opened as a tab.
    pub fn focus_chat(&mut self, project_id: &str, chat_id: &str, cx: &mut Context<Self>) {
        let title = self.state.project(project_id).and_then(|project| project.runs.values().find(|run| run.chat_id == chat_id)).filter(|_| is_run_chat(chat_id)).map(run_label).unwrap_or_default();
        cx.emit(HubEvent::OpenRunChat { project_id: project_id.to_owned(), chat_id: chat_id.to_owned(), title });
    }

    /// Starts or declines a pipeline a chat proposed; `inputs` are what the user edited in the form.
    pub fn respond_proposal(&mut self, proposal_id: &str, accept: bool, inputs: Option<ArgValues>, cx: &mut Context<Self>) {
        self.respond_proposal_with(proposal_id, accept, inputs, None, cx);
    }

    /// Like [`Hub::respond_proposal`], with the provider and model for the run only (`None`: the pipeline's setting).
    pub fn respond_proposal_with(&mut self, proposal_id: &str, accept: bool, inputs: Option<ArgValues>, model: Option<ModelPick>, cx: &mut Context<Self>) {
        let Some(chat_id) = self.state.proposals.get(proposal_id).map(|entry| entry.chat_id.clone()) else {
            self.fail(DECIDING, "That proposal is no longer open.".to_owned(), cx);
            return;
        };
        let Some(project_id) = self.project_of_chat(&chat_id) else {
            self.fail(DECIDING, NO_PROJECT.to_owned(), cx);
            return;
        };
        let Some(path) = self.path_of(&project_id) else {
            return;
        };
        let mut params = json!({ "projectPath": path, "proposalId": proposal_id, "accept": accept });
        if let (Some(object), Some(inputs)) = (params.as_object_mut(), inputs) {
            object.insert("inputs".into(), Value::Object(inputs));
        }
        if let (Some(object), Some(model)) = (params.as_object_mut(), model) {
            object.insert("model".into(), json!(model));
        }
        let id = proposal_id.to_owned();
        self.call(DECIDING, "pipeline.proposalRespond", params, cx, move |hub, value, cx| {
            if let Some(entry) = hub.state.proposals.get_mut(&id) {
                entry.outcome = if accept { ProposalOutcome::Started } else { ProposalOutcome::Declined };
            }
            if let Ok(run) = serde_json::from_value::<RunView>(value) {
                hub.state.put_run_reply(&project_id, run);
            }
            cx.notify();
        });
    }

    fn run_call(&mut self, doing: &'static str, method: &str, project_id: &str, extra: Value, cx: &mut Context<Self>) {
        let Some(path) = self.path_of(project_id) else {
            self.fail(doing, NO_PROJECT.to_owned(), cx);
            return;
        };
        let mut params = json!({ "projectPath": path });
        if let (Some(object), Some(fields)) = (params.as_object_mut(), extra.as_object()) {
            object.extend(fields.clone());
        }
        let id = project_id.to_owned();
        self.call(doing, method, params, cx, move |hub, value, cx| {
            if let Ok(run) = serde_json::from_value::<RunView>(value) {
                hub.state.put_run_reply(&id, run);
            }
            cx.notify();
        });
    }

    /// Answers what a run waits for: a gate, a confirmation, a form, comments, or a failed stage.
    pub fn answer(&mut self, project_id: &str, run_id: &str, answer: &RunAnswer, cx: &mut Context<Self>) {
        let value = serde_json::to_value(answer).unwrap_or(Value::Null);
        self.run_call(ANSWERING, "pipeline.answer", project_id, json!({ "runId": run_id, "answer": value }), cx);
    }

    /// Stops a run and everything it started.
    pub fn stop(&mut self, project_id: &str, run_id: &str, cx: &mut Context<Self>) {
        self.run_call(STOPPING, "pipeline.stop", project_id, json!({ "runId": run_id }), cx);
    }

    /// Goes on with a failed or stopped run; the instructions go once to the next agent.
    pub fn resume(&mut self, project_id: &str, run_id: &str, instructions: &str, cx: &mut Context<Self>) {
        let mut extra = json!({ "runId": run_id });
        if let (Some(object), false) = (extra.as_object_mut(), instructions.trim().is_empty()) {
            object.insert("instructions".into(), json!(instructions.trim()));
        }
        self.run_call(RESUMING, "pipeline.resume", project_id, extra, cx);
    }

    /// Forgets a run that has ended.
    pub fn dismiss(&mut self, project_id: &str, run_id: &str, cx: &mut Context<Self>) {
        let (id, run) = (project_id.to_owned(), run_id.to_owned());
        let Some(path) = self.path_of(project_id) else {
            return;
        };
        self.call(DISMISSING, "pipeline.dismiss", json!({ "projectPath": path, "runId": run_id }), cx, move |hub, _, cx| {
            hub.state.remove_run(&id, &run);
            cx.notify();
        });
    }

    /// Shows a stage's report whole in a large view.
    pub fn expand_report(&mut self, run: &RunView, stage_id: &str, report: &str, cx: &mut Context<Self>) {
        self.overlay = Some(Overlay::Report(Box::new(ReportView { run: run.clone(), stage_id: stage_id.to_owned(), report: report.to_owned() })));
        cx.notify();
    }

    /// Saves a stage's report as Markdown where the user picks in a save dialog; nothing happens when the dialog is cancelled.
    pub fn export_report(&mut self, run: &RunView, stage_id: &str, report: &str, cx: &mut Context<Self>) {
        let text = report_markdown(run, stage_id, report);
        let name = report_file_name(run, stage_id);
        let folder = self.project_of_chat(&run.chat_id).and_then(|id| self.path_of(&id)).unwrap_or_default();
        let chosen = cx.prompt_for_new_path(std::path::Path::new(&folder), Some(&name));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            let saved = cx.background_spawn(async move { std::fs::write(path, text) }).await;
            if let Err(error) = saved {
                this.update(cx, |hub, cx| hub.fail(EXPORTING, error.to_string(), cx)).ok();
            }
        })
        .detach();
    }

    /// Answers a stage's permission request.
    pub fn answer_permission(&mut self, id: &str, allow: bool, cx: &mut Context<Self>) {
        if let Some(reply) = self.state.take_permission(id).and_then(|mut prompt| prompt.reply.take().map(|reply| (reply, prompt.input))) {
            let (sender, input) = reply;
            let _ = sender.send(if allow { Ok(input) } else { Err("Denied by the user".to_owned()) });
        }
        cx.notify();
    }

    /// Answers a question the pipeline tools asked in a chat.
    pub fn answer_ask(&mut self, id: &str, yes: bool, cx: &mut Context<Self>) {
        if let Some(reply) = self.state.take_ask(id).and_then(|mut prompt| prompt.reply.take()) {
            let _ = reply.send(yes);
        }
        cx.notify();
    }

    /// Declines the open proposals of a chat that closes.
    pub fn close_chat(&mut self, chat_id: &str, cx: &mut Context<Self>) {
        if let Some(host) = self.bridge.pipelines() {
            host.close_chat(chat_id);
        }
        cx.notify();
    }
}
