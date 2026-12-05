use std::collections::HashMap;

use cucicode_native::inbox::{self, WaitingChat};
use cucicode_native::pipelines::hub::ProjectRef;
use cucicode_native::pipelines::logic::*;
use cucicode_native::pipelines::model::{parse_event, tool_summary, PipelineMessage, PipelineState, ProposalOutcome};
use cucicode_native::tasks::run_summary;
use cucicode_orchestration::manifest::{Command, CommandKind, Tasks};
use cucicode_orchestration::protocol::{PipelineInput, PipelineSummary, ReviewDraft, RunView, StageView};
use serde_json::{json, Map, Value};

fn run(overrides: Value) -> RunView {
    let mut base = json!({
        "id": "r1", "pipeline": "ship", "title": "Ship a ticket", "projectPath": "/p", "chatId": "proj::run:1", "scope": ["/w/shop"], "repos": ["/w/shop"], "chatTitle": "",
        "endedAt": null, "inputs": {}, "status": "running", "stages": [], "waiting": null, "branch": null, "target": null, "error": null, "steer": null, "createdAt": 1000, "updatedAt": 2000
    });
    if let (Some(object), Some(extra)) = (base.as_object_mut(), overrides.as_object()) {
        object.extend(extra.clone());
    }
    serde_json::from_value(base).unwrap()
}

fn stage(overrides: Value) -> StageView {
    let mut base = json!({ "id": "plan", "status": "pending", "note": null, "report": "", "items": [], "quiet": false, "ms": 0, "turns": 0, "cost": 0.0, "activity": null, "steps": 0 });
    if let (Some(object), Some(extra)) = (base.as_object_mut(), overrides.as_object()) {
        object.extend(extra.clone());
    }
    serde_json::from_value(base).unwrap()
}

fn command(kind: CommandKind, args: Vec<(&str, cucicode_orchestration::manifest::ArgKind, bool)>, confirm: Option<&str>, prompt: Option<&str>) -> Command {
    Command {
        id: "c".into(),
        label: "Command".into(),
        kind,
        target: "target".into(),
        prompt: prompt.map(str::to_owned),
        args: args
            .into_iter()
            .map(|(name, kind, required)| cucicode_orchestration::manifest::CommandArg { name: name.into(), label: name.to_uppercase(), kind, placeholder: String::new(), required })
            .collect(),
        confirm: confirm.map(str::to_owned),
    }
}

fn values(pairs: Value) -> ArgValues {
    pairs.as_object().cloned().unwrap_or_default()
}

fn data(value: Value) -> Option<Map<String, Value>> {
    value.as_object().cloned()
}

fn task(id: &str, kind: &str, mine: bool, priority: u64) -> TrackerTask {
    TrackerTask {
        id: id.into(),
        title: format!("Title of {id}"),
        kind: kind.into(),
        state: "Todo".into(),
        assignee: if mine { "me".into() } else { "you".into() },
        mine,
        priority,
        labels: vec![],
        url: String::new(),
        fill: Default::default(),
    }
}

fn tasks_source() -> Tasks {
    cucicode_orchestration::manifest::Tasks {
        list: cucicode_orchestration::manifest::ScriptRef { script: "scripts/tasks.py".into(), args: Default::default() },
        input: "ticket".into(),
        pipelines: vec![
            cucicode_orchestration::manifest::TaskPipeline { kind: Some("bug".into()), pipeline: "bugfix".into() },
            cucicode_orchestration::manifest::TaskPipeline { kind: None, pipeline: "ship-ticket".into() },
        ],
    }
}

#[test]
fn a_prompt_fills_the_args_it_names_and_leaves_other_braces() {
    let args = values(json!({ "ticket": "NEX-1", "count": 3 }));
    assert_eq!(fill_prompt("Fix {{args.ticket}} x{{ args.count }} {{other}} {{args.}} {{unclosed", &args), "Fix NEX-1 x3 {{other}} {{args.}} {{unclosed");
}

#[test]
fn a_skill_sends_its_slash_command_with_the_filled_values_and_an_agent_its_prompt() {
    use cucicode_orchestration::manifest::ArgKind;
    let skill = command(CommandKind::Skill, vec![("ticket", ArgKind::Line, true), ("verbose", ArgKind::Toggle, false), ("note", ArgKind::Line, false)], None, None);
    let args = values(json!({ "ticket": "NEX-1", "verbose": false, "note": "  " }));
    assert_eq!(session_text("kit", &skill, &args), "/kit:target NEX-1");
    let agent = command(CommandKind::Agent, vec![("ticket", ArgKind::Line, true)], None, Some("Review {{args.ticket}}"));
    assert_eq!(session_text("kit", &agent, &args), "Use the kit:target agent for this:\n\nReview NEX-1");
}

#[test]
fn a_command_needs_its_form_for_arguments_a_confirm_a_pipeline_or_a_script_with_several_repos() {
    use cucicode_orchestration::manifest::ArgKind;
    assert!(!needs_form(&command(CommandKind::Skill, vec![], None, None), 3));
    assert!(needs_form(&command(CommandKind::Skill, vec![("a", ArgKind::Line, false)], None, None), 1));
    assert!(needs_form(&command(CommandKind::Agent, vec![], Some("Sure?"), None), 1));
    assert!(needs_form(&command(CommandKind::Pipeline, vec![], None, None), 1));
    assert!(!needs_form(&command(CommandKind::Script, vec![], None, None), 1));
    assert!(needs_form(&command(CommandKind::Script, vec![], None, None), 2));
}

#[test]
fn form_fields_start_from_what_was_given_else_their_defaults_and_report_the_first_missing_required() {
    let pipeline = PipelineSummary {
        name: "ship".into(),
        title: "Ship".into(),
        description: String::new(),
        stages: vec![],
        inputs: vec![
            PipelineInput {
                name: "ticket".into(),
                label: "Ticket".into(),
                kind: cucicode_orchestration::protocol::InputType::Pick,
                placeholder: String::new(),
                required: true,
                default: Value::Null,
                pick: None,
            },
            PipelineInput {
                name: "auto".into(),
                label: "Auto".into(),
                kind: cucicode_orchestration::protocol::InputType::Toggle,
                placeholder: String::new(),
                required: true,
                default: Value::Null,
                pick: None,
            },
            PipelineInput {
                name: "note".into(),
                label: "Note".into(),
                kind: cucicode_orchestration::protocol::InputType::Text,
                placeholder: String::new(),
                required: false,
                default: json!("hello"),
                pick: None,
            },
        ],
    };
    let fields = pipeline_fields(&pipeline);
    assert_eq!(fields.iter().map(|field| field.kind).collect::<Vec<_>>(), vec![FieldKind::Pick, FieldKind::Toggle, FieldKind::Text]);
    let start = initial_values(&fields, &values(json!({ "ticket": "NEX-1" })));
    assert_eq!(Value::Object(start.clone()), json!({ "ticket": "NEX-1", "auto": false, "note": "hello" }));
    assert_eq!(missing_required(&fields, &start), None);
    let empty = initial_values(&fields, &ArgValues::new());
    assert_eq!(missing_required(&fields, &empty), Some("Ticket".to_owned()));
}

#[test]
fn picker_answers_become_groups_that_skip_options_without_a_value_and_filter_by_search() {
    let answer = data(json!({ "groups": [
        { "id": "mine", "label": "Mine", "items": [{ "value": "PR-1", "label": "Fix login", "detail": "api", "fill": { "target": "main", "n": 4 } }, { "label": "no value" }] },
        { "items": [{ "value": "PR-2" }] }
    ] }));
    let groups = parse_pick_groups(answer.as_ref());
    assert_eq!(groups.len(), 2);
    assert_eq!((groups[0].id.as_str(), groups[0].items.len()), ("mine", 1));
    assert_eq!(groups[0].items[0].fill.get("n").map(String::as_str), Some("4"));
    assert_eq!((groups[1].id.as_str(), groups[1].label.as_str(), groups[1].items[0].label.as_str()), ("1", "Group 2", "PR-2"));
    let filtered = filter_pick(&groups, " LOGIN ");
    assert_eq!((filtered[0].items.len(), filtered[1].items.len()), (1, 0));
    assert_eq!(filter_pick(&groups, "  "), groups);
    assert!(parse_pick_groups(None).is_empty());
}

#[test]
fn tasks_are_read_sorted_urgent_first_by_number_and_filtered_by_owner_and_search() {
    let answer = data(json!({ "tasks": [
        { "id": "NEX-10", "title": "Ten", "kind": "bug", "mine": true, "priority": 0, "labels": ["api", 3], "fill": { "requirement": "Do ten" } },
        { "id": "NEX-9", "kind": "feature", "mine": false, "priority": 0 },
        { "id": "NEX-20", "mine": true, "priority": 1 },
        { "title": "No id" }
    ] }));
    let tasks = parse_tasks(answer.as_ref());
    assert_eq!(tasks.len(), 3);
    assert_eq!(tasks[1].title, "NEX-9");
    assert_eq!(tasks[0].labels, vec!["api".to_owned(), "3".to_owned()]);
    assert_eq!(sort_tasks(&tasks).iter().map(|task| task.id.as_str()).collect::<Vec<_>>(), vec!["NEX-20", "NEX-9", "NEX-10"]);
    assert_eq!(filter_tasks(&tasks, true, "").len(), 2);
    assert_eq!(filter_tasks(&tasks, false, "ten").len(), 1);
    assert_eq!(filter_tasks(&tasks, false, "API").len(), 1);
    assert!(tasks[0].is_bug());
}

#[test]
fn a_bug_runs_bugfix_by_default_everything_else_ship_ticket_and_both_can_be_switched_to() {
    let source = tasks_source();
    let bug = pipelines_for_task(&source, &task("NEX-1", "bug", true, 0)).unwrap();
    let feature = pipelines_for_task(&source, &task("NEX-2", "feature", true, 0)).unwrap();
    assert_eq!((bug.pipeline.as_str(), feature.pipeline.as_str()), ("bugfix", "ship-ticket"));
    assert_eq!(bug.alternatives, vec!["bugfix".to_owned(), "ship-ticket".to_owned()]);
    let mut filled = task("NEX-1", "bug", true, 0);
    filled.fill.insert("requirement".into(), "Fix it".into());
    assert_eq!(Value::Object(task_inputs(&source, &filled)), json!({ "requirement": "Fix it", "ticket": "NEX-1" }));
    let mine = run(json!({ "inputs": { "ticket": "NEX-1" }, "createdAt": 5 }));
    let newer = run(json!({ "id": "r2", "inputs": { "ticket": "NEX-1" }, "createdAt": 9 }));
    let other = run(json!({ "id": "r3", "inputs": { "ticket": "NEX-2" }, "createdAt": 20 }));
    let runs = [mine, newer, other];
    assert_eq!(latest_run_of_task(runs.iter(), &source, &filled).map(|run| run.id.as_str()), Some("r2"));
}

#[test]
fn pull_requests_are_keyed_by_a_normalised_repo_path() {
    let answer = data(json!({ "repos": [
        { "repo": "C:\\Work\\Shop\\", "pr": { "id": 12, "title": "Fix", "url": "http://x", "destination": "main", "approvals": 2, "others": 1 } },
        { "repo": "/w/api", "pr": null },
        { "pr": { "id": 1 } }
    ] }));
    let prs = parse_branch_prs(answer.as_ref());
    assert_eq!(prs.len(), 2);
    let found = prs.get(&path_key("c:/work/shop")).cloned().flatten().unwrap();
    assert_eq!((found.id.as_str(), found.approvals, found.others), ("12", 2, 1));
    assert_eq!(prs.get("/w/api"), Some(&None));
}

#[test]
fn run_chats_belong_to_their_project_and_the_longest_project_id_wins() {
    let id = run_chat_id("proj", "abc");
    assert_eq!(id, "proj::run:abc");
    assert!(is_run_chat(&id));
    assert!(!is_run_chat("proj#1"));
    let projects = ["pro", "proj", "proj-b"];
    assert_eq!(project_of_chat(projects, &id), Some("proj"));
    assert_eq!(project_of_chat(projects, "proj-b#3"), Some("proj-b"));
    assert_eq!(project_of_chat(projects, "proj"), Some("proj"));
    assert_eq!(project_of_chat(projects, "projx#1"), None);
}

#[test]
fn history_puts_running_and_waiting_runs_first_then_newest() {
    let runs = [
        run(json!({ "id": "old", "status": "done", "createdAt": 1 })),
        run(json!({ "id": "new", "status": "failed", "createdAt": 9 })),
        run(json!({ "id": "live", "status": "waiting", "createdAt": 2 })),
    ];
    assert_eq!(history_order(runs.iter()).iter().map(|run| run.id.as_str()).collect::<Vec<_>>(), vec!["live", "new", "old"]);
}

#[test]
fn durations_read_as_seconds_minutes_or_hours() {
    let at = |ended: Option<i64>, status: &str, now: i64| run_duration(&run(json!({ "createdAt": 0, "endedAt": ended, "status": status, "updatedAt": 90_000 })), now);
    assert_eq!(at(Some(45_000), "done", 0), "45s");
    assert_eq!(at(None, "running", 12 * 60_000), "12m");
    assert_eq!(at(Some(65 * 60_000), "done", 0), "1h 05m");
    assert_eq!(at(None, "stopped", 0), "2m");
}

#[test]
fn stage_and_run_lines_show_time_turns_and_cost_when_there_are_any() {
    let first = stage(json!({ "ms": 125_000, "turns": 14, "cost": 0.4 }));
    let second = stage(json!({ "id": "build", "ms": 20_000, "turns": 1, "cost": 0.1 }));
    assert_eq!(stage_meta(&first), "2m · 14 turns · $0.40");
    assert_eq!(stage_meta(&second), "20s · 1 turn · $0.10");
    assert_eq!(stage_meta(&stage(json!({}))), "");
    let total = run(json!({ "stages": [first, second] }));
    assert_eq!(run_meta(&total), "2m · 15 turns · $0.50");
}

#[test]
fn quiet_stages_show_only_while_they_run_wait_or_fail_and_activity_reads_as_lines_and_steps() {
    let stages = vec![stage(json!({ "id": "a", "quiet": true, "status": "done" })), stage(json!({ "id": "b", "quiet": true, "status": "running" })), stage(json!({ "id": "c", "status": "done" }))];
    assert_eq!(shown_stages(&stages).iter().map(|stage| stage.id.as_str()).collect::<Vec<_>>(), vec!["b", "c"]);
    let busy = stage(json!({ "status": "running", "activity": "Read a.rs\n\nBash: cargo test", "steps": 12 }));
    assert_eq!(stage_activity(&busy), vec!["Read a.rs".to_owned(), "Bash: cargo test".to_owned()]);
    assert_eq!(activity_summary(&busy), "Read a.rs · Bash: cargo test · 12 steps");
    assert_eq!((step_count(0).as_str(), step_count(1).as_str()), ("", "1 step"));
    let running = run(json!({ "stages": stages }));
    assert_eq!(current_stage(&running).map(|stage| stage.id.as_str()), Some("b"));
}

#[test]
fn an_exported_report_is_named_after_the_ticket_or_pipeline_and_headed_with_the_run() {
    let with_ticket = run(json!({ "inputs": { "ticket": " NEX 142/x " }, "chatTitle": "NEX-142 · Ship a ticket" }));
    assert_eq!(report_file_name(&with_ticket, "plan"), "NEX-142-x-plan.md");
    assert_eq!(report_file_name(&run(json!({})), "plan"), "ship-plan.md");
    assert_eq!(report_file_name(&run(json!({ "pipeline": "..." })), "..."), "report.md");
    assert_eq!(report_markdown(&with_ticket, "plan", "  The plan.\n"), "# NEX-142 · Ship a ticket: plan\n\nThe plan.\n");
    assert_eq!(run_label(&run(json!({ "chatTitle": "" }))), "Ship a ticket");
}

#[test]
fn comments_read_as_their_place_and_only_ticked_ones_with_text_are_sent() {
    let draft = |id: &str, line: i64, pr: Option<&str>| -> ReviewDraft {
        serde_json::from_value(json!({ "id": id, "repoName": "shop", "pr": pr, "file": "A.java", "line": line, "text": "t", "blocking": false, "reviewer": "r", "excerpt": null })).unwrap()
    };
    assert_eq!(comment_place(&draft("a", 42, Some("12"))), "shop PR #12 · A.java:42");
    assert_eq!(comment_place(&draft("b", 0, None)), "shop · A.java");
    let comments = vec![draft("a", 1, None), draft("b", 2, None), draft("c", 3, None)];
    let drafts = HashMap::from([
        ("a".to_owned(), CardDraft { ticked: true, text: " fix ".into(), blocking: true }),
        ("b".to_owned(), CardDraft { ticked: false, text: "skip".into(), blocking: false }),
        ("c".to_owned(), CardDraft { ticked: true, text: "  ".into(), blocking: false }),
    ]);
    let sent = sent_comments(&comments, &drafts);
    assert_eq!(sent.len(), 1);
    assert_eq!((sent[0].id.as_str(), sent[0].text.as_str(), sent[0].blocking), ("a", "fix", true));
}

#[test]
fn orchestrator_events_become_runs_proposals_and_notices() {
    let view = serde_json::to_value(run(json!({ "status": "waiting" }))).unwrap();
    let event = json!({ "kind": "pipeline_run", "id": "run:r1", "ts": 2.0, "category": "system", "parentToolUseId": null, "run": view });
    assert!(matches!(parse_event("proj::run:1", &event), Some(PipelineMessage::Run(run)) if run.id == "r1"));
    let proposal = json!({ "kind": "pipeline_proposal", "id": "p", "ts": 1.0, "category": "system", "parentToolUseId": null, "outcome": "started", "proposal": { "proposalId": "p1", "pipeline": "ship", "inputs": { "title": "x" }, "repo": null } });
    assert!(matches!(parse_event("proj#1", &proposal), Some(PipelineMessage::Proposal { outcome: ProposalOutcome::Started, ref chat_id, .. }) if chat_id == "proj#1"));
    let notice = json!({ "kind": "notice", "id": "n", "ts": 1.0, "category": "system", "parentToolUseId": null, "level": "info", "text": "Done" });
    assert!(matches!(parse_event("proj::run:1", &notice), Some(PipelineMessage::Notice { .. })));
    assert!(parse_event("proj", &json!({ "kind": "nonsense" })).is_none());
    assert!(parse_event("proj", &json!({ "no": "kind" })).is_none());
}

#[test]
fn a_tool_call_reads_as_one_line() {
    assert_eq!(tool_summary("Bash", &json!({ "command": "cargo test" })), "Bash: cargo test");
    assert_eq!(tool_summary("Other", &json!({ "x": 1 })), "Other: {\"x\":1}");
}

#[test]
fn the_state_tells_new_and_ended_runs_and_counts_what_is_active() {
    let mut state = PipelineState::default();
    let first = state.put_run("proj", run(json!({})));
    assert!(first.is_new && !first.ended);
    assert_eq!(state.active_count("proj"), 1);
    let waiting = state.put_run("proj", run(json!({ "status": "waiting", "waiting": { "kind": "gate", "stageId": "plan", "report": "R" } })));
    assert!(!waiting.is_new && !waiting.ended);
    assert_eq!(state.waiting_runs("proj").len(), 1);
    let done = state.put_run("proj", run(json!({ "status": "done" })));
    assert!(done.ended);
    assert_eq!(state.active_count("proj"), 0);
    state.remove_run("proj", "r1");
    assert!(state.project("proj").unwrap().runs.is_empty());
}

#[test]
fn the_inbox_collects_waiting_runs_proposals_and_chats_across_projects() {
    let mut state = PipelineState::default();
    state.put_run("a", run(json!({ "id": "w", "status": "waiting", "chatTitle": "NEX-1 · Ship", "chatId": "a::run:1", "waiting": { "kind": "gate", "stageId": "plan", "report": "" } })));
    state.put_run("b", run(json!({ "id": "x", "status": "running", "chatId": "b::run:2" })));
    let proposal: cucicode_orchestration::protocol::PipelineProposal = serde_json::from_value(json!({ "proposalId": "p1", "pipeline": "ship", "inputs": {}, "repo": null })).unwrap();
    state.put_proposal("b#1", proposal.clone(), ProposalOutcome::Pending);
    state.put_proposal("b#1", cucicode_orchestration::protocol::PipelineProposal { proposal_id: "p2".into(), ..proposal }, ProposalOutcome::Declined);
    let projects = vec![ProjectRef { id: "a".into(), name: "Alpha".into(), path: "/a".into() }, ProjectRef { id: "b".into(), name: "Beta".into(), path: "/b".into() }];
    let waiting = vec![WaitingChat { project_id: "b".into(), chat_id: "b#2".into() }];
    let items = inbox::collect(&state, &projects, &waiting);
    let texts: Vec<(&str, &str)> = items.iter().map(|item| (item.project_name.as_str(), item.text.as_str())).collect();
    assert_eq!(texts, vec![("Beta", "The chat is asking for permission"), ("Alpha", "NEX-1 · Ship: waiting for you at plan"), ("Beta", "Claude proposes a pipeline")]);
    assert_eq!(items[1].chat_id, "a::run:1");
    assert_eq!(inbox::label(0), "Inbox");
    assert_eq!(inbox::label(3), "Inbox · 3 waiting for you");
}

#[test]
fn a_task_shows_its_run_as_state_and_stage_or_branch() {
    let running = run(json!({ "stages": [stage(json!({ "id": "plan", "status": "running" }))] }));
    assert_eq!(run_summary(&running), "running · plan");
    assert_eq!(run_summary(&run(json!({ "status": "done", "branch": "feature/x" }))), "done · feature/x");
    assert_eq!(run_summary(&run(json!({ "status": "failed" }))), "failed");
}

#[test]
fn an_answer_to_a_request_never_replaces_a_newer_view_from_the_event_stream() {
    let mut state = PipelineState::default();
    state.put_run("proj", run(json!({ "status": "waiting", "updatedAt": 5000 })));
    let stale = state.put_run_reply("proj", run(json!({ "status": "running", "updatedAt": 4000 })));
    assert!(!stale.is_new && !stale.ended);
    assert_eq!(state.project("proj").unwrap().runs["r1"].status.as_str(), "waiting");
    state.put_run_reply("proj", run(json!({ "status": "done", "updatedAt": 6000 })));
    assert_eq!(state.project("proj").unwrap().runs["r1"].status.as_str(), "done");
    let first = state.put_run_reply("proj", run(json!({ "id": "r2", "updatedAt": 1 })));
    assert!(first.is_new);
}
