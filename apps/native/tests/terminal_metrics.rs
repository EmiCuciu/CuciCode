use cucicode_native::terminal::metrics::{cell_at, grid_size, wheel_lines, CellSide, GridSize, DEFAULT_COLS, DEFAULT_ROWS, MAX_COLS, MIN_COLS, MIN_ROWS};

#[test]
fn the_panel_size_becomes_whole_columns_and_rows() {
    assert_eq!(grid_size(800.0, 300.0, 8.0, 20.0), GridSize { cols: 100, rows: 15 });
    assert_eq!(grid_size(805.0, 319.0, 8.0, 20.0), GridSize { cols: 100, rows: 15 });
}

#[test]
fn tiny_and_huge_panels_are_kept_inside_the_limits() {
    assert_eq!(grid_size(10.0, 5.0, 8.0, 20.0), GridSize { cols: MIN_COLS, rows: MIN_ROWS });
    assert_eq!(grid_size(100_000.0, 100.0, 8.0, 20.0).cols, MAX_COLS);
    assert_eq!(grid_size(800.0, 300.0, 0.0, 0.0), GridSize { cols: DEFAULT_COLS, rows: DEFAULT_ROWS });
}

#[test]
fn a_pixel_maps_to_a_cell_and_the_nearer_side() {
    let size = GridSize { cols: 80, rows: 24 };
    let left = cell_at(17.0, 45.0, 8.0, 20.0, size);
    assert_eq!((left.col, left.row, left.side), (2, 2, CellSide::Left));
    let right = cell_at(22.0, 45.0, 8.0, 20.0, size);
    assert_eq!((right.col, right.side), (2, CellSide::Right));
}

#[test]
fn a_pixel_outside_the_grid_is_clamped_to_its_edge() {
    let size = GridSize { cols: 80, rows: 24 };
    let beyond = cell_at(10_000.0, 10_000.0, 8.0, 20.0, size);
    assert_eq!((beyond.col, beyond.row), (79, 23));
    let before = cell_at(-5.0, -5.0, 8.0, 20.0, size);
    assert_eq!((before.col, before.row), (0, 0));
}

#[test]
fn wheel_pixels_add_up_to_whole_lines() {
    assert_eq!(wheel_lines(45.0, 0.0, 20.0), (2, 5.0));
    assert_eq!(wheel_lines(10.0, 5.0, 20.0), (0, 15.0));
    assert_eq!(wheel_lines(10.0, 15.0, 20.0), (1, 5.0));
    assert_eq!(wheel_lines(-45.0, 0.0, 20.0), (-2, -5.0));
}
