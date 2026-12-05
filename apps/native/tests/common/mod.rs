#![allow(dead_code)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use cucicode_agent::Launcher;
use cucicode_core::projects::Project;
use cucicode_native::bridge::{Bridge, ChatEvent};
use cucicode_native::chat::{ChatView, Link};
use cucicode_native::AppView;
use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt;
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

pub fn echo_cli() -> PathBuf {
    fixture("tests/fixtures/echo-claude.mjs")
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

pub fn idle_cli() -> PathBuf {
    fixture("tests/fixtures/idle-claude.mjs")
}

pub fn rich_cli() -> PathBuf {
    fixture("tests/fixtures/rich-claude.mjs")
}

/// Points Claude Code's configuration folder (and so CuciCode's settings, the project list and the session folders that are
/// not given explicitly) at a temporary folder for the whole test binary, so no test touches the real one.
pub fn isolate_config() -> PathBuf {
    static CONFIG: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let folder = std::env::temp_dir().join(format!("cucicode-native-config-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            std::env::set_var("CLAUDE_CONFIG_DIR", &folder);
            folder
        })
        .clone()
}

/// A project folder that is a git repository with one commit and one untracked file.
pub fn git_project(name: &str) -> Project {
    let project = temp_project(name);
    let run = |args: &[&str]| {
        let status = std::process::Command::new("git").arg("-C").arg(&project.path).args(args).output().unwrap().status;
        assert!(status.success(), "git {args:?} failed");
    };
    run(&["init", "-q", "-b", "main"]);
    run(&["config", "user.email", "test@example.com"]);
    run(&["config", "user.name", "Test"]);
    run(&["config", "commit.gpgsign", "false"]);
    std::fs::write(Path::new(&project.path).join("tracked.txt"), "one\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-q", "-m", "first"]);
    std::fs::write(Path::new(&project.path).join("untracked.txt"), "new\n").unwrap();
    project
}

/// A stored session with one user and one assistant message per `(user uuid, assistant uuid, text)`.
pub fn write_session(root: &Path, cwd: &Path, session_id: &str, turns: &[(&str, &str, &str)]) {
    let folder = cucicode_agent::sessions::session_folder(root, cwd);
    std::fs::create_dir_all(&folder).unwrap();
    let mut lines = Vec::new();
    let mut parent: Option<String> = None;
    for (user, assistant, text) in turns {
        lines.push(json!({ "type": "user", "uuid": user, "parentUuid": parent, "sessionId": session_id, "timestamp": "2026-01-02T03:04:05.678Z", "message": { "role": "user", "content": text } }));
        lines.push(json!({ "type": "assistant", "uuid": assistant, "parentUuid": user, "sessionId": session_id, "timestamp": "2026-01-02T03:04:06.000Z", "message": { "id": format!("msg-{assistant}"), "role": "assistant", "content": [{ "type": "text", "text": format!("re: {text}") }] } }));
        parent = Some((*assistant).to_owned());
    }
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    std::fs::write(folder.join(format!("{session_id}.jsonl")), text).unwrap();
}

pub fn start_app_in(cx: &mut TestAppContext, script: &Path, project: Project) -> (WindowHandle<Root>, Entity<AppView>, Entity<ChatView>) {
    start_app_with_root(cx, script, project, None)
}

pub fn start_app_with_root(cx: &mut TestAppContext, script: &Path, project: Project, projects_root: Option<PathBuf>) -> (WindowHandle<Root>, Entity<AppView>, Entity<ChatView>) {
    let (bridge, events) = Bridge::with_projects_root(node_launcher(script), projects_root).unwrap();
    let bridge = Rc::new(bridge);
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
    (window, app, chat)
}

pub fn start_app(cx: &mut TestAppContext, script: &Path) -> (WindowHandle<Root>, Entity<AppView>, Entity<ChatView>) {
    start_app_in(cx, script, temp_project("turn"))
}

pub fn type_message(cx: &mut TestAppContext, window: WindowHandle<Root>, text: &str) {
    draw(cx, window);
    cx.update_window(window.into(), |_, window, cx| {
        window.click("message", cx);
        window.input(text, cx);
    })
    .unwrap();
}

pub fn press(cx: &mut TestAppContext, window: WindowHandle<Root>, key: &str) {
    cx.update_window(window.into(), |_, window, cx| window.press(key, cx)).unwrap();
}
