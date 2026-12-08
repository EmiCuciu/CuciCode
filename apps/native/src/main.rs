#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::rc::Rc;

use cucicode_native::bridge::Bridge;
use cucicode_native::{appearance, logging, shortcuts, AppView};
use gpui_kit::{px, size, AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions};

const WINDOW_WIDTH: f32 = 1280.;
const WINDOW_HEIGHT: f32 = 800.;
const MIN_WINDOW_WIDTH: f32 = 800.;
const MIN_WINDOW_HEIGHT: f32 = 520.;
const WINDOW_TITLE: &str = "CuciCode Native";

fn main() {
    logging::init_from_environment();
    if let Err(reason) = cucicode_core::system_env::adopt_login_shell_path() {
        log::warn!("{reason}; keeping the inherited PATH");
    }
    let (bridge, events) = match Bridge::start() {
        Ok(started) => started,
        Err(error) => {
            log::error!("the engine could not start: {error}");
            return;
        }
    };
    let bridge = Rc::new(bridge);
    gpui_kit::application().with_assets(gpui_kit::assets::AllAssets).run(move |cx| {
        gpui_kit::init(cx);
        cucicode_native::terminal::init(cx);
        cucicode_native::voice::init(cx);
        shortcuts::init(cx);
        appearance::install_rust_theme(cx, &appearance::stored_fonts());
        appearance::apply(appearance::stored_choice(), None, cx);
        let closing = Rc::clone(&bridge);
        cx.on_app_quit(move |_| {
            closing.shutdown();
            async {}
        })
        .detach();
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)), cx);
        let titlebar = TitlebarOptions { title: Some(WINDOW_TITLE.into()), ..TitlebarOptions::default() };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(titlebar),
            window_min_size: Some(size(px(MIN_WINDOW_WIDTH), px(MIN_WINDOW_HEIGHT))),
            ..WindowOptions::default()
        };
        let mut events = Some(events);
        let opened = gpui_kit::open_window(options, cx, |window, cx| {
            let events = events.take().unwrap_or_else(|| tokio::sync::mpsc::unbounded_channel().1);
            cx.new(|cx| AppView::new(bridge, events, window, cx))
        });
        match opened {
            Ok((window, view)) => {
                window.update(cx, |_, window, cx| view.update(cx, |app, cx| app.start(window, cx))).ok();
                window.update(cx, |_, _, cx| view.update(cx, |app, cx| app.updater().update(cx, |updater, cx| updater.check_at_startup(cx)))).ok();
                cx.activate(true);
            }
            Err(error) => {
                log::error!("the window could not open: {error}");
                cx.quit();
            }
        }
    });
}
