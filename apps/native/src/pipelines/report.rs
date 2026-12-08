//! A stage's report in a large view over the screen, with Export (.md) and Close.

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::text::TextView;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Sizable, StyledExt};
use gpui_kit::{div, prelude::*, px, AnimationExt, AnyElement, App, Entity, IntoElement, MouseButton};

use super::hub::{Hub, ReportView};
use super::logic::run_label;

const REPORT_WIDTH: f32 = 920.0;
const REPORT_HEIGHT: f32 = 620.0;
const OVERLAY_OPACITY: f32 = 0.5;

/// The report of one stage, whole.
pub fn report_overlay(view: &ReportView, hub: &Entity<Hub>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (export_hub, close_hub) = (hub.clone(), hub.clone());
    let (run, stage_id, report) = (view.run.clone(), view.stage_id.clone(), view.report.clone());
    let card = v_flex()
        .id("report-view")
        .test_support()
        .w(px(REPORT_WIDTH))
        .max_h(px(REPORT_HEIGHT))
        .gap_2()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .bg(theme.popover)
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(div().flex_1().font_semibold().child(format!("{}: {}", run_label(&view.run), view.stage_id)))
                .child(Button::new("report-export").small().label("Export (.md)").on_click(move |_, _, cx| {
                    let (run, stage_id, report) = (run.clone(), stage_id.clone(), report.clone());
                    export_hub.update(cx, |hub, cx| hub.export_report(&run, &stage_id, &report, cx));
                }))
                .child(Button::new("report-close").small().ghost().label("Close").on_click(move |_, _, cx| close_hub.update(cx, |hub, cx| hub.close_overlay(cx)))),
        )
        .child(div().id("report-text").flex_1().min_h_0().overflow_y_scroll().child(TextView::markdown("report-markdown", view.report.clone())));
    let card = card.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    let outside_hub = hub.clone();
    div()
        .id("overlay-report")
        .occlude()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui_kit::black().opacity(OVERLAY_OPACITY))
        .on_mouse_down(MouseButton::Left, move |_, _, cx| outside_hub.update(cx, |hub, cx| hub.close_overlay(cx)))
        .child(card)
        .with_animation("overlay-report-fade", crate::motion::fade_in(), |overlay, delta| overlay.opacity(delta))
        .into_any_element()
}
