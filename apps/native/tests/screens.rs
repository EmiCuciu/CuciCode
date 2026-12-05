mod common;

use std::path::{Path, PathBuf};

use common::{close, draw, isolate_config, rich_cli, start_app_with_root, temp_project, wait_until};
use cucicode_core::stories::NewStory;
use cucicode_native::chat::Link;
use cucicode_native::nav::Screen;
use cucicode_native::preferences::{DefaultKind, ThemeChoice};
use cucicode_native::AppView;
use gpui_kit::base::Root;
use gpui_kit::component::WindowExt;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, ElementId, Entity, TestAppContext, WindowHandle};
use serde_json::Value;

fn start(cx: &mut TestAppContext, name: &str) -> (WindowHandle<Root>, Entity<AppView>, PathBuf) {
    isolate_config();
    let project = temp_project(name);
    let folder = PathBuf::from(&project.path);
    let (window, app, _chat) = start_app_with_root(cx, &rich_cli(), project, None);
    (window, app, folder)
}

fn settings_file(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cucicode-native-settings-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("settings.json")
}

fn click(cx: &mut TestAppContext, window: WindowHandle<Root>, id: impl Into<ElementId> + Clone) {
    draw(cx, window);
    draw(cx, window);
    cx.update_window(window.into(), |_, window, cx| window.click(id, cx)).unwrap();
}

fn show(cx: &mut TestAppContext, window: WindowHandle<Root>, app: &Entity<AppView>, screen: Screen) {
    cx.update_window(window.into(), |_, window, cx| app.update(cx, |app, cx| app.show_screen(screen, window, cx))).unwrap();
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[gpui_kit::test]
fn the_sidebar_switches_between_the_screens_and_the_gear_opens_settings(cx: &mut TestAppContext) {
    let (window, app, _) = start(cx, "nav");
    for screen in [Screen::Usage, Screen::Stories, Screen::Addons, Screen::Settings] {
        click(cx, window, screen.entry_id());
        cx.read(|cx| assert_eq!(app.read(cx).screen(), screen));
    }
    click(cx, window, ("project", 0usize));
    cx.read(|cx| assert_eq!(app.read(cx).screen(), Screen::Chat));
    close(cx, window);
}

#[gpui_kit::test]
fn settings_store_prewarm_and_theme_in_the_shared_settings_file(cx: &mut TestAppContext) {
    let (window, app, _) = start(cx, "prefs");
    let file = settings_file("prefs");
    cx.update(|cx| app.update(cx, |app, _| app.use_settings_file(Some(file.clone()))));
    show(cx, window, &app, Screen::Settings);
    let settings = cx.read(|cx| app.read(cx).settings().cloned()).unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        settings.update(cx, |settings, cx| {
            settings.set_prewarm(false, window, cx);
            settings.set_theme(ThemeChoice::Light, window, cx);
        })
    })
    .unwrap();
    cx.read(|cx| {
        assert!(!app.read(cx).preferences().prewarm);
        assert_eq!(app.read(cx).preferences().theme, ThemeChoice::Light);
    });
    wait_until(cx, "the settings file", |_| file.exists() && read_json(&file)["native"]["theme"] == "light");
    let stored = read_json(&file);
    assert_eq!(stored["chat"]["prewarm"], false);
    close(cx, window);
}

#[gpui_kit::test]
fn with_prewarm_off_a_new_chat_does_not_start_its_session_until_the_first_message(cx: &mut TestAppContext) {
    let (window, app, _) = start(cx, "no-prewarm");
    show(cx, window, &app, Screen::Settings);
    let settings = cx.read(|cx| app.read(cx).settings().cloned()).unwrap();
    cx.update_window(window.into(), |_, window, cx| settings.update(cx, |settings, cx| settings.set_prewarm(false, window, cx))).unwrap();
    cx.update_window(window.into(), |_, window, cx| app.update(cx, |app, cx| app.new_chat(window, cx))).unwrap();
    let newest = cx.read(|cx| app.read(cx).tabs().active().map(|tab| tab.payload.clone())).unwrap();
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(newest.read(cx).link(), Link::Closed));
    close(cx, window);
}

#[gpui_kit::test]
fn the_defaults_are_stored_in_claude_codes_settings_and_new_chats_start_with_them(cx: &mut TestAppContext) {
    let config = isolate_config();
    let (window, app, _) = start(cx, "defaults");
    show(cx, window, &app, Screen::Settings);
    let settings = cx.read(|cx| app.read(cx).settings().cloned()).unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        settings.update(cx, |settings, cx| {
            settings.set_default(DefaultKind::Effort, "high".into(), window, cx);
            settings.set_default(DefaultKind::PermissionMode, "plan".into(), window, cx);
        })
    })
    .unwrap();
    wait_until(cx, "the user settings file", |_| config.join("settings.json").exists() && read_json(&config.join("settings.json"))["permissions"]["defaultMode"] == "plan");
    assert_eq!(read_json(&config.join("settings.json"))["effortLevel"], "high");
    cx.read(|cx| assert_eq!(app.read(cx).defaults().effort.as_deref(), Some("high")));
    cx.update_window(window.into(), |_, window, cx| app.update(cx, |app, cx| app.new_chat(window, cx))).unwrap();
    let chat = cx.read(|cx| app.read(cx).tabs().active().map(|tab| tab.payload.clone())).unwrap();
    cx.read(|cx| {
        assert_eq!(chat.read(cx).requested_effort(), Some("high"));
        assert_eq!(chat.read(cx).permission_mode(), "plan");
    });
    close(cx, window);
}

#[gpui_kit::test]
fn projects_can_be_reordered_and_removed_from_settings(cx: &mut TestAppContext) {
    let (window, app, _) = start(cx, "projects-a");
    let second = temp_project("projects-b");
    let (first_id, second_id) = (cx.read(|cx| app.read(cx).projects()[0].id.clone()), second.id.clone());
    cx.update_window(window.into(), |_, window, cx| {
        app.update(cx, |app, cx| {
            let mut list = app.projects().to_vec();
            list.push(second);
            app.set_projects(list, window, cx);
        })
    })
    .unwrap();
    show(cx, window, &app, Screen::Settings);
    draw(cx, window);
    cx.update_window(window.into(), |_, window, _| {
        assert!(window.try_find(("settings-project", 0usize)).is_some());
        assert!(window.try_find(("settings-project", 1usize)).is_some());
    })
    .unwrap();
    click(cx, window, ("project-up", 1usize));
    cx.read(|cx| assert_eq!(app.read(cx).projects().iter().map(|project| project.id.clone()).collect::<Vec<_>>(), [second_id.clone(), first_id.clone()]));
    click(cx, window, ("project-remove", 0usize));
    wait_until(cx, "the project to leave the list", |cx| app.read(cx).projects().iter().all(|project| project.id != second_id));
    close(cx, window);
}

#[gpui_kit::test]
fn the_usage_screen_reads_the_limits_and_totals(cx: &mut TestAppContext) {
    let (window, app, _) = start(cx, "usage");
    show(cx, window, &app, Screen::Usage);
    let usage = cx.read(|cx| app.read(cx).usage().cloned()).unwrap();
    wait_until(cx, "the usage report", |cx| usage.read(cx).report().is_some());
    draw(cx, window);
    cx.update_window(window.into(), |_, window, _| {
        assert!(window.try_find("usage").is_some());
        assert!(window.try_find("burn-rate").is_some());
    })
    .unwrap();
    close(cx, window);
}

#[gpui_kit::test]
fn stories_can_be_created_moved_and_archived_and_run_is_off(cx: &mut TestAppContext) {
    let (window, app, folder) = start(cx, "stories");
    std::fs::create_dir_all(folder.join("Stories")).unwrap();
    std::fs::write(folder.join("Stories/S-001-first.md"), "---\nid: S-001\ntitle: First\nstatus: todo\nfeature: core\n---\n\nText.\n").unwrap();
    show(cx, window, &app, Screen::Stories);
    let stories = cx.read(|cx| app.read(cx).stories().cloned()).unwrap();
    wait_until(cx, "the stories", |cx| stories.read(cx).stories().len() == 1);

    let draft = NewStory { title: "Second one".into(), feature: "core".into(), acceptance_criteria: vec!["works".into()], owned_files: Vec::new(), body: "More.".into() };
    cx.update_window(window.into(), |_, window, cx| stories.update(cx, |stories, cx| stories.create(draft, window, cx))).unwrap();
    wait_until(cx, "the new story", |cx| stories.read(cx).stories().len() == 2);
    assert!(folder.join("Stories/S-002-second-one.md").exists());
    cx.read(|cx| assert_eq!(stories.read(cx).selected_story(), Some("S-002")));

    cx.update_window(window.into(), |_, window, cx| stories.update(cx, |stories, cx| stories.set_status("S-001", "review", window, cx))).unwrap();
    wait_until(cx, "the status change", |cx| stories.read(cx).stories().iter().any(|story| story.id == "S-001" && story.status == "review"));
    assert!(std::fs::read_to_string(folder.join("Stories/S-001-first.md")).unwrap().contains("status: review"));

    cx.update(|cx| stories.update(cx, |stories, cx| stories.select("S-001", cx)));
    draw(cx, window);
    draw(cx, window);
    cx.update_window(window.into(), |_, window, _| {
        assert!(window.try_find("story-run").is_some());
        assert!(window.try_find("story-details").is_some());
    })
    .unwrap();

    cx.update_window(window.into(), |_, window, cx| stories.update(cx, |stories, cx| stories.archive("S-001", window, cx))).unwrap();
    wait_until(cx, "the archive", |cx| stories.read(cx).stories().iter().any(|story| story.id == "S-001" && story.archived));
    assert!(folder.join("Stories/archive/S-001-first.md").exists());
    close(cx, window);
}

#[gpui_kit::test]
fn an_addon_install_asks_for_confirmation_before_anything_runs(cx: &mut TestAppContext) {
    let (window, app, _) = start(cx, "addons");
    show(cx, window, &app, Screen::Addons);
    let addons = cx.read(|cx| app.read(cx).addons().cloned()).unwrap();
    cx.read(|cx| assert!(!addons.read(cx).catalog().addons.is_empty()));
    click(cx, window, ("addon-install", 0usize));
    let mut asked = false;
    for _ in 0..200 {
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| asked = window.has_active_dialog(cx)).unwrap();
        if asked {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(asked, "installing third-party code asks first");
    cx.read(|cx| assert!(addons.read(cx).message().is_none(), "nothing ran before the confirmation"));
    close(cx, window);
}
