//! Phase 7 trial: the CuciCode chat drawn natively with GPUI (through gpui-kit) instead of a webview.
//! It checks that a long transcript, Markdown, text input with diacritics and the system file dialog
//! work before any screen moves off Tauri.

pub mod chat;
pub mod transcript;

pub use chat::ChatView;
