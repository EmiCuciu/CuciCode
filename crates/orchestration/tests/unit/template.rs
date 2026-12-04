use super::*;
use crate::definition::ScriptArgs;
use serde_json::json;

fn scope() -> TemplateScope {
    let mut scope = TemplateScope::default();
    scope.inputs.insert("ticket".to_owned(), json!("NEX-1"));
    scope.inputs.insert("empty".to_owned(), json!(""));
    scope.component = Some(json!({ "id": "api", "kind": "backend" }));
    scope.summary = Some("the summary".to_owned());
    scope
        .stages
        .insert("plan".to_owned(), StageScope { report: Some("The plan".to_owned()), result: json!({ "title": "T", "components": ["api", "web"], "nested": { "deep": 3 } }).as_object().cloned() });
    scope
}

#[test]
fn fills_inputs_component_summary_and_stage_values() {
    let filled = fill("{{inputs.ticket}} {{component.id}} {{summary}} {{plan.title}} {{plan.report}}", &scope());
    assert_eq!(filled, "NEX-1 api the summary T The plan");
}

#[test]
fn joins_lists_and_reaches_nested_fields() {
    assert_eq!(fill("{{plan.components}}", &scope()), "api, web");
    assert_eq!(fill("{{plan.nested.deep}}", &scope()), "3");
}

#[test]
fn uses_the_fallback_only_for_empty_values() {
    assert_eq!(fill("{{inputs.empty|none}} {{inputs.missing|none}} {{inputs.ticket|none}}", &scope()), "none none NEX-1");
}

#[test]
fn collapses_blank_lines_and_trims() {
    assert_eq!(fill("\n a\n\n\n\n{{inputs.missing}}\n\n\nb \n", &scope()), "a\n\nb");
}

#[test]
fn passes_every_field_of_a_whole_result() {
    let args = fill_args(&ScriptArgs::Whole("{{plan}}".to_owned()), &scope());
    assert_eq!(args.get("title").map(String::as_str), Some("T"));
    assert_eq!(args.get("components").map(String::as_str), Some("api, web"));
}

#[test]
fn fills_each_named_argument() {
    let fields = OrderedMap(vec![("ticket".to_owned(), "{{inputs.ticket}}".to_owned())]);
    let args = fill_args(&ScriptArgs::Fields(fields), &scope());
    assert_eq!(args.get("ticket").map(String::as_str), Some("NEX-1"));
}

#[test]
fn counts_only_true_as_truthy() {
    let mut scope = scope();
    scope.stages.insert("check".to_owned(), StageScope { report: None, result: json!({ "yes": true, "text": "true", "no": false, "word": "yes" }).as_object().cloned() });
    assert!(truthy(&scope, "check.yes"));
    assert!(truthy(&scope, "check.text"));
    assert!(!truthy(&scope, "check.no"));
    assert!(!truthy(&scope, "check.word"));
    assert!(!truthy(&scope, "check.missing"));
}
