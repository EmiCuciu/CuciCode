//! The terminal panel: shells in the project folder, parsed by `alacritty_terminal` and drawn as a GPUI canvas.
//! `keys`, `metrics`, `palette`, `grid` and `emulator` hold no GPUI and are tested headless; `view` draws one tab and
//! `panel` holds the tabs.

pub mod emulator;
pub mod grid;
pub mod keys;
pub mod metrics;
pub mod palette;
pub mod panel;
pub mod view;

use gpui_kit::{actions, App, KeyBinding};

actions!(cucicode_native_terminal, [ToggleTerminal]);

pub const TOGGLE_KEYSTROKE: &str = "ctrl-`";

/// Binds the keyboard shortcut that shows and hides the terminal panel.
pub fn init(cx: &mut App) {
    cx.bind_keys([KeyBinding::new(TOGGLE_KEYSTROKE, ToggleTerminal, None)]);
}

pub use panel::{TerminalPanel, PANEL_HEIGHT, PANEL_MAX_HEIGHT, PANEL_MIN_HEIGHT};
pub use view::TerminalView;
