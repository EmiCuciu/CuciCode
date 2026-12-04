    use super::*;

    const ORIGIN: Origin = Origin { scope: ItemScope::Project, path: "/p/.claude/settings.json", relative_path: ".claude/settings.json", plugin: None, editable: true };

    #[test]
    fn expands_each_hook_handler_into_an_item() {
        let settings = json!({
            "PreToolUse": [
                { "matcher": "Bash", "hooks": [{ "type": "command", "command": "guard.sh", "timeout": 10 }, { "type": "http", "url": "http://x" }] },
                { "hooks": [{ "type": "prompt", "prompt": "check" }] }
            ],
            "Stop": [{ "hooks": [{ "type": "command", "command": "done.sh" }] }]
        });
        let items = hooks(&settings, &ORIGIN);
        assert_eq!(items.len(), 4);
        assert_eq!(items[0].name, "PreToolUse · Bash");
        assert_eq!(items[0].detail["run"], json!("guard.sh"));
        assert_eq!(items[0].detail["timeout"], json!(10));
        assert_eq!(items[1].detail["type"], json!("http"));
        assert_eq!(items[2].name, "PreToolUse");
        assert_eq!(items[2].id, "hook:/p/.claude/settings.json#PreToolUse/1/0");
        assert_eq!(items[3].name, "Stop");
    }

    #[test]
    fn describes_servers_without_exposing_secret_values() {
        let servers = json!({
            "github": { "command": "npx", "args": ["-y", "server-github"], "env": { "GITHUB_TOKEN": "ghp_secret" } },
            "linear": { "type": "http", "url": "https://mcp.linear.app/mcp", "headers": { "Authorization": "Bearer secret" } },
            "legacy": { "url": "https://x/sse" }
        });
        let items = mcp_servers(&servers, &ORIGIN);
        let find = |name: &str| items.iter().find(|item| item.name == name).unwrap();
        assert_eq!(find("github").detail["transport"], json!("stdio"));
        assert_eq!(find("github").description.as_deref(), Some("npx -y server-github"));
        assert_eq!(find("github").detail["envKeys"], json!(["GITHUB_TOKEN"]));
        assert_eq!(find("linear").detail["transport"], json!("http"));
        assert_eq!(find("linear").detail["headerKeys"], json!(["Authorization"]));
        assert_eq!(find("legacy").detail["transport"], json!("http"));
        let serialized = serde_json::to_string(&items).unwrap();
        assert!(!serialized.contains("ghp_secret") && !serialized.contains("Bearer secret"));
    }

    #[test]
    fn ignores_values_of_the_wrong_shape() {
        assert!(hooks(&json!([]), &ORIGIN).is_empty());
        assert!(mcp_servers(&json!("nope"), &ORIGIN).is_empty());
    }
