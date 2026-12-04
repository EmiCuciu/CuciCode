    use super::*;

    #[test]
    fn prepends_once_and_keeps_the_existing_key_case() {
        let separator = if cfg!(windows) { ';' } else { ':' };
        let mut env = HashMap::from([("Path".to_owned(), format!("a{separator}b"))]);
        let dir = Path::new("shim");
        prepend_path(&mut env, dir);
        prepend_path(&mut env, dir);
        assert_eq!(env.get("Path").map(String::as_str), Some(format!("shim{separator}a{separator}b").as_str()));
        assert_eq!(env.len(), 1);
    }

    #[test]
    fn shims_forward_to_the_py_launcher() {
        let dir = std::env::temp_dir().join(format!("cucicode-shim-{}", std::process::id()));
        write_shims(&dir).unwrap();
        assert!(std::fs::read_to_string(dir.join("python3")).unwrap().contains("py -3"));
        assert!(std::fs::read_to_string(dir.join("python3.cmd")).unwrap().contains("py -3 %*"));
        let _ = std::fs::remove_dir_all(dir);
    }
