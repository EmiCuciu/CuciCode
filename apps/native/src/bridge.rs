//! The native client's link to the Rust engine: the engine runs on its own Tokio runtime, its events arrive on a
//! channel the UI drains, and each request is a future the UI's executor can await.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use cucicode_agent::chat::Emit;
use cucicode_agent::engine::{Engine, EngineConfig};
use cucicode_agent::events::{EngineMessage, TimelineEvent};
use cucicode_agent::Launcher;
use serde_json::Value;
use tokio::sync::mpsc;

const SHUTDOWN_WAIT: Duration = Duration::from_secs(5);

/// A timeline event of one chat.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatEvent {
    pub chat_id: String,
    pub event: TimelineEvent,
}

/// Owns the engine and the runtime it runs on.
pub struct Bridge {
    runtime: Option<tokio::runtime::Runtime>,
    engine: Arc<Engine>,
}

impl Bridge {
    /// Starts the engine with `claude` from `CUCICODE_CLAUDE` or the PATH; events of every chat arrive on the receiver.
    pub fn start() -> std::io::Result<(Self, mpsc::UnboundedReceiver<ChatEvent>)> {
        Self::with_launcher(Launcher::claude())
    }

    /// Starts the engine with a given launcher, for example a fake CLI in tests.
    pub fn with_launcher(launcher: Launcher) -> std::io::Result<(Self, mpsc::UnboundedReceiver<ChatEvent>)> {
        Self::with_projects_root(launcher, None)
    }

    /// Starts the engine with a given launcher and a given folder for the stored sessions, for example a temporary one in tests.
    pub fn with_projects_root(launcher: Launcher, projects_root: Option<std::path::PathBuf>) -> std::io::Result<(Self, mpsc::UnboundedReceiver<ChatEvent>)> {
        let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().thread_name("cucicode-engine").build()?;
        let (sender, receiver) = mpsc::unbounded_channel();
        let emit: Emit = Arc::new(move |message| match message {
            EngineMessage::Event { chat_id, event } => {
                let _ = sender.send(ChatEvent { chat_id, event: *event });
            }
            EngineMessage::Log { level, message } => {
                if level == "error" || level == "warn" {
                    log::warn!("engine: {message}");
                }
            }
        });
        let engine = Arc::new(Engine::new(EngineConfig { launcher, host_env: Vec::new(), projects_root }, emit));
        Ok((Self { runtime: Some(runtime), engine }, receiver))
    }

    /// Sends one engine request; the future can be awaited on any executor.
    pub fn request(&self, method: &str, params: Value) -> impl Future<Output = Result<Value, String>> + Send + 'static {
        let engine = Arc::clone(&self.engine);
        let method = method.to_owned();
        let handle = self.runtime.as_ref().map(|runtime| runtime.spawn(async move { engine.request(&method, params).await }));
        async move {
            match handle {
                Some(handle) => handle.await.map_err(|error| format!("the engine task failed: {error}"))?,
                None => Err("the engine is shut down".to_owned()),
            }
        }
    }

    /// Closes every chat before the window goes away.
    pub fn shutdown(&self) {
        let engine = Arc::clone(&self.engine);
        if let Some(runtime) = &self.runtime {
            runtime.block_on(async move {
                let _ = tokio::time::timeout(SHUTDOWN_WAIT, engine.close_all()).await;
            });
        }
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.shutdown();
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_timeout(SHUTDOWN_WAIT);
        }
    }
}
