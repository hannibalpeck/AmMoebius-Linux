//! Selections and the block clipboard.

use crate::basics::{Cell, CellBlock};
use crate::document::TextDocument;
use crate::font::CharacterLayout;

/// A cell change: index into `cells`, and the new cell.
pub type Change = (usize, Cell);

/// Clipboard type for blocks copied in AmMoebius (keeps colours). Same JSON as the Mac version.
pub const CELLBLOCK_MIME: &str = "application/x-ammoebius-cellblock";

/// A rectangle of cells, inclusive of both corners.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellRect {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
}

impl CellRect {
    pub fn new(x: i64, y: i64, width: i64, height: i64) -> CellRect {
        CellRect { x, y, width: width.max(1), height: height.max(1) }
    }

    /// The rectangle with these two cells as opposite corners.
    pub fn from_corners(a: (i64, i64), b: (i64, i64)) -> CellRect {
        CellRect::new(a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs() + 1, (a.1 - b.1).abs() + 1)
    }

    pub fn max_x(&self) -> i64 {
        self.x + self.width - 1
    }
    pub fn max_y(&self) -> i64 {
        self.y + self.height - 1
    }

    pub fn contains(&self, x: i64, y: i64) -> bool {
        x >= self.x && x <= self.max_x() && y >= self.y && y <= self.max_y()
    }

    /// The part inside a canvas of this size, or None if none of it is.
    pub fn clipped(&self, columns: usize, rows: usize) -> Option<CellRect> {
        let (x0, y0) = (self.x.max(0), self.y.max(0));
        let (x1, y1) = (self.max_x().min(columns as i64 - 1), self.max_y().min(rows as i64 - 1));
        if x1 < x0 || y1 < y0 {
            return None;
        }
        Some(CellRect::new(x0, y0, x1 - x0 + 1, y1 - y0 + 1))
    }
}

impl TextDocument {
    /// The cells inside `rect` (clipped to the canvas).
    pub fn block(&self, rect: CellRect) -> CellBlock {
        let Some(r) = rect.clipped(self.columns, self.rows) else {
            return CellBlock { columns: 0, rows: 0, cells: Vec::new() };
        };
        let mut cells = Vec::with_capacity((r.width * r.height) as usize);
        for y in r.y..=r.max_y() {
            for x in r.x..=r.max_x() {
                cells.push(self.get(x as usize, y as usize));
            }
        }
        CellBlock { columns: r.width as usize, rows: r.height as usize, cells }
    }

    /// Cell changes that put `block` with its top-left corner at (x, y). Parts outside the canvas are dropped,
    /// and cells that already match are left out.
    pub fn paste_changes(&self, block: &CellBlock, x: i64, y: i64) -> Vec<Change> {
        let mut changes = Vec::new();
        for by in 0..block.rows {
            for bx in 0..block.columns {
                let (cx, cy) = (x + bx as i64, y + by as i64);
                if !self.contains(cx, cy) {
                    continue;
                }
                let cell = block.cells[by * block.columns + bx];
                if self.get(cx as usize, cy as usize) != cell {
                    changes.push((self.index(cx as usize, cy as usize), cell));
                }
            }
        }
        changes
    }

    /// Cell changes that blank everything inside `rect`.
    pub fn clear_changes(&self, rect: CellRect) -> Vec<Change> {
        let Some(r) = rect.clipped(self.columns, self.rows) else { return Vec::new() };
        let mut changes = Vec::new();
        for y in r.y..=r.max_y() {
            for x in r.x..=r.max_x() {
                let (x, y) = (x as usize, y as usize);
                if self.get(x, y) != Cell::BLANK {
                    changes.push((self.index(x, y), Cell::BLANK));
                }
            }
        }
        changes
    }

    /// Cell changes that write plain text with its first character at (x, y): one line per row, in the given
    /// colours. Characters the font doesn't have are skipped; nothing beyond a line's end is touched.
    /// Also returns the rectangle the text covers.
    pub fn text_changes(&self, text: &str, x: i64, y: i64, fg: u32, bg: u32) -> (Vec<Change>, CellRect) {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let lines: Vec<&str> = normalized.split('\n').collect();
        let mut changes = Vec::new();
        let mut widest = 1;
        for (row, line) in lines.iter().enumerate() {
            let mut column = 0i64;
            for ch in line.chars() {
                if ch == '\t' {
                    column += 1;
                    continue;
                }
                let (cx, cy) = (x + column, y + row as i64);
                column += 1;
                if !self.contains(cx, cy) {
                    continue;
                }
                let Some(code) = self.font.layout.encode(ch) else { continue };
                let cell = Cell::new(code, fg, bg);
                if self.get(cx as usize, cy as usize) != cell {
                    changes.push((self.index(cx as usize, cy as usize), cell));
                }
            }
            widest = widest.max(column);
        }
        let height = if lines.last().map_or(false, |l| l.is_empty()) { lines.len() - 1 } else { lines.len() }.max(1);
        (changes, CellRect::new(x, y, widest, height as i64))
    }
}

impl CellBlock {
    /// JSON, the same as the Mac version: {"columns", "rows", "cells": [code, fg, bg, style, ...]}.
    pub fn encoded(&self) -> Vec<u8> {
        let flat: Vec<u32> = self.cells.iter().flat_map(|c| [c.code as u32, c.fg, c.bg, c.style as u32]).collect();
        serde_json::to_vec(&serde_json::json!({ "columns": self.columns, "rows": self.rows, "cells": flat }))
            .unwrap_or_default()
    }

    pub fn decode(data: &[u8]) -> Option<CellBlock> {
        let v: serde_json::Value = serde_json::from_slice(data).ok()?;
        let columns = v.get("columns")?.as_u64()? as usize;
        let rows = v.get("rows")?.as_u64()? as usize;
        let flat = v.get("cells")?.as_array()?;
        // Four numbers per cell (code, fg, bg, style); blocks from older versions have three.
        if columns == 0 || rows == 0 || columns * rows > 10_000_000 {
            return None;
        }
        let step = flat.len() / (columns * rows);
        if (step != 3 && step != 4) || flat.len() != columns * rows * step {
            return None;
        }
        let n: Vec<u64> = flat.iter().map(|x| x.as_u64()).collect::<Option<_>>()?;
        let cells = n
            .chunks(step)
            .map(|c| Cell::styled(c[0] as u8, c[1] as u32, c[2] as u32, if step == 4 { c[3] as u8 } else { 0 }))
            .collect();
        Some(CellBlock { columns, rows, cells })
    }

    /// The block as text, one line per row, without trailing spaces.
    pub fn text(&self, layout: CharacterLayout) -> String {
        (0..self.rows)
            .map(|y| {
                let line: String = (0..self.columns).map(|x| layout.decode(self.cells[y * self.columns + x].code)).collect();
                line.trim_end_matches(' ').to_string()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}
