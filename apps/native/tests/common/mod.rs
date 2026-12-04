#![allow(dead_code)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use cucicode_agent::Launcher;
use cucicode_core::projects::Project;
use cucicode_native::bridge::{Bridge, ChatEvent};
use gpui_kit::base::Root;
use gpui_kit::{px, size, App, AppContext, Bounds, Entity, Point, Render, TestAppContext, Window, WindowBounds, WindowHandle, WindowOptions};
use serde_json::{json, Value};
use tokio::sync::mpsc::UnboundedReceiver;

pub const WAIT: Duration = Duration::from_secs(120);
pub const POLL: Duration = Duration::from_millis(20);

pub fn fixture(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(relative)
}

pub fn fake_cli() -> PathBuf {
    fixture("../../crates/agent/tests/fixtures/fake-claude.mjs")
}

pub fn ask_cli() -> PathBuf {
    fixture("tests/fixtures/ask-claude.mjs")
}

pub fn node_launcher(script: &Path) -> Launcher {
    Launcher { program: OsString::from("node"), args: vec![script.as_os_str().to_owned()] }
}

pub fn missing_launcher() -> Launcher {
    Launcher { program: OsString::from("cucicode-native-no-such-cli"), args: Vec::new() }
}

pub fn bridge_with(launcher: Launcher) -> (Rc<Bridge>, UnboundedReceiver<ChatEvent>) {
    let (bridge, events) = Bridge::with_launcher(launcher).unwrap();
    (Rc::new(bridge), events)
}

pub fn temp_project(name: &str) -> Project {
    let folder = std::env::temp_dir().join(format!("cucicode-native-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    Project { id: format!("project-{name}"), name: name.to_owned(), path: folder.display().to_string(), branch: None, dirty: false, remote_host: None, last_activity: None }
}

pub fn open<V: Render + 'static>(cx: &mut TestAppContext, build: impl FnOnce(&mut Window, &mut App) -> Entity<V>) -> (WindowHandle<Root>, Entity<V>) {
    cx.update(gpui_kit::init);
    cx.executor().allow_parking();
    cx.update(|cx| {
        let bounds = Bounds { origin: Point::default(), size: size(px(1200.), px(800.)) };
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..WindowOptions::default() };
        let (window, view) = gpui_kit::open_window(options, cx, build).unwrap();
        (window.downcast::<Root>().unwrap(), view)
    })
}

pub fn wait_until(cx: &mut TestAppContext, what: &str, mut condition: impl FnMut(&App) -> bool) {
    let deadline = Instant::now() + WAIT;
    loop {
        cx.run_until_parked();
        if cx.read(&mut condition) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(POLL);
    }
}

pub fn draw(cx: &mut TestAppContext, window: WindowHandle<Root>) {
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx)).unwrap();
}

pub fn event(value: Value) -> cucicode_agent::events::TimelineEvent {
    let mut object = json!({ "id": "e", "ts": 1.0, "category": "message", "parentToolUseId": null });
    if let (Some(base), Some(fields)) = (object.as_object_mut(), value.as_object()) {
        base.extend(fields.clone());
    }
    serde_json::from_value(object).unwrap()
}

pub fn close(cx: &mut TestAppContext, window: WindowHandle<Root>) {
    cx.update_window(window.into(), |_, window, _| window.remove_window()).unwrap();
    cx.run_until_parked();
}
