use std::collections::HashMap;
use std::path::Path;

use serde_json::Value;

use super::model::{AvailablePlugin, Marketplace, PluginInfo};
use crate::error::AppResult;
use crate::jsonfile::read_optional;

fn same_path(left: &str, right: &Path) -> bool {
    let normalize = |text: &str| text.replace('\\', "/").trim_end_matches('/').to_lowercase();
    normalize(left) == normalize(&right.to_string_lossy())
}

fn split_id(id: &str) -> (String, Option<String>) {
    match id.split_once('@') {
        Some((name, marketplace)) => (name.to_owned(), Some(marketplace.to_owned())),
        None => (id.to_owned(), None),
    }
}

/// Reads `installed_plugins.json`. Entries installed for another project are skipped.
pub fn installed(plugins_dir: &Path, project: Option<&Path>, enabled: &HashMap<String, bool>) -> AppResult<Vec<PluginInfo>> {
    let Some(document) = read_optional(&plugins_dir.join("installed_plugins.json"))? else {
        return Ok(Vec::new());
    };
    let Some(entries) = document.get("plugins").and_then(Value::as_object) else {
        return Ok(Vec::new());
    };
    let mut plugins = Vec::new();
    for (id, installs) in entries {
        let installs: Vec<&Value> = match installs {
            Value::Array(list) => list.iter().collect(),
            other => vec![other],
        };
        for install in installs {
            let Some(path) = install.get("installPath").and_then(Value::as_str) else {
                continue;
            };
            let for_other_project = install
                .get("projectPath")
                .and_then(Value::as_str)
                .is_some_and(|owner| project.is_none_or(|current| !same_path(owner, current)));
            if for_other_project {
                continue;
            }
            let (name, marketplace) = split_id(id);
            plugins.push(PluginInfo {
                id: id.clone(),
                name,
                marketplace,
                scope: install.get("scope").and_then(Value::as_str).unwrap_or("user").to_owned(),
                version: install.get("version").and_then(Value::as_str).map(str::to_owned),
                path: path.to_owned(),
                enabled: enabled.get(id).copied().unwrap_or(false),
            });
        }
    }
    plugins.sort_by(|left, right| left.id.cmp(&right.id));
    Ok(plugins)
}

fn available_plugins(marketplace_dir: &Path) -> Vec<AvailablePlugin> {
    let manifest = marketplace_dir.join(".claude-plugin").join("marketplace.json");
    let Ok(Some(document)) = read_optional(&manifest) else {
        return Vec::new();
    };
    document
        .get("plugins")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|plugin| {
            Some(AvailablePlugin {
                name: plugin.get("name")?.as_str()?.to_owned(),
                description: plugin.get("description").and_then(Value::as_str).map(str::to_owned),
            })
        })
        .collect()
}

pub fn marketplaces(plugins_dir: &Path) -> AppResult<Vec<Marketplace>> {
    let Some(Value::Object(known)) = read_optional(&plugins_dir.join("known_marketplaces.json"))? else {
        return Ok(Vec::new());
    };
    let mut list: Vec<Marketplace> = known
        .into_iter()
        .map(|(name, entry)| {
            let path = entry.get("installLocation").and_then(Value::as_str).unwrap_or_default().to_owned();
            Marketplace {
                plugins: available_plugins(Path::new(&path)),
                source: entry.get("source").cloned().unwrap_or(Value::Null),
                last_updated: entry.get("lastUpdated").and_then(Value::as_str).map(str::to_owned),
                name,
                path,
            }
        })
        .collect();
    list.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(list)
}

#[cfg(test)]
#[path = "../../tests/unit/toolkit/plugins.rs"]
mod tests;
