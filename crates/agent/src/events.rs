//! The timeline a chat shows, as the UI receives it. Each type serialises to the same JSON as its
//! TypeScript twin in `packages/protocol`, so the Rust engine and the Node sidecar are interchangeable.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What a timeline event is about; drives the filter chips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventCategory {
    Message,
    Thinking,
    Tool,
    Subagent,
    Skill,
    Mcp,
    Hook,
    Permission,
    Compaction,
    System,
    Result,
}

/// The fields every event carries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventBase {
    pub id: String,
    pub ts: Option<f64>,
    pub category: EventCategory,
    pub parent_tool_use_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpTool {
    pub server: String,
    pub tool: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentUsage {
    pub total_tokens: f64,
    pub tool_uses: f64,
    pub duration_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NamedStatus {
    pub name: String,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginRef {
    pub name: String,
    pub path: String,
}

/// Token use and cost of one model in a turn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelUsageSummary {
    pub input_tokens: f64,
    pub output_tokens: f64,
    pub cache_read_input_tokens: f64,
    pub cache_creation_input_tokens: f64,
    pub cost_usd: f64,
    pub context_window: f64,
}

/// One entry of a chat's timeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TimelineEvent {
    UserMessage {
        #[serde(flatten)]
        base: EventBase,
        text: String,
        #[serde(rename = "attachmentCount")]
        attachment_count: u32,
    },
    AssistantText {
        #[serde(flatten)]
        base: EventBase,
        #[serde(rename = "messageId")]
        message_id: String,
        text: String,
    },
    Thinking {
        #[serde(flatten)]
        base: EventBase,
        #[serde(rename = "messageId")]
        message_id: String,
        text: String,
    },
    StreamDelta {
        #[serde(flatten)]
        base: EventBase,
        #[serde(rename = "blockIndex")]
        block_index: u32,
        #[serde(rename = "deltaType")]
        delta_type: String,
        text: String,
    },
    ToolCall {
        #[serde(flatten)]
        base: EventBase,
        #[serde(rename = "toolUseId")]
        tool_use_id: String,
        #[serde(rename = "toolName")]
        tool_name: String,
        input: Value,
        #[serde(skip_serializing_if = "Option::is_none")]
        mcp: Option<McpTool>,
        #[serde(rename = "skillName", skip_serializing_if = "Option::is_none")]
        skill_name: Option<String>,
        #[serde(rename = "subagentType", skip_serializing_if = "Option::is_none")]
        subagent_type: Option<String>,
    },
    ToolResult {
        #[serde(flatten)]
        base: EventBase,
        #[serde(rename = "toolUseId")]
        tool_use_id: String,
        content: String,
        #[serde(rename = "isError")]
        is_error: bool,
        truncated: bool,
    },
    Subagent {
        #[serde(flatten)]
        base: EventBase,
        phase: String,
        #[serde(rename = "taskId")]
        task_id: String,
        #[serde(rename = "toolUseId")]
        tool_use_id: Option<String>,
        description: String,
        #[serde(rename = "subagentType")]
        subagent_type: Option<String>,
        #[serde(rename = "taskType")]
        task_type: Option<String>,
        status: String,
        summary: Option<String>,
        usage: Option<SubagentUsage>,
    },
    Hook {
        #[serde(flatten)]
        base: EventBase,
        phase: String,
        #[serde(rename = "hookId")]
        hook_id: String,
        #[serde(rename = "hookName")]
        hook_name: String,
        #[serde(rename = "hookEvent")]
        hook_event: String,
        outcome: Option<String>,
        #[serde(rename = "exitCode")]
        exit_code: Option<i64>,
        output: String,
    },
    PermissionRequest {
        #[serde(flatten)]
        base: EventBase,
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "toolName")]
        tool_name: String,
        input: Value,
        title: Option<String>,
        description: Option<String>,
        #[serde(rename = "canRemember")]
        can_remember: bool,
    },
    PermissionResolved {
        #[serde(flatten)]
        base: EventBase,
        #[serde(rename = "requestId")]
        request_id: String,
        outcome: String,
    },
    Compaction {
        #[serde(flatten)]
        base: EventBase,
        trigger: String,
        #[serde(rename = "preTokens")]
        pre_tokens: f64,
        #[serde(rename = "postTokens")]
        post_tokens: Option<f64>,
    },
    SystemInit {
        #[serde(flatten)]
        base: EventBase,
        #[serde(rename = "sessionId")]
        session_id: String,
        model: String,
        #[serde(rename = "permissionMode")]
        permission_mode: String,
        cwd: String,
        #[serde(rename = "claudeCodeVersion")]
        claude_code_version: String,
        #[serde(rename = "authSource")]
        auth_source: String,
        #[serde(rename = "outputStyle")]
        output_style: String,
        effort: Option<String>,
        tools: Vec<String>,
        #[serde(rename = "slashCommands")]
        slash_commands: Vec<String>,
        #[serde(rename = "terminalSlashCommands")]
        terminal_slash_commands: Vec<String>,
        skills: Vec<String>,
        agents: Vec<String>,
        #[serde(rename = "mcpServers")]
        mcp_servers: Vec<NamedStatus>,
        plugins: Vec<PluginRef>,
    },
    Status {
        #[serde(flatten)]
        base: EventBase,
        status: String,
    },
    SessionState {
        #[serde(flatten)]
        base: EventBase,
        state: String,
    },
    Result {
        #[serde(flatten)]
        base: EventBase,
        subtype: String,
        #[serde(rename = "isError")]
        is_error: bool,
        #[serde(rename = "durationMs")]
        duration_ms: f64,
        #[serde(rename = "numTurns")]
        num_turns: f64,
        #[serde(rename = "estimatedCostUsd")]
        estimated_cost_usd: f64,
        #[serde(rename = "modelUsage")]
        model_usage: serde_json::Map<String, Value>,
        errors: Vec<String>,
    },
    RateLimit {
        #[serde(flatten)]
        base: EventBase,
        status: String,
        window: Option<String>,
        utilization: Option<f64>,
        #[serde(rename = "resetsAt")]
        resets_at: Option<f64>,
    },
    Notice {
        #[serde(flatten)]
        base: EventBase,
        level: String,
        text: String,
    },
    Raw {
        #[serde(flatten)]
        base: EventBase,
        #[serde(rename = "sdkType")]
        sdk_type: String,
        #[serde(rename = "sdkSubtype")]
        sdk_subtype: Option<String>,
    },
}

impl TimelineEvent {
    /// The id, time, category and parent every event carries.
    pub fn base(&self) -> &EventBase {
        match self {
            Self::UserMessage { base, .. }
            | Self::AssistantText { base, .. }
            | Self::Thinking { base, .. }
            | Self::StreamDelta { base, .. }
            | Self::ToolCall { base, .. }
            | Self::ToolResult { base, .. }
            | Self::Subagent { base, .. }
            | Self::Hook { base, .. }
            | Self::PermissionRequest { base, .. }
            | Self::PermissionResolved { base, .. }
            | Self::Compaction { base, .. }
            | Self::SystemInit { base, .. }
            | Self::Status { base, .. }
            | Self::SessionState { base, .. }
            | Self::Result { base, .. }
            | Self::RateLimit { base, .. }
            | Self::Notice { base, .. }
            | Self::Raw { base, .. } => base,
        }
    }
}

/// A stored session of a project, as the sessions list shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummary {
    pub session_id: String,
    pub title: String,
    pub first_prompt: Option<String>,
    pub last_modified: f64,
    pub created_at: Option<f64>,
    pub git_branch: Option<String>,
    pub file_size: Option<f64>,
    /// `opencode` for an OpenCode session; absent for a Claude Code one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
}

/// What the engine tells its host, the same envelope the Node sidecar writes on stdout.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EngineMessage {
    Event {
        #[serde(rename = "chatId")]
        chat_id: String,
        event: Box<TimelineEvent>,
    },
    Log {
        level: String,
        message: String,
    },
}
