//! CuciCode Native: a GPU-drawn desktop client for Claude Code. The chat runs on the Rust engine in this process,
//! with no Node and no webview; GPUI (through gpui-kit) draws the screens.

pub mod app;
pub mod appearance;
pub mod attachments;
pub mod autocomplete;
pub mod bridge;
pub mod chat;
pub mod diff;
pub mod format;
pub mod inbox;
pub mod info;
pub mod logging;
pub mod notify;
pub mod pipelines;
pub mod question;
pub mod queue;
pub mod rows;
pub mod shortcuts;
pub mod tabs;
pub mod tasks;
pub mod terminal;
pub mod timeline;
pub mod transcript;
pub mod update;
pub mod updater;
pub mod voice;

pub use app::AppView;
pub use chat::ChatView;
