//! ANSI art reader and writer, ported from Moebius (app/libtextmode/ansi.js) via AmMoebius's Swift version.

use crate::basics::{ega_to_ansi, style, Cell, Rgb, EGA};
use crate::document::{SauceInfo, TextDocument};
use crate::font::FontLibrary;
use crate::sauce::{SauceDataType, SauceRecord};

#[derive(Clone, Copy, PartialEq, Eq)]
enum SeqType {
    Unknown,
    Up,
    Down,
    Right,
    Left,
    Move,
    EraseDisplay,
    EraseLine,
    Sgr,
    SavePos,
    TrueColor,
    RestorePos,
}

struct Sequence {
    no_value: bool,
    kind: SeqType,
    values: Vec<i64>,
}

impl Sequence {
    fn new() -> Self {
        Sequence { no_value: true, kind: SeqType::Unknown, values: Vec::new() }
    }
    fn append_numeric(&mut self, n: i64) {
        if self.no_value {
            self.values.push(0);
            self.no_value = false;
        }
        let last = self.values.last_mut().unwrap();
        *last = last.wrapping_mul(10).wrapping_add(n);
    }
    fn set_defaults(&mut self, value: i64, limit: usize) {
        while self.values.len() < limit {
            self.values.push(value);
        }
        self.values.truncate(limit);
    }
    fn set_default(&mut self, value: i64) {
        if self.values.is_empty() {
            self.values.push(value);
        }
    }
}

enum Token {
    Literal(u8),
    Seq(Sequence),
}

fn tokenize(bytes: &[u8]) -> Vec<Token> {
    let mut tokens = Vec::with_capacity(bytes.len());
    let mut seq = Sequence::new();
    let mut pre_escape = false;
    let mut escape_mode = false;
    for &code in bytes {
        if escape_mode {
            if (48..=57).contains(&code) {
                seq.append_numeric((code - 48) as i64);
            } else if code == 58 || code == 59 {
                if seq.no_value {
                    seq.values.push(1);
                }
                seq.no_value = true;
            } else if (64..=126).contains(&code) {
                match code {
                    b'A' => { seq.kind = SeqType::Up; seq.set_defaults(1, 1) }
                    b'B' => { seq.kind = SeqType::Down; seq.set_defaults(1, 1) }
                    b'C' => { seq.kind = SeqType::Right; seq.set_defaults(1, 1) }
                    b'D' => { seq.kind = SeqType::Left; seq.set_defaults(1, 1) }
                    b'H' | b'f' => { seq.kind = SeqType::Move; seq.set_defaults(1, 2) }
                    b'J' => { seq.kind = SeqType::EraseDisplay; seq.set_defaults(0, 1) }
                    b'K' => { seq.kind = SeqType::EraseLine; seq.set_defaults(0, 1) }
                    b'm' => { seq.kind = SeqType::Sgr; seq.set_default(0) }
                    b's' => { seq.kind = SeqType::SavePos; seq.values.clear() }
                    b't' => seq.kind = SeqType::TrueColor,
                    b'u' => { seq.kind = SeqType::RestorePos; seq.values.clear() }
                    _ => { seq.kind = SeqType::Unknown; seq.values.clear() }
                }
                escape_mode = false;
                tokens.push(Token::Seq(std::mem::replace(&mut seq, Sequence::new())));
            }
        } else if code == 27 && !pre_escape {
            pre_escape = true;
        } else if code == 91 && pre_escape {
            pre_escape = false;
            escape_mode = true;
        } else {
            pre_escape = false;
            tokens.push(Token::Literal(code));
        }
    }
    tokens
}

/// A virtual terminal screen the ANSI is "played" onto.
struct Screen {
    columns: usize,
    data: Vec<Cell>,
    rows: usize,
    x: i64,
    y: i64,
    top: i64,
    bottom: i64,
    bold: bool,
    blink: bool,
    inverse: bool,
    italic: bool,
    underline: bool,
    /// Amiga ANSI: bold (SGR 1) is a text style instead of the bright colours.
    amiga: bool,
    fg: u32,
    bg: u32,
    saved: Option<(i64, i64)>,
}

impl Screen {
    fn new(columns: usize) -> Self {
        Screen {
            columns,
            data: vec![Cell::BLANK; columns * 1000],
            rows: 25,
            x: 0,
            y: 0,
            top: 0,
            bottom: 24,
            bold: false,
            blink: false,
            inverse: false,
            italic: false,
            underline: false,
            amiga: false,
            fg: 7,
            bg: 0,
            saved: None,
        }
    }
    fn reset_attributes(&mut self) {
        self.bold = false;
        self.blink = false;
        self.inverse = false;
        self.italic = false;
        self.underline = false;
        self.fg = 7;
        self.bg = 0;
    }
    fn new_line(&mut self) {
        self.x = 0;
        self.y += 1;
    }
    fn put(&mut self, code: u8, fg: u32, bg: u32) {
        let i = (self.y as usize) * self.columns + self.x as usize;
        while i >= self.data.len() {
            let more = self.columns * 1000;
            self.data.extend(std::iter::repeat(Cell::BLANK).take(more));
        }
        let mut s = 0;
        if self.amiga && self.bold {
            s |= style::BOLD;
        }
        if self.italic {
            s |= style::ITALIC;
        }
        if self.underline {
            s |= style::UNDERLINE;
        }
        self.data[i] = Cell::styled(code, ega_to_ansi(fg), ega_to_ansi(bg), s);
        self.x += 1;
        if self.x as usize == self.columns {
            self.new_line();
        }
        if self.y as usize + 1 > self.rows {
            self.rows = self.y as usize + 1;
        }
        if self.y > self.bottom {
            self.top += 1;
            self.bottom += 1;
        }
    }
    fn literal(&mut self, code: u8) {
        let (fg, bg, bold, blink) = (self.fg, self.bg, self.bold && !self.amiga, self.blink);
        if self.inverse {
            self.put(code, if blink && bg < 8 { bg + 8 } else { bg }, if bold && fg < 8 { fg + 8 } else { fg });
        } else {
            self.put(code, if bold && fg < 8 { fg + 8 } else { fg }, if blink && bg < 8 { bg + 8 } else { bg });
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ColorValue {
    Base(u32),
    Rgb(Rgb),
}

/// Codes that would act as control characters are swapped for look-alikes, like Moebius does.
fn sanitized(code: u8) -> u8 {
    match code {
        10 => 9,
        13 => 14,
        26 => 16,
        27 => 17,
        c => c,
    }
}

pub struct AnsiFormat;

/// Marks a file as Amiga ANSI. On the Amiga it turns the cursor on (the default anyway); PC viewers ignore it.
const AMIGA_MARKER: [u8; 4] = [27, 91, 32, 112];

/// True if the file starts with the Amiga ANSI marker (after an optional reset).
fn is_amiga(content: &[u8]) -> bool {
    let head = &content[..content.len().min(16)];
    head.windows(AMIGA_MARKER.len()).any(|w| w == AMIGA_MARKER)
}

impl AnsiFormat {
    pub fn read(bytes: &[u8]) -> TextDocument {
        let sauce = SauceRecord::parse(bytes);
        let content = &bytes[..sauce.as_ref().map_or(bytes.len(), |s| s.file_size.min(bytes.len()))];
        let columns = sauce.as_ref().and_then(|s| s.columns).unwrap_or(80);
        let mut palette = EGA.to_vec();
        let mut screen = Screen::new(columns);
        screen.amiga = is_amiga(content);
        for token in tokenize(content) {
            match token {
                Token::Literal(code) => match code {
                    10 => screen.new_line(),
                    13 => {}
                    _ => screen.literal(code),
                },
                Token::Seq(seq) => {
                    let v = &seq.values;
                    match seq.kind {
                        SeqType::Up => screen.y = (screen.y - v[0]).max(screen.top),
                        SeqType::Down => screen.y = (screen.y + v[0]).min(screen.bottom),
                        SeqType::Right => screen.x = (screen.x + v[0]).min(columns as i64 - 1),
                        SeqType::Left => screen.x = (screen.x - v[0]).max(0),
                        SeqType::Move => {
                            screen.x = (v[1] - 1).min(columns as i64 - 1).max(0);
                            screen.y = (v[0] - 1 + screen.top).max(0);
                        }
                        SeqType::Sgr => {
                            for &value in v {
                                match value {
                                    30..=37 => screen.fg = (value - 30) as u32,
                                    40..=47 => screen.bg = (value - 40) as u32,
                                    90..=97 => screen.fg = (value - 90 + 8) as u32,
                                    100..=107 => screen.bg = (value - 100 + 8) as u32,
                                    0 => screen.reset_attributes(),
                                    1 => screen.bold = true,
                                    3 => screen.italic = true,
                                    4 => screen.underline = true,
                                    23 => screen.italic = false,
                                    24 => screen.underline = false,
                                    5 => screen.blink = true,
                                    7 => screen.inverse = true,
                                    22 => screen.bold = false,
                                    21 => screen.blink = false,
                                    27 => screen.inverse = false,
                                    _ => {}
                                }
                            }
                        }
                        SeqType::SavePos => screen.saved = Some((screen.x, screen.y)),
                        SeqType::RestorePos => {
                            if let Some((x, y)) = screen.saved {
                                screen.x = x;
                                screen.y = y;
                            }
                        }
                        SeqType::TrueColor => {
                            if v.len() >= 4 {
                                let clamp = |n: i64| n.clamp(0, 255) as u8;
                                let rgb = Rgb::new(clamp(v[1]), clamp(v[2]), clamp(v[3]));
                                // Like Moebius: 24-bit colours always get their own entry above the first 16.
                                let index = match palette.iter().skip(16).position(|&c| c == rgb) {
                                    Some(i) => i + 16,
                                    None => {
                                        palette.push(rgb);
                                        palette.len() - 1
                                    }
                                } as u32;
                                if v[0] == 0 {
                                    screen.bg = index;
                                } else if v[0] == 1 {
                                    screen.fg = index;
                                }
                            }
                        }
                        SeqType::EraseDisplay | SeqType::EraseLine | SeqType::Unknown => {}
                    }
                }
            }
        }
        let amiga = screen.amiga;
        let rows = sauce.as_ref().and_then(|s| s.rows).unwrap_or(screen.rows);
        let mut cells: Vec<Cell> = screen.data.into_iter().take(rows * columns).collect();
        cells.resize(rows * columns, Cell::BLANK);
        let mut doc = TextDocument::new(columns, rows);
        doc.cells = cells;
        doc.palette = palette;
        doc.ice_colors = sauce.as_ref().map_or(false, |s| s.ice_colors);
        doc.amiga_ansi = amiga;
        doc.use_9px_font = sauce.as_ref().map_or(false, |s| s.use_9px_font);
        doc.font = FontLibrary::font(sauce.as_ref().map_or("Default", |s| s.font_name.as_str()))
            .unwrap_or_else(FontLibrary::default_font);
        if let Some(s) = sauce {
            doc.sauce = SauceInfo { title: s.title, author: s.author, group: s.group, comments: s.comments };
        }
        doc
    }

    /// Writes ANSI in the document's own flavour (`amiga_ansi`).
    pub fn write(doc: &TextDocument, include_sauce: bool, date: &str) -> Vec<u8> {
        Self::write_as(doc, doc.amiga_ansi, include_sauce, date)
    }

    /// PC ANSI writes bright colours with bold (SGR 1), so bold text becomes the bright colour. Amiga ANSI
    /// keeps bold as a style and writes bright colours as 90-97 / 100-107. Italic (SGR 3) and underline
    /// (SGR 4) are written in both.
    pub fn write_as(doc: &TextDocument, amiga: bool, include_sauce: bool, date: &str) -> Vec<u8> {
        let palette_map: Vec<ColorValue> = doc
            .palette
            .iter()
            .map(|rgb| match EGA.iter().position(|c| c == rgb) {
                Some(base) => ColorValue::Base(ega_to_ansi(base as u32)),
                None => ColorValue::Rgb(*rgb),
            })
            .collect();
        let mapped = |index: u32| -> ColorValue {
            palette_map.get(index as usize).copied().unwrap_or(ColorValue::Base(ega_to_ansi(index & 15)))
        };
        let mut out: Vec<u8> = vec![27, 91, 48, 109];
        if amiga {
            out.extend_from_slice(&AMIGA_MARKER);
        }
        let mut current_bold = false;
        let mut current_blink = false;
        let mut current_italic = false;
        let mut current_underline = false;
        let mut current_fg = ColorValue::Base(7);
        let mut current_bg = ColorValue::Base(0);
        for cell in &doc.cells {
            let code = sanitized(cell.code);
            let mut fg = mapped(cell.fg);
            let mut bg = mapped(cell.bg);
            let mut sgr: Vec<u32> = Vec::new();
            let mut true_color: Vec<String> = Vec::new();
            let mut bold = false;
            let mut blink = false;
            let italic = cell.style & style::ITALIC != 0;
            let underline = cell.style & style::UNDERLINE != 0;
            let mut fg_is_rgb = false;
            let mut bg_is_rgb = false;
            if let ColorValue::Rgb(c) = fg {
                fg_is_rgb = true;
                true_color.push(format!("1;{};{};{}", c.r, c.g, c.b));
                current_fg = fg;
            }
            if let ColorValue::Rgb(c) = bg {
                bg_is_rgb = true;
                true_color.push(format!("0;{};{};{}", c.r, c.g, c.b));
                current_bg = bg;
            }
            if amiga {
                bold = cell.style & style::BOLD != 0;
            } else {
                // PC ANSI has no separate bold: bold text gets the bright colour.
                if let ColorValue::Base(n) = fg {
                    if n < 8 && cell.style & style::BOLD != 0 {
                        fg = ColorValue::Base(n + 8);
                    }
                }
                if let ColorValue::Base(n) = fg {
                    if n > 7 {
                        bold = true;
                        fg = ColorValue::Base(n - 8);
                    }
                }
                if let ColorValue::Base(n) = bg {
                    if n > 7 {
                        blink = true;
                        bg = ColorValue::Base(n - 8);
                    }
                }
                if fg_is_rgb {
                    bold = current_bold;
                }
                if bg_is_rgb {
                    blink = current_blink;
                }
            }
            if (current_bold && !bold)
                || (current_blink && !blink)
                || (current_italic && !italic)
                || (current_underline && !underline)
            {
                sgr.push(0);
                current_fg = ColorValue::Base(7);
                current_bg = ColorValue::Base(0);
                current_bold = false;
                current_blink = false;
                current_italic = false;
                current_underline = false;
            }
            if bold && !current_bold {
                sgr.push(1);
                current_bold = true;
            }
            if italic && !current_italic {
                sgr.push(3);
                current_italic = true;
            }
            if underline && !current_underline {
                sgr.push(4);
                current_underline = true;
            }
            if blink && !current_blink {
                sgr.push(5);
                current_blink = true;
            }
            if let ColorValue::Base(n) = fg {
                if fg != current_fg {
                    sgr.push(if n < 8 { 30 + n } else { 90 + n - 8 });
                    current_fg = fg;
                }
            }
            if let ColorValue::Base(n) = bg {
                if bg != current_bg {
                    sgr.push(if n < 8 { 40 + n } else { 100 + n - 8 });
                    current_bg = bg;
                }
            }
            if !sgr.is_empty() {
                out.extend_from_slice(&[27, 91]);
                let joined: Vec<String> = sgr.iter().map(|n| n.to_string()).collect();
                out.extend_from_slice(joined.join(";").as_bytes());
                out.push(109);
            }
            for entry in &true_color {
                out.extend_from_slice(&[27, 91]);
                out.extend_from_slice(entry.as_bytes());
                out.push(116);
            }
            out.push(code);
        }
        if !include_sauce {
            return out;
        }
        let len = out.len();
        out.extend(SauceRecord::trailer(doc, SauceDataType::Character, len, date));
        out
    }
}
