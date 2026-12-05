use cucicode_native::terminal::emulator::Emulator;
use cucicode_native::terminal::metrics::{CellPosition, CellSide, GridSize};
use cucicode_native::terminal::palette::Palette;

fn emulator(cols: u16, rows: u16) -> Emulator {
    Emulator::new(GridSize { cols, rows })
}

fn at(col: usize, row: usize, side: CellSide) -> CellPosition {
    CellPosition { col, row, side }
}

#[test]
fn printed_text_lands_in_the_rows_it_was_printed_on() {
    let mut terminal = emulator(40, 5);
    terminal.feed("hello\r\nworld");
    let lines = terminal.snapshot().lines();
    assert_eq!(lines[0], "hello");
    assert_eq!(lines[1], "world");
    assert_eq!(lines[2], "");
}

#[test]
fn colors_and_bold_split_a_row_into_styled_spans() {
    let mut terminal = emulator(40, 3);
    terminal.feed("plain \x1b[31mred\x1b[0m \x1b[1mbold\x1b[0m");
    let snapshot = terminal.snapshot();
    let palette = Palette::default();
    let spans = &snapshot.rows[0];
    let red = spans.iter().find(|span| span.text == "red").unwrap();
    assert_ne!(red.foreground, palette.foreground);
    assert!(!red.bold);
    let bold = spans.iter().find(|span| span.text == "bold").unwrap();
    assert!(bold.bold);
    assert_eq!(bold.foreground, palette.foreground);
    assert_eq!(spans[0].column, 0);
    assert_eq!(spans[0].text, "plain ");
}

#[test]
fn true_color_indexed_color_and_inverse_are_resolved() {
    let mut terminal = emulator(40, 3);
    terminal.feed("\x1b[38;2;10;20;30mrgb\x1b[0m \x1b[38;5;196mred\x1b[0m \x1b[7minv");
    let snapshot = terminal.snapshot();
    let spans = &snapshot.rows[0];
    let rgb = spans.iter().find(|span| span.text == "rgb").unwrap();
    assert_eq!((rgb.foreground.r, rgb.foreground.g, rgb.foreground.b), (10, 20, 30));
    let indexed = spans.iter().find(|span| span.text == "red").unwrap();
    assert_eq!((indexed.foreground.r, indexed.foreground.g, indexed.foreground.b), (255, 0, 0));
    let inverse = spans.iter().find(|span| span.text == "inv").unwrap();
    assert_eq!(inverse.background, Some(Palette::default().foreground));
}

#[test]
fn the_cursor_follows_the_text() {
    let mut terminal = emulator(40, 5);
    terminal.feed("ab\r\ncde");
    let cursor = terminal.snapshot().cursor.unwrap();
    assert_eq!((cursor.column, cursor.row), (3, 1));
    terminal.feed("\x1b[?25l");
    assert!(terminal.snapshot().cursor.is_none());
}

#[test]
fn wide_characters_take_two_cells() {
    let mut terminal = emulator(40, 3);
    terminal.feed("a\u{4f60}b");
    let spans = terminal.snapshot().rows[0].clone();
    let wide = spans.iter().find(|span| span.text == "\u{4f60}").unwrap();
    assert_eq!((wide.column, wide.cells), (1, 2));
    let after = spans.iter().find(|span| span.text == "b").unwrap();
    assert_eq!(after.column, 3);
}

#[test]
fn scrolling_shows_history_and_returns_to_the_prompt() {
    let mut terminal = emulator(20, 5);
    for line in 0..40 {
        terminal.feed(&format!("line {line}\r\n"));
    }
    let bottom = terminal.snapshot().lines();
    assert!(bottom.iter().any(|line| line == "line 39"));
    terminal.scroll(10);
    assert!(terminal.is_scrolled());
    let history = terminal.snapshot().lines();
    assert!(history.iter().all(|line| line != "line 39"));
    assert!(history.iter().any(|line| line == "line 29" || line == "line 30"));
    terminal.scroll_to_bottom();
    assert!(!terminal.is_scrolled());
}

#[test]
fn a_selection_copies_the_text_it_covers() {
    let mut terminal = emulator(40, 3);
    terminal.feed("hello world");
    terminal.begin_selection(at(0, 0, CellSide::Left), false);
    terminal.extend_selection(at(4, 0, CellSide::Right));
    assert_eq!(terminal.selected_text().as_deref(), Some("hello"));
    let selected = terminal.snapshot().rows[0].iter().any(|span| span.background == Some(Palette::default().selection));
    assert!(selected);
    terminal.clear_selection();
    assert_eq!(terminal.selected_text(), None);
}

#[test]
fn resizing_changes_the_grid() {
    let mut terminal = emulator(40, 5);
    terminal.resize(GridSize { cols: 60, rows: 8 });
    assert_eq!(terminal.size(), GridSize { cols: 60, rows: 8 });
    assert_eq!(terminal.snapshot().rows.len(), 8);
}

#[test]
fn the_shells_questions_are_answered() {
    let mut terminal = emulator(40, 5);
    let replies = terminal.feed("ab\x1b[6n");
    assert_eq!(replies, vec!["\x1b[1;3R".to_owned()]);
}

#[test]
fn modes_the_shell_switches_on_are_reported() {
    let mut terminal = emulator(40, 5);
    assert!(!terminal.bracketed_paste());
    terminal.feed("\x1b[?2004h\x1b[?1h");
    assert!(terminal.bracketed_paste());
    assert!(terminal.application_cursor());
    terminal.feed("\x1b[?1049h");
    assert!(terminal.is_alternate_screen());
}
