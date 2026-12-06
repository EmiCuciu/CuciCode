use cucicode_agent::events::SessionSummary;
use cucicode_native::session_list::{clean_title, delete_params, filter_sessions, fork_params, forked_session_id, rename_params, SESSION_REFRESH_INTERVAL};
use serde_json::json;

fn session(id: &str, title: &str, first_prompt: Option<&str>) -> SessionSummary {
    SessionSummary {
        session_id: id.into(),
        title: title.into(),
        first_prompt: first_prompt.map(str::to_owned),
        last_modified: 0.0,
        created_at: None,
        git_branch: None,
        file_size: None,
        provider: None,
    }
}

#[test]
fn the_search_matches_titles_and_first_prompts_ignoring_case() {
    let sessions = vec![session("a", "Fix the Login form", None), session("b", "Untitled", Some("please add DARK mode")), session("c", "Release notes", Some("write them"))];
    let ids = |query: &str| filter_sessions(&sessions, query).into_iter().map(|session| session.session_id.as_str()).collect::<Vec<_>>();
    assert_eq!(ids("login"), ["a"]);
    assert_eq!(ids("dark"), ["b"]);
    assert_eq!(ids("  NOTES "), ["c"]);
    assert_eq!(ids(""), ["a", "b", "c"]);
    assert!(ids("nothing like this").is_empty());
}

#[test]
fn a_blank_title_is_not_a_title() {
    assert_eq!(clean_title("  New name  ").as_deref(), Some("New name"));
    assert_eq!(clean_title("   "), None);
    assert_eq!(clean_title(""), None);
}

#[test]
fn requests_carry_the_fields_the_engine_expects() {
    assert_eq!(rename_params("C:/work", "s1", "Title"), json!({ "cwd": "C:/work", "sessionId": "s1", "title": "Title" }));
    assert_eq!(delete_params("C:/work", "s1"), json!({ "cwd": "C:/work", "sessionId": "s1" }));
    assert_eq!(fork_params("C:/work", "s1"), json!({ "cwd": "C:/work", "sessionId": "s1" }));
    assert_eq!(forked_session_id(&json!({ "sessionId": "s2" })).as_deref(), Some("s2"));
    assert_eq!(forked_session_id(&json!({})), None);
}

#[test]
fn the_list_refreshes_on_a_named_interval() {
    assert!(SESSION_REFRESH_INTERVAL.as_secs() >= 5);
}
