//! A stop request that long-running work can watch: the Rust counterpart of an `AbortSignal`, and ending a process with everything it started.

use std::process::Stdio;
use std::sync::Arc;

use tokio::process::{Child, Command};
use tokio::sync::watch;

const KILL_TREE_COMMAND: &str = if cfg!(windows) { "taskkill" } else { "kill" };

/// Raises a [`StopSignal`]; stopping twice is harmless.
#[derive(Debug, Clone)]
pub struct StopHandle {
    sender: Arc<watch::Sender<bool>>,
}

/// Tells long-running work that it was asked to stop. Clones watch the same request.
#[derive(Debug, Clone)]
pub struct StopSignal {
    receiver: watch::Receiver<bool>,
    keep_open: Arc<watch::Sender<bool>>,
}

impl Default for StopHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl StopHandle {
    /// A handle that has not stopped anything yet.
    pub fn new() -> Self {
        Self { sender: Arc::new(watch::channel(false).0) }
    }

    /// Asks everything watching this handle's signals to stop.
    pub fn stop(&self) {
        self.sender.send_replace(true);
    }

    /// Whether [`StopHandle::stop`] was called.
    pub fn is_stopped(&self) -> bool {
        *self.sender.borrow()
    }

    /// A signal that fires when this handle stops.
    pub fn signal(&self) -> StopSignal {
        StopSignal { receiver: self.sender.subscribe(), keep_open: Arc::clone(&self.sender) }
    }
}

impl StopSignal {
    /// A signal nobody can fire.
    pub fn never() -> Self {
        StopHandle::new().signal()
    }

    /// Whether a stop was requested.
    pub fn is_stopped(&self) -> bool {
        *self.keep_open.borrow()
    }

    /// Resolves once a stop is requested; resolves at once when it already was.
    pub async fn stopped(&self) {
        let mut receiver = self.receiver.clone();
        if receiver.wait_for(|stopped| *stopped).await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

/// Makes the process the leader of its own group on Unix, so [`kill_tree`] can end everything it started.
pub fn prepare_tree_kill(command: &mut Command) {
    #[cfg(unix)]
    command.process_group(0);
    #[cfg(not(unix))]
    let _ = command;
}

/// Ends a child and every process it started: `taskkill /T` on Windows, its process group elsewhere.
pub async fn kill_tree(child: &mut Child) {
    if let Some(pid) = child.id() {
        let mut command = Command::new(KILL_TREE_COMMAND);
        if cfg!(windows) {
            command.args(["/pid", &pid.to_string(), "/T", "/F"]);
        } else {
            command.args(["-KILL", "--", &format!("-{pid}")]);
        }
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let _ = command.status().await;
    }
    let _ = child.start_kill();
}
