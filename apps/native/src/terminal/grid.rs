//! Maps the emulator's grid to what the screen draws: per visible row, runs of text with one color and style each,
//! plus the cursor. No GPUI here, so the mapping is tested without a window.

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Term, TermMode};
use alacritty_terminal::vte::ansi::{CursorShape, Rgb};

use super::palette::Palette;

/// A run of cells on one row that share colors and style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub column: usize,
    pub cells: usize,
    pub text: String,
    pub foreground: Rgb,
    pub background: Option<Rgb>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikeout: bool,
}

/// Where the cursor is drawn and in which shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorCell {
    pub column: usize,
    pub row: usize,
    pub shape: CursorShape,
}

/// The visible part of the terminal, ready to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub rows: Vec<Vec<Span>>,
    pub cursor: Option<CursorCell>,
    pub display_offset: usize,
}

impl Snapshot {
    /// The text of every visible row, trailing blanks removed, one string per row.
    pub fn lines(&self) -> Vec<String> {
        self.rows.iter().map(|spans| spans.iter().fold(String::new(), |line, span| pad_to(line, span.column) + &span.text).trim_end().to_owned()).collect()
    }
}

fn pad_to(mut line: String, column: usize) -> String {
    let width = line.chars().count();
    line.extend(std::iter::repeat_n(' ', column.saturating_sub(width)));
    line
}

struct Style {
    foreground: Rgb,
    background: Option<Rgb>,
    bold: bool,
    italic: bool,
    underline: bool,
    strikeout: bool,
}

fn style_of(palette: &Palette, flags: Flags, foreground: Rgb, background: Rgb, selected: bool) -> Style {
    let (mut foreground, mut background) = if flags.contains(Flags::INVERSE) { (background, foreground) } else { (foreground, background) };
    if flags.intersects(Flags::DIM) {
        foreground = palette.dimmed(foreground);
    }
    if flags.contains(Flags::HIDDEN) {
        foreground = background;
    }
    if selected {
        background = palette.selection;
        foreground = palette.foreground;
    }
    Style {
        foreground,
        background: (background != palette.background).then_some(background),
        bold: flags.intersects(Flags::BOLD),
        italic: flags.intersects(Flags::ITALIC),
        underline: flags.intersects(Flags::ALL_UNDERLINES),
        strikeout: flags.intersects(Flags::STRIKEOUT),
    }
}

fn same_style(span: &Span, style: &Style) -> bool {
    span.foreground == style.foreground
        && span.background == style.background
        && span.bold == style.bold
        && span.italic == style.italic
        && span.underline == style.underline
        && span.strikeout == style.strikeout
}

fn trim_trailing_blanks(row: &mut Vec<Span>) {
    while let Some(last) = row.last_mut() {
        if last.background.is_some() || last.underline || last.strikeout {
            return;
        }
        let kept = last.text.trim_end_matches(' ').len();
        last.cells -= last.text.len() - kept;
        last.text.truncate(kept);
        if !last.text.is_empty() {
            return;
        }
        row.pop();
    }
}

fn push_cell(spans: &mut Vec<Span>, column: usize, cells: usize, character: char, style: Style) {
    let appendable = cells == 1 && spans.last().is_some_and(|last| same_style(last, &style) && last.column + last.cells == column && last.cells == last.text.chars().count());
    match spans.last_mut() {
        Some(last) if appendable => {
            last.text.push(character);
            last.cells += 1;
        }
        _ => spans.push(Span {
            column,
            cells,
            text: character.to_string(),
            foreground: style.foreground,
            background: style.background,
            bold: style.bold,
            italic: style.italic,
            underline: style.underline,
            strikeout: style.strikeout,
        }),
    }
}

/// The visible rows of `term` as spans, with the selection and the cursor.
pub fn snapshot<L: EventListener>(term: &Term<L>, palette: &Palette) -> Snapshot {
    let content = term.renderable_content();
    let offset = content.display_offset as i32;
    let rows = term.screen_lines();
    let mut spans: Vec<Vec<Span>> = vec![Vec::new(); rows];
    for indexed in content.display_iter {
        let viewport_row = indexed.point.line.0 + offset;
        let Some(row) = usize::try_from(viewport_row).ok().filter(|row| *row < rows) else {
            continue;
        };
        let flags = indexed.cell.flags;
        if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let selected = content.selection.is_some_and(|selection| selection.contains(indexed.point));
        let style = style_of(palette, flags, palette.resolve(indexed.cell.fg), palette.resolve(indexed.cell.bg), selected);
        let cells = if flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
        push_cell(&mut spans[row], indexed.point.column.0, cells, indexed.cell.c, style);
    }
    for row in &mut spans {
        trim_trailing_blanks(row);
    }
    let cursor_row = content.cursor.point.line.0 + offset;
    let cursor = usize::try_from(cursor_row).ok().filter(|row| *row < rows && content.mode.contains(TermMode::SHOW_CURSOR) && content.cursor.shape != CursorShape::Hidden).map(|row| CursorCell {
        column: content.cursor.point.column.0,
        row,
        shape: content.cursor.shape,
    });
    Snapshot { rows: spans, cursor, display_offset: content.display_offset }
}

/// The grid point of a visible `row` and `col` while the view is scrolled `display_offset` lines into the history.
pub fn grid_point(row: usize, col: usize, display_offset: usize) -> Point {
    Point::new(Line(row as i32 - display_offset as i32), Column(col))
}
