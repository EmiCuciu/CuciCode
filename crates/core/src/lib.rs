//! CuciCode's core without a window: projects, settings, git, the toolkit scan, stories, checks and usage.
//! The desktop shell and any other front end call into it.

pub mod activity;
pub mod checks;
pub mod claude_cli;
pub mod error;
pub mod git_host;
pub mod git_ops;
pub mod jsonfile;
pub mod memory;
pub mod opencode_usage;
pub mod paths;
pub mod project_files;
pub mod projects;
pub mod rust_mode;
pub mod scaffold;
pub mod secrets;
pub mod settings;
pub mod stories;
pub mod system_env;
pub mod toolkit;
pub mod tracker;
pub mod usage;
