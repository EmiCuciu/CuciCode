use super::*;

fn saved(name: &str, value: &str, expand: bool) -> Saved {
    Saved { name: name.into(), value: value.into(), expand }
}

fn get<'a>(merged: &'a [(String, String)], name: &str) -> &'a str {
    merged.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map_or("", |(_, value)| value.as_str())
}

#[test]
fn expands_known_references_and_keeps_unknown_ones() {
    let known = HashMap::from([("USERPROFILE".to_owned(), ("USERPROFILE".to_owned(), r"C:\Users\me".to_owned()))]);
    assert_eq!(expand(r"%UserProfile%\bin;%NOPE%;50%", &known), r"C:\Users\me\bin;%NOPE%;50%");
}

#[test]
fn saved_values_replace_a_stale_inherited_one_and_user_beats_machine() {
    let inherited = vec![("JAVA_HOME".to_owned(), r"C:\gone\jdk-25".to_owned()), ("TERM".to_owned(), "x".to_owned())];
    let merged = merge(&inherited, &[saved("JAVA_HOME", r"C:\jdk-17", false)], &[saved("JAVA_HOME", r"C:\jdk-21", false)]);
    assert_eq!(get(&merged, "JAVA_HOME"), r"C:\jdk-21");
    assert_eq!(get(&merged, "TERM"), "x");
}

#[test]
fn path_is_machine_then_user_then_inherited_extras_without_duplicates() {
    let inherited = vec![("Path".to_owned(), r"C:\Windows;C:\repo\node_modules\.bin;c:\maven\bin".to_owned()), ("USERPROFILE".to_owned(), r"C:\Users\me".to_owned())];
    let merged = merge(&inherited, &[saved("Path", r"C:\Windows;C:\Windows\System32", true)], &[saved("Path", r"C:\Maven\bin;%USERPROFILE%\jdk\bin", true)]);
    assert_eq!(get(&merged, "PATH"), r"C:\Windows;C:\Windows\System32;C:\Maven\bin;C:\Users\me\jdk\bin;C:\repo\node_modules\.bin");
    assert_eq!(merged.iter().filter(|(key, _)| key.eq_ignore_ascii_case("PATH")).count(), 1);
}

#[test]
fn a_bloated_inherited_path_is_cut_so_cmd_can_still_use_it() {
    let inherited_path = (0..400).map(|index| format!(r"C:\inherited\tool-{index:04}\bin")).collect::<Vec<_>>().join(";");
    let inherited = vec![("Path".to_owned(), inherited_path)];
    let merged = merge(&inherited, &[saved("Path", r"C:\Windows", false)], &[saved("Path", r"C:\Maven\bin", false)]);
    let path = get(&merged, "PATH");
    assert!(path.len() <= MAX_PATH_CHARS, "{}", path.len());
    assert!(path.starts_with(r"C:\Windows;C:\Maven\bin;C:\inherited\tool-0000\bin"));
}

#[test]
fn without_saved_variables_the_inherited_environment_is_unchanged() {
    let inherited = vec![("Path".to_owned(), "a;b".to_owned())];
    assert_eq!(merge(&inherited, &[], &[]), inherited);
}

#[test]
fn the_login_shell_path_is_read_between_the_markers_and_noise_is_ignored() {
    assert_eq!(between_markers("Welcome!\n__CUCICODE_PATH__/opt/homebrew/bin:/usr/bin__CUCICODE_PATH__"), Some("/opt/homebrew/bin:/usr/bin"));
    assert_eq!(between_markers("__CUCICODE_PATH____CUCICODE_PATH__"), None);
    assert_eq!(between_markers("no markers"), None);
}
