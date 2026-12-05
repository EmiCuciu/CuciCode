//! The control requests a chat sends the `claude` CLI, and its answers as typed values.
//!
//! Each builder returns the `request` object; [`crate::protocol::control_request`] adds the envelope. Subtypes and fields
//! are the ones the Agent SDK writes (`Query.setModel` sends `set_model`, `Query.rewindFiles` sends `rewind_files`, ...).
//! Models, commands, account and output styles are not separate requests: the SDK reads them from the answer to
//! `initialize`, and so does [`chat_info`].

use serde::Serialize;
use serde_json::{json, Map, Value};

/// What a chat sends in `initialize`, besides the defaults.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InitializeOptions {
    /// Appended to the `claude_code` preset system prompt (the SDK's `systemPrompt: { preset: 'claude_code', append }`).
    pub append_system_prompt: Option<String>,
    /// Only these skills are loaded; `None` loads all of them.
    pub skills: Option<Vec<String>>,
    /// Subagent text reaches the host as messages.
    pub forward_subagent_text: bool,
    /// Names of the in-process MCP servers the host answers for (`mcp_message` requests).
    pub sdk_mcp_servers: Vec<String>,
}

/// The `initialize` request. With the `claude_code` preset the SDK sends no `systemPrompt` and only `appendSystemPrompt`.
pub fn initialize(options: &InitializeOptions) -> Value {
    let mut request = Map::new();
    request.insert("subtype".into(), json!("initialize"));
    if let Some(append) = options.append_system_prompt.as_deref().filter(|text| !text.is_empty()) {
        request.insert("appendSystemPrompt".into(), json!(append));
    }
    if let Some(skills) = &options.skills {
        request.insert("skills".into(), json!(skills));
    }
    if !options.sdk_mcp_servers.is_empty() {
        request.insert("sdkMcpServers".into(), json!(options.sdk_mcp_servers));
    }
    if options.forward_subagent_text {
        request.insert("forwardSubagentText".into(), json!(true));
    }
    Value::Object(request)
}

/// `set_model`; `None` goes back to the default model (the SDK leaves `model` out).
pub fn set_model(model: Option<&str>) -> Value {
    match model {
        Some(model) => json!({ "subtype": "set_model", "model": model }),
        None => json!({ "subtype": "set_model" }),
    }
}

/// `set_permission_mode`.
pub fn set_permission_mode(mode: &str) -> Value {
    json!({ "subtype": "set_permission_mode", "mode": mode })
}

/// `interrupt`: stops the running turn.
pub fn interrupt() -> Value {
    json!({ "subtype": "interrupt" })
}

/// `get_context_usage` with the full breakdown, as the sidecar asks for it.
pub fn context_usage_request() -> Value {
    json!({ "subtype": "get_context_usage", "detail": "full" })
}

/// `mcp_status`.
pub fn mcp_status() -> Value {
    json!({ "subtype": "mcp_status" })
}

/// `mcp_toggle`: turns one MCP server on or off for this chat.
pub fn mcp_toggle(server: &str, enabled: bool) -> Value {
    json!({ "subtype": "mcp_toggle", "serverName": server, "enabled": enabled })
}

/// `update_settings` on the project's local settings, for example `{ "outputStyle": "..." }`.
pub fn update_local_settings(settings: Value) -> Value {
    json!({ "subtype": "update_settings", "source": "localSettings", "settings": settings })
}

/// `rewind_files`: restores (or with `dry_run`, previews restoring) files to how they were at a user message.
pub fn rewind_files(user_message_id: &str, dry_run: bool) -> Value {
    json!({ "subtype": "rewind_files", "user_message_id": user_message_id, "dry_run": dry_run })
}

/// A model the user can pick.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelOption {
    pub value: String,
    pub display_name: String,
    pub description: String,
    pub effort_levels: Vec<String>,
    pub resolved_model: Option<String>,
}

/// A slash command.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandOption {
    pub name: String,
    pub description: String,
    pub argument_hint: String,
    pub builtin: bool,
}

/// One row of the `/context` breakdown; `kind` is `used`, `free`, `buffer` or `deferred`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextCategory {
    pub id: Option<String>,
    pub name: String,
    pub tokens: u64,
    pub kind: String,
}

/// Something that costs context tokens, by name.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextSource {
    pub name: String,
    pub tokens: u64,
}

/// The `/context` breakdown reduced to what the app shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextUsage {
    pub used_tokens: u64,
    pub max_tokens: u64,
    pub percentage: f64,
    pub categories: Vec<ContextCategory>,
    pub mcp_servers: Vec<ContextSource>,
    pub memory_files: Vec<ContextSource>,
    pub skills: Vec<ContextSource>,
    pub agents: Vec<ContextSource>,
}

/// One MCP server; `status` is `connected`, `failed`, `needs-auth`, `pending` or `disabled`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerState {
    pub name: String,
    pub status: String,
    pub error: Option<String>,
}

/// Everything the chat header and menus show about a session.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatInfo {
    pub models: Vec<ModelOption>,
    pub commands: Vec<CommandOption>,
    pub subscription_type: Option<String>,
    pub auth_source: Option<String>,
    pub context: Option<ContextUsage>,
    pub mcp_servers: Vec<McpServerState>,
    pub output_style: Option<String>,
    pub output_styles: Vec<String>,
}

/// What rewinding files would change, or did change.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RewindResult {
    pub can_rewind: bool,
    pub error: Option<String>,
    pub files_changed: Vec<String>,
    pub insertions: u64,
    pub deletions: u64,
}

fn items<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn text_or_empty(value: &Value, key: &str) -> String {
    text(value, key).unwrap_or_default()
}

fn count(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_f64).map_or(0, |number| number.max(0.0).round() as u64)
}

fn texts(value: &Value, key: &str) -> Vec<String> {
    items(value, key).iter().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// The models of an `initialize` answer.
pub fn models(init: &Value) -> Vec<ModelOption> {
    items(init, "models")
        .iter()
        .map(|model| ModelOption {
            value: text_or_empty(model, "value"),
            display_name: text_or_empty(model, "displayName"),
            description: text_or_empty(model, "description"),
            effort_levels: texts(model, "supportedEffortLevels"),
            resolved_model: text(model, "resolvedModel"),
        })
        .collect()
}

/// The slash commands of an `initialize` answer, or of a later `commands_changed` message (its `commands` array).
pub fn commands(source: &Value) -> Vec<CommandOption> {
    items(source, "commands")
        .iter()
        .map(|command| CommandOption {
            name: text_or_empty(command, "name"),
            description: text_or_empty(command, "description"),
            argument_hint: text_or_empty(command, "argumentHint"),
            builtin: command.get("builtin").and_then(Value::as_bool) == Some(true),
        })
        .collect()
}

/// The servers of an `mcp_status` answer.
pub fn mcp_servers(status: &Value) -> Vec<McpServerState> {
    items(status, "mcpServers")
        .iter()
        .map(|server| McpServerState { name: text_or_empty(server, "name"), status: text(server, "status").unwrap_or_else(|| "pending".to_owned()), error: text(server, "error") })
        .collect()
}

fn by_tokens(mut sources: Vec<ContextSource>) -> Vec<ContextSource> {
    sources.retain(|source| source.tokens > 0);
    sources.sort_by(|left, right| right.tokens.cmp(&left.tokens).then_with(|| left.name.cmp(&right.name)));
    sources
}

fn sum_by(entries: impl Iterator<Item = (String, u64)>) -> Vec<ContextSource> {
    let mut totals: Vec<ContextSource> = Vec::new();
    for (name, tokens) in entries {
        match totals.iter_mut().find(|source| source.name == name) {
            Some(source) => source.tokens += tokens,
            None => totals.push(ContextSource { name, tokens }),
        }
    }
    totals
}

/// Reduces a `get_context_usage` answer to categories and the sources behind the fixed part (port of `sidecar/src/contextUsage.ts`).
pub fn context_usage(usage: &Value) -> ContextUsage {
    let loaded_tools = items(usage, "mcpTools").iter().filter(|tool| tool.get("isLoaded").and_then(Value::as_bool) != Some(false));
    let tool_entries = loaded_tools.map(|tool| (text_or_empty(tool, "serverName"), count(tool, "tokens")));
    let instruction_entries = items(usage, "mcpInstructions").iter().map(|entry| (text_or_empty(entry, "serverName"), count(entry, "tokens")));
    let skills = usage.get("skills").map_or(&[][..], |skills| items(skills, "skillFrontmatter"));
    ContextUsage {
        used_tokens: count(usage, "totalTokens"),
        max_tokens: count(usage, "rawMaxTokens"),
        percentage: usage.get("percentage").and_then(Value::as_f64).unwrap_or(0.0),
        categories: items(usage, "categories")
            .iter()
            .map(|category| ContextCategory {
                id: text(category, "id"),
                name: text_or_empty(category, "name"),
                tokens: count(category, "tokens"),
                kind: text(category, "kind").unwrap_or_else(|| "used".to_owned()),
            })
            .collect(),
        mcp_servers: by_tokens(sum_by(tool_entries.chain(instruction_entries))),
        memory_files: by_tokens(items(usage, "memoryFiles").iter().map(|file| ContextSource { name: text_or_empty(file, "path"), tokens: count(file, "tokens") }).collect()),
        skills: by_tokens(
            skills
                .iter()
                .map(|skill| {
                    let name = text_or_empty(skill, "name");
                    let name = match text(skill, "pluginName").filter(|plugin| !plugin.is_empty()) {
                        Some(plugin) => format!("{plugin}:{name}"),
                        None => name,
                    };
                    ContextSource { name, tokens: count(skill, "tokens") }
                })
                .collect(),
        ),
        agents: by_tokens(items(usage, "agents").iter().map(|agent| ContextSource { name: text_or_empty(agent, "agentType"), tokens: count(agent, "tokens") }).collect()),
    }
}

/// Reads a `rewind_files` answer.
pub fn rewind_result(response: &Value) -> RewindResult {
    RewindResult {
        can_rewind: response.get("canRewind").and_then(Value::as_bool).unwrap_or(false),
        error: text(response, "error"),
        files_changed: texts(response, "filesChanged"),
        insertions: count(response, "insertions"),
        deletions: count(response, "deletions"),
    }
}

/// Assembles [`ChatInfo`] the way `ChatSession.info()` does.
///
/// From the `initialize` answer: `models`, `commands` (or `latest_commands`, the `commands` of the newest `commands_changed`
/// message, which the SDK prefers), `account.subscriptionType`, `account.tokenSource` falling back to `account.apiKeySource`
/// as `auth_source`, `output_style` and `available_output_styles`. From the `get_context_usage` answer: `context`. From the
/// `mcp_status` answer: `mcp_servers`. A missing answer gives `None` or an empty list.
pub fn chat_info(init: Option<&Value>, latest_commands: Option<&Value>, context: Option<&Value>, mcp: Option<&Value>) -> ChatInfo {
    let null = Value::Null;
    let init = init.unwrap_or(&null);
    let account = init.get("account").unwrap_or(&null);
    ChatInfo {
        models: models(init),
        commands: commands(latest_commands.unwrap_or(init)),
        subscription_type: text(account, "subscriptionType"),
        auth_source: text(account, "tokenSource").or_else(|| text(account, "apiKeySource")),
        context: context.map(context_usage),
        mcp_servers: mcp.map(mcp_servers).unwrap_or_default(),
        output_style: text(init, "output_style"),
        output_styles: texts(init, "available_output_styles"),
    }
}

#[cfg(test)]
#[path = "../tests/unit/control.rs"]
mod tests;
