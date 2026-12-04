    use serde_json::json;

    use super::*;

    fn sample() -> Value {
        json!({
            "version": 1,
            "onboarding": "onboarding",
            "pipelines": ["pipelines/ship.yaml", "../escape.yaml"],
            "commands": [
                { "id": "ship", "label": "Ship", "pipeline": "ship" },
                { "id": "refresh", "label": "Refresh repo", "script": "scripts/refresh.py" },
                { "id": "review-now", "agent": "code-reviewer", "prompt": "Review {{args.what}}." },
                { "id": "bad", "script": "scripts/a.py", "skill": "b" },
                { "id": "ship", "skill": "again" },
                { "id": "outside", "script": "/etc/passwd" }
            ],
            "settings": [
                { "id": "mode", "type": "select", "options": ["normal", "full-auto"], "default": "normal", "env": "ORCH_MODE" },
                { "id": "team", "type": "select", "options_script": { "script": "scripts/linear-options.py", "args": { "what": "teams" } }, "env": "LINEAR_TEAM", "context": true, "label": "Linear team" },
                { "id": "billing", "type": "text", "env": "ANTHROPIC_API_KEY" }
            ],
            "secrets": [
                { "env": "BITBUCKET_EMAIL", "label": "Email", "masked": false },
                { "env": "BITBUCKET_API_TOKEN", "url": "https://id.atlassian.com" },
                { "env": "CLAUDE_CODE_OAUTH_TOKEN" }
            ],
            "derived": [
                { "env": "ATLASSIAN_MCP_AUTH", "basic": ["BITBUCKET_EMAIL", "BITBUCKET_API_TOKEN"] },
                { "env": "OTHER", "basic": ["BITBUCKET_EMAIL", "MISSING"] }
            ]
        })
    }

    #[test]
    fn reads_commands_settings_secrets_and_reports_broken_entries() {
        let manifest = parse(&sample());
        assert_eq!(manifest.commands.iter().map(|command| command.id.as_str()).collect::<Vec<_>>(), ["ship", "refresh", "review-now"]);
        assert_eq!(manifest.commands[2].prompt.as_deref(), Some("Review {{args.what}}."));
        assert_eq!(manifest.settings.iter().map(|setting| setting.id.as_str()).collect::<Vec<_>>(), ["mode", "team"]);
        assert_eq!(manifest.secrets.iter().map(|secret| secret.env.as_str()).collect::<Vec<_>>(), ["BITBUCKET_EMAIL", "BITBUCKET_API_TOKEN"]);
        assert!(!manifest.secrets[0].masked);
        assert_eq!(manifest.derived.len(), 1);
        assert_eq!(manifest.onboarding.as_deref(), Some("onboarding"));
        assert_eq!(manifest.pipelines, ["pipelines/ship.yaml"]);
        let problems = manifest.problems.join("\n");
        for expected in ["\"bad\" needs exactly one", "\"ship\" is declared twice", "\"outside\": the script must be inside", "\"billing\"", "CLAUDE_CODE_OAUTH_TOKEN", "derived \"OTHER\"", "../escape.yaml"] {
            assert!(problems.contains(expected), "missing {expected} in {problems}");
        }
    }

    #[test]
    fn a_chosen_value_wins_only_while_it_is_valid() {
        let manifest = parse(&sample());
        let mode = &manifest.settings[0];
        assert_eq!(setting_value(mode, &Map::new()), SettingValue::Text("normal".into()));
        let chosen = json!({ "mode": "full-auto", "team": "ENG" }).as_object().cloned().unwrap_or_default();
        assert_eq!(setting_value(mode, &chosen), SettingValue::Text("full-auto".into()));
        let stale = json!({ "mode": "turbo" }).as_object().cloned().unwrap_or_default();
        assert_eq!(setting_value(mode, &stale), SettingValue::Text("normal".into()));
        assert_eq!(setting_value(&manifest.settings[1], &chosen), SettingValue::Text("ENG".into()));
        assert_eq!(settings_context(&manifest, &chosen), "# Project settings\n\nChosen for this project in CuciCode:\n\n- Linear team: ENG (also in $LINEAR_TEAM)");
        assert_eq!(settings_context(&manifest, &Map::new()), "");
    }

    #[test]
    fn reads_tasks_prs_mockups_and_when() {
        let manifest = parse(&json!({
            "tasks": { "list": { "script": "scripts/tasks.py" }, "input": "ticket", "pipelines": [{ "kind": "bug", "pipeline": "bugfix" }, { "pipeline": "ship-ticket" }] },
            "prs": { "script": "scripts/branch-prs.py" },
            "mockups": { "pull": { "script": "scripts/mockup-pull.py" }, "attach": { "script": "../attach.py" } },
            "settings": [
                { "id": "tracker", "options": ["linear", "kaneo"], "default": "linear" },
                { "id": "kaneo-project", "type": "text", "when": { "tracker": "kaneo" } },
                { "id": "orphan", "type": "text", "when": { "missing": "x" } }
            ]
        }));
        let tasks = manifest.tasks.as_ref().unwrap();
        assert_eq!(tasks.list.script, "scripts/tasks.py");
        assert_eq!(tasks.pipelines[0], TaskPipeline { kind: Some("bug".into()), pipeline: "bugfix".into() });
        assert_eq!(manifest.prs.as_ref().map(|prs| prs.script.as_str()), Some("scripts/branch-prs.py"));
        let mockups = manifest.mockups.as_ref().unwrap();
        assert!(mockups.pull.is_some() && mockups.attach.is_none());
        let problems = manifest.problems.join("\n");
        assert!(problems.contains("mockups.attach") && problems.contains("unknown setting \"missing\""), "{problems}");
        let kaneo = &manifest.settings[1];
        assert!(!applies(kaneo, &manifest.settings, &Map::new()));
        let chosen = json!({ "tracker": "kaneo" }).as_object().cloned().unwrap_or_default();
        assert!(applies(kaneo, &manifest.settings, &chosen));
        assert_eq!(active_settings(&manifest, &chosen).map(|setting| setting.id.as_str()).collect::<Vec<_>>(), ["tracker", "kaneo-project"]);
    }

    #[test]
    fn kinds_are_typed_and_values_keep_to_their_setting_kind() {
        let manifest = parse(&json!({
            "commands": [{ "id": "go", "script": "scripts/go.py", "args": [{ "name": "what", "type": "toggle" }, { "name": "why", "type": "odd" }] }],
            "settings": [
                { "id": "fast", "type": "toggle", "default": "yes" },
                { "id": "limit", "type": "number", "default": 3 },
                { "id": "note", "type": "text" }
            ]
        }));
        let command = &manifest.commands[0];
        assert_eq!(command.kind, CommandKind::Script);
        assert_eq!(command.args.iter().map(|arg| arg.kind).collect::<Vec<_>>(), [ArgKind::Toggle, ArgKind::Line]);
        assert_eq!(manifest.settings.iter().map(|setting| setting.kind).collect::<Vec<_>>(), [SettingKind::Toggle, SettingKind::Number, SettingKind::Text]);
        assert_eq!(manifest.settings[0].default, SettingValue::Toggle(false));
        let chosen = json!({ "fast": true, "limit": "many", "note": 4 }).as_object().cloned().unwrap_or_default();
        assert_eq!(setting_value(&manifest.settings[0], &chosen), SettingValue::Toggle(true));
        assert_eq!(setting_value(&manifest.settings[1], &chosen).text(), "3");
        assert_eq!(setting_value(&manifest.settings[2], &chosen), SettingValue::Text(String::new()));
        assert_eq!(serde_json::to_value(&manifest.settings[1]).unwrap()["default"], json!(3));
    }

    #[test]
    fn billing_runtime_and_private_names_are_reserved() {
        for name in ["ANTHROPIC_API_KEY", "CLAUDE_CODE_USE_BEDROCK", "PATH", "Path", "NODE_OPTIONS", "CUCICODE_GITHUB_TOKEN"] {
            assert!(reserved_env(name), "{name}");
        }
        for name in ["LINEAR_API_KEY", "ORCH_MODE", "ATLASSIAN_MCP_AUTH"] {
            assert!(!reserved_env(name), "{name}");
        }
    }
