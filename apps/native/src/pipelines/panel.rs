//! The Pipelines panel: the project's run history, running and waiting runs first, with what each is doing now and
//! Open chat, Stop and Resume.

use cucicode_orchestration::protocol::{RunStatus, RunView, StageStatus};
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Sizable, StyledExt, Theme};
use gpui_kit::{div, prelude::*, px, AnyElement, App, Entity, Hsla, IntoElement};

use super::hub::{now_ms, Hub};
use super::logic::{activity_summary, current_stage, history_order, is_active, is_resumable, run_duration, run_label};
use crate::format::relative_age;

const NO_RUNS: &str = "No pipeline has run in this project yet.";
const STAGE_BAR_HEIGHT: f32 = 6.0;

fn stage_color(status: StageStatus, theme: &Theme) -> Hsla {
    match status {
        StageStatus::Pending => theme.secondary,
        StageStatus::Running => theme.primary,
        StageStatus::Waiting => theme.warning,
        StageStatus::Done => theme.success,
        StageStatus::Skipped => theme.border,
        StageStatus::Failed => theme.danger,
    }
}

fn status_color(status: RunStatus, theme: &Theme) -> Hsla {
    match status {
        RunStatus::Running => theme.primary,
        RunStatus::Waiting => theme.warning,
        RunStatus::Done => theme.success,
        RunStatus::Failed => theme.danger,
        RunStatus::Stopped => theme.muted_foreground,
    }
}

/// The line under a run in the list: where it is, its branch, when it started and how long it took.
pub fn run_line(run: &RunView, now: i64) -> String {
    let at = current_stage(run).map(|stage| format!("{} {}", if stage.status == StageStatus::Failed { "failed at" } else { "at" }, stage.id));
    [at, run.branch.clone(), Some(relative_age(now as f64, run.created_at as f64)), Some(run_duration(run, now))].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// How many runs of the project are going or waiting, for the panel's heading.
pub fn running_label(runs: &[&RunView]) -> String {
    let count = runs.iter().filter(|run| is_active(run)).count();
    if count == 0 {
        "Pipelines".to_owned()
    } else {
        format!("Pipelines · {count} running")
    }
}

/// The panel for one project's runs.
pub fn panel(hub: &Entity<Hub>, project_id: &str, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let state = hub.read(cx);
    let runs: Vec<&RunView> = state.state().project(project_id).map(|project| history_order(project.runs.values())).unwrap_or_default();
    let heading = div().id("pipelines-heading").test_support().px_3().py_2().text_xs().font_semibold().text_color(theme.muted_foreground).child(running_label(&runs));
    if runs.is_empty() {
        return v_flex().id("pipelines").child(heading).child(div().p_3().text_sm().text_color(theme.muted_foreground).child(NO_RUNS)).into_any_element();
    }
    let now = now_ms();
    let rows = runs.iter().enumerate().map(|(index, run)| {
        let run = (*run).clone();
        let stages = h_flex().gap_0p5().mt_1().children(run.stages.iter().map(|stage| div().flex_1().h(px(STAGE_BAR_HEIGHT)).rounded_sm().bg(stage_color(stage.status, theme))));
        let live = current_stage(&run).filter(|stage| stage.status == StageStatus::Running).map(activity_summary).filter(|text| !text.is_empty());
        let (hub_open, hub_stop, hub_resume) = (hub.clone(), hub.clone(), hub.clone());
        let (open_run, project, stop_id, resume_id) = (run.clone(), project_id.to_owned(), run.id.clone(), run.id.clone());
        let (stop_project, resume_project) = (project.clone(), project.clone());
        v_flex()
            .id(("pipeline-run", index))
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
                    .child(div().flex_1().min_w_0().truncate().font_semibold().child(run_label(&run)))
                    .child(div().id(("pipeline-status", index)).test_support().text_xs().text_color(status_color(run.status, theme)).child(run.status.as_str())),
            )
            .child(stages)
            .children(live.map(|text| div().truncate().text_xs().text_color(theme.primary).child(text)))
            .child(div().text_xs().text_color(theme.muted_foreground).child(run_line(&run, now)))
            .child(
                h_flex()
                    .gap_2()
                    .mt_1()
                    .child(Button::new(("pipeline-open", index)).ghost().xsmall().label("Open chat").on_click(move |_, _, cx| {
                        let (project, run) = (project.clone(), open_run.clone());
                        hub_open.update(cx, |hub, cx| hub.open_run_chat(&project, &run, cx));
                    }))
                    .when(is_active(&run), |row| {
                        row.child(Button::new(("pipeline-stop", index)).ghost().xsmall().label("Stop").on_click(move |_, _, cx| {
                            let (project, id) = (stop_project.clone(), stop_id.clone());
                            hub_stop.update(cx, |hub, cx| hub.stop(&project, &id, cx));
                        }))
                    })
                    .when(is_resumable(&run), |row| {
                        row.child(Button::new(("pipeline-resume", index)).ghost().xsmall().label("Resume").on_click(move |_, _, cx| {
                            let (project, id) = (resume_project.clone(), resume_id.clone());
                            hub_resume.update(cx, |hub, cx| hub.resume(&project, &id, "", cx));
                        }))
                    }),
            )
    });
    v_flex().id("pipelines").test_support().flex_1().min_h_0().child(heading).child(v_flex().id("pipeline-list").flex_1().min_h_0().overflow_y_scroll().children(rows)).into_any_element()
}
