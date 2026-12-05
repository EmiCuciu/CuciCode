//! In-process tool servers for a chat: tools the host answers itself, offered to the CLI as an SDK MCP server.
//! The CLI is told the server's name in `initialize` and `--mcp-config` (type "sdk") and sends its MCP traffic as
//! `mcp_message` control requests, which [`answer_message`] turns into JSON-RPC responses, as the Agent SDK does.

use std::sync::Arc;

use serde_json::{json, Map, Value};

use crate::chat::ChatOpen;
use crate::stage::BoxFuture;
use crate::stop::StopSignal;

/// The MCP protocol version answered when the client names none.
pub const MCP_PROTOCOL_VERSION: &str = "2025-06-18";

const NOT_FOUND_CODE: i64 = -32601;
const INVALID_PARAMS_CODE: i64 = -32602;
const NOTIFICATION_ACK_ID: i64 = 0;

/// One tool a server offers, with the JSON schema of its input.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

/// What a tool answers to the model: text, and whether it is an error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutput {
    pub text: String,
    pub is_error: bool,
}

impl ToolOutput {
    /// A normal answer.
    pub fn text(text: impl Into<String>) -> Self {
        Self { text: text.into(), is_error: false }
    }

    /// An answer the model reads as a failure.
    pub fn error(text: impl Into<String>) -> Self {
        Self { text: text.into(), is_error: true }
    }
}

/// Tools the host answers inside a chat's turn, with no extra model call.
pub trait ChatToolServer: Send + Sync {
    /// The MCP server name; the model sees its tools as `mcp__<name>__<tool>`.
    fn name(&self) -> String;

    /// The server version reported to the CLI.
    fn version(&self) -> String {
        "1.0.0".to_owned()
    }

    /// The tools on offer.
    fn tools(&self) -> Vec<ToolSpec>;

    /// Runs a tool; `stop` fires when the call is cancelled or the chat closes.
    fn call(&self, tool: &str, input: Value, stop: StopSignal) -> BoxFuture<ToolOutput>;

    /// Text that must reach the model with the user's next message, taken once; `None` when nothing is waiting.
    fn take_context(&self) -> Option<String> {
        None
    }
}

/// Picks the tool server of a chat from its open parameters, typed and as the host sent them; `None` offers no tools.
pub type ToolProvider = Arc<dyn Fn(&ChatOpen, &Value) -> Option<Arc<dyn ChatToolServer>> + Send + Sync>;

/// The names the model calls a server's tools by, for the chat's allowed tools.
pub fn tool_names(server: &dyn ChatToolServer) -> Vec<String> {
    let name = server.name();
    server.tools().into_iter().map(|tool| format!("mcp__{name}__{}", tool.name)).collect()
}

/// The `--mcp-config` value that declares SDK servers by name.
pub fn mcp_config(names: &[String]) -> Value {
    let servers: Map<String, Value> = names.iter().map(|name| (name.clone(), json!({ "type": "sdk", "name": name }))).collect();
    json!({ "mcpServers": servers })
}

fn result(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn failure(id: &Value, code: i64, message: String) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// Answers one JSON-RPC message of the CLI's MCP client: `initialize`, `ping`, `tools/list` and `tools/call`.
/// A notification (no id) is acknowledged the way the SDK acknowledges it.
pub async fn answer_message(server: &dyn ChatToolServer, message: &Value, stop: StopSignal) -> Value {
    let Some(id) = message.get("id").filter(|id| !id.is_null()) else {
        return result(&json!(NOTIFICATION_ACK_ID), json!({}));
    };
    let params = message.get("params").cloned().unwrap_or_else(|| json!({}));
    match message.get("method").and_then(Value::as_str).unwrap_or_default() {
        "initialize" => {
            let version = params.get("protocolVersion").and_then(Value::as_str).unwrap_or(MCP_PROTOCOL_VERSION);
            result(id, json!({ "protocolVersion": version, "capabilities": { "tools": {} }, "serverInfo": { "name": server.name(), "version": server.version() } }))
        }
        "ping" => result(id, json!({})),
        "tools/list" => {
            let tools: Vec<Value> = server.tools().into_iter().map(|tool| json!({ "name": tool.name, "description": tool.description, "inputSchema": tool.input_schema })).collect();
            result(id, json!({ "tools": tools }))
        }
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or_default().to_owned();
            if !server.tools().iter().any(|tool| tool.name == name) {
                return failure(id, INVALID_PARAMS_CODE, format!("Tool {name} not found"));
            }
            let input = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            let output = server.call(&name, input, stop).await;
            let mut content = Map::new();
            content.insert("content".into(), json!([{ "type": "text", "text": output.text }]));
            if output.is_error {
                content.insert("isError".into(), json!(true));
            }
            result(id, Value::Object(content))
        }
        other => failure(id, NOT_FOUND_CODE, format!("Method not found: {other}")),
    }
}

#[cfg(test)]
#[path = "../tests/unit/tools.rs"]
mod tests;
