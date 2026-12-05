//! Pipelines in CuciCode Native, on the Rust pipeline engine of `crates/orchestration`: the host that owns the
//! orchestrator, the hub that the screens act through, the plugin bar, the start form, the run cards and the panels.
//! `logic` and `model` have no GPUI and are tested headless.

pub mod bar;
pub mod dock;
pub mod drawer;
pub mod form;
pub mod host;
pub mod hub;
pub mod logic;
pub mod model;
pub mod panel;
pub mod report;
