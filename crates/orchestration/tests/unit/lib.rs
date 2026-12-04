    use std::fs;

    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cucicode-orch-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn encodes_basic_auth_like_the_atlassian_header_expects() {
        assert_eq!(base64(b"me@x.ro:token"), "bWVAeC5ybzp0b2tlbg==");
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(base64(b"abc"), "YWJj");
        assert_eq!(base64(b""), "");
    }

    #[test]
    fn builds_keys_derived_values_settings_and_repos_without_reserved_names() {
        let manifest = manifest::parse(&json!({
            "secrets": [{ "env": "BITBUCKET_EMAIL" }, { "env": "BITBUCKET_API_TOKEN" }, { "env": "LINEAR_API_KEY" }],
            "derived": [{ "env": "ATLASSIAN_MCP_AUTH", "basic": ["BITBUCKET_EMAIL", "BITBUCKET_API_TOKEN"] }],
            "settings": [{ "id": "mode", "options": ["normal", "full-auto"], "default": "normal", "env": "ORCH_MODE" }]
        }));
        let stored = HashMap::from([("BITBUCKET_EMAIL", "me@x.ro"), ("BITBUCKET_API_TOKEN", "token")]);
        let chosen = json!({ "mode": "full-auto" }).as_object().cloned().unwrap_or_default();
        let claude_env = vec![("JAVA_HOME".to_owned(), "C:/jdk".to_owned()), ("ANTHROPIC_API_KEY".to_owned(), "sk".to_owned())];
        let env = environment(&manifest, &chosen, |name| stored.get(name).map(|value| (*value).to_owned()), &[PathBuf::from("/w/api")], &claude_env);
        assert_eq!(env.get("ATLASSIAN_MCP_AUTH").map(String::as_str), Some("bWVAeC5ybzp0b2tlbg=="));
        assert_eq!(env.get("ORCH_MODE").map(String::as_str), Some("full-auto"));
        assert_eq!(env.get("ORCH_REPOS").map(String::as_str), Some("[\"/w/api\"]"));
        assert_eq!(env.get("JAVA_HOME").map(String::as_str), Some("C:/jdk"));
        assert!(!env.contains_key("LINEAR_API_KEY"));
        assert!(!env.contains_key("ANTHROPIC_API_KEY"));
        assert_eq!(mode(&manifest, &chosen), "full-auto");
        assert_eq!(mode(&manifest, &Map::new()), "normal");
    }

    #[test]
    fn a_product_folder_stands_for_the_repos_inside_it() {
        let root = temp("repos");
        for repo in ["api", "web", "tools/scripts"] {
            fs::create_dir_all(root.join(repo).join(".git")).unwrap();
        }
        fs::create_dir_all(root.join("node_modules/pkg/.git")).unwrap();
        fs::create_dir_all(root.join("api/.claude")).unwrap();
        fs::write(root.join("api/.claude/repo.json"), r#"{"components":[{"id":"api-backend"}]}"#).unwrap();
        let states = repo_states(&root);
        let names: Vec<&str> = states.iter().map(|state| state.name.as_str()).collect();
        assert_eq!(names, ["api", "scripts", "web"]);
        assert!(states[0].onboarded && !states[2].onboarded);
        assert_eq!(states[0].components, ["api-backend"]);
        assert_eq!(repos(&root.join("api")), vec![root.join("api")]);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn the_user_keeps_only_the_repos_they_need_and_sees_folders_without_git() {
        let root = temp("choice");
        for repo in ["service", "ui", "mobile"] {
            fs::create_dir_all(root.join(repo).join(".git")).unwrap();
        }
        fs::create_dir_all(root.join("designs")).unwrap();
        let elsewhere = temp("choice-elsewhere");
        fs::create_dir_all(elsewhere.join(".git")).unwrap();

        set_repo_included(&root, &root.join("mobile"), false).unwrap();
        add_repo(&root, &elsewhere).unwrap();
        assert!(add_repo(&root, &root.join("designs")).is_err());

        assert_eq!(repos(&root), vec![root.join("service"), root.join("ui"), elsewhere.clone()]);
        let states = repo_states(&root);
        let summary: Vec<(&str, bool, bool, bool)> = states.iter().map(|state| (state.name.as_str(), state.git, state.included, state.added)).collect();
        let elsewhere_name = elsewhere.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(summary, vec![("mobile", true, false, false), ("service", true, true, false), ("ui", true, true, false), (elsewhere_name.as_str(), true, true, true), ("designs", false, false, false)]);

        set_repo_included(&root, &elsewhere, false).unwrap();
        set_repo_included(&root, &root.join("mobile"), true).unwrap();
        assert_eq!(repos(&root), vec![root.join("mobile"), root.join("service"), root.join("ui")]);
        assert_eq!(repo_choice(&root).unwrap(), RepoChoice::default());
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(elsewhere);
    }

    #[test]
    fn settings_for_the_other_tracker_reach_no_session() {
        let manifest = manifest::parse(&json!({
            "settings": [
                { "id": "tracker", "options": ["linear", "kaneo"], "default": "linear", "env": "TRACKER" },
                { "id": "linear-team", "type": "text", "env": "LINEAR_TEAM", "context": true, "label": "Linear team", "when": { "tracker": "linear" } },
                { "id": "kaneo-workspace", "type": "text", "env": "KANEO_WORKSPACE", "context": true, "label": "Kaneo workspace", "when": { "tracker": "kaneo" } }
            ]
        }));
        let chosen = json!({ "tracker": "kaneo", "linear-team": "NEX", "kaneo-workspace": "web" }).as_object().cloned().unwrap_or_default();
        let env = environment(&manifest, &chosen, |_| None, &[], &[]);
        assert_eq!(env.get("KANEO_WORKSPACE").map(String::as_str), Some("web"));
        assert!(!env.contains_key("LINEAR_TEAM"));
        let context = manifest::settings_context(&manifest, &chosen);
        assert!(context.contains("Kaneo workspace: web") && !context.contains("NEX"));
    }

    #[test]
    fn reads_pipeline_files_and_reports_broken_ones() {
        let plugin = temp("pipelines");
        fs::create_dir_all(plugin.join("pipelines")).unwrap();
        fs::write(plugin.join("pipelines/ship.yaml"), "name: ship\nstages:\n  - id: commit\n    script: scripts/commit.py\n    args: { message: \"{{inputs.title}}\" }\n").unwrap();
        fs::write(plugin.join("pipelines/broken.yaml"), "name: [unclosed\n").unwrap();
        let sources = pipeline_sources(&plugin, &["pipelines/ship.yaml".into(), "pipelines/broken.yaml".into(), "pipelines/missing.yaml".into()]);
        assert_eq!(sources[0].definition.as_ref().and_then(|value| value.pointer("/stages/0/args/message")).and_then(Value::as_str), Some("{{inputs.title}}"));
        assert!(sources[1].error.as_deref().is_some_and(|error| error.contains("YAML")));
        assert!(sources[2].error.is_some());
        let _ = fs::remove_dir_all(plugin);
    }
