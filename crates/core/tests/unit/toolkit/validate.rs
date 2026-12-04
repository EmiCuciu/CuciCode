    use super::*;

    fn errors(problems: &[Problem]) -> Vec<&str> {
        problems.iter().filter(|problem| problem.severity == Severity::Error).filter_map(|problem| problem.field.as_deref()).collect()
    }

    #[test]
    fn a_complete_agent_has_no_problems() {
        let content = "---\nname: reviewer\ndescription: Reviews diffs\nmodel: sonnet\neffort: high\nisolation: worktree\n---\nReview the diff.";
        assert!(validate(ItemKind::Agent, content).is_empty());
    }

    #[test]
    fn an_agent_needs_name_and_description_and_valid_enums() {
        let problems = validate(ItemKind::Agent, "---\neffort: extreme\npermissionMode: yolo\n---\nBody");
        assert_eq!(errors(&problems), vec!["name", "description", "effort", "permissionMode"]);
    }

    #[test]
    fn unknown_fields_and_models_are_warnings_not_errors() {
        let problems = validate(ItemKind::Agent, "---\nname: a\ndescription: b\nmodel: gpt-4\ncolour: red\n---\nBody");
        assert!(errors(&problems).is_empty());
        let warned: Vec<&str> = problems.iter().filter_map(|problem| problem.field.as_deref()).collect();
        assert_eq!(warned, vec!["model", "colour"]);
    }

    #[test]
    fn full_model_ids_are_accepted() {
        assert!(validate(ItemKind::Agent, "---\nname: a\ndescription: b\nmodel: claude-sonnet-5-5\n---\nBody").is_empty());
    }

    #[test]
    fn a_skill_without_description_or_body_gets_warnings() {
        let problems = validate(ItemKind::Skill, "---\ncontext: fork\n---\n");
        assert!(errors(&problems).is_empty());
        assert_eq!(problems.len(), 2);
    }

    #[test]
    fn broken_yaml_is_the_only_problem_reported() {
        let problems = validate(ItemKind::Skill, "---\nname: [x\n---\nBody");
        assert_eq!(problems.len(), 1);
        assert!(problems[0].message.contains("invalid YAML"));
    }

    #[test]
    fn rules_may_have_no_frontmatter_and_no_body_warning() {
        assert!(validate(ItemKind::Rule, "").is_empty());
        assert!(validate(ItemKind::Rule, "---\npaths: src/**\n---\n# Rules").is_empty());
    }
