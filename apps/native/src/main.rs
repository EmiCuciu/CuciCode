#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use cucicode_native::transcript::{configured_message_count, sample_transcript};
use cucicode_native::ChatView;
use gpui_kit::{px, size, AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions};

const WINDOW_WIDTH: f32 = 960.;
const WINDOW_HEIGHT: f32 = 720.;
const WINDOW_TITLE: &str = "CuciCode (GPUI trial)";

fn main() {
    gpui_kit::application().run(|cx| {
        gpui_kit::init(cx);
        let bounds = Bounds::centered(None, size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)), cx);
        let titlebar = TitlebarOptions { title: Some(WINDOW_TITLE.into()), ..TitlebarOptions::default() };
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), titlebar: Some(titlebar), ..WindowOptions::default() };
        let messages = sample_transcript(configured_message_count());
        if gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| ChatView::new(messages, window, cx))).is_err() {
            cx.quit();
            return;
        }
        cx.activate(true);
    });
}
