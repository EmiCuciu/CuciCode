use super::*;

#[test]
fn drops_reserved_names_and_keeps_path_and_the_rest() {
    let env: BTreeMap<String, String> =
        [("PATH", "/x"), ("HOME", "/h"), ("ANTHROPIC_API_KEY", "k"), ("claude_x", "1"), ("JIRA_URL", "u")].into_iter().map(|(name, value)| (name.to_owned(), value.to_owned())).collect();
    let allowed = allowed_plugin_env(&env);
    assert_eq!(allowed.keys().map(String::as_str).collect::<Vec<_>>(), ["JIRA_URL", "PATH"]);
}
