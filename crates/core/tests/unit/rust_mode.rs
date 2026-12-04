    use serde_json::json;

    use super::*;

    fn project(name: &str, manifest: Option<&str>) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("cucicode-rust-mode-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        if let Some(text) = manifest {
            fs::write(dir.join(CARGO_MANIFEST), text).unwrap();
        }
        dir
    }

    fn settings(shared: Value, local: Value) -> ProjectSettings {
        ProjectSettings { shared: shared.as_object().cloned().unwrap_or_default(), local: local.as_object().cloned().unwrap_or_default() }
    }

    #[test]
    fn auto_follows_the_cargo_manifest_and_spots_a_workspace() {
        let crate_dir = project("crate", Some("[package]\nname = \"x\"\n"));
        let mode = resolve(&crate_dir, &settings(json!({}), json!({})));
        assert_eq!((mode.setting, mode.active, mode.workspace), (RustModeSetting::Auto, true, false));
        let workspace_dir = project("workspace", Some("[workspace]\nmembers = [\"a\"]\n"));
        assert!(resolve(&workspace_dir, &settings(json!({}), json!({}))).workspace);
        let plain = project("plain", None);
        assert!(!resolve(&plain, &settings(json!({}), json!({}))).active);
        for dir in [crate_dir, workspace_dir, plain] {
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn the_personal_setting_wins_and_turns_it_on_or_off() {
        let dir = project("forced", None);
        let on = resolve(&dir, &settings(json!({ "rust": { "mode": "off" } }), json!({ "rust": { "mode": "on", "strict": true } })));
        assert!(on.active && on.strict && !on.cargo);
        fs::write(dir.join(CARGO_MANIFEST), "[package]").unwrap();
        assert!(!resolve(&dir, &settings(json!({ "rust": { "mode": "off" } }), json!({}))).active);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn strict_mode_adds_formatting_and_pedantic_lints() {
        let dir = project("checks", Some("[package]"));
        let normal = resolve(&dir, &settings(json!({}), json!({})));
        assert_eq!(check_commands(&normal), vec![LINT, TEST]);
        let strict = RustMode { strict: true, ..normal };
        assert_eq!(check_commands(&strict)[0], FORMAT_CHECK);
        assert!(check_commands(&strict)[1].ends_with("-D warnings -W clippy::pedantic"));
        fs::remove_dir_all(dir).unwrap();
    }
