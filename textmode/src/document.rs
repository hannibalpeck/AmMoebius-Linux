use crate::basics::{Cell, CellBlock, Rgb, EGA};
use crate::font::{BitmapFont, FontLibrary};

/// SAUCE metadata kept with a document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SauceInfo {
    pub title: String,
    pub author: String,
    pub group: String,
    pub comments: String,
}

/// A text-mode drawing. Cloning gives a complete snapshot (handy for undo).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextDocument {
    pub columns: usize,
    pub rows: usize,
    pub cells: Vec<Cell>,
    pub palette: Vec<Rgb>,
    pub font: BitmapFont,
    pub ice_colors: bool,
    pub use_9px_font: bool,
    pub sauce: SauceInfo,
    /// Saved as Amiga ANSI: bold is a text style, not the bright colours. Set when reading such a file
    /// or saving as Amiga ANSI, so a plain Save keeps the format.
    pub amiga_ansi: bool,
}

impl TextDocument {
    /// A blank drawing in the default font (Amiga Topaz), standard palette, ice colours on.
    pub fn new(columns: usize, rows: usize) -> TextDocument {
        Self::with_font(columns, rows, FontLibrary::default_font())
    }

    pub fn with_font(columns: usize, rows: usize, font: BitmapFont) -> TextDocument {
        TextDocument {
            columns,
            rows,
            cells: vec![Cell::BLANK; columns * rows],
            palette: EGA.to_vec(),
            font,
            ice_colors: true,
            use_9px_font: false,
            sauce: SauceInfo::default(),
            amiga_ansi: false,
        }
    }

    #[inline]
    pub fn get(&self, x: usize, y: usize) -> Cell {
        self.cells[y * self.columns + x]
    }

    #[inline]
    pub fn set(&mut self, x: usize, y: usize, cell: Cell) {
        let i = y * self.columns + x;
        self.cells[i] = cell;
    }

    #[inline]
    pub fn index(&self, x: usize, y: usize) -> usize {
        y * self.columns + x
    }

    pub fn contains(&self, x: i64, y: i64) -> bool {
        x >= 0 && y >= 0 && (x as usize) < self.columns && (y as usize) < self.rows
    }

    /// RGB for a palette index (falls back to black for out-of-range indexes).
    pub fn color(&self, index: u32) -> Rgb {
        self.palette.get(index as usize).copied().unwrap_or(Rgb::BLACK)
    }

    /// Change the canvas size, keeping the top-left content (same as Moebius).
    pub fn resize(&mut self, columns: usize, rows: usize) {
        let mut cells = vec![Cell::BLANK; columns * rows];
        for y in 0..self.rows.min(rows) {
            for x in 0..self.columns.min(columns) {
                cells[y * columns + x] = self.cells[y * self.columns + x];
            }
        }
        self.columns = columns;
        self.rows = rows;
        self.cells = cells;
    }

    /// Insert a block as new rows directly below row `y` (-1 for the top). Rows below move down and the
    /// canvas grows. Columns past the canvas width are cut off. Returns the first inserted row.
    pub fn insert_rows(&mut self, block: &CellBlock, below: i64) -> usize {
        let start = ((below + 1).max(0) as usize).min(self.rows);
        let new_rows = self.rows + block.rows;
        let mut cells = Vec::with_capacity(self.columns * new_rows);
        for row in 0..new_rows {
            for x in 0..self.columns {
                if row < start {
                    cells.push(self.cells[row * self.columns + x]);
                } else if row < start + block.rows {
                    cells.push(if x < block.columns { block.cells[(row - start) * block.columns + x] } else { Cell::BLANK });
                } else {
                    cells.push(self.cells[(row - block.rows) * self.columns + x]);
                }
            }
        }
        self.rows = new_rows;
        self.cells = cells;
        start
    }

    /// Insert an empty row at `y`; everything from `y` down moves one row down.
    /// Like Moebius the canvas keeps its size, but only if the bottom row is empty:
    /// if something is drawn there, the canvas grows by one row so nothing is lost.
    /// Returns true if the canvas grew.
    pub fn insert_row(&mut self, y: usize) -> bool {
        if y >= self.rows {
            return false;
        }
        let c = self.columns;
        let last_used = self.cells[(self.rows - 1) * c..self.rows * c].iter().any(|cell| !cell.is_blank());
        let blank = vec![Cell::BLANK; c];
        self.cells.splice(y * c..y * c, blank);
        if last_used {
            self.rows += 1;
            true
        } else {
            self.cells.truncate(self.rows * c);
            false
        }
    }

    /// Delete the row at `y`; everything below moves one row up and an empty row is added at the bottom
    /// (the canvas keeps its size, like Moebius).
    pub fn delete_row(&mut self, y: usize) {
        if y >= self.rows {
            return;
        }
        let c = self.columns;
        self.cells.drain(y * c..(y + 1) * c);
        self.cells.extend(std::iter::repeat(Cell::BLANK).take(c));
    }

    /// A copy for display like the Amiga Workbench (Amiga Mode): every cell gets the `background` colour
    /// behind it and its character in the `text` colour, whatever colours the file uses.
    pub fn workbench_view(&self, background: Rgb, text: Rgb) -> TextDocument {
        let mut copy = self.clone();
        copy.palette = vec![background, text];
        copy.ice_colors = true;
        for c in copy.cells.iter_mut() {
            c.fg = 1;
            c.bg = 0;
        }
        copy
    }

    /// Centres the content of `rect` as one block: everything from the leftmost to the rightmost non-blank
    /// column in those rows moves sideways together, so the space left and right of it on the line is equal
    /// (one more on the right when it doesn't divide evenly). The moved block overwrites what it lands on.
    /// Returns the cell changes and how far the block moved, or None if it's empty or already centred.
    pub fn centered_block(&self, rect: crate::clipboard::CellRect) -> Option<(Vec<(usize, Cell)>, i64)> {
        let r = rect.clipped(self.columns, self.rows)?;
        let (mut first, mut last) = (i64::MAX, -1i64);
        for y in r.y..=r.max_y() {
            for x in r.x..=r.max_x() {
                if !self.get(x as usize, y as usize).is_blank() {
                    first = first.min(x);
                    last = last.max(x);
                }
            }
        }
        if last < 0 {
            return None;
        }
        let width = last - first + 1;
        let offset = (self.columns as i64 - width) / 2 - first;
        if offset == 0 {
            return None;
        }
        let mut moved = self.clone();
        for y in r.y..=r.max_y() {
            for x in first..=last {
                moved.set(x as usize, y as usize, Cell::BLANK);
            }
        }
        for y in r.y..=r.max_y() {
            for x in first..=last {
                moved.set((x + offset) as usize, y as usize, self.get(x as usize, y as usize));
            }
        }
        let mut changes = Vec::new();
        for y in r.y..=r.max_y() {
            for x in 0..self.columns {
                let (y, c) = (y as usize, moved.get(x, y as usize));
                if c != self.get(x, y) {
                    changes.push((self.index(x, y), c));
                }
            }
        }
        Some((changes, offset))
    }

    /// A copy for display with every pure black palette colour shown as `color`.
    pub fn replacing_black(&self, color: Rgb) -> TextDocument {
        let mut copy = self.clone();
        for c in copy.palette.iter_mut() {
            if *c == Rgb::BLACK {
                *c = color;
            }
        }
        copy
    }

    /// Row `y` with its content centred: everything from the first to the last non-blank cell, moved so the
    /// space left and right is equal (one more on the right when it doesn't divide evenly).
    /// None if the row is empty or already centred.
    pub fn centered_row(&self, y: usize) -> Option<Vec<Cell>> {
        if y >= self.rows {
            return None;
        }
        let row = &self.cells[y * self.columns..(y + 1) * self.columns];
        let first = row.iter().position(|c| !c.is_blank())?;
        let last = row.iter().rposition(|c| !c.is_blank())?;
        let width = last - first + 1;
        let start = (self.columns - width) / 2;
        if start == first {
            return None;
        }
        let mut result = vec![Cell::BLANK; self.columns];
        result[start..start + width].copy_from_slice(&row[first..=last]);
        Some(result)
    }

    /// The whole drawing as a block with empty rows at the bottom removed.
    /// (The ANSI loader pads short files to 25 rows.)
    pub fn trimmed_block(&self) -> CellBlock {
        let mut used = self.rows;
        while used > 0 && self.cells[(used - 1) * self.columns..used * self.columns].iter().all(Cell::is_blank) {
            used -= 1;
        }
        CellBlock { columns: self.columns, rows: used, cells: self.cells[..used * self.columns].to_vec() }
    }
}
