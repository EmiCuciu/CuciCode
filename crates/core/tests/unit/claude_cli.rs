    use super::*;

    #[test]
    fn parses_health_lines_and_skips_the_rest() {
        let output = "Checking MCP server health…\n\nclaude.ai Gmail: https://gmailmcp.googleapis.com/mcp/v1 - ✔ Connected\nclaude.ai Slack: https://mcp.slack.com/mcp - ! Needs authentication\ngithub: npx -y @mcp/server-github - ✗ Failed to connect\nodd: thing - something else\n";
        let health = parse_mcp_list(output);
        assert_eq!(health.len(), 4);
        assert_eq!(health[0], McpHealth { name: "claude.ai Gmail".into(), target: "https://gmailmcp.googleapis.com/mcp/v1".into(), status: McpStatus::Connected, detail: "Connected".into() });
        assert_eq!(health[1].status, McpStatus::NeedsAuth);
        assert_eq!(health[2].status, McpStatus::Failed);
        assert_eq!(health[2].target, "npx -y @mcp/server-github");
        assert_eq!(health[3].status, McpStatus::Unknown);
    }

    #[test]
    fn rejects_names_that_could_be_read_as_flags_or_shell_text() {
        for name in ["", "--scope", "-x", "a b", "a;b", "a$(x)"] {
            assert!(check_name("server", name).is_err(), "{name:?} should be rejected");
        }
        for name in ["github", "fmt@team-tools", "my_server.v2"] {
            assert!(check_name("server", name).is_ok(), "{name:?} should be accepted");
        }
    }

    #[test]
    fn project_scopes_need_a_project_and_bad_input_never_reaches_the_cli() {
        assert!(mcp_add(CliScope::Project, "x", &serde_json::json!({}), None).is_err());
        assert!(mcp_add(CliScope::User, "x", &serde_json::json!("not an object"), None).is_err());
        assert!(mcp_remove(CliScope::Local, "x", None).is_err());
        assert!(marketplace_add("--evil", CliScope::User, None).is_err());
        assert!(marketplace_add("two words", CliScope::User, None).is_err());
        assert!(plugin(PluginAction::Install, "-rf", CliScope::User, None).is_err());
    }
