    use super::*;

    #[test]
    fn item_files_and_settings_are_relevant() {
        for path in [
            r"C:\Users\me\.claude\agents\reviewer.md",
            r"C:\Users\me\.claude\skills\deploy\SKILL.md",
            r"C:\Users\me\.claude\skills\deploy",
            "/home/me/.claude/settings.json",
            "/work/app/.claude/settings.local.json",
            "/work/app/CLAUDE.md",
            "/work/app/.mcp.json",
            "/home/me/.claude/plugins/installed_plugins.json",
        ] {
            assert!(is_relevant(Path::new(path)), "{path} should trigger a rescan");
        }
    }

    #[test]
    fn transcripts_source_files_and_other_state_are_ignored() {
        for path in [
            r"C:\Users\me\.claude\projects\C--work-app\abc.jsonl",
            "/home/me/.claude/history.jsonl",
            "/home/me/.claude/.credentials.json",
            "/work/app/src/main.rs",
            "/work/app/package.json",
            "/home/me/.claude/cucicode/settings.local.json.tmp",
        ] {
            assert!(!is_relevant(Path::new(path)), "{path} should be ignored");
        }
    }

    #[test]
    fn only_existing_folders_are_watched_and_only_item_folders_recursively() {
        let base = std::env::temp_dir().join(format!("cucicode-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let config = base.join(".claude");
        let project = base.join("project");
        std::fs::create_dir_all(config.join("skills")).unwrap();
        std::fs::create_dir_all(config.join("projects")).unwrap();
        std::fs::create_dir_all(project.join(".claude")).unwrap();
        let found = targets(&config, Some(&project));
        std::fs::remove_dir_all(&base).unwrap();
        assert_eq!(found, vec![(config.clone(), false), (config.join("skills"), true), (project.clone(), false), (project.join(".claude"), true)]);
    }
