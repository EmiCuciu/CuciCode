use cucicode_core::usage::{UsageRow, WindowUsage};
use cucicode_native::usage_report::{burn_rate, format_tokens, is_stale, outlook, percent_used, project_name, since, sum_by, Outlook, UsageRange, FIVE_HOURS_MS, HOUR_MS};

fn row(project: &str, model: &str, hour: u64, input: u64, output: u64) -> UsageRow {
    UsageRow {
        project: project.into(),
        session_id: "s".into(),
        agent: "main".into(),
        model: model.into(),
        hour_start_ms: hour * HOUR_MS,
        input,
        output,
        cache_read: 1000,
        cache_write: 10,
        messages: 2,
    }
}

fn window(utilization: f64, resets_at: &str) -> WindowUsage {
    WindowUsage { utilization, resets_at: Some(resets_at.into()) }
}

#[test]
fn totals_group_by_a_key_and_sort_by_fresh_tokens() {
    let rows = vec![row("a", "haiku", 1, 10, 5), row("a", "opus", 1, 100, 50), row("b", "opus", 2, 1, 1)];
    let totals = sum_by(&rows, |row| row.model.clone());
    assert_eq!(totals.iter().map(|total| total.key.as_str()).collect::<Vec<_>>(), ["opus", "haiku"]);
    assert_eq!(totals[0].fresh, 100 + 50 + 10 + 1 + 1 + 10);
    assert_eq!(totals[0].cache_read, 2000);
    assert_eq!(totals[0].messages, 4);
}

#[test]
fn only_rows_that_reach_into_the_range_count() {
    let rows = vec![row("a", "m", 1, 1, 1), row("a", "m", 100, 1, 1)];
    assert_eq!(since(&rows, 50 * HOUR_MS).len(), 1);
    assert_eq!(since(&rows, 0).len(), 2);
}

#[test]
fn story_worktree_folders_count_for_their_project() {
    let projects = vec![("C--WORK-App".to_owned(), "App".to_owned())];
    assert_eq!(project_name("C--WORK-App", &projects), "App");
    assert_eq!(project_name("c--work-app", &projects), "App");
    assert_eq!(project_name("C--WORK-App--claude-worktrees-S-001", &projects), "App");
    assert_eq!(project_name("C--WORK-Other", &projects), "C--WORK-Other");
}

#[test]
fn a_window_projects_forward_at_its_average_pace() {
    let reset = "2026-01-01T05:00:00.000Z";
    let reset_ms = cucicode_core::usage::parse_timestamp_ms(reset).unwrap() as f64;
    let opened = reset_ms - FIVE_HOURS_MS as f64;
    let fetched = opened + 2.0 * HOUR_MS as f64;
    match outlook(Some(&window(50.0, reset)), fetched, FIVE_HOURS_MS) {
        Outlook::RunsOut { rate_per_hour, runs_out_at_ms, .. } => {
            assert!((rate_per_hour - 25.0).abs() < 1e-9);
            assert!((runs_out_at_ms - (fetched + 2.0 * HOUR_MS as f64)).abs() < 1.0);
        }
        other => panic!("expected the window to run out, got {other:?}"),
    }
    assert!(matches!(outlook(Some(&window(10.0, reset)), fetched, FIVE_HOURS_MS), Outlook::Fine { .. }));
    assert!(matches!(outlook(Some(&window(100.0, reset)), fetched, FIVE_HOURS_MS), Outlook::Exhausted { .. }));
    assert!(matches!(outlook(Some(&window(0.0, reset)), fetched, FIVE_HOURS_MS), Outlook::Unknown(_)));
    assert!(matches!(outlook(None, fetched, FIVE_HOURS_MS), Outlook::Unknown(_)));
    assert!(matches!(outlook(Some(&WindowUsage { utilization: 5.0, resets_at: None }), fetched, FIVE_HOURS_MS), Outlook::Unknown(_)));
}

#[test]
fn a_window_past_its_reset_is_stale_and_percentages_are_whole() {
    let reset = "2026-01-01T05:00:00.000Z";
    let reset_ms = cucicode_core::usage::parse_timestamp_ms(reset).unwrap() as f64;
    assert!(is_stale(&window(80.0, reset), reset_ms + 1.0));
    assert!(!is_stale(&window(80.0, reset), reset_ms - 1.0));
    assert_eq!(percent_used(&window(42.6, reset)), 43);
    assert_eq!(percent_used(&window(250.0, reset)), 100);
}

#[test]
fn burn_rate_averages_fresh_tokens_over_the_hours() {
    let rows = vec![row("a", "m", 10, 100, 100), row("a", "m", 1, 5000, 5000)];
    assert!((burn_rate(&rows, 11 * HOUR_MS, 5) - 42.0).abs() < 1e-9);
}

#[test]
fn token_counts_are_short() {
    assert_eq!(format_tokens(999.0), "999");
    assert_eq!(format_tokens(1500.0), "1.5k");
    assert_eq!(format_tokens(25_000.0), "25k");
    assert_eq!(format_tokens(3_400_000.0), "3.4M");
    assert_eq!(format_tokens(45_000_000.0), "45M");
    assert!(UsageRange::Day.millis() < UsageRange::Week.millis());
    assert!(UsageRange::Week.millis() < UsageRange::Month.millis());
}
