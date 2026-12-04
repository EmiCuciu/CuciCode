    use std::fs;

    use super::model::ItemKind;
    use super::*;

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Run with `cargo test real_machine -- --ignored --nocapture` to see what the scanner finds here.
    #[test]
    #[ignore = "reads the real Claude Code configuration of this machine"]
    fn real_machine_scan_prints_a_summary() {
        let project = std::env::var_os("CUCICODE_SCAN_PROJECT").map(PathBuf::from);
        let scan = scan(project.as_deref()).unwrap();
        let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
        for item in &scan.items {
            *counts.entry(format!("{}/{:?}", item.kind.label(), item.scope)).or_default() += 1;
        }
        println!("items: {counts:?}");
        println!("plugins: {}, marketplaces: {}", scan.plugins.len(), scan.marketplaces.len());
        for item in scan.items.iter().filter(|item| item.problem.is_some() || item.conflict.is_some()) {
            println!("  {} {} problem={:?} conflict={}", item.kind.label(), item.name, item.problem, item.conflict.is_some());
        }
    }

    #[test]
    fn scans_every_scope_and_reports_conflicts() {
        let root = std::env::temp_dir().join(format!("cucicode-scan-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let config = root.join("home").join(".claude");
        let project = root.join("project");
        let plugin = root.join("cache").join("fmt");
        let project_key = project.display().to_string().replace('\\', "/");

        write(&config.join("agents/reviewer.md"), "---\ndescription: user reviewer\n---\n");
        write(&config.join("CLAUDE.md"), "# My rules");
        write(&config.join("settings.json"), r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"notify.sh"}]}]},"enabledPlugins":{"fmt@team":true}}"#);
        write(&config.join("plugins/installed_plugins.json"), &serde_json::json!({ "plugins": { "fmt@team": [{ "scope": "user", "installPath": plugin }] } }).to_string());
        write(&root.join("home/.claude.json"), &serde_json::json!({ "mcpServers": { "github": { "command": "gh-mcp" } }, "projects": { project_key: { "mcpServers": { "github": { "command": "local-gh" } } } } }).to_string());
        write(&project.join(".claude/agents/reviewer.md"), "---\ndescription: project reviewer\n---\n");
        write(&project.join(".claude/settings.json"), r#"{"hooks":{"PreToolUse":[{"matcher":"Edit","hooks":[{"type":"command","command":"guard.sh"}]}]}}"#);
        write(&project.join(".mcp.json"), r#"{"mcpServers":{"postgres":{"command":"pg-mcp"}}}"#);
        write(&project.join("CLAUDE.md"), "# Project rules");
        write(&project.join("CLAUDE.local.md"), "# Mine");
        write(&plugin.join("skills/format/SKILL.md"), "---\ndescription: Formats code\n---\n");
        write(&plugin.join("hooks/hooks.json"), r#"{"hooks":{"PostToolUse":[{"hooks":[{"type":"command","command":"fmt.sh"}]}]}}"#);

        let settings = SettingsLocations { config_dir: config.clone(), managed_dir: root.join("managed"), read_os_policy: false };
        let locations = Locations { settings, user_state: root.join("home/.claude.json") };
        let scan = scan_locations(&locations, Some(&project)).unwrap();
        fs::remove_dir_all(&root).unwrap();

        let of = |kind: ItemKind| scan.items.iter().filter(|item| item.kind == kind).collect::<Vec<_>>();
        let agents = of(ItemKind::Agent);
        assert_eq!(agents.len(), 2);
        let winning = agents.iter().find(|agent| agent.conflict.as_ref().unwrap().wins).unwrap();
        assert_eq!(winning.scope, ItemScope::Project);

        let hooks = of(ItemKind::Hook);
        let hook_scopes: Vec<(ItemScope, &str)> = hooks.iter().map(|hook| (hook.scope, hook.name.as_str())).collect();
        assert!(hook_scopes.contains(&(ItemScope::User, "Stop")));
        assert!(hook_scopes.contains(&(ItemScope::Project, "PreToolUse · Edit")));
        assert!(hook_scopes.contains(&(ItemScope::Plugin, "PostToolUse")));

        let mcp = of(ItemKind::Mcp);
        assert_eq!(mcp.len(), 3);
        let github_winner = mcp.iter().find(|server| server.name == "github" && server.conflict.as_ref().unwrap().wins).unwrap();
        assert_eq!(github_winner.scope, ItemScope::Local);
        assert!(mcp.iter().any(|server| server.name == "postgres" && server.scope == ItemScope::Project && server.conflict.is_none()));

        let rules: Vec<(ItemScope, &str)> = of(ItemKind::Rule).iter().map(|rule| (rule.scope, rule.name.as_str())).collect();
        assert!(rules.contains(&(ItemScope::User, "CLAUDE.md")));
        assert!(rules.contains(&(ItemScope::Project, "CLAUDE.md")));
        assert!(rules.contains(&(ItemScope::Local, "CLAUDE.local.md")));

        let skills = of(ItemKind::Skill);
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].name, "fmt:format");
        assert!(!skills[0].editable);
        assert_eq!(scan.plugins.len(), 1);
        assert!(scan.plugins[0].enabled);
    }
