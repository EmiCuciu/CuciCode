use cucicode_native::git_badge::{badge_for, read_badge, GitBadge, GIT_REFRESH_INTERVAL};
use cucicode_native::info::parse_models;
use cucicode_native::mcp::{connected_count, parse_mcp_servers, toggle_params, McpStatus};
use cucicode_native::pickers::{current_style, effort_levels, style_choices, BUILT_IN_STYLES, DEFAULT_EFFORTS};
use cucicode_native::rewind::{fork_params, message_id, parse_rewind, rewind_params};
use serde_json::json;

fn info() -> serde_json::Value {
    json!({
        "models": [
            { "value": "default", "displayName": "Default", "effortLevels": [] },
            { "value": "opus", "displayName": "Opus", "effortLevels": ["low", "high", "max"] }
        ],
        "outputStyle": "ADHD Caveman",
        "outputStyles": ["default", "Concise", "ADHD Caveman"],
        "mcpServers": [
            { "name": "github", "status": "connected" },
            { "name": "linear", "status": "needs-auth" },
            { "name": "broken", "status": "failed", "error": "spawn ENOENT" },
            { "name": "off", "status": "disabled" },
            { "name": "starting" }
        ]
    })
}

#[test]
fn the_effort_picker_offers_the_selected_models_levels_or_the_standard_ones() {
    let models = parse_models(&info());
    assert_eq!(effort_levels(&models, Some("opus")), ["low", "high", "max"]);
    assert_eq!(effort_levels(&models, Some("default")), DEFAULT_EFFORTS);
    assert_eq!(effort_levels(&models, None), DEFAULT_EFFORTS);
    assert_eq!(effort_levels(&models, Some("unknown")), DEFAULT_EFFORTS);
}

#[test]
fn the_style_picker_lists_the_sessions_styles_including_plugin_ones() {
    let info = info();
    assert_eq!(current_style(&info).as_deref(), Some("ADHD Caveman"));
    assert_eq!(style_choices(Some(&info), Some("ADHD Caveman")), ["default", "Concise", "ADHD Caveman"]);
    assert_eq!(style_choices(None, None), BUILT_IN_STYLES);
    assert_eq!(style_choices(None, Some("Mine")).last().map(String::as_str), Some("Mine"));
    assert_eq!(current_style(&json!({ "outputStyle": "" })), None);
}

#[test]
fn mcp_servers_are_read_with_their_status_and_errors() {
    let servers = parse_mcp_servers(&info());
    assert_eq!(servers.len(), 5);
    assert_eq!(servers[0].status, McpStatus::Connected);
    assert_eq!(servers[1].status, McpStatus::NeedsAuth);
    assert_eq!(servers[2].error.as_deref(), Some("spawn ENOENT"));
    assert!(!servers[3].status.is_on());
    assert_eq!(servers[4].status, McpStatus::Pending);
    assert_eq!(connected_count(&servers), 1);
    assert!(parse_mcp_servers(&json!({})).is_empty());
    assert_eq!(toggle_params("c1", "github", false), json!({ "chatId": "c1", "server": "github", "enabled": false }));
}

#[test]
fn rewind_answers_become_a_preview_and_the_right_sentences() {
    assert_eq!(message_id("abc:text"), "abc");
    assert_eq!(message_id("abc"), "abc");
    let preview = parse_rewind(&json!({ "canRewind": true, "filesChanged": ["a.rs", "b.rs"], "insertions": 4, "deletions": 1 }));
    assert!(preview.can_rewind);
    assert_eq!(preview.question(), "This restores 2 files to how they were when you sent this message (+4 -1 lines).");
    assert_eq!(preview.restored(), "Restored 2 files. The conversation itself was not rewound.");
    let refused = parse_rewind(&json!({ "canRewind": false, "error": "No checkpoint" }));
    assert!(!refused.can_rewind);
    assert_eq!(refused.refusal(), "No checkpoint");
    assert_eq!(parse_rewind(&json!({})).refusal(), "Nothing to rewind for this message.");
    assert_eq!(rewind_params("c1", "m1", true), json!({ "chatId": "c1", "messageId": "m1", "dryRun": true }));
    assert_eq!(fork_params("C:/w", "s1", "c1", "m1"), json!({ "cwd": "C:/w", "sessionId": "s1", "chatId": "c1", "upToMessageId": "m1" }));
}

#[test]
fn the_git_badge_names_the_branch_and_counts_changes() {
    assert_eq!(GitBadge { branch: "main".into(), changed: 0 }.changes_label(), "clean");
    assert_eq!(GitBadge { branch: "main".into(), changed: 1 }.changes_label(), "1 change");
    assert_eq!(GitBadge { branch: "main".into(), changed: 7 }.changes_label(), "7 changes");
    let tree = cucicode_core::git_ops::parse_working_tree("# branch.head feature/x\n? a.txt\n");
    assert_eq!(badge_for(&tree), GitBadge { branch: "feature/x".into(), changed: 1 });
    assert!(GIT_REFRESH_INTERVAL.as_secs() >= 5);
}

#[test]
fn a_folder_that_is_not_a_repository_has_no_badge() {
    let dir = std::env::temp_dir().join(format!("cucicode-native-no-repo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let inside_a_repository = std::process::Command::new("git").arg("-C").arg(&dir).args(["rev-parse", "--git-dir"]).output().is_ok_and(|output| output.status.success());
    if !inside_a_repository {
        assert_eq!(read_badge(&dir), None);
    }
    std::fs::remove_dir_all(dir).unwrap();
}
