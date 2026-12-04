    use super::*;

    fn entry(ts: u64, text: &str) -> ActivityEntry {
        ActivityEntry { ts, project_id: Some("p".into()), project_name: Some("App".into()), kind: ActivityKind::Stage, text: text.into(), needs_user: false }
    }

    #[test]
    fn appends_and_lists_newest_first_skipping_bad_lines_and_unknown_kinds() {
        let file = std::env::temp_dir().join(format!("cucicode-activity-{}.jsonl", std::process::id()));
        let _ = fs::remove_file(&file);
        assert!(list(&file, 10).unwrap().is_empty());
        append(&file, &entry(1, "first")).unwrap();
        let unknown_kind = r#"{"ts":1,"projectId":null,"projectName":null,"kind":"retired","text":"old"}"#;
        fs::write(&file, format!("{}not json\n{unknown_kind}\n", fs::read_to_string(&file).unwrap())).unwrap();
        append(&file, &entry(2, "second")).unwrap();
        let listed = list(&file, 10).unwrap();
        assert_eq!(listed.iter().map(|item| item.text.as_str()).collect::<Vec<_>>(), vec!["second", "first"]);
        assert_eq!(list(&file, 1).unwrap().len(), 1);
        assert!(append(&file, &entry(3, "  ")).is_err());
        fs::remove_file(&file).unwrap();
    }

    #[test]
    fn trims_the_file_once_it_grows_past_twice_the_limit() {
        let file = std::env::temp_dir().join(format!("cucicode-activity-trim-{}.jsonl", std::process::id()));
        let line = serde_json::to_string(&entry(0, "x")).unwrap();
        fs::write(&file, format!("{line}\n").repeat(KEEP * 2)).unwrap();
        append(&file, &entry(9, "last")).unwrap();
        let content = fs::read_to_string(&file).unwrap();
        assert_eq!(content.lines().count(), KEEP);
        assert!(content.ends_with("\"needsUser\":false}\n") && content.contains("last"));
        fs::remove_file(&file).unwrap();
    }
