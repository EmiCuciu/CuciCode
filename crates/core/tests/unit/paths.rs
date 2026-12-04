    use super::*;

    #[test]
    fn encodes_a_windows_path_the_way_claude_code_does() {
        assert_eq!(encode_project_path(Path::new(r"C:\WORK\CuciCode")), "C--WORK-CuciCode");
    }

    #[test]
    fn encodes_a_unix_path_with_dots_and_spaces() {
        assert_eq!(encode_project_path(Path::new("/home/me/my app.v2")), "-home-me-my-app-v2");
    }
