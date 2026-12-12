//! The Moebius collaboration server's messages (app/server.js and the Connection class in document/doc.js):
//! JSON objects of the form {"type": n, "data": {...}}.

use crate::basics::{Cell, Error, Rgb, EGA};
use crate::document::{SauceInfo, TextDocument};
use crate::font::{BitmapFont, FontLibrary};
use crate::sauce::trimmed;
use serde_json::{json, Map, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i64)]
pub enum Action {
    Connected = 0,
    Refused,
    Join,
    Leave,
    Cursor,
    Selection,
    ResizeSelection,
    Operation,
    HideCursor,
    Draw,
    Chat,
    Status,
    Sauce,
    IceColors,
    Use9pxFont,
    ChangeFont,
    SetCanvasSize,
    PasteAsSelection,
    Rotate,
    FlipX,
    FlipY,
    SetBackground,
    ChangePalette,
}

impl Action {
    pub fn from_i64(n: i64) -> Option<Action> {
        use Action::*;
        const ALL: [Action; 23] = [
            Connected, Refused, Join, Leave, Cursor, Selection, ResizeSelection, Operation, HideCursor, Draw, Chat,
            Status, Sauce, IceColors, Use9pxFont, ChangeFont, SetCanvasSize, PasteAsSelection, Rotate, FlipX, FlipY,
            SetBackground, ChangePalette,
        ];
        ALL.get(usize::try_from(n).ok()?).copied()
    }
}

#[derive(Clone, Debug)]
pub struct Message {
    pub kind: i64,
    pub data: Map<String, Value>,
}

impl Message {
    pub fn action(&self) -> Option<Action> {
        Action::from_i64(self.kind)
    }
    pub fn int(&self, key: &str) -> Option<i64> {
        int(self.data.get(key))
    }
    pub fn str(&self, key: &str) -> Option<&str> {
        self.data.get(key).and_then(Value::as_str)
    }
    pub fn bool(&self, key: &str) -> Option<bool> {
        self.data.get(key).and_then(Value::as_bool)
    }
}

pub fn parse(json: &str) -> Option<Message> {
    let v: Value = serde_json::from_str(json).ok()?;
    let kind = int(v.get("type"))?;
    let data = v.get("data").and_then(Value::as_object).cloned().unwrap_or_default();
    Some(Message { kind, data })
}

pub fn encode(action: Action, data: Value) -> String {
    json!({ "type": action as i64, "data": data }).to_string()
}

/// A JSON number as an integer (whole or not).
pub fn int(v: Option<&Value>) -> Option<i64> {
    let v = v?;
    if let Some(i) = v.as_i64() {
        return Some(i);
    }
    let f = v.as_f64()?;
    (f.is_finite() && f.abs() < 1e12).then_some(f as i64)
}

pub fn cell_json(cell: Cell) -> Value {
    json!({ "code": cell.code, "fg": cell.fg, "bg": cell.bg })
}

pub fn cell_from(v: Option<&Value>) -> Option<Cell> {
    let o = v?.as_object()?;
    let code = int(o.get("code"))?;
    let fg = int(o.get("fg"))?;
    let bg = int(o.get("bg"))?;
    Some(Cell::new(code as u8, fg.max(0) as u32, bg.max(0) as u32))
}

fn rgb_from(v: &Value) -> Option<Rgb> {
    let byte = |x: Option<&Value>| int(x).map(|n| n.clamp(0, 255) as u8);
    if let Some(o) = v.as_object() {
        return Some(Rgb::new(byte(o.get("r"))?, byte(o.get("g"))?, byte(o.get("b"))?));
    }
    if let Some(a) = v.as_array() {
        if a.len() >= 3 {
            return Some(Rgb::new(byte(a.get(0))?, byte(a.get(1))?, byte(a.get(2))?));
        }
    }
    None
}

/// Font bytes as Node sends them: a Buffer ({"type":"Buffer","data":[...]}), a plain array,
/// or a Uint8Array ({"0":..,"1":..}).
pub fn bytes_from(v: Option<&Value>) -> Option<Vec<u8>> {
    let v = v?;
    if let Some(a) = v.as_array() {
        return Some(a.iter().map(|x| int(Some(x)).unwrap_or(0) as u8).collect());
    }
    let o = v.as_object()?;
    if let Some(data) = o.get("data") {
        if data.is_array() {
            return bytes_from(Some(data));
        }
    }
    let mut out = vec![0u8; o.len()];
    for (k, val) in o {
        let i: usize = k.parse().ok()?;
        if i >= out.len() {
            return None;
        }
        out[i] = int(Some(val))? as u8;
    }
    Some(out)
}

/// Moebius's run-length format: [[value, extra repeats], ...].
fn expand(v: Option<&Value>, limit: usize) -> Result<Vec<i64>, Error> {
    let bad = || Error::UnexpectedHeader("The server sent damaged drawing data.".into());
    let runs = v.and_then(Value::as_array).ok_or_else(bad)?;
    let mut out = Vec::with_capacity(limit);
    for run in runs {
        let pair = run.as_array().ok_or_else(bad)?;
        let value = int(pair.first()).ok_or_else(bad)?;
        let repeats = int(pair.get(1)).ok_or_else(bad)?;
        if repeats < 0 || out.len() + repeats as usize >= limit {
            return Err(bad());
        }
        out.extend(std::iter::repeat(value).take(repeats as usize + 1));
    }
    Ok(out)
}

/// The font for a font name from the server. Moebius users see IBM VGA when a drawing names no font,
/// so a missing name (or "Default") means IBM VGA here too. Any name we don't have falls back to Amiga Topaz.
pub fn font_named(name: Option<&str>) -> BitmapFont {
    let trimmed_name = name.unwrap_or("").trim();
    if trimmed_name.is_empty() || trimmed_name == "Default" {
        return FontLibrary::font("IBM VGA").unwrap_or_else(FontLibrary::default_font);
    }
    FontLibrary::font(trimmed_name).unwrap_or_else(FontLibrary::default_font)
}

/// The drawing in a CONNECTED message ("doc", made by libtextmode.compress on the server).
pub fn document_from(d: &Map<String, Value>) -> Result<TextDocument, Error> {
    let columns = int(d.get("columns")).unwrap_or(0);
    let rows = int(d.get("rows")).unwrap_or(0);
    if !(1..=10_000).contains(&columns) || !(1..=100_000).contains(&rows) {
        return Err(Error::UnexpectedHeader("The server sent a drawing without a valid size.".into()));
    }
    let (columns, rows) = (columns as usize, rows as usize);
    let count = columns * rows;

    let mut palette = EGA.to_vec();
    if let Some(list) = d.get("palette").and_then(Value::as_array) {
        let parsed: Vec<Rgb> = list.iter().filter_map(rgb_from).collect();
        if !list.is_empty() && parsed.len() == list.len() {
            palette = parsed;
        }
    }

    let mut font = font_named(d.get("font_name").and_then(Value::as_str));
    if let Some(bytes) = bytes_from(d.get("font_bytes")) {
        if !bytes.is_empty() && bytes.len() % 256 == 0 {
            if let Some(known) = FontLibrary::identify(&bytes) {
                font = known;
            } else if let Ok(custom) = BitmapFont::new("Custom", bytes, font.layout) {
                font = custom;
            }
        }
    }

    let mut cells: Vec<Cell> = if let Some(c) = d.get("compressed_data").and_then(Value::as_object) {
        let codes = expand(c.get("code"), count + 1)?;
        let fgs = expand(c.get("fg"), count + 1)?;
        let bgs = expand(c.get("bg"), count + 1)?;
        let n = codes.len().min(fgs.len()).min(bgs.len());
        (0..n).map(|i| Cell::new(codes[i] as u8, fgs[i].max(0) as u32, bgs[i].max(0) as u32)).collect()
    } else if let Some(list) = d.get("data").and_then(Value::as_array) {
        list.iter().take(count).map(|v| cell_from(Some(v)).unwrap_or(Cell::BLANK)).collect()
    } else {
        Vec::new()
    };
    cells.resize(count, Cell::BLANK);

    let text = |key: &str| trimmed(d.get(key).and_then(Value::as_str).unwrap_or(""));
    let mut doc = TextDocument::with_font(columns, rows, font);
    doc.palette = palette;
    doc.ice_colors = d.get("ice_colors").and_then(Value::as_bool).unwrap_or(true);
    doc.use_9px_font = d.get("use_9px_font").and_then(Value::as_bool).unwrap_or(false);
    doc.sauce = SauceInfo {
        title: text("title"),
        author: text("author"),
        group: text("group"),
        comments: d.get("comments").and_then(Value::as_str).unwrap_or("").to_string(),
    };
    doc.cells = cells;
    Ok(doc)
}

/// What to send so the server's copy of `old` becomes `new`.
#[derive(Debug, Default)]
pub struct Changes {
    pub canvas_size: Option<(usize, usize)>,
    pub font_name: Option<String>,
    pub ice_colors: Option<bool>,
    pub sauce: Option<SauceInfo>,
    pub draws: Vec<(usize, usize, Cell)>,
}

/// The server resizes the same way as TextDocument::resize (keeps the top-left, fills with blanks),
/// so after a size change only the cells that differ from that result are sent.
pub fn changes(old: &TextDocument, new: &TextDocument) -> Changes {
    let mut result = Changes::default();
    if old.columns != new.columns || old.rows != new.rows {
        result.canvas_size = Some((new.columns, new.rows));
    }
    if old.font != new.font && new.font.name != "Custom" {
        result.font_name = Some(new.font.name.clone());
    }
    if old.ice_colors != new.ice_colors {
        result.ice_colors = Some(new.ice_colors);
    }
    if old.sauce != new.sauce {
        result.sauce = Some(new.sauce.clone());
    }
    for y in 0..new.rows {
        for x in 0..new.columns {
            let before = if x < old.columns && y < old.rows { old.get(x, y) } else { Cell::BLANK };
            let after = new.get(x, y);
            if before != after {
                result.draws.push((x, y, after));
            }
        }
    }
    result
}
