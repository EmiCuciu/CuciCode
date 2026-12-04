//! The files of a project, for the chat's `@` picker: what git tracks or would track in each repo, or a plain walk where there is no repo.

use std::path::{Path, PathBuf};

use walkdir::WalkDir;

use crate::git_ops::git_optional;

pub const MAX_PROJECT_FILES: usize = 20_000;
const SKIPPED_DIRS: &[&str] = &[".git", "node_modules", "target", "dist", "build", ".venv", "__pycache__", ".idea", ".gradle"];

fn relative(root: &Path, path: &Path) -> Option<String> {
    path.strip_prefix(root).ok().map(|relative| relative.to_string_lossy().replace('\\', "/"))
}

fn skipped(name: &str) -> bool {
    SKIPPED_DIRS.contains(&name)
}

fn git_files(repo: &Path) -> Option<Vec<String>> {
    let listed = git_optional(repo, &["ls-files", "--cached", "--others", "--exclude-standard", "-z"])?;
    Some(listed.split('\0').filter(|line| !line.is_empty()).map(str::to_owned).collect())
}

fn is_repo(dir: &Path) -> bool {
    dir.join(".git").exists()
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>, limit: usize) {
    let entries = WalkDir::new(dir).follow_links(false).into_iter().filter_entry(|entry| !(entry.file_type().is_dir() && skipped(&entry.file_name().to_string_lossy())));
    for entry in entries.flatten() {
        if out.len() >= limit {
            return;
        }
        if entry.file_type().is_file() {
            if let Some(path) = relative(root, entry.path()) {
                out.push(path);
            }
        }
    }
}

fn collect(root: &Path, dir: &Path, out: &mut Vec<String>, limit: usize) {
    if out.len() >= limit {
        return;
    }
    if is_repo(dir) {
        if let Some(files) = git_files(dir) {
            let prefix = relative(root, dir).filter(|prefix| !prefix.is_empty());
            out.extend(files.into_iter().map(|file| prefix.as_ref().map_or_else(|| file.clone(), |prefix| format!("{prefix}/{file}"))).take(limit - out.len()));
            return;
        }
    }
    let Ok(children) = std::fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<PathBuf> = children.flatten().map(|entry| entry.path()).collect();
    children.sort();
    for child in children {
        if out.len() >= limit {
            return;
        }
        let name = child.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        if child.is_dir() {
            if skipped(&name) {
                continue;
            }
            if is_repo(&child) {
                collect(root, &child, out, limit);
            } else {
                walk(root, &child, out, limit);
            }
        } else if let Some(path) = relative(root, &child) {
            out.push(path);
        }
    }
}

/// Up to `limit` file paths under `root`, relative to it with `/` separators, sorted; each repo inside lists what git tracks or would track.
pub fn list(root: &Path, limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    collect(root, root, &mut out, limit);
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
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
}
