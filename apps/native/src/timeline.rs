//! A chat's transcript for the native client: the engine's timeline events folded into rows a person reads.
//! Tool calls become one row each with their result inside, work done inside a subagent is kept as steps on the
//! subagent's row instead of filling the transcript, and the reply being written streams into a draft.

use std::collections::HashMap;

use crate::diff::{preview_for, DiffPreview};
use cucicode_agent::events::{SubagentUsage, TimelineEvent};
use serde_json::Value;

const SUMMARY_CHARS: usize = 160;
const SUMMARY_KEYS: [&str; 7] = ["command", "file_path", "path", "pattern", "url", "query", "description"];
const AGENT_TASK: &str = "local_agent";

/// How a permission prompt ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Allowed,
    Denied,
    Cancelled,
}

/// Where a subagent stands: running until its result says otherwise, or, once the engine reports it started as a task, until its finish notice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentState {
    Running,
    Done,
    Failed,
    Stopped,
}

/// A subagent the chat started, as the engine reported it last.
#[derive(Debug, Clone, PartialEq)]
pub struct Subagent {
    pub task_id: String,
    pub tool_use_id: Option<String>,
    pub kind: Option<String>,
    pub title: String,
    pub activity: Option<String>,
    pub state: AgentState,
    pub usage: Option<SubagentUsage>,
}

/// One thing a subagent did, kept on the row of the tool call that started it.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Text(String),
    Tool { name: String, summary: String, diff: Option<DiffPreview> },
}

/// One row of the transcript.
#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    User { message_id: String, text: String, attachments: usize },
    Assistant { text: String },
    Thinking { text: String },
    Tool { tool_use_id: String, name: String, summary: String, result: Option<String>, failed: bool, truncated: bool, steps: Vec<Step>, diff: Option<DiffPreview>, agent: Option<AgentState> },
    Permission { request_id: String, tool: String, summary: String, title: Option<String>, description: Option<String>, can_remember: bool, outcome: Option<Outcome> },
    Notice { error: bool, text: String },
    TurnEnd { cost_usd: f64, duration_ms: f64, failed: bool },
}

/// Whether Claude is working.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RunState {
    #[default]
    Idle,
    Running,
    WaitingForYou,
}

/// Everything the chat screen shows about one conversation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Transcript {
    pub rows: Vec<Row>,
    pub draft: String,
    pub run_state: RunState,
    pub status: Option<String>,
    pub session_id: Option<String>,
    pub model: Option<String>,
    pub slash_commands: Vec<String>,
    pub skills: Vec<String>,
    pub agents: Vec<String>,
    pub subagents: Vec<Subagent>,
    pub total_cost_usd: f64,
    pub context_tokens: f64,
    pub context_window: f64,
    tools: HashMap<String, usize>,
    prompts: HashMap<String, usize>,
    prompt_inputs: HashMap<String, Value>,
    step_owners: HashMap<String, usize>,
    tasks: HashMap<String, String>,
    touched: Option<usize>,
    opened: Option<usize>,
}

/// A one-line description of a tool's input: the command, file, pattern or URL it works on.
pub fn summarize_input(input: &Value) -> String {
    let picked = SUMMARY_KEYS.iter().find_map(|key| input.get(*key).and_then(Value::as_str).map(str::to_owned));
    let text = picked.unwrap_or_else(|| if input.is_null() { String::new() } else { input.to_string() });
    let line = text.lines().next().unwrap_or_default();
    if line.chars().count() > SUMMARY_CHARS {
        format!("{}…", line.chars().take(SUMMARY_CHARS).collect::<String>())
    } else {
        line.to_owned()
    }
}

/// Whether an event ends a turn: its result, or the session going idle. The queue advances on either, so it cannot stall
/// when one of them does not arrive.
pub fn ends_turn(event: &TimelineEvent) -> bool {
    match event {
        TimelineEvent::Result { .. } => true,
        TimelineEvent::SessionState { state, .. } => !matches!(state.as_str(), "running" | "requires_action"),
        _ => false,
    }
}

fn agent_state(status: &str) -> AgentState {
    match status {
        "running" => AgentState::Running,
        "completed" => AgentState::Done,
        "failed" => AgentState::Failed,
        _ => AgentState::Stopped,
    }
}

fn outcome(text: &str) -> Outcome {
    match text {
        "allowed" => Outcome::Allowed,
        "denied" => Outcome::Denied,
        _ => Outcome::Cancelled,
    }
}

impl Transcript {
    /// A transcript rebuilt from a stored session.
    pub fn from_history(events: impl IntoIterator<Item = TimelineEvent>) -> Self {
        let mut transcript = Self::default();
        for event in events {
            transcript.apply(event);
        }
        for row in &mut transcript.rows {
            if let Row::Tool { agent: agent @ Some(AgentState::Running), .. } = row {
                *agent = None;
            }
        }
        transcript.run_state = RunState::Idle;
        transcript.draft.clear();
        transcript.status = None;
        transcript
    }

    /// Context use as a share of the window, when known.
    pub fn context_share(&self) -> Option<f64> {
        (self.context_window > 0.0).then(|| (self.context_tokens / self.context_window).clamp(0.0, 1.0))
    }

    /// Context use as Claude Code reports it after a turn (`chat.info`).
    pub fn set_context(&mut self, used_tokens: f64, max_tokens: f64) {
        self.context_tokens = used_tokens;
        self.context_window = max_tokens;
    }

    /// The prompt waiting for an answer, if any.
    pub fn open_prompt(&self) -> Option<&Row> {
        self.rows.iter().rev().find(|row| matches!(row, Row::Permission { outcome: None, .. }))
    }

    /// The tool input of a permission prompt, for prompts that need more than the one-line summary.
    pub fn prompt_input(&self, request_id: &str) -> Option<&Value> {
        self.prompt_inputs.get(request_id)
    }

    /// The index of the earlier row that changed since the last call, so its height can be measured again.
    pub fn take_touched(&mut self) -> Option<usize> {
        self.touched.take()
    }

    fn push(&mut self, row: Row) {
        self.rows.push(row);
    }

    /// The row of a subagent that started running since the last call, so the chat can open it and show its steps.
    pub fn take_opened(&mut self) -> Option<usize> {
        self.opened.take()
    }

    /// The row that shows what the subagent started by `tool_use_id` does.
    pub fn row_of(&self, tool_use_id: &str) -> Option<usize> {
        self.owner_of(tool_use_id)
    }

    fn settle_agent_rows(&mut self, task_id: &str, tool_use_id: Option<&str>, state: AgentState) {
        let started = self.tasks.iter().filter(|(_, task)| *task == task_id).map(|(tool, _)| tool.as_str());
        let rows: Vec<usize> = started.chain(tool_use_id).filter_map(|tool| self.tools.get(tool).copied()).collect();
        for index in rows {
            if let Some(Row::Tool { agent: agent @ Some(_), failed, .. }) = self.rows.get_mut(index) {
                *failed |= state == AgentState::Failed;
                *agent = Some(state);
                self.touched = Some(index);
            }
        }
    }

    fn track_subagent(&mut self, report: Subagent, is_agent: bool) {
        let Some(known) = self.subagents.iter_mut().find(|known| known.task_id == report.task_id) else {
            if is_agent {
                self.subagents.push(report);
            }
            return;
        };
        known.tool_use_id = report.tool_use_id.or(known.tool_use_id.take());
        known.kind = report.kind.or(known.kind.take());
        known.usage = report.usage.or(known.usage.take());
        known.activity = Some(report.title).filter(|activity| !activity.is_empty() && *activity != known.title && report.state == AgentState::Running);
        known.state = report.state;
    }

    fn owner_of(&self, tool_use_id: &str) -> Option<usize> {
        self.tools.get(tool_use_id).or_else(|| self.step_owners.get(tool_use_id)).copied()
    }

    fn nest(&mut self, parent: &Option<String>, step: Option<Step>) -> bool {
        let Some(parent) = parent else {
            return false;
        };
        let Some(index) = self.owner_of(parent) else {
            return true;
        };
        if let (Some(step), Some(Row::Tool { steps, .. })) = (step, self.rows.get_mut(index)) {
            steps.push(step);
            self.touched = Some(index);
        }
        true
    }

    /// Folds one event into the transcript; returns whether the row count changed.
    pub fn apply(&mut self, event: TimelineEvent) -> bool {
        let before = self.rows.len();
        match event {
            TimelineEvent::UserMessage { base, text, attachment_count } => {
                if !self.nest(&base.parent_tool_use_id, None) {
                    self.push(Row::User { message_id: crate::rewind::message_id(&base.id).to_owned(), text, attachments: attachment_count as usize });
                    self.run_state = RunState::Running;
                }
            }
            TimelineEvent::StreamDelta { base, delta_type, text, .. } => {
                if base.parent_tool_use_id.is_none() && delta_type == "text" {
                    self.draft.push_str(&text);
                }
            }
            TimelineEvent::AssistantText { base, text, .. } => {
                if !self.nest(&base.parent_tool_use_id, Some(Step::Text(text.clone()))) {
                    self.draft.clear();
                    self.push(Row::Assistant { text });
                }
            }
            TimelineEvent::Thinking { base, text, .. } => {
                if !self.nest(&base.parent_tool_use_id, None) && !text.trim().is_empty() {
                    self.push(Row::Thinking { text });
                }
            }
            TimelineEvent::ToolCall { base, tool_use_id, tool_name, input, subagent_type, .. } => {
                let diff = preview_for(&tool_name, &input);
                let step = Step::Tool { name: tool_name.clone(), summary: summarize_input(&input), diff: diff.clone() };
                if self.nest(&base.parent_tool_use_id, Some(step)) {
                    if let Some(owner) = base.parent_tool_use_id.as_deref().and_then(|parent| self.owner_of(parent)) {
                        self.step_owners.insert(tool_use_id, owner);
                    }
                } else {
                    let agent = subagent_type.is_some().then_some(AgentState::Running);
                    let name = subagent_type.map_or(tool_name, |kind| format!("Agent · {kind}"));
                    self.tools.insert(tool_use_id.clone(), self.rows.len());
                    self.push(Row::Tool { tool_use_id, name, summary: summarize_input(&input), result: None, failed: false, truncated: false, steps: Vec::new(), diff, agent });
                }
            }
            TimelineEvent::ToolResult { tool_use_id, content, is_error, truncated: cut, .. } => {
                if let Some(&index) = self.tools.get(&tool_use_id) {
                    if let Some(Row::Tool { result, failed, truncated, agent, .. }) = self.rows.get_mut(index) {
                        *result = Some(content);
                        *failed = is_error;
                        *truncated = cut;
                        if *agent == Some(AgentState::Running) && (is_error || !self.tasks.contains_key(&tool_use_id)) {
                            *agent = Some(if is_error { AgentState::Failed } else { AgentState::Done });
                        }
                        self.touched = Some(index);
                    }
                }
            }
            TimelineEvent::Subagent { phase, task_id, tool_use_id, description, subagent_type, task_type, status, usage, .. } => {
                let state = agent_state(&status);
                match (phase.as_str(), &tool_use_id) {
                    ("started", Some(tool)) => {
                        self.opened = self.tools.get(tool).copied();
                        self.tasks.insert(tool.clone(), task_id.clone());
                    }
                    ("finished", tool) => self.settle_agent_rows(&task_id, tool.as_deref(), state),
                    _ => {}
                }
                let is_agent = task_type.is_none_or(|kind| kind == AGENT_TASK);
                self.track_subagent(Subagent { task_id, tool_use_id, kind: subagent_type, title: description, activity: None, state, usage }, is_agent);
            }
            TimelineEvent::PermissionRequest { request_id, tool_name, input, title, description, can_remember, .. } => {
                self.prompts.insert(request_id.clone(), self.rows.len());
                self.prompt_inputs.insert(request_id.clone(), input.clone());
                self.push(Row::Permission { request_id, tool: tool_name, summary: summarize_input(&input), title, description, can_remember, outcome: None });
                self.run_state = RunState::WaitingForYou;
            }
            TimelineEvent::PermissionResolved { request_id, outcome: resolved, .. } => {
                if let Some(&index) = self.prompts.get(&request_id) {
                    if let Some(Row::Permission { outcome, .. }) = self.rows.get_mut(index) {
                        *outcome = Some(self::outcome(&resolved));
                        self.touched = Some(index);
                    }
                }
                if self.run_state == RunState::WaitingForYou && self.open_prompt().is_none() {
                    self.run_state = RunState::Running;
                }
            }
            TimelineEvent::SystemInit { session_id, model, slash_commands, skills, agents, .. } => {
                self.session_id = Some(session_id);
                self.model = Some(model);
                self.slash_commands = slash_commands;
                self.skills = skills;
                self.agents = agents;
            }
            TimelineEvent::Status { status, .. } => self.status = Some(status).filter(|status| !status.is_empty()),
            TimelineEvent::SessionState { state, .. } => {
                self.run_state = match state.as_str() {
                    "running" => RunState::Running,
                    "requires_action" => RunState::WaitingForYou,
                    _ => RunState::Idle,
                };
                if self.run_state == RunState::Idle {
                    self.draft.clear();
                    self.status = None;
                }
            }
            TimelineEvent::Notice { level, text, .. } => self.push(Row::Notice { error: level == "error", text }),
            TimelineEvent::Result { is_error, duration_ms, estimated_cost_usd, .. } => {
                self.total_cost_usd += estimated_cost_usd;
                self.push(Row::TurnEnd { cost_usd: estimated_cost_usd, duration_ms, failed: is_error });
                self.draft.clear();
                self.status = None;
                self.run_state = RunState::Idle;
            }
            _ => {}
        }
        self.rows.len() != before
    }
}
