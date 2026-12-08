//! The Personal projects screen: turns the GitHub workflow that `cucicode-extras` ships on for the selected project,
//! then shows its settings and repos through the Team plugin screen. The choice is kept in the project's
//! `.claude/cucicode/settings.local.json` through `cucicode_orchestration`, so the Tauri app sees it too.

use std::path::PathBuf;
use std::rc::Rc;

use cucicode_orchestration::{personal_workflow, set_personal_workflow};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, StyledExt};
use gpui_kit::{div, prelude::*, px, Context, Entity, EventEmitter, IntoElement, Render, Window};

use crate::bridge::Bridge;
use crate::team_plugin_screen::{TeamPluginEvent, TeamPluginView};

const CONTENT_WIDTH: f32 = 860.0;
const SCREEN_TITLE: &str = "Personal projects (GitHub)";
const SETTINGS_TITLE: &str = "GitHub workflow";
const NOTE: &str = "For your own projects, without the team's Bitbucket and tracker: pipelines branch, implement, test, review, commit and open a GitHub pull request, and GitHub Issues are the tickets. It uses the gh CLI and its login, so it needs no keys here: run gh auth login once. When on, it replaces the team plugin in this project only.";
const NO_PROJECT_TEXT: &str = "Select a project to turn the GitHub workflow on for it.";

/// The toggle for the selected project, and the embedded settings once it is on.
pub struct PersonalView {
    project: Option<PathBuf>,
    project_name: String,
    on: bool,
    error: Option<String>,
    settings: Entity<TeamPluginView>,
}

impl EventEmitter<TeamPluginEvent> for PersonalView {}

impl PersonalView {
    /// A screen with no project selected yet.
    pub fn new(bridge: Rc<Bridge>, cx: &mut Context<Self>) -> Self {
        let settings = cx.new(|_| TeamPluginView::new(bridge).titled(SETTINGS_TITLE));
        cx.subscribe(&settings, |_, _, event: &TeamPluginEvent, cx| cx.emit(*event)).detach();
        Self { project: None, project_name: String::new(), on: false, error: None, settings }
    }

    /// Whether the selected project uses the GitHub workflow, as last read.
    pub fn is_on(&self) -> bool {
        self.on
    }

    /// Sets the project the screen is about and reads its choice.
    pub fn set_project(&mut self, project: Option<PathBuf>, name: String, window: &mut Window, cx: &mut Context<Self>) {
        self.on = project.as_deref().map(personal_workflow).transpose().unwrap_or_else(|error| {
            self.error = Some(error.to_string());
            None
        }) == Some(true);
        self.project = project.clone();
        self.project_name = name.clone();
        self.settings.update(cx, |settings, cx| settings.set_project(project, name, window, cx));
        cx.notify();
    }

    fn toggle(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.clone() else {
            return;
        };
        match set_personal_workflow(&project, on) {
            Ok(()) => {
                self.on = on;
                self.error = None;
                self.settings.update(cx, |settings, cx| settings.reload(window, cx));
                cx.emit(TeamPluginEvent::Changed);
            }
            Err(error) => self.error = Some(error.to_string()),
        }
        cx.notify();
    }
}

impl Render for PersonalView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, border, muted, bad) = (theme.background, theme.border, theme.muted_foreground, theme.danger);
        let control = match &self.project {
            Some(_) => h_flex()
                .gap_2()
                .child(Switch::new("personal-workflow").checked(self.on).accessibility_label(SCREEN_TITLE).on_change(cx.listener(|view, checked: &bool, window, cx| view.toggle(*checked, window, cx))))
                .child(div().text_sm().child(format!("Use the GitHub workflow in {}", self.project_name)))
                .into_any_element(),
            None => div().text_sm().text_color(muted).child(NO_PROJECT_TEXT).into_any_element(),
        };
        let card = v_flex()
            .gap_2()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(border)
            .child(div().text_sm().text_color(muted).child(NOTE))
            .child(control)
            .children(self.error.clone().map(|error| div().text_sm().text_color(bad).child(error)));
        let header = div().flex().flex_col().items_center().w_full().child(v_flex().w_full().max_w(px(CONTENT_WIDTH)).gap_4().px_6().pt_6().child(div().text_xl().font_semibold().child(SCREEN_TITLE)).child(card));
        v_flex().id("personal-projects").size_full().bg(background).child(header).when(self.on, |column| column.child(div().flex_1().min_h_0().child(self.settings.clone())))
    }
}
