use std::ffi::OsString;
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::mpsc;

use crate::protocol::{allow, cli_args, control_request, deny, parse_line, user_message, Incoming, SessionOptions};

/// The command that runs a session: a program and the arguments that come before the protocol's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launcher {
    pub program: OsString,
    pub args: Vec<OsString>,
}

impl Launcher {
    /// `CUCICODE_CLAUDE` when set, otherwise `claude` from the PATH.
    pub fn claude() -> Self {
        Self { program: std::env::var_os("CUCICODE_CLAUDE").unwrap_or_else(|| "claude".into()), args: Vec::new() }
    }

    /// `CUCICODE_OPENCODE` when set, otherwise `opencode` from the PATH; on Windows the npm `.cmd` shim is found too.
    pub fn opencode() -> Self {
        let program = std::env::var_os(OPENCODE_VARIABLE).or_else(|| find_on_path(OPENCODE_PROGRAM)).unwrap_or_else(|| OPENCODE_PROGRAM.into());
        Self { program, args: Vec::new() }
    }
}

const OPENCODE_VARIABLE: &str = "CUCICODE_OPENCODE";
const OPENCODE_PROGRAM: &str = "opencode";
const WINDOWS_EXTENSIONS: [&str; 3] = ["exe", "cmd", "bat"];

/// The first file named `program` in the PATH, trying Windows' executable extensions there.
pub fn find_on_path(program: &str) -> Option<OsString> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).find_map(|dir| {
        let candidates: Vec<std::path::PathBuf> = if cfg!(windows) { WINDOWS_EXTENSIONS.iter().map(|extension| dir.join(format!("{program}.{extension}"))).collect() } else { vec![dir.join(program)] };
        candidates.into_iter().find(|candidate| candidate.is_file()).map(std::path::PathBuf::into_os_string)
    })
}

/// One Claude Code session driven over the CLI's stream-json protocol: send messages and control requests,
/// answer permission prompts, read what the CLI writes from [`AgentSession::next`].
pub struct AgentSession {
    child: Child,
    stdin: ChildStdin,
    incoming: mpsc::UnboundedReceiver<Incoming>,
    next_id: AtomicU64,
}

impl AgentSession {
    /// Starts the launcher in `cwd` with the stream-json arguments for `options`.
    pub fn start(launcher: &Launcher, cwd: &Path, options: &SessionOptions) -> std::io::Result<Self> {
        let mut command = Command::new(&launcher.program);
        command.args(&launcher.args).args(cli_args(options)).current_dir(cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn()?;
        let stdin = child.stdin.take().ok_or_else(|| std::io::Error::other("the session has no stdin"))?;
        let stdout = child.stdout.take().ok_or_else(|| std::io::Error::other("the session has no stdout"))?;
        let (sender, incoming) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if !line.trim().is_empty() && sender.send(parse_line(&line)).is_err() {
                    break;
                }
            }
        });
        Ok(Self { child, stdin, incoming, next_id: AtomicU64::new(1) })
    }

    async fn write(&mut self, value: &Value) -> std::io::Result<()> {
        let mut line = value.to_string();
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).await?;
        self.stdin.flush().await
    }

    /// Sends a user message; the turn's messages follow from [`AgentSession::next`].
    pub async fn send(&mut self, text: &str) -> std::io::Result<()> {
        self.write(&user_message(text)).await
    }

    /// Sends a control request (`interrupt`, `set_model`, `mcp_toggle`, …) and returns its id; the answer arrives as a [`Incoming::ControlResponse`].
    pub async fn control(&mut self, request: Value) -> std::io::Result<String> {
        let request_id = format!("host-{}", self.next_id.fetch_add(1, Ordering::Relaxed));
        self.write(&control_request(&request_id, request)).await?;
        Ok(request_id)
    }

    /// Stops the running turn.
    pub async fn interrupt(&mut self) -> std::io::Result<String> {
        self.control(json!({ "subtype": "interrupt" })).await
    }

    /// Answers a `can_use_tool` request: let the call run with `input`, or refuse it with a message Claude reads.
    pub async fn answer_permission(&mut self, request_id: &str, decision: Result<Value, String>) -> std::io::Result<()> {
        let answer = match decision {
            Ok(input) => allow(request_id, input),
            Err(message) => deny(request_id, &message),
        };
        self.write(&answer).await
    }

    /// The next thing the CLI wrote, or `None` once it has exited.
    pub async fn next(&mut self) -> Option<Incoming> {
        self.incoming.recv().await
    }

    /// Ends the session: closes its input so the CLI finishes, then waits for it.
    pub async fn close(mut self) -> std::io::Result<std::process::ExitStatus> {
        self.stdin.shutdown().await?;
        drop(self.stdin);
        self.child.wait().await
    }
}
