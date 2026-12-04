use serde_json::{Map, Number, Value};
use yaml_rust2::{Yaml, YamlLoader};

#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pub frontmatter: Map<String, Value>,
    pub body: String,
    pub error: Option<String>,
}

pub fn yaml_to_json(yaml: &Yaml) -> Value {
    match yaml {
        Yaml::Real(text) => text
            .parse::<f64>()
            .ok()
            .and_then(Number::from_f64)
            .map_or_else(|| Value::String(text.clone()), Value::Number),
        Yaml::Integer(number) => Value::Number((*number).into()),
        Yaml::String(text) => Value::String(text.clone()),
        Yaml::Boolean(flag) => Value::Bool(*flag),
        Yaml::Array(items) => Value::Array(items.iter().map(yaml_to_json).collect()),
        Yaml::Hash(entries) => Value::Object(
            entries
                .iter()
                .map(|(key, value)| (key_text(key), yaml_to_json(value)))
                .collect(),
        ),
        _ => Value::Null,
    }
}

fn key_text(key: &Yaml) -> String {
    match yaml_to_json(key) {
        Value::String(text) => text,
        other => other.to_string(),
    }
}

/// Splits a markdown file into YAML frontmatter and body. A file without
/// frontmatter is valid; malformed frontmatter is reported in `error`.
pub fn parse(text: &str) -> Document {
    let text = text.trim_start_matches('\u{feff}');
    let no_frontmatter = |error| Document { frontmatter: Map::new(), body: text.to_owned(), error };
    let Some(rest) = text.strip_prefix("---") else {
        return no_frontmatter(None);
    };
    let Some(rest) = rest.strip_prefix("\r\n").or_else(|| rest.strip_prefix('\n')) else {
        return no_frontmatter(None);
    };
    let mut yaml_end = None;
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == "---" {
            yaml_end = Some((offset, offset + line.len()));
            break;
        }
        offset += line.len();
    }
    let Some((yaml_end, body_start)) = yaml_end else {
        return no_frontmatter(Some("frontmatter is not closed with a --- line".into()));
    };
    let body = rest[body_start..].to_owned();
    match YamlLoader::load_from_str(&rest[..yaml_end]) {
        Ok(documents) => match documents.first().map(yaml_to_json) {
            Some(Value::Object(frontmatter)) => Document { frontmatter, body, error: None },
            None | Some(Value::Null) => Document { frontmatter: Map::new(), body, error: None },
            Some(_) => Document {
                frontmatter: Map::new(),
                body,
                error: Some("frontmatter must be a list of key: value pairs".into()),
            },
        },
        Err(error) => Document { frontmatter: Map::new(), body, error: Some(format!("invalid YAML: {error}")) },
    }
}

#[cfg(test)]
#[path = "../../tests/unit/toolkit/frontmatter.rs"]
mod tests;
