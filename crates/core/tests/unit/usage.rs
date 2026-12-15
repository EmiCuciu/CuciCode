use std::io::Cursor;

use serde_json::json;

use super::*;

fn assistant(id: &str, timestamp: &str, model: &str, input: u64, output: u64) -> String {
    json!({ "type": "assistant", "timestamp": timestamp, "message": { "id": id, "model": model, "usage": { "input_tokens": input, "output_tokens": output, "cache_read_input_tokens": 10, "cache_creation_input_tokens": 5 } } }).to_string()
}

#[test]
fn parses_timestamps_to_epoch_milliseconds() {
    assert_eq!(parse_timestamp_ms("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(parse_timestamp_ms("2026-11-16T11:05:15.675Z"), Some(1_794_827_115_675));
    assert_eq!(parse_timestamp_ms("2024-02-29T23:59:59.9Z"), Some(1_709_251_199_900));
    assert_eq!(parse_timestamp_ms("2026-11-16T11:05:15+00:00"), Some(1_794_827_115_000));
    assert_eq!(parse_timestamp_ms("not a date"), None);
    assert_eq!(parse_timestamp_ms("2026-13-01T00:00:00Z"), None);
}

#[test]
fn counts_each_message_once_and_groups_by_model_and_hour() {
    let transcript = [
        assistant("m1", "2026-11-16T11:05:15.000Z", "claude-sonnet", 100, 20),
        assistant("m1", "2026-11-16T11:05:16.000Z", "claude-sonnet", 100, 25),
        assistant("m2", "2026-11-16T11:40:00.000Z", "claude-sonnet", 50, 5),
        assistant("m3", "2026-11-16T12:01:00.000Z", "claude-haiku", 7, 3),
        json!({ "type": "user", "timestamp": "2026-11-16T11:00:00Z", "message": { "content": "the word \"assistant\" and \"usage\" in a prompt" } }).to_string(),
        "{ broken json \"assistant\" \"usage\"".to_owned(),
        assistant("m4", "2026-11-16T12:02:00.000Z", "<synthetic>", 999, 999),
    ]
    .join("\n");
    let mut rows = HashMap::new();
    read_transcript(Cursor::new(transcript), "proj", "s1", "main", 0, &mut rows);
    let mut list: Vec<UsageRow> = rows.into_values().collect();
    list.sort_by_key(|row| row.hour_start_ms);
    assert_eq!(list.len(), 2);
    assert_eq!((list[0].model.as_str(), list[0].input, list[0].output, list[0].cache_read, list[0].cache_write, list[0].messages), ("claude-sonnet", 150, 30, 20, 10, 2));
    assert_eq!((list[1].model.as_str(), list[1].input, list[1].messages), ("claude-haiku", 7, 1));
    assert_eq!(list[1].hour_start_ms - list[0].hour_start_ms, HOUR_MS);
}

#[test]
fn ignores_messages_older_than_the_requested_start() {
    let transcript = [assistant("old", "2026-11-15T10:00:00Z", "m", 1, 1), assistant("new", "2026-11-16T10:00:00Z", "m", 2, 2)].join("\n");
    let mut rows = HashMap::new();
    read_transcript(Cursor::new(transcript), "p", "s", "main", parse_timestamp_ms("2026-11-16T00:00:00Z").unwrap(), &mut rows);
    assert_eq!(rows.values().map(|row| row.input).sum::<u64>(), 2);
}

#[test]
fn scans_main_and_subagent_transcripts_of_every_project() {
    let base = std::env::temp_dir().join(format!("cucicode-usage-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let project = base.join("C--work-app");
    let subagents = project.join("sess1").join("subagents");
    fs::create_dir_all(&subagents).unwrap();
    fs::write(project.join("sess1.jsonl"), assistant("a", "2026-11-16T10:00:00Z", "claude-sonnet", 10, 1)).unwrap();
    fs::write(subagents.join("agent-x1.jsonl"), assistant("b", "2026-11-16T10:10:00Z", "claude-haiku", 4, 2)).unwrap();
    fs::write(subagents.join("agent-x1.meta.json"), r#"{"agentType":"cucicode:explorer"}"#).unwrap();
    fs::write(subagents.join("agent-x2.jsonl"), assistant("c", "2026-11-16T10:20:00Z", "claude-haiku", 1, 1)).unwrap();
    let rows = scan(&base, 0);
    fs::remove_dir_all(&base).unwrap();
    let agents: Vec<(&str, u64)> = rows.iter().map(|row| (row.agent.as_str(), row.input)).collect();
    assert!(agents.contains(&("main", 10)));
    assert!(agents.contains(&("cucicode:explorer", 4)));
    assert!(agents.contains(&("subagent", 1)));
    assert!(rows.iter().all(|row| row.project == "C--work-app" && row.session_id == "sess1"));
}

#[test]
fn reads_a_live_answer_and_only_trusts_an_unexpired_token() {
    let body = json!({ "five_hour": { "utilization": 12.5, "resets_at": "2026-11-17T20:00:00+00:00" }, "seven_day": null });
    let limits = parse_live_limits(&body, 42).unwrap();
    assert_eq!((limits.fetched_at_ms, limits.five_hour.map(|w| w.utilization), limits.seven_day), (42, Some(12.5), None));
    assert_eq!(parse_live_limits(&json!({ "error": "x" }), 1), None);
    let credentials = json!({ "claudeAiOauth": { "accessToken": "tok", "expiresAt": 2000u64 } });
    assert_eq!(access_token(&credentials, 1000).as_deref(), Some("tok"));
    assert_eq!(access_token(&credentials, 3000), None);
    assert_eq!(access_token(&json!({}), 0), None);
}

#[test]
fn reads_the_limits_claude_code_cached() {
    let state = json!({ "cachedUsageUtilization": { "fetchedAtMs": 1_794_854_289_832u64, "utilization": { "five_hour": { "utilization": 76, "resets_at": "2026-11-16T23:09:59+00:00" }, "seven_day": { "utilization": 44.5, "resets_at": null }, "seven_day_opus": null } } });
    let limits = parse_limits(&state).unwrap();
    assert_eq!(limits.fetched_at_ms, 1_794_854_289_832);
    assert_eq!(limits.five_hour, Some(WindowUsage { utilization: 76.0, resets_at: Some("2026-11-16T23:09:59+00:00".into()) }));
    assert_eq!(limits.seven_day, Some(WindowUsage { utilization: 44.5, resets_at: None }));
    assert_eq!(parse_limits(&json!({})), None);
}

#[test]
fn recently_shared_limits_are_used_without_asking_anthropic() {
    let folder = std::env::temp_dir().join(format!("cucicode-shared-limits-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let shared_file = folder.join("limits.json");
    let limits = ReportedLimits { fetched_at_ms: 1, five_hour: Some(WindowUsage { utilization: 42.0, resets_at: None }), seven_day: None };
    std::fs::write(&shared_file, json!({ "attemptedAtMs": now_ms(), "limits": limits }).to_string()).unwrap();
    let source = LiveSource { credentials_file: folder.join("missing.json"), endpoint: "http://127.0.0.1:9/unreachable".into(), beta_header: String::new(), shared_file };
    assert_eq!(reported_limits(&folder.join("missing-state.json"), &source).unwrap(), Some(limits));
    std::fs::remove_dir_all(&folder).unwrap();
}
