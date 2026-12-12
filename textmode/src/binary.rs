//! BIN (raw character/attribute pairs) and XBin, ported from Moebius (binary_text.js, xbin.js).

use crate::basics::{closest_ega, Cell, Error, Rgb, EGA};
use crate::document::{SauceInfo, TextDocument};
use crate::font::{BitmapFont, CharacterLayout, FontLibrary};
use crate::sauce::{SauceDataType, SauceRecord};

pub struct BinFormat;

impl BinFormat {
    pub fn read(bytes: &[u8]) -> TextDocument {
        let sauce = SauceRecord::parse(bytes);
        let content = &bytes[..sauce.as_ref().map_or(bytes.len(), |s| s.file_size.min(bytes.len()))];
        let columns = sauce.as_ref().and_then(|s| s.columns).unwrap_or(80);
        let rows = ((content.len() as f64 / columns as f64 / 2.0).ceil() as usize).max(1);
        let mut doc = TextDocument::new(columns, rows);
        doc.cells = cells_from(content, columns * rows);
        doc.ice_colors = sauce.as_ref().map_or(false, |s| s.ice_colors);
        doc.use_9px_font = sauce.as_ref().map_or(false, |s| s.use_9px_font);
        doc.font = FontLibrary::font(sauce.as_ref().map_or("Default", |s| s.font_name.as_str()))
            .unwrap_or_else(FontLibrary::default_font);
        if let Some(s) = sauce {
            doc.sauce = SauceInfo { title: s.title, author: s.author, group: s.group, comments: s.comments };
        }
        doc
    }

    pub fn write(doc: &TextDocument, include_sauce: bool, date: &str) -> Result<Vec<u8>, Error> {
        if doc.columns % 2 != 0 {
            return Err(Error::CannotSave(
                "A BIN file needs an even number of columns. Resize the canvas or save as XBin.".into(),
            ));
        }
        let mut out = pairs(doc);
        if include_sauce {
            let len = out.len();
            out.extend(SauceRecord::trailer(doc, SauceDataType::Bin, len, date));
        }
        Ok(out)
    }
}

/// Character/attribute pairs to cells; missing data becomes blank cells.
pub(crate) fn cells_from(bytes: &[u8], count: usize) -> Vec<Cell> {
    (0..count)
        .map(|n| {
            let j = n * 2;
            if j + 1 < bytes.len() {
                let attr = bytes[j + 1];
                Cell::new(bytes[j], (attr & 0x0F) as u32, (attr >> 4) as u32)
            } else {
                Cell::BLANK
            }
        })
        .collect()
}

/// Cells to character/attribute pairs. Colours above 15 are replaced by the closest standard colour.
pub(crate) fn pairs(doc: &TextDocument) -> Vec<u8> {
    let clamp = |index: u32| -> u8 { if index < 16 { index as u8 } else { closest_ega(doc.color(index)) as u8 } };
    let mut out = Vec::with_capacity(doc.cells.len() * 2);
    for cell in &doc.cells {
        out.push(cell.code);
        out.push(clamp(cell.bg) << 4 | clamp(cell.fg));
    }
    out
}

pub struct XBinFormat;

fn six_to_eight(v: u8) -> u8 {
    (v << 2) | ((v & 0x30) >> 4)
}

impl XBinFormat {
    pub fn read(bytes: &[u8]) -> Result<TextDocument, Error> {
        let sauce = SauceRecord::parse(bytes);
        let b = &bytes[..sauce.as_ref().map_or(bytes.len(), |s| s.file_size.min(bytes.len()))];
        if b.len() < 11 || &b[0..4] != b"XBIN" || b[4] != 0x1A {
            return Err(Error::UnexpectedHeader("This is not an XBin file (unexpected header).".into()));
        }
        let columns = b[5] as usize | (b[6] as usize) << 8;
        let rows = b[7] as usize | (b[8] as usize) << 8;
        let font_height = if b[9] == 0 { 16 } else { b[9] as usize };
        let flags = b[10];
        let has_palette = flags & 1 == 1;
        let has_font = (flags >> 1) & 1 == 1;
        let compressed = (flags >> 2) & 1 == 1;
        let ice_colors = (flags >> 3) & 1 == 1;
        if (flags >> 4) & 1 == 1 {
            return Err(Error::Unsupported("XBin files with 512-character fonts aren't supported.".into()));
        }
        if columns == 0 || rows == 0 {
            return Err(Error::UnexpectedHeader("The XBin file has no size.".into()));
        }
        let mut i = 11;
        let mut palette = EGA.to_vec();
        if has_palette {
            if b.len() < i + 48 {
                return Err(Error::UnexpectedHeader("The XBin palette is incomplete.".into()));
            }
            palette = (0..16)
                .map(|n| Rgb::new(six_to_eight(b[i + n * 3]), six_to_eight(b[i + n * 3 + 1]), six_to_eight(b[i + n * 3 + 2])))
                .collect();
            i += 48;
        }
        let mut font = FontLibrary::default_font();
        if has_font {
            let size = 256 * font_height;
            if b.len() < i + size {
                return Err(Error::UnexpectedHeader("The XBin font is incomplete.".into()));
            }
            let font_bytes = &b[i..i + size];
            font = match FontLibrary::identify(font_bytes) {
                Some(known) => known,
                None => BitmapFont::new("Custom", font_bytes.to_vec(), CharacterLayout::Cp437)?,
            };
            i += size;
        }
        let data = &b[i.min(b.len())..];
        let cells = if compressed { uncompress(data, columns * rows) } else { cells_from(data, columns * rows) };
        let mut doc = TextDocument::with_font(columns, rows, font);
        doc.palette = palette;
        doc.ice_colors = ice_colors;
        doc.cells = cells;
        if let Some(s) = sauce {
            doc.sauce = SauceInfo { title: s.title, author: s.author, group: s.group, comments: s.comments };
        }
        Ok(doc)
    }

    /// Writes an uncompressed XBin with palette and font, like Moebius.
    pub fn write(doc: &TextDocument, include_sauce: bool, date: &str) -> Vec<u8> {
        let mut flags: u8 = 1 | 1 << 1;
        if doc.ice_colors {
            flags |= 1 << 3;
        }
        let mut out = b"XBIN\x1A".to_vec();
        out.extend_from_slice(&[
            (doc.columns & 0xFF) as u8,
            ((doc.columns >> 8) & 0xFF) as u8,
            (doc.rows & 0xFF) as u8,
            ((doc.rows >> 8) & 0xFF) as u8,
            doc.font.height as u8,
            flags,
        ]);
        for n in 0..16 {
            let c = doc.palette.get(n).copied().unwrap_or(EGA[n]);
            out.extend_from_slice(&[c.r >> 2, c.g >> 2, c.b >> 2]);
        }
        out.extend_from_slice(&doc.font.bytes);
        out.extend(pairs(doc));
        if include_sauce {
            let len = out.len();
            out.extend(SauceRecord::trailer(doc, SauceDataType::XBin, len, date));
        }
        out
    }
}

fn uncompress(bytes: &[u8], count: usize) -> Vec<Cell> {
    let byte = |k: usize| -> u8 { bytes.get(k).copied().unwrap_or(0) };
    let attr_cell = |code: u8, attr: u8| Cell::new(code, (attr & 0x0F) as u32, (attr >> 4) as u32);
    let mut cells = Vec::with_capacity(count);
    let mut i = 0;
    while i < bytes.len() && cells.len() < count {
        let value = bytes[i];
        i += 1;
        let run = (value & 63) as usize + 1;
        match value >> 6 {
            0 => {
                for _ in 0..run {
                    cells.push(attr_cell(byte(i), byte(i + 1)));
                    i += 2;
                }
            }
            1 => {
                let code = byte(i);
                i += 1;
                for _ in 0..run {
                    cells.push(attr_cell(code, byte(i)));
                    i += 1;
                }
            }
            2 => {
                let attr = byte(i);
                i += 1;
                for _ in 0..run {
                    cells.push(attr_cell(byte(i), attr));
                    i += 1;
                }
            }
            _ => {
                let (code, attr) = (byte(i), byte(i + 1));
                i += 2;
                for _ in 0..run {
                    cells.push(attr_cell(code, attr));
                }
            }
        }
    }
    cells.resize(count, Cell::BLANK);
    cells
}
