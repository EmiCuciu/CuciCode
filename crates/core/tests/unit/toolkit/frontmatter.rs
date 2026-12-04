    use serde_json::json;

    use super::*;

    #[test]
    fn reads_scalars_lists_and_nested_maps() {
        let document = parse("---\nname: reviewer\ndescription: Reviews diffs\ntools: Read, Grep\nmaxTurns: 5\nbackground: true\nskills:\n  - a\n  - b\nhooks:\n  Stop:\n    - matcher: x\n---\nBody text\n");
        assert_eq!(document.error, None);
        assert_eq!(document.body, "Body text\n");
        assert_eq!(document.frontmatter["name"], json!("reviewer"));
        assert_eq!(document.frontmatter["tools"], json!("Read, Grep"));
        assert_eq!(document.frontmatter["maxTurns"], json!(5));
        assert_eq!(document.frontmatter["background"], json!(true));
        assert_eq!(document.frontmatter["skills"], json!(["a", "b"]));
        assert_eq!(document.frontmatter["hooks"]["Stop"][0]["matcher"], json!("x"));
    }

    #[test]
    fn a_file_without_frontmatter_is_all_body() {
        let document = parse("# Rules\n\n--- not frontmatter\n");
        assert!(document.frontmatter.is_empty());
        assert_eq!(document.error, None);
        assert_eq!(document.body, "# Rules\n\n--- not frontmatter\n");
    }

    #[test]
    fn handles_windows_line_endings_and_a_byte_order_mark() {
        let document = parse("\u{feff}---\r\nname: x\r\n---\r\nBody\r\n");
        assert_eq!(document.frontmatter["name"], json!("x"));
        assert_eq!(document.body, "Body\r\n");
    }

    #[test]
    fn reports_unclosed_and_invalid_frontmatter() {
        assert!(parse("---\nname: x\nBody").error.unwrap().contains("not closed"));
        assert!(parse("---\nname: [unclosed\n---\nBody").error.unwrap().contains("invalid YAML"));
        assert!(parse("---\n- a\n- b\n---\n").error.unwrap().contains("key: value"));
    }

    #[test]
    fn empty_frontmatter_is_valid() {
        let document = parse("---\n---\nBody");
        assert!(document.frontmatter.is_empty());
        assert_eq!(document.error, None);
        assert_eq!(document.body, "Body");
    }
