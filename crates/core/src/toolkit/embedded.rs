use serde_json::{json, Map, Value};

use super::model::{ItemKind, ItemScope, ToolkitItem};

pub struct Origin<'a> {
    pub scope: ItemScope,
    pub path: &'a str,
    pub relative_path: &'a str,
    pub plugin: Option<&'a str>,
    pub editable: bool,
}

fn hook_summary(handler: &Value) -> String {
    ["command", "url", "prompt", "tool"]
        .iter()
        .find_map(|key| handler.get(key).and_then(Value::as_str))
        .unwrap_or_default()
        .to_owned()
}

/// Reads the `hooks` object of a settings file or a plugin's `hooks.json`.
pub fn hooks(hooks: &Value, origin: &Origin) -> Vec<ToolkitItem> {
    let Some(events) = hooks.as_object() else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for (event, groups) in events {
        for (group_index, group) in groups.as_array().into_iter().flatten().enumerate() {
            let matcher = group.get("matcher").and_then(Value::as_str).filter(|matcher| !matcher.is_empty());
            for (handler_index, handler) in group.get("hooks").and_then(Value::as_array).into_iter().flatten().enumerate() {
                let handler_type = handler.get("type").and_then(Value::as_str).unwrap_or("command");
                let summary = hook_summary(handler);
                items.push(ToolkitItem {
                    id: format!("hook:{}#{event}/{group_index}/{handler_index}", origin.path),
                    kind: ItemKind::Hook,
                    scope: origin.scope,
                    name: matcher.map_or_else(|| event.clone(), |matcher| format!("{event} · {matcher}")),
                    description: Some(summary.clone()),
                    model: handler.get("model").and_then(Value::as_str).map(str::to_owned),
                    path: origin.path.to_owned(),
                    relative_path: origin.relative_path.to_owned(),
                    plugin: origin.plugin.map(str::to_owned),
                    frontmatter: Map::new(),
                    detail: Map::from_iter([
                        ("event".to_owned(), json!(event)),
                        ("matcher".to_owned(), json!(matcher)),
                        ("type".to_owned(), json!(handler_type)),
                        ("run".to_owned(), json!(summary)),
                        ("timeout".to_owned(), json!(handler.get("timeout"))),
                        ("groupIndex".to_owned(), json!(group_index)),
                        ("handlerIndex".to_owned(), json!(handler_index)),
                        ("handler".to_owned(), handler.clone()),
                    ]),
                    editable: origin.editable,
                    problem: None,
                    conflict: None,
                });
            }
        }
    }
    items
}

fn keys(value: Option<&Value>) -> Vec<String> {
    value.and_then(Value::as_object).map(|object| object.keys().cloned().collect()).unwrap_or_default()
}

/// Reads an `mcpServers` object. Environment and header values are never
/// returned, only their names, because they often hold secrets.
pub fn mcp_servers(servers: &Value, origin: &Origin) -> Vec<ToolkitItem> {
    let Some(servers) = servers.as_object() else {
        return Vec::new();
    };
    servers
        .iter()
        .map(|(name, config)| {
            let command = config.get("command").and_then(Value::as_str);
            let url = config.get("url").and_then(Value::as_str);
            let transport = config
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or(if url.is_some() && command.is_none() { "http" } else { "stdio" });
            let args: Vec<&str> = config.get("args").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
            let summary = match (command, url) {
                (Some(command), _) => format!("{command} {}", args.join(" ")).trim().to_owned(),
                (None, Some(url)) => url.to_owned(),
                (None, None) => String::new(),
            };
            ToolkitItem {
                id: format!("mcp:{}#{name}", origin.path),
                kind: ItemKind::Mcp,
                scope: origin.scope,
                name: name.clone(),
                description: Some(summary),
                model: None,
                path: origin.path.to_owned(),
                relative_path: origin.relative_path.to_owned(),
                plugin: origin.plugin.map(str::to_owned),
                frontmatter: Map::new(),
                detail: Map::from_iter([
                    ("transport".to_owned(), json!(transport)),
                    ("command".to_owned(), json!(command)),
                    ("args".to_owned(), json!(args)),
                    ("url".to_owned(), json!(url)),
                    ("envKeys".to_owned(), json!(keys(config.get("env")))),
                    ("headerKeys".to_owned(), json!(keys(config.get("headers")))),
                ]),
                editable: origin.editable,
                problem: None,
                conflict: None,
            }
        })
        .collect()
}

#[cfg(test)]
#[path = "../../tests/unit/toolkit/embedded.rs"]
mod tests;
