use super::*;

fn temp_project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cucicode-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn missing_file_reads_as_defaults() {
    let project = temp_project("defaults");
    assert_eq!(read_project_ui(&project).unwrap(), ProjectUiSettings::default());
    fs::remove_dir_all(&project).unwrap();
}

#[test]
fn write_round_trips_and_keeps_unrelated_keys() {
    let project = temp_project("roundtrip");
    let path = project_local_settings_path(&project);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, r#"{"version":1,"budgets":{"maxTurns":5},"timeline":{"density":"compact"}}"#).unwrap();
    let settings = ProjectUiSettings { hidden_categories: vec![EventCategory::Hook, EventCategory::System] };
    write_project_ui(&project, &settings).unwrap();
    assert_eq!(read_project_ui(&project).unwrap(), settings);
    let document = load_document(&path).unwrap();
    assert_eq!(document["budgets"]["maxTurns"], json!(5));
    assert_eq!(document["timeline"]["density"], json!("compact"));
    assert!(!project.join(".gitignore").exists(), "no .gitignore outside a git repository");
    fs::remove_dir_all(&project).unwrap();
}

#[test]
fn unknown_hidden_categories_are_dropped_without_failing_the_file() {
    let project = temp_project("unknown-categories");
    let path = project_local_settings_path(&project);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, r#"{"version":1,"timeline":{"hiddenCategories":["hook","retired",7,"thinking"]}}"#).unwrap();
    assert_eq!(read_project_ui(&project).unwrap(), ProjectUiSettings { hidden_categories: vec![EventCategory::Hook, EventCategory::Thinking] });
    fs::remove_dir_all(&project).unwrap();
}

#[test]
fn adds_the_local_file_to_gitignore_once_in_a_git_repository() {
    let project = temp_project("gitignore");
    fs::create_dir_all(project.join(".git")).unwrap();
    fs::write(project.join(".gitignore"), "node_modules/").unwrap();
    write_project_ui(&project, &ProjectUiSettings::default()).unwrap();
    write_project_ui(&project, &ProjectUiSettings::default()).unwrap();
    let ignore = fs::read_to_string(project.join(".gitignore")).unwrap();
    assert_eq!(ignore, format!("node_modules/\n{LOCAL_IGNORE_ENTRY}\n"));
    fs::remove_dir_all(&project).unwrap();
}

#[test]
fn project_settings_keep_shared_and_personal_apart_and_personal_wins() {
    let project = temp_project("sections");
    set_project_setting(&project, false, "git", Some(json!({ "maxParallelWorktrees": 2, "pushMode": "local" }))).unwrap();
    set_project_setting(&project, true, "git", Some(json!({ "maxParallelWorktrees": 4 }))).unwrap();
    let settings = read_project_settings(&project).unwrap();
    assert_eq!(settings.shared["git"]["pushMode"], json!("local"));
    assert_eq!(effective_setting(&settings, &["git", "maxParallelWorktrees"]), Some(json!(4)));
    assert_eq!(effective_setting(&settings, &["git", "pushMode"]), Some(json!("local")));
    assert_eq!(effective_setting(&settings, &["git", "missing"]), None);
    set_project_setting(&project, true, "git", None).unwrap();
    assert_eq!(effective_setting(&read_project_settings(&project).unwrap(), &["git", "maxParallelWorktrees"]), Some(json!(2)));
    assert!(set_project_setting(&project, false, "version", Some(json!(9))).is_err());
    fs::remove_dir_all(&project).unwrap();
}

#[test]
fn pipeline_state_round_trips_and_must_be_an_object() {
    let project = temp_project("state");
    let mut state = read_pipeline_state(&project).unwrap();
    assert!(state.as_object().unwrap().is_empty());
    state = json!({ "features": { "auth": { "stage": "plan" } } });
    write_pipeline_state(&project, state).unwrap();
    assert_eq!(read_pipeline_state(&project).unwrap()["features"]["auth"]["stage"], json!("plan"));
    assert!(write_pipeline_state(&project, json!([1, 2])).is_err());
    fs::remove_dir_all(&project).unwrap();
}

#[test]
fn user_settings_of_a_missing_file_are_empty() {
    let dir = temp_project("user-missing");
    assert!(read_user_settings(&dir.join("settings.json")).unwrap().is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn user_setting_round_trips_and_keeps_other_keys() {
    let dir = temp_project("user-roundtrip");
    let path = dir.join("settings.json");
    fs::write(&path, r#"{"version":1,"projects":[{"id":"a"}],"secretNames":["TOKEN"],"other":1}"#).unwrap();
    set_user_setting(&path, "chat", json!({ "timestamps": { "show": false } })).unwrap();
    let settings = read_user_settings(&path).unwrap();
    assert_eq!(settings["chat"]["timestamps"]["show"], json!(false));
    assert_eq!(settings["other"], json!(1));
    assert!(!settings.contains_key("projects"));
    let document = load_document(&path).unwrap();
    assert_eq!(document["projects"], json!([{ "id": "a" }]));
    assert_eq!(document["secretNames"], json!(["TOKEN"]));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn user_setting_refuses_reserved_keys_without_touching_the_file() {
    let dir = temp_project("user-reserved");
    let path = dir.join("settings.json");
    let original = r#"{"version":1,"projects":[],"secretNames":[]}"#;
    fs::write(&path, original).unwrap();
    for key in RESERVED_USER_KEYS {
        assert!(set_user_setting(&path, key, json!(2)).is_err());
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn user_settings_reject_a_file_from_a_newer_version() {
    let dir = temp_project("user-newer");
    let path = dir.join("settings.json");
    fs::write(&path, r#"{"version":99}"#).unwrap();
    assert!(read_user_settings(&path).is_err());
    assert!(set_user_setting(&path, "chat", json!({})).is_err());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn rejects_a_file_from_a_newer_version() {
    let project = temp_project("newer");
    let path = project_local_settings_path(&project);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, r#"{"version":99}"#).unwrap();
    assert!(read_project_ui(&project).is_err());
    fs::remove_dir_all(&project).unwrap();
}

#[test]
fn chat_provider_round_trips_in_the_personal_file() {
    let project = temp_project("chat-provider");
    assert_eq!(read_chat_provider(&project).unwrap(), ChatProviderChoice::default());
    let choice = ChatProviderChoice { provider: Some("opencode".into()), model: Some("opencode/big-pickle".into()) };
    write_chat_provider(&project, &choice).unwrap();
    assert_eq!(read_chat_provider(&project).unwrap(), choice);
    assert!(read_project_settings(&project).unwrap().shared.get("chatProvider").is_none());
    fs::remove_dir_all(&project).unwrap();
}
