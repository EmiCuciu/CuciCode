use super::*;

fn no_bash() -> Option<String> {
    None
}

#[test]
fn starts_python_through_the_py_launcher_on_windows_then_python3_and_python() {
    let launches = script_launches("a.py", Platform::Windows, no_bash, "node").unwrap();
    assert_eq!(launches.iter().map(|launch| launch.file.as_str()).collect::<Vec<_>>(), ["py", "python3", "python"]);
    assert_eq!(launches[0].args, ["-3", "a.py"]);
    let unix = script_launches("a.py", Platform::Unix, no_bash, "node").unwrap();
    assert_eq!(unix.iter().map(|launch| launch.file.as_str()).collect::<Vec<_>>(), ["python3", "python"]);
}

#[test]
fn starts_javascript_through_node_and_shell_through_git_bash_on_windows() {
    assert_eq!(script_launches("a.mjs", Platform::Unix, no_bash, "node").unwrap()[0].file, "node");
    assert_eq!(script_launches("a.sh", Platform::Windows, || Some("C:/bash.exe".to_owned()), "node").unwrap()[0].file, "C:/bash.exe");
    assert!(script_launches("a.sh", Platform::Windows, no_bash, "node").unwrap_err().contains("Git Bash"));
}

#[test]
fn refuses_other_script_types() {
    assert!(script_launches("dir/a.rb", Platform::Unix, no_bash, "node").unwrap_err().starts_with("a.rb:"));
}

#[test]
fn passes_arguments_as_upper_case_arg_variables() {
    let env = arg_env(&[("ticket".to_owned(), "NEX-1".to_owned())].into_iter().collect());
    assert_eq!(env.get("ARG_TICKET").map(String::as_str), Some("NEX-1"));
}

#[test]
fn takes_the_microsoft_store_stub_as_a_missing_launcher_only_on_windows() {
    assert!(launcher_missing(true, None, Platform::Unix));
    assert!(launcher_missing(false, Some(WINDOWS_COMMAND_NOT_FOUND), Platform::Windows));
    assert!(!launcher_missing(false, Some(WINDOWS_COMMAND_NOT_FOUND), Platform::Unix));
    assert!(!launcher_missing(false, Some(1), Platform::Windows));
}
