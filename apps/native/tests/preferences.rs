use std::fs;
use std::path::PathBuf;

use cucicode_core::settings::claude::{ResolvedSetting, Scope, SettingsLocations};
use cucicode_native::preferences::{defaults_from, load_preferences, preferences_from, save_default, save_prewarm, save_theme, AppPreferences, ChatDefaults, DefaultKind, ThemeChoice};
use serde_json::{json, Map, Value};

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cucicode-native-prefs-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn document(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap()
}

fn resolved(key: &str, value: Value) -> ResolvedSetting {
    ResolvedSetting { key: key.into(), value, scope: Scope::User, path: String::new(), merged_from: vec![Scope::User] }
}

fn locations(dir: &std::path::Path) -> SettingsLocations {
    SettingsLocations { config_dir: dir.join("config"), managed_dir: dir.join("managed"), read_os_policy: false }
}

#[test]
fn preferences_default_to_prewarm_on_and_a_dark_theme() {
    assert_eq!(preferences_from(&document(json!({}))), AppPreferences { prewarm: true, theme: ThemeChoice::Dark });
    assert_eq!(preferences_from(&document(json!({ "chat": { "prewarm": "yes" }, "native": { "theme": 3 } }))), AppPreferences::default());
}

#[test]
fn preferences_read_what_the_tauri_app_stores() {
    let read = preferences_from(&document(json!({ "chat": { "prewarm": false, "timestamps": { "show": true } }, "native": { "theme": "system" } })));
    assert_eq!(read, AppPreferences { prewarm: false, theme: ThemeChoice::System });
}

#[test]
fn theme_words_round_trip_and_unknown_words_are_the_default() {
    for choice in ThemeChoice::ALL {
        assert_eq!(ThemeChoice::parse(choice.as_str()), choice);
    }
    assert_eq!(ThemeChoice::parse("sepia"), ThemeChoice::Dark);
}

#[test]
fn saving_prewarm_and_theme_keeps_the_rest_of_the_settings_file() {
    let dir = folder("save");
    let path = dir.join("settings.json");
    fs::write(&path, r#"{ "version": 1, "projects": ["C:/a"], "chat": { "timestamps": { "show": false } }, "agent": { "engine": "rust" } }"#).unwrap();
    save_prewarm(&path, false).unwrap();
    save_theme(&path, ThemeChoice::Light).unwrap();
    let stored: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(stored["chat"], json!({ "timestamps": { "show": false }, "prewarm": false }));
    assert_eq!(stored["native"], json!({ "theme": "light" }));
    assert_eq!(stored["agent"], json!({ "engine": "rust" }));
    assert_eq!(stored["projects"], json!(["C:/a"]));
    assert_eq!(load_preferences(&path).unwrap(), AppPreferences { prewarm: false, theme: ThemeChoice::Light });
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_missing_settings_file_gives_the_defaults() {
    let dir = folder("missing");
    assert_eq!(load_preferences(&dir.join("none.json")).unwrap(), AppPreferences::default());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn chat_defaults_come_from_the_resolved_claude_settings() {
    let settings = vec![resolved("model", json!("opus")), resolved("effortLevel", json!("high")), resolved("permissions.defaultMode", json!("plan")), resolved("outputStyle", json!("Concise"))];
    assert_eq!(defaults_from(&settings), ChatDefaults { model: Some("opus".into()), effort: Some("high".into()), permission_mode: Some("plan".into()), output_style: None, chat_default: None });
    assert_eq!(defaults_from(&[resolved("model", json!(""))]), ChatDefaults::default());
    assert_eq!(defaults_from(&[]), ChatDefaults::default());
}

#[test]
fn defaults_are_written_to_the_user_settings_and_can_be_cleared() {
    let dir = folder("defaults");
    let places = locations(&dir);
    fs::create_dir_all(&places.config_dir).unwrap();
    fs::write(places.config_dir.join("settings.json"), r#"{ "permissions": { "allow": ["Read"] }, "theme": "dark" }"#).unwrap();
    save_default(&places, DefaultKind::Model, Some("sonnet")).unwrap();
    save_default(&places, DefaultKind::Effort, Some("max")).unwrap();
    save_default(&places, DefaultKind::PermissionMode, Some("acceptEdits")).unwrap();
    let read = || -> Value { serde_json::from_str(&fs::read_to_string(places.config_dir.join("settings.json")).unwrap()).unwrap() };
    let stored = read();
    assert_eq!(stored["model"], "sonnet");
    assert_eq!(stored["effortLevel"], "max");
    assert_eq!(stored["permissions"], json!({ "allow": ["Read"], "defaultMode": "acceptEdits" }));
    assert_eq!(stored["theme"], "dark");
    save_default(&places, DefaultKind::Model, None).unwrap();
    save_default(&places, DefaultKind::PermissionMode, None).unwrap();
    let cleared = read();
    assert!(cleared.get("model").is_none());
    assert_eq!(cleared["permissions"], json!({ "allow": ["Read"] }));
    fs::remove_dir_all(dir).unwrap();
}
