//! The app's small animations: how long they take and how they ease, in one place so they feel the same everywhere.

use std::time::Duration;

use gpui_kit::{ease_out_quint, Animation};

/// How long an overlay or a screen takes to fade in, in milliseconds.
pub const FADE_IN_MS: u64 = 160;

/// A short fade-in for overlays and screens as they appear.
pub fn fade_in() -> Animation {
    Animation::new(Duration::from_millis(FADE_IN_MS)).with_easing(ease_out_quint())
}
