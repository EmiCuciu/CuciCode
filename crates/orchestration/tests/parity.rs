#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use cucicode_orchestration::protocol::{CommentEdit, FailedAction, RunAnswer, RunStatus, RunView, RunWaiting, StageStatus};
use support::*;

fn defs() -> Vec<cucicode_orchestration::definition::PipelineDef> {
    vec![def(ship_source()), def(review_source_with_edit()), def(fix_source())]
}

fn review_source_with_edit() -> Value {
    let mut source = review_source();
    source["stages"][2]["confirm"]["edit"] = json!("review.comments");
    source
}

fn harness(repos: Vec<cucicode_orchestration::repos::RepoInfo>, script: ScriptFn, agent: AgentFn) -> Harness {
    Harness::new(Fake::new(repos, script, agent), defs())
}

fn ship(h: &Harness, inputs: Value) -> cucicode_orchestration::state::RunState {
    let mut all = json!({ "ticket": "NEX-610", "requirement": "Revoke tokens" });
    for (key, value) in inputs.as_object().cloned().unwrap_or_default() {
        all[key] = value;
    }
    h.engine.start(start("ship-ticket", &["/w/api"], "normal", all)).unwrap()
}

fn pass() -> ScriptFn {
    script_fn(|_| script_ok("PASS"))
}

fn stage(view: &RunView, id: &str) -> cucicode_orchestration::protocol::StageView {
    view.stages.iter().find(|stage| stage.id == id).cloned().unwrap()
}

fn target(dir: &str) -> Value {
    json!({ "repo": "/w/web", "dir": dir, "base": "origin/development", "label": "web #12", "pr": "12", "context": "" })
}

fn checkout_script(extra: impl Fn(&str) -> Option<String> + Send + Sync + 'static, dir: &str) -> ScriptFn {
    let checkout = json!({ "targets": [target(dir)] }).to_string();
    script_fn(move |request| match request.script.as_str() {
        "scripts/pr-checkout.py" => script_ok(&checkout),
        other => script_ok(&extra(other).unwrap_or_else(|| "ok".to_owned())),
    })
}

fn edit_waiting(view: &RunView) -> (String, Vec<cucicode_orchestration::protocol::ReviewDraft>, Option<String>, Option<String>) {
    match &view.waiting {
        Some(RunWaiting::Edit { stage_id, comments, report, purpose, .. }) => (stage_id.clone(), comments.clone(), report.clone(), purpose.clone()),
        other => panic!("expected an edit card, got {other:?}"),
    }
}

#[tokio::test]
async fn shows_each_pr_finding_with_the_diff_around_its_line_before_anything_is_posted() {
    let agent = agent_fn(|request| {
        agent_ok(
            "",
            Some(
                json!({ "blocking": request.agent.as_deref() == Some("kit:code-reviewer"), "findings": format!("{} findings", request.agent.clone().unwrap_or_default()), "comments": [{ "file": "src/a.ts", "line": 3, "text": "Null check missing", "blocking": true }] }),
            ),
        )
    });
    let h = harness(vec![web()], checkout_script(|script| (script == "scripts/ui-changed.js").then(|| "true".to_owned()), "/tmp/orch-review/web-12"), agent);
    let run = h.engine.start(start("review-pr", &["/w/web"], "full-auto", json!({ "pr": "web#12" }))).unwrap();
    h.settle().await;
    let (stage_id, comments, report, _) = edit_waiting(&h.last());
    assert_eq!(stage_id, "comment");
    assert!(report.unwrap().contains("kit:code-reviewer findings"));
    assert_eq!(
        comments.iter().map(|comment| (comment.id.as_str(), comment.repo_name.as_str(), comment.pr.as_deref(), comment.file.as_str(), comment.line, comment.reviewer.as_str())).collect::<Vec<_>>(),
        vec![("c1", "web", Some("12"), "src/a.ts", 3, "code-reviewer"), ("c2", "web", Some("12"), "src/a.ts", 3, "ui-reviewer")]
    );
    assert!(h.x.diffs.lock().unwrap().contains(&("/tmp/orch-review/web-12".to_owned(), "origin/development".to_owned(), "src/a.ts".to_owned())));
    let first = comments[0].excerpt.clone().unwrap();
    assert!(first.in_diff);
    assert_eq!(first.focus, 2);

    h.engine.answer(&run.id, RunAnswer::Edit { comments: None }).unwrap();
    h.settle().await;
    assert_eq!(h.last().status, RunStatus::Done);
    let comment = stage(&h.last(), "comment");
    assert_eq!((comment.status, comment.note.as_deref()), (StageStatus::Skipped, Some("skipped: nothing sent")));
    assert!(!h.x.ran_script("scripts/pr-comment.py"));
}

#[tokio::test]
async fn posts_only_the_findings_kept_as_edited_and_shows_what_became_of_each() {
    let posted = json!({ "results": [{ "id": "c2", "ok": true, "url": "https://example.invalid/pr/12#comment-9" }, { "id": "c3", "ok": false, "error": "line not in the diff" }] });
    let checkout = json!({ "targets": [target("/tmp/w")] }).to_string();
    let script = script_fn(move |request| match request.script.as_str() {
        "scripts/pr-checkout.py" => script_ok(&checkout),
        "scripts/pr-comment.py" => script_ok(&format!("Posted 1 comment.\nRefused 1.\n{posted}")),
        _ => script_ok("false"),
    });
    let agent = agent_fn(|_| {
        agent_ok(
            "",
            Some(json!({ "blocking": false, "findings": "nits", "comments": [
            { "file": "src/a.ts", "line": 0, "text": "Nit", "blocking": false },
            { "file": "src/a.ts", "line": 3, "text": "Name it better", "blocking": false },
            { "file": "src/a.ts", "line": 40, "text": "Old code", "blocking": false }
        ] })),
        )
    });
    let h = harness(vec![web()], script, agent);
    let run = h.engine.start(start("review-pr", &["/w/web"], "normal", json!({ "pr": "web#12" }))).unwrap();
    h.settle().await;
    let (_, comments, _, _) = edit_waiting(&h.last());
    assert_eq!(comments.iter().map(|comment| comment.excerpt.as_ref().map(|excerpt| excerpt.in_diff)).collect::<Vec<_>>(), vec![None, Some(true), Some(false)]);

    let kept = vec![CommentEdit { id: "c2".into(), text: "Call it total ".into(), blocking: true }, CommentEdit { id: "c3".into(), text: "Old code".into(), blocking: false }];
    h.engine.answer(&run.id, RunAnswer::Edit { comments: Some(kept) }).unwrap();
    h.settle().await;
    let written: Vec<Value> = serde_json::from_str(&h.x.file_named("comment-comments_file.json").unwrap()).unwrap();
    assert_eq!(
        written.iter().map(|comment| (comment["id"].clone(), comment["text"].clone(), comment["blocking"].clone(), comment.get("inline").cloned().unwrap_or(json!(true)))).collect::<Vec<_>>(),
        vec![(json!("c2"), json!("Call it total"), json!(true), json!(true)), (json!("c3"), json!("Old code"), json!(false), json!(false))]
    );
    assert_eq!(h.last().status, RunStatus::Done);
    let shown = h.last().posted.unwrap();
    assert_eq!(shown.iter().map(|entry| (entry.draft.id.as_str(), entry.draft.text.as_str())).collect::<Vec<_>>(), vec![("c2", "Call it total"), ("c3", "Old code")]);
    assert_eq!(shown[0].result.as_ref().map(|result| (result.ok, result.url.clone(), result.error.clone())), Some((true, Some("https://example.invalid/pr/12#comment-9".to_owned()), None)));
    assert_eq!(shown[1].result.as_ref().map(|result| (result.ok, result.url.clone(), result.error.clone())), Some((false, None, Some("line not in the diff".to_owned()))));
    assert!(!h.ended_texts().last().unwrap().contains("\"results\""));
}

#[tokio::test]
async fn stops_on_a_pr_whose_checkout_is_gone_instead_of_reviewing_nothing() {
    let h = harness(vec![web()], checkout_script(|_| None, "/tmp/orch-review/web-12"), agent_fn(|_| agent_ok("", Some(json!({ "blocking": false, "findings": "", "comments": [] })))));
    *h.x.exists.lock().unwrap() = false;
    h.engine.start(start("review-pr", &["/w/web"], "full-auto", json!({ "pr": "web#12" }))).unwrap();
    h.settle().await;
    let Some(RunWaiting::Failed { stage_id, text }) = h.last().waiting else { panic!("expected a failure") };
    assert_eq!(stage_id, "review");
    assert!(text.contains("web #12's checkout"), "{text}");
    assert!(h.x.agent_calls().is_empty());
}

#[tokio::test]
async fn hands_on_only_the_pr_comments_picked_for_fixing_as_edited_from_the_scripts_whole_output() {
    let comments = json!([
        { "id": "web#12/7", "repo": "/w/web", "pr": "12", "file": "src/a.ts", "line": 3, "text": "Rename this", "blocking": false, "reviewer": "Ana", "diff": "@@ -1,3 +1,4 @@\n a\n b\n+c\n d\n" },
        { "id": "web#12/8", "repo": "/w/web", "pr": "12", "file": "", "line": 0, "text": "Add a test", "blocking": false, "reviewer": "Bo" }
    ]);
    let whole = format!("web #12: 2 open comments.\n{}", json!({ "comments": comments }));
    let script = script_fn(move |request| {
        if request.script == "scripts/pr-comments.py" {
            let mut outcome = script_ok("… (cut)\nweb #12: 2 open comments.");
            outcome.stdout = Some(whole.clone());
            outcome
        } else {
            script_ok("{\"components\":[\"web\"]}")
        }
    });
    let h = harness(vec![web()], script, agent_fn(|_| agent_ok("", None)));
    let run = h.engine.start(start("fix-pr-comments", &["/w/web"], "normal", json!({ "pr": "web#12" }))).unwrap();
    h.settle().await;
    let (stage_id, shown, _, purpose) = edit_waiting(&h.last());
    assert_eq!((stage_id.as_str(), purpose.as_deref()), ("picked", Some("fix")));
    assert_eq!(shown.iter().map(|comment| (comment.reviewer.as_str(), comment.excerpt.as_ref().map(|excerpt| excerpt.in_diff))).collect::<Vec<_>>(), vec![("Ana", Some(true)), ("Bo", None)]);

    h.engine.answer(&run.id, RunAnswer::Edit { comments: Some(vec![CommentEdit { id: "web#12/7".into(), text: "Rename this to total".into(), blocking: false }]) }).unwrap();
    h.settle().await;
    let written: Vec<Value> = serde_json::from_str(&h.x.file_named("picked-comments_file.json").unwrap()).unwrap();
    assert_eq!(written.iter().map(|comment| (comment["id"].clone(), comment["text"].clone())).collect::<Vec<_>>(), vec![(json!("web#12/7"), json!("Rename this to total"))]);
    assert_eq!(h.last().status, RunStatus::Done);
    assert!(h.last().posted.is_none());
}

#[tokio::test]
async fn stops_at_the_pick_when_the_comments_never_came_instead_of_asking_a_plain_yes() {
    let h = harness(vec![web()], script_fn(|_| script_ok("web #12: 2 open comments.")), agent_fn(|_| agent_ok("", None)));
    h.engine.start(start("fix-pr-comments", &["/w/web"], "normal", json!({ "pr": "web#12" }))).unwrap();
    h.settle().await;
    let Some(RunWaiting::Failed { stage_id, text }) = h.last().waiting else { panic!("expected a failure") };
    assert_eq!(stage_id, "picked");
    assert!(text.contains("comments.comments is missing"), "{text}");
}

#[tokio::test]
async fn pauses_on_an_error_around_a_stage_instead_of_ending_the_run_and_runs_it_again_once_fixed() {
    let h = harness(vec![api()], pass(), planner_agent());
    let blocked = Arc::new(Mutex::new(true));
    let flag = Arc::clone(&blocked);
    h.x.set_ensure(Arc::new(move |_, _, _, _| {
        let blocked = *flag.lock().unwrap();
        Box::pin(async move {
            if blocked {
                Err(failing("git switch failed: Your local changes would be overwritten: src/A.java"))
            } else {
                Ok(())
            }
        })
    }));
    let run = ship(&h, json!({}));
    h.settle().await;
    h.engine.answer(&run.id, RunAnswer::Gate { approve: true }).unwrap();
    h.settle().await;
    assert_eq!(h.last().status, RunStatus::Waiting);
    let Some(RunWaiting::Failed { stage_id, text }) = h.last().waiting else { panic!("expected a failure") };
    assert_eq!(stage_id, "implement");
    assert!(text.contains("src/A.java"));
    assert!(h.ended.lock().unwrap().is_empty());
    *blocked.lock().unwrap() = false;
    h.engine.answer(&run.id, RunAnswer::Failed { action: FailedAction::Retry }).unwrap();
    h.settle().await;
    assert_eq!(h.last().status, RunStatus::Done);
}

#[tokio::test]
async fn starts_from_the_target_branch_when_one_is_chosen_and_measures_and_scripts_against_it() {
    let h = harness(vec![api()], pass(), planner_agent());
    let run = ship(&h, json!({ "ticket": "NEX-142", "requirement": "Export orders", "target": "feature/improvements" }));
    h.settle().await;
    h.engine.answer(&run.id, RunAnswer::Gate { approve: true }).unwrap();
    h.settle().await;
    assert!(h.x.ensures.lock().unwrap().contains(&("/w/api".to_owned(), "feature/NEX-142-export-orders".to_owned(), Some("feature/improvements".to_owned()), true)));
    assert!(h.x.changed_calls.lock().unwrap().contains(&("/w/api".to_owned(), Some("feature/improvements".to_owned()))));
    assert!(h.x.agents_named("kit:code-reviewer").iter().any(|request| request.prompt.contains("against feature/improvements")));
    let tests = h.x.script_calls().into_iter().find(|call| call.script == "scripts/run-tests.py").unwrap();
    assert_eq!(tests.env.get("ORCH_BASE").map(String::as_str), Some("feature/improvements"));
    let view = h.last();
    assert_eq!((view.branch.as_deref(), view.target.as_deref()), (Some("feature/NEX-142-export-orders"), Some("feature/improvements")));
}

#[tokio::test]
async fn asks_the_planner_only_for_the_run_components_and_refuses_one_no_repo_json_lists() {
    let agent =
        agent_fn(|request| if request.agent.as_deref() == Some("kit:planner") { agent_ok("Plan", Some(json!({ "title": "T", "components": ["api", "billing"] }))) } else { planner_outcome(request) });
    let h = harness(vec![api()], pass(), agent);
    ship(&h, json!({}));
    h.settle().await;
    let planner = h.x.agents_named("kit:planner").remove(0);
    assert_eq!(planner.schema.unwrap()["properties"]["components"]["items"]["enum"], json!(["api"]));
    let Some(RunWaiting::Failed { stage_id, text }) = h.last().waiting else { panic!("expected a failure") };
    assert_eq!(stage_id, "plan");
    assert!(text.contains("named billing"), "{text}");
}

#[tokio::test]
async fn takes_a_result_written_as_json_in_the_text_asks_the_session_once_more_for_a_missing_one_and_stops_without_one() {
    let again = harness(
        vec![api()],
        pass(),
        agent_fn(|request| {
            if request.agent.as_deref() == Some("kit:planner") {
                if request.resume.is_some() {
                    return agent_ok("", Some(json!({ "title": "Q", "components": ["api"] })));
                }
                let mut outcome = agent_ok("The plan.", None);
                outcome.session_id = Some("plan-1".to_owned());
                return outcome;
            }
            planner_outcome(request)
        }),
    );
    ship(&again, json!({}));
    again.settle().await;
    let resumed = again.x.agents_named("kit:planner").into_iter().find(|request| request.resume.is_some()).unwrap();
    assert_eq!(resumed.resume.as_deref(), Some("plan-1"));
    assert!(resumed.read_only);
    assert!(resumed.prompt.contains("```json"));
    assert!(matches!(&again.last().waiting, Some(RunWaiting::Gate { stage_id, .. }) if stage_id == "plan"));

    let none = harness(vec![api()], pass(), agent_fn(|request| if request.agent.as_deref() == Some("kit:planner") { agent_ok("The plan.", None) } else { planner_outcome(request) }));
    ship(&none, json!({}));
    none.settle().await;
    assert_eq!(none.last().status, RunStatus::Waiting);
    let Some(RunWaiting::Failed { stage_id, text }) = none.last().waiting else { panic!("expected a failure") };
    assert_eq!(stage_id, "plan");
    assert!(text.contains("didn't return its structured result"), "{text}");
}

#[tokio::test]
async fn stops_at_a_stage_whose_components_no_repo_json_lists_instead_of_passing_it_as_nothing_to_do() {
    let h = harness(vec![api()], pass(), planner_agent());
    let run = ship(&h, json!({}));
    h.settle().await;
    h.x.set_repos(vec![repo("/w/api", "api", &[], "development", Some("main"), &["branches"])]);
    h.engine.answer(&run.id, RunAnswer::Gate { approve: true }).unwrap();
    h.settle().await;
    let Some(RunWaiting::Failed { text, .. }) = h.last().waiting else { panic!("expected a failure") };
    assert!(text.contains("names api, which no .claude/repo.json in the run lists"), "{text}");
}

#[tokio::test]
async fn stops_when_an_implementer_changes_nothing_with_its_reason_instead_of_testing() {
    let reason = "I didn't implement it: NEX-618 isn't merged.";
    let agent = agent_fn(move |request| if request.agent.as_deref() == Some("kit:backend-dev") { agent_ok(reason, None) } else { planner_outcome(request) });
    let h = harness(vec![api()], pass(), agent);
    h.x.set_changed(|_, _| Vec::new());
    let run = ship(&h, json!({}));
    h.settle().await;
    h.engine.answer(&run.id, RunAnswer::Gate { approve: true }).unwrap();
    h.settle().await;
    let Some(RunWaiting::Failed { stage_id, text }) = h.last().waiting else { panic!("expected a failure") };
    assert_eq!(stage_id, "implement");
    assert!(text.contains("NEX-618"), "{text}");
    assert!(!h.x.ran_script("scripts/run-tests.py"));
}

#[tokio::test]
async fn sends_no_fix_round_for_a_failure_the_machine_caused() {
    let script = script_fn(|request| if request.script == "scripts/run-tests.py" { script_exit("Docker is not reachable", 3) } else { script_ok("PASS") });
    let h = harness(vec![api()], script, planner_agent());
    let run = ship(&h, json!({}));
    h.settle().await;
    h.engine.answer(&run.id, RunAnswer::Gate { approve: true }).unwrap();
    h.settle().await;
    let Some(RunWaiting::Failed { stage_id, text }) = h.last().waiting else { panic!("expected a failure") };
    assert_eq!(stage_id, "verify");
    assert!(text.contains("Docker"), "{text}");
    assert_eq!(h.x.agents_named("kit:backend-dev").len(), 1);
}

#[tokio::test]
async fn resumes_the_implementer_for_a_fix_round_with_only_what_failed_and_counts_time_turns_and_cost() {
    let tests = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&tests);
    let script =
        script_fn(move |request| if request.script == "scripts/run-tests.py" { script_exit("FAIL x", if seen.fetch_add(1, Ordering::SeqCst) == 0 { 1 } else { 0 }) } else { script_ok("PASS") });
    let agent = agent_fn(|request| {
        if request.agent.as_deref() == Some("kit:backend-dev") {
            let mut outcome = agent_ok("built", None);
            outcome.session_id = Some("sess-1".to_owned());
            outcome.turns = 10;
            outcome.cost = 0.5;
            return outcome;
        }
        planner_outcome(request)
    });
    let h = harness(vec![api()], script, agent);
    let run = ship(&h, json!({}));
    h.settle().await;
    h.engine.answer(&run.id, RunAnswer::Gate { approve: true }).unwrap();
    h.settle().await;
    let dev = h.x.agents_named("kit:backend-dev");
    assert_eq!(dev.len(), 2);
    assert_eq!(dev[0].resume, None);
    assert_eq!(dev[1].resume.as_deref(), Some("sess-1"));
    assert!(dev[1].prompt.starts_with("This failed"), "{}", dev[1].prompt);
    let view = h.engine.find(&run.id).unwrap();
    assert_eq!((stage(&view, "implement").turns, stage(&view, "implement").cost), (10, 0.5));
    assert_eq!((stage(&view, "verify").turns, stage(&view, "verify").cost), (10, 0.5));
}

#[tokio::test]
async fn runs_an_agent_stage_on_the_model_it_names() {
    let mut source = ship_source();
    source["stages"][1]["model"] = json!("sonnet");
    let h = Harness::new(Fake::new(vec![api()], pass(), planner_agent()), vec![def(source)]);
    ship(&h, json!({}));
    h.settle().await;
    let planner = h.x.agents_named("kit:planner").remove(0);
    assert_eq!(planner.model.as_deref(), Some("sonnet"));
}

#[tokio::test]
async fn keeps_the_stages_it_started_with_when_the_plugin_updates_mid_run() {
    let h = harness(vec![api()], pass(), planner_agent());
    let run = ship(&h, json!({}));
    h.settle().await;
    let mut source = ship_source();
    source["stages"] = json!(source["stages"].as_array().unwrap().iter().filter(|stage| stage["id"] != "review").cloned().collect::<Vec<_>>());
    h.engine.set_defs(vec![def(source)]);
    assert!(h.last().stages.iter().any(|stage| stage.id == "review"));
    h.engine.answer(&run.id, RunAnswer::Gate { approve: true }).unwrap();
    h.settle().await;
    assert!(!h.x.agents_named("kit:code-reviewer").is_empty());
    assert_eq!(h.last().status, RunStatus::Done);
}

#[tokio::test]
async fn names_the_run_chat_after_its_ticket_and_records_when_it_ended() {
    let h = harness(vec![api()], pass(), planner_agent());
    let run = ship(&h, json!({}));
    h.settle().await;
    let view = h.last();
    assert_eq!(view.chat_title, "NEX-610 · Ship a ticket");
    assert_eq!((view.repos.clone(), view.scope.clone(), view.ended_at), (vec!["/w/api".to_owned()], vec!["/w/api".to_owned()], None));
    assert_eq!(view.inputs.get("ticket"), Some(&json!("NEX-610")));
    h.engine.stop(&run.id).unwrap();
    assert!(h.last().ended_at.is_some());
}

#[tokio::test]
async fn resumes_a_failed_run_at_the_stage_it_ended_on_without_repeating_finished_ones() {
    let failing = Arc::new(Mutex::new(true));
    let flag = Arc::clone(&failing);
    let script = script_fn(move |request| script_exit("FAIL", if request.script == "scripts/run-tests.py" && *flag.lock().unwrap() { 1 } else { 0 }));
    let h = harness(vec![api()], script, planner_agent());
    let run = ship(&h, json!({}));
    h.settle().await;
    h.engine.answer(&run.id, RunAnswer::Gate { approve: true }).unwrap();
    h.settle().await;
    assert!(matches!(&h.last().waiting, Some(RunWaiting::Failed { stage_id, .. }) if stage_id == "verify"));
    h.engine.answer(&run.id, RunAnswer::Failed { action: FailedAction::Stop }).unwrap();
    h.settle().await;
    assert_eq!(h.last().status, RunStatus::Stopped);
    let planned = h.x.agents_named("kit:planner").len();
    *failing.lock().unwrap() = false;
    h.engine.resume(&run.id, "").unwrap();
    h.settle().await;
    assert_eq!(h.last().status, RunStatus::Done);
    assert!(h.last().ended_at.is_some());
    assert_eq!(h.x.agents_named("kit:planner").len(), planned);
}

#[tokio::test]
async fn refuses_to_resume_a_run_that_finished_or_one_whose_repos_another_run_is_using() {
    let h = harness(vec![api()], pass(), planner_agent());
    let first = ship(&h, json!({}));
    h.settle().await;
    h.engine.stop(&first.id).unwrap();
    let second = ship(&h, json!({}));
    h.settle().await;
    assert!(h.engine.resume(&first.id, "").unwrap_err().to_string().contains("is running in api"));
    h.engine.answer(&second.id, RunAnswer::Gate { approve: true }).unwrap();
    h.settle().await;
    assert_eq!(h.last().status, RunStatus::Done);
    assert!(h.engine.resume(&second.id, "").unwrap_err().to_string().contains("only a failed or stopped run"));
}

#[tokio::test]
async fn tells_the_chat_why_a_stage_failed_and_retries_it_with_the_users_instructions_inside_the_agents_own_session() {
    let reason = "I didn't implement it: NEX-618 isn't merged.";
    let agent = agent_fn(move |request| {
        if request.agent.as_deref() == Some("kit:backend-dev") {
            let mut outcome = agent_ok(reason, None);
            outcome.session_id = Some("dev-1".to_owned());
            return outcome;
        }
        planner_outcome(request)
    });
    let h = harness(vec![api()], pass(), agent);
    let changed = Arc::new(Mutex::new(Vec::<String>::new()));
    let files = Arc::clone(&changed);
    h.x.set_changed(move |_, _| files.lock().unwrap().clone());
    let run = ship(&h, json!({}));
    h.settle().await;
    h.engine.answer(&run.id, RunAnswer::Gate { approve: true }).unwrap();
    h.settle().await;
    let status = h.engine.describe(&run.id).unwrap();
    for expected in ["- plan: done", "- implement: waiting", "Paused: ", "implement's report:", reason] {
        assert!(status.contains(expected), "{expected} in {status}");
    }
    let brief = h.engine.brief(&run.id).unwrap();
    assert!(brief.starts_with(&status) && brief.contains("plan's report:\nPlan"), "{brief}");
    assert!(h.engine.resume(&run.id, "x").unwrap_err().to_string().contains("only a failed or stopped run"));
    *changed.lock().unwrap() = vec!["src/A.java".to_owned()];
    h.engine.retry(&run.id, "Stub the NEX-618 client for now.").unwrap();
    h.settle().await;
    let dev = h.x.agents_named("kit:backend-dev");
    assert_eq!(dev[1].resume.as_deref(), Some("dev-1"));
    assert!(dev[1].prompt.contains("Stub the NEX-618 client for now."));
    assert!(!dev[1].prompt.contains("Build api"));
    assert_eq!(h.last().status, RunStatus::Done);
    assert!(h.engine.retry(&run.id, "").unwrap_err().to_string().contains("isn't paused on a failed stage"));
}

#[tokio::test]
async fn gives_instructions_once_to_the_next_agent_here_the_fix_round() {
    let tests = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&tests);
    let script =
        script_fn(move |request| if request.script == "scripts/run-tests.py" { script_exit("FAIL x", if seen.fetch_add(1, Ordering::SeqCst) < 4 { 1 } else { 0 }) } else { script_ok("PASS") });
    let h = harness(vec![api()], script, planner_agent());
    let run = ship(&h, json!({}));
    h.settle().await;
    h.engine.answer(&run.id, RunAnswer::Gate { approve: true }).unwrap();
    h.settle().await;
    h.engine.answer(&run.id, RunAnswer::Failed { action: FailedAction::Stop }).unwrap();
    h.settle().await;
    h.engine.resume(&run.id, "The flaky test is OrderIT; fix its clock.").unwrap();
    assert!(h.engine.describe(&run.id).unwrap().contains("Instructions waiting for the next agent: The flaky test is OrderIT"));
    h.settle().await;
    let fixes: Vec<_> = h.x.agents_named("kit:backend-dev").into_iter().filter(|request| request.prompt.contains("This failed")).collect();
    assert!(fixes.last().unwrap().prompt.contains("The flaky test is OrderIT"));
    assert_eq!(fixes.iter().filter(|request| request.prompt.contains("OrderIT")).count(), 1);
    assert_eq!(h.last().status, RunStatus::Done);
}

#[tokio::test]
async fn runs_a_run_saved_without_its_pipeline_on_the_current_one_from_its_first_unfinished_stage() {
    let saved: cucicode_orchestration::state::RunState = serde_json::from_value(json!({
        "id": "old", "pipeline": "ship-ticket", "title": "Ship a ticket", "projectPath": "/w", "chatId": "c", "inputs": { "ticket": "NEX-1", "requirement": "x" },
        "scope": ["/w/api"], "mode": "normal", "status": "stopped", "index": 7,
        "stages": { "branch": { "status": "done", "report": "", "result": null, "note": null, "items": [] } },
        "branch": null, "branched": [], "waiting": null, "error": null, "createdAt": 0, "updatedAt": 0
    }))
    .unwrap();
    let h = Harness::with(Fake::new(vec![api()], pass(), planner_agent()), defs(), vec![saved], std::time::Duration::from_millis(5));
    let listed = h.engine.list().remove(0);
    assert_eq!((listed.id.as_str(), listed.ended_at, listed.steer.clone()), ("old", Some(0), None));
    let plan = stage(&listed, "plan");
    assert_eq!((plan.ms, plan.turns, plan.cost, plan.quiet), (0, 0, 0.0, false));
    h.engine.resume("old", "").unwrap();
    assert_ne!(stage(&h.engine.find("old").unwrap(), "plan").status, StageStatus::Done);
    h.settle().await;
}
