//! Claude Code configuration translated for OpenCode chats.
//!
//! Discovery reads the project's Claude Code setup through `cucicode-core`; the
//! translation functions are pure over items, paths and strings.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use cucicode_core::paths::{claude_config_dir, encode_project_path};
use cucicode_core::settings::claude::resolve_for_project;
use cucicode_core::toolkit::frontmatter;
use cucicode_core::toolkit::model::{ItemKind, ItemScope, PluginInfo, ToolkitItem};
use cucicode_core::toolkit::scan;
use serde_json::{json, Map, Value};

use crate::claude_hooks::HookCommand;

const MAX_IMPORT_DEPTH: usize = 5;
const AUTO_MEMORY_MAX_LINES: usize = 200;
const MEMORY_FILE: &str = "CLAUDE.md";
const LOCAL_MEMORY_FILE: &str = "CLAUDE.local.md";
const CLAUDE_DIR: &str = ".claude";
const AGENTS_FILE: &str = "AGENTS.md";
const GIT_ENTRY: &str = ".git";
const PROJECTS_DIR: &str = "projects";
const AUTO_MEMORY_DIR: &str = "memory";
const AUTO_MEMORY_INDEX: &str = "MEMORY.md";
const SKILLS_DIR: &str = "skills";
const FENCE: &str = "```";
const HOME_PREFIX: &str = "~/";
const PLUGIN_ROOT_VAR: &str = "CLAUDE_PLUGIN_ROOT";
const DEFAULT_STYLE: &str = "default";
const OUTPUT_STYLE_SETTING: &str = "outputStyle";
const DISABLED_MCP_SETTING: &str = "disabledMcpjsonServers";
const EDIT_TOOLS: [&str; 4] = ["Edit", "Write", "MultiEdit", "NotebookEdit"];
const SHELL_TOOL: &str = "Bash";
const WEB_TOOL: &str = "WebFetch";
const COMMAND_HANDLER: &str = "command";
const SCOPE_PRIORITY: [ItemScope; 5] = [ItemScope::Local, ItemScope::Project, ItemScope::User, ItemScope::Plugin, ItemScope::Managed];

/// An output style Claude Code offers in this project.
#[derive(Debug, Clone, PartialEq)]
pub struct OutputStyle {
    /// The style's own name.
    pub name: String,
    /// The plugin that ships the style, if any.
    pub plugin: Option<String>,
    /// The one-line description from the style's frontmatter.
    pub description: Option<String>,
    /// The style's instructions.
    pub prompt: String,
    /// Whether Claude Code keeps its coding instructions with this style.
    pub keep_coding_instructions: bool,
}

impl OutputStyle {
    /// The value Claude Code stores in `outputStyle` for it: "plugin:name" for plugin styles, else the name.
    pub fn id(&self) -> String {
        match &self.plugin {
            Some(plugin) => format!("{plugin}:{}", self.name),
            None => self.name.clone(),
        }
    }
}

/// Claude Code's configuration for a project, in OpenCode's terms.
#[derive(Debug, Clone, Default)]
pub struct ClaudeSetup {
    /// The composed memory text (CLAUDE.md files, imports and the auto memory index).
    pub memory: String,
    /// The `skills` folders of enabled plugins.
    pub skill_dirs: Vec<PathBuf>,
    /// The value for OpenCode's `agents` config key.
    pub agents: Map<String, Value>,
    /// The value for OpenCode's `commands` config key.
    pub commands: Map<String, Value>,
    /// Entries for ACP `session/new` `mcpServers`.
    pub mcp_servers: Vec<Value>,
    /// Command hooks from settings and enabled plugins.
    pub hooks: Vec<HookCommand>,
    /// Every output style Claude Code offers in the project.
    pub output_styles: Vec<OutputStyle>,
    /// The resolved `outputStyle` setting of the project.
    pub default_output_style: Option<String>,
    /// Anything that could not be read, for logging.
    pub problems: Vec<String>,
}

/// Where the memory files are looked up.
pub struct MemoryLocations<'a> {
    /// The user's `CLAUDE.md` inside the Claude config folder.
    pub user_file: &'a Path,
    /// The user's home folder, the meaning of `~/` in imports.
    pub home: &'a Path,
    /// The project folder.
    pub project: &'a Path,
    /// Claude Code's auto memory folder for the project.
    pub auto_memory_dir: Option<&'a Path>,
}

struct ImportContext<'a> {
    home: &'a Path,
    project: &'a Path,
}

enum Import {
    Keep,
    Drop,
    Inline(String),
}

fn read_text(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().map(|text| text.trim_start_matches('\u{feff}').to_owned())
}

fn is_loaded_by_opencode(file: &Path, project: &Path) -> bool {
    let named = file.file_name().is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case(AGENTS_FILE));
    named && file.parent().is_some_and(|dir| project.starts_with(dir))
}

fn resolve_import(raw: &str, base_dir: &Path, home: &Path) -> Option<PathBuf> {
    let path = match raw.strip_prefix(HOME_PREFIX) {
        Some(rest) => home.join(rest),
        None => {
            let path = Path::new(raw);
            if path.is_absolute() {
                path.to_path_buf()
            } else {
                base_dir.join(path)
            }
        }
    };
    path.is_file().then_some(path)
}

fn import_for(token: &str, base_dir: &Path, context: &ImportContext, depth: usize) -> Import {
    let Some(raw) = token.strip_prefix('@').filter(|raw| !raw.is_empty()) else {
        return Import::Keep;
    };
    let Some(file) = resolve_import(raw, base_dir, context.home) else {
        return Import::Keep;
    };
    if is_loaded_by_opencode(&file, context.project) {
        return Import::Drop;
    }
    let Some(text) = read_text(&file) else {
        return Import::Keep;
    };
    let directory = file.parent().unwrap_or(base_dir);
    Import::Inline(expand_imports(text.trim_end(), directory, context, depth + 1))
}

fn expand_line(line: &str, base_dir: &Path, context: &ImportContext, depth: usize) -> String {
    let mut expanded = String::new();
    for piece in line.split_inclusive(char::is_whitespace) {
        let token = piece.trim_end();
        let suffix = &piece[token.len()..];
        match import_for(token, base_dir, context, depth) {
            Import::Keep => expanded.push_str(piece),
            Import::Drop => expanded.push_str(suffix),
            Import::Inline(text) => {
                expanded.push_str(&text);
                expanded.push_str(suffix);
            }
        }
    }
    expanded
}

/// Inlines `@path` imports of a memory file, to a depth of five, leaving code fences and unreadable imports as they are.
pub fn expand_imports_in(text: &str, base_dir: &Path, home: &Path, project: &Path) -> String {
    expand_imports(text, base_dir, &ImportContext { home, project }, 0)
}

fn expand_imports(text: &str, base_dir: &Path, context: &ImportContext, depth: usize) -> String {
    if depth >= MAX_IMPORT_DEPTH {
        return text.to_owned();
    }
    let mut in_fence = false;
    let mut lines = Vec::new();
    for line in text.lines() {
        if line.trim_start().starts_with(FENCE) {
            in_fence = !in_fence;
            lines.push(line.to_owned());
        } else if in_fence {
            lines.push(line.to_owned());
        } else {
            lines.push(expand_line(line, base_dir, context, depth));
        }
    }
    lines.join("\n")
}

fn project_chain(project: &Path) -> Vec<PathBuf> {
    let mut chain = Vec::new();
    for directory in project.ancestors() {
        chain.push(directory.to_path_buf());
        if directory.join(GIT_ENTRY).exists() {
            break;
        }
    }
    chain.reverse();
    chain
}

fn memory_candidates(locations: &MemoryLocations) -> Vec<PathBuf> {
    let mut candidates = vec![locations.user_file.to_path_buf()];
    for directory in project_chain(locations.project) {
        candidates.push(directory.join(MEMORY_FILE));
        candidates.push(directory.join(CLAUDE_DIR).join(MEMORY_FILE));
    }
    candidates.push(locations.project.join(LOCAL_MEMORY_FILE));
    candidates
}

fn auto_memory_section(directory: &Path) -> Option<String> {
    let text = read_text(&directory.join(AUTO_MEMORY_INDEX))?;
    let index: Vec<&str> = text.lines().take(AUTO_MEMORY_MAX_LINES).collect();
    if index.iter().all(|line| line.trim().is_empty()) {
        return None;
    }
    Some(format!("# Persistent memory index\n\nThis is the persistent memory index. The memory files it lists sit in the folder {}.\n\n{}", directory.display(), index.join("\n")))
}

/// Composes the memory text Claude Code would load for the project.
pub fn compose_memory(locations: &MemoryLocations) -> String {
    let context = ImportContext { home: locations.home, project: locations.project };
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut sections = Vec::new();
    for file in memory_candidates(locations) {
        if seen.contains(&file) {
            continue;
        }
        let Some(text) = read_text(&file) else { continue };
        seen.push(file.clone());
        let expanded = expand_imports(&text, file.parent().unwrap_or(locations.project), &context, 0);
        if expanded.trim().is_empty() {
            continue;
        }
        sections.push(format!("# Memory file: {}\n\n{}", file.display(), expanded.trim()));
    }
    sections.extend(locations.auto_memory_dir.and_then(auto_memory_section));
    sections.join("\n\n")
}

fn opencode_name(item: &ToolkitItem) -> String {
    let local = match &item.plugin {
        Some(plugin) => item.name.strip_prefix(&format!("{plugin}:")).unwrap_or(&item.name),
        None => &item.name,
    };
    let local = local.replace(':', "/");
    match &item.plugin {
        Some(plugin) => format!("{plugin}/{local}"),
        None => local,
    }
}

fn usable(item: &ToolkitItem) -> bool {
    item.problem.is_none() && item.conflict.as_ref().is_none_or(|conflict| conflict.wins)
}

fn read_document(item: &ToolkitItem) -> Option<frontmatter::Document> {
    let text = read_text(Path::new(&item.path))?;
    Some(frontmatter::parse(&text))
}

fn tool_names(frontmatter: &Map<String, Value>) -> Option<Vec<String>> {
    let names: Vec<String> = match frontmatter.get("tools")? {
        Value::String(text) => text.split(',').map(str::to_owned).collect(),
        Value::Array(entries) => entries.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
        _ => return None,
    };
    Some(names.into_iter().map(|name| name.trim().split('(').next().unwrap_or_default().trim().to_owned()).filter(|name| !name.is_empty()).collect())
}

fn deny_rule(action: &str) -> Value {
    json!({ "action": action, "resource": "*", "effect": "deny" })
}

fn permissions_for(tools: &[String]) -> Vec<Value> {
    let allows = |wanted: &str| tools.iter().any(|tool| tool.eq_ignore_ascii_case(wanted));
    let mut rules = Vec::new();
    if !EDIT_TOOLS.iter().any(|tool| allows(tool)) {
        rules.push(deny_rule("edit"));
    }
    if !allows(SHELL_TOOL) {
        rules.push(deny_rule("shell"));
    }
    if !allows(WEB_TOOL) {
        rules.push(deny_rule("webfetch"));
    }
    rules
}

/// Translates an agent item into an OpenCode agent entry.
pub fn translate_agent(item: &ToolkitItem) -> Option<(String, Value)> {
    let document = read_document(item)?;
    let mut entry = json!({
        "description": item.description.clone().unwrap_or_else(|| item.name.clone()),
        "mode": "all",
        "system": document.body.trim(),
    });
    if let Some(tools) = tool_names(&document.frontmatter) {
        let rules = permissions_for(&tools);
        if !rules.is_empty() {
            entry["permissions"] = Value::Array(rules);
        }
    }
    Some((opencode_name(item), entry))
}

/// Translates a command item into an OpenCode command entry.
pub fn translate_command(item: &ToolkitItem) -> Option<(String, Value)> {
    let document = read_document(item)?;
    let mut entry = json!({ "template": document.body.trim() });
    if let Some(description) = &item.description {
        entry["description"] = json!(description);
    }
    Some((opencode_name(item), entry))
}

/// Translates an output style item.
pub fn translate_output_style(item: &ToolkitItem) -> Option<OutputStyle> {
    let document = read_document(item)?;
    let keep = match document.frontmatter.get("keep-coding-instructions") {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(text)) => text.trim().eq_ignore_ascii_case("true"),
        _ => false,
    };
    Some(OutputStyle { name: item.name.clone(), plugin: item.plugin.clone(), description: item.description.clone(), prompt: document.body.trim().to_owned(), keep_coding_instructions: keep })
}

/// Expands `${VAR}` and `${VAR:-default}` with `lookup`; an unset variable without a default becomes empty.
pub fn expand_variables(text: &str, lookup: &dyn Fn(&str) -> Option<String>) -> String {
    let mut expanded = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        let Some(length) = rest[start..].find('}') else { break };
        let inner = &rest[start + 2..start + length];
        let (name, default) = match inner.split_once(":-") {
            Some((name, default)) => (name, Some(default)),
            None => (inner, None),
        };
        expanded.push_str(&rest[..start]);
        expanded.push_str(&lookup(name).or_else(|| default.map(str::to_owned)).unwrap_or_default());
        rest = &rest[start + length + 1..];
    }
    expanded.push_str(rest);
    expanded
}

fn pairs(object: Option<&Value>, lookup: &dyn Fn(&str) -> Option<String>) -> Vec<Value> {
    object
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .map(|(name, value)| {
            let text = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
            json!({ "name": name, "value": expand_variables(&text, lookup) })
        })
        .collect()
}

/// Translates one raw Claude `mcpServers` entry into an ACP `mcpServers` entry.
pub fn mcp_entry(name: &str, raw: &Value, lookup: &dyn Fn(&str) -> Option<String>) -> Option<Value> {
    let command = raw.get("command").and_then(Value::as_str);
    let url = raw.get("url").and_then(Value::as_str);
    let declared = raw.get("type").and_then(Value::as_str);
    if let (Some(url), None) = (url, command) {
        let transport = if declared == Some("sse") { "sse" } else { "http" };
        return Some(json!({ "type": transport, "name": name, "url": expand_variables(url, lookup), "headers": pairs(raw.get("headers"), lookup) }));
    }
    let command = command?;
    let args: Vec<String> = raw.get("args").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(|argument| expand_variables(argument, lookup)).collect();
    Some(json!({ "name": name, "command": expand_variables(command, lookup), "args": args, "env": pairs(raw.get("env"), lookup) }))
}

fn same_project(key: &str, project: &Path) -> bool {
    let normalize = |text: &str| text.replace('\\', "/").trim_end_matches('/').to_lowercase();
    normalize(key) == normalize(&project.to_string_lossy())
}

fn raw_server(document: &Value, item: &ToolkitItem, project: &Path) -> Option<Value> {
    let servers = if item.scope == ItemScope::Local {
        document.get("projects")?.as_object()?.iter().find(|(key, _)| same_project(key, project)).and_then(|(_, entry)| entry.get("mcpServers"))?
    } else {
        match document.get("mcpServers") {
            Some(servers) => servers,
            None if item.plugin.is_some() => document,
            None => return None,
        }
    };
    servers.get(&item.name).cloned()
}

fn scope_rank(scope: ItemScope) -> usize {
    SCOPE_PRIORITY.iter().position(|candidate| *candidate == scope).unwrap_or(SCOPE_PRIORITY.len())
}

fn mcp_servers_for(
    items: &[ToolkitItem],
    plugin_roots: &HashMap<String, PathBuf>,
    project: &Path,
    disabled: &[String],
    lookup: &dyn Fn(&str) -> Option<String>,
    problems: &mut Vec<String>,
) -> Vec<Value> {
    let mut candidates: Vec<&ToolkitItem> =
        items.iter().filter(|item| item.kind == ItemKind::Mcp && usable(item)).filter(|item| !(item.scope == ItemScope::Project && disabled.contains(&item.name))).collect();
    candidates.sort_by_key(|item| scope_rank(item.scope));
    let mut documents: HashMap<&str, Option<Value>> = HashMap::new();
    let mut taken: Vec<String> = Vec::new();
    let mut entries = Vec::new();
    for item in candidates {
        let document = documents.entry(item.path.as_str()).or_insert_with(|| fs::read_to_string(&item.path).ok().and_then(|text| serde_json::from_str(&text).ok()));
        let Some(raw) = document.as_ref().and_then(|document| raw_server(document, item, project)) else {
            problems.push(format!("mcp server {} could not be read from {}", item.name, item.path));
            continue;
        };
        let plugin_root = item.plugin.as_ref().and_then(|plugin| plugin_roots.get(plugin));
        let scoped = |name: &str| match (name == PLUGIN_ROOT_VAR, plugin_root) {
            (true, Some(root)) => Some(root.display().to_string()),
            _ => lookup(name),
        };
        let name = item.plugin.as_ref().map_or_else(|| item.name.clone(), |plugin| format!("{plugin}-{}", item.name));
        if taken.contains(&name) {
            continue;
        }
        match mcp_entry(&name, &raw, &scoped) {
            Some(entry) => {
                taken.push(name);
                entries.push(entry);
            }
            None => problems.push(format!("mcp server {} in {} has neither a command nor a url", item.name, item.path)),
        }
    }
    entries
}

fn hooks_for(items: &[ToolkitItem], plugin_roots: &HashMap<String, PathBuf>) -> Vec<HookCommand> {
    items
        .iter()
        .filter(|item| item.kind == ItemKind::Hook && usable(item))
        .filter_map(|item| {
            let handler = item.detail.get("handler")?;
            if handler.get("type").and_then(Value::as_str).unwrap_or(COMMAND_HANDLER) != COMMAND_HANDLER {
                return None;
            }
            let command = handler.get("command").and_then(Value::as_str)?.to_owned();
            Some(HookCommand {
                event: item.detail.get("event").and_then(Value::as_str)?.to_owned(),
                matcher: item.detail.get("matcher").and_then(Value::as_str).map(str::to_owned),
                command,
                timeout_secs: handler.get("timeout").and_then(Value::as_u64),
                plugin_root: item.plugin.as_ref().and_then(|plugin| plugin_roots.get(plugin)).cloned(),
                source: item.path.clone(),
            })
        })
        .collect()
}

/// Translates a scan into everything except memory and the default output style.
pub fn translate_scan(items: &[ToolkitItem], plugins: &[PluginInfo], project: &Path, disabled_mcp: &[String], lookup: &dyn Fn(&str) -> Option<String>) -> ClaudeSetup {
    let mut setup = ClaudeSetup::default();
    let enabled: Vec<&PluginInfo> = plugins.iter().filter(|plugin| plugin.enabled).collect();
    let plugin_roots: HashMap<String, PathBuf> = enabled.iter().map(|plugin| (plugin.name.clone(), PathBuf::from(&plugin.path))).collect();
    setup.skill_dirs = enabled.iter().map(|plugin| PathBuf::from(&plugin.path).join(SKILLS_DIR)).filter(|directory| directory.is_dir()).collect();
    for item in items.iter().filter(|item| usable(item)) {
        match item.kind {
            ItemKind::Agent => match translate_agent(item) {
                Some((name, entry)) => {
                    setup.agents.insert(name, entry);
                }
                None => setup.problems.push(format!("agent {} could not be read from {}", item.name, item.path)),
            },
            ItemKind::Command => match translate_command(item) {
                Some((name, entry)) => {
                    setup.commands.insert(name, entry);
                }
                None => setup.problems.push(format!("command {} could not be read from {}", item.name, item.path)),
            },
            ItemKind::OutputStyle => match translate_output_style(item) {
                Some(style) => setup.output_styles.push(style),
                None => setup.problems.push(format!("output style {} could not be read from {}", item.name, item.path)),
            },
            _ => {}
        }
    }
    setup.mcp_servers = mcp_servers_for(items, &plugin_roots, project, disabled_mcp, lookup, &mut setup.problems);
    setup.hooks = hooks_for(items, &plugin_roots);
    setup
}

/// Reads the project's Claude Code configuration from the real system; never fails (problems go to `problems`).
/// `${VAR}` in MCP servers is read from `env` first, such as the team plugin's keys, then from the process.
pub fn load_setup(project: &Path, env: &HashMap<String, String>) -> ClaudeSetup {
    let mut problems = Vec::new();
    let environment = |name: &str| env.get(name).cloned().or_else(|| std::env::var(name).ok());
    let mut setup = match scan(Some(project)) {
        Ok(found) => {
            let settings = resolve_for_project(Some(project)).unwrap_or_else(|error| {
                problems.push(format!("settings could not be read: {error}"));
                Vec::new()
            });
            let disabled: Vec<String> = settings
                .iter()
                .find(|setting| setting.key == DISABLED_MCP_SETTING)
                .and_then(|setting| setting.value.as_array().cloned())
                .into_iter()
                .flatten()
                .filter_map(|value| value.as_str().map(str::to_owned))
                .collect();
            let mut setup = translate_scan(&found.items, &found.plugins, project, &disabled, &environment);
            setup.default_output_style =
                settings.iter().find(|setting| setting.key == OUTPUT_STYLE_SETTING).and_then(|setting| setting.value.as_str()).map(str::to_owned).filter(|value| !value.is_empty());
            setup
        }
        Err(error) => {
            problems.push(format!("the Claude Code configuration could not be scanned: {error}"));
            ClaudeSetup::default()
        }
    };
    setup.problems.extend(problems);
    match (claude_config_dir(), dirs::home_dir()) {
        (Ok(config), Some(home)) => {
            let auto_memory_dir = config.join(PROJECTS_DIR).join(encode_project_path(project)).join(AUTO_MEMORY_DIR);
            let user_file = config.join(MEMORY_FILE);
            setup.memory = compose_memory(&MemoryLocations { user_file: &user_file, home: &home, project, auto_memory_dir: Some(&auto_memory_dir) });
        }
        _ => setup.problems.push("the home or Claude config folder could not be determined, memory was not loaded".to_owned()),
    }
    setup
}

/// The instruction text that makes OpenCode answer in `style`.
pub fn style_instructions(style: &OutputStyle) -> String {
    format!("# Output style: {}\n\n{}\n\nThis style shapes your replies to the user only, not code, commit messages or file contents.", style.name, style.prompt.trim())
}

/// Finds a style by the value stored in `outputStyle` ("plugin:name" or "name", case-insensitive); "default" or unknown gives None.
pub fn find_style<'a>(styles: &'a [OutputStyle], wanted: &str) -> Option<&'a OutputStyle> {
    let wanted = wanted.trim();
    if wanted.eq_ignore_ascii_case(DEFAULT_STYLE) {
        return None;
    }
    styles.iter().find(|style| style.id().eq_ignore_ascii_case(wanted)).or_else(|| styles.iter().find(|style| style.name.eq_ignore_ascii_case(wanted)))
}

#[cfg(test)]
#[path = "../tests/unit/claude_compat.rs"]
mod tests;
