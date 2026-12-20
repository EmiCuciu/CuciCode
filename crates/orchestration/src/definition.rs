//! Pipeline definitions: the plugin's parsed YAML turned into stages the engine can run, refusing what it cannot.

use std::collections::HashSet;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{json, Map, Value};

use cucicode_core::error::{AppError, AppResult};

use crate::ordered::OrderedMap;
use crate::protocol::{InputType, OrchestrationContext, PipelineCatalog, PipelineInput, PipelineSummary, ScriptRef};

const MAX_FIX_ROUNDS: u32 = 5;
const DEFAULT_FIX_ROUNDS: u32 = 1;
const DEFAULT_CONFIRM_TEXT: &str = "Continue?";
/// The id of the stage every run starts with, which brings each repo up to date with its base branch.
pub const SYNC_BASE_STAGE: &str = "sync-base";
const STAGE_KINDS: [&str; 7] = ["agent", "agent_by_kind", "skill", "script", "review", "branch", "ask"];

/// The type of one field of a stage's structured result.
#[derive(Debug, Clone, PartialEq)]
pub enum FieldType {
    Text,
    Boolean,
    ComponentList,
    Choice(Vec<String>),
}

impl Serialize for FieldType {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Text => serializer.serialize_str("string"),
            Self::Boolean => serializer.serialize_str("boolean"),
            Self::ComponentList => json!({ "array": "component" }).serialize(serializer),
            Self::Choice(values) => json!({ "enum": values }).serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for FieldType {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        field_type(&value).ok_or_else(|| serde::de::Error::custom("unknown field type"))
    }
}

fn field_type(value: &Value) -> Option<FieldType> {
    match value {
        Value::String(text) if text == "string" => Some(FieldType::Text),
        Value::String(text) if text == "boolean" => Some(FieldType::Boolean),
        Value::Object(record) if record.get("array").and_then(Value::as_str) == Some("component") => Some(FieldType::ComponentList),
        Value::Object(record) => record.get("enum").and_then(Value::as_array).map(|values| FieldType::Choice(list_of(values))),
        _ => None,
    }
}

/// A stage that fixes what failed by running another agent stage again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FixRule {
    pub fix_with: String,
    pub max_rounds: u32,
}

/// What a review stage does with blocking findings.
#[derive(Debug, Clone, PartialEq)]
pub enum OnBlocking {
    Stop,
    Report,
    Fix(FixRule),
}

impl Serialize for OnBlocking {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Stop => serializer.serialize_str("stop"),
            Self::Report => serializer.serialize_str("report"),
            Self::Fix(rule) => rule.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for OnBlocking {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        match &value {
            Value::String(text) if text == "stop" => Ok(Self::Stop),
            Value::String(text) if text == "report" => Ok(Self::Report),
            other => serde_json::from_value(other.clone()).map(Self::Fix).map_err(serde::de::Error::custom),
        }
    }
}

/// Why a stage asks before it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConfirmPurpose {
    Post,
    Fix,
}

/// A yes/no or comment-picking question before a stage runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmRule {
    pub text: String,
    pub unless_mode: Option<String>,
    pub show: Option<String>,
    pub edit: Option<String>,
    pub skippable: bool,
    pub purpose: ConfirmPurpose,
    pub again: Option<String>,
}

/// Whether an agent stage works in a component's folder or on the whole product, read-only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StageScope {
    Component,
    Product,
}

/// A script stage's arguments: a map of templates, or one template naming a whole result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ScriptArgs {
    Whole(String),
    Fields(OrderedMap<String>),
}

/// A field an ask stage shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AskField {
    pub name: String,
    pub label: String,
    pub required: bool,
}

/// What a stage does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum StageKind {
    Agent { agent: String, prompt: String },
    AgentByKind { by_kind: OrderedMap<String>, prompt: String },
    Skill { skill: String, prompt: String },
    Script { script: String, args: ScriptArgs },
    Review { always: Vec<String>, when: OrderedMap<Vec<String>> },
    Branch { ticket: Option<String>, hotfix: Option<String>, name: Option<String>, from: Option<String> },
    Ask { title: String, fields: Vec<AskField>, prefill: Option<String> },
    SyncBase { from: Option<String> },
}

/// One stage of a pipeline: what every stage has, and what its kind adds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stage {
    pub id: String,
    pub for_each: Option<String>,
    pub component: Option<String>,
    pub per_repo: bool,
    pub per_project: bool,
    pub quiet: bool,
    pub scope: StageScope,
    pub run_if: Option<String>,
    pub run_if_script: Option<String>,
    pub skip_if_set: Option<String>,
    pub gate: bool,
    pub confirm: Option<ConfirmRule>,
    pub targets: Option<String>,
    pub on_fail: Option<FixRule>,
    pub on_blocking: Option<OnBlocking>,
    pub result: Option<OrderedMap<FieldType>>,
    pub require_changes: bool,
    pub model: Option<String>,
    #[serde(flatten)]
    pub kind: StageKind,
}

impl Stage {
    /// Whether the stage runs an agent: `agent`, `agent_by_kind` or `skill`.
    pub fn is_agent(&self) -> bool {
        matches!(self.kind, StageKind::Agent { .. } | StageKind::AgentByKind { .. } | StageKind::Skill { .. })
    }

    /// The prompt template of an agent stage.
    pub fn prompt(&self) -> &str {
        match &self.kind {
            StageKind::Agent { prompt, .. } | StageKind::AgentByKind { prompt, .. } | StageKind::Skill { prompt, .. } => prompt,
            _ => "",
        }
    }
}

/// A parsed pipeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PipelineDef {
    pub name: String,
    pub title: String,
    pub description: String,
    pub inputs: Vec<PipelineInput>,
    pub stages: Vec<Stage>,
    pub report: Option<String>,
}

fn invalid<T>(message: String) -> AppResult<T> {
    Err(AppError::Invalid(message))
}

fn str_of(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) if !text.trim().is_empty() => Some(text.trim().to_owned()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

fn list_of(values: &[Value]) -> Vec<String> {
    values.iter().filter_map(|value| str_of(Some(value))).collect()
}

fn object_of(value: Option<&Value>) -> Option<&Map<String, Value>> {
    value?.as_object()
}

fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Number(number)) => number.as_f64().is_some_and(|n| n != 0.0),
        Some(_) => true,
    }
}

/// A path that stays inside the plugin folder.
pub fn inside_plugin(path: &str) -> bool {
    let drive = path.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) && path.as_bytes().get(1) == Some(&b':');
    !path.contains("..") && !path.starts_with('/') && !drive && !path.starts_with('\\')
}

fn arg_name(key: &str) -> bool {
    let mut chars = key.chars();
    chars.next().is_some_and(|first| first.is_ascii_alphabetic()) && chars.all(|next| next.is_ascii_alphanumeric() || next == '_')
}

fn js_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// `{ script, args }` naming a script inside the plugin; None when missing or outside it.
pub fn script_ref(raw: &Value) -> Option<ScriptRef> {
    let record = raw.as_object();
    let script = str_of(record.and_then(|record| record.get("script")))?;
    if !inside_plugin(&script) {
        return None;
    }
    let args = object_of(record.and_then(|record| record.get("args")));
    Some(ScriptRef { script, args: args.map(|args| args.iter().filter(|(key, _)| arg_name(key)).map(|(key, value)| (key.clone(), js_text(value))).collect()).unwrap_or_default() })
}

fn fix_rule(value: Option<&Value>, place: &str) -> AppResult<FixRule> {
    let record = object_of(value);
    let Some(fix_with) = str_of(record.and_then(|record| record.get("fix_with"))) else {
        return invalid(format!("{place} needs fix_with"));
    };
    let rounds = record.and_then(|record| record.get("max_rounds")).filter(|value| !value.is_null());
    let max = match rounds {
        None => Some(i64::from(DEFAULT_FIX_ROUNDS)),
        Some(Value::Number(number)) => number.as_i64().filter(|_| number.is_i64() || number.is_u64()),
        Some(Value::String(text)) => text.trim().parse::<i64>().ok(),
        Some(_) => None,
    };
    let max_rounds = max.and_then(|max| u32::try_from(max).ok()).filter(|max| *max <= MAX_FIX_ROUNDS).unwrap_or(DEFAULT_FIX_ROUNDS);
    Ok(FixRule { fix_with, max_rounds })
}

fn result_spec(value: Option<&Value>, place: &str) -> AppResult<Option<OrderedMap<FieldType>>> {
    let Some(record) = object_of(value) else {
        return Ok(None);
    };
    let mut fields = Vec::new();
    for (key, kind) in record {
        let Some(parsed) = field_type(kind) else {
            return invalid(format!("{place}: result field \"{key}\" has an unknown type"));
        };
        fields.push((key.clone(), parsed));
    }
    Ok(Some(OrderedMap(fields)))
}

fn parse_input(name: &str, value: &Value) -> AppResult<PipelineInput> {
    let record = value.as_object().cloned().unwrap_or_default();
    let declared = record.get("type").and_then(Value::as_str);
    let pick = if declared == Some("pick") { script_ref(&json!({ "script": record.get("source"), "args": record.get("args") })) } else { None };
    if declared == Some("pick") && pick.is_none() {
        return invalid(format!("input \"{name}\": a pick needs source, a script inside the plugin"));
    }
    let kind = match declared {
        Some("text") => InputType::Text,
        Some("component") => InputType::Component,
        Some("toggle") => InputType::Toggle,
        Some("pick") => InputType::Pick,
        _ => InputType::Line,
    };
    let default = match record.get("default") {
        Some(value @ (Value::Bool(_) | Value::String(_))) => value.clone(),
        _ if kind == InputType::Toggle => Value::Bool(false),
        _ => Value::String(String::new()),
    };
    Ok(PipelineInput {
        name: name.to_owned(),
        label: str_of(record.get("label")).unwrap_or_else(|| name.to_owned()),
        kind,
        placeholder: str_of(record.get("placeholder")).unwrap_or_default(),
        required: record.get("required") == Some(&Value::Bool(true)),
        default,
        pick,
    })
}

fn confirm_rule(raw: Option<&Value>) -> Option<ConfirmRule> {
    let confirm = object_of(raw)?;
    Some(ConfirmRule {
        text: str_of(confirm.get("text")).unwrap_or_else(|| DEFAULT_CONFIRM_TEXT.to_owned()),
        unless_mode: str_of(confirm.get("unless_mode")),
        show: str_of(confirm.get("show")),
        edit: str_of(confirm.get("edit")),
        skippable: confirm.get("skippable") == Some(&Value::Bool(true)),
        purpose: if confirm.get("purpose").and_then(Value::as_str) == Some("fix") { ConfirmPurpose::Fix } else { ConfirmPurpose::Post },
        again: str_of(confirm.get("again")),
    })
}

fn on_blocking(record: &Map<String, Value>, place: &str) -> AppResult<Option<OnBlocking>> {
    match record.get("on_blocking") {
        Some(Value::String(text)) if text == "stop" => Ok(Some(OnBlocking::Stop)),
        Some(Value::String(text)) if text == "report" => Ok(Some(OnBlocking::Report)),
        other if truthy(other) => fix_rule(other, &format!("{place} on_blocking")).map(|rule| Some(OnBlocking::Fix(rule))),
        _ => Ok(None),
    }
}

fn stage_kind(record: &Map<String, Value>, kind: &str, id: &str, place: &str) -> AppResult<StageKind> {
    let prompt = str_of(record.get("prompt")).unwrap_or_default();
    Ok(match kind {
        "agent" => StageKind::Agent { agent: str_of(record.get("agent")).unwrap_or_default(), prompt },
        "agent_by_kind" => {
            let Some(map) = object_of(record.get("agent_by_kind")) else {
                return invalid(format!("{place}: agent_by_kind must map component kinds to agents"));
            };
            StageKind::AgentByKind { by_kind: OrderedMap(map.iter().map(|(kind, agent)| (kind.clone(), str_of(Some(agent)).unwrap_or_default())).collect()), prompt }
        }
        "skill" => StageKind::Skill { skill: str_of(record.get("skill")).unwrap_or_default(), prompt },
        "script" => {
            let script = str_of(record.get("script")).unwrap_or_default();
            if !inside_plugin(&script) {
                return invalid(format!("{place}: the script must be inside the plugin"));
            }
            let args = match record.get("args") {
                Some(Value::String(text)) => ScriptArgs::Whole(text.clone()),
                other => {
                    ScriptArgs::Fields(OrderedMap(object_of(other).map(|args| args.iter().map(|(key, value)| (key.clone(), str_of(Some(value)).unwrap_or_default())).collect()).unwrap_or_default()))
                }
            };
            StageKind::Script { script, args }
        }
        "review" => {
            let review = object_of(record.get("review")).cloned().unwrap_or_default();
            let when = object_of(review.get("when"))
                .map(|when| when.iter().map(|(reviewer, checks)| (reviewer.clone(), checks.as_array().map(|checks| list_of(checks)).unwrap_or_default())).collect())
                .unwrap_or_default();
            StageKind::Review { always: review.get("always").and_then(Value::as_array).map(|items| list_of(items)).unwrap_or_default(), when: OrderedMap(when) }
        }
        "branch" => {
            let branch = object_of(record.get("branch")).cloned().unwrap_or_default();
            StageKind::Branch { ticket: str_of(branch.get("ticket")), hotfix: str_of(branch.get("hotfix")), name: str_of(branch.get("name")), from: str_of(branch.get("from")) }
        }
        _ => {
            let ask = object_of(record.get("ask")).cloned().unwrap_or_default();
            let fields = object_of(ask.get("fields"))
                .map(|fields| {
                    fields
                        .iter()
                        .map(|(name, field)| AskField {
                            name: name.clone(),
                            label: str_of(field.get("label")).unwrap_or_else(|| name.clone()),
                            required: field.get("required") == Some(&Value::Bool(true)),
                        })
                        .collect()
                })
                .unwrap_or_default();
            StageKind::Ask { title: str_of(ask.get("title")).unwrap_or_else(|| id.to_owned()), fields, prefill: str_of(ask.get("prefill")) }
        }
    })
}

/// A stage from its parsed YAML.
pub fn parse_stage(raw: &Value) -> AppResult<Stage> {
    let record = raw.as_object();
    let Some(id) = str_of(record.and_then(|record| record.get("id"))) else {
        return invalid("a stage without an id".to_owned());
    };
    let Some(record) = record else {
        return invalid("a stage without an id".to_owned());
    };
    let place = format!("stage \"{id}\"");
    let kinds: Vec<&str> = STAGE_KINDS.iter().copied().filter(|kind| record.contains_key(*kind)).collect();
    let on_fail = if truthy(record.get("on_fail")) { Some(fix_rule(record.get("on_fail"), &format!("{place} on_fail"))?) } else { None };
    let blocking = on_blocking(record, &place)?;
    let result = result_spec(record.get("result"), &place)?;
    let [kind] = kinds.as_slice() else {
        return invalid(format!("{place} needs exactly one of {}", STAGE_KINDS.join(", ")));
    };
    Ok(Stage {
        for_each: str_of(record.get("for_each")),
        component: str_of(record.get("component")),
        per_repo: record.get("per").and_then(Value::as_str) == Some("repo"),
        per_project: record.get("per").and_then(Value::as_str) == Some("project"),
        quiet: record.get("quiet") == Some(&Value::Bool(true)),
        scope: if record.get("scope").and_then(Value::as_str) == Some("product") { StageScope::Product } else { StageScope::Component },
        run_if: str_of(record.get("run_if")),
        run_if_script: str_of(record.get("run_if_script")),
        skip_if_set: str_of(record.get("skip_if_set")),
        gate: record.get("gate").and_then(Value::as_str) == Some("approve"),
        confirm: confirm_rule(record.get("confirm")),
        targets: str_of(record.get("targets")),
        on_fail,
        on_blocking: blocking,
        result,
        require_changes: record.get("require_changes") == Some(&Value::Bool(true)),
        model: str_of(record.get("model")),
        kind: stage_kind(record, kind, &id, &place)?,
        id,
    })
}

fn check_references(file: &str, stages: &[Stage], report: Option<&str>) -> AppResult<()> {
    let mut ids = HashSet::new();
    for stage in stages {
        if !ids.insert(stage.id.as_str()) {
            return invalid(format!("{file}: two stages are called \"{}\"", stage.id));
        }
    }
    for stage in stages {
        let blocking_rule = match &stage.on_blocking {
            Some(OnBlocking::Fix(rule)) => Some(rule),
            _ => None,
        };
        for rule in [stage.on_fail.as_ref(), blocking_rule].into_iter().flatten() {
            if !ids.contains(rule.fix_with.as_str()) {
                return invalid(format!("{file}: stage \"{}\" fixes with \"{}\", which isn't a stage", stage.id, rule.fix_with));
            }
        }
        if let Some(show) = stage.confirm.as_ref().and_then(|confirm| confirm.show.as_deref()) {
            if !ids.contains(show) {
                return invalid(format!("{file}: stage \"{}\" shows \"{show}\", which isn't a stage", stage.id));
            }
        }
        if let Some(edit) = stage.confirm.as_ref().and_then(|confirm| confirm.edit.as_deref()) {
            let mut parts = edit.split('.');
            let valid = matches!((parts.next(), parts.next(), parts.next()), (Some(from), Some(key), None) if !from.is_empty() && !key.is_empty() && ids.contains(from));
            if !valid {
                return invalid(format!("{file}: stage \"{}\" edits \"{edit}\"; it must be <stage>.<key> of an earlier stage", stage.id));
            }
        }
    }
    if let Some(report) = report {
        if !ids.contains(report) {
            return invalid(format!("{file}: report names \"{report}\", which isn't a stage"));
        }
    }
    Ok(())
}

/// A pipeline from its parsed YAML. Refuses a stage the engine cannot run, naming the reason; nothing is guessed.
pub fn parse_pipeline(raw: &Value, file: &str) -> AppResult<PipelineDef> {
    let record = raw.as_object();
    let Some(name) = str_of(record.and_then(|record| record.get("name"))) else {
        return invalid(format!("{file}: needs a name"));
    };
    let Some(record) = record else {
        return invalid(format!("{file}: needs a name"));
    };
    let mut stages = Vec::new();
    for (index, stage) in record.get("stages").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default().iter().enumerate() {
        stages.push(parse_stage(stage).map_err(|error| AppError::Invalid(format!("{file}: {error} (stage {})", index + 1)))?);
    }
    if stages.is_empty() {
        return invalid(format!("{file}: has no stages"));
    }
    let report = str_of(record.get("report"));
    check_references(file, &stages, report.as_deref())?;
    let mut inputs = Vec::new();
    for (key, value) in object_of(record.get("inputs")).cloned().unwrap_or_default() {
        inputs.push(parse_input(&key, &value).map_err(|error| AppError::Invalid(format!("{file}: {error}")))?);
    }
    Ok(PipelineDef { title: str_of(record.get("title")).unwrap_or_else(|| name.clone()), description: str_of(record.get("description")).unwrap_or_default(), name, report, inputs, stages })
}

/// The pipeline with [`SYNC_BASE_STAGE`] first, fetching and fast-forwarding the base branch the run's branch stage
/// starts from (or each repo's own base) before anything else; a pipeline that already has such a stage is kept.
pub fn with_sync_base(mut def: PipelineDef) -> PipelineDef {
    if def.stages.iter().any(|stage| stage.id == SYNC_BASE_STAGE) {
        return def;
    }
    let from = def.stages.iter().find_map(|stage| match &stage.kind {
        StageKind::Branch { from, .. } => from.clone(),
        _ => None,
    });
    let stage = Stage {
        id: SYNC_BASE_STAGE.to_owned(),
        for_each: None,
        component: None,
        per_repo: false,
        per_project: false,
        quiet: false,
        scope: StageScope::Component,
        run_if: None,
        run_if_script: None,
        skip_if_set: None,
        gate: false,
        confirm: None,
        targets: None,
        on_fail: None,
        on_blocking: None,
        result: None,
        require_changes: false,
        model: None,
        kind: StageKind::SyncBase { from },
    };
    def.stages.insert(0, stage);
    def
}

/// Every pipeline the plugin lists; broken files are reported, not returned as errors.
pub fn load_pipelines(pipelines: &[crate::protocol::PipelineFile]) -> (Vec<PipelineDef>, Vec<String>) {
    let mut defs = Vec::new();
    let mut problems = Vec::new();
    for source in pipelines {
        if let Some(error) = source.error.as_ref().filter(|error| !error.is_empty()) {
            problems.push(format!("{}: {error}", source.file));
            continue;
        }
        match parse_pipeline(source.definition.as_ref().unwrap_or(&Value::Null), &source.file) {
            Ok(def) => defs.push(def),
            Err(error) => problems.push(error.to_string()),
        }
    }
    (defs, problems)
}

/// The pipelines of a plugin context as the start dialog lists them, and the files that could not be read.
pub fn catalog(context: &OrchestrationContext) -> PipelineCatalog {
    catalog_of(&context.pipelines)
}

/// The pipelines of the files a plugin names as the start dialog lists them, and the files that could not be read.
pub fn catalog_of(files: &[crate::protocol::PipelineFile]) -> PipelineCatalog {
    let (defs, problems) = load_pipelines(files);
    PipelineCatalog {
        pipelines: defs
            .into_iter()
            .map(|def| PipelineSummary { stages: def.stages.iter().map(|stage| stage.id.clone()).collect(), name: def.name, title: def.title, description: def.description, inputs: def.inputs })
            .collect(),
        problems,
    }
}

#[cfg(test)]
#[path = "../tests/unit/definition.rs"]
mod tests;
