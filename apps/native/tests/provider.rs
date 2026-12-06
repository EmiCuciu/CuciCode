use cucicode_native::provider::{agent_name, assistant_name, is_opencode, message_placeholder, provider_or_default, session_caption, session_provider, CLAUDE, OPENCODE, PROVIDERS};

#[test]
fn claude_is_the_provider_when_nothing_known_is_stored() {
    assert_eq!(provider_or_default(None), CLAUDE);
    assert_eq!(provider_or_default(Some("something-else")), CLAUDE);
    assert_eq!(provider_or_default(Some("opencode")), OPENCODE);
}

#[test]
fn the_picker_offers_claude_first_then_opencode() {
    let values: Vec<&str> = PROVIDERS.iter().map(|(value, _)| *value).collect();
    assert_eq!(values, [CLAUDE, OPENCODE]);
}

#[test]
fn names_follow_the_provider() {
    assert!(is_opencode(OPENCODE));
    assert!(!is_opencode(CLAUDE));
    assert_eq!(agent_name(OPENCODE), "OpenCode");
    assert_eq!(agent_name(CLAUDE), "Claude Code");
    assert_eq!(assistant_name(CLAUDE), "Claude");
}

#[test]
fn opencode_sessions_are_told_apart_by_their_id() {
    assert_eq!(session_provider("ses_abc"), OPENCODE);
    assert_eq!(session_provider("0b5c975e-1111"), CLAUDE);
    assert_eq!(session_caption("ses_abc", "2h ago"), "OpenCode · 2h ago");
    assert_eq!(session_caption("0b5c975e-1111", "2h ago"), "2h ago");
}

#[test]
fn the_message_box_names_who_answers() {
    assert_eq!(message_placeholder(OPENCODE), "Message OpenCode");
    assert_eq!(message_placeholder(CLAUDE), "Message Claude");
}
