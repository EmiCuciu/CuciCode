use super::*;
use crate::protocol::PipelineFile;
use serde_json::json;

fn error_of(raw: Value) -> String {
    parse_pipeline(&raw, "p.yaml").unwrap_err().to_string()
}

#[test]
fn parses_a_pipeline_with_a_title_inputs_and_stages() {
    let def = parse_pipeline(&json!({ "name": "ship", "inputs": { "t": { "label": "T", "required": true } }, "stages": [{ "id": "a", "script": "scripts/a.py" }] }), "p.yaml").unwrap();
    assert_eq!((def.name.as_str(), def.title.as_str(), def.stages.len(), def.inputs.len()), ("ship", "ship", 1, 1));
}

#[test]
fn refuses_what_the_engine_cannot_run_and_names_the_reason() {
    assert!(error_of(json!({ "stages": [] })).contains("needs a name"));
    assert!(error_of(json!({ "name": "x", "stages": [] })).contains("has no stages"));
    let twice = json!({ "name": "x", "stages": [{ "id": "a", "script": "s.py" }, { "id": "a", "script": "s.py" }] });
    assert!(error_of(twice).contains("two stages are called \"a\""));
    let outside = json!({ "name": "x", "stages": [{ "id": "a", "script": "../s.py" }] });
    assert!(error_of(outside).contains("stage 1"));
    let unknown_fix = json!({ "name": "x", "stages": [{ "id": "a", "script": "s.py", "on_fail": { "fix_with": "ghost" } }] });
    assert!(error_of(unknown_fix).contains("which isn't a stage"));
}

#[test]
fn keeps_scripts_inside_the_plugin() {
    assert!(inside_plugin("scripts/a.py"));
    assert!(!inside_plugin("../a.py"));
    assert!(!inside_plugin("/etc/a.py"));
    assert!(!inside_plugin("C:\\a.py"));
    assert!(script_ref(&json!({ "script": "../a.py" })).is_none());
}

#[test]
fn reports_broken_files_without_failing_the_good_ones() {
    let files = vec![
        PipelineFile { file: "ok.yaml".to_owned(), definition: Some(json!({ "name": "ok", "stages": [{ "id": "a", "script": "s.py" }] })), error: None },
        PipelineFile { file: "bad.yaml".to_owned(), definition: None, error: Some("bad yaml".to_owned()) },
        PipelineFile { file: "empty.yaml".to_owned(), definition: Some(json!({ "name": "e" })), error: None },
    ];
    let catalog = catalog_of(&files);
    assert_eq!(catalog.pipelines.len(), 1);
    assert_eq!(catalog.pipelines[0].stages, ["a"]);
    assert_eq!(catalog.problems.len(), 2);
    assert!(catalog.problems[0].contains("bad.yaml: bad yaml"));
}

#[test]
fn round_trips_through_json_for_runs_saved_with_their_pipeline() {
    let def = parse_pipeline(&json!({ "name": "ship", "stages": [{ "id": "a", "script": "s.py" }, { "id": "b", "agent": "kit:dev", "scope": "component" }] }), "p.yaml").unwrap();
    let again: PipelineDef = serde_json::from_value(serde_json::to_value(&def).unwrap()).unwrap();
    assert_eq!(again, def);
}

#[test]
fn every_pipeline_starts_by_bringing_its_base_branch_up_to_date() {
    let def =
        parse_pipeline(&json!({ "name": "ship", "stages": [{ "id": "branch", "branch": { "from": "{{inputs.target}}" } }, { "id": "commit", "script": "scripts/commit.py" }] }), "ship.yaml").unwrap();
    let synced = with_sync_base(def);
    assert_eq!(synced.stages.iter().map(|stage| stage.id.as_str()).collect::<Vec<_>>(), vec![SYNC_BASE_STAGE, "branch", "commit"]);
    assert_eq!(synced.stages[0].kind, StageKind::SyncBase { from: Some("{{inputs.target}}".to_owned()) });
    assert_eq!(with_sync_base(synced.clone()), synced);
}
