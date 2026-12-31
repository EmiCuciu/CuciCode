mod common;
mod pipeline_support;

use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::Ordering;

use common::{close, draw, fake_cli, node_launcher, open, wait_until};
use cucicode_native::bridge::Bridge;
use cucicode_native::chat::{ChatView, Link};
use cucicode_native::pipelines::hub::Overlay;
use cucicode_native::pipelines::logic::is_run_chat;
use cucicode_native::timeline::Row;
use cucicode_native::AppView;
use cucicode_orchestration::protocol::{RunStatus, RunView, RunWaiting};
use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{App, AppContext, ElementId, Entity, TestAppContext, WindowHandle};
use pipeline_support::{fixture, fixture_with, mcp_cli, without_plugin, Fixture, ONBOARDING, PIPELINE, UNONBOARDED_REPO};
use serde_json::json;

const SUBMIT_ATTEMPTS: usize = 3;

struct Rig {
    window: WindowHandle<Root>,
    app: Entity<AppView>,
    chat: Entity<ChatView>,
    fixture: Fixture,
}

fn latest_run(app: &Entity<AppView>, project: &str, cx: &App) -> Option<RunView> {
    app.read(cx).hub().read(cx).state().project(project).and_then(|state| state.runs.values().max_by_key(|run| run.created_at).cloned())
}

impl Rig {
    fn project_id(&self) -> String {
        self.fixture.project.id.clone()
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        draw(cx, self.window);
        draw(cx, self.window);
        cx.update_window(self.window.into(), |_, window, cx| window.click(id, cx)).unwrap();
        cx.run_until_parked();
    }

    fn shows(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> bool {
        draw(cx, self.window);
        draw(cx, self.window);
        cx.update_window(self.window.into(), |_, window, _| window.try_find(id).is_some()).unwrap()
    }

    fn run(&self, cx: &mut TestAppContext) -> Option<RunView> {
        let project = self.project_id();
        cx.read(|cx| latest_run(&self.app, &project, cx))
    }

    fn wait_for_run(&self, cx: &mut TestAppContext, what: &str, check: impl Fn(&RunView) -> bool) -> RunView {
        let project = self.project_id();
        wait_until(cx, what, |cx| latest_run(&self.app, &project, cx).is_some_and(|run| check(&run)));
        self.run(cx).unwrap()
    }

    fn wait_for_gate(&self, cx: &mut TestAppContext) -> RunView {
        self.wait_for_run(cx, "the plan gate", |run| matches!(run.waiting, Some(RunWaiting::Gate { .. })))
    }

    fn command_form_set(&self, cx: &mut TestAppContext, fields: &[(&str, &str)]) {
        let form = cx.read(|cx| match self.app.read(cx).hub().read(cx).overlay() {
            Some(Overlay::Form(form)) => Some(form.clone()),
            _ => None,
        });
        let form = form.expect("a form is open");
        cx.update_window(self.window.into(), |_, window, cx| {
            form.update(cx, |form, cx| {
                for (name, value) in fields {
                    form.set_field(name, value, window, cx);
                }
            })
        })
        .unwrap();
    }

    fn form_is_open(&self, cx: &mut TestAppContext) -> bool {
        cx.read(|cx| matches!(self.app.read(cx).hub().read(cx).overlay(), Some(Overlay::Form(_))))
    }

    fn tab_ids(&self, cx: &mut TestAppContext) -> Vec<String> {
        cx.read(|cx| self.app.read(cx).tabs().iter().map(|tab| tab.chat_id.clone()).collect())
    }

    fn start_ship(&self, cx: &mut TestAppContext) -> RunView {
        self.click(cx, ("command", 0usize));
        assert!(self.form_is_open(cx), "a pipeline command opens its start form");
        self.command_form_set(cx, &[("ticket", "NEX-1"), ("requirement", "Fix the login")]);
        self.click(cx, "form-submit");
        self.wait_for_gate(cx)
    }
}

fn rig_with(cx: &mut TestAppContext, script: &Path, made: Fixture) -> Rig {
    let (bridge, events) = Bridge::with_pipelines(node_launcher(script), Some(made.setup.clone())).unwrap();
    let bridge = Rc::new(bridge);
    let project = made.project.clone();
    let id = project.id.clone();
    let (window, app) = open(cx, move |window, cx| cx.new(|cx| AppView::new(bridge, events, window, cx)));
    cx.update_window(window.into(), |_, window, cx| {
        app.update(cx, |app, cx| {
            app.set_projects(vec![project], window, cx);
            app.select_project(&id, window, cx);
        })
    })
    .unwrap();
    let chat = cx.read(|cx| app.read(cx).chat(&id).cloned()).unwrap();
    wait_until(cx, "the prewarmed chat to open", |cx| chat.read(cx).link() == Link::Open);
    let rig = Rig { window, app, chat, fixture: made };
    let project_id = rig.project_id();
    wait_until(cx, "the plugin and the repo chips", |cx| {
        rig.app.read(cx).hub().read(cx).state().project(&project_id).is_some_and(|state| state.overview.is_some() && !state.repo_status.is_empty() && state.prs.at.is_some())
    });
    rig
}

fn rig(cx: &mut TestAppContext, name: &str) -> Rig {
    rig_with(cx, &fake_cli(), fixture(name))
}

#[gpui_kit::test]
fn the_plugin_bar_lists_the_commands_and_a_repo_chip_with_branch_changes_and_pull_request(cx: &mut TestAppContext) {
    let rig = rig(cx, "bar");
    assert!(rig.shows(cx, "plugin-bar"));
    for index in 0..3usize {
        assert!(rig.shows(cx, ("command", index)), "command {index}");
    }
    assert!(!rig.shows(cx, ("command", 3usize)));
    assert!(rig.shows(cx, ("repo-chip", 0usize)));
    assert!(rig.shows(cx, ("repo-dirty", 0usize)));
    assert!(rig.shows(cx, ("repo-pr", 0usize)));
    assert!(!rig.shows(cx, ("repo-run", 0usize)));
    close(cx, rig.window);
}

#[gpui_kit::test]
fn a_pipeline_button_opens_a_form_and_starting_it_opens_a_chat_tab_named_after_the_run(cx: &mut TestAppContext) {
    let rig = rig(cx, "start");
    let before = rig.tab_ids(cx);
    rig.click(cx, ("command", 0usize));
    assert!(rig.form_is_open(cx));
    rig.click(cx, "form-submit");
    assert!(rig.form_is_open(cx), "the required fields are still empty, so the form stays");
    rig.command_form_set(cx, &[("ticket", "NEX-1"), ("requirement", "Fix the login")]);
    rig.click(cx, "form-submit");
    let run = rig.wait_for_gate(cx);
    assert!(!rig.form_is_open(cx));
    assert_eq!(run.pipeline, PIPELINE);
    assert_eq!(run.inputs.get("ticket"), Some(&json!("NEX-1")));
    assert!(is_run_chat(&run.chat_id));

    let tabs = rig.tab_ids(cx);
    assert_eq!(tabs.len(), before.len() + 1);
    assert_eq!(tabs.last(), Some(&run.chat_id));
    let active = cx.read(|cx| rig.app.read(cx).active_chat().cloned()).unwrap();
    cx.read(|cx| {
        assert_eq!(active.read(cx).chat_id(), run.chat_id);
        assert!(active.read(cx).tab_title().contains("Ship a ticket"), "{}", active.read(cx).tab_title());
    });
    assert!(rig.shows(cx, ("run", 0usize)));
    assert!(rig.shows(cx, ("run-status", 0usize)));
    assert!(rig.shows(cx, ("stage", 0usize)));
    assert!(rig.shows(cx, ("repo-run", 0usize)), "the repo chip shows the run that uses it");
    close(cx, rig.window);
}

#[gpui_kit::test]
fn approving_the_gate_lets_the_run_finish(cx: &mut TestAppContext) {
    let rig = rig(cx, "approve");
    let waiting = rig.start_ship(cx);
    assert_eq!(rig.fixture.behavior.planned.load(Ordering::SeqCst), 1);
    assert!(matches!(&waiting.waiting, Some(RunWaiting::Gate { stage_id, report }) if stage_id == "plan" && report.contains("Plan")));
    assert!(rig.shows(cx, ("approve", 0usize)));
    assert!(rig.shows(cx, ("reject", 0usize)));
    assert!(rig.shows(cx, ("expand", 0usize)));
    assert!(rig.shows(cx, ("export", 0usize)));
    assert_eq!(rig.fixture.behavior.verify_runs.load(Ordering::SeqCst), 0);

    rig.click(cx, ("approve", 0usize));
    let done = rig.wait_for_run(cx, "the run to finish", |run| run.status == RunStatus::Done);
    assert!(done.waiting.is_none());
    assert_eq!(rig.fixture.behavior.verify_runs.load(Ordering::SeqCst), 1);
    assert!(!rig.shows(cx, ("approve", 0usize)));
    assert!(rig.shows(cx, ("run-remove", 0usize)));
    close(cx, rig.window);
}

#[gpui_kit::test]
fn the_gate_report_expands_into_an_overlay_that_closes_again(cx: &mut TestAppContext) {
    let rig = rig(cx, "expand");
    let waiting = rig.start_ship(cx);
    rig.click(cx, ("expand", 0usize));
    cx.read(|cx| assert!(matches!(rig.app.read(cx).hub().read(cx).overlay(), Some(Overlay::Report(view)) if view.stage_id == "plan" && view.report.contains("Plan"))));
    assert!(rig.shows(cx, "report-close"));
    assert!(rig.shows(cx, "report-export"));
    rig.click(cx, "report-close");
    cx.read(|cx| assert!(rig.app.read(cx).hub().read(cx).overlay().is_none()));
    let row = waiting.stages.iter().position(|stage| stage.id == "plan").unwrap();
    rig.click(cx, ("stage", row));
    assert!(rig.shows(cx, ("stage-export", row)));
    rig.click(cx, ("stage-expand", row));
    cx.read(|cx| assert!(matches!(rig.app.read(cx).hub().read(cx).overlay(), Some(Overlay::Report(view)) if view.stage_id == "plan")));
    close(cx, rig.window);
}

#[gpui_kit::test]
fn a_failed_stage_can_be_retried_and_then_passes(cx: &mut TestAppContext) {
    let rig = rig(cx, "retry");
    rig.fixture.behavior.verify_fails.store(true, Ordering::SeqCst);
    rig.start_ship(cx);
    rig.click(cx, ("approve", 0usize));
    let failed = rig.wait_for_run(cx, "the verify stage to fail", |run| matches!(run.waiting, Some(RunWaiting::Failed { .. })));
    assert!(matches!(&failed.waiting, Some(RunWaiting::Failed { stage_id, text, .. }) if stage_id == "verify" && text.contains("tests failed")), "{:?}", failed.waiting);
    assert!(rig.shows(cx, ("retry", 0usize)));
    assert!(rig.shows(cx, ("skip", 0usize)));
    assert!(rig.shows(cx, ("stop-failed", 0usize)));
    assert_eq!(rig.fixture.behavior.verify_runs.load(Ordering::SeqCst), 1);

    rig.fixture.behavior.verify_fails.store(false, Ordering::SeqCst);
    rig.click(cx, ("retry", 0usize));
    rig.wait_for_run(cx, "the retried run to finish", |run| run.status == RunStatus::Done);
    assert_eq!(rig.fixture.behavior.verify_runs.load(Ordering::SeqCst), 2);
    close(cx, rig.window);
}

#[gpui_kit::test]
fn stopping_at_a_failed_stage_ends_the_run(cx: &mut TestAppContext) {
    let rig = rig(cx, "failed-stop");
    rig.fixture.behavior.verify_fails.store(true, Ordering::SeqCst);
    rig.start_ship(cx);
    rig.click(cx, ("approve", 0usize));
    rig.wait_for_run(cx, "the verify stage to fail", |run| matches!(run.waiting, Some(RunWaiting::Failed { .. })));
    rig.click(cx, ("stop-failed", 0usize));
    let stopped = rig.wait_for_run(cx, "the run to stop", |run| run.status == RunStatus::Stopped);
    assert!(stopped.waiting.is_none());
    close(cx, rig.window);
}

#[gpui_kit::test]
fn a_waiting_run_can_be_stopped_and_then_resumed(cx: &mut TestAppContext) {
    let rig = rig(cx, "stop");
    rig.start_ship(cx);
    rig.click(cx, ("run-stop", 0usize));
    let stopped = rig.wait_for_run(cx, "the run to stop", |run| run.status == RunStatus::Stopped);
    assert!(stopped.waiting.is_none());
    assert_eq!(rig.fixture.behavior.verify_runs.load(Ordering::SeqCst), 0);
    assert!(!rig.shows(cx, ("run-stop", 0usize)));
    assert!(rig.shows(cx, ("resume", 0usize)));

    rig.click(cx, ("resume", 0usize));
    rig.wait_for_run(cx, "the resumed run to wait again", |run| run.status != RunStatus::Stopped);
    close(cx, rig.window);
}

#[gpui_kit::test]
fn the_pipelines_panel_lists_runs_with_open_stop_and_resume_and_the_inbox_jumps_to_a_waiting_run(cx: &mut TestAppContext) {
    let rig = rig(cx, "panel");
    let run = rig.start_ship(cx);
    rig.click(cx, ("tab", 0usize));
    assert_eq!(cx.read(|cx| rig.app.read(cx).active_chat().map(|chat| chat.read(cx).chat_id().to_owned())), Some(rig.tab_ids(cx)[0].clone()));

    rig.click(cx, "open-pipelines");
    assert!(rig.shows(cx, "pipelines-heading"));
    assert!(rig.shows(cx, ("pipeline-open", 0usize)));
    assert!(rig.shows(cx, ("pipeline-stop", 0usize)));
    assert!(!rig.shows(cx, ("pipeline-resume", 0usize)));

    rig.click(cx, "toggle-inbox");
    assert!(rig.shows(cx, ("inbox-item", 0usize)));
    rig.click(cx, ("inbox-item", 0usize));
    cx.read(|cx| assert_eq!(rig.app.read(cx).active_chat().map(|chat| chat.read(cx).chat_id().to_owned()), Some(run.chat_id.clone())));

    rig.click(cx, "drawer-pipelines");
    rig.click(cx, ("pipeline-stop", 0usize));
    rig.wait_for_run(cx, "the run to stop", |run| run.status == RunStatus::Stopped);
    assert!(rig.shows(cx, ("pipeline-resume", 0usize)));
    assert!(!rig.shows(cx, ("pipeline-stop", 0usize)));
    close(cx, rig.window);
}

#[gpui_kit::test]
fn the_tasks_panel_lists_the_scripts_tasks_and_run_opens_the_form_filled_from_the_ticket(cx: &mut TestAppContext) {
    let rig = rig(cx, "tasks");
    let project = rig.project_id();
    rig.click(cx, "open-tasks");
    wait_until(cx, "the tasks", |cx| rig.app.read(cx).hub().read(cx).state().project(&project).is_some_and(|state| state.tasks.items.len() == 2));
    assert!(rig.shows(cx, ("task", 0usize)));
    assert!(!rig.shows(cx, ("task", 1usize)), "Mine hides what is assigned to someone else");
    rig.click(cx, "tasks-all");
    assert!(rig.shows(cx, ("task", 1usize)));
    assert!(rig.shows(cx, ("task-open", 0usize)));

    rig.click(cx, ("task-run", 0usize));
    assert!(rig.form_is_open(cx));
    let form = cx.read(|cx| match rig.app.read(cx).hub().read(cx).overlay() {
        Some(Overlay::Form(form)) => Some(form.clone()),
        _ => None,
    });
    let values = cx.read(|cx| form.as_ref().unwrap().read(cx).values(cx));
    assert_eq!(values.get("ticket"), Some(&json!("NEX-1")));
    assert_eq!(values.get("requirement"), Some(&json!("Fix the login for good")));

    rig.click(cx, "form-submit");
    let run = rig.wait_for_gate(cx);
    assert_eq!(run.inputs.get("ticket"), Some(&json!("NEX-1")));
    rig.click(cx, "open-tasks");
    rig.click(cx, "open-tasks");
    assert!(rig.shows(cx, ("task-run-state", 0usize)), "the task shows its run");
    assert!(!rig.shows(cx, ("task-run", 0usize)), "a task with an active run offers no second Run");
    close(cx, rig.window);
}

#[gpui_kit::test]
fn a_script_command_runs_and_shows_its_output_and_a_skill_command_sends_a_message(cx: &mut TestAppContext) {
    let rig = rig(cx, "commands");
    let project = rig.project_id();
    rig.click(cx, ("command", 2usize));
    assert!(rig.form_is_open(cx), "a script over several repos asks which repo it runs in");
    rig.click(cx, ("form-repo", 0usize));
    rig.click(cx, "form-submit");
    wait_until(cx, "the script output", |cx| rig.app.read(cx).hub().read(cx).state().project(&project).is_some_and(|state| state.output.is_some()));
    cx.read(|cx| {
        let hub = rig.app.read(cx).hub().read(cx);
        let output = hub.state().project(&project).and_then(|state| state.output.clone()).unwrap();
        assert!(output.result.output.contains("hello from the plugin"), "{}", output.result.output);
        assert_eq!(output.result.exit_code, Some(0));
    });
    assert!(rig.shows(cx, "script-output"));
    rig.click(cx, "output-close");
    assert!(!rig.shows(cx, "script-output"));

    rig.click(cx, ("command", 1usize));
    assert!(rig.form_is_open(cx), "the skill asks for its argument");
    rig.command_form_set(cx, &[("ticket", "NEX-7")]);
    rig.click(cx, "form-submit");
    wait_until(cx, "the skill's message in the chat", |cx| rig.chat.read(cx).transcript().rows.iter().any(|row| matches!(row, Row::User { text, .. } if text == "/kit:explain NEX-7")));
    close(cx, rig.window);
}

#[gpui_kit::test]
fn a_repo_without_onboarding_offers_it_and_it_runs_the_onboarding_pipeline_on_that_repo(cx: &mut TestAppContext) {
    let rig = rig(cx, "onboard");
    assert!(rig.shows(cx, "onboarding-offer"));
    rig.click(cx, ("onboard", 0usize));
    assert!(rig.form_is_open(cx));
    rig.click(cx, "form-submit");
    let run = rig.wait_for_run(cx, "the onboarding run", |run| run.pipeline == ONBOARDING);
    assert_eq!(run.repos, vec![UNONBOARDED_REPO.to_owned()]);
    rig.wait_for_run(cx, "the onboarding run to finish", |run| run.status == RunStatus::Done);
    assert!(is_run_chat(&run.chat_id));
    close(cx, rig.window);
}

#[gpui_kit::test]
fn a_project_whose_plugin_has_no_onboarding_offers_none(cx: &mut TestAppContext) {
    let rig = rig_with(cx, &fake_cli(), fixture_with("no-onboarding", false));
    assert!(rig.shows(cx, "plugin-bar"));
    assert!(!rig.shows(cx, "onboarding-offer"));
    close(cx, rig.window);
}

#[gpui_kit::test]
fn a_project_without_a_team_plugin_shows_no_bar(cx: &mut TestAppContext) {
    let made = without_plugin("bare");
    let (bridge, events) = Bridge::with_pipelines(node_launcher(&fake_cli()), Some(made.setup.clone())).unwrap();
    let bridge = Rc::new(bridge);
    let project = made.project.clone();
    let id = project.id.clone();
    let (window, app) = open(cx, move |window, cx| cx.new(|cx| AppView::new(bridge, events, window, cx)));
    cx.update_window(window.into(), |_, window, cx| {
        app.update(cx, |app, cx| {
            app.set_projects(vec![project], window, cx);
            app.select_project(&id, window, cx);
        })
    })
    .unwrap();
    wait_until(cx, "the plugin to be read", |cx| app.read(cx).hub().read(cx).state().project(&id).is_some_and(|state| state.loaded));
    draw(cx, window);
    draw(cx, window);
    cx.update_window(window.into(), |_, window, _| assert!(window.try_find("plugin-bar").is_none())).unwrap();
    close(cx, window);
}

fn proposal_message(name: &str) -> String {
    let calls = json!([{ "name": "run_pipeline", "arguments": { "name": name, "inputs": { "ticket": "NEX-9", "requirement": "Move the field" } } }]);
    format!("go CALLS={calls}")
}

#[gpui_kit::test]
fn a_pipeline_the_chat_proposes_is_reviewed_in_the_form_and_started_in_that_chat(cx: &mut TestAppContext) {
    let rig = rig_with(cx, &mcp_cli(), fixture("proposal"));
    let chat_id = cx.read(|cx| rig.chat.read(cx).chat_id().to_owned());
    cx.update_window(rig.window.into(), |_, window, cx| rig.chat.update(cx, |chat, cx| chat.submit_text(proposal_message(PIPELINE), window, cx))).unwrap();
    wait_until(cx, "the proposal", |cx| !rig.app.read(cx).hub().read(cx).state().open_proposals(&chat_id).is_empty());
    assert!(rig.shows(cx, ("proposal", 0usize)));
    assert!(rig.shows(cx, ("proposal-decline", 0usize)));

    rig.click(cx, ("proposal-start", 0usize));
    assert!(rig.form_is_open(cx));
    let form = cx.read(|cx| match rig.app.read(cx).hub().read(cx).overlay() {
        Some(Overlay::Form(form)) => Some(form.clone()),
        _ => None,
    });
    let values = cx.read(|cx| form.as_ref().unwrap().read(cx).values(cx));
    assert_eq!(values.get("ticket"), Some(&json!("NEX-9")));
    rig.command_form_set(cx, &[("requirement", "Move the field, carefully")]);
    for _ in 0..SUBMIT_ATTEMPTS {
        if !rig.form_is_open(cx) {
            break;
        }
        rig.click(cx, "form-submit");
    }

    let run = rig.wait_for_gate(cx);
    assert_eq!(run.chat_id, chat_id, "a run the chat proposed stays in that chat");
    assert_eq!(run.inputs.get("requirement"), Some(&json!("Move the field, carefully")));
    assert!(!rig.form_is_open(cx));
    assert!(rig.shows(cx, ("run", 0usize)));
    close(cx, rig.window);
}

#[gpui_kit::test]
fn a_declined_proposal_starts_nothing(cx: &mut TestAppContext) {
    let rig = rig_with(cx, &mcp_cli(), fixture("decline"));
    let chat_id = cx.read(|cx| rig.chat.read(cx).chat_id().to_owned());
    cx.update_window(rig.window.into(), |_, window, cx| rig.chat.update(cx, |chat, cx| chat.submit_text(proposal_message(PIPELINE), window, cx))).unwrap();
    wait_until(cx, "the proposal", |cx| !rig.app.read(cx).hub().read(cx).state().open_proposals(&chat_id).is_empty());
    rig.click(cx, ("proposal-decline", 0usize));
    wait_until(cx, "the proposal to close", |cx| rig.app.read(cx).hub().read(cx).state().open_proposals(&chat_id).is_empty());
    assert!(rig.run(cx).is_none());
    assert_eq!(rig.fixture.behavior.planned.load(Ordering::SeqCst), 0);
    close(cx, rig.window);
}
