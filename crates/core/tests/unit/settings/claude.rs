    use serde_json::json;

    use super::*;

    fn source(scope: Scope, value: Value) -> SettingsSource {
        SettingsSource {
            scope,
            path: format!("{scope:?}.json"),
            value,
        }
    }

    fn find<'a>(resolved: &'a [ResolvedSetting], key: &str) -> &'a ResolvedSetting {
        resolved.iter().find(|setting| setting.key == key).expect("key should be resolved")
    }

    #[test]
    fn scalar_takes_the_highest_scope_that_defines_it() {
        let resolved = resolve(&[
            source(Scope::Local, json!({ "model": "opus" })),
            source(Scope::Project, json!({ "model": "sonnet", "outputStyle": "Concise" })),
            source(Scope::User, json!({ "model": "haiku", "effortLevel": "high" })),
        ]);
        assert_eq!(find(&resolved, "model").value, json!("opus"));
        assert_eq!(find(&resolved, "model").scope, Scope::Local);
        assert_eq!(find(&resolved, "model").merged_from, vec![Scope::Local]);
        assert_eq!(find(&resolved, "outputStyle").scope, Scope::Project);
        assert_eq!(find(&resolved, "effortLevel").scope, Scope::User);
    }

    #[test]
    fn arrays_are_combined_across_scopes_without_duplicates() {
        let resolved = resolve(&[
            source(Scope::Project, json!({ "permissions": { "allow": ["Bash(npm test)", "Read"] } })),
            source(Scope::User, json!({ "permissions": { "allow": ["Read", "Bash(git status)"], "deny": ["WebFetch"] } })),
        ]);
        let allow = find(&resolved, "permissions.allow");
        assert_eq!(allow.value, json!(["Bash(npm test)", "Read", "Bash(git status)"]));
        assert_eq!(allow.scope, Scope::Project);
        assert_eq!(allow.merged_from, vec![Scope::Project, Scope::User]);
        let deny = find(&resolved, "permissions.deny");
        assert_eq!(deny.scope, Scope::User);
        assert_eq!(deny.merged_from, vec![Scope::User]);
    }

    #[test]
    fn object_children_resolve_independently() {
        let resolved = resolve(&[
            source(Scope::Managed, json!({ "env": { "PROXY": "corp" } })),
            source(Scope::User, json!({ "env": { "PROXY": "mine", "DEBUG": "1" } })),
        ]);
        assert_eq!(find(&resolved, "env.PROXY").value, json!("corp"));
        assert_eq!(find(&resolved, "env.PROXY").scope, Scope::Managed);
        assert_eq!(find(&resolved, "env.DEBUG").scope, Scope::User);
    }

    #[test]
    fn schema_key_is_skipped_and_empty_objects_stay_whole() {
        let resolved = resolve(&[source(Scope::User, json!({ "$schema": "x", "hooks": {} }))]);
        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[0].key, "hooks");
    }

    fn temp_locations(name: &str) -> (PathBuf, SettingsLocations, PathBuf) {
        let base = std::env::temp_dir().join(format!("cucicode-set-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let locations = SettingsLocations { config_dir: base.join("home/.claude"), managed_dir: base.join("managed"), read_os_policy: false };
        let project = base.join("project");
        fs::create_dir_all(&project).unwrap();
        (base, locations, project)
    }

    #[test]
    fn set_value_creates_the_file_and_keeps_other_keys_in_order() {
        let (base, locations, project) = temp_locations("create");
        let file = project.join(".claude/settings.json");
        set_value(&locations, Scope::Project, Some(&project), "model", Some(json!("opus"))).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "{\n  \"model\": \"opus\"\n}\n");

        fs::write(&file, r#"{"zeta": 1, "model": "opus", "alpha": {"keep": true}}"#).unwrap();
        set_value(&locations, Scope::Project, Some(&project), "model", Some(json!("sonnet"))).unwrap();
        let text = fs::read_to_string(&file).unwrap();
        let positions: Vec<usize> = ["zeta", "model", "alpha"].iter().map(|key| text.find(key).unwrap()).collect();
        assert!(positions[0] < positions[1] && positions[1] < positions[2], "key order must be preserved: {text}");
        assert!(text.contains("\"sonnet\"") && text.contains("\"keep\": true"));
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn set_value_with_none_removes_only_that_key() {
        let (base, locations, project) = temp_locations("remove");
        let file = project.join(".claude/settings.local.json");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, r#"{"model":"opus","outputStyle":"Concise"}"#).unwrap();
        set_value(&locations, Scope::Local, Some(&project), "model", None).unwrap();
        assert_eq!(read_optional(&file).unwrap().unwrap(), json!({ "outputStyle": "Concise" }));
        set_value(&locations, Scope::Local, Some(&project), "absent", None).unwrap();
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn managed_scope_and_missing_project_are_refused() {
        let (base, locations, project) = temp_locations("refuse");
        assert!(set_value(&locations, Scope::Managed, Some(&project), "model", Some(json!("x"))).is_err());
        assert!(set_value(&locations, Scope::Project, None, "model", Some(json!("x"))).is_err());
        assert!(set_value(&locations, Scope::User, None, "", Some(json!("x"))).is_err());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn scope_files_lists_writable_files_even_when_missing() {
        let (base, locations, project) = temp_locations("files");
        set_value(&locations, Scope::User, None, "model", Some(json!("haiku"))).unwrap();
        let files = scope_files(&locations, Some(&project)).unwrap();
        let summary: Vec<(Scope, bool, bool)> = files.iter().map(|file| (file.scope, file.exists, file.writable)).collect();
        assert_eq!(summary, vec![(Scope::Local, false, true), (Scope::Project, false, true), (Scope::User, true, true)]);
        assert_eq!(Value::Object(files[2].value.clone()), json!({ "model": "haiku" }));
        assert!(files[0].value.is_empty());
        assert_eq!(scope_files(&locations, None).unwrap().len(), 1);
        fs::create_dir_all(project.join(".claude")).unwrap();
        fs::write(project.join(".claude").join("settings.json"), "[1, 2]").unwrap();
        let project_file = &scope_files(&locations, Some(&project)).unwrap()[1];
        assert!(project_file.exists && project_file.value.is_empty());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn managed_drop_ins_override_the_main_file_in_name_order() {
        let dir = std::env::temp_dir().join(format!("cucicode-managed-{}", std::process::id()));
        let drop_ins = dir.join("managed-settings.d");
        fs::create_dir_all(&drop_ins).unwrap();
        fs::write(dir.join("managed-settings.json"), r#"{"model":"a","outputStyle":"Concise"}"#).unwrap();
        fs::write(drop_ins.join("10-first.json"), r#"{"model":"b"}"#).unwrap();
        fs::write(drop_ins.join("20-second.json"), r#"{"model":"c"}"#).unwrap();
        let source = managed_file_source(&dir).unwrap().expect("managed source");
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(source.value, json!({ "model": "c", "outputStyle": "Concise" }));
        assert_eq!(source.scope, Scope::Managed);
    }
