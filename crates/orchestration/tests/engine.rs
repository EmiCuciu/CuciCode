#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::json;

use cucicode_agent::stop::StopSignal;
use cucicode_orchestration::definition::catalog_of;
use cucicode_orchestration::ordered::OrderedMap;
use cucicode_orchestration::protocol::{FailedAction, PipelineFile, RunAnswer, RunStatus, RunWaiting, StageStatus};
use cucicode_orchestration::state::{RunState, StageState};
use support::*;

fn onboarding() -> cucicode_orchestration::definition::PipelineDef {
    def(json!({
        "name": "onboarding",
        "title": "Onboard a repo",
        "stages": [
            { "id": "refresh", "script": "scripts/refresh.py" },
            {
                "id": "branches",
                "ask": { "title": "Branch flow", "prefill": "refresh.proposed_branches", "fields": { "base": { "label": "Base", "required": true }, "protected": { "label": "Protected", "required": true } } },
                "skip_if_set": "branches"
            },
            { "id": "save-branches", "script": "scripts/set-branches.py", "args": "{{branches}}" },
            { "id": "branch", "branch": { "name": "chore/onboarding" } },
            { "id": "conventions", "run_if_script": "scripts/rules-missing.py", "skill": "project-conventions" },
            { "id": "pr", "script": "scripts/open-pr.py", "args": { "title": "chore: onboard", "description_file": "{{summary}}" }, "confirm": { "text": "Push?", "unless_mode": "full-auto" } }
        ]
    }))
}

fn ship() -> cucicode_orchestration::definition::PipelineDef {
    def(json!({
        "name": "ship-ticket",
        "title": "Ship a ticket",
        "inputs": { "ticket": { "label": "Ticket", "required": true }, "requirement": { "label": "Requirement", "type": "text", "required": true } },
        "stages": [
            { "id": "branch", "branch": { "ticket": "{{inputs.ticket}}" } },
            { "id": "plan", "agent": "planner", "scope": "product", "prompt": "Plan {{inputs.ticket}}: {{inputs.requirement}}", "result": { "title": "string", "components": { "array": "component" } }, "gate": "approve" },
            { "id": "implement", "for_each": "plan.components", "agent_by_kind": { "backend": "backend-dev", "frontend": "frontend-dev" }, "prompt": "Build {{component.id}}. {{plan.report}}" },
            { "id": "verify", "for_each": "plan.components", "script": "scripts/run-tests.py", "args": { "component": "{{component.id}}" }, "on_fail": { "fix_with": "implement", "max_rounds": 2 } },
            { "id": "review", "for_each": "plan.components", "review": { "always": ["code-reviewer"], "when": { "ui-reviewer": ["scripts/ui-changed.js"] } }, "on_blocking": { "fix_with": "implement", "max_rounds": 1 } }
        ]
    }))
}

fn review() -> cucicode_orchestration::definition::PipelineDef {
    def(json!({
        "name": "review-pr",
        "title": "Review a PR",
        "report": "review",
        "inputs": { "pr": { "label": "Pull request", "type": "pick", "source": "scripts/list-prs.py", "required": true } },
        "stages": [
            { "id": "checkout", "per": "project", "script": "scripts/pr-checkout.py", "args": { "prs": "{{inputs.pr}}" } },
            { "id": "review", "targets": "checkout.targets", "review": { "always": ["code-reviewer"], "when": { "ui-reviewer": ["scripts/ui-changed.js"] } }, "on_blocking": "report" },
            {
                "id": "comment",
                "run_if": "review.has_comments",
                "script": "scripts/pr-comment.py",
                "args": { "comments_file": "{{json_file:review.comments}}" },
                "per": "project",
                "confirm": { "text": "Post these findings on the PRs?", "show": "review", "skippable": true, "again": "Post them on the PR now?" }
            },
            { "id": "cleanup", "per": "project", "script": "scripts/pr-cleanup.py" }
        ]
    }))
}

fn harness(repos: Vec<cucicode_orchestration::repos::RepoInfo>, script: ScriptFn, agent: AgentFn) -> Harness {
    Harness::new(Fake::new(repos, script, agent), vec![onboarding(), ship(), review()])
}

fn env_of(repos: &[&str]) -> std::collections::BTreeMap<String, String> {
    std::collections::BTreeMap::from([("ORCH_REPOS".to_owned(), serde_json::to_string(&repos).unwrap())])
}

fn stage_status(h: &Harness, id: &str) -> StageStatus {
    h.last().stages.iter().find(|stage| stage.id == id).unwrap().status
}

#[tokio::test]
async fn onboards_a_repo_refresh_ask_prefilled_save_branch_skip_rules_confirm_the_pr() {
    let h = harness(
        vec![web()],
        script_fn(|request| match request.script.as_str() {
            "scripts/refresh.py" => script_ok(&json!({ "proposed_branches": { "base": "development", "protected": ["development", "main"] } }).to_string()),
            "scripts/rules-missing.py" => script_ok("false"),
            _ => script_ok("ok"),
        }),
        agent_fn(|_| agent_ok("", None)),
    );
    let run = h.engine.start(start("onboarding", &["/w/web"], "normal", json!({}))).unwrap();
    h.settle().await;
    let Some(RunWaiting::Ask { fields, .. }) = h.last().waiting else { panic!("expected an ask, got {:?}", h.last().waiting) };
    assert_eq!(fields.iter().map(|field| (field.name.as_str(), field.value.as_str())).collect::<Vec<_>>(), vec![("base", "development"), ("protected", "development,main")]);

    h.engine.answer(&run.id, RunAnswer::Ask { values: OrderedMap(vec![("base".into(), "development".into()), ("protected".into(), "development,main".into())]) }).unwrap();
    h.settle().await;
    let saved = h.x.script_calls().into_iter().find(|call| call.script == "scripts/set-branches.py").unwrap();
    assert_eq!(saved.repo, "/w/web");
    assert_eq!(saved.args.get("base").map(String::as_str), Some("development"));
    assert_eq!(saved.args.get("protected").map(String::as_str), Some("development,main"));
    assert_eq!(saved.env, env_of(&["/w/web"]));
    assert_eq!(stage_status(&h, "conventions"), StageStatus::Skipped);
    assert!(matches!(h.last().waiting, Some(RunWaiting::Confirm { ref text, .. }) if text == "Push?"));

    h.engine.answer(&run.id, RunAnswer::Confirm { yes: true }).unwrap();
    h.settle().await;
    assert_eq!(h.x.ensures.lock().unwrap().clone(), vec![("/w/web".to_owned(), "chore/onboarding".to_owned(), Some("development".to_owned()), false)]);
    let pr = h.x.script_calls().into_iter().last().unwrap();
    assert_eq!((pr.repo.as_str(), pr.script.as_str()), ("/w/web", "scripts/open-pr.py"));
    assert_eq!(pr.args.get("title").map(String::as_str), Some("chore: onboard"));
    assert_eq!(pr.args.get("description_file").map(String::as_str), Some("/tmp/summary.md"));
    assert_eq!(pr.env, env_of(&["/w/web"]));
    assert_eq!(h.last().status, RunStatus::Done);
    assert!(h.ended_texts().iter().any(|text| text.contains("Onboard a repo finished on chore/onboarding")));
}

#[tokio::test]
async fn skips_a_set_branch_flow_and_confirms_nothing_in_full_auto() {
    let h = harness(vec![api()], script_fn(|_| script_ok("true")), agent_fn(|_| agent_ok("rules written", None)));
    h.engine.start(start("onboarding", &["/w/api"], "full-auto", json!({}))).unwrap();
    h.settle().await;
    assert_eq!(stage_status(&h, "branches"), StageStatus::Skipped);
    let call = h.x.agent_calls().into_iter().next().unwrap();
    assert_eq!((call.agent, call.prompt.as_str(), call.chat_id.as_str()), (None, "/kit:project-conventions", "c"));
    assert_eq!(h.last().status, RunStatus::Done);
}

#[tokio::test]
async fn ships_a_ticket_plan_gate_parallel_implement_per_kind_and_fix_rounds() {
    let test_runs = Arc::new(AtomicUsize::new(0));
    let reviews = Arc::new(AtomicUsize::new(0));
    let (tests, reviewed) = (Arc::clone(&test_runs), Arc::clone(&reviews));
    let agent = agent_fn(move |request| match request.agent.as_deref() {
        Some("kit:planner") => agent_ok("Plan: api + web.", Some(json!({ "title": "Export orders", "components": ["api", "web"] }))),
        Some(reviewer @ ("kit:code-reviewer" | "kit:ui-reviewer")) => {
            let seen = reviewed.fetch_add(1, Ordering::SeqCst) + 1;
            agent_ok("", Some(json!({ "blocking": reviewer == "kit:code-reviewer" && seen == 1, "findings": "null check missing" })))
        }
        _ => agent_ok(&format!("built {}", request.cwd), None),
    });
    let script = script_fn(move |request| {
        if request.script == "scripts/run-tests.py" && request.args.get("component").map(String::as_str) == Some("api") {
            let seen = tests.fetch_add(1, Ordering::SeqCst) + 1;
            return script_exit("FAIL", if seen == 1 { 1 } else { 0 });
        }
        if request.script == "scripts/ui-changed.js" {
            return script_ok("false");
        }
        script_ok("PASS")
    });
    let h = harness(vec![api(), web()], script, agent);
    let run = h.engine.start(start("ship-ticket", &["/w/api", "/w/web"], "normal", json!({ "ticket": "NEX-142", "requirement": "Export orders as CSV" }))).unwrap();
    h.settle().await;
    let view = h.last();
    assert_eq!(view.status, RunStatus::Waiting);
    assert_eq!(view.branch.as_deref(), Some("feature/NEX-142-export-orders-as-csv"));
    assert!(matches!(&view.waiting, Some(RunWaiting::Gate { report, .. }) if report == "Plan: api + web."));
    let planner = h.x.agents_named("kit:planner").remove(0);
    assert!(planner.read_only);
    assert_eq!(planner.additional, vec!["/w/web".to_owned()]);
    assert_eq!(planner.schema.as_ref().unwrap()["required"], json!(["title", "components"]));
    assert!(h.x.ensures.lock().unwrap().is_empty());

    h.engine.answer(&run.id, RunAnswer::Gate { approve: true }).unwrap();
    h.settle().await;
    let agents: Vec<Option<String>> = h.x.agent_calls().into_iter().map(|request| request.agent).collect();
    assert!(agents.contains(&Some("kit:backend-dev".to_owned())) && agents.contains(&Some("kit:frontend-dev".to_owned())));
    assert!(h.x.ensures.lock().unwrap().contains(&("/w/api".to_owned(), "feature/NEX-142-export-orders-as-csv".to_owned(), Some("development".to_owned()), false)));
    assert!(h.x.agents_named("kit:backend-dev").iter().any(|request| request.prompt.contains("This failed")));
    assert!(h.x.agent_calls().iter().any(|request| request.prompt.contains("Reviewers found blocking problems")));
    assert_eq!(h.last().status, RunStatus::Done);
}

#[tokio::test]
async fn shows_what_a_running_stage_agent_does_and_its_step_count_throttled_and_clears_both_when_it_ends() {
    let release = Arc::new(tokio::sync::Notify::new());
    let building: Arc<Mutex<Option<cucicode_orchestration::executors::AgentRequest>>> = Arc::default();
    let (gate, seen) = (Arc::clone(&release), Arc::clone(&building));
    let agent: AgentFn = Arc::new(move |request| {
        let (gate, seen) = (Arc::clone(&gate), Arc::clone(&seen));
        Box::pin(async move {
            match request.agent.as_deref() {
                Some("kit:planner") => agent_ok("Plan", Some(json!({ "title": "Export", "components": ["api"] }))),
                Some("kit:backend-dev") => {
                    *seen.lock().unwrap() = Some(request);
                    gate.notified().await;
                    agent_ok("built", None)
                }
                _ => agent_ok("built", None),
            }
        })
    });
    let h = harness(vec![api()], script_fn(|_| script_ok("PASS")), agent);
    let run = h.engine.start(start("ship-ticket", &["/w/api"], "normal", json!({ "ticket": "NEX-1", "requirement": "Export" }))).unwrap();
    h.settle().await;
    h.engine.answer(&run.id, RunAnswer::Gate { approve: true }).unwrap();
    pause(100).await;
    let implement = |view: &cucicode_orchestration::protocol::RunView| view.stages.iter().find(|stage| stage.id == "implement").cloned().unwrap();
    let before = implement(&h.engine.find(&run.id).unwrap());
    assert_eq!((before.status, before.activity, before.steps), (StageStatus::Running, None, 0));

    let shown = h.view_count();
    let activity = building.lock().unwrap().as_ref().and_then(|request| request.activity.clone()).unwrap();
    activity("Read src/A.java");
    activity("Write src/B.java");
    assert_eq!(h.view_count(), shown);
    pause(120).await;
    assert_eq!(h.view_count(), shown + 1);
    let live = implement(&h.last());
    assert_eq!((live.activity.as_deref(), live.steps), (Some("Write src/B.java"), 2));

    release.notify_one();
    h.settle().await;
    assert!(h.engine.find(&run.id).unwrap().stages.iter().all(|stage| stage.activity.is_none() && stage.steps == 0));
}

#[tokio::test]
async fn switches_a_repo_one_branch_at_a_time_even_across_runs() {
    let tiny = def(json!({ "name": "tiny", "title": "Tiny", "stages": [{ "id": "branch", "branch": { "name": "chore/x" } }, { "id": "work", "script": "scripts/work.py" }] }));
    let x = Fake::new(vec![api()], script_fn(|_| script_ok("ok")), agent_fn(|_| agent_ok("", None)));
    let h = Harness::new(Arc::clone(&x), vec![tiny]);
    let in_flight = Arc::new(AtomicUsize::new(0));
    let most = Arc::new(AtomicUsize::new(0));
    let releases: Arc<Mutex<Vec<tokio::sync::oneshot::Sender<()>>>> = Arc::default();
    let (flying, peak, queue) = (Arc::clone(&in_flight), Arc::clone(&most), Arc::clone(&releases));
    x.set_ensure(Arc::new(move |_, _, _, _| {
        let (flying, peak, queue) = (Arc::clone(&flying), Arc::clone(&peak), Arc::clone(&queue));
        Box::pin(async move {
            let now = flying.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(now, Ordering::SeqCst);
            let (release, wait) = tokio::sync::oneshot::channel();
            queue.lock().unwrap().push(release);
            let _ = wait.await;
            flying.fetch_sub(1, Ordering::SeqCst);
            Ok(())
        })
    }));
    let first = h.engine.start(start("tiny", &["/w/api"], "normal", json!({}))).unwrap();
    pause(100).await;
    assert_eq!(x.ensures.lock().unwrap().len(), 1);
    h.engine.stop(&first.id).unwrap();
    h.engine.start(start("tiny", &["/w/api"], "normal", json!({}))).unwrap();
    pause(100).await;
    assert_eq!(x.ensures.lock().unwrap().len(), 1);
    let release = releases.lock().unwrap().remove(0);
    let _ = release.send(());
    pause(100).await;
    assert_eq!(x.ensures.lock().unwrap().len(), 2);
    assert_eq!(most.load(Ordering::SeqCst), 1);
    let release = releases.lock().unwrap().remove(0);
    let _ = release.send(());
    h.settle().await;
}

#[tokio::test]
async fn waits_on_a_failure_and_retries_when_asked() {
    let failing = Arc::new(Mutex::new(true));
    let flag = Arc::clone(&failing);
    let h = harness(vec![api()], script_fn(move |_| script_exit("boom", if *flag.lock().unwrap() { 2 } else { 0 })), agent_fn(|_| agent_ok("", None)));
    let run = h.engine.start(start("onboarding", &["/w/api"], "full-auto", json!({}))).unwrap();
    h.settle().await;
    assert!(matches!(&h.last().waiting, Some(RunWaiting::Failed { stage_id, .. }) if stage_id == "refresh"));
    *failing.lock().unwrap() = false;
    h.engine.answer(&run.id, RunAnswer::Failed { action: FailedAction::Retry }).unwrap();
    h.settle().await;
    assert_eq!(h.last().status, RunStatus::Done);
}

#[tokio::test]
async fn stops_at_a_failure_when_asked_and_can_then_forget_the_run() {
    let h = harness(vec![api()], script_fn(|_| script_exit("boom", 2)), agent_fn(|_| agent_ok("", None)));
    let run = h.engine.start(start("onboarding", &["/w/api"], "full-auto", json!({}))).unwrap();
    h.settle().await;
    assert!(h.engine.dismiss(&run.id).unwrap_err().to_string().contains("Stop the run"));
    h.engine.answer(&run.id, RunAnswer::Failed { action: FailedAction::Stop }).unwrap();
    assert_eq!(h.last().status, RunStatus::Stopped);
    h.engine.dismiss(&run.id).unwrap();
    assert!(h.engine.list().is_empty());
}

#[tokio::test]
async fn refuses_a_second_run_on_the_same_repo_and_asks_for_required_inputs() {
    let h = harness(vec![api()], script_fn(|_| script_exit("", 2)), agent_fn(|_| agent_ok("", None)));
    h.engine.start(start("onboarding", &["/w/api"], "normal", json!({}))).unwrap();
    h.settle().await;
    let clash = h.engine.start(start("onboarding", &["/w/api"], "normal", json!({}))).unwrap_err().to_string();
    assert!(clash.contains("still running in api"), "{clash}");
    let missing = h.engine.start(start("ship-ticket", &["/w/web"], "normal", json!({}))).unwrap_err().to_string();
    assert!(missing.contains("needs Ticket"), "{missing}");
}

#[tokio::test]
async fn offers_again_the_stage_that_was_running_when_the_app_closed() {
    let saved: RunState = serde_json::from_value(json!({
        "id": "r", "pipeline": "onboarding", "title": "Onboard", "projectPath": "/w", "chatId": "c", "inputs": {}, "scope": ["/w/api"], "mode": "normal",
        "status": "running", "index": 0,
        "stages": { "refresh": { "status": "running", "report": "", "result": null, "note": null, "items": [] } },
        "branch": null, "branched": [], "waiting": null, "error": null, "createdAt": 0, "updatedAt": 0
    }))
    .unwrap();
    let x = Fake::new(vec![api()], script_fn(|_| script_ok("")), agent_fn(|_| agent_ok("", None)));
    let h = Harness::with(x, vec![onboarding()], vec![saved], std::time::Duration::from_millis(5));
    let listed = h.engine.list().remove(0);
    assert_eq!(listed.status, RunStatus::Waiting);
    assert!(matches!(&listed.waiting, Some(RunWaiting::Failed { stage_id, .. }) if stage_id == "refresh"));
    let _ = StageState::blank();
}

#[tokio::test]
async fn reviews_a_pr_in_its_worktree_reports_findings_without_failing_and_posts_them_only_when_you_agree() {
    let target = json!({ "repo": "/w/web", "dir": "/tmp/orch-review/web-12", "base": "origin/development", "label": "web #12", "pr": "12", "context": "Ticket NEX-142: Move the email field." });
    let checkout = json!({ "targets": [target] }).to_string();
    let script = script_fn(move |request| match request.script.as_str() {
        "scripts/pr-checkout.py" => script_ok(&checkout),
        "scripts/ui-changed.js" => script_ok("true"),
        _ => script_ok("ok"),
    });
    let agent = agent_fn(|request| {
        agent_ok(
            "",
            Some(
                json!({ "blocking": request.agent.as_deref() == Some("kit:code-reviewer"), "findings": format!("{} findings", request.agent.clone().unwrap_or_default()), "comments": [{ "file": "src/a.ts", "line": 3, "text": "Null check missing", "blocking": true }] }),
            ),
        )
    });
    let h = harness(vec![web(), api()], script, agent);
    let run = h.engine.start(start("review-pr", &["/w/web", "/w/api"], "full-auto", json!({ "pr": "web#12" }))).unwrap();
    h.settle().await;

    assert!(h.x.changed_calls.lock().unwrap().contains(&("/tmp/orch-review/web-12".to_owned(), Some("origin/development".to_owned()))));
    let checked = h.x.script_calls().into_iter().find(|call| call.script == "scripts/ui-changed.js").unwrap();
    assert_eq!(checked.repo, "/tmp/orch-review/web-12");
    assert_eq!(checked.args.get("component").map(String::as_str), Some("web"));
    let mut expected = env_of(&["/w/web", "/w/api"]);
    expected.insert("BASE_REF".to_owned(), "origin/development".to_owned());
    assert_eq!(checked.env, expected);
    let calls = h.x.agent_calls();
    assert_eq!(
        calls.iter().map(|request| (request.agent.clone().unwrap_or_default(), request.cwd.replace('\\', "/"), request.read_only)).collect::<Vec<_>>(),
        vec![("kit:code-reviewer".to_owned(), "/tmp/orch-review/web-12".to_owned(), true), ("kit:ui-reviewer".to_owned(), "/tmp/orch-review/web-12".to_owned(), true),]
    );
    assert!(calls[0].prompt.contains("Ticket NEX-142: Move the email field."));
    let reviewed = h.last().stages.into_iter().find(|stage| stage.id == "review").unwrap();
    assert_eq!((reviewed.status, reviewed.note.as_deref()), (StageStatus::Done, Some("2 findings, some blocking")));
    assert!(matches!(&h.last().waiting, Some(RunWaiting::Confirm { stage_id, skippable: Some(true), again: Some(again), .. }) if stage_id == "comment" && again == "Post them on the PR now?"));

    h.engine.answer(&run.id, RunAnswer::Confirm { yes: false }).unwrap();
    h.settle().await;
    assert_eq!(h.last().status, RunStatus::Done);
    assert!(!h.x.ran_script("scripts/pr-comment.py"));
    assert!(h.x.ran_script("scripts/pr-cleanup.py"));
    assert!(h.ended_texts().last().unwrap().contains("kit:code-reviewer findings"));
}

#[tokio::test]
async fn hands_the_findings_to_the_posting_script_as_a_file_when_you_agree() {
    let target = json!({ "repo": "/w/web", "dir": "/tmp/w", "base": "origin/development", "label": "web #12", "pr": "12", "context": "" });
    let checkout = json!({ "targets": [target] }).to_string();
    let script = script_fn(move |request| if request.script == "scripts/pr-checkout.py" { script_ok(&checkout) } else { script_ok("false") });
    let agent = agent_fn(|_| agent_ok("", Some(json!({ "blocking": false, "findings": "one nit", "comments": [{ "file": "src/a.ts", "line": 0, "text": "Nit", "blocking": false }] }))));
    let h = harness(vec![web()], script, agent);
    let run = h.engine.start(start("review-pr", &["/w/web"], "normal", json!({ "pr": "web#12" }))).unwrap();
    h.settle().await;
    h.engine.answer(&run.id, RunAnswer::Confirm { yes: true }).unwrap();
    h.settle().await;
    let written = h.x.file_named("comment-comments_file.json").unwrap();
    assert_eq!(
        written,
        json!([{ "id": "c1", "repo": "/w/web", "pr": "12", "file": "src/a.ts", "line": 0, "text": "Nit", "blocking": false, "reviewer": "code-reviewer", "excerpt": null }]).to_string()
    );
    let posting = h.x.script_calls().into_iter().find(|call| call.script == "scripts/pr-comment.py").unwrap();
    assert_eq!(posting.args.get("comments_file").map(String::as_str), Some("/tmp/comment-comments_file.json"));
}

#[tokio::test]
async fn aborts_the_running_work_when_the_run_is_stopped() {
    let signals: Arc<Mutex<Vec<StopSignal>>> = Arc::default();
    let seen = Arc::clone(&signals);
    let agent: AgentFn = Arc::new(move |request| {
        let seen = Arc::clone(&seen);
        Box::pin(async move {
            seen.lock().unwrap().push(request.signal.clone());
            request.signal.stopped().await;
            cucicode_orchestration::executors::AgentOutcome::failure("aborted")
        })
    });
    let slow = def(json!({ "name": "slow", "stages": [{ "id": "plan", "agent": "planner", "scope": "product" }] }));
    let h = Harness::new(Fake::new(vec![api()], script_fn(|_| script_ok("ok")), agent), vec![slow]);
    let run = h.engine.start(start("slow", &["/w/api"], "normal", json!({}))).unwrap();
    pause(100).await;
    h.engine.stop(&run.id).unwrap();
    assert!(signals.lock().unwrap()[0].is_stopped());
    h.settle().await;
}

#[tokio::test]
async fn creates_the_run_branch_once_when_parallel_agents_reach_the_same_repo() {
    let monorepo = repo("/w/shop", "shop", &[("shop-api", "backend", "java-maven", "backend"), ("shop-web", "frontend", "angular", "frontend")], "development", None, &["branches", "components"]);
    let build = def(json!({
        "name": "build",
        "stages": [
            { "id": "branch", "branch": { "name": "chore/both" } },
            { "id": "implement", "for_each": "changed_components", "agent_by_kind": { "backend": "backend-dev", "frontend": "frontend-dev" } }
        ]
    }));
    let x = Fake::new(vec![monorepo], script_fn(|_| script_ok("ok")), agent_fn(|_| agent_ok("done", None)));
    x.set_changed(|_, _| vec!["backend/a.java".to_owned(), "frontend/b.ts".to_owned()]);
    let creating = Arc::new(AtomicUsize::new(0));
    let concurrent = Arc::new(AtomicUsize::new(0));
    let (now, peak) = (Arc::clone(&creating), Arc::clone(&concurrent));
    x.set_ensure(Arc::new(move |_, _, _, _| {
        let (now, peak) = (Arc::clone(&now), Arc::clone(&peak));
        Box::pin(async move {
            let running = now.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(running, Ordering::SeqCst);
            pause(20).await;
            now.fetch_sub(1, Ordering::SeqCst);
            Ok(())
        })
    }));
    let h = Harness::new(Arc::clone(&x), vec![build]);
    h.engine.start(start("build", &["/w/shop"], "normal", json!({}))).unwrap();
    h.settle().await;
    assert_eq!(x.ensures.lock().unwrap().len(), 1);
    assert_eq!(concurrent.load(Ordering::SeqCst), 1);
    assert_eq!(h.last().status, RunStatus::Done);
}

#[tokio::test]
async fn shares_one_failed_branch_switch_with_every_agent_waiting_for_it() {
    let monorepo = repo("/w/shop", "shop", &[("shop-api", "backend", "java-maven", "backend"), ("shop-web", "frontend", "angular", "frontend")], "development", None, &["branches", "components"]);
    let build = def(json!({
        "name": "build",
        "stages": [
            { "id": "branch", "branch": { "name": "chore/both" } },
            { "id": "implement", "for_each": "changed_components", "agent_by_kind": { "backend": "backend-dev", "frontend": "frontend-dev" } }
        ]
    }));
    let x = Fake::new(vec![monorepo], script_fn(|_| script_ok("ok")), agent_fn(|_| agent_ok("done", None)));
    x.set_changed(|_, _| vec!["backend/a.java".to_owned(), "frontend/b.ts".to_owned()]);
    x.set_ensure(Arc::new(|_, _, _, _| {
        Box::pin(async {
            pause(30).await;
            Err(failing("git switch failed: local changes would be overwritten"))
        })
    }));
    let h = Harness::new(Arc::clone(&x), vec![build]);
    h.engine.start(start("build", &["/w/shop"], "normal", json!({}))).unwrap();
    h.settle().await;
    assert_eq!(x.ensures.lock().unwrap().len(), 1);
    assert!(x.agent_calls().is_empty());
    let view = h.last();
    assert_eq!(view.status, RunStatus::Waiting);
    assert!(format!("{:?}", view.waiting).contains("local changes would be overwritten"));
}

#[test]
fn lists_good_pipelines_and_reports_broken_files() {
    let files = vec![
        PipelineFile { file: "pipelines/ship.yaml".into(), definition: Some(json!({ "name": "ship", "title": "Ship", "stages": [{ "id": "commit", "script": "scripts/commit.py" }] })), error: None },
        PipelineFile { file: "pipelines/broken.yaml".into(), definition: None, error: Some("not valid YAML".into()) },
    ];
    let listed = catalog_of(&files);
    assert_eq!(serde_json::to_value(&listed.pipelines).unwrap(), json!([{ "name": "ship", "title": "Ship", "description": "", "inputs": [], "stages": ["commit"] }]));
    assert_eq!(listed.problems, vec!["pipelines/broken.yaml: not valid YAML".to_owned()]);
}

#[tokio::test]
async fn a_long_report_reaches_the_run_view_whole() {
    let long = "finding\n".repeat(2_000);
    let text = long.clone();
    let h = harness(vec![api()], script_fn(|_| script_ok("true")), agent_fn(move |_| agent_ok(&text, Some(json!({ "title": "Export", "components": ["api"] })))));
    h.engine.start(start("ship-ticket", &["/w/api"], "normal", json!({ "ticket": "NEX-1", "requirement": "Export" }))).unwrap();
    h.settle().await;
    assert_eq!(h.last().stages.iter().find(|stage| stage.id == "plan").unwrap().report, long);
}
