//! The terminal emulator of one tab: `alacritty_terminal` parses the shell's output into a grid with scrollback, and
//! this wrapper adds the selection, scrolling and the replies a shell expects back.

use std::sync::{Arc, Mutex};

use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::Scroll;
use alacritty_terminal::index::Side;
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::Processor;

use super::grid::{grid_point, snapshot, Snapshot};
use super::metrics::{CellPosition, CellSide, GridSize};
use super::palette::Palette;

pub const SCROLLBACK_LINES: usize = 5000;

#[derive(Clone, Default)]
struct Replies(Arc<Mutex<Vec<String>>>);

impl EventListener for Replies {
    fn send_event(&self, event: Event) {
        if let (Event::PtyWrite(text), Ok(mut pending)) = (event, self.0.lock()) {
            pending.push(text);
        }
    }
}

/// The grid, parser and selection of one terminal.
pub struct Emulator {
    term: Term<Replies>,
    parser: Processor,
    replies: Replies,
    size: GridSize,
    palette: Palette,
}

impl Emulator {
    /// An empty terminal of `size` that keeps [`SCROLLBACK_LINES`] lines of history.
    pub fn new(size: GridSize) -> Self {
        let replies = Replies::default();
        let config = Config { scrolling_history: SCROLLBACK_LINES, ..Config::default() };
        Self { term: Term::new(config, &size, replies.clone()), parser: Processor::new(), replies, size, palette: Palette::default() }
    }

    /// The size in columns and rows.
    pub fn size(&self) -> GridSize {
        self.size
    }

    /// The colors the grid is drawn with.
    pub fn palette(&self) -> &Palette {
        &self.palette
    }

    /// Parses `text` printed by the shell; returns what the shell asked to be answered (cursor position reports and the like),
    /// to be typed back into it.
    pub fn feed(&mut self, text: &str) -> Vec<String> {
        self.parser.advance(&mut self.term, text.as_bytes());
        self.replies.0.lock().map(|mut pending| std::mem::take(&mut *pending)).unwrap_or_default()
    }

    /// Changes the grid to `size`, reflowing the text.
    pub fn resize(&mut self, size: GridSize) {
        if size != self.size {
            self.term.resize(size);
            self.size = size;
        }
    }

    /// Scrolls the view `lines` into the history (positive) or back toward the prompt (negative).
    pub fn scroll(&mut self, lines: i32) {
        self.term.scroll_display(Scroll::Delta(lines));
    }

    /// Brings the view back to the prompt.
    pub fn scroll_to_bottom(&mut self) {
        self.term.scroll_display(Scroll::Bottom);
    }

    /// Whether the view shows history instead of the prompt.
    pub fn is_scrolled(&self) -> bool {
        self.term.grid().display_offset() > 0
    }

    /// Whether the shell switched to the alternate screen, as full-screen programs do.
    pub fn is_alternate_screen(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }

    /// Whether arrow keys send their application form.
    pub fn application_cursor(&self) -> bool {
        self.term.mode().contains(TermMode::APP_CURSOR)
    }

    /// Whether pasted text is wrapped in the bracketed paste markers.
    pub fn bracketed_paste(&self) -> bool {
        self.term.mode().contains(TermMode::BRACKETED_PASTE)
    }

    fn side(side: CellSide) -> Side {
        match side {
            CellSide::Left => Side::Left,
            CellSide::Right => Side::Right,
        }
    }

    /// Starts a selection at `position`, replacing any selection; `block` selects a rectangle.
    pub fn begin_selection(&mut self, position: CellPosition, block: bool) {
        let kind = if block { SelectionType::Block } else { SelectionType::Simple };
        let point = grid_point(position.row, position.col, self.term.grid().display_offset());
        self.term.selection = Some(Selection::new(kind, point, Self::side(position.side)));
    }

    /// Extends the selection to `position`.
    pub fn extend_selection(&mut self, position: CellPosition) {
        let point = grid_point(position.row, position.col, self.term.grid().display_offset());
        if let Some(selection) = self.term.selection.as_mut() {
            selection.update(point, Self::side(position.side));
        }
    }

    /// Drops the selection.
    pub fn clear_selection(&mut self) {
        self.term.selection = None;
    }

    /// The selected text, when something is selected.
    pub fn selected_text(&self) -> Option<String> {
        self.term.selection_to_string().filter(|text| !text.is_empty())
    }

    /// The visible rows, ready to draw.
    pub fn snapshot(&self) -> Snapshot {
        snapshot(&self.term, &self.palette)
    }
}
