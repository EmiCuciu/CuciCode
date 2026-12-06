//! The pure parts of the Team plugin screen: which settings show, the options of a select, the value a text or number
//! field saves, and the status and detail lines of a repo. They follow `orchestrationLogic.ts` of the Tauri app.

use std::collections::BTreeMap;

use cucicode_orchestration::manifest::{Derived, Setting, SettingKind, SettingValue};
use cucicode_orchestration::RepoState;
use serde_json::{Map, Number, Value};

/// The label of the empty option of a select whose options come from a script, when the setting has no placeholder.
pub const NOT_CHOSEN_LABEL: &str = "Not chosen";
const NOT_A_NUMBER: &str = "Enter a number.";
const NO_GIT_STATUS: &str = "no git: pipelines can't work here";
const REMOVED_STATUS: &str = "removed from this project";
const ONBOARDED_STATUS: &str = "onboarded";
const NOT_ONBOARDED_STATUS: &str = "not onboarded";

/// One option of a select: the value saved and the label shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionEntry {
    pub value: String,
    pub label: String,
}

/// How a repo's status text is colored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepoTone {
    Quiet,
    Good,
    Warn,
}

/// The value of a setting now: what the user chose, else the manifest's default.
pub fn current_value(setting: &Setting, values: &BTreeMap<String, SettingValue>) -> SettingValue {
    values.get(&setting.id).cloned().unwrap_or_else(|| setting.default.clone())
}

/// The current value of a setting as text.
pub fn current_text(setting: &Setting, values: &BTreeMap<String, SettingValue>) -> String {
    current_value(setting, values).text()
}

/// The settings that apply now: a setting with `when` shows only while those settings have those values.
pub fn visible_settings<'a>(settings: &'a [Setting], values: &BTreeMap<String, SettingValue>) -> Vec<&'a Setting> {
    let value_of = |id: &str| settings.iter().find(|setting| setting.id == id).map(|setting| current_text(setting, values));
    settings.iter().filter(|setting| setting.when.iter().all(|(id, expected)| value_of(id).is_some_and(|text| &text == expected))).collect()
}

/// The options an options script answered with; entries without a value are skipped and a missing label is the value.
pub fn parse_options(data: Option<&Map<String, Value>>) -> Vec<OptionEntry> {
    let raw = data.and_then(|data| data.get("options")).and_then(Value::as_array).cloned().unwrap_or_default();
    raw.iter()
        .filter_map(|option| {
            let text = |key: &str| option.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
            let value = text("value");
            let label = text("label");
            (!value.is_empty()).then(|| OptionEntry { label: if label.is_empty() { value.clone() } else { label }, value })
        })
        .collect()
}

/// The options a manifest declares in the setting itself.
pub fn declared_options(setting: &Setting) -> Vec<OptionEntry> {
    setting.options.iter().map(|option| OptionEntry { value: option.clone(), label: option.clone() }).collect()
}

/// What a select lists: an empty option when a script fills it, the current value when it is not among the options, then the options.
pub fn select_choices(setting: &Setting, options: &[OptionEntry], current: &str) -> Vec<OptionEntry> {
    let mut choices = Vec::new();
    if setting.options_script.is_some() {
        let label = if setting.placeholder.is_empty() { NOT_CHOSEN_LABEL } else { setting.placeholder.as_str() };
        choices.push(OptionEntry { value: String::new(), label: label.to_owned() });
    }
    if !current.is_empty() && !options.iter().any(|option| option.value == current) {
        choices.push(OptionEntry { value: current.to_owned(), label: current.to_owned() });
    }
    choices.extend(options.iter().cloned());
    choices
}

/// The JSON a text or number field saves; a number field refuses what is not a number.
pub fn typed_value(kind: SettingKind, text: &str) -> Result<Value, String> {
    if kind != SettingKind::Number {
        return Ok(Value::String(text.to_owned()));
    }
    let number: f64 = text.trim().parse().map_err(|_| NOT_A_NUMBER.to_owned())?;
    let whole = number.fract() == 0.0 && number.abs() < 1e15;
    let parsed = if whole { Some(Number::from(number as i64)) } else { Number::from_f64(number) };
    parsed.map(Value::Number).ok_or_else(|| NOT_A_NUMBER.to_owned())
}

/// The status text of a repo and how to color it.
pub fn repo_status(repo: &RepoState) -> (&'static str, RepoTone) {
    if !repo.git {
        (NO_GIT_STATUS, RepoTone::Quiet)
    } else if !repo.included {
        (REMOVED_STATUS, RepoTone::Quiet)
    } else if repo.onboarded {
        (ONBOARDED_STATUS, RepoTone::Good)
    } else {
        (NOT_ONBOARDED_STATUS, RepoTone::Warn)
    }
}

/// Lines about a repo's branch flow and components.
pub fn repo_details(repo: &RepoState) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(base) = &repo.base {
        let mut flow = vec![format!("base {base}")];
        if !repo.protected.is_empty() {
            flow.push(format!("protected {}", repo.protected.join(", ")));
        }
        if let Some(hotfix) = &repo.hotfix_base {
            flow.push(format!("hotfix from {hotfix}"));
        }
        lines.push(flow.join(" · "));
    }
    if !repo.components.is_empty() {
        let components: Vec<String> = repo
            .components
            .iter()
            .enumerate()
            .map(|(index, id)| match repo.stacks.get(index).filter(|stack| !stack.is_empty()) {
                Some(stack) => format!("{id} ({stack})"),
                None => id.clone(),
            })
            .collect();
        lines.push(format!("components: {}", components.join(", ")));
    }
    lines
}

/// How many of the repos are git repos the user kept.
pub fn kept_count(repos: &[RepoState]) -> usize {
    repos.iter().filter(|repo| repo.git && repo.included).count()
}

/// The note about a key that is worked out from two others.
pub fn derived_line(derived: &Derived) -> String {
    format!("{} is worked out from {} and {}.", derived.env, derived.basic[0], derived.basic[1])
}
