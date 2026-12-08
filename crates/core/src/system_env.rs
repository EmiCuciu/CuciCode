use std::collections::HashMap;

/// One saved variable: its name as stored, its value, and whether `%NAME%` references must be expanded.
#[derive(Debug, Clone, PartialEq)]
pub struct Saved {
    pub name: String,
    pub value: String,
    pub expand: bool,
}

/// cmd.exe ignores a PATH longer than 8191 characters, so every command run through it would fail.
const MAX_PATH_CHARS: usize = 8000;

fn path_key(name: &str) -> bool {
    name.eq_ignore_ascii_case("PATH")
}

/// Replaces `%NAME%` with values already known, case-insensitively, leaving unknown references as they are.
pub fn expand(value: &str, known: &HashMap<String, (String, String)>) -> String {
    let mut output = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find('%') {
        output.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) if end > 0 => {
                let name = &after[..end];
                match known.get(&name.to_uppercase()) {
                    Some((_, resolved)) => output.push_str(resolved),
                    None => output.push_str(&rest[start..start + end + 2]),
                }
                rest = &after[end + 1..];
            }
            _ => {
                output.push('%');
                rest = after;
            }
        }
    }
    output.push_str(rest);
    output
}

fn split_path(value: &str) -> Vec<String> {
    value.split(';').map(str::trim).filter(|entry| !entry.is_empty()).map(str::to_owned).collect()
}

/// The environment a newly started Windows program would get, built the way Explorer builds it:
/// inherited variables, then saved machine variables, then saved user variables on top. PATH is the
/// machine entries, then the user entries, then any inherited entries not already present.
pub fn merge(inherited: &[(String, String)], machine: &[Saved], user: &[Saved]) -> Vec<(String, String)> {
    let mut known: HashMap<String, (String, String)> = inherited.iter().map(|(name, value)| (name.to_uppercase(), (name.clone(), value.clone()))).collect();
    let inherited_path = known.get("PATH").map(|(_, value)| value.clone()).unwrap_or_default();
    let mut saved_path: Vec<String> = Vec::new();
    for layer in [machine, user] {
        for saved in layer.iter().filter(|saved| !path_key(&saved.name)) {
            let value = if saved.expand { expand(&saved.value, &known) } else { saved.value.clone() };
            known.insert(saved.name.to_uppercase(), (saved.name.clone(), value));
        }
    }
    for layer in [machine, user] {
        for saved in layer.iter().filter(|saved| path_key(&saved.name)) {
            let value = if saved.expand { expand(&saved.value, &known) } else { saved.value.clone() };
            saved_path.extend(split_path(&value));
        }
    }
    if !saved_path.is_empty() {
        let mut entries: Vec<String> = Vec::new();
        let mut length = 0;
        let saved_count = saved_path.len();
        for (index, entry) in saved_path.into_iter().chain(split_path(&inherited_path)).enumerate() {
            let inherited = index >= saved_count;
            if entries.iter().any(|existing| existing.eq_ignore_ascii_case(&entry)) || (inherited && length + entry.len() + 1 > MAX_PATH_CHARS) {
                continue;
            }
            length += entry.len() + 1;
            entries.push(entry);
        }
        let name = known.get("PATH").map_or_else(|| "Path".to_owned(), |(name, _)| name.clone());
        known.insert("PATH".into(), (name, entries.join(";")));
    }
    let mut merged: Vec<(String, String)> = known.into_values().collect();
    merged.sort();
    merged
}

#[cfg(windows)]
fn saved(hive: winreg::HKEY, key: &str) -> Vec<Saved> {
    use winreg::enums::REG_EXPAND_SZ;
    use winreg::types::FromRegValue;
    let Ok(key) = winreg::RegKey::predef(hive).open_subkey(key) else {
        return Vec::new();
    };
    key.enum_values().filter_map(Result::ok).filter_map(|(name, raw)| String::from_reg_value(&raw).ok().map(|value| Saved { name, value, expand: raw.vtype == REG_EXPAND_SZ })).collect()
}

/// The current environment for child processes. On Windows the saved user and machine variables are
/// read again on every call, so a PATH or JAVA_HOME fixed after CuciCode started applies to the next
/// session, check or terminal without a restart, and a stale value inherited from the launching
/// terminal (for example an editor's JAVA_HOME) is replaced by the saved one.
pub fn current() -> Vec<(String, String)> {
    let inherited: Vec<(String, String)> = std::env::vars().collect();
    #[cfg(windows)]
    {
        use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
        let machine = saved(HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment");
        let user = saved(HKEY_CURRENT_USER, "Environment");
        merge(&inherited, &machine, &user)
    }
    #[cfg(not(windows))]
    {
        inherited
    }
}

const SHELL_PATH_MARKER: &str = "__CUCICODE_PATH__";
#[cfg(target_os = "macos")]
const DEFAULT_LOGIN_SHELL: &str = "/bin/zsh";

/// The text a shell printed between two markers, so lines its startup files print are ignored.
pub fn between_markers(output: &str) -> Option<&str> {
    let start = output.find(SHELL_PATH_MARKER)? + SHELL_PATH_MARKER.len();
    let end = output[start..].find(SHELL_PATH_MARKER)?;
    Some(output[start..start + end].trim()).filter(|path| !path.is_empty())
}

/// An app opened from the Finder or the Dock gets only the system PATH, so `claude`, `git`, `gh` and
/// `node` installed through Homebrew or into `~/.local/bin` are not found. On macOS this adopts the
/// PATH the user's login shell sets up; elsewhere it does nothing. Call it once at startup, before
/// any thread starts; on failure the inherited PATH stays and the reason is returned.
pub fn adopt_login_shell_path() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| DEFAULT_LOGIN_SHELL.to_owned());
        let script = format!("printf '{SHELL_PATH_MARKER}%s{SHELL_PATH_MARKER}' \"$PATH\"");
        let output = std::process::Command::new(&shell)
            .args(["-l", "-i", "-c", &script])
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|error| format!("cannot ask {shell} for the PATH: {error}"))?;
        let path = between_markers(&String::from_utf8_lossy(&output.stdout)).map(str::to_owned).ok_or_else(|| format!("{shell} printed no PATH"))?;
        std::env::set_var("PATH", path);
    }
    Ok(())
}

#[cfg(test)]
#[path = "../tests/unit/system_env.rs"]
mod tests;
