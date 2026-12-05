//! Pure geometry of the terminal grid: how many columns and rows fit a panel, which cell a pixel falls in, and how wheel
//! pixels turn into whole lines.

use alacritty_terminal::grid::Dimensions;

pub const DEFAULT_COLS: u16 = 80;
pub const DEFAULT_ROWS: u16 = 24;
pub const MIN_COLS: u16 = 10;
pub const MIN_ROWS: u16 = 2;
pub const MAX_COLS: u16 = 500;
pub const MAX_ROWS: u16 = 200;
const HALF_CELL: f32 = 0.5;

/// Columns and rows of a terminal grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridSize {
    pub cols: u16,
    pub rows: u16,
}

impl Default for GridSize {
    fn default() -> Self {
        Self { cols: DEFAULT_COLS, rows: DEFAULT_ROWS }
    }
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        usize::from(self.rows)
    }

    fn screen_lines(&self) -> usize {
        usize::from(self.rows)
    }

    fn columns(&self) -> usize {
        usize::from(self.cols)
    }
}

/// Which half of a cell a pixel falls in; selections start on the nearer edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellSide {
    Left,
    Right,
}

/// A cell of the visible grid, counted from the top left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellPosition {
    pub col: usize,
    pub row: usize,
    pub side: CellSide,
}

/// The size in columns and rows of a panel `width` by `height` pixels wide, for cells `cell_width` by `cell_height`.
pub fn grid_size(width: f32, height: f32, cell_width: f32, cell_height: f32) -> GridSize {
    if cell_width <= 0.0 || cell_height <= 0.0 {
        return GridSize::default();
    }
    let cols = (width.max(0.0) / cell_width).floor().min(f32::from(MAX_COLS)) as u16;
    let rows = (height.max(0.0) / cell_height).floor().min(f32::from(MAX_ROWS)) as u16;
    GridSize { cols: cols.max(MIN_COLS), rows: rows.max(MIN_ROWS) }
}

/// The cell under a point `x`, `y` pixels from the grid's top left corner, kept inside the grid.
pub fn cell_at(x: f32, y: f32, cell_width: f32, cell_height: f32, size: GridSize) -> CellPosition {
    if cell_width <= 0.0 || cell_height <= 0.0 {
        return CellPosition { col: 0, row: 0, side: CellSide::Left };
    }
    let column = (x / cell_width).max(0.0);
    let col = (column.floor() as usize).min(usize::from(size.cols).saturating_sub(1));
    let row = ((y / cell_height).max(0.0).floor() as usize).min(usize::from(size.rows).saturating_sub(1));
    let side = if column.fract() < HALF_CELL { CellSide::Left } else { CellSide::Right };
    CellPosition { col, row, side }
}

/// Whole lines for a wheel movement of `pixels` plus what was left over before; returns the lines and the new remainder.
pub fn wheel_lines(pixels: f32, remainder: f32, cell_height: f32) -> (i32, f32) {
    if cell_height <= 0.0 {
        return (0, 0.0);
    }
    let total = pixels + remainder;
    let lines = (total / cell_height).trunc();
    (lines as i32, total - lines * cell_height)
}
