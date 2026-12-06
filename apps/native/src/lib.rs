//! CuciCode Native: a GPU-drawn desktop client for Claude Code. The chat runs on the Rust engine in this process,
//! with no Node and no webview; GPUI (through gpui-kit) draws the screens.

pub mod addons;
pub mod addons_screen;
pub mod app;
pub mod appearance;
pub mod attachments;
pub mod autocomplete;
pub mod bridge;
pub mod chat;
pub mod diff;
pub mod format;
pub mod git_badge;
pub mod inbox;
pub mod info;
pub mod logging;
pub mod mcp;
pub mod nav;
pub mod notify;
pub mod panel_edge;
pub mod pickers;
pub mod pipelines;
pub mod preferences;
pub mod question;
pub mod queue;
pub mod rewind;
pub mod rows;
pub mod session_list;
pub mod session_panel;
pub mod team_plugin;
pub mod team_plugin_screen;
pub mod settings_screen;
pub mod shortcuts;
pub mod tabs;
pub mod tasks;
pub mod terminal;
pub mod timeline;
pub mod transcript;
pub mod update;
pub mod updater;
pub mod usage_report;
pub mod usage_screen;
pub mod voice;

pub use app::AppView;
pub use chat::ChatView;
