//! The team plugin's bar above the chat: its commands, a chip for each repo (branch, uncommitted changes, open pull
//! request, the run working there), the offer to onboard repos, the keys still missing and what a script printed.

use cucicode_orchestration::manifest::CommandKind;
use cucicode_orchestration::protocol::RunView;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Disableable, Sizable};
use gpui_kit::{div, prelude::*, px, Context, Entity, IntoElement, Render, Window};

use super::form::FormTarget;
use super::hub::{DrawerTab, Hub};
use super::logic::{is_active, not_onboarded, ordered_commands, path_key};

const OUTPUT_MAX_HEIGHT: f32 = 240.0;
const NO_OUTPUT: &str = "(no output)";
const PLUGIN_HINT_PIPELINE: &str = "Runs the plugin pipeline in its own chat, stage by stage";
const PLUGIN_HINT_SKILL: &str = "Sends the plugin skill to this chat";
const PLUGIN_HINT_AGENT: &str = "Asks this chat to use the plugin agent";
const PLUGIN_HINT_SCRIPT: &str = "Runs the plugin script directly, without a model";

fn hint(kind: CommandKind) -> &'static str {
    match kind {
        CommandKind::Pipeline => PLUGIN_HINT_PIPELINE,
        CommandKind::Skill => PLUGIN_HINT_SKILL,
        CommandKind::Agent => PLUGIN_HINT_AGENT,
        CommandKind::Script => PLUGIN_HINT_SCRIPT,
    }
}

/// The plugin bar of the selected project.
pub struct PluginBar {
    hub: Entity<Hub>,
    project_id: Option<String>,
    expanded: bool,
}

impl PluginBar {
    /// A bar that follows the hub's data of whichever project is shown.
    pub fn new(hub: Entity<Hub>, cx: &mut Context<Self>) -> Self {
        cx.observe(&hub, |_, _, cx| cx.notify()).detach();
        Self { hub, project_id: None, expanded: true }
    }

    /// Shows the bar of another project.
    pub fn show_project(&mut self, project_id: Option<String>, cx: &mut Context<Self>) {
        self.project_id = project_id;
        cx.notify();
    }

    /// Whether the commands and chips are showing.
    pub fn is_expanded(&self) -> bool {
        self.expanded
    }

    fn busy_run<'a>(runs: impl IntoIterator<Item = &'a RunView>, path: &str) -> Option<&'a RunView> {
        runs.into_iter().find(|run| is_active(run) && run.repos.iter().any(|repo| path_key(repo) == path_key(path)))
    }
}

impl Render for PluginBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(project_id) = self.project_id.clone() else {
            return div().id("plugin-bar-empty").into_any_element();
        };
        let hub = self.hub.read(cx);
        let Some(project) = hub.state.project(&project_id) else {
            return div().id("plugin-bar-empty").into_any_element();
        };
        let Some(overview) = project.overview.clone() else {
            return div().id("plugin-bar-empty").into_any_element();
        };
        let (busy, output, status, prs, runs) = (project.busy.clone(), project.output.clone(), project.repo_status.clone(), project.prs.clone(), project.runs.values().cloned().collect::<Vec<_>>());
        let theme = cx.theme().clone();
        let expanded = self.expanded;
        let commands = ordered_commands(&overview.manifest.commands).into_iter().cloned().collect::<Vec<_>>();
        let pending: Vec<(String, String)> = not_onboarded(&overview.manifest, &overview.repos).iter().map(|repo| (repo.name.clone(), repo.path.display().to_string())).collect();
        let onboarding = overview.manifest.onboarding.clone();
        let problems: Vec<String> = overview.manifest.problems.iter().chain(overview.catalog.problems.iter()).cloned().collect();
        let header_text = format!("{} {} {} · mode {}", if expanded { "▾" } else { "▸" }, overview.plugin_name, overview.plugin_version.clone().unwrap_or_default(), overview.mode);
        let buttons = commands.into_iter().enumerate().map(|(index, command)| {
            let project = project_id.clone();
            let button = Button::new(("command", index)).small().disabled(busy.is_some()).label(command.label.clone());
            let button = if command.kind == CommandKind::Pipeline { button.primary() } else { button };
            button.tooltip(hint(command.kind)).on_click(cx.listener(move |bar, _, window, cx| {
                let command = command.clone();
                bar.hub.update(cx, |hub, cx| hub.choose_command(&project, &command, window, cx));
            }))
        });
        let chips = status.iter().enumerate().map(|(index, repo)| {
            let key = path_key(&repo.path.display().to_string());
            let pr = prs.items.get(&key).cloned().flatten();
            let working = Self::busy_run(runs.iter(), &repo.path.display().to_string()).map(|run| run.title.clone());
            h_flex()
                .id(("repo-chip", index))
                .test_support()
                .gap_1()
                .items_center()
                .px_2()
                .py_0p5()
                .rounded_md()
                .border_1()
                .border_color(if working.is_some() { theme.primary } else { theme.border })
                .text_xs()
                .child(div().text_color(theme.muted_foreground).child(repo.name.clone()))
                .child(format!("⎇ {}", repo.branch.clone().unwrap_or_else(|| "?".to_owned())))
                .when(repo.dirty, |chip| chip.child(div().id(("repo-dirty", index)).test_support().text_color(theme.warning).child("●")))
                .when(working.is_some(), |chip| chip.child(div().id(("repo-run", index)).test_support().size(px(6.0)).rounded_full().bg(theme.primary)))
                .when_some(pr, |chip, pr| {
                    let url = pr.url.clone();
                    let label = if pr.others > 0 { format!("PR #{} +{}", pr.id, pr.others) } else { format!("PR #{}", pr.id) };
                    chip.child(
                        Button::new(("repo-pr", index))
                            .xsmall()
                            .success()
                            .label(label)
                            .tooltip(format!("{}\ninto {} · {} approval(s)", pr.title, pr.destination, pr.approvals))
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    )
                })
        });
        let prs_error = prs.error.clone().map(|error| div().id("prs-error").text_xs().text_color(theme.warning).child(format!("PRs unavailable: {error}")));
        let offer = (expanded && onboarding.is_some() && !pending.is_empty()).then(|| {
            let names = pending.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>().join(", ");
            let onboard = pending.iter().enumerate().map(|(index, (name, path))| {
                let (project, pipeline, path) = (project_id.clone(), onboarding.clone().unwrap_or_default(), path.clone());
                Button::new(("onboard", index)).small().label(format!("Onboard {name}")).on_click(cx.listener(move |bar, _, window, cx| {
                    let target = FormTarget::Pipeline { pipeline: pipeline.clone(), repo: Some(path.clone()), proposal_id: None, given: Default::default(), alternatives: Vec::new() };
                    let project = project.clone();
                    bar.hub.update(cx, |hub, cx| hub.open_form(&project, target, window, cx));
                }))
            });
            h_flex()
                .id("onboarding-offer")
                .test_support()
                .gap_2()
                .items_center()
                .flex_wrap()
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(theme.warning)
                .text_sm()
                .text_color(theme.warning)
                .child(format!("Not onboarded for the team plugin: {names}."))
                .children(onboard)
        });
        let keys = (expanded && !overview.missing_keys.is_empty()).then(|| div().text_xs().text_color(theme.muted_foreground).child(format!("Keys not set: {}.", overview.missing_keys.join(", "))));
        let problem_note = (expanded && !problems.is_empty())
            .then(|| div().id("plugin-problems").text_xs().text_color(theme.warning).child(format!("The plugin has {} problem(s): {}", problems.len(), problems.join("; "))));
        let output_card = output.map(|output| {
            let ok = output.result.exit_code == Some(0);
            let state = if ok { "done".to_owned() } else { format!("failed (exit {})", output.result.exit_code.map_or_else(|| "-".to_owned(), |code| code.to_string())) };
            let project = project_id.clone();
            let text = if output.result.output.is_empty() { NO_OUTPUT.to_owned() } else { output.result.output.clone() };
            v_flex()
                .id("script-output")
                .test_support()
                .gap_1()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .text_xs()
                        .child(div().text_color(if ok { theme.success } else { theme.danger }).child(state))
                        .child(div().text_color(theme.muted_foreground).child(output.command_label.clone()))
                        .child(div().flex_1())
                        .child(Button::new("output-close").ghost().xsmall().label("close").on_click(cx.listener(move |bar, _, _, cx| bar.hub.update(cx, |hub, cx| hub.clear_output(&project, cx))))),
                )
                .child(div().id("script-output-text").max_h(px(OUTPUT_MAX_HEIGHT)).overflow_y_scroll().font_family(theme.mono_font_family.clone()).text_xs().child(text))
        });
        let drawer_buttons = h_flex()
            .gap_1()
            .child(Button::new("open-tasks").ghost().xsmall().label("Tasks").on_click(cx.listener(|bar, _, _, cx| bar.hub.update(cx, |hub, cx| hub.toggle_drawer(DrawerTab::Tasks, cx)))))
            .child(Button::new("open-pipelines").ghost().xsmall().label("Pipelines").on_click(cx.listener(|bar, _, _, cx| bar.hub.update(cx, |hub, cx| hub.toggle_drawer(DrawerTab::Pipelines, cx)))));
        v_flex()
            .id("plugin-bar")
            .test_support()
            .gap_1()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .flex_wrap()
                    .child(Button::new("bar-toggle").ghost().xsmall().label(header_text).on_click(cx.listener(|bar, _, _, cx| {
                        bar.expanded = !bar.expanded;
                        cx.notify();
                    })))
                    .when(expanded, |row| row.children(buttons))
                    .when_some(busy, |row, label| row.child(div().id("bar-busy").text_xs().text_color(theme.muted_foreground).child(format!("running {label}…"))))
                    .child(div().flex_1())
                    .child(drawer_buttons),
            )
            .when(expanded && !status.is_empty(), |column| column.child(h_flex().gap_1().flex_wrap().items_center().children(chips).children(prs_error)))
            .children(offer)
            .children(keys)
            .children(problem_note)
            .children(output_card)
            .into_any_element()
    }
}
