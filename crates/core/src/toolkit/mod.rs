mod conflicts;
pub mod edit;
mod embedded;
mod files;
pub mod validate;
pub mod frontmatter;
pub mod model;
mod plugins;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::error::AppResult;
use crate::jsonfile::read_optional;
use crate::paths::claude_user_state_file;
use crate::settings::claude::{load_sources, resolve, Scope, SettingsLocations};
use embedded::Origin;
use files::Root;
use model::{ItemScope, ToolkitItem, ToolkitScan};

fn display(path: &Path) -> String {
    path.display().to_string()
}

fn relative_to(path: &Path, base: &Path) -> String {
    path.strip_prefix(base).unwrap_or(path).to_string_lossy().replace('\\', "/")
}

fn item_scope(scope: Scope) -> ItemScope {
    match scope {
        Scope::Managed => ItemScope::Managed,
        Scope::Local => ItemScope::Local,
        Scope::Project => ItemScope::Project,
        Scope::User => ItemScope::User,
    }
}

fn same_project(key: &str, project: &Path) -> bool {
    let normalize = |text: &str| text.replace('\\', "/").trim_end_matches('/').to_lowercase();
    normalize(key) == normalize(&project.to_string_lossy())
}

fn mcp_from_file(file: &Path, scope: ItemScope, relative_path: &str, plugin: Option<&str>, pick: impl Fn(&Value) -> Option<&Value>) -> AppResult<Vec<ToolkitItem>> {
    let Some(document) = read_optional(file)? else {
        return Ok(Vec::new());
    };
    let path = display(file);
    let origin = Origin { scope, path: &path, relative_path, plugin, editable: !matches!(scope, ItemScope::Managed | ItemScope::Plugin) };
    Ok(pick(&document).map(|servers| embedded::mcp_servers(servers, &origin)).unwrap_or_default())
}

struct Locations {
    settings: SettingsLocations,
    user_state: PathBuf,
}

fn scan_locations(locations: &Locations, project: Option<&Path>) -> AppResult<ToolkitScan> {
    let Locations { settings, user_state } = locations;
    let (config, managed) = (&settings.config_dir, &settings.managed_dir);
    let mut items = Vec::new();

    items.extend(files::scan_root(&Root { dir: config, base: config, scope: ItemScope::User, plugin: None }));
    items.extend(files::memory_file(&config.join("CLAUDE.md"), config, ItemScope::User));
    let managed_claude = managed.join(".claude");
    items.extend(files::scan_root(&Root { dir: &managed_claude, base: managed, scope: ItemScope::Managed, plugin: None }));
    items.extend(files::memory_file(&managed.join("CLAUDE.md"), managed, ItemScope::Managed));
    if let Some(project) = project {
        let project_claude = project.join(".claude");
        items.extend(files::scan_root(&Root { dir: &project_claude, base: project, scope: ItemScope::Project, plugin: None }));
        items.extend(files::memory_file(&project.join("CLAUDE.md"), project, ItemScope::Project));
        items.extend(files::memory_file(&project_claude.join("CLAUDE.md"), project, ItemScope::Project));
        items.extend(files::memory_file(&project.join("CLAUDE.local.md"), project, ItemScope::Local));
    }

    let sources = load_sources(settings, project)?;
    for source in &sources {
        let Some(hooks) = source.value.get("hooks") else { continue };
        let scope = item_scope(source.scope);
        let base = match scope {
            ItemScope::User => config.as_path(),
            ItemScope::Managed => managed.as_path(),
            _ => project.unwrap_or(config),
        };
        let relative_path = relative_to(Path::new(&source.path), base);
        let origin = Origin { scope, path: &source.path, relative_path: &relative_path, plugin: None, editable: scope != ItemScope::Managed };
        items.extend(embedded::hooks(hooks, &origin));
    }

    items.extend(mcp_from_file(user_state, ItemScope::User, ".claude.json", None, |document| document.get("mcpServers"))?);
    items.extend(mcp_from_file(&managed.join("managed-mcp.json"), ItemScope::Managed, "managed-mcp.json", None, |document| document.get("mcpServers"))?);
    if let Some(project) = project {
        items.extend(mcp_from_file(user_state, ItemScope::Local, ".claude.json", None, |document| {
            document
                .get("projects")?
                .as_object()?
                .iter()
                .find(|(key, _)| same_project(key, project))
                .and_then(|(_, entry)| entry.get("mcpServers"))
        })?);
        items.extend(mcp_from_file(&project.join(".mcp.json"), ItemScope::Project, ".mcp.json", None, |document| document.get("mcpServers"))?);
    }

    let enabled: HashMap<String, bool> = resolve(&sources)
        .into_iter()
        .filter_map(|setting| Some((setting.key.strip_prefix("enabledPlugins.")?.to_owned(), setting.value.as_bool()?)))
        .collect();
    let plugins_dir = config.join("plugins");
    let installed = plugins::installed(&plugins_dir, project, &enabled)?;
    for plugin in installed.iter().filter(|plugin| plugin.enabled) {
        let root = PathBuf::from(&plugin.path);
        let name = plugin.name.as_str();
        items.extend(files::scan_root(&Root { dir: &root, base: &root, scope: ItemScope::Plugin, plugin: Some(name) }));
        let hooks_file = root.join("hooks").join("hooks.json");
        if let Some(document) = read_optional(&hooks_file)? {
            let path = display(&hooks_file);
            let origin = Origin { scope: ItemScope::Plugin, path: &path, relative_path: "hooks/hooks.json", plugin: Some(name), editable: false };
            items.extend(embedded::hooks(document.get("hooks").unwrap_or(&document), &origin));
        }
        items.extend(mcp_from_file(&root.join(".mcp.json"), ItemScope::Plugin, ".mcp.json", Some(name), |document| {
            Some(document.get("mcpServers").unwrap_or(document))
        })?);
    }

    conflicts::annotate(&mut items);
    items.sort_by(|left, right| (left.kind.label(), left.name.to_lowercase(), left.scope as u8).cmp(&(right.kind.label(), right.name.to_lowercase(), right.scope as u8)));
    Ok(ToolkitScan { items, plugins: installed, marketplaces: plugins::marketplaces(&plugins_dir)? })
}

pub fn system_roots(project: Option<PathBuf>) -> AppResult<edit::Roots> {
    let settings = SettingsLocations::system()?;
    Ok(edit::Roots { config: settings.config_dir, managed: settings.managed_dir, project })
}

/// The installed plugins Claude Code enables for a project (or for the user when no project is given).
pub fn enabled_plugins(project: Option<&Path>) -> AppResult<Vec<model::PluginInfo>> {
    let settings = SettingsLocations::system()?;
    let sources = load_sources(&settings, project)?;
    let enabled: HashMap<String, bool> = resolve(&sources)
        .into_iter()
        .filter_map(|setting| Some((setting.key.strip_prefix("enabledPlugins.")?.to_owned(), setting.value.as_bool()?)))
        .collect();
    Ok(plugins::installed(&settings.config_dir.join("plugins"), project, &enabled)?.into_iter().filter(|plugin| plugin.enabled).collect())
}

/// Lists everything Claude Code can load for a project (or globally when no project is given).
pub fn scan(project: Option<&Path>) -> AppResult<ToolkitScan> {
    let locations = Locations { settings: SettingsLocations::system()?, user_state: claude_user_state_file()? };
    scan_locations(&locations, project)
}

#[cfg(test)]
#[path = "../../tests/unit/toolkit/mod.rs"]
mod tests;
