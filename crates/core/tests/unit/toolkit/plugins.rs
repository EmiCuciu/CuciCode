    use std::fs;

    use super::*;

    fn fixture(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("cucicode-plugins-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn lists_installs_and_skips_those_for_other_projects() {
        let dir = fixture("installed");
        fs::write(
            dir.join("installed_plugins.json"),
            r#"{"version":2,"plugins":{
                "fmt@team":[{"scope":"user","installPath":"/cache/fmt/1.0.0","version":"1.0.0"}],
                "lint@team":[{"scope":"project","installPath":"/cache/lint","projectPath":"C:\\work\\app"},
                             {"scope":"project","installPath":"/cache/lint-other","projectPath":"C:\\work\\other"}],
                "old":{"installPath":"/cache/old"}}}"#,
        )
        .unwrap();
        let enabled = HashMap::from([("fmt@team".to_owned(), true)]);
        let plugins = installed(&dir, Some(Path::new("C:/Work/App/")), &enabled).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        let ids: Vec<(&str, &str, bool)> = plugins.iter().map(|plugin| (plugin.id.as_str(), plugin.path.as_str(), plugin.enabled)).collect();
        assert_eq!(ids, vec![("fmt@team", "/cache/fmt/1.0.0", true), ("lint@team", "/cache/lint", false), ("old", "/cache/old", false)]);
        assert_eq!(plugins[0].marketplace.as_deref(), Some("team"));
        assert_eq!(plugins[2].marketplace, None);
    }

    #[test]
    fn missing_files_mean_nothing_installed() {
        let dir = fixture("empty");
        assert!(installed(&dir, None, &HashMap::new()).unwrap().is_empty());
        assert!(marketplaces(&dir).unwrap().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reads_marketplaces_with_their_available_plugins() {
        let dir = fixture("markets");
        let market = dir.join("marketplaces").join("team");
        fs::create_dir_all(market.join(".claude-plugin")).unwrap();
        fs::write(market.join(".claude-plugin").join("marketplace.json"), r#"{"name":"team","plugins":[{"name":"fmt","description":"Formats"},{"name":"lint"}]}"#).unwrap();
        let known = serde_json::json!({ "team": { "source": { "source": "git", "url": "https://bitbucket.org/t/r.git" }, "installLocation": market, "lastUpdated": "2026-11-16T09:00:00Z" } });
        fs::write(dir.join("known_marketplaces.json"), known.to_string()).unwrap();
        let list = marketplaces(&dir).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "team");
        assert_eq!(list[0].source["url"], serde_json::json!("https://bitbucket.org/t/r.git"));
        assert_eq!(list[0].plugins.len(), 2);
        assert_eq!(list[0].plugins[0].description.as_deref(), Some("Formats"));
    }
