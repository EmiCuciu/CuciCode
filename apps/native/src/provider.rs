//! Who runs a chat: Claude Code on the Claude subscription, or OpenCode with its free models. The choice is made per
//! chat in the composer and remembered per project in the project's personal CuciCode settings.

/// The engine's name for Claude Code chats.
pub const CLAUDE: &str = "claude";
/// The engine's name for OpenCode chats.
pub const OPENCODE: &str = "opencode";

/// The providers the picker offers, as the engine names them and as the person reads them.
pub const PROVIDERS: [(&str, &str); 2] = [(CLAUDE, "Claude"), (OPENCODE, "OpenCode · free")];

/// The provider of a stored session, told apart by OpenCode's session ids.
pub fn session_provider(session_id: &str) -> &'static str {
    if cucicode_agent::opencode_sessions::is_opencode_session(session_id) {
        OPENCODE
    } else {
        CLAUDE
    }
}

/// The line under a session's title: how old it is, with the provider named for an OpenCode session.
pub fn session_caption(session_id: &str, age: &str) -> String {
    if is_opencode(session_provider(session_id)) {
        format!("{} · {age}", agent_name(OPENCODE))
    } else {
        age.to_owned()
    }
}

/// The hint in the empty message box of a chat of `provider`.
pub fn message_placeholder(provider: &str) -> String {
    format!("Message {}", assistant_name(provider))
}

/// Whether `provider` runs the chat in OpenCode.
pub fn is_opencode(provider: &str) -> bool {
    provider == OPENCODE
}

/// The provider stored for a project, or Claude when nothing known is stored.
pub fn provider_or_default(stored: Option<&str>) -> &'static str {
    PROVIDERS.iter().map(|(value, _)| *value).find(|value| Some(*value) == stored).unwrap_or(CLAUDE)
}

/// The name of the program that answers in a chat of `provider`.
pub fn agent_name(provider: &str) -> &'static str {
    if is_opencode(provider) {
        "OpenCode"
    } else {
        "Claude Code"
    }
}

/// The name the person addresses in a chat of `provider`.
pub fn assistant_name(provider: &str) -> &'static str {
    if is_opencode(provider) {
        "OpenCode"
    } else {
        "Claude"
    }
}
