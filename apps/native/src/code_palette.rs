//! The colours of code blocks in chat replies: a background set apart from the chat and a high-contrast syntax
//! palette for each theme (Catppuccin Mocha for dark, Catppuccin Latte for light), in the Zed theme format the text
//! view's highlighter reads.

use std::sync::{Arc, OnceLock};

use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::{rgb, Hsla};

/// The background of a code block in the dark theme.
pub const DARK_BACKGROUND: u32 = 0x1e1e2e;
/// The plain text of a code block in the dark theme.
pub const DARK_FOREGROUND: u32 = 0xcdd6f4;
/// The background of a code block in the light theme.
pub const LIGHT_BACKGROUND: u32 = 0xeff1f5;
/// The plain text of a code block in the light theme.
pub const LIGHT_FOREGROUND: u32 = 0x4c4f69;

const DARK_PALETTE: &str = r##"{
  "name": "CuciCode Code Dark", "appearance": "dark",
  "style": {
    "editor.background": "#1e1e2e", "editor.foreground": "#cdd6f4",
    "syntax": {
      "attribute": { "color": "#f9e2af" }, "boolean": { "color": "#fab387" }, "comment": { "color": "#9399b2", "font_style": "italic" },
      "comment.doc": { "color": "#9399b2", "font_style": "italic" }, "constant": { "color": "#fab387" }, "constructor": { "color": "#89dceb" },
      "embedded": { "color": "#cdd6f4" }, "enum": { "color": "#f9e2af" }, "function": { "color": "#89b4fa" }, "keyword": { "color": "#cba6f7" },
      "label": { "color": "#74c7ec" }, "number": { "color": "#fab387" }, "operator": { "color": "#89dceb" }, "preproc": { "color": "#f5c2e7" },
      "property": { "color": "#b4befe" }, "punctuation": { "color": "#bac2de" }, "punctuation.bracket": { "color": "#bac2de" },
      "punctuation.delimiter": { "color": "#bac2de" }, "punctuation.special": { "color": "#f5c2e7" }, "string": { "color": "#a6e3a1" },
      "string.escape": { "color": "#f5c2e7" }, "string.regex": { "color": "#f5c2e7" }, "string.special": { "color": "#f5c2e7" },
      "tag": { "color": "#89b4fa" }, "title": { "color": "#89b4fa", "font_weight": 700 }, "type": { "color": "#f9e2af" },
      "variable": { "color": "#cdd6f4" }, "variable.special": { "color": "#f38ba8" }, "variant": { "color": "#94e2d5" }
    }
  }
}"##;

const LIGHT_PALETTE: &str = r##"{
  "name": "CuciCode Code Light", "appearance": "light",
  "style": {
    "editor.background": "#eff1f5", "editor.foreground": "#4c4f69",
    "syntax": {
      "attribute": { "color": "#df8e1d" }, "boolean": { "color": "#fe640b" }, "comment": { "color": "#7c7f93", "font_style": "italic" },
      "comment.doc": { "color": "#7c7f93", "font_style": "italic" }, "constant": { "color": "#fe640b" }, "constructor": { "color": "#04a5e5" },
      "embedded": { "color": "#4c4f69" }, "enum": { "color": "#df8e1d" }, "function": { "color": "#1e66f5" }, "keyword": { "color": "#8839ef" },
      "label": { "color": "#209fb5" }, "number": { "color": "#fe640b" }, "operator": { "color": "#04a5e5" }, "preproc": { "color": "#ea76cb" },
      "property": { "color": "#7287fd" }, "punctuation": { "color": "#5c5f77" }, "punctuation.bracket": { "color": "#5c5f77" },
      "punctuation.delimiter": { "color": "#5c5f77" }, "punctuation.special": { "color": "#ea76cb" }, "string": { "color": "#40a02b" },
      "string.escape": { "color": "#ea76cb" }, "string.regex": { "color": "#ea76cb" }, "string.special": { "color": "#ea76cb" },
      "tag": { "color": "#1e66f5" }, "title": { "color": "#1e66f5", "font_weight": 700 }, "type": { "color": "#df8e1d" },
      "variable": { "color": "#4c4f69" }, "variable.special": { "color": "#d20f39" }, "variant": { "color": "#179299" }
    }
  }
}"##;

fn parse(json: &str, fallback: fn() -> Arc<HighlightTheme>) -> Arc<HighlightTheme> {
    serde_json::from_str::<HighlightTheme>(json).map(Arc::new).unwrap_or_else(|error| {
        log::warn!("the code block palette does not parse: {error}");
        fallback()
    })
}

/// The syntax palette of code blocks for the dark or the light theme, parsed once.
pub fn highlight_theme(dark: bool) -> Arc<HighlightTheme> {
    static DARK: OnceLock<Arc<HighlightTheme>> = OnceLock::new();
    static LIGHT: OnceLock<Arc<HighlightTheme>> = OnceLock::new();
    if dark {
        DARK.get_or_init(|| parse(DARK_PALETTE, HighlightTheme::default_dark)).clone()
    } else {
        LIGHT.get_or_init(|| parse(LIGHT_PALETTE, HighlightTheme::default_light)).clone()
    }
}

/// The background and plain-text colours of a code block for the dark or the light theme.
pub fn block_colors(dark: bool) -> (Hsla, Hsla) {
    if dark {
        (rgb(DARK_BACKGROUND).into(), rgb(DARK_FOREGROUND).into())
    } else {
        (rgb(LIGHT_BACKGROUND).into(), rgb(LIGHT_FOREGROUND).into())
    }
}

/// Whether both palettes parse; the text view falls back to its own colours otherwise.
pub fn palettes_parse() -> bool {
    serde_json::from_str::<HighlightTheme>(DARK_PALETTE).is_ok() && serde_json::from_str::<HighlightTheme>(LIGHT_PALETTE).is_ok()
}
