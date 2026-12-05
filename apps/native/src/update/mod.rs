//! Updating CuciCode Native: finding a newer `native-v*` release, downloading its installer and verifying the minisign
//! signature before anything runs. `client` is the only part that touches the network.

pub mod client;
pub mod config;
pub mod install;
pub mod manifest;
pub mod plan;
pub mod releases;
pub mod signature;
pub mod status;

pub use plan::AvailableUpdate;
pub use status::UpdateStatus;
