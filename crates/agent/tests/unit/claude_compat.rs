use super::*;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cucicode-compat-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn item(kind: ItemKind, scope: ItemScope, name: &str, path: &Path, plugin: Option<&str>) -> ToolkitItem {
    ToolkitItem {
        id: format!("{}:{}", kind.label(), path.display()),
        kind,
        scope,
        name: name.to_owned(),
        description: Some(format!("about {name}")),
        model: None,
        path: path.display().to_string(),
        relative_path: String::new(),
        plugin: plugin.map(str::to_owned),
        frontmatter: Map::new(),
        detail: Map::new(),
        editable: false,
        problem: None,
        conflict: None,
    }
}

fn no_environment(_: &str) -> Option<String> {
    None
}

fn locations<'a>(user_file: &'a Path, home: &'a Path, project: &'a Path, auto: Option<&'a Path>) -> MemoryLocations<'a> {
    MemoryLocations { user_file, home, project, auto_memory_dir: auto }
}

#[test]
fn memory_orders_user_then_ancestors_then_project_then_local() {
    let root = temp_dir("memory-order");
    let project = root.join("repo").join("app");
    fs::create_dir_all(project.join(".claude")).unwrap();
    fs::create_dir_all(root.join("repo").join(".git")).unwrap();
    fs::write(root.join("user.md"), "user rules").unwrap();
    fs::write(root.join("CLAUDE.md"), "above the git root").unwrap();
    fs::write(root.join("repo").join("CLAUDE.md"), "repo rules").unwrap();
    fs::write(project.join("CLAUDE.md"), "app rules").unwrap();
    fs::write(project.join(".claude").join("CLAUDE.md"), "app dot claude").unwrap();
    fs::write(project.join("CLAUDE.local.md"), "my notes").unwrap();
    let memory = compose_memory(&locations(&root.join("user.md"), &root, &project, None));
    let order: Vec<usize> = ["user rules", "repo rules", "app rules", "app dot claude", "my notes"].iter().map(|text| memory.find(text).unwrap()).collect();
    assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{memory}");
    assert!(!memory.contains("above the git root"));
    assert!(memory.contains("# Memory file: "));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn memory_is_empty_without_files() {
    let root = temp_dir("memory-empty");
    assert_eq!(compose_memory(&locations(&root.join("user.md"), &root, &root, None)), "");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn imports_are_inlined_relative_to_the_importing_file() {
    let root = temp_dir("imports");
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::write(root.join("docs").join("style.md"), "style text\nsee @more.md").unwrap();
    fs::write(root.join("docs").join("more.md"), "nested text").unwrap();
    fs::write(root.join("CLAUDE.md"), "intro\n@docs/style.md\nmail me@docs/style.md\n@missing.md stays").unwrap();
    let memory = compose_memory(&locations(&root.join("none.md"), &root, &root, None));
    assert!(memory.contains("style text\nsee nested text"), "{memory}");
    assert!(memory.contains("mail me@docs/style.md"));
    assert!(memory.contains("@missing.md stays"));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn imports_inside_code_fences_are_left_alone() {
    let root = temp_dir("fences");
    fs::write(root.join("other.md"), "other").unwrap();
    let text = "```\n@other.md\n```\n@other.md";
    let expanded = expand_imports_in(text, &root, &root, &root);
    assert_eq!(expanded, "```\n@other.md\n```\nother");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn import_depth_is_limited() {
    let root = temp_dir("depth");
    for level in 0..8 {
        fs::write(root.join(format!("l{level}.md")), format!("level{level} @l{}.md", level + 1)).unwrap();
    }
    let expanded = expand_imports_in("@l0.md", &root, &root, &root);
    assert!(expanded.contains("level4"), "{expanded}");
    assert!(!expanded.contains("level5"), "{expanded}");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn imports_of_agents_files_in_the_project_chain_are_dropped() {
    let root = temp_dir("agents-import");
    fs::write(root.join("AGENTS.md"), "opencode loads me").unwrap();
    let expanded = expand_imports_in("before @AGENTS.md after", &root, &root, &root);
    assert!(!expanded.contains("opencode loads me"));
    assert!(!expanded.contains("@AGENTS.md"));
    assert!(expanded.starts_with("before "));
    assert!(expanded.ends_with("after"));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn home_imports_resolve_against_home() {
    let root = temp_dir("home-import");
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    fs::write(home.join("shared.md"), "shared").unwrap();
    assert_eq!(expand_imports_in("@~/shared.md", &root, &home, &root), "shared");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn auto_memory_index_is_appended_and_capped() {
    let root = temp_dir("auto-memory");
    let auto = root.join("memory");
    fs::create_dir_all(&auto).unwrap();
    let lines: Vec<String> = (0..250).map(|number| format!("entry {number}")).collect();
    fs::write(auto.join("MEMORY.md"), lines.join("\n")).unwrap();
    let memory = compose_memory(&locations(&root.join("none.md"), &root, &root, Some(&auto)));
    assert!(memory.contains("persistent memory index"));
    assert!(memory.contains(&auto.display().to_string()));
    assert!(memory.contains("entry 199"));
    assert!(!memory.contains("entry 200"));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn agent_translation_denies_tools_it_does_not_list() {
    let root = temp_dir("agent");
    let file = root.join("reviewer.md");
    fs::write(&file, "---\nname: reviewer\ntools: Read, Grep\n---\nReview the diff.\n").unwrap();
    let (name, entry) = translate_agent(&item(ItemKind::Agent, ItemScope::Plugin, "tools:reviewer", &file, Some("tools"))).unwrap();
    assert_eq!(name, "tools/reviewer");
    assert_eq!(entry["system"], json!("Review the diff."));
    assert_eq!(entry["mode"], json!("all"));
    let actions: Vec<&str> = entry["permissions"].as_array().unwrap().iter().filter_map(|rule| rule["action"].as_str()).collect();
    assert_eq!(actions, ["edit", "shell", "webfetch"]);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn agent_with_all_listed_tools_gets_no_permissions() {
    let root = temp_dir("agent-open");
    let file = root.join("builder.md");
    fs::write(&file, "---\ntools:\n  - Edit\n  - Bash(git:*)\n  - WebFetch\n---\nBuild.").unwrap();
    let (name, entry) = translate_agent(&item(ItemKind::Agent, ItemScope::Project, "builder", &file, None)).unwrap();
    assert_eq!(name, "builder");
    assert!(entry.get("permissions").is_none());
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn agent_without_tools_list_gets_no_permissions() {
    let root = temp_dir("agent-no-tools");
    let file = root.join("any.md");
    fs::write(&file, "Do things.").unwrap();
    let (_, entry) = translate_agent(&item(ItemKind::Agent, ItemScope::User, "any", &file, None)).unwrap();
    assert!(entry.get("permissions").is_none());
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn command_translation_keeps_body_and_nested_names() {
    let root = temp_dir("command");
    let file = root.join("deploy.md");
    fs::write(&file, "---\ndescription: Deploy\n---\nDeploy $ARGUMENTS with !`git rev-parse HEAD`\n").unwrap();
    let (name, entry) = translate_command(&item(ItemKind::Command, ItemScope::Project, "ops:deploy", &file, None)).unwrap();
    assert_eq!(name, "ops/deploy");
    assert_eq!(entry["template"], json!("Deploy $ARGUMENTS with !`git rev-parse HEAD`"));
    let (plugin_name, _) = translate_command(&item(ItemKind::Command, ItemScope::Plugin, "tools:ops:deploy", &file, Some("tools"))).unwrap();
    assert_eq!(plugin_name, "tools/ops/deploy");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn output_style_translation_reads_frontmatter() {
    let root = temp_dir("style");
    let file = root.join("caveman.md");
    fs::write(&file, "---\nname: Caveman\nkeep-coding-instructions: true\n---\nFew words.").unwrap();
    let style = translate_output_style(&item(ItemKind::OutputStyle, ItemScope::Plugin, "Caveman", &file, Some("extras"))).unwrap();
    assert!(style.keep_coding_instructions);
    assert_eq!(style.prompt, "Few words.");
    assert_eq!(style.id(), "extras:Caveman");
    let instructions = style_instructions(&style);
    assert!(instructions.starts_with("# Output style: Caveman"));
    assert!(instructions.contains("Few words."));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn styles_are_found_by_id_or_name_case_insensitively() {
    let style = |name: &str, plugin: Option<&str>| OutputStyle { name: name.to_owned(), plugin: plugin.map(str::to_owned), description: None, prompt: String::new(), keep_coding_instructions: false };
    let styles = vec![style("Explanatory", None), style("ADHD Caveman", Some("cucicode-extras"))];
    assert_eq!(find_style(&styles, "cucicode-extras:adhd caveman").map(OutputStyle::id).as_deref(), Some("cucicode-extras:ADHD Caveman"));
    assert_eq!(find_style(&styles, "explanatory").map(|found| found.name.as_str()), Some("Explanatory"));
    assert!(find_style(&styles, "default").is_none());
    assert!(find_style(&styles, "unknown").is_none());
}

#[test]
fn variables_expand_with_defaults_and_plugin_root() {
    let lookup = |name: &str| (name == "TOKEN").then(|| "secret".to_owned());
    assert_eq!(expand_variables("a ${TOKEN} b ${MISSING:-fallback} c ${NONE} d", &lookup), "a secret b fallback c  d");
    assert_eq!(expand_variables("broken ${TOKEN", &lookup), "broken ${TOKEN");
}

#[test]
fn stdio_server_becomes_an_acp_entry() {
    let raw = json!({ "command": "${CLAUDE_PLUGIN_ROOT}/run", "args": ["--key", "${TOKEN:-none}"], "env": { "A": "1" } });
    let lookup = |name: &str| (name == "CLAUDE_PLUGIN_ROOT").then(|| "/plug".to_owned());
    let entry = mcp_entry("files", &raw, &lookup).unwrap();
    assert_eq!(entry, json!({ "name": "files", "command": "/plug/run", "args": ["--key", "none"], "env": [{ "name": "A", "value": "1" }] }));
}

#[test]
fn url_servers_keep_their_transport() {
    let sse = mcp_entry("live", &json!({ "type": "sse", "url": "https://x/sse", "headers": { "Authorization": "Bearer ${T:-t}" } }), &no_environment).unwrap();
    assert_eq!(sse, json!({ "type": "sse", "name": "live", "url": "https://x/sse", "headers": [{ "name": "Authorization", "value": "Bearer t" }] }));
    let http = mcp_entry("web", &json!({ "url": "https://x/mcp" }), &no_environment).unwrap();
    assert_eq!(http["type"], json!("http"));
    assert!(mcp_entry("empty", &json!({}), &no_environment).is_none());
}

#[test]
fn scan_translation_reads_servers_hooks_skills_and_skips_losers() {
    let root = temp_dir("scan");
    let plugin_root = root.join("plugin");
    fs::create_dir_all(plugin_root.join("skills")).unwrap();
    let project_mcp = root.join(".mcp.json");
    fs::write(&project_mcp, r#"{"mcpServers":{"alpha":{"command":"a"},"beta":{"command":"b"}}}"#).unwrap();
    let plugin_mcp = plugin_root.join(".mcp.json");
    fs::write(&plugin_mcp, r#"{"gamma":{"command":"${CLAUDE_PLUGIN_ROOT}/g"}}"#).unwrap();
    let agent_file = root.join("lost.md");
    fs::write(&agent_file, "Lost.").unwrap();
    let mut loser = item(ItemKind::Agent, ItemScope::User, "lost", &agent_file, None);
    loser.conflict = Some(cucicode_core::toolkit::model::Conflict { wins: false, winner_id: String::new(), reason: String::new(), other_ids: Vec::new() });
    let mut hook = item(ItemKind::Hook, ItemScope::Plugin, "PreToolUse", &plugin_root.join("hooks.json"), Some("tools"));
    hook.detail =
        Map::from_iter([("event".to_owned(), json!("PreToolUse")), ("matcher".to_owned(), json!("Bash")), ("handler".to_owned(), json!({ "type": "command", "command": "check.sh", "timeout": 5 }))]);
    let mut prompt_hook = hook.clone();
    prompt_hook.detail.insert("handler".to_owned(), json!({ "type": "prompt", "prompt": "no" }));
    let items = vec![
        loser,
        hook,
        prompt_hook,
        item(ItemKind::Mcp, ItemScope::Project, "alpha", &project_mcp, None),
        item(ItemKind::Mcp, ItemScope::Project, "beta", &project_mcp, None),
        item(ItemKind::Mcp, ItemScope::Plugin, "gamma", &plugin_mcp, Some("tools")),
    ];
    let plugins = vec![PluginInfo { id: "tools@m".into(), name: "tools".into(), marketplace: None, scope: "user".into(), version: None, path: plugin_root.display().to_string(), enabled: true }];
    let setup = translate_scan(&items, &plugins, &root, &["beta".to_owned()], &no_environment);
    assert!(setup.agents.is_empty());
    let names: Vec<&str> = setup.mcp_servers.iter().filter_map(|entry| entry["name"].as_str()).collect();
    assert_eq!(names, ["alpha", "tools-gamma"]);
    assert_eq!(setup.mcp_servers[1]["command"], json!(format!("{}/g", plugin_root.display())));
    assert_eq!(setup.skill_dirs, vec![plugin_root.join("skills")]);
    assert_eq!(setup.hooks.len(), 1);
    assert_eq!(setup.hooks[0].command, "check.sh");
    assert_eq!(setup.hooks[0].timeout_secs, Some(5));
    assert_eq!(setup.hooks[0].matcher.as_deref(), Some("Bash"));
    assert_eq!(setup.hooks[0].plugin_root, Some(plugin_root.clone()));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn local_scope_servers_come_from_the_project_entry() {
    let root = temp_dir("local-mcp");
    let state = root.join(".claude.json");
    let project = root.join("proj");
    let document = json!({ "projects": { project.display().to_string(): { "mcpServers": { "mine": { "command": "m" } } } } });
    fs::write(&state, document.to_string()).unwrap();
    let items = vec![item(ItemKind::Mcp, ItemScope::Local, "mine", &state, None)];
    let setup = translate_scan(&items, &[], &project, &[], &no_environment);
    assert_eq!(setup.mcp_servers.len(), 1);
    assert!(setup.problems.is_empty());
    fs::remove_dir_all(&root).unwrap();
}
