use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

use cucicode_core::error::{AppError, AppResult};
use cucicode_core::system_env;
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};

const MIN_COLS: u16 = 10;
const MIN_ROWS: u16 = 2;
const READ_BUFFER_BYTES: usize = 8192;
const TERM_NAME: &str = "xterm-256color";
const WINDOWS_SHELL: &str = "powershell.exe";
const WINDOWS_SHELL_ARGUMENT: &str = "-NoLogo";
const ENTER: &str = "\r";

fn invalid(message: impl Into<String>) -> AppError {
    AppError::Invalid(message.into())
}

/// Splits a byte stream into valid UTF-8 text, keeping an incomplete trailing character for the next chunk.
#[derive(Default)]
pub struct Utf8Chunker {
    pending: Vec<u8>,
}

impl Utf8Chunker {
    /// Appends `bytes` and returns every complete character received so far.
    pub fn push(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        match std::str::from_utf8(&self.pending) {
            Ok(text) => {
                let text = text.to_owned();
                self.pending.clear();
                text
            }
            Err(error) if error.error_len().is_none() => {
                let valid = error.valid_up_to();
                let text = String::from_utf8_lossy(&self.pending[..valid]).into_owned();
                self.pending.drain(..valid);
                text
            }
            Err(_) => String::from_utf8_lossy(&std::mem::take(&mut self.pending)).into_owned(),
        }
    }
}

/// What a running terminal reports: text it printed, or the end of its shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalEvent {
    Output { id: String, data: String },
    Exit { id: String, code: Option<u32> },
}

/// Receives every `TerminalEvent` from the thread that reads a terminal.
pub type TerminalCallback = Arc<dyn Fn(TerminalEvent) + Send + Sync>;

struct Session {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn Child + Send + Sync>,
}

/// Interactive terminals: a real shell in a pseudo-terminal, streamed through a callback.
#[derive(Default)]
pub struct Terminals {
    sessions: Arc<Mutex<HashMap<String, Session>>>,
}

fn default_shell() -> CommandBuilder {
    if cfg!(windows) {
        let mut command = CommandBuilder::new(WINDOWS_SHELL);
        command.arg(WINDOWS_SHELL_ARGUMENT);
        command
    } else {
        CommandBuilder::new_default_prog()
    }
}

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize { rows: rows.max(MIN_ROWS), cols: cols.max(MIN_COLS), pixel_width: 0, pixel_height: 0 }
}

impl Terminals {
    /// Starts a shell in `cwd` and reports its output and exit to `events`. When `command` is given it is typed into the shell once it starts.
    pub fn open(&self, id: &str, cwd: &Path, cols: u16, rows: u16, command: Option<&str>, events: TerminalCallback) -> AppResult<()> {
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err(invalid("a terminal id may contain letters, digits, - and _"));
        }
        self.close(id);
        if !cwd.is_dir() {
            return Err(invalid(format!("{} is not a folder", cwd.display())));
        }
        let pair = native_pty_system().openpty(size(cols, rows)).map_err(|error| invalid(format!("cannot open a terminal: {error}")))?;
        let mut shell = default_shell();
        shell.env_clear();
        for (name, value) in system_env::current() {
            shell.env(name, value);
        }
        shell.cwd(cwd);
        shell.env("TERM", TERM_NAME);
        let child = pair.slave.spawn_command(shell).map_err(|error| invalid(format!("cannot start the shell: {error}")))?;
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().map_err(|error| invalid(error.to_string()))?;
        let mut writer = pair.master.take_writer().map_err(|error| invalid(error.to_string()))?;
        if let Some(command) = command.map(str::trim).filter(|command| !command.is_empty()) {
            writer.write_all(format!("{command}{ENTER}").as_bytes())?;
        }
        self.sessions.lock().map_err(|_| invalid("terminal state is poisoned"))?.insert(id.to_owned(), Session { master: pair.master, writer, child });

        let sessions = Arc::clone(&self.sessions);
        let id = id.to_owned();
        std::thread::spawn(move || {
            let mut chunker = Utf8Chunker::default();
            let mut buffer = [0u8; READ_BUFFER_BYTES];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        let data = chunker.push(&buffer[..read]);
                        if !data.is_empty() {
                            events(TerminalEvent::Output { id: id.clone(), data });
                        }
                    }
                }
            }
            let code = sessions.lock().ok().and_then(|mut map| map.remove(&id)).and_then(|mut session| session.child.wait().ok()).map(|status| status.exit_code());
            events(TerminalEvent::Exit { id, code });
        });
        Ok(())
    }

    /// Types `data` into the terminal `id`.
    pub fn write(&self, id: &str, data: &str) -> AppResult<()> {
        let mut sessions = self.sessions.lock().map_err(|_| invalid("terminal state is poisoned"))?;
        let session = sessions.get_mut(id).ok_or_else(|| invalid("the terminal is closed"))?;
        session.writer.write_all(data.as_bytes())?;
        session.writer.flush()?;
        Ok(())
    }

    /// Resizes the terminal `id`; an unknown id is ignored.
    pub fn resize(&self, id: &str, cols: u16, rows: u16) -> AppResult<()> {
        let sessions = self.sessions.lock().map_err(|_| invalid("terminal state is poisoned"))?;
        if let Some(session) = sessions.get(id) {
            session.master.resize(size(cols, rows)).map_err(|error| invalid(error.to_string()))?;
        }
        Ok(())
    }

    /// Kills the shell of terminal `id`; an unknown id is ignored.
    pub fn close(&self, id: &str) {
        let removed = self.sessions.lock().ok().and_then(|mut map| map.remove(id));
        if let Some(mut session) = removed {
            let _ = session.child.kill();
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/pty.rs"]
mod tests;
