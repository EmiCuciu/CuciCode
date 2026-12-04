use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;
use serde_json::{Map, Number, Value};

use cucicode_core::jsonfile::read_optional;

pub const MANIFEST_FILE: &str = "orchestration.json";

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ScriptRef {
    pub script: String,
    pub args: BTreeMap<String, String>,
}

/// How a command argument is entered in the command form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ArgKind {
    Line,
    Text,
    Component,
    Toggle,
}

/// What a command runs: a pipeline, a skill, an agent or a plugin script.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum CommandKind {
    Pipeline,
    Skill,
    Agent,
    Script,
}

impl CommandKind {
    /// The manifest key that declares a command of this kind.
    pub fn key(self) -> &'static str {
        match self {
            Self::Pipeline => "pipeline",
            Self::Skill => "skill",
            Self::Agent => "agent",
            Self::Script => "script",
        }
    }
}

/// How a plugin setting is edited and which values it accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum SettingKind {
    Select,
    Toggle,
    Text,
    Number,
}

/// A setting's value: a toggle's flag, a number, or the text of a text or select setting.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(untagged)]
pub enum SettingValue {
    Toggle(bool),
    Number(Number),
    Text(String),
}

impl SettingValue {
    fn of(kind: SettingKind, value: &Value) -> Option<Self> {
        match (kind, value) {
            (SettingKind::Toggle, Value::Bool(flag)) => Some(Self::Toggle(*flag)),
            (SettingKind::Number, Value::Number(number)) => Some(Self::Number(number.clone())),
            (SettingKind::Text | SettingKind::Select, Value::String(text)) => Some(Self::Text(text.clone())),
            _ => None,
        }
    }

    /// The value as an environment variable or the agents' context shows it.
    pub fn text(&self) -> String {
        match self {
            Self::Toggle(flag) => flag.to_string(),
            Self::Number(number) => number.to_string(),
            Self::Text(text) => text.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CommandArg {
    pub name: String,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: ArgKind,
    pub placeholder: String,
    pub required: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Command {
    pub id: String,
    pub label: String,
    pub kind: CommandKind,
    pub target: String,
    pub prompt: Option<String>,
    pub args: Vec<CommandArg>,
    pub confirm: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Setting {
    pub id: String,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: SettingKind,
    pub options: Vec<String>,
    pub default: SettingValue,
    pub env: Option<String>,
    pub help: String,
    pub placeholder: String,
    pub context: bool,
    pub options_script: Option<ScriptRef>,
    pub when: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Secret {
    pub env: String,
    pub label: String,
    pub help: String,
    pub url: Option<String>,
    pub masked: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Derived {
    pub env: String,
    pub basic: [String; 2],
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TaskPipeline {
    pub kind: Option<String>,
    pub pipeline: String,
}

/// The tracker tasks a project can list and the pipelines that run them.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Tasks {
    pub list: ScriptRef,
    pub input: String,
    pub pipelines: Vec<TaskPipeline>,
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Mockups {
    pub pull: Option<ScriptRef>,
    pub attach: Option<ScriptRef>,
}

/// What a plugin's `orchestration.json` declares for the app. Claude Code itself ignores this file.
#[derive(Debug, Clone, PartialEq, Default, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub commands: Vec<Command>,
    pub settings: Vec<Setting>,
    pub secrets: Vec<Secret>,
    pub derived: Vec<Derived>,
    pub onboarding: Option<String>,
    pub pipelines: Vec<String>,
    pub tasks: Option<Tasks>,
    pub prs: Option<ScriptRef>,
    pub mockups: Option<Mockups>,
    pub problems: Vec<String>,
}

const COMMAND_KINDS: [CommandKind; 4] = [CommandKind::Pipeline, CommandKind::Skill, CommandKind::Agent, CommandKind::Script];
const RESERVED_NAMES: [&str; 10] = ["PATH", "HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "SHELL", "COMSPEC", "SYSTEMROOT", "TEMP", "TMP"];
const RESERVED_PREFIXES: [&str; 5] = ["ANTHROPIC_", "CLAUDE_", "NODE_", "ELECTRON_", "CUCICODE_"];

/// A variable a plugin may not set: anything that would switch Claude Code to API billing, change how it
/// runs, or read one of CuciCode's own secrets.
pub fn reserved_env(name: &str) -> bool {
    RESERVED_NAMES.iter().any(|reserved| reserved.eq_ignore_ascii_case(name)) || RESERVED_PREFIXES.iter().any(|prefix| name.starts_with(prefix))
}

fn text(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) if !text.trim().is_empty() => Some(text.trim().to_owned()),
        _ => None,
    }
}

fn env_name(value: Option<&Value>) -> Option<String> {
    let name = text(value)?;
    let mut chars = name.chars();
    let valid = chars.next().is_some_and(|first| first.is_ascii_uppercase()) && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    (valid && !reserved_env(&name)).then_some(name)
}

/// A path that stays inside the plugin folder.
pub fn inside_plugin(path: &str) -> bool {
    !path.contains("..") && !path.starts_with('/') && !path.starts_with('\\') && !Path::new(path).is_absolute() && !path.contains(':')
}

fn identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|first| first.is_ascii_alphabetic()) && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn script_ref(value: Option<&Value>) -> Option<ScriptRef> {
    let record = value?.as_object()?;
    let script = text(record.get("script")).filter(|script| inside_plugin(script))?;
    let args = record
        .get("args")
        .and_then(Value::as_object)
        .map(|args| {
            args.iter()
                .filter(|(key, _)| identifier(key))
                .map(|(key, value)| (key.clone(), value.as_str().map_or_else(|| value.to_string(), str::to_owned)))
                .collect()
        })
        .unwrap_or_default();
    Some(ScriptRef { script, args })
}

fn parse_arg(raw: &Value) -> Option<CommandArg> {
    let record = raw.as_object()?;
    let name = text(record.get("name")).filter(|name| identifier(name))?;
    let kind = match record.get("type").and_then(Value::as_str) {
        Some("text") => ArgKind::Text,
        Some("component") => ArgKind::Component,
        Some("toggle") => ArgKind::Toggle,
        _ => ArgKind::Line,
    };
    Some(CommandArg {
        label: text(record.get("label")).unwrap_or_else(|| name.clone()),
        name,
        kind,
        placeholder: text(record.get("placeholder")).unwrap_or_default(),
        required: record.get("required").and_then(Value::as_bool).unwrap_or(false),
    })
}

fn parse_command(raw: &Value) -> Result<Command, String> {
    let record = raw.as_object().ok_or("a command must be an object")?;
    let id = text(record.get("id")).ok_or("a command without an id")?;
    let kinds: Vec<CommandKind> = COMMAND_KINDS.into_iter().filter(|kind| text(record.get(kind.key())).is_some()).collect();
    let [kind] = kinds.as_slice() else {
        return Err(format!("command \"{id}\" needs exactly one of {}", COMMAND_KINDS.map(CommandKind::key).join(", ")));
    };
    let kind = *kind;
    let target = text(record.get(kind.key())).unwrap_or_default();
    if kind == CommandKind::Script && !inside_plugin(&target) {
        return Err(format!("command \"{id}\": the script must be inside the plugin"));
    }
    Ok(Command {
        label: text(record.get("label")).unwrap_or_else(|| id.clone()),
        kind,
        prompt: if kind == CommandKind::Agent { Some(text(record.get("prompt")).unwrap_or_default()) } else { None },
        args: record.get("args").and_then(Value::as_array).map(|args| args.iter().filter_map(parse_arg).collect()).unwrap_or_default(),
        confirm: text(record.get("confirm")),
        target,
        id,
    })
}

fn accepts(kind: SettingKind, options: &[String], scripted: bool, value: &SettingValue) -> bool {
    match (kind, value) {
        (SettingKind::Select, SettingValue::Text(choice)) => scripted || options.contains(choice),
        _ => true,
    }
}

fn setting_default(kind: SettingKind, options: &[String], scripted: bool, raw: Option<&Value>) -> SettingValue {
    if let Some(value) = raw.and_then(|raw| SettingValue::of(kind, raw)).filter(|value| accepts(kind, options, scripted, value)) {
        return value;
    }
    match kind {
        SettingKind::Toggle => SettingValue::Toggle(false),
        SettingKind::Number => SettingValue::Number(Number::from(0)),
        SettingKind::Select => SettingValue::Text(options.first().cloned().unwrap_or_default()),
        SettingKind::Text => SettingValue::Text(String::new()),
    }
}

fn parse_setting(raw: &Value) -> Result<Setting, String> {
    let record = raw.as_object().ok_or("a setting must be an object")?;
    let id = text(record.get("id")).ok_or("a setting without an id")?;
    let kind = match record.get("type").and_then(Value::as_str) {
        Some("toggle") => SettingKind::Toggle,
        Some("text") => SettingKind::Text,
        Some("number") => SettingKind::Number,
        _ => SettingKind::Select,
    };
    let options: Vec<String> = record.get("options").and_then(Value::as_array).map(|items| items.iter().filter_map(|item| text(Some(item))).collect()).unwrap_or_default();
    let options_script = if kind == SettingKind::Select { script_ref(record.get("options_script")) } else { None };
    if record.contains_key("options_script") && options_script.is_none() {
        return Err(format!("setting \"{id}\": options_script must name a script inside the plugin"));
    }
    if kind == SettingKind::Select && options.is_empty() && options_script.is_none() {
        return Err(format!("setting \"{id}\" is a select without options"));
    }
    let env = env_name(record.get("env"));
    if record.contains_key("env") && env.is_none() {
        return Err(format!("setting \"{id}\": \"{}\" can't be set by a plugin", record.get("env").map(Value::to_string).unwrap_or_default()));
    }
    Ok(Setting {
        label: text(record.get("label")).unwrap_or_else(|| id.clone()),
        kind,
        default: setting_default(kind, &options, options_script.is_some(), record.get("default")),
        options,
        env,
        help: text(record.get("help")).unwrap_or_default(),
        placeholder: text(record.get("placeholder")).unwrap_or_default(),
        context: record.get("context").and_then(Value::as_bool).unwrap_or(false),
        when: record.get("when").and_then(Value::as_object).map(|when| when.iter().map(|(key, value)| (key.clone(), value_text(value))).collect()).unwrap_or_default(),
        options_script,
        id,
    })
}

fn parse_tasks(raw: &Value) -> Result<Tasks, String> {
    let record = raw.as_object().ok_or("tasks must be an object")?;
    let list = script_ref(record.get("list")).ok_or("tasks.list must name a script inside the plugin")?;
    let pipelines: Vec<TaskPipeline> = record
        .get("pipelines")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|item| Some(TaskPipeline { kind: text(item.get("kind")), pipeline: text(item.get("pipeline"))? })).collect())
        .unwrap_or_default();
    if pipelines.is_empty() {
        return Err("tasks.pipelines must name at least one pipeline".into());
    }
    Ok(Tasks { list, input: text(record.get("input")).filter(|name| identifier(name)).unwrap_or_else(|| "ticket".into()), pipelines })
}

fn optional_script(document: &Value, key: &str, problems: &mut Vec<String>) -> Option<ScriptRef> {
    let raw = document.get(key)?;
    let reference = script_ref(Some(raw));
    if reference.is_none() {
        problems.push(format!("{key}: must name a script inside the plugin"));
    }
    reference
}

fn parse_secret(raw: &Value) -> Result<Secret, String> {
    let record = raw.as_object().ok_or("a secret must be an object")?;
    let env = env_name(record.get("env")).ok_or_else(|| format!("secret {} needs an allowed environment variable name", record.get("env").map(Value::to_string).unwrap_or_default()))?;
    Ok(Secret {
        label: text(record.get("label")).unwrap_or_else(|| env.clone()),
        help: text(record.get("help")).unwrap_or_default(),
        url: text(record.get("url")).filter(|url| url.starts_with("https://")),
        masked: record.get("masked").and_then(Value::as_bool).unwrap_or(true),
        env,
    })
}

fn parse_derived(raw: &Value, secrets: &[Secret]) -> Result<Derived, String> {
    let record = raw.as_object().ok_or("a derived value must be an object")?;
    let env = env_name(record.get("env")).ok_or("a derived value needs an allowed environment variable name")?;
    let parts: Vec<String> = record.get("basic").and_then(Value::as_array).map(|items| items.iter().filter_map(|item| text(Some(item))).collect()).unwrap_or_default();
    match parts.as_slice() {
        [first, second] if [first, second].iter().all(|part| secrets.iter().any(|secret| &&secret.env == part)) => Ok(Derived { env, basic: [first.clone(), second.clone()] }),
        _ => Err(format!("derived \"{env}\": basic must name two of the plugin's secrets")),
    }
}

/// Parses the manifest; a broken entry is skipped and reported, never fatal.
pub fn parse(document: &Value) -> Manifest {
    let mut manifest = Manifest::default();
    let entries = |key: &str| document.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
    for raw in entries("commands") {
        match parse_command(&raw) {
            Ok(command) if manifest.commands.iter().any(|existing| existing.id == command.id) => manifest.problems.push(format!("command \"{}\" is declared twice", command.id)),
            Ok(command) => manifest.commands.push(command),
            Err(problem) => manifest.problems.push(problem),
        }
    }
    for raw in entries("settings") {
        match parse_setting(&raw) {
            Ok(setting) => manifest.settings.push(setting),
            Err(problem) => manifest.problems.push(problem),
        }
    }
    for raw in entries("secrets") {
        match parse_secret(&raw) {
            Ok(secret) if !manifest.secrets.iter().any(|existing| existing.env == secret.env) => manifest.secrets.push(secret),
            Ok(_) => {}
            Err(problem) => manifest.problems.push(problem),
        }
    }
    for raw in entries("derived") {
        match parse_derived(&raw, &manifest.secrets) {
            Ok(derived) => manifest.derived.push(derived),
            Err(problem) => manifest.problems.push(problem),
        }
    }
    manifest.onboarding = text(document.get("onboarding"));
    if let Some(raw) = document.get("tasks") {
        match parse_tasks(raw) {
            Ok(tasks) => manifest.tasks = Some(tasks),
            Err(problem) => manifest.problems.push(problem),
        }
    }
    manifest.prs = optional_script(document, "prs", &mut manifest.problems);
    if let Some(raw) = document.get("mockups") {
        let mut problems = Vec::new();
        let pull = optional_script(raw, "pull", &mut problems);
        let attach = optional_script(raw, "attach", &mut problems);
        manifest.problems.extend(problems.into_iter().map(|problem| format!("mockups.{problem}")));
        manifest.mockups = Some(Mockups { pull, attach });
    }
    for setting in &manifest.settings {
        for key in setting.when.keys() {
            if !manifest.settings.iter().any(|other| &other.id == key) {
                manifest.problems.push(format!("setting \"{}\": when names an unknown setting \"{key}\"", setting.id));
            }
        }
    }
    for file in entries("pipelines").iter().filter_map(|item| text(Some(item))) {
        if inside_plugin(&file) {
            manifest.pipelines.push(file);
        } else {
            manifest.problems.push(format!("{file}: must be inside the plugin"));
        }
    }
    manifest
}

/// Reads `orchestration.json` from a plugin folder; None when the plugin has none.
pub fn read(plugin_path: &Path) -> Option<Manifest> {
    match read_optional(&plugin_path.join(MANIFEST_FILE)) {
        Ok(Some(document)) => Some(parse(&document)),
        Ok(None) => None,
        Err(error) => Some(Manifest { problems: vec![error.to_string()], ..Manifest::default() }),
    }
}

/// A setting's value for a project: what the user chose, if still valid, else the plugin's default.
pub fn setting_value(setting: &Setting, chosen: &Map<String, Value>) -> SettingValue {
    chosen
        .get(&setting.id)
        .and_then(|value| SettingValue::of(setting.kind, value))
        .filter(|value| accepts(setting.kind, &setting.options, setting.options_script.is_some(), value))
        .unwrap_or_else(|| setting.default.clone())
}

/// Whether a setting applies in this project: every setting its `when` names has the listed value.
pub fn applies(setting: &Setting, settings: &[Setting], chosen: &Map<String, Value>) -> bool {
    setting.when.iter().all(|(id, expected)| settings.iter().find(|other| &other.id == id).is_some_and(|other| &setting_value(other, chosen).text() == expected))
}

/// The settings that apply in this project.
pub fn active_settings<'a>(manifest: &'a Manifest, chosen: &'a Map<String, Value>) -> impl Iterator<Item = &'a Setting> {
    manifest.settings.iter().filter(move |setting| applies(setting, &manifest.settings, chosen))
}

fn value_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// The project's values of settings marked `context`, for agents; empty when none is set.
pub fn settings_context(manifest: &Manifest, chosen: &Map<String, Value>) -> String {
    let lines: Vec<String> = active_settings(manifest, chosen)
        .filter(|setting| setting.context)
        .filter_map(|setting| {
            let value = setting_value(setting, chosen).text();
            (!value.is_empty()).then(|| format!("- {}: {value}{}", setting.label, setting.env.as_ref().map(|env| format!(" (also in ${env})")).unwrap_or_default()))
        })
        .collect();
    if lines.is_empty() {
        return String::new();
    }
    format!("# Project settings\n\nChosen for this project in CuciCode:\n\n{}", lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn sample() -> Value {
        json!({
            "version": 1,
            "onboarding": "onboarding",
            "pipelines": ["pipelines/ship.yaml", "../escape.yaml"],
            "commands": [
                { "id": "ship", "label": "Ship", "pipeline": "ship" },
                { "id": "refresh", "label": "Refresh repo", "script": "scripts/refresh.py" },
                { "id": "review-now", "agent": "code-reviewer", "prompt": "Review {{args.what}}." },
                { "id": "bad", "script": "scripts/a.py", "skill": "b" },
                { "id": "ship", "skill": "again" },
                { "id": "outside", "script": "/etc/passwd" }
            ],
            "settings": [
                { "id": "mode", "type": "select", "options": ["normal", "full-auto"], "default": "normal", "env": "ORCH_MODE" },
                { "id": "team", "type": "select", "options_script": { "script": "scripts/linear-options.py", "args": { "what": "teams" } }, "env": "LINEAR_TEAM", "context": true, "label": "Linear team" },
                { "id": "billing", "type": "text", "env": "ANTHROPIC_API_KEY" }
            ],
            "secrets": [
                { "env": "BITBUCKET_EMAIL", "label": "Email", "masked": false },
                { "env": "BITBUCKET_API_TOKEN", "url": "https://id.atlassian.com" },
                { "env": "CLAUDE_CODE_OAUTH_TOKEN" }
            ],
            "derived": [
                { "env": "ATLASSIAN_MCP_AUTH", "basic": ["BITBUCKET_EMAIL", "BITBUCKET_API_TOKEN"] },
                { "env": "OTHER", "basic": ["BITBUCKET_EMAIL", "MISSING"] }
            ]
        })
    }

    #[test]
    fn reads_commands_settings_secrets_and_reports_broken_entries() {
        let manifest = parse(&sample());
        assert_eq!(manifest.commands.iter().map(|command| command.id.as_str()).collect::<Vec<_>>(), ["ship", "refresh", "review-now"]);
        assert_eq!(manifest.commands[2].prompt.as_deref(), Some("Review {{args.what}}."));
        assert_eq!(manifest.settings.iter().map(|setting| setting.id.as_str()).collect::<Vec<_>>(), ["mode", "team"]);
        assert_eq!(manifest.secrets.iter().map(|secret| secret.env.as_str()).collect::<Vec<_>>(), ["BITBUCKET_EMAIL", "BITBUCKET_API_TOKEN"]);
        assert!(!manifest.secrets[0].masked);
        assert_eq!(manifest.derived.len(), 1);
        assert_eq!(manifest.onboarding.as_deref(), Some("onboarding"));
        assert_eq!(manifest.pipelines, ["pipelines/ship.yaml"]);
        let problems = manifest.problems.join("\n");
        for expected in ["\"bad\" needs exactly one", "\"ship\" is declared twice", "\"outside\": the script must be inside", "\"billing\"", "CLAUDE_CODE_OAUTH_TOKEN", "derived \"OTHER\"", "../escape.yaml"] {
            assert!(problems.contains(expected), "missing {expected} in {problems}");
        }
    }

    #[test]
    fn a_chosen_value_wins_only_while_it_is_valid() {
        let manifest = parse(&sample());
        let mode = &manifest.settings[0];
        assert_eq!(setting_value(mode, &Map::new()), SettingValue::Text("normal".into()));
        let chosen = json!({ "mode": "full-auto", "team": "ENG" }).as_object().cloned().unwrap_or_default();
        assert_eq!(setting_value(mode, &chosen), SettingValue::Text("full-auto".into()));
        let stale = json!({ "mode": "turbo" }).as_object().cloned().unwrap_or_default();
        assert_eq!(setting_value(mode, &stale), SettingValue::Text("normal".into()));
        assert_eq!(setting_value(&manifest.settings[1], &chosen), SettingValue::Text("ENG".into()));
        assert_eq!(settings_context(&manifest, &chosen), "# Project settings\n\nChosen for this project in CuciCode:\n\n- Linear team: ENG (also in $LINEAR_TEAM)");
        assert_eq!(settings_context(&manifest, &Map::new()), "");
    }

    #[test]
    fn reads_tasks_prs_mockups_and_when() {
        let manifest = parse(&json!({
            "tasks": { "list": { "script": "scripts/tasks.py" }, "input": "ticket", "pipelines": [{ "kind": "bug", "pipeline": "bugfix" }, { "pipeline": "ship-ticket" }] },
            "prs": { "script": "scripts/branch-prs.py" },
            "mockups": { "pull": { "script": "scripts/mockup-pull.py" }, "attach": { "script": "../attach.py" } },
            "settings": [
                { "id": "tracker", "options": ["linear", "kaneo"], "default": "linear" },
                { "id": "kaneo-project", "type": "text", "when": { "tracker": "kaneo" } },
                { "id": "orphan", "type": "text", "when": { "missing": "x" } }
            ]
        }));
        let tasks = manifest.tasks.as_ref().unwrap();
        assert_eq!(tasks.list.script, "scripts/tasks.py");
        assert_eq!(tasks.pipelines[0], TaskPipeline { kind: Some("bug".into()), pipeline: "bugfix".into() });
        assert_eq!(manifest.prs.as_ref().map(|prs| prs.script.as_str()), Some("scripts/branch-prs.py"));
        let mockups = manifest.mockups.as_ref().unwrap();
        assert!(mockups.pull.is_some() && mockups.attach.is_none());
        let problems = manifest.problems.join("\n");
        assert!(problems.contains("mockups.attach") && problems.contains("unknown setting \"missing\""), "{problems}");
        let kaneo = &manifest.settings[1];
        assert!(!applies(kaneo, &manifest.settings, &Map::new()));
        let chosen = json!({ "tracker": "kaneo" }).as_object().cloned().unwrap_or_default();
        assert!(applies(kaneo, &manifest.settings, &chosen));
        assert_eq!(active_settings(&manifest, &chosen).map(|setting| setting.id.as_str()).collect::<Vec<_>>(), ["tracker", "kaneo-project"]);
    }

    #[test]
    fn kinds_are_typed_and_values_keep_to_their_setting_kind() {
        let manifest = parse(&json!({
            "commands": [{ "id": "go", "script": "scripts/go.py", "args": [{ "name": "what", "type": "toggle" }, { "name": "why", "type": "odd" }] }],
            "settings": [
                { "id": "fast", "type": "toggle", "default": "yes" },
                { "id": "limit", "type": "number", "default": 3 },
                { "id": "note", "type": "text" }
            ]
        }));
        let command = &manifest.commands[0];
        assert_eq!(command.kind, CommandKind::Script);
        assert_eq!(command.args.iter().map(|arg| arg.kind).collect::<Vec<_>>(), [ArgKind::Toggle, ArgKind::Line]);
        assert_eq!(manifest.settings.iter().map(|setting| setting.kind).collect::<Vec<_>>(), [SettingKind::Toggle, SettingKind::Number, SettingKind::Text]);
        assert_eq!(manifest.settings[0].default, SettingValue::Toggle(false));
        let chosen = json!({ "fast": true, "limit": "many", "note": 4 }).as_object().cloned().unwrap_or_default();
        assert_eq!(setting_value(&manifest.settings[0], &chosen), SettingValue::Toggle(true));
        assert_eq!(setting_value(&manifest.settings[1], &chosen).text(), "3");
        assert_eq!(setting_value(&manifest.settings[2], &chosen), SettingValue::Text(String::new()));
        assert_eq!(serde_json::to_value(&manifest.settings[1]).unwrap()["default"], json!(3));
    }

    #[test]
    fn billing_runtime_and_private_names_are_reserved() {
        for name in ["ANTHROPIC_API_KEY", "CLAUDE_CODE_USE_BEDROCK", "PATH", "Path", "NODE_OPTIONS", "CUCICODE_GITHUB_TOKEN"] {
            assert!(reserved_env(name), "{name}");
        }
        for name in ["LINEAR_API_KEY", "ORCH_MODE", "ATLASSIAN_MCP_AUTH"] {
            assert!(!reserved_env(name), "{name}");
        }
    }
}
