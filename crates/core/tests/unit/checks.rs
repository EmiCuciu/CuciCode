    use std::fs;

    use super::*;

    fn project(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("cucicode-checks-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn detects_node_scripts_with_the_right_package_manager() {
        let dir = project("node");
        fs::write(dir.join("package.json"), r#"{"scripts":{"test":"vitest run","build":"vite build","dev":"vite","lint":"eslint ."}}"#).unwrap();
        assert_eq!(detect(&dir), vec!["npm run lint", "npm run test", "npm run build"]);
        fs::write(dir.join("pnpm-lock.yaml"), "").unwrap();
        assert_eq!(detect(&dir), vec!["pnpm run lint", "pnpm run test", "pnpm run build"]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn skips_the_npm_placeholder_test_script_and_detects_other_stacks() {
        let dir = project("mixed");
        fs::write(dir.join("package.json"), r#"{"scripts":{"test":"echo \"Error: no test specified\" && exit 1"}}"#).unwrap();
        fs::write(dir.join("Cargo.toml"), "[package]").unwrap();
        fs::write(dir.join("go.mod"), "module x").unwrap();
        assert_eq!(detect(&dir), vec!["cargo test", "go test ./..."]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rust_mode_replaces_the_bare_cargo_test_unless_commands_are_configured() {
        let dir = project("rust-mode");
        fs::write(dir.join("Cargo.toml"), "[package]").unwrap();
        let empty = ProjectSettings { shared: serde_json::Map::new(), local: serde_json::Map::new() };
        let commands = commands_for(&dir, &empty);
        assert_eq!(commands.len(), 2);
        assert!(commands.iter().all(|command| command.starts_with("cargo ")) && !commands.contains(&"cargo test".to_owned()));
        let off = ProjectSettings { shared: serde_json::json!({ "rust": { "mode": "off" } }).as_object().cloned().unwrap(), local: serde_json::Map::new() };
        assert_eq!(commands_for(&dir, &off), vec!["cargo test"]);
        let configured = ProjectSettings { shared: serde_json::Map::new(), local: serde_json::json!({ "checks": { "commands": [" make check ", ""] } }).as_object().cloned().unwrap() };
        assert_eq!(commands_for(&dir, &configured), vec!["make check"]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn nothing_is_detected_in_an_unknown_project() {
        let dir = project("unknown");
        assert!(detect(&dir).is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn tail_keeps_the_end_and_says_what_was_cut() {
        assert_eq!(tail("short", 10), "short");
        let cut = tail("0123456789", 4);
        assert!(cut.ends_with("6789") && cut.contains("6 earlier characters"));
    }

    #[tokio::test]
    async fn runs_commands_in_order_and_stops_at_the_first_failure() {
        let dir = project("run");
        let commands = vec!["echo first".to_owned(), "exit 3".to_owned(), "echo never".to_owned()];
        let run = run(&dir, &commands).await.unwrap();
        assert!(!run.passed);
        assert_eq!(run.results.len(), 2);
        assert!(run.results[0].passed && run.results[0].output.contains("first"));
        assert_eq!(run.results[1].exit_code, Some(3));
        let ok = super::run(&dir, &["echo fine".to_owned()]).await.unwrap();
        assert!(ok.passed);
        assert!(super::run(&dir, &[]).await.unwrap().passed, "no checks configured counts as passing");
        fs::remove_dir_all(dir).unwrap();
    }
