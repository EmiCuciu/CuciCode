    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cucicode-memory-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn put(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn roots(base: &Path) -> Roots {
        Roots { config: base.join("config"), managed: base.join("managed"), project: Some(base.join("project")) }
    }

    #[test]
    fn counts_what_each_session_loads() {
        let base = temp("overview");
        let roots = roots(&base);
        let project = roots.project.clone().unwrap();
        put(&project.join("CLAUDE.md"), "12345678");
        put(&project.join(".claude/rules/general.md"), "abcd");
        put(&project.join(".claude/rules/api.md"), "---\npaths: src/api/**\n---\nrules");
        let memory = memory_dir(&roots.config, &project);
        put(&memory.join("MEMORY.md"), &"- [a](a.md)\n".repeat(MEMORY_INDEX_LINES + 50));
        put(&memory.join("a.md"), "remembered");
        let files = overview(&roots).files;
        let find = |label: &str| files.iter().find(|entry| entry.label == label).unwrap();
        assert_eq!((find("CLAUDE.md").tokens, find("CLAUDE.md").loading), (2, Loading::Always));
        assert_eq!(find("general.md").loading, Loading::Always);
        assert_eq!((find("api.md").tokens, find("api.md").loading), (0, Loading::OnDemand));
        assert_eq!(find("MEMORY.md").tokens, estimate_tokens(&index_part(&find("MEMORY.md").text)));
        assert!(find("MEMORY.md").tokens < estimate_tokens(&find("MEMORY.md").text));
        assert_eq!(find("a.md").loading, Loading::OnDemand);
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn creates_and_deletes_memories_with_their_index_line() {
        let base = temp("create");
        let roots = roots(&base);
        let path = create(&roots, "testing-notes", "Run cargo test").unwrap();
        let index = path.parent().unwrap().join(MEMORY_INDEX);
        assert!(fs::read_to_string(&index).unwrap().contains("(testing-notes.md)"));
        assert!(create(&roots, "testing-notes", "again").is_err());
        assert!(create(&roots, "../escape", "x").is_err());
        delete(&roots, &path).unwrap();
        assert!(!path.exists());
        assert!(!fs::read_to_string(&index).unwrap().contains("testing-notes"));
        assert!(delete(&roots, &index).is_err());
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn writes_only_listed_editable_files() {
        let base = temp("write");
        let roots = roots(&base);
        let claude = roots.project.clone().unwrap().join("CLAUDE.md");
        put(&claude, "old");
        put(&roots.managed.join("CLAUDE.md"), "org");
        write(&roots, &claude, "new").unwrap();
        assert_eq!(fs::read_to_string(&claude).unwrap(), "new");
        assert!(write(&roots, &roots.managed.join("CLAUDE.md"), "x").is_err());
        assert!(write(&roots, &base.join("elsewhere.md"), "x").is_err());
        fs::remove_dir_all(&base).unwrap();
    }
