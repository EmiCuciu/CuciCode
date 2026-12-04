    use super::*;

    fn roots(name: &str) -> (PathBuf, Roots) {
        let base = std::env::temp_dir().join(format!("cucicode-edit-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let roots = Roots { config: base.join("home/.claude"), managed: base.join("managed"), project: Some(base.join("project")) };
        fs::create_dir_all(&roots.config).unwrap();
        fs::create_dir_all(roots.project.as_ref().unwrap()).unwrap();
        (base, roots)
    }

    #[test]
    fn maps_names_to_files_per_kind() {
        let file = |kind, name| item_file(kind, name).unwrap().to_string_lossy().replace('\\', "/");
        assert_eq!(file(ItemKind::Agent, "code-reviewer"), "agents/code-reviewer.md");
        assert_eq!(file(ItemKind::Skill, "deploy"), "skills/deploy/SKILL.md");
        assert_eq!(file(ItemKind::Command, "frontend:component"), "commands/frontend/component.md");
        assert_eq!(file(ItemKind::OutputStyle, "terse"), "output-styles/terse.md");
        assert_eq!(file(ItemKind::Rule, "api/rest.md"), "rules/api/rest.md");
    }

    #[test]
    fn rejects_names_that_could_escape_the_folder() {
        for name in ["../evil", "a/b", "", ".hidden", "a b", "x:..:y"] {
            assert!(item_file(ItemKind::Agent, name).is_err(), "{name} should be rejected for an agent");
        }
        assert!(item_file(ItemKind::Command, "a:../b").is_err());
        assert!(item_file(ItemKind::Hook, "x").is_err());
    }

    #[test]
    fn create_write_read_delete_round_trip() {
        let (base, roots) = roots("roundtrip");
        let path = create(&roots, ItemKind::Agent, ItemScope::Project, "reviewer", "---\nname: reviewer\n---\nv1").unwrap();
        assert!(path.ends_with(".claude/agents/reviewer.md"));
        assert!(create(&roots, ItemKind::Agent, ItemScope::Project, "reviewer", "x").is_err(), "must not overwrite");
        write(&roots, &path, "v2").unwrap();
        assert_eq!(read(&roots, &path).unwrap(), "v2");
        delete(&roots, ItemKind::Agent, &path).unwrap();
        assert!(!path.exists());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn refuses_paths_outside_its_roots_and_inside_plugins() {
        let (base, roots) = roots("guard");
        let outside = base.join("elsewhere/secret.md");
        fs::create_dir_all(outside.parent().unwrap()).unwrap();
        fs::write(&outside, "secret").unwrap();
        assert!(read(&roots, &outside).is_err());
        assert!(write(&roots, &outside, "x").is_err());
        assert!(read(&roots, &roots.config.join("agents/../../../elsewhere/secret.md")).is_err());
        let plugin_file = roots.config.join("plugins/cache/p/agents/a.md");
        fs::create_dir_all(plugin_file.parent().unwrap()).unwrap();
        fs::write(&plugin_file, "plugin").unwrap();
        assert_eq!(read(&roots, &plugin_file).unwrap(), "plugin");
        assert!(write(&roots, &plugin_file, "x").is_err());
        assert!(delete(&roots, ItemKind::Agent, &plugin_file).is_err());
        let project = roots.project.clone().unwrap();
        fs::write(project.join("main.rs"), "code").unwrap();
        fs::write(project.join("CLAUDE.md"), "rules").unwrap();
        assert!(write(&roots, &project.join("main.rs"), "x").is_err(), "source files are not toolkit items");
        write(&roots, &project.join("CLAUDE.md"), "new rules").unwrap();
        let managed_file = roots.managed.join("CLAUDE.md");
        fs::create_dir_all(&roots.managed).unwrap();
        fs::write(&managed_file, "policy").unwrap();
        assert_eq!(read(&roots, &managed_file).unwrap(), "policy");
        assert!(write(&roots, &managed_file, "x").is_err());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn copying_an_agent_to_another_scope_renames_it_in_frontmatter() {
        let (base, roots) = roots("copy");
        let source = create(&roots, ItemKind::Agent, ItemScope::Project, "reviewer", "---\nname: reviewer\ndescription: d\n---\nname: stays\n").unwrap();
        let target = copy(&roots, ItemKind::Agent, &source, ItemScope::User, "my-reviewer", false).unwrap();
        assert!(source.exists());
        assert_eq!(fs::read_to_string(&target).unwrap(), "---\nname: my-reviewer\ndescription: d\n---\nname: stays\n");
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn moving_a_skill_takes_its_whole_folder() {
        let (base, roots) = roots("move");
        let source = create(&roots, ItemKind::Skill, ItemScope::User, "deploy", "steps").unwrap();
        fs::write(source.parent().unwrap().join("script.sh"), "echo hi").unwrap();
        let target = copy(&roots, ItemKind::Skill, &source, ItemScope::Project, "deploy", true).unwrap();
        assert!(!source.parent().unwrap().exists());
        assert_eq!(fs::read_to_string(&target).unwrap(), "steps");
        assert_eq!(fs::read_to_string(target.parent().unwrap().join("script.sh")).unwrap(), "echo hi");
        fs::remove_dir_all(base).unwrap();
    }
