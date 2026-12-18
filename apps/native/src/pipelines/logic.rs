//! Pure rules of the pipeline screens, ported from the Tauri app's `orchestrationLogic.ts`: form fields, what a command
//! sends, how scripts' JSON answers are read, how runs are ordered and labelled, and what a report is exported as.

use std::collections::{BTreeMap, HashMap};

use cucicode_orchestration::manifest::{ArgKind, Command, CommandKind, Manifest, Tasks};
use cucicode_orchestration::protocol::{InputType, PipelineInput, PipelineSummary, ReviewDraft, RunStatus, RunView, ScriptRef, StageStatus, StageView};
use cucicode_orchestration::RepoState;
use serde_json::{Map, Value};

use super::model::PluginOverview;

/// The values of a form: each field's name and its text or flag, as `pipeline.start` and script commands take them.
pub type ArgValues = Map<String, Value>;

/// The text that separates a project's id from a run's id in a run chat's id.
pub const RUN_CHAT_MARK: &str = "::run:";
/// The character that separates a project's id from a tab number in an ordinary chat's id.
pub const TAB_MARK: &str = "#";
const MS_PER_SECOND: u64 = 1000;
const MS_PER_MINUTE: u64 = 60_000;
const MS_PER_HOUR: u64 = 3_600_000;
const MINUTES_PER_HOUR: u64 = 60;
const FALLBACK_REPORT_NAME: &str = "report";
const REPORT_EXTENSION: &str = ".md";
const TICKET_INPUT: &str = "ticket";
const BUG_KIND: &str = "bug";

/// How a field of a command or pipeline form is entered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Line,
    Text,
    Component,
    Toggle,
    Pick,
}

/// A field of a command or pipeline form, whichever declared it.
#[derive(Debug, Clone, PartialEq)]
pub struct FormField {
    pub name: String,
    pub label: String,
    pub kind: FieldKind,
    pub placeholder: String,
    pub required: bool,
    pub default: Value,
    pub pick: Option<ScriptRef>,
}

impl FormField {
    /// Whether the field holds a flag instead of text.
    pub fn is_toggle(&self) -> bool {
        self.kind == FieldKind::Toggle
    }
}

fn default_for(kind: FieldKind) -> Value {
    if kind == FieldKind::Toggle {
        Value::Bool(false)
    } else {
        Value::String(String::new())
    }
}

fn field_kind_of_arg(kind: ArgKind) -> FieldKind {
    match kind {
        ArgKind::Line => FieldKind::Line,
        ArgKind::Text => FieldKind::Text,
        ArgKind::Component => FieldKind::Component,
        ArgKind::Toggle => FieldKind::Toggle,
    }
}

fn field_kind_of_input(kind: InputType) -> FieldKind {
    match kind {
        InputType::Line => FieldKind::Line,
        InputType::Text => FieldKind::Text,
        InputType::Component => FieldKind::Component,
        InputType::Toggle => FieldKind::Toggle,
        InputType::Pick => FieldKind::Pick,
    }
}

/// The fields of a command's arguments.
pub fn command_fields(command: &Command) -> Vec<FormField> {
    command
        .args
        .iter()
        .map(|arg| {
            let kind = field_kind_of_arg(arg.kind);
            FormField { name: arg.name.clone(), label: arg.label.clone(), kind, placeholder: arg.placeholder.clone(), required: arg.required, default: default_for(kind), pick: None }
        })
        .collect()
}

/// The fields of a pipeline's inputs.
pub fn pipeline_fields(pipeline: &PipelineSummary) -> Vec<FormField> {
    pipeline.inputs.iter().map(input_field).collect()
}

fn input_field(input: &PipelineInput) -> FormField {
    let kind = field_kind_of_input(input.kind);
    let default = match (&input.default, kind) {
        (Value::Null, _) => default_for(kind),
        (value, _) => value.clone(),
    };
    FormField { name: input.name.clone(), label: input.label.clone(), kind, placeholder: input.placeholder.clone(), required: input.required, default, pick: input.pick.clone() }
}

/// The values a form starts with: what was given for a field, else its default.
pub fn initial_values(fields: &[FormField], given: &ArgValues) -> ArgValues {
    fields.iter().map(|field| (field.name.clone(), given.get(&field.name).cloned().unwrap_or_else(|| field.default.clone()))).collect()
}

/// The text of a value as a field shows it.
pub fn value_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// The label of the first required field left empty, or None when the form can be sent.
pub fn missing_required(fields: &[FormField], values: &ArgValues) -> Option<String> {
    fields.iter().find(|field| field.required && !field.is_toggle() && values.get(&field.name).map(value_text).unwrap_or_default().trim().is_empty()).map(|field| field.label.clone())
}

/// Fills `{{args.x}}` in an agent command's prompt.
pub fn fill_prompt(prompt: &str, args: &ArgValues) -> String {
    let mut out = String::with_capacity(prompt.len());
    let mut rest = prompt;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let name = after[..end].trim().strip_prefix("args.");
        match name {
            Some(name) if !name.is_empty() && name.chars().all(|letter| letter.is_ascii_alphanumeric() || letter == '_') => out.push_str(&args.get(name).map(value_text).unwrap_or_default()),
            _ => out.push_str(&rest[start..start + 2 + end + 2]),
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

/// What a skill or agent command sends to the chat session.
pub fn session_text(plugin_name: &str, command: &Command, args: &ArgValues) -> String {
    if command.kind == CommandKind::Skill {
        let values = command.args.iter().filter_map(|arg| args.get(&arg.name)).filter(|value| **value != Value::Bool(false) && !value_text(value).trim().is_empty()).map(value_text);
        let mut parts = vec![format!("/{plugin_name}:{}", command.target)];
        parts.extend(values);
        return parts.join(" ");
    }
    format!("Use the {plugin_name}:{} agent for this:\n\n{}", command.target, fill_prompt(command.prompt.as_deref().unwrap_or_default(), args))
}

/// Whether a command needs its form before it runs: arguments, a confirmation, a pipeline, or a script with several repos to choose from.
pub fn needs_form(command: &Command, work_repo_count: usize) -> bool {
    !command.args.is_empty() || command.confirm.is_some() || command.kind == CommandKind::Pipeline || (command.kind == CommandKind::Script && work_repo_count > 1)
}

/// One option of a picker.
#[derive(Debug, Clone, PartialEq)]
pub struct PickItem {
    pub value: String,
    pub label: String,
    pub detail: String,
    pub fill: BTreeMap<String, String>,
}

/// A tab of a picker: a titled list of options.
#[derive(Debug, Clone, PartialEq)]
pub struct PickGroup {
    pub id: String,
    pub label: String,
    pub items: Vec<PickItem>,
}

fn text_at(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn fill_of(record: &Map<String, Value>) -> BTreeMap<String, String> {
    record.get("fill").and_then(Value::as_object).map(|fill| fill.iter().map(|(key, value)| (key.clone(), value_text(value))).collect()).unwrap_or_default()
}

/// The picker script's answer: groups of options; an option without a value is skipped.
pub fn parse_pick_groups(data: Option<&Map<String, Value>>) -> Vec<PickGroup> {
    let groups = data.and_then(|data| data.get("groups")).and_then(Value::as_array).cloned().unwrap_or_default();
    groups
        .iter()
        .enumerate()
        .map(|(index, group)| {
            let record = group.as_object().cloned().unwrap_or_default();
            let items = record
                .get("items")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| {
                            let entry = item.as_object()?;
                            let value = text_at(entry, "value");
                            (!value.is_empty()).then(|| {
                                let label = text_at(entry, "label");
                                PickItem { label: if label.is_empty() { value.clone() } else { label }, value, detail: text_at(entry, "detail"), fill: fill_of(entry) }
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            let id = text_at(&record, "id");
            let label = text_at(&record, "label");
            PickGroup { id: if id.is_empty() { index.to_string() } else { id }, label: if label.is_empty() { format!("Group {}", index + 1) } else { label }, items }
        })
        .collect()
}

/// The groups with only the options that contain the search text.
pub fn filter_pick(groups: &[PickGroup], search: &str) -> Vec<PickGroup> {
    let needle = search.trim().to_lowercase();
    if needle.is_empty() {
        return groups.to_vec();
    }
    groups
        .iter()
        .map(|group| PickGroup {
            items: group.items.iter().filter(|item| format!("{} {} {}", item.value, item.label, item.detail).to_lowercase().contains(&needle)).cloned().collect(),
            ..group.clone()
        })
        .collect()
}

/// The repos pipelines work in: git repos the user kept in the project.
pub fn work_repos(repos: &[RepoState]) -> Vec<&RepoState> {
    repos.iter().filter(|repo| repo.git && repo.included).collect()
}

/// The repos that still need the plugin's onboarding, when the plugin has one.
pub fn not_onboarded<'a>(manifest: &Manifest, repos: &'a [RepoState]) -> Vec<&'a RepoState> {
    if manifest.onboarding.is_none() {
        return Vec::new();
    }
    work_repos(repos).into_iter().filter(|repo| !repo.onboarded).collect()
}

/// The component ids of the work repos, sorted and without repeats.
pub fn component_ids(repos: &[RepoState]) -> Vec<String> {
    let mut ids: Vec<String> = work_repos(repos).iter().flat_map(|repo| repo.components.clone()).collect();
    ids.sort();
    ids.dedup();
    ids
}

/// Whether a run is still going or waiting for the user.
pub fn is_active(run: &RunView) -> bool {
    matches!(run.status, RunStatus::Running | RunStatus::Waiting)
}

/// Whether a run ended without finishing and can be resumed.
pub fn is_resumable(run: &RunView) -> bool {
    matches!(run.status, RunStatus::Failed | RunStatus::Stopped)
}

/// The runs of one chat, oldest first, so they read like the conversation.
pub fn runs_of_chat<'a>(runs: impl IntoIterator<Item = &'a RunView>, chat_id: &str) -> Vec<&'a RunView> {
    let mut found: Vec<&RunView> = runs.into_iter().filter(|run| run.chat_id == chat_id).collect();
    found.sort_by_key(|run| run.created_at);
    found
}

/// The project a chat belongs to: its id is the project's id, or starts with it and a separator.
pub fn project_of_chat<'a>(project_ids: impl IntoIterator<Item = &'a str>, chat_id: &str) -> Option<&'a str> {
    project_ids
        .into_iter()
        .filter(|id| chat_id == *id || chat_id.strip_prefix(*id).is_some_and(|rest| rest.starts_with(RUN_CHAT_MARK) || rest.starts_with(TAB_MARK) || rest.starts_with("::")))
        .max_by_key(|id| id.len())
}

/// The id of a run's own chat: it belongs to the project, apart from its other conversations.
pub fn run_chat_id(project_id: &str, key: &str) -> String {
    format!("{project_id}{RUN_CHAT_MARK}{key}")
}

/// Whether a chat id is a run's own chat.
pub fn is_run_chat(chat_id: &str) -> bool {
    chat_id.contains(RUN_CHAT_MARK)
}

/// Commands in the order the bar shows them: pipelines first, then agents, skills and scripts.
pub fn ordered_commands(commands: &[Command]) -> Vec<&Command> {
    let rank = |kind: CommandKind| match kind {
        CommandKind::Pipeline => 0,
        CommandKind::Agent => 1,
        CommandKind::Skill => 2,
        CommandKind::Script => 3,
    };
    let mut ordered: Vec<&Command> = commands.iter().collect();
    ordered.sort_by_key(|command| rank(command.kind));
    ordered
}

const SETTINGS_FIELD: &str = "settings";
const PERMISSIONS_FIELD: &str = "permissions";
const DIRECTORIES_FIELD: &str = "additionalDirectories";

/// Adds a folder the chat may work in to the settings a `chat.open` carries for that chat only, once.
pub fn add_chat_directory(params: &mut Value, dir: &str) {
    let Some(object) = params.as_object_mut() else {
        return;
    };
    let Some(settings) = object.entry(SETTINGS_FIELD).or_insert_with(|| Value::Object(Map::new())).as_object_mut() else {
        return;
    };
    let Some(permissions) = settings.entry(PERMISSIONS_FIELD).or_insert_with(|| Value::Object(Map::new())).as_object_mut() else {
        return;
    };
    let Some(directories) = permissions.entry(DIRECTORIES_FIELD).or_insert_with(|| Value::Array(Vec::new())).as_array_mut() else {
        return;
    };
    if !directories.iter().any(|known| known.as_str() == Some(dir)) {
        directories.push(Value::String(dir.to_owned()));
    }
}

/// A path as a lookup key: the same folder written with either slash or case matches.
pub fn path_key(path: &str) -> String {
    path.replace('\\', "/").trim_end_matches('/').to_lowercase()
}

/// The open pull request of a repo's current branch, from the plugin's `prs` script.
#[derive(Debug, Clone, PartialEq)]
pub struct BranchPr {
    pub id: String,
    pub title: String,
    pub url: String,
    pub destination: String,
    pub approvals: u64,
    pub others: u64,
}

fn count_at(record: &Map<String, Value>, key: &str) -> u64 {
    record.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// The `prs` script's answer, keyed by repo path.
pub fn parse_branch_prs(data: Option<&Map<String, Value>>) -> HashMap<String, Option<BranchPr>> {
    let repos = data.and_then(|data| data.get("repos")).and_then(Value::as_array).cloned().unwrap_or_default();
    repos
        .iter()
        .filter_map(|raw| {
            let record = raw.as_object()?;
            let repo = text_at(record, "repo");
            if repo.is_empty() {
                return None;
            }
            let pr = record.get("pr").and_then(Value::as_object).and_then(|pr| {
                let id = pr.get("id").map(value_text).unwrap_or_default();
                (!id.is_empty()).then(|| BranchPr {
                    id,
                    title: text_at(pr, "title"),
                    url: text_at(pr, "url"),
                    destination: text_at(pr, "destination"),
                    approvals: count_at(pr, "approvals"),
                    others: count_at(pr, "others"),
                })
            });
            Some((path_key(&repo), pr))
        })
        .collect()
}

/// A ticket from the project's tracker, from the plugin's `tasks` script.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackerTask {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub state: String,
    pub assignee: String,
    pub mine: bool,
    pub priority: u64,
    pub labels: Vec<String>,
    pub url: String,
    pub fill: BTreeMap<String, String>,
}

impl TrackerTask {
    /// Whether the ticket is a bug, which runs the bugfix pipeline by default.
    pub fn is_bug(&self) -> bool {
        self.kind == BUG_KIND
    }
}

/// The `tasks` script's answer; entries without an id are skipped.
pub fn parse_tasks(data: Option<&Map<String, Value>>) -> Vec<TrackerTask> {
    let tasks = data.and_then(|data| data.get("tasks")).and_then(Value::as_array).cloned().unwrap_or_default();
    tasks
        .iter()
        .filter_map(|item| {
            let record = item.as_object()?;
            let id = text_at(record, "id");
            if id.is_empty() {
                return None;
            }
            let title = text_at(record, "title");
            Some(TrackerTask {
                title: if title.is_empty() { id.clone() } else { title },
                id,
                kind: text_at(record, "kind"),
                state: text_at(record, "state"),
                assignee: text_at(record, "assignee"),
                mine: record.get("mine").and_then(Value::as_bool).unwrap_or(false),
                priority: count_at(record, "priority"),
                labels: record.get("labels").and_then(Value::as_array).map(|labels| labels.iter().map(value_text).collect()).unwrap_or_default(),
                url: text_at(record, "url"),
                fill: fill_of(record),
            })
        })
        .collect()
}

fn natural_key(id: &str) -> (String, u64) {
    let digits: String = id.chars().rev().take_while(char::is_ascii_digit).collect::<Vec<_>>().into_iter().rev().collect();
    let prefix = id[..id.len() - digits.len()].to_lowercase();
    (prefix, digits.parse().unwrap_or(0))
}

/// Urgent first (priority 1 is the most urgent, 0 means none), then by id with numbers in order.
pub fn sort_tasks(tasks: &[TrackerTask]) -> Vec<TrackerTask> {
    let rank = |task: &TrackerTask| if task.priority > 0 { task.priority } else { u64::MAX };
    let mut sorted = tasks.to_vec();
    sorted.sort_by(|left, right| rank(left).cmp(&rank(right)).then_with(|| natural_key(&left.id).cmp(&natural_key(&right.id))));
    sorted
}

/// The tasks that are mine (when asked) and match the search text.
pub fn filter_tasks(tasks: &[TrackerTask], mine_only: bool, search: &str) -> Vec<TrackerTask> {
    let needle = search.trim().to_lowercase();
    tasks
        .iter()
        .filter(|task| {
            (!mine_only || task.mine) && (needle.is_empty() || format!("{} {} {} {} {}", task.id, task.title, task.state, task.assignee, task.labels.join(" ")).to_lowercase().contains(&needle))
        })
        .cloned()
        .collect()
}

/// The pipeline a task runs by default and the others it can switch to.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskPipelines {
    pub pipeline: String,
    pub alternatives: Vec<String>,
}

/// The pipeline a task runs by default (the first whose kind matches, else one without a kind) and the others to switch to.
pub fn pipelines_for_task(source: &Tasks, task: &TrackerTask) -> Option<TaskPipelines> {
    let by_kind = source.pipelines.iter().find(|entry| entry.kind.as_deref().is_some_and(|kind| kind == task.kind));
    let chosen = by_kind.or_else(|| source.pipelines.iter().find(|entry| entry.kind.is_none())).or_else(|| source.pipelines.first())?;
    let mut alternatives: Vec<String> = Vec::new();
    for entry in &source.pipelines {
        if !alternatives.contains(&entry.pipeline) {
            alternatives.push(entry.pipeline.clone());
        }
    }
    Some(TaskPipelines { pipeline: chosen.pipeline.clone(), alternatives })
}

/// The values a task's Run fills into the pipeline's start form.
pub fn task_inputs(source: &Tasks, task: &TrackerTask) -> ArgValues {
    let mut inputs: ArgValues = task.fill.iter().map(|(key, text)| (key.clone(), Value::String(text.clone()))).collect();
    inputs.insert(source.input.clone(), Value::String(task.id.clone()));
    inputs
}

/// The latest run that was started for a task, by the pipeline input that holds the ticket.
pub fn latest_run_of_task<'a>(runs: impl IntoIterator<Item = &'a RunView>, source: &Tasks, task: &TrackerTask) -> Option<&'a RunView> {
    runs.into_iter().filter(|run| run.inputs.get(&source.input).and_then(Value::as_str) == Some(task.id.as_str())).max_by_key(|run| run.created_at)
}

/// The pipeline history order: running and waiting runs first, then the rest, newest first.
pub fn history_order<'a>(runs: impl IntoIterator<Item = &'a RunView>) -> Vec<&'a RunView> {
    let mut ordered: Vec<&RunView> = runs.into_iter().collect();
    ordered.sort_by(|left, right| is_active(right).cmp(&is_active(left)).then(right.created_at.cmp(&left.created_at)));
    ordered
}

/// A run's name in lists: its chat's title ("NEX-142 · Ship a ticket"), else the pipeline's title.
pub fn run_label(run: &RunView) -> String {
    if run.chat_title.is_empty() {
        run.title.clone()
    } else {
        run.chat_title.clone()
    }
}

/// How long a run took, or has been going, as "45s", "12m" or "1h 05m".
pub fn run_duration(run: &RunView, now_ms: i64) -> String {
    let end = run.ended_at.unwrap_or(if is_active(run) { now_ms } else { run.updated_at });
    let elapsed = u64::try_from(end - run.created_at).unwrap_or(0);
    if elapsed < MS_PER_MINUTE {
        return format!("{}s", rounded(elapsed, MS_PER_SECOND));
    }
    if elapsed < MS_PER_HOUR {
        return format!("{}m", rounded(elapsed, MS_PER_MINUTE));
    }
    format!("{}h {:02}m", elapsed / MS_PER_HOUR, rounded(elapsed % MS_PER_HOUR, MS_PER_MINUTE).min(MINUTES_PER_HOUR - 1))
}

fn rounded(value: u64, unit: u64) -> u64 {
    (value + unit / 2) / unit
}

/// Where a comment goes: "repo PR #12 · path/File.java:42", or the file alone for a whole-file comment.
pub fn comment_place(comment: &ReviewDraft) -> String {
    let place = if comment.line > 0 { format!("{}:{}", comment.file, comment.line) } else { comment.file.clone() };
    let owner = [Some(comment.repo_name.clone()).filter(|name| !name.is_empty()), comment.pr.as_ref().map(|pr| format!("PR #{pr}"))].into_iter().flatten().collect::<Vec<_>>().join(" ");
    format!("{owner} · {place}")
}

/// A comment card's state while the user edits it.
#[derive(Debug, Clone, PartialEq)]
pub struct CardDraft {
    pub ticked: bool,
    pub text: String,
    pub blocking: bool,
}

/// The ticked cards with text, as the run's answer sends them.
pub fn sent_comments(comments: &[ReviewDraft], drafts: &HashMap<String, CardDraft>) -> Vec<cucicode_orchestration::protocol::CommentEdit> {
    comments
        .iter()
        .filter_map(|comment| {
            let draft = drafts.get(&comment.id)?;
            (draft.ticked && !draft.text.trim().is_empty()).then(|| cucicode_orchestration::protocol::CommentEdit {
                id: comment.id.clone(),
                text: draft.text.trim().to_owned(),
                blocking: draft.blocking,
            })
        })
        .collect()
}

fn meta_line(ms: u64, turns: u64, cost: f64) -> String {
    let mut parts: Vec<String> = Vec::new();
    if ms > 0 {
        parts.push(if ms < MS_PER_MINUTE { format!("{}s", rounded(ms, MS_PER_SECOND)) } else { format!("{}m", rounded(ms, MS_PER_MINUTE)) });
    }
    if turns > 0 {
        parts.push(format!("{turns} turn{}", if turns == 1 { "" } else { "s" }));
    }
    if cost > 0.0 {
        parts.push(format!("${cost:.2}"));
    }
    parts.join(" · ")
}

/// A stage's cost line: "2m · 14 turns · $0.42"; empty when it has not run.
pub fn stage_meta(stage: &StageView) -> String {
    meta_line(stage.ms, stage.turns, stage.cost)
}

/// A run's total time, turns and cost over its stages, in the same form as a stage's line.
pub fn run_meta(run: &RunView) -> String {
    meta_line(run.stages.iter().map(|stage| stage.ms).sum(), run.stages.iter().map(|stage| stage.turns).sum(), run.stages.iter().map(|stage| stage.cost).sum())
}

/// The file a stage's exported report is saved as: "NEX-142-plan.md", or the pipeline's name without a ticket.
pub fn report_file_name(run: &RunView, stage_id: &str) -> String {
    let ticket = run.inputs.get(TICKET_INPUT).and_then(Value::as_str).map(str::trim).unwrap_or_default();
    let base = if ticket.is_empty() { run.pipeline.as_str() } else { ticket };
    let mut name = String::new();
    for letter in format!("{base}-{stage_id}").chars() {
        let keep = letter.is_alphanumeric() || letter == '_' || letter == '.' || letter == '-';
        if keep {
            name.push(letter);
        } else if !name.ends_with('-') {
            name.push('-');
        }
    }
    let squeezed = name.split('-').filter(|part| !part.is_empty()).collect::<Vec<_>>().join("-");
    let trimmed = squeezed.trim_matches(|letter| letter == '-' || letter == '.');
    format!("{}{REPORT_EXTENSION}", if trimmed.is_empty() { FALLBACK_REPORT_NAME } else { trimmed })
}

/// An exported report: a heading naming the run and the stage, then the report as the agent wrote it.
pub fn report_markdown(run: &RunView, stage_id: &str, report: &str) -> String {
    format!("# {}: {stage_id}\n\n{}\n", run_label(run), report.trim())
}

/// What a running stage's agents are doing now, one line per agent; empty when it is not running.
pub fn stage_activity(stage: &StageView) -> Vec<String> {
    stage.activity.as_deref().unwrap_or_default().lines().filter(|line| !line.trim().is_empty()).map(str::to_owned).collect()
}

/// "1 step", "12 steps"; empty before the first.
pub fn step_count(steps: u64) -> String {
    match steps {
        0 => String::new(),
        1 => "1 step".to_owned(),
        many => format!("{many} steps"),
    }
}

/// A running stage's activity on one line, for lists: "Read src/a.ts · 12 steps".
pub fn activity_summary(stage: &StageView) -> String {
    let mut parts = stage_activity(stage);
    let steps = step_count(stage.steps);
    if !steps.is_empty() {
        parts.push(steps);
    }
    parts.join(" · ")
}

/// The stages a run card lists: quiet ones only while they run, fail or wait on the user.
pub fn shown_stages(stages: &[StageView]) -> Vec<&StageView> {
    stages.iter().filter(|stage| !stage.quiet || matches!(stage.status, StageStatus::Running | StageStatus::Failed | StageStatus::Waiting)).collect()
}

/// The stage a run list shows a status line for: the one running, waiting or failed.
pub fn current_stage(run: &RunView) -> Option<&StageView> {
    run.stages.iter().find(|stage| matches!(stage.status, StageStatus::Running | StageStatus::Waiting | StageStatus::Failed))
}

/// The scripts the plugin names for a setting's options, the tasks list, the pull requests and a pipeline input's picker: only these answer the UI with JSON.
pub fn declared_scripts(overview: &PluginOverview) -> Vec<String> {
    let manifest = &overview.manifest;
    let mut scripts: Vec<String> = manifest.settings.iter().filter_map(|setting| setting.options_script.as_ref().map(|source| source.script.clone())).collect();
    scripts.extend(manifest.tasks.iter().map(|tasks| tasks.list.script.clone()));
    scripts.extend(manifest.prs.iter().map(|prs| prs.script.clone()));
    for pipeline in &overview.catalog.pipelines {
        scripts.extend(pipeline.inputs.iter().filter_map(|input| input.pick.as_ref().map(|pick| pick.script.clone())));
    }
    scripts
}
