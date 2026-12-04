    use super::*;

    fn fixture(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("cucicode-toolkit-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn finds_every_file_based_kind_with_the_right_names() {
        let project = fixture("kinds");
        let claude = project.join(".claude");
        write(&claude.join("agents/review.md"), "---\nname: code-reviewer\ndescription: Reviews\nmodel: sonnet\n---\nPrompt");
        write(&claude.join("skills/deploy/SKILL.md"), "---\ndescription: Deploys\n---\nSteps");
        write(&claude.join("skills/deploy/notes.md"), "not a skill");
        write(&claude.join("commands/frontend/component.md"), "Make a component");
        write(&claude.join("output-styles/terse.md"), "---\nname: Terse\n---\nBe brief");
        write(&claude.join("rules/api/rest.md"), "---\npaths: src/api/**\n---\n# REST rules");
        let root = Root { dir: &claude, base: &project, scope: ItemScope::Project, plugin: None };
        let items = scan_root(&root);
        fs::remove_dir_all(&project).unwrap();

        let find = |kind: ItemKind| items.iter().find(|item| item.kind == kind).expect("item of kind");
        assert_eq!(items.len(), 5);
        assert_eq!(find(ItemKind::Agent).name, "code-reviewer");
        assert_eq!(find(ItemKind::Agent).model.as_deref(), Some("sonnet"));
        assert_eq!(find(ItemKind::Agent).relative_path, ".claude/agents/review.md");
        assert_eq!(find(ItemKind::Skill).name, "deploy");
        assert_eq!(find(ItemKind::Skill).description.as_deref(), Some("Deploys"));
        assert_eq!(find(ItemKind::Command).name, "frontend:component");
        assert_eq!(find(ItemKind::Command).description.as_deref(), Some("Make a component"));
        assert_eq!(find(ItemKind::OutputStyle).name, "Terse");
        assert_eq!(find(ItemKind::Rule).name, "rules/api/rest.md");
        assert_eq!(find(ItemKind::Rule).description.as_deref(), Some("REST rules"));
        assert!(items.iter().all(|item| item.editable));
    }

    #[test]
    fn plugin_items_are_namespaced_read_only_and_have_no_rules() {
        let plugin = fixture("plugin");
        write(&plugin.join("agents/reviewer.md"), "---\ndescription: x\n---\n");
        write(&plugin.join("skills/ship/SKILL.md"), "body");
        write(&plugin.join("rules/ignored.md"), "ignored");
        let root = Root { dir: &plugin, base: &plugin, scope: ItemScope::Plugin, plugin: Some("tools") };
        let items = scan_root(&root);
        fs::remove_dir_all(&plugin).unwrap();
        let names: Vec<&str> = items.iter().map(|item| item.name.as_str()).collect();
        assert_eq!(names, vec!["tools:reviewer", "tools:ship"]);
        assert!(items.iter().all(|item| !item.editable && item.plugin.as_deref() == Some("tools")));
    }

    #[test]
    fn malformed_frontmatter_is_reported_not_dropped() {
        let project = fixture("broken");
        let claude = project.join(".claude");
        write(&claude.join("agents/broken.md"), "---\nname: [oops\n---\nbody");
        let root = Root { dir: &claude, base: &project, scope: ItemScope::Project, plugin: None };
        let items = scan_root(&root);
        fs::remove_dir_all(&project).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name, "broken");
        assert!(items[0].problem.as_deref().unwrap().contains("invalid YAML"));
    }
