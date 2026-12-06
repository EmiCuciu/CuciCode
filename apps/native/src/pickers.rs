//! The choices behind the effort and output style pickers under the chat composer.

use serde_json::Value;

use crate::info::ModelChoice;

/// Efforts offered when the model does not list its own.
pub const DEFAULT_EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
/// Styles offered before Claude Code reports its list, which also holds custom and plugin styles.
pub const BUILT_IN_STYLES: [&str; 5] = ["default", "Concise", "Explanatory", "Learning", "Proactive"];
/// The picker entry that leaves the effort to the model.
pub const DEFAULT_EFFORT_LABEL: &str = "Default effort";

/// The efforts of the selected model, or the standard list when the model names none.
pub fn effort_levels(models: &[ModelChoice], selected: Option<&str>) -> Vec<String> {
    let listed = selected.and_then(|value| models.iter().find(|model| model.value == value)).map(|model| model.effort_levels.clone()).unwrap_or_default();
    if listed.is_empty() {
        DEFAULT_EFFORTS.iter().map(|effort| (*effort).to_owned()).collect()
    } else {
        listed
    }
}

/// The output style in force, from `chat.info`.
pub fn current_style(info: &Value) -> Option<String> {
    info.get("outputStyle").and_then(Value::as_str).filter(|style| !style.is_empty()).map(str::to_owned)
}

/// The output styles to offer: the session's own list (built-ins, the user's and plugins' styles such as ADHD Caveman)
/// or the built-in names before it is known, always including the one in force.
pub fn style_choices(info: Option<&Value>, current: Option<&str>) -> Vec<String> {
    let mut styles: Vec<String> = info
        .and_then(|info| info.get("outputStyles"))
        .and_then(Value::as_array)
        .map(|styles| styles.iter().filter_map(Value::as_str).map(str::to_owned).collect())
        .unwrap_or_else(|| BUILT_IN_STYLES.iter().map(|style| (*style).to_owned()).collect());
    if let Some(current) = current {
        if !styles.iter().any(|style| style == current) {
            styles.push(current.to_owned());
        }
    }
    styles
}
