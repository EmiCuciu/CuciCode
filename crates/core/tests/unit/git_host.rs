    #[test]
    fn builds_repository_creation_requests_and_reads_the_clone_url() {
        let (github, _) = create_repo_call(NewRepoHost::GitHub, "", "shop");
        assert_eq!(github.url, "https://api.github.com/user/repos");
        assert_eq!(github.body, json!({ "name": "shop", "private": true }));
        assert_eq!(create_repo_call(NewRepoHost::GitHub, "acme", "shop").0.url, "https://api.github.com/orgs/acme/repos");
        let (bitbucket, fallback) = create_repo_call(NewRepoHost::Bitbucket, "team", "Shop");
        assert_eq!(bitbucket.url, "https://api.bitbucket.org/2.0/repositories/team/shop");
        assert_eq!(fallback, "https://bitbucket.org/team/shop.git");
        assert_eq!(clone_url(&json!({ "clone_url": "https://github.com/me/shop.git" })).as_deref(), Some("https://github.com/me/shop.git"));
        let links = json!({ "links": { "clone": [{ "name": "ssh", "href": "git@bitbucket.org:team/shop.git" }, { "name": "https", "href": "https://me@bitbucket.org/team/shop.git" }] } });
        assert_eq!(clone_url(&links).as_deref(), Some("https://bitbucket.org/team/shop.git"));
        assert_eq!(clone_url(&json!({})), None);
    }

    use super::*;

    fn remote(url: &str) -> Remote {
        parse_remote(url).unwrap_or_else(|| panic!("{url} should parse"))
    }

    #[test]
    fn parses_the_common_remote_url_forms() {
        assert_eq!(remote("https://github.com/acme/app.git"), Remote { kind: HostKind::GitHub, domain: "github.com".into(), owner: "acme".into(), repo: "app".into() });
        assert_eq!(remote("git@github.com:acme/app.git"), remote("https://github.com/acme/app"));
        assert_eq!(remote("ssh://git@bitbucket.org/team/service.git").kind, HostKind::Bitbucket);
        assert_eq!(remote("https://user:token@bitbucket.org/team/service/"), Remote { kind: HostKind::Bitbucket, domain: "bitbucket.org".into(), owner: "team".into(), repo: "service".into() });
        assert_eq!(remote("ssh://git@github.example.com:2222/platform/tools.git"), Remote { kind: HostKind::GitHub, domain: "github.example.com".into(), owner: "platform".into(), repo: "tools".into() });
        assert_eq!(remote("https://gitlab.com/group/sub/project.git"), Remote { kind: HostKind::Other, domain: "gitlab.com".into(), owner: "group/sub".into(), repo: "project".into() });
    }

    #[test]
    fn rejects_urls_without_host_owner_and_repository() {
        for url in ["", "../local/repo", r"C:\repos\origin.git", "https://github.com/onlyowner", "localhost:repo"] {
            assert_eq!(parse_remote(url), None, "{url:?}");
        }
    }

    #[test]
    fn builds_the_github_request_including_enterprise_hosts() {
        let call = pull_request_call(&remote("git@github.com:acme/app.git"), "story/S-001", "main", "S-001: login", "Body").unwrap();
        assert_eq!(call.url, "https://api.github.com/repos/acme/app/pulls");
        assert_eq!(call.body, json!({ "title": "S-001: login", "head": "story/S-001", "base": "main", "body": "Body" }));
        assert_eq!(call.token_name, GITHUB_TOKEN);
        let enterprise = pull_request_call(&remote("https://github.example.com/platform/tools.git"), "b", "main", "t", "").unwrap();
        assert_eq!(enterprise.url, "https://github.example.com/api/v3/repos/platform/tools/pulls");
    }

    #[test]
    fn builds_the_bitbucket_request_and_refuses_other_hosts() {
        let call = pull_request_call(&remote("git@bitbucket.org:team/service.git"), "story/S-002", "develop", "S-002", "Body").unwrap();
        assert_eq!(call.url, "https://api.bitbucket.org/2.0/repositories/team/service/pullrequests");
        assert_eq!(call.body["source"]["branch"]["name"], json!("story/S-002"));
        assert_eq!(call.body["destination"]["branch"]["name"], json!("develop"));
        assert_eq!(call.token_name, BITBUCKET_TOKEN);
        assert!(pull_request_call(&remote("https://gitlab.com/g/p.git"), "b", "main", "t", "").is_err());
    }

    #[test]
    fn reads_the_link_and_the_error_from_either_host() {
        assert_eq!(pull_request_link(&json!({ "html_url": "https://github.com/acme/app/pull/7" })).as_deref(), Some("https://github.com/acme/app/pull/7"));
        assert_eq!(pull_request_link(&json!({ "links": { "html": { "href": "https://bitbucket.org/t/s/pull-requests/3" } } })).as_deref(), Some("https://bitbucket.org/t/s/pull-requests/3"));
        assert_eq!(pull_request_link(&json!({})), None);
        assert_eq!(api_error(&json!({ "message": "Validation Failed", "errors": [{ "message": "A pull request already exists" }] })), "Validation Failed: A pull request already exists");
        assert_eq!(api_error(&json!({ "error": { "message": "Branch not found" } })), "Branch not found");
    }
