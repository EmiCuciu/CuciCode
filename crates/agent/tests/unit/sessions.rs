use super::*;
use serde_json::json;
use std::time::Duration;

const SESSION_A: &str = "11111111-1111-4111-8111-111111111111";
const SESSION_B: &str = "22222222-2222-4222-8222-222222222222";
const SESSION_C: &str = "33333333-3333-4333-8333-333333333333";

struct Fixture {
    root: PathBuf,
    cwd: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("cucicode-sessions-{}", uuid::Uuid::new_v4()));
        let cwd = PathBuf::from(r"C:\WORK\Fake Project");
        let folder = root.join(project_folder_name(&resolved_path(&cwd)));
        fs::create_dir_all(&folder).expect("fixture folder");
        Self { root, cwd }
    }

    fn folder(&self) -> PathBuf {
        self.root.join(project_folder_name(&resolved_path(&self.cwd)))
    }

    fn write(&self, id: &str, lines: &[Value]) -> PathBuf {
        let path = self.folder().join(format!("{id}.jsonl"));
        let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        fs::write(&path, text).expect("write transcript");
        path
    }

    fn touch(&self, path: &Path, seconds_ago: u64) {
        let file = OpenOptions::new().write(true).open(path).expect("open");
        file.set_modified(SystemTime::now() - Duration::from_secs(seconds_ago)).expect("set mtime");
    }

    fn list(&self) -> Vec<SessionSummary> {
        list_sessions(&self.root, &self.cwd, None).expect("list")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn user(uuid: &str, parent: Option<&str>, text: &str) -> Value {
    json!({ "type": "user", "uuid": uuid, "parentUuid": parent, "sessionId": SESSION_A, "timestamp": "2026-01-02T03:04:05.678Z", "gitBranch": "main", "message": { "role": "user", "content": text } })
}

fn assistant(uuid: &str, parent: Option<&str>, text: &str) -> Value {
    json!({ "type": "assistant", "uuid": uuid, "parentUuid": parent, "sessionId": SESSION_A, "timestamp": "2026-01-02T03:04:06.000Z", "message": { "id": format!("msg-{uuid}"), "role": "assistant", "content": [{ "type": "text", "text": text }] } })
}

fn uuids(messages: &[Value]) -> Vec<&str> {
    messages.iter().filter_map(|message| message["uuid"].as_str()).collect()
}

#[test]
fn folder_name_replaces_every_non_alphanumeric_character() {
    assert_eq!(project_folder_name(r"C:\WORK\CuciCode"), "C--WORK-CuciCode");
    assert_eq!(project_folder_name("/home/emi/my.project"), "-home-emi-my-project");
}

#[test]
fn long_paths_are_cut_and_hashed_like_the_sdk() {
    let path = format!("C:\\{}é☃", "a\\".repeat(150));
    let name = project_folder_name(&path);
    assert_eq!(name.len(), 207);
    assert!(name.ends_with("-p969v5"), "{name}");
}

#[test]
fn session_ids_must_be_uuids() {
    assert!(is_session_id(SESSION_A));
    assert!(!is_session_id("not-a-uuid"));
    assert!(!is_session_id("../../etc/passwd"));
}

#[test]
fn iso_times_round_trip() {
    let millis = parse_iso_millis("2026-01-02T03:04:05.678Z").expect("parse");
    assert_eq!(iso_from_millis(millis), "2026-01-02T03:04:05.678Z");
    assert_eq!(parse_iso_millis("2026-01-02T05:04:05+02:00"), parse_iso_millis("2026-01-02T03:04:05Z"));
}

#[test]
fn title_prefers_custom_title_then_summary_then_first_prompt() {
    let fixture = Fixture::new();
    fixture.write(
        SESSION_A,
        &[user("a1", None, "first words"), json!({ "type": "summary", "summary": "Summary words" }), json!({ "type": "custom-title", "customTitle": "Custom words", "sessionId": SESSION_A })],
    );
    fixture.write(SESSION_B, &[user("b1", None, "first words"), json!({ "type": "summary", "summary": "Summary words" })]);
    fixture.write(SESSION_C, &[user("c1", None, "only the prompt")]);
    let sessions = fixture.list();
    let title_of = |id: &str| sessions.iter().find(|session| session.session_id == id).map(|session| session.title.clone());
    assert_eq!(title_of(SESSION_A).as_deref(), Some("Custom words"));
    assert_eq!(title_of(SESSION_B).as_deref(), Some("Summary words"));
    assert_eq!(title_of(SESSION_C).as_deref(), Some("only the prompt"));
    let third = sessions.iter().find(|session| session.session_id == SESSION_C).expect("third");
    assert_eq!(third.first_prompt.as_deref(), Some("only the prompt"));
    assert_eq!(third.git_branch.as_deref(), Some("main"));
    assert_eq!(third.created_at, Some(parse_iso_millis("2026-01-02T03:04:05.678Z").expect("parse") as f64));
    assert!(third.file_size.is_some_and(|size| size > 0.0));
}

#[test]
fn listing_skips_sidechains_and_empty_sessions_and_meta_prompts() {
    let fixture = Fixture::new();
    let mut side = user("a1", None, "side");
    side["isSidechain"] = json!(true);
    fixture.write(SESSION_A, &[side]);
    fixture.write(SESSION_B, &[]);
    let mut meta = user("c1", None, "meta words");
    meta["isMeta"] = json!(true);
    let tool_result = json!({ "type": "user", "uuid": "c2", "parentUuid": "c1", "message": { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": "t", "content": "x" }] } });
    fixture.write(SESSION_C, &[meta, tool_result, user("c3", Some("c2"), "<command-name>/clear</command-name>"), user("c4", Some("c3"), "  real\nprompt "), assistant("c5", Some("c4"), "ok")]);
    let sessions = fixture.list();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].session_id, SESSION_C);
    assert_eq!(sessions[0].title, "real prompt");
}

#[test]
fn listing_is_newest_first_and_honours_the_limit() {
    let fixture = Fixture::new();
    let old = fixture.write(SESSION_A, &[user("a1", None, "old")]);
    let new = fixture.write(SESSION_B, &[user("b1", None, "new")]);
    let middle = fixture.write(SESSION_C, &[user("c1", None, "middle")]);
    fixture.touch(&old, 300);
    fixture.touch(&middle, 200);
    fixture.touch(&new, 100);
    let ids: Vec<String> = fixture.list().into_iter().map(|session| session.session_id).collect();
    assert_eq!(ids, [SESSION_B, SESSION_C, SESSION_A]);
    let limited = list_sessions(&fixture.root, &fixture.cwd, Some(2)).expect("list");
    assert_eq!(limited.len(), 2);
}

#[test]
fn messages_follow_the_parent_chain_of_the_latest_leaf() {
    let fixture = Fixture::new();
    let mut side = assistant("side", Some("u1"), "sidechain");
    side["isSidechain"] = json!(true);
    let mut meta = user("meta", Some("a1"), "meta");
    meta["isMeta"] = json!(true);
    let progress = json!({ "type": "progress", "uuid": "p1", "parentUuid": "a3", "sessionId": SESSION_A });
    fixture.write(
        SESSION_A,
        &[
            user("u1", None, "hello"),
            assistant("a1", Some("u1"), "hi"),
            assistant("abandoned", Some("u1"), "dropped branch"),
            side,
            meta,
            user("u2", Some("a1"), "again"),
            assistant("a3", Some("u2"), "done"),
            progress,
        ],
    );
    let messages = session_messages(&fixture.root, &fixture.cwd, SESSION_A).expect("messages");
    assert_eq!(uuids(&messages), ["u1", "a1", "u2", "a3"]);
    assert_eq!(messages[0]["type"], "user");
    assert_eq!(messages[0]["session_id"], SESSION_A);
    assert_eq!(messages[0]["parent_tool_use_id"], Value::Null);
    assert_eq!(messages[1]["message"]["content"][0]["text"], "hi");
}

#[test]
fn messages_of_unknown_or_invalid_sessions_are_empty() {
    let fixture = Fixture::new();
    assert!(session_messages(&fixture.root, &fixture.cwd, SESSION_A).expect("messages").is_empty());
    assert!(session_messages(&fixture.root, &fixture.cwd, "nope").expect("messages").is_empty());
}

#[test]
fn parallel_tool_results_on_a_sibling_branch_stay_with_their_assistant_message() {
    let fixture = Fixture::new();
    let call = |uuid: &str, parent: &str, tool: &str| json!({ "type": "assistant", "uuid": uuid, "parentUuid": parent, "message": { "id": "msg-1", "content": [{ "type": "tool_use", "id": tool, "name": "Read", "input": {} }] } });
    let result = |uuid: &str, parent: &str, tool: &str| json!({ "type": "user", "uuid": uuid, "parentUuid": parent, "message": { "content": [{ "type": "tool_result", "tool_use_id": tool, "content": "ok" }] } });
    fixture.write(SESSION_A, &[user("u1", None, "go"), call("c1", "u1", "t1"), call("c2", "c1", "t2"), result("r1", "c1", "t1"), result("r2", "c2", "t2"), assistant("a2", Some("r2"), "end")]);
    let messages = session_messages(&fixture.root, &fixture.cwd, SESSION_A).expect("messages");
    let ids = uuids(&messages);
    assert!(ids.contains(&"r1") && ids.contains(&"r2") && ids.contains(&"a2"), "{ids:?}");
    assert!(ids.iter().position(|id| *id == "r1") < ids.iter().position(|id| *id == "a2"));
}

#[test]
fn rename_appends_a_custom_title_that_list_then_shows() {
    let fixture = Fixture::new();
    let path = fixture.write(SESSION_A, &[user("a1", None, "hello")]);
    rename_session(&fixture.root, &fixture.cwd, SESSION_A, "  New name  ").expect("rename");
    let last = fs::read_to_string(path).expect("read").lines().last().expect("line").to_string();
    assert_eq!(last, r#"{"type":"custom-title","customTitle":"New name","sessionId":"11111111-1111-4111-8111-111111111111"}"#);
    assert_eq!(fixture.list()[0].title, "New name");
    assert!(rename_session(&fixture.root, &fixture.cwd, SESSION_A, "   ").is_err());
    assert_eq!(rename_session(&fixture.root, &fixture.cwd, SESSION_B, "x").expect_err("missing").kind(), io::ErrorKind::NotFound);
    assert_eq!(rename_session(&fixture.root, &fixture.cwd, "bad", "x").expect_err("invalid").kind(), io::ErrorKind::InvalidInput);
}

#[test]
fn delete_removes_the_transcript_and_its_sidecar_folder() {
    let fixture = Fixture::new();
    let path = fixture.write(SESSION_A, &[user("a1", None, "hello")]);
    let sidecar = fixture.folder().join(SESSION_A).join("subagents");
    fs::create_dir_all(&sidecar).expect("sidecar");
    fixture.write(SESSION_B, &[user("b1", None, "keep")]);
    delete_session(&fixture.root, &fixture.cwd, SESSION_A).expect("delete");
    assert!(!path.exists());
    assert!(!fixture.folder().join(SESSION_A).exists());
    assert_eq!(fixture.list().len(), 1);
    assert_eq!(delete_session(&fixture.root, &fixture.cwd, SESSION_A).expect_err("gone").kind(), io::ErrorKind::NotFound);
}

#[test]
fn fork_copies_the_conversation_under_new_ids_and_a_fork_title() {
    let fixture = Fixture::new();
    let progress = json!({ "type": "progress", "uuid": "p1", "parentUuid": "a1", "sessionId": SESSION_A });
    fixture.write(SESSION_A, &[user("u1", None, "hello there"), assistant("a1", Some("u1"), "hi"), progress, user("u2", Some("p1"), "again")]);
    let forked = fork_session(&fixture.root, &fixture.cwd, SESSION_A, None).expect("fork");
    assert!(is_session_id(&forked));
    assert_ne!(forked, SESSION_A);
    let original = session_messages(&fixture.root, &fixture.cwd, SESSION_A).expect("original");
    let copy = session_messages(&fixture.root, &fixture.cwd, &forked).expect("copy");
    assert_eq!(copy.len(), original.len());
    assert!(copy.iter().all(|message| message["session_id"] == forked.as_str()));
    let old_ids: HashSet<&str> = uuids(&original).into_iter().collect();
    assert!(uuids(&copy).iter().all(|id| !old_ids.contains(id)));
    let lines: Vec<Value> = fs::read_to_string(fixture.folder().join(format!("{forked}.jsonl"))).expect("read").lines().map(|line| serde_json::from_str(line).expect("json")).collect();
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[0]["forkedFrom"], json!({ "sessionId": SESSION_A, "messageUuid": "u1" }));
    assert_eq!(lines[2]["parentUuid"], lines[1]["uuid"]);
    assert_eq!(lines[3]["type"], "custom-title");
    assert_eq!(lines[3]["customTitle"], "hello there (fork)");
    let titles: Vec<String> = fixture.list().into_iter().map(|session| session.title).collect();
    assert!(titles.contains(&"hello there (fork)".to_string()), "{titles:?}");
}

#[test]
fn fork_up_to_a_message_keeps_the_conversation_through_it() {
    let fixture = Fixture::new();
    fixture.write(SESSION_A, &[user("u1", None, "first"), assistant("a1", Some("u1"), "one"), user("u2", Some("a1"), "second"), assistant("a2", Some("u2"), "two")]);
    let forked = fork_session(&fixture.root, &fixture.cwd, SESSION_A, Some("u2")).expect("fork");
    let copy = session_messages(&fixture.root, &fixture.cwd, &forked).expect("copy");
    assert_eq!(copy.len(), 3);
    assert_eq!(fork_session(&fixture.root, &fixture.cwd, SESSION_A, Some("missing")).expect_err("unknown message").kind(), io::ErrorKind::NotFound);
}

#[test]
#[ignore = "reads the real sessions of C:\\WORK\\CuciCode; run with --ignored"]
fn real_sessions_of_this_repository_are_listed() {
    let root = projects_root().expect("projects root");
    let sessions = list_sessions(&root, Path::new(r"C:\WORK\CuciCode"), None).expect("list");
    assert!(!sessions.is_empty());
}

#[test]
fn a_compaction_places_the_preserved_segment_after_its_anchor() {
    let fixture = Fixture::new();
    let boundary = json!({ "type": "system", "subtype": "compact_boundary", "uuid": "b1", "parentUuid": "a2", "compactMetadata": { "preservedSegment": { "headUuid": "a1", "tailUuid": "a2", "anchorUuid": "s1" } } });
    let mut summary = user("s1", Some("b1"), "summary of the earlier talk");
    summary["isCompactSummary"] = json!(true);
    fixture.write(SESSION_A, &[user("u1", None, "hello"), assistant("a1", Some("u1"), "kept one"), assistant("a2", Some("a1"), "kept two"), boundary, summary, user("u2", Some("s1"), "next")]);
    let messages = session_messages(&fixture.root, &fixture.cwd, SESSION_A).expect("messages");
    assert_eq!(uuids(&messages), ["s1", "a1", "a2", "u2"]);
}
