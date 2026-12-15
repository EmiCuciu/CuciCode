//! The Usage screen: the 5-hour and weekly limit windows with their pace, token totals by model, project and agent, and OpenCode's usage.
//! It shows the data of `cucicode_core::usage`, the same the Tauri Usage view reads.

use std::time::{SystemTime, UNIX_EPOCH};

use cucicode_agent::Launcher;
use cucicode_core::error::AppResult;
use cucicode_core::opencode_usage::{opencode_usage, OpenCodeUsage};
use cucicode_core::paths::{claude_config_dir, claude_credentials_file, claude_user_state_file};
use cucicode_core::usage::{self, ReportedLimits, UsageRow, WindowUsage};
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Icon, IconName, Selectable, Sizable, StyledExt, WindowExt};
use gpui_kit::{div, prelude::*, px, AnyElement, Context, IntoElement, Render, Window};

use crate::usage_report::{burn_rate, format_tokens, is_stale, outlook, percent_used, project_name, resets_at_ms, since, sum_by, Outlook, Totals, UsageRange, FIVE_HOURS_MS, SEVEN_DAYS_MS};

const CONTENT_WIDTH: f32 = 860.0;
const TABLE_ROWS: usize = 10;
const BURN_HOURS: u64 = 5;
const WARN_PERCENT: u32 = 80;
const SCAN_DAYS: u64 = 30;
const DAY_MS: u64 = 24 * 3_600_000;
const LOADING_LABEL: &str = "Reading usage…";
const NO_LIMITS_LABEL: &str = "Claude Code has not reported its limits yet. Start a chat to fill them.";
const NO_ROWS_LABEL: &str = "No usage in this range.";
const MAIN_THREAD: &str = "main thread";
const NO_OPENCODE_LABEL: &str = "OpenCode is not installed.";

/// What one refresh reads.
#[derive(Debug, Clone, Default)]
pub struct UsageReport {
    pub limits: Option<ReportedLimits>,
    pub rows: Vec<UsageRow>,
    /// OpenCode's usage over the same days, when it is installed.
    pub opencode: Option<OpenCodeUsage>,
    /// Why OpenCode's usage could not be read.
    pub opencode_problem: Option<String>,
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_millis() as u64)
}

/// Reads the limits, the last thirty days of transcripts and OpenCode's usage over them; slow, so call it off the UI thread.
pub fn read_report() -> AppResult<UsageReport> {
    let limits = usage::reported_limits(&claude_user_state_file()?, &usage::LiveSource::from_environment(claude_credentials_file()?))?;
    let rows = usage::scan(&claude_config_dir()?.join("projects"), now_ms().saturating_sub(SCAN_DAYS * DAY_MS));
    let (opencode, opencode_problem) = match opencode_usage(&Launcher::opencode().program, SCAN_DAYS as u32) {
        Ok(opencode) => (opencode, None),
        Err(error) => (None, Some(error.to_string())),
    };
    Ok(UsageReport { limits, rows, opencode, opencode_problem })
}

/// The Usage screen.
pub struct UsageView {
    report: Option<UsageReport>,
    loading: bool,
    range: UsageRange,
    projects: Vec<(String, String)>,
}

impl UsageView {
    /// An empty screen; call [`UsageView::refresh`] to fill it.
    pub fn new() -> Self {
        Self { report: None, loading: false, range: UsageRange::Week, projects: Vec::new() }
    }

    /// The registered projects as `(id, name)`, so transcript folders can be named.
    pub fn set_projects(&mut self, projects: Vec<(String, String)>, cx: &mut Context<Self>) {
        self.projects = projects;
        cx.notify();
    }

    /// The report shown, once read.
    pub fn report(&self) -> Option<&UsageReport> {
        self.report.as_ref()
    }

    /// Shows a report that was read elsewhere.
    pub fn show(&mut self, report: UsageReport, cx: &mut Context<Self>) {
        self.report = Some(report);
        self.loading = false;
        cx.notify();
    }

    /// Reads the report off the UI thread.
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.loading = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let read = cx.background_spawn(async { read_report() }).await;
            this.update_in(cx, |view, window, cx| match read {
                Ok(report) => view.show(report, cx),
                Err(error) => {
                    view.loading = false;
                    log::warn!("reading the usage failed: {error}");
                    window.push_notification(Notification::error(format!("Reading the usage: {error}")), cx);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Picks how far back the totals count.
    pub fn set_range(&mut self, range: UsageRange, cx: &mut Context<Self>) {
        self.range = range;
        cx.notify();
    }

    fn meter(&self, id: &'static str, title: &'static str, window: Option<&WindowUsage>, fetched_at: f64, window_ms: u64, cx: &gpui_kit::App) -> AnyElement {
        let theme = cx.theme();
        let (muted, warn, border) = (theme.muted_foreground, theme.warning, theme.border);
        let now = now_ms() as f64;
        let body: AnyElement = match window {
            None => div().text_sm().text_color(muted).child("not reported").into_any_element(),
            Some(window) if is_stale(window, now) => {
                div().text_sm().text_color(muted).child("This window has reset since Claude Code last looked; the real figure is back near zero.").into_any_element()
            }
            Some(window) => {
                let percent = percent_used(window);
                let color = if percent >= WARN_PERCENT { warn } else { muted };
                let pace = match outlook(Some(window), fetched_at, window_ms) {
                    Outlook::Unknown(reason) => reason.to_owned(),
                    Outlook::Fine { rate_per_hour, .. } => format!("At this pace ({rate_per_hour:.1}% an hour) the window lasts."),
                    Outlook::RunsOut { rate_per_hour, runs_out_at_ms, resets_at_ms, .. } => format!(
                        "At this pace ({rate_per_hour:.1}% an hour) it runs out in {:.1} hours, {:.1} hours before it resets.",
                        (runs_out_at_ms - fetched_at) / 3_600_000.0,
                        (resets_at_ms - runs_out_at_ms) / 3_600_000.0
                    ),
                    Outlook::Exhausted { resets_at_ms } => format!("Used up; resets in {:.1} hours.", ((resets_at_ms - now) / 3_600_000.0).max(0.0)),
                };
                let reset = resets_at_ms(window).map(|at| format!("resets in {:.1} hours", ((at - now) / 3_600_000.0).max(0.0)));
                v_flex()
                    .gap_1()
                    .child(h_flex().gap_2().items_center().child(div().flex_1().child(Progress::new(id).value(percent as f32))).child(div().id(id).text_color(color).child(format!("{percent}%"))))
                    .child(div().text_xs().text_color(muted).child(pace))
                    .children(reset.map(|reset| div().text_xs().text_color(muted).child(reset)))
                    .into_any_element()
            }
        };
        v_flex().flex_1().gap_1().p_3().rounded_md().border_1().border_color(border).child(div().font_semibold().child(title)).child(body).into_any_element()
    }

    fn table(&self, title: &'static str, totals: Vec<Totals>, cx: &gpui_kit::App) -> AnyElement {
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let rows = totals.into_iter().take(TABLE_ROWS).enumerate().map(|(index, total)| {
            h_flex()
                .id((title, index))
                .gap_3()
                .px_2()
                .py_1()
                .border_b_1()
                .border_color(border)
                .text_sm()
                .child(div().flex_1().min_w_0().truncate().child(total.key))
                .child(div().w(px(80.0)).text_right().child(format_tokens(total.fresh as f64)))
                .child(div().w(px(80.0)).text_right().text_color(muted).child(format_tokens(total.cache_read as f64)))
                .child(div().w(px(70.0)).text_right().text_color(muted).child(total.messages.to_string()))
        });
        let header = h_flex()
            .gap_3()
            .px_2()
            .text_xs()
            .text_color(muted)
            .child(div().flex_1().child(""))
            .child(div().w(px(80.0)).text_right().child("fresh"))
            .child(div().w(px(80.0)).text_right().child("cache read"))
            .child(div().w(px(70.0)).text_right().child("messages"));
        v_flex().gap_1().child(div().font_semibold().child(title)).child(header).children(rows).into_any_element()
    }
}

impl UsageView {
    fn opencode_section(&self, report: &UsageReport, cx: &gpui_kit::App) -> AnyElement {
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let title = div().font_semibold().child(format!("OpenCode · last {SCAN_DAYS} days"));
        let Some(opencode) = &report.opencode else {
            let reason = report.opencode_problem.clone().unwrap_or_else(|| NO_OPENCODE_LABEL.to_owned());
            return v_flex().gap_1().child(title).child(div().text_sm().text_color(muted).child(reason)).into_any_element();
        };
        let tokens = opencode.tokens;
        let summary = format!(
            "{} sessions · {} prompts · {} steps · {} in · {} out · {} reasoning · {} cache read · ${:.2}",
            opencode.sessions,
            opencode.prompts,
            opencode.steps,
            format_tokens(tokens.input as f64),
            format_tokens(tokens.output as f64),
            format_tokens(tokens.reasoning as f64),
            format_tokens(tokens.cache_read as f64),
            opencode.cost
        );
        let rows = opencode.models.iter().take(TABLE_ROWS).enumerate().map(|(index, model)| {
            h_flex()
                .id(("opencode-model", index))
                .gap_3()
                .px_2()
                .py_1()
                .border_b_1()
                .border_color(border)
                .text_sm()
                .child(div().flex_1().min_w_0().truncate().child(model.model.clone()))
                .child(div().w(px(80.0)).text_right().child(format_tokens((model.tokens.input + model.tokens.output) as f64)))
                .child(div().w(px(80.0)).text_right().text_color(muted).child(format_tokens(model.tokens.cache_read as f64)))
                .child(div().w(px(70.0)).text_right().text_color(muted).child(model.steps.to_string()))
        });
        let header = h_flex()
            .gap_3()
            .px_2()
            .text_xs()
            .text_color(muted)
            .child(div().flex_1().child(""))
            .child(div().w(px(80.0)).text_right().child("in + out"))
            .child(div().w(px(80.0)).text_right().child("cache read"))
            .child(div().w(px(70.0)).text_right().child("steps"));
        v_flex().id("opencode-usage").gap_1().child(title).child(div().text_sm().text_color(muted).child(summary)).child(header).children(rows).into_any_element()
    }
}

impl Default for UsageView {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for UsageView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, muted) = (theme.background, theme.muted_foreground);
        let ranges = UsageRange::ALL.iter().map(|range| {
            let range = *range;
            Button::new(range.label()).ghost().small().selected(self.range == range).label(range.label()).on_click(cx.listener(move |view, _, _, cx| view.set_range(range, cx)))
        });
        let toolbar = h_flex()
            .gap_2()
            .items_center()
            .child(div().text_xl().font_semibold().child("Usage"))
            .child(div().flex_1())
            .children(ranges)
            .child(Button::new("usage-refresh").small().icon(Icon::new(IconName::Redo)).label("Refresh").on_click(cx.listener(|view, _, window, cx| view.refresh(window, cx))));
        let body: AnyElement = match &self.report {
            None => h_flex().gap_2().items_center().text_color(muted).child(Spinner::new().small()).child(LOADING_LABEL).into_any_element(),
            Some(report) => {
                let now = now_ms();
                let in_range = since(&report.rows, now.saturating_sub(self.range.millis()));
                let fetched = report.limits.as_ref().map_or(0.0, |limits| limits.fetched_at_ms as f64);
                let meters = match &report.limits {
                    Some(limits) => h_flex()
                        .gap_3()
                        .child(self.meter("meter-five-hour", "5-hour window", limits.five_hour.as_ref(), fetched, FIVE_HOURS_MS, cx))
                        .child(self.meter("meter-weekly", "Weekly limit", limits.seven_day.as_ref(), fetched, SEVEN_DAYS_MS, cx))
                        .into_any_element(),
                    None => div().text_sm().text_color(muted).child(NO_LIMITS_LABEL).into_any_element(),
                };
                let burn = div()
                    .id("burn-rate")
                    .test_support()
                    .text_sm()
                    .text_color(muted)
                    .child(format!("Last {BURN_HOURS} hours: {} fresh tokens an hour", format_tokens(burn_rate(&report.rows, now, BURN_HOURS))));
                let named = |row: &UsageRow| project_name(&row.project, &self.projects);
                let tables = if in_range.is_empty() {
                    div().text_sm().text_color(muted).child(NO_ROWS_LABEL).into_any_element()
                } else {
                    v_flex()
                        .gap_4()
                        .child(self.table("By model", sum_by(&in_range, |row| row.model.clone()), cx))
                        .child(self.table("By project", sum_by(&in_range, named), cx))
                        .child(self.table("By agent", sum_by(&in_range, |row| if row.agent == "main" { MAIN_THREAD.to_owned() } else { row.agent.clone() }), cx))
                        .into_any_element()
                };
                v_flex().gap_4().child(meters).child(burn).child(tables).child(self.opencode_section(report, cx)).into_any_element()
            }
        };
        div()
            .id("usage")
            .test_support()
            .size_full()
            .bg(background)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .child(v_flex().flex_shrink_0().w_full().max_w(px(CONTENT_WIDTH)).gap_4().p_6().child(toolbar).child(body))
    }
}
