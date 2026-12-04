use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use cucicode_core::paths::{claude_config_dir, CUCICODE_DIR};

const SHIM_DIR: &str = "bin";
const SH_SHIM: &str = "#!/bin/sh\nexec py -3 \"$@\"\n";
const CMD_SHIM: &str = "@echo off\r\npy -3 %*\r\n";

fn quiet(program: &str, args: &[&str]) -> Command {
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn runs(program: &str, args: &[&str]) -> bool {
    quiet(program, args).status().is_ok_and(|status| status.success())
}

fn write_shims(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("python3"), SH_SHIM)?;
    std::fs::write(dir.join("python3.cmd"), CMD_SHIM)
}

/// On Windows `python3` is often only the Microsoft Store placeholder, so plugin hooks written as
/// `python3 script.py` would fail without blocking anything. When the `py` launcher works, CuciCode
/// puts a `python3` that forwards to it first on the PATH of the sessions and scripts it starts.
pub fn python_shim_dir() -> Option<PathBuf> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| {
        if !cfg!(windows) || runs("python3", &["-c", ""]) || !runs("py", &["-3", "-c", ""]) {
            return None;
        }
        let dir = claude_config_dir().ok()?.join(CUCICODE_DIR).join(SHIM_DIR);
        write_shims(&dir).ok()?;
        Some(dir)
    })
    .clone()
}

/// Puts `dir` first on the PATH entry of an environment, whatever the entry's case.
pub fn prepend_path(env: &mut HashMap<String, String>, dir: &Path) {
    let separator = if cfg!(windows) { ';' } else { ':' };
    let key = env.keys().find(|key| key.eq_ignore_ascii_case("PATH")).cloned().unwrap_or_else(|| "PATH".to_owned());
    let current = env.get(&key).cloned().unwrap_or_default();
    let entry = dir.display().to_string();
    if current.split(separator).any(|existing| existing.eq_ignore_ascii_case(&entry)) {
        return;
    }
    env.insert(key, if current.is_empty() { entry } else { format!("{entry}{separator}{current}") });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepends_once_and_keeps_the_existing_key_case() {
        let separator = if cfg!(windows) { ';' } else { ':' };
        let mut env = HashMap::from([("Path".to_owned(), format!("a{separator}b"))]);
        let dir = Path::new("shim");
        prepend_path(&mut env, dir);
        prepend_path(&mut env, dir);
        assert_eq!(env.get("Path").map(String::as_str), Some(format!("shim{separator}a{separator}b").as_str()));
        assert_eq!(env.len(), 1);
    }

    #[test]
    fn shims_forward_to_the_py_launcher() {
        let dir = std::env::temp_dir().join(format!("cucicode-shim-{}", std::process::id()));
        write_shims(&dir).unwrap();
        assert!(std::fs::read_to_string(dir.join("python3")).unwrap().contains("py -3"));
        assert!(std::fs::read_to_string(dir.join("python3.cmd")).unwrap().contains("py -3 %*"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
