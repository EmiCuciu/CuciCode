//! Which variables a plugin context may set for the processes and sessions a pipeline starts.

use std::collections::BTreeMap;

use crate::manifest::reserved_env;

const PATH_NAME: &str = "PATH";

/// The plugin context's variables without reserved names; PATH stays, because the core puts its python3 shim there.
pub fn allowed_plugin_env(env: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    env.iter().filter(|(name, _)| name.eq_ignore_ascii_case(PATH_NAME) || !reserved_env(&name.to_uppercase())).map(|(name, value)| (name.clone(), value.clone())).collect()
}

#[cfg(test)]
#[path = "../tests/unit/reserved_env.rs"]
mod tests;
