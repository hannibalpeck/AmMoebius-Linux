use std::fmt;

/// Text styles drawn the way the Amiga console draws them (bit flags). Only ANSI files can store them.
pub mod style {
    /// Drawn twice, one pixel apart (thicker).
    pub const BOLD: u8 = 1;
    /// Slanted to the right.
    pub const ITALIC: u8 = 2;
    /// A line on the bottom pixel row.
    pub const UNDERLINE: u8 = 4;
}

/// One character cell: a byte code plus foreground and background palette indexes, and `style`
/// (bold / italic / underline bits, see `style`).
/// Indexes 0-15 are the standard colours in EGA/BIN order (0 black, 1 blue, 2 green, 3 cyan, 4 red...).
/// ANSI files with 24-bit colour can add palette entries above 15.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Cell {
    pub code: u8,
    pub fg: u32,
    pub bg: u32,
    pub style: u8,
}

impl Cell {
    pub const BLANK: Cell = Cell { code: 32, fg: 7, bg: 0, style: 0 };

    pub const fn new(code: u8, fg: u32, bg: u32) -> Cell {
        Cell { code, fg, bg, style: 0 }
    }

    pub const fn styled(code: u8, fg: u32, bg: u32, style: u8) -> Cell {
        Cell { code, fg, bg, style }
    }

    /// A character in the default colours (light grey on black).
    pub const fn ch(code: u8) -> Cell {
        Cell { code, fg: 7, bg: 0, style: 0 }
    }

    /// True for a space or NUL on a black background, without an underline.
    pub fn is_blank(&self) -> bool {
        (self.code == 32 || self.code == 0) && self.bg == 0 && self.style & style::UNDERLINE == 0
    }
}

impl Default for Cell {
    fn default() -> Self {
        Cell::BLANK
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Rgb {
        Rgb { r, g, b }
    }
    pub const BLACK: Rgb = Rgb::new(0, 0, 0);
}

/// Workbench 3.1's blue (colour 3 of its default palette, $68B; read from the Kickstart 3.1 ROM).
pub const WORKBENCH_BLUE: Rgb = Rgb::new(0x66, 0x88, 0xBB);

/// The standard 16 colours in EGA/BIN order, as used by Moebius.
pub const EGA: [Rgb; 16] = [
    Rgb::new(0x00, 0x00, 0x00), Rgb::new(0x00, 0x00, 0xAA), Rgb::new(0x00, 0xAA, 0x00), Rgb::new(0x00, 0xAA, 0xAA),
    Rgb::new(0xAA, 0x00, 0x00), Rgb::new(0xAA, 0x00, 0xAA), Rgb::new(0xAA, 0x55, 0x00), Rgb::new(0xAA, 0xAA, 0xAA),
    Rgb::new(0x55, 0x55, 0x55), Rgb::new(0x55, 0x55, 0xFF), Rgb::new(0x55, 0xFF, 0x55), Rgb::new(0x55, 0xFF, 0xFF),
    Rgb::new(0xFF, 0x55, 0x55), Rgb::new(0xFF, 0x55, 0xFF), Rgb::new(0xFF, 0xFF, 0x55), Rgb::new(0xFF, 0xFF, 0xFF),
];

/// ANSI colour numbers and EGA indexes differ for blue/red and cyan/yellow. The mapping is its own inverse.
pub fn ega_to_ansi(index: u32) -> u32 {
    match index {
        1 => 4,
        3 => 6,
        4 => 1,
        6 => 3,
        9 => 12,
        11 => 14,
        12 => 9,
        14 => 11,
        other => other,
    }
}

/// Index of the closest of the 16 standard colours.
pub fn closest_ega(rgb: Rgb) -> u32 {
    let mut best = 0;
    let mut best_distance = i32::MAX;
    for (i, c) in EGA.iter().enumerate() {
        let dr = c.r as i32 - rgb.r as i32;
        let dg = c.g as i32 - rgb.g as i32;
        let db = c.b as i32 - rgb.b as i32;
        let d = dr * dr + dg * dg + db * db;
        if d < best_distance {
            best_distance = d;
            best = i as u32;
        }
    }
    best
}

/// A rectangular block of cells (import, clipboard).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellBlock {
    pub columns: usize,
    pub rows: usize,
    pub cells: Vec<Cell>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    UnexpectedHeader(String),
    Unsupported(String),
    CannotSave(String),
    Io(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::UnexpectedHeader(m) | Error::Unsupported(m) | Error::CannotSave(m) | Error::Io(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e.to_string())
    }
}
