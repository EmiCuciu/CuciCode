    use super::*;

    fn spec(parent: &Path, name: &str, template: Template) -> ScaffoldSpec {
        ScaffoldSpec { name: name.into(), parent: parent.into(), template, git_init: true, gitignore: true, claude_md: true, code_rules: true, stories: true, pipeline: true, predefined_routing: false }
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cucicode-scaffold-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn project_names_must_be_portable() {
        for name in ["my-app", "api_v2", "Shop.Web"] {
            assert!(check_name(name).is_ok(), "{name}");
        }
        for name in ["", "a b", "../x", ".hidden", "trailing.", "x/y", "x:y"] {
            assert!(check_name(name).is_err(), "{name:?}");
        }
    }

    #[test]
    fn gitignore_always_covers_env_files_but_keeps_the_example() {
        for template in [Template::Empty, Template::Node, Template::Python, Template::Rust] {
            let content = gitignore(template);
            assert!(content.contains("\n.env*\n") && content.contains("!.env.example"), "{template:?}");
            assert!(content.contains(".claude/settings.local.json"));
        }
        assert!(gitignore(Template::Node).contains("node_modules/"));
        assert!(gitignore(Template::Rust).contains("target/"));
    }

    #[test]
    fn scaffolds_a_node_project_with_everything_committed_and_env_ignored() {
        let parent = temp("node");
        let (root, results) = scaffold(&spec(&parent, "shop", Template::Node)).unwrap();
        assert!(results.iter().all(|result| result.ok), "{results:?}");
        for file in ["package.json", "src/index.js", ".gitignore", "CLAUDE.md", "Stories/archive/.gitkeep", ".claude/rules/cucicode-code-rules.md"] {
            assert!(root.join(file).is_file(), "{file} missing");
        }
        let settings: Value = serde_json::from_str(&fs::read_to_string(root.join(".claude/settings.json")).unwrap()).unwrap();
        assert_eq!(settings["outputStyle"], json!("Concise"));
        let cucicode: Value = serde_json::from_str(&fs::read_to_string(root.join(".claude/cucicode/settings.json")).unwrap()).unwrap();
        assert_eq!(cucicode["pipeline"]["approvals"]["plan"], json!(true));
        assert_eq!(cucicode["codeRules"]["enforce"]["secrets"], json!(true));
        assert!(cucicode.get("routing").is_none());
        assert!(git(&root, &["status", "--porcelain"]).unwrap().trim().is_empty());
        fs::write(root.join(".env"), "TOKEN=abc").unwrap();
        assert!(git(&root, &["status", "--porcelain"]).unwrap().trim().is_empty(), ".env must be ignored");
        assert!(git(&root, &["check-ignore", ".env.example"]).is_err(), ".env.example must not be ignored");
        fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn the_node_template_passes_its_own_test_command() {
        let parent = temp("node-test");
        let (root, _) = scaffold(&ScaffoldSpec { git_init: false, ..spec(&parent, "starter", Template::Node) }).unwrap();
        let output = std::process::Command::new("node").arg("--test").current_dir(&root).output().expect("run node");
        fs::remove_dir_all(parent).unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
    }

    #[test]
    fn java_packages_are_valid_identifiers() {
        assert_eq!(java_package("my-app"), "myapp");
        assert_eq!(java_package("Shop.Web"), "shopweb");
        assert_eq!(java_package("9lives"), "app9lives");
        assert_eq!(java_package("-"), "app");
    }

    #[test]
    fn scaffolds_a_java_project_whose_tests_pass_with_maven() {
        let parent = temp("java");
        let (root, results) = scaffold(&ScaffoldSpec { git_init: false, ..spec(&parent, "order-api", Template::Java) }).unwrap();
        assert!(results.iter().all(|result| result.ok), "{results:?}");
        for file in ["pom.xml", "src/main/java/com/example/orderapi/GreetingService.java", "src/test/java/com/example/orderapi/GreetingServiceTest.java"] {
            assert!(root.join(file).is_file(), "{file} missing");
        }
        assert!(fs::read_to_string(root.join("pom.xml")).unwrap().contains("<artifactId>order-api</artifactId>"));
        assert!(fs::read_to_string(root.join(".gitignore")).unwrap().contains("target/"));
        assert!(fs::read_to_string(root.join("CLAUDE.md")).unwrap().contains("mvn -q test"));
        let maven = if cfg!(windows) { "mvn.cmd" } else { "mvn" };
        match std::process::Command::new(maven).args(["-q", "test"]).current_dir(&root).output() {
            Ok(output) => assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout)),
            Err(error) => eprintln!("skipping the Maven run: {error}"),
        }
        fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn refuses_a_non_empty_folder_and_skips_unchecked_steps() {
        let parent = temp("existing");
        fs::create_dir_all(parent.join("taken")).unwrap();
        fs::write(parent.join("taken/file.txt"), "x").unwrap();
        assert!(scaffold(&spec(&parent, "taken", Template::Empty)).is_err());
        let minimal = ScaffoldSpec { git_init: false, gitignore: false, claude_md: false, code_rules: false, stories: false, pipeline: false, predefined_routing: true, ..spec(&parent, "bare", Template::Empty) };
        let (root, results) = scaffold(&minimal).unwrap();
        let steps: Vec<&str> = results.iter().map(|result| result.step.as_str()).collect();
        assert_eq!(steps, vec!["folder", "template", "claude_settings", "cucicode_settings"]);
        assert!(!root.join(".git").exists() && !root.join("CLAUDE.md").exists());
        fs::remove_dir_all(parent).unwrap();
    }
