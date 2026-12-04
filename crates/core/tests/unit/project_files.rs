    use super::*;
    use std::fs;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cucicode-files-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "x").unwrap();
    }

    #[test]
    fn walks_a_folder_without_git_and_skips_build_output() {
        let root = temp_dir("plain");
        write(&root.join("src/main.rs"));
        write(&root.join("README.md"));
        write(&root.join("node_modules/pkg/index.js"));
        write(&root.join("target/debug/out"));
        assert_eq!(list(&root, MAX_PROJECT_FILES), vec!["README.md".to_owned(), "src/main.rs".to_owned()]);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn lists_repos_inside_a_parent_folder_with_their_prefix() {
        let root = temp_dir("parent");
        let repo = root.join("service");
        write(&repo.join("src/App.java"));
        write(&repo.join("ignored.log"));
        fs::write(repo.join(".gitignore"), "*.log\n").unwrap();
        crate::git_ops::git(&repo, &["init", "-q"]).unwrap();
        write(&root.join("notes/todo.md"));
        let files = list(&root, MAX_PROJECT_FILES);
        assert!(files.contains(&"service/src/App.java".to_owned()));
        assert!(files.contains(&"service/.gitignore".to_owned()));
        assert!(files.contains(&"notes/todo.md".to_owned()));
        assert!(!files.iter().any(|file| file.ends_with("ignored.log")));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn stops_at_the_limit() {
        let root = temp_dir("limit");
        for index in 0..5 {
            write(&root.join(format!("f{index}.txt")));
        }
        assert_eq!(list(&root, 3).len(), 3);
        fs::remove_dir_all(&root).unwrap();
    }
