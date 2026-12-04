    use super::*;

    #[test]
    fn host_tokens_are_private_and_mcp_secrets_are_not() {
        assert!(is_private("CUCICODE_GITHUB_TOKEN"));
        assert!(is_private("CUCICODE_BITBUCKET_TOKEN"));
        assert!(!is_private("GITHUB_TOKEN"));
        assert!(!is_private("POSTGRES_URL"));
    }

    #[test]
    fn accepts_environment_variable_style_names_only() {
        for name in ["GITHUB_TOKEN", "_X", "A1"] {
            assert!(check_name(name).is_ok(), "{name}");
        }
        for name in ["", "github_token", "1A", "A-B", "A B", "A$B"] {
            assert!(check_name(name).is_err(), "{name:?}");
        }
    }
