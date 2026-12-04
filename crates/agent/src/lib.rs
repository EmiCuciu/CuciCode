//! Phase 5 trial: Claude Code sessions run from Rust over the `claude` CLI's stream-json protocol, the same
//! protocol the Node Agent SDK speaks, so the sidecar could one day be dropped. Not wired into the app yet.

pub mod protocol;
pub mod session;

pub use protocol::{Incoming, SessionOptions};
pub use session::{AgentSession, Launcher};
