//! The Tasks panel: the tracker's open tasks as the plugin's `tasks` script lists them, with Mine and All, a search, the
//! live state of the run each task has, and Run, which opens the pipeline form filled from the ticket.

use cucicode_orchestration::protocol::{RunStatus, RunView, StageStatus};
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Disableable, Selectable, Sizable};
use gpui_kit::{div, prelude::*, Context, Entity, IntoElement, Render, Window};

use crate::pipelines::form::FormTarget;
use crate::pipelines::hub::{DrawerTab, Hub, HubEvent};
use crate::pipelines::logic::{filter_tasks, is_active, latest_run_of_task, pipelines_for_task, sort_tasks, task_inputs, TrackerTask};

const SEARCH_PLACEHOLDER: &str = "Search tasks";
const NO_TASKS_SOURCE: &str = "The team plugin lists no tasks.";
const NOTHING_MINE: &str = "Nothing assigned to you.";
const NO_OPEN_TASKS: &str = "No open tasks.";

/// The run state shown beside a task: "running · plan", "done · feature/x", "failed".
pub fn run_summary(run: &RunView) -> String {
    let current = run.stages.iter().find(|stage| matches!(stage.status, StageStatus::Running | StageStatus::Waiting));
    if is_active(run) {
        return match current {
            Some(stage) => format!("{} · {}", run.status.as_str(), stage.id),
            None => run.status.as_str().to_owned(),
        };
    }
    match (&run.status, &run.branch) {
        (RunStatus::Done, Some(branch)) => format!("done · {branch}"),
        _ => run.status.as_str().to_owned(),
    }
}

/// The Tasks panel of the selected project.
pub struct TasksPanel {
    hub: Entity<Hub>,
    project_id: Option<String>,
    mine_only: bool,
    search: Entity<TextareaState>,
}

impl TasksPanel {
    /// A panel over the hub's data; it reads the tasks when it is opened for the first time.
    pub fn new(hub: Entity<Hub>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&hub, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&hub, |panel: &mut Self, _, event: &HubEvent, cx| {
            if matches!(event, HubEvent::DrawerChanged) {
                panel.read_when_shown(cx);
            }
        })
        .detach();
        let search = cx.new(|cx| TextareaState::new(window, cx).rows(1).placeholder(SEARCH_PLACEHOLDER));
        cx.subscribe_in(&search, window, |_, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        Self { hub, project_id: None, mine_only: true, search }
    }

    /// Shows the tasks of another project.
    pub fn show_project(&mut self, project_id: Option<String>, cx: &mut Context<Self>) {
        self.project_id = project_id;
        self.read_when_shown(cx);
        cx.notify();
    }

    fn read_when_shown(&mut self, cx: &mut Context<Self>) {
        let Some(project_id) = self.project_id.clone() else {
            return;
        };
        let wanted = self.hub.read(cx).drawer() == Some(DrawerTab::Tasks) && self.hub.read(cx).state.project(&project_id).is_some_and(|project| project.tasks.at.is_none());
        if wanted {
            self.hub.update(cx, |hub, cx| hub.load_tasks(&project_id, cx));
        }
    }

    /// Whether only the user's own tasks show.
    pub fn mine_only(&self) -> bool {
        self.mine_only
    }

    /// Switches between the user's own tasks and all of them.
    pub fn set_mine_only(&mut self, mine_only: bool, cx: &mut Context<Self>) {
        self.mine_only = mine_only;
        cx.notify();
    }

    /// The search box.
    pub fn search(&self) -> &Entity<TextareaState> {
        &self.search
    }

    fn run_task(&mut self, task: &TrackerTask, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project_id) = self.project_id.clone() else {
            return;
        };
        let Some(source) = self.hub.read(cx).state.project(&project_id).and_then(|project| project.overview.as_ref()).and_then(|overview| overview.manifest.tasks.clone()) else {
            return;
        };
        let Some(choice) = pipelines_for_task(&source, task) else {
            return;
        };
        let target = FormTarget::Pipeline { pipeline: choice.pipeline, repo: None, proposal_id: None, given: task_inputs(&source, task), alternatives: choice.alternatives };
        self.hub.update(cx, |hub, cx| hub.open_form(&project_id, target, window, cx));
    }
}

impl Render for TasksPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let Some(project_id) = self.project_id.clone() else {
            return div().id("tasks-empty").p_3().text_color(theme.muted_foreground).child(NO_TASKS_SOURCE).into_any_element();
        };
        let Some(project) = self.hub.read(cx).state.project(&project_id).cloned() else {
            return div().id("tasks-empty").p_3().text_color(theme.muted_foreground).child(NO_TASKS_SOURCE).into_any_element();
        };
        let Some(source) = project.overview.as_ref().and_then(|overview| overview.manifest.tasks.clone()) else {
            return div().id("tasks-empty").p_3().text_color(theme.muted_foreground).child(NO_TASKS_SOURCE).into_any_element();
        };
        let search = self.search.read(cx).value().to_string();
        let visible = sort_tasks(&filter_tasks(&project.tasks.items, self.mine_only, &search));
        let loading = project.tasks.loading;
        let rows = visible.iter().enumerate().map(|(index, task)| {
            let run = latest_run_of_task(project.runs.values(), &source, task).cloned();
            let running = run.as_ref().is_some_and(is_active);
            let (open_url, run_task) = (task.url.clone(), task.clone());
            let (hub, open_project) = (self.hub.clone(), project_id.clone());
            let status = run.map(|run| {
                let label = run_summary(&run);
                let tone = match run.status {
                    RunStatus::Running | RunStatus::Waiting => theme.primary,
                    RunStatus::Done => theme.success,
                    RunStatus::Failed => theme.danger,
                    RunStatus::Stopped => theme.muted_foreground,
                };
                let (hub, project) = (hub.clone(), open_project.clone());
                Button::new(("task-run-state", index)).ghost().xsmall().text_color(tone).label(label).tooltip("Open the run's chat").on_click(move |_, _, cx| {
                    let (project, run) = (project.clone(), run.clone());
                    hub.update(cx, |hub, cx| hub.open_run_chat(&project, &run, cx));
                })
            });
            v_flex()
                .id(("task", index))
                .test_support()
                .px_3()
                .py_2()
                .gap_0p5()
                .border_t_1()
                .border_color(theme.border)
                .child(
                    h_flex()
                        .gap_2()
                        .items_baseline()
                        .child(Button::new(("task-open", index)).ghost().xsmall().disabled(task.url.is_empty()).label(task.id.clone()).on_click(move |_, _, cx| cx.open_url(&open_url)))
                        .child(if task.is_bug() { Tag::danger().small().child("bug") } else { Tag::primary().small().child("feature") })
                        .child(div().flex_1())
                        .children(status)
                        .when(!running, |row| {
                            row.child(Button::new(("task-run", index)).xsmall().primary().label("Run").on_click(cx.listener(move |panel, _, window, cx| panel.run_task(&run_task, window, cx))))
                        }),
                )
                .child(div().text_sm().child(task.title.clone()))
                .child(
                    div().text_xs().text_color(theme.muted_foreground).child(
                        [task.state.clone(), if task.assignee.is_empty() { "unassigned".to_owned() } else { task.assignee.clone() }]
                            .into_iter()
                            .filter(|part| !part.is_empty())
                            .collect::<Vec<_>>()
                            .join(" · "),
                    ),
                )
        });
        let reload_project = project_id.clone();
        let empty =
            (!loading && visible.is_empty()).then(|| div().id("tasks-none").px_3().text_sm().text_color(theme.muted_foreground).child(if self.mine_only { NOTHING_MINE } else { NO_OPEN_TASKS }));
        let error = project.tasks.error.clone().map(|error| div().id("tasks-error").px_3().pb_2().text_xs().text_color(theme.warning).child(error));
        v_flex()
            .id("tasks")
            .test_support()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .px_3()
                    .py_2()
                    .child(Button::new("tasks-mine").ghost().xsmall().selected(self.mine_only).label("Mine").on_click(cx.listener(|panel, _, _, cx| panel.set_mine_only(true, cx))))
                    .child(Button::new("tasks-all").ghost().xsmall().selected(!self.mine_only).label("All").on_click(cx.listener(|panel, _, _, cx| panel.set_mine_only(false, cx))))
                    .child(div().flex_1())
                    .child(Button::new("tasks-reload").ghost().xsmall().disabled(loading).label(if loading { "loading…" } else { "reload" }).on_click(cx.listener(move |panel, _, _, cx| {
                        let project = reload_project.clone();
                        panel.hub.update(cx, |hub, cx| hub.load_tasks(&project, cx));
                    }))),
            )
            .child(div().px_3().pb_2().child(Textarea::new(&self.search).aria_label(SEARCH_PLACEHOLDER)))
            .children(error)
            .child(v_flex().id("task-list").flex_1().min_h_0().overflow_y_scroll().children(rows).children(empty))
            .into_any_element()
    }
}
