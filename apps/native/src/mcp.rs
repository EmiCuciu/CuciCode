//! The MCP servers of a chat as `chat.info` reports them, and what the popover shows for each.

use serde_json::{json, Value};

/// Where a server stands, as Claude Code names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpStatus {
    Connected,
    Pending,
    NeedsAuth,
    Failed,
    Disabled,
}

impl McpStatus {
    /// The status named in an `mcp_status` answer; an unknown word counts as pending.
    pub fn parse(word: &str) -> Self {
        match word {
            "connected" => Self::Connected,
            "needs-auth" => Self::NeedsAuth,
            "failed" => Self::Failed,
            "disabled" => Self::Disabled,
            _ => Self::Pending,
        }
    }

    /// What the popover says next to the server.
    pub fn label(self) -> &'static str {
        match self {
            Self::Connected => "connected",
            Self::Pending => "connecting",
            Self::NeedsAuth => "needs sign-in",
            Self::Failed => "failed",
            Self::Disabled => "off",
        }
    }

    /// Whether the toggle shows the server as on.
    pub fn is_on(self) -> bool {
        self != Self::Disabled
    }
}

/// One MCP server of a chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServer {
    pub name: String,
    pub status: McpStatus,
    pub error: Option<String>,
}

/// The servers in a `chat.info` answer, in the order Claude Code lists them.
pub fn parse_mcp_servers(info: &Value) -> Vec<McpServer> {
    let Some(servers) = info.get("mcpServers").and_then(Value::as_array) else {
        return Vec::new();
    };
    servers
        .iter()
        .filter_map(|server| {
            let name = server.get("name")?.as_str()?.to_owned();
            let status = McpStatus::parse(server.get("status").and_then(Value::as_str).unwrap_or_default());
            Some(McpServer { name, status, error: server.get("error").and_then(Value::as_str).map(str::to_owned) })
        })
        .collect()
}

/// How many servers are connected, for the header button.
pub fn connected_count(servers: &[McpServer]) -> usize {
    servers.iter().filter(|server| server.status == McpStatus::Connected).count()
}

/// The `chat.toggleMcpServer` parameters.
pub fn toggle_params(chat_id: &str, server: &str, enabled: bool) -> Value {
    json!({ "chatId": chat_id, "server": server, "enabled": enabled })
}
