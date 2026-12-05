#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use std::collections::HashMap;
use std::path::Path;

use serde_json::{json, Map, Value};

use cucicode_orchestration::protocol::RunAnswer;
use cucicode_orchestration::repos::{BranchFlow, ComponentInfo, RepoInfo};
use support::*;

const TIME_FIELDS: [&str; 4] = ["createdAt", "updatedAt", "endedAt", "ms"];

fn fixture(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("parity").join(name);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn normalize(value: &Value, run_id: &str) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.iter().map(|item| normalize(item, run_id)).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, item)| {
                    let normalized = if key == "id" && item == run_id {
                        json!("RUN")
                    } else if TIME_FIELDS.contains(&key.as_str()) && item.is_number() {
                        json!(0)
                    } else {
                        normalize(item, run_id)
                    };
                    (key.clone(), normalized)
                })
                .collect::<Map<String, Value>>(),
        ),
        Value::Number(number) => match number.as_f64() {
            Some(float) if float.fract() == 0.0 && float.abs() < 1e15 => json!(float as i64),
            _ => value.clone(),
        },
        other => other.clone(),
    }
}

fn repos(scenario: &Value) -> Vec<RepoInfo> {
    scenario["repos"]
        .as_array()
        .unwrap()
        .iter()
        .map(|repo| {
            let text = |key: &str| repo[key].as_str().unwrap().to_owned();
            RepoInfo {
                path: text("path"),
                name: text("name"),
                components: repo["components"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|component| ComponentInfo {
                        id: component["id"].as_str().unwrap().into(),
                        kind: component["kind"].as_str().unwrap().into(),
                        stack: component["stack"].as_str().unwrap().into(),
                        path: component["path"].as_str().unwrap().into(),
                    })
                    .collect(),
                branches: Some(BranchFlow {
                    base: text("base"),
                    protected: repo["protected"].as_array().unwrap().iter().map(|item| item.as_str().unwrap().to_owned()).collect(),
                    hotfix_base: repo["hotfixBase"].as_str().map(str::to_owned),
                    naming: None,
                }),
                sections: repo["sections"].as_array().unwrap().iter().map(|item| item.as_str().unwrap().to_owned()).collect(),
            }
        })
        .collect()
}

fn outcome(canned: &Value) -> cucicode_orchestration::executors::AgentOutcome {
    agent_ok(canned["report"].as_str().unwrap_or_default(), canned.get("result").filter(|result| !result.is_null()).cloned())
}

async fn run(scenario: &Value, item: &Value) -> Value {
    let mut scripts: HashMap<String, Value> = scenario["scripts"].as_object().unwrap().iter().map(|(key, value)| (key.clone(), value.clone())).collect();
    for (key, value) in item["scripts"].as_object().unwrap() {
        scripts.insert(key.clone(), value.clone());
    }
    let agents = scenario["agents"].clone();
    let script = script_fn(move |request| match scripts.get(&request.script) {
        Some(canned) => script_exit(canned["output"].as_str().unwrap(), i32::try_from(canned["exitCode"].as_i64().unwrap()).unwrap()),
        None => script_ok("ok"),
    });
    let agent = agent_fn(move |request| match request.agent.as_deref().and_then(|name| agents.get(name)) {
        Some(canned) => outcome(canned),
        None => agent_ok("", None),
    });
    let pipeline = def(scenario["pipeline"].clone());
    let h = Harness::new(Fake::new(repos(scenario), script, agent), vec![pipeline.clone()]);
    let scope: Vec<&str> = scenario["repos"].as_array().unwrap().iter().map(|repo| repo["path"].as_str().unwrap()).collect();
    let run = h.engine.start(start(&pipeline.name, &scope, "normal", scenario["inputs"].clone())).unwrap();
    let mut seen = Vec::new();
    for step in item["steps"].as_array().unwrap() {
        if step == "settle" {
            h.settle().await;
            seen.push(normalize(&serde_json::to_value(h.last()).unwrap(), &run.id));
        } else {
            let answer: RunAnswer = serde_json::from_value(step["answer"].clone()).unwrap();
            h.engine.answer(&run.id, answer).unwrap();
        }
    }
    json!({ "name": item["name"], "views": seen })
}

#[tokio::test]
async fn run_views_match_the_snapshot_the_node_engine_produced() {
    let scenario = fixture("scenario.json");
    let snapshot = fixture("snapshot.json");
    let expected = snapshot.as_array().unwrap();
    let items = scenario["scenarios"].as_array().unwrap();
    assert_eq!(expected.len(), items.len());
    for (item, wanted) in items.iter().zip(expected) {
        let got = run(&scenario, item).await;
        assert_eq!(&got, wanted, "scenario {}:\nrust: {}\nnode: {}", item["name"], serde_json::to_string_pretty(&got).unwrap(), serde_json::to_string_pretty(wanted).unwrap());
    }
}
