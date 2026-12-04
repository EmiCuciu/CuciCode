//! The terminal's colors: the sixteen ANSI colors, the 6x6x6 cube and the gray ramp of the 256-color mode, and the
//! defaults, resolved from what the grid's cells hold.

use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};

const ANSI_COLORS: [Rgb; 16] = [
    Rgb { r: 0x1e, g: 0x1e, b: 0x1e },
    Rgb { r: 0xcd, g: 0x31, b: 0x31 },
    Rgb { r: 0x0d, g: 0xbc, b: 0x79 },
    Rgb { r: 0xe5, g: 0xe5, b: 0x10 },
    Rgb { r: 0x24, g: 0x72, b: 0xc8 },
    Rgb { r: 0xbc, g: 0x3f, b: 0xbc },
    Rgb { r: 0x11, g: 0xa8, b: 0xcd },
    Rgb { r: 0xe5, g: 0xe5, b: 0xe5 },
    Rgb { r: 0x66, g: 0x66, b: 0x66 },
    Rgb { r: 0xf1, g: 0x4c, b: 0x4c },
    Rgb { r: 0x23, g: 0xd1, b: 0x8b },
    Rgb { r: 0xf5, g: 0xf5, b: 0x43 },
    Rgb { r: 0x3b, g: 0x8e, b: 0xea },
    Rgb { r: 0xd6, g: 0x70, b: 0xd6 },
    Rgb { r: 0x29, g: 0xb8, b: 0xdb },
    Rgb { r: 0xff, g: 0xff, b: 0xff },
];
const DEFAULT_FOREGROUND: Rgb = Rgb { r: 0xcc, g: 0xcc, b: 0xcc };
const DEFAULT_BACKGROUND: Rgb = Rgb { r: 0x14, g: 0x14, b: 0x16 };
const CURSOR_COLOR: Rgb = Rgb { r: 0xe5, g: 0xe5, b: 0xe5 };
const SELECTION_BACKGROUND: Rgb = Rgb { r: 0x26, g: 0x4f, b: 0x78 };
const CUBE_START: u8 = 16;
const GRAY_START: u8 = 232;
const CUBE_LEVELS: u8 = 6;
const CUBE_BASE: u8 = 55;
const CUBE_STEP: u8 = 40;
const GRAY_BASE: u8 = 8;
const GRAY_STEP: u8 = 10;
const DIM_NUMERATOR: u16 = 2;
const DIM_DENOMINATOR: u16 = 3;
const DIM_OFFSET: usize = NamedColor::DimBlack as usize - NamedColor::Black as usize;
const FIRST_DIM: usize = NamedColor::DimBlack as usize;
const LAST_DIM: usize = NamedColor::DimWhite as usize;

/// What a cell's color is drawn as: a foreground, background, cursor or selection color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub foreground: Rgb,
    pub background: Rgb,
    pub cursor: Rgb,
    pub selection: Rgb,
}

impl Default for Palette {
    fn default() -> Self {
        Self { foreground: DEFAULT_FOREGROUND, background: DEFAULT_BACKGROUND, cursor: CURSOR_COLOR, selection: SELECTION_BACKGROUND }
    }
}

fn dim(color: Rgb) -> Rgb {
    let scale = |channel: u8| (u16::from(channel) * DIM_NUMERATOR / DIM_DENOMINATOR) as u8;
    Rgb { r: scale(color.r), g: scale(color.g), b: scale(color.b) }
}

fn cube_level(step: u8) -> u8 {
    if step == 0 {
        0
    } else {
        CUBE_BASE + CUBE_STEP * step
    }
}

fn indexed(index: u8) -> Rgb {
    match index {
        0..CUBE_START => ANSI_COLORS[usize::from(index)],
        CUBE_START..GRAY_START => {
            let offset = index - CUBE_START;
            Rgb { r: cube_level(offset / (CUBE_LEVELS * CUBE_LEVELS)), g: cube_level(offset / CUBE_LEVELS % CUBE_LEVELS), b: cube_level(offset % CUBE_LEVELS) }
        }
        GRAY_START.. => {
            let level = GRAY_BASE + GRAY_STEP * (index - GRAY_START);
            Rgb { r: level, g: level, b: level }
        }
    }
}

impl Palette {
    /// The color a cell's foreground or background setting stands for.
    pub fn resolve(&self, color: Color) -> Rgb {
        match color {
            Color::Spec(rgb) => rgb,
            Color::Indexed(index) => indexed(index),
            Color::Named(named) => self.named(named),
        }
    }

    fn named(&self, named: NamedColor) -> Rgb {
        let value = named as usize;
        match named {
            NamedColor::Foreground | NamedColor::BrightForeground => self.foreground,
            NamedColor::DimForeground => dim(self.foreground),
            NamedColor::Background => self.background,
            NamedColor::Cursor => self.cursor,
            _ if (FIRST_DIM..=LAST_DIM).contains(&value) => dim(ANSI_COLORS[value - DIM_OFFSET]),
            _ => ANSI_COLORS.get(value).copied().unwrap_or(self.foreground),
        }
    }

    /// Dims a color the way the faint attribute asks.
    pub fn dimmed(&self, color: Rgb) -> Rgb {
        dim(color)
    }
}
