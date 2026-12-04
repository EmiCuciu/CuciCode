    use serde_json::Map;

    use super::*;

    fn item(kind: ItemKind, scope: ItemScope, name: &str) -> ToolkitItem {
        ToolkitItem {
            id: format!("{}:{scope:?}:{name}", kind.label()),
            kind,
            scope,
            name: name.to_owned(),
            description: None,
            model: None,
            path: String::new(),
            relative_path: String::new(),
            plugin: None,
            frontmatter: Map::new(),
            detail: Map::new(),
            editable: true,
            problem: None,
            conflict: None,
        }
    }

    fn winner(items: &[ToolkitItem], kind: ItemKind, name: &str) -> ItemScope {
        items.iter().find(|item| item.kind == kind && item.name == name && item.conflict.as_ref().is_some_and(|conflict| conflict.wins)).unwrap().scope
    }

    #[test]
    fn project_agent_beats_user_agent_but_user_skill_beats_project_skill() {
        let mut items = vec![
            item(ItemKind::Agent, ItemScope::User, "reviewer"),
            item(ItemKind::Agent, ItemScope::Project, "reviewer"),
            item(ItemKind::Skill, ItemScope::User, "deploy"),
            item(ItemKind::Skill, ItemScope::Project, "deploy"),
        ];
        annotate(&mut items);
        assert_eq!(winner(&items, ItemKind::Agent, "reviewer"), ItemScope::Project);
        assert_eq!(winner(&items, ItemKind::Skill, "deploy"), ItemScope::User);
        assert_eq!(items[0].conflict.as_ref().unwrap().other_ids, vec![items[1].id.clone()]);
    }

    #[test]
    fn local_mcp_server_beats_project_and_user() {
        let mut items = vec![
            item(ItemKind::Mcp, ItemScope::User, "github"),
            item(ItemKind::Mcp, ItemScope::Local, "github"),
            item(ItemKind::Mcp, ItemScope::Project, "github"),
        ];
        annotate(&mut items);
        assert_eq!(winner(&items, ItemKind::Mcp, "github"), ItemScope::Local);
        assert!(items.iter().all(|entry| entry.conflict.is_some()));
    }

    #[test]
    fn unique_names_hooks_and_rules_have_no_conflict() {
        let mut items = vec![
            item(ItemKind::Agent, ItemScope::User, "a"),
            item(ItemKind::Agent, ItemScope::Project, "b"),
            item(ItemKind::Hook, ItemScope::User, "Stop"),
            item(ItemKind::Hook, ItemScope::Project, "Stop"),
            item(ItemKind::Rule, ItemScope::User, "CLAUDE.md"),
            item(ItemKind::Rule, ItemScope::Project, "CLAUDE.md"),
        ];
        annotate(&mut items);
        assert!(items.iter().all(|entry| entry.conflict.is_none()));
    }

    #[test]
    fn a_command_is_shadowed_by_a_skill_with_the_same_name() {
        let mut items = vec![item(ItemKind::Command, ItemScope::Project, "ship"), item(ItemKind::Skill, ItemScope::User, "ship")];
        annotate(&mut items);
        let conflict = items[0].conflict.as_ref().unwrap();
        assert!(!conflict.wins);
        assert_eq!(conflict.winner_id, items[1].id);
        assert!(conflict.reason.contains("skill takes precedence"));
        assert!(items[1].conflict.is_none());
    }
