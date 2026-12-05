//! Claude Code chats and stored sessions run from Rust over the `claude` CLI's stream-json protocol, the same
//! protocol the Node Agent SDK speaks; the app uses it when Agent engine is Rust (beta).

pub mod chat;
pub mod control;
pub mod engine;
pub mod events;
pub mod normalize;
pub mod permissions;
pub mod protocol;
pub mod session;
pub mod sessions;
pub mod stage;
pub mod stop;
pub mod tools;

pub use protocol::{Incoming, SessionOptions};
pub use session::{AgentSession, Launcher};
