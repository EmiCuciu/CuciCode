//! Claude Code chats and stored sessions run from Rust over the `claude` CLI's stream-json protocol, the same
//! protocol the Node Agent SDK speaks; the app uses it when Agent engine is Rust (beta). Chats can also run in OpenCode
//! over the Agent Client Protocol, with OpenCode's free models.

pub mod acp;
pub mod chat;
pub mod claude_compat;
pub mod claude_hooks;
pub mod control;
pub mod engine;
pub mod events;
pub mod mcp_http;
pub mod model_catalog;
pub mod normalize;
pub mod opencode;
pub mod opencode_sessions;
pub mod opencode_stage;
pub mod permissions;
pub mod protocol;
pub mod session;
pub mod sessions;
pub mod stage;
pub mod stop;
pub mod tools;

pub use protocol::{Incoming, SessionOptions};
pub use session::{AgentSession, Launcher};
