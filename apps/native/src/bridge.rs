//! The native client's link to the Rust engine: the engine runs on its own Tokio runtime, its events arrive on a
//! channel the UI drains, and each request is a future the UI's executor can await. With a pipeline host, the same
//! requests also reach the pipeline engine, and chats are opened with the project's team plugin context.

use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cucicode_agent::chat::Emit;
use cucicode_agent::engine::{Engine, EngineConfig};
use cucicode_agent::events::{EngineMessage, TimelineEvent};
use cucicode_agent::Launcher;
use serde_json::Value;
use tokio::sync::mpsc;

use cucicode_orchestration::story_tools::{first_provider, StoryDrafts};

use crate::pipelines::host::{HostConfig, InstalledPlugins, PipelineHost};
use crate::pipelines::model::PipelineMessage;

const SHUTDOWN_WAIT: Duration = Duration::from_secs(5);

/// A timeline event of one chat.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatEvent {
    pub chat_id: String,
    pub event: TimelineEvent,
}

/// How the pipeline host is built; the executors and the runs folder are replaced in tests.
#[derive(Clone)]
pub struct PipelineSetup {
    pub source: Arc<dyn crate::pipelines::host::PluginSource>,
    pub executors: Option<cucicode_orchestration::orchestrator::ExecutorsFactory>,
    pub root: Option<std::path::PathBuf>,
}

impl PipelineSetup {
    /// The installed plugins, real scripts, real stage sessions, and CuciCode's own runs folder.
    pub fn installed() -> Self {
        Self { source: Arc::new(InstalledPlugins), executors: None, root: None }
    }
}

/// Owns the engine and the runtime it runs on.
pub struct Bridge {
    runtime: Option<tokio::runtime::Runtime>,
    engine: Arc<Engine>,
    host: Option<Arc<PipelineHost>>,
    pipeline_events: Mutex<Option<mpsc::UnboundedReceiver<PipelineMessage>>>,
    stories: Arc<StoryDrafts>,
    story_events: Mutex<Option<mpsc::UnboundedReceiver<StoryDraftWritten>>>,
}

/// A Write Stories document the agent of a chat replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoryDraftWritten {
    pub chat_id: String,
    pub text: String,
}

impl Bridge {
    /// Starts the engine with `claude` from `CUCICODE_CLAUDE` or the PATH and the installed team plugins' pipelines;
    /// events of every chat arrive on the receiver.
    pub fn start() -> std::io::Result<(Self, mpsc::UnboundedReceiver<ChatEvent>)> {
        Self::with_pipelines(Launcher::claude(), Some(PipelineSetup::installed()))
    }

    /// Starts the engine with a given launcher, for example a fake CLI in tests; it has no pipelines.
    pub fn with_launcher(launcher: Launcher) -> std::io::Result<(Self, mpsc::UnboundedReceiver<ChatEvent>)> {
        Self::with_projects_root(launcher, None)
    }

    /// Starts the engine with a given launcher and a given folder for the stored sessions, for example a temporary one in tests; it has no pipelines.
    pub fn with_projects_root(launcher: Launcher, projects_root: Option<std::path::PathBuf>) -> std::io::Result<(Self, mpsc::UnboundedReceiver<ChatEvent>)> {
        Self::with_options(launcher, None, projects_root)
    }

    /// Starts the engine with a launcher and, when given, a pipeline host built from `setup`.
    pub fn with_pipelines(launcher: Launcher, setup: Option<PipelineSetup>) -> std::io::Result<(Self, mpsc::UnboundedReceiver<ChatEvent>)> {
        Self::with_options(launcher, setup, None)
    }

    /// Starts the engine with a launcher, an optional pipeline host and an optional folder for the stored sessions.
    pub fn with_options(launcher: Launcher, setup: Option<PipelineSetup>, projects_root: Option<std::path::PathBuf>) -> std::io::Result<(Self, mpsc::UnboundedReceiver<ChatEvent>)> {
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
        let (pipeline_sender, pipeline_receiver) = mpsc::unbounded_channel();
        let host = setup.and_then(|setup| {
            let config = HostConfig { launcher: launcher.clone(), source: setup.source, executors: setup.executors, root: setup.root };
            match PipelineHost::new(config, pipeline_sender) {
                Ok(host) => Some(Arc::new(host)),
                Err(error) => {
                    log::warn!("pipelines are off: {error}");
                    None
                }
            }
        });
        let (story_sender, story_receiver) = mpsc::unbounded_channel();
        let stories = StoryDrafts::new(Arc::new(move |chat_id: &str, text: &str| {
            let _ = story_sender.send(StoryDraftWritten { chat_id: chat_id.to_owned(), text: text.to_owned() });
        }));
        let mut providers = vec![stories.provider()];
        providers.extend(host.as_ref().map(|host| host.tool_provider()));
        let engine = Engine::new(EngineConfig { launcher, host_env: Vec::new(), projects_root }, emit).with_tools(first_provider(providers));
        let pipeline_events = Mutex::new(host.as_ref().map(|_| pipeline_receiver));
        Ok((Self { runtime: Some(runtime), engine: Arc::new(engine), host, pipeline_events, stories, story_events: Mutex::new(Some(story_receiver)) }, receiver))
    }

    /// The pipeline host, when pipelines are on.
    pub fn pipelines(&self) -> Option<Arc<PipelineHost>> {
        self.host.clone()
    }

    /// The Write Stories documents the chats' agents read and replace.
    pub fn stories(&self) -> Arc<StoryDrafts> {
        Arc::clone(&self.stories)
    }

    /// The stream of documents the agents replaced; it can be taken once.
    pub fn take_story_events(&self) -> Option<mpsc::UnboundedReceiver<StoryDraftWritten>> {
        self.story_events.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()
    }

    /// The stream of what pipelines tell the screens; it can be taken once.
    pub fn take_pipeline_events(&self) -> Option<mpsc::UnboundedReceiver<PipelineMessage>> {
        self.pipeline_events.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()
    }

    /// Runs async work on the engine's runtime; the future can be awaited on any executor.
    pub fn run<T: Send + 'static>(&self, work: impl Future<Output = T> + Send + 'static) -> impl Future<Output = Result<T, String>> + Send + 'static {
        let handle = self.runtime.as_ref().map(|runtime| runtime.spawn(work));
        async move {
            match handle {
                Some(handle) => handle.await.map_err(|error| format!("the engine task failed: {error}")),
                None => Err("the engine is shut down".to_owned()),
            }
        }
    }

    /// Sends one engine request; the future can be awaited on any executor.
    pub fn request(&self, method: &str, params: Value) -> impl Future<Output = Result<Value, String>> + Send + 'static {
        let engine = Arc::clone(&self.engine);
        let host = self.host.clone();
        let method = method.to_owned();
        let answer = self.run(async move {
            match host {
                Some(host) if PipelineHost::handles(&method) => host.request(&method, params).await,
                Some(host) => {
                    let params = host.with_chat_context(&method, params).await;
                    engine.request(&method, params).await
                }
                None => engine.request(&method, params).await,
            }
        });
        async move { answer.await? }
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
