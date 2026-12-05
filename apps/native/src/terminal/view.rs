//! One terminal tab: a shell in a pseudo-terminal whose output feeds an [`Emulator`], drawn as a GPUI canvas with
//! keyboard input, selection with copy, paste, wheel scrollback and resizing with the panel.

use std::sync::Arc;

use cucicode_terminal::{TerminalEvent, Terminals};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    canvas, div, fill, outline, point, prelude::*, px, rgb, size, App, BorderStyle, Bounds, ClipboardItem, Context, FocusHandle, Focusable, Font, FontFeatures, FontStyle, FontWeight, Hsla,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Render, ScrollEvent, SharedString, StrikethroughStyle, TextAlign, TextRun, UnderlineStyle, Window,
};

use super::emulator::Emulator;
use super::grid::{CursorCell, Snapshot, Span};
use super::keys::{key_to_text, paste_text, KeyModes, KeyModifiers};
use super::metrics::{cell_at, grid_size, wheel_lines, CellPosition, GridSize};

/// The key context the terminal view sets, which keyboard shortcuts of the window can stand aside for.
pub const KEY_CONTEXT: &str = "Terminal";
pub const FONT_SIZE: f32 = 13.0;
const LINE_HEIGHT_RATIO: f32 = 1.3;
const MEASURED_CHARACTER: char = 'm';
const PADDING: f32 = 6.0;
const CURSOR_ALPHA: f32 = 0.7;
const CURSOR_BAR_WIDTH: f32 = 2.0;
const UNDERLINE_THICKNESS: f32 = 1.0;
const EXIT_NOTICE: &str = "\r\n[the shell ended";
const EXIT_NOTICE_END: &str = "]\r\n";
const COPY_KEY: &str = "c";
const PASTE_KEY: &str = "v";
const INSERT_KEY: &str = "insert";
const UP_KEY: &str = "up";
const DOWN_KEY: &str = "down";

struct Metrics {
    cell_width: f32,
    cell_height: f32,
}

struct Frame {
    metrics: Metrics,
    origin: gpui_kit::Point<Pixels>,
    font_size: Pixels,
}

fn color(value: alacritty_terminal::vte::ansi::Rgb) -> Hsla {
    rgb((u32::from(value.r) << 16) | (u32::from(value.g) << 8) | u32::from(value.b)).into()
}

fn font(family: &SharedString, bold: bool, italic: bool) -> Font {
    Font {
        family: family.clone(),
        features: FontFeatures::default(),
        fallbacks: None,
        weight: if bold { FontWeight::BOLD } else { FontWeight::NORMAL },
        style: if italic { FontStyle::Italic } else { FontStyle::Normal },
    }
}

fn measure(window: &mut Window, family: &SharedString) -> Metrics {
    let text_system = window.text_system();
    let font_size = px(FONT_SIZE);
    let font_id = text_system.resolve_font(&font(family, false, false));
    let cell_width = text_system.advance(font_id, font_size, MEASURED_CHARACTER).map_or(FONT_SIZE * 0.6, |advance| f32::from(advance.width));
    Metrics { cell_width, cell_height: FONT_SIZE * LINE_HEIGHT_RATIO }
}

fn paint_span(span: &Span, row: usize, frame: &Frame, family: &SharedString, window: &mut Window, cx: &mut App) {
    let metrics = &frame.metrics;
    let x = frame.origin.x + px(span.column as f32 * metrics.cell_width);
    let y = frame.origin.y + px(row as f32 * metrics.cell_height);
    let width = px(span.cells as f32 * metrics.cell_width);
    if let Some(background) = span.background {
        window.paint_quad(fill(Bounds::new(point(x, y), size(width, px(metrics.cell_height))), color(background)));
    }
    let foreground = color(span.foreground);
    let run = TextRun {
        len: span.text.len(),
        font: font(family, span.bold, span.italic),
        color: foreground,
        background_color: None,
        underline: span.underline.then_some(UnderlineStyle { thickness: px(UNDERLINE_THICKNESS), color: Some(foreground), wavy: false }),
        strikethrough: span.strikeout.then_some(StrikethroughStyle { thickness: px(UNDERLINE_THICKNESS), color: Some(foreground) }),
    };
    let characters = span.text.chars().count().max(1);
    let force_width = px(span.cells as f32 * metrics.cell_width / characters as f32);
    let line = window.text_system().shape_line(span.text.clone().into(), frame.font_size, &[run], Some(force_width));
    line.paint(point(x, y), px(metrics.cell_height), TextAlign::Left, None, window, cx).ok();
}

fn paint_cursor(cursor: &CursorCell, focused: bool, frame: &Frame, window: &mut Window, color_value: Hsla) {
    let metrics = &frame.metrics;
    let origin = point(frame.origin.x + px(cursor.column as f32 * metrics.cell_width), frame.origin.y + px(cursor.row as f32 * metrics.cell_height));
    let cell = Bounds::new(origin, size(px(metrics.cell_width), px(metrics.cell_height)));
    if !focused {
        window.paint_quad(outline(cell, color_value, BorderStyle::Solid));
        return;
    }
    let translucent = Hsla { a: CURSOR_ALPHA, ..color_value };
    let bounds = match cursor.shape {
        alacritty_terminal::vte::ansi::CursorShape::Underline => {
            Bounds::new(point(origin.x, origin.y + px(metrics.cell_height - CURSOR_BAR_WIDTH)), size(px(metrics.cell_width), px(CURSOR_BAR_WIDTH)))
        }
        alacritty_terminal::vte::ansi::CursorShape::Beam => Bounds::new(origin, size(px(CURSOR_BAR_WIDTH), px(metrics.cell_height))),
        alacritty_terminal::vte::ansi::CursorShape::HollowBlock => {
            window.paint_quad(outline(cell, color_value, BorderStyle::Solid));
            return;
        }
        _ => cell,
    };
    window.paint_quad(fill(bounds, translucent));
}

/// A terminal tab: its shell, emulator and focus.
pub struct TerminalView {
    id: String,
    title: SharedString,
    terminals: Arc<Terminals>,
    emulator: Emulator,
    focus: FocusHandle,
    grid_origin: gpui_kit::Point<Pixels>,
    cell: (f32, f32),
    wheel_remainder: f32,
    selecting: bool,
    exited: bool,
}

impl TerminalView {
    /// A tab for the shell `id` that the terminals manager has already started with [`GridSize::default`].
    pub fn new(id: String, title: SharedString, terminals: Arc<Terminals>, cx: &mut Context<Self>) -> Self {
        Self {
            id,
            title,
            terminals,
            emulator: Emulator::new(GridSize::default()),
            focus: cx.focus_handle(),
            grid_origin: point(px(0.0), px(0.0)),
            cell: (FONT_SIZE * 0.6, FONT_SIZE * LINE_HEIGHT_RATIO),
            wheel_remainder: 0.0,
            selecting: false,
            exited: false,
        }
    }

    /// The id the terminal crate knows this shell by.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The tab's title.
    pub fn title(&self) -> &SharedString {
        &self.title
    }

    /// The size of the grid in columns and rows.
    pub fn size(&self) -> GridSize {
        self.emulator.size()
    }

    /// Whether the shell has ended.
    pub fn has_exited(&self) -> bool {
        self.exited
    }

    /// The visible rows as plain text, one string per row.
    pub fn lines(&self) -> Vec<String> {
        self.emulator.snapshot().lines()
    }

    /// The selected text, when something is selected.
    pub fn selection(&self) -> Option<String> {
        self.emulator.selected_text()
    }

    /// Moves keyboard focus to the terminal.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus, cx);
    }

    /// Takes what the shell printed or its end.
    pub fn receive(&mut self, event: TerminalEvent, cx: &mut Context<Self>) {
        match event {
            TerminalEvent::Output { data, .. } => {
                for reply in self.emulator.feed(&data) {
                    self.send(&reply);
                }
            }
            TerminalEvent::Exit { code, .. } => {
                self.exited = true;
                let detail = code.map(|code| format!(" with code {code}")).unwrap_or_default();
                self.emulator.feed(&format!("{EXIT_NOTICE}{detail}{EXIT_NOTICE_END}"));
            }
        }
        cx.notify();
    }

    /// Types `text` into the shell.
    pub fn send(&self, text: &str) {
        if self.exited {
            return;
        }
        if let Err(error) = self.terminals.write(&self.id, text) {
            log::warn!("typing into terminal {} failed: {error}", self.id);
        }
    }

    /// Pastes `text` the way the shell asked for it.
    pub fn paste(&mut self, text: &str, cx: &mut Context<Self>) {
        self.send(&paste_text(text, self.emulator.bracketed_paste()));
        self.emulator.scroll_to_bottom();
        cx.notify();
    }

    /// Copies the selection to the clipboard; returns whether there was one.
    pub fn copy(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(text) = self.emulator.selected_text() else {
            return false;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        true
    }

    fn paste_from_clipboard(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.paste(&text, cx);
        }
    }

    /// Fits the grid to a panel of `bounds`, and tells the shell when the size changed.
    fn fit(&mut self, bounds: Bounds<Pixels>, metrics: &Metrics, cx: &mut Context<Self>) {
        self.grid_origin = bounds.origin;
        self.cell = (metrics.cell_width, metrics.cell_height);
        let size = grid_size(f32::from(bounds.size.width), f32::from(bounds.size.height), metrics.cell_width, metrics.cell_height);
        if size == self.emulator.size() {
            return;
        }
        self.emulator.resize(size);
        if let Err(error) = self.terminals.resize(&self.id, size.cols, size.rows) {
            log::warn!("resizing terminal {} failed: {error}", self.id);
        }
        cx.notify();
    }

    fn position(&self, point: gpui_kit::Point<Pixels>) -> CellPosition {
        let relative = point - self.grid_origin;
        cell_at(f32::from(relative.x), f32::from(relative.y), self.cell.0, self.cell.1, self.emulator.size())
    }

    fn shortcut(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let keystroke = &event.keystroke;
        let modifiers = &keystroke.modifiers;
        let key = keystroke.key.as_str();
        let copy_chord = (modifiers.control && modifiers.shift || modifiers.platform) && key == COPY_KEY;
        let paste_chord = (modifiers.control && modifiers.shift || modifiers.platform) && key == PASTE_KEY || modifiers.shift && key == INSERT_KEY;
        if copy_chord || modifiers.control && !modifiers.shift && key == COPY_KEY && self.emulator.selected_text().is_some() {
            self.copy(cx);
            self.emulator.clear_selection();
            cx.notify();
            return true;
        }
        if paste_chord {
            self.paste_from_clipboard(cx);
            return true;
        }
        modifiers.platform
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.shortcut(event, cx) {
            cx.stop_propagation();
            return;
        }
        let keystroke = &event.keystroke;
        let modifiers = KeyModifiers { control: keystroke.modifiers.control, alt: keystroke.modifiers.alt, shift: keystroke.modifiers.shift };
        let modes = KeyModes { application_cursor: self.emulator.application_cursor() };
        if let Some(text) = key_to_text(&keystroke.key, keystroke.key_char.as_deref(), modifiers, modes) {
            self.emulator.scroll_to_bottom();
            self.emulator.clear_selection();
            self.send(&text);
            cx.notify();
            cx.stop_propagation();
        }
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        match event.button {
            MouseButton::Left => {
                let position = self.position(event.position);
                self.emulator.begin_selection(position, event.modifiers.alt);
                self.selecting = true;
            }
            MouseButton::Right => {
                if self.copy(cx) {
                    self.emulator.clear_selection();
                } else {
                    self.paste_from_clipboard(cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.selecting && event.dragging() {
            let position = self.position(event.position);
            self.emulator.extend_selection(position);
            cx.notify();
        }
    }

    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    fn wheel(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delta = f32::from(event.delta.pixel_delta(px(self.cell.1)).y);
        let (lines, remainder) = wheel_lines(delta, self.wheel_remainder, self.cell.1);
        self.wheel_remainder = remainder;
        if lines == 0 {
            return;
        }
        if self.emulator.is_alternate_screen() {
            let key = if lines > 0 { UP_KEY } else { DOWN_KEY };
            let modes = KeyModes { application_cursor: self.emulator.application_cursor() };
            for _ in 0..lines.unsigned_abs() {
                if let Some(text) = key_to_text(key, None, KeyModifiers::default(), modes) {
                    self.send(&text);
                }
            }
        } else {
            self.emulator.scroll(lines);
        }
        cx.notify();
    }

    fn drawing(&self, snapshot: Snapshot, focused: bool, family: SharedString, view: gpui_kit::Entity<Self>) -> impl IntoElement {
        let palette = *self.emulator.palette();
        canvas(
            move |bounds, window, cx| {
                let metrics = measure(window, &family);
                view.update(cx, |terminal, cx| terminal.fit(bounds, &metrics, cx));
                (Frame { metrics, origin: bounds.origin, font_size: px(FONT_SIZE) }, family)
            },
            move |bounds, (frame, family), window, cx| {
                window.paint_quad(fill(bounds, color(palette.background)));
                for (row, spans) in snapshot.rows.iter().enumerate() {
                    for span in spans {
                        paint_span(span, row, &frame, &family, window, cx);
                    }
                }
                if let Some(cursor) = &snapshot.cursor {
                    paint_cursor(cursor, focused, &frame, window, color(palette.cursor));
                }
            },
        )
        .size_full()
    }
}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let family = cx.theme().mono_font_family.clone();
        let background = color(self.emulator.palette().background);
        let focused = self.focus.is_focused(window);
        let drawing = self.drawing(self.emulator.snapshot(), focused, family, cx.entity());
        div()
            .size_full()
            .p(px(PADDING))
            .bg(background)
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_scroll(cx.listener(Self::wheel))
            .child(drawing)
    }
}
