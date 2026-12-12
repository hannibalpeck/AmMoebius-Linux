use crate::basics::Error;
use crate::cp437::CP437_TO_UNICODE;
use crate::font_data::FONT_DATA;
use std::collections::HashMap;
use std::sync::OnceLock;

/// How byte codes map to characters, which decides what a typed key turns into.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CharacterLayout {
    /// IBM PC code page 437 (block characters, box drawing...).
    Cp437,
    /// Amiga / ISO-8859-1: byte value = Unicode value for 0-255.
    Latin1,
}

fn cp437_reverse() -> &'static HashMap<u32, u8> {
    static MAP: OnceLock<HashMap<u32, u8>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut map = HashMap::new();
        for (i, &u) in CP437_TO_UNICODE.iter().enumerate().skip(128) {
            map.entry(u).or_insert(i as u8);
        }
        map
    })
}

impl CharacterLayout {
    /// The byte for a typed character, or None if the font has no such character.
    pub fn encode(self, ch: char) -> Option<u8> {
        let v = ch as u32;
        match self {
            CharacterLayout::Latin1 => {
                if (32..127).contains(&v) || (160..=255).contains(&v) {
                    Some(v as u8)
                } else {
                    None
                }
            }
            CharacterLayout::Cp437 => {
                if (32..127).contains(&v) {
                    Some(v as u8)
                } else {
                    cp437_reverse().get(&v).copied()
                }
            }
        }
    }

    /// The character for a byte code, for copying as plain text. Control codes become spaces.
    pub fn decode(self, code: u8) -> char {
        match self {
            CharacterLayout::Latin1 => {
                if code < 32 || (127..160).contains(&code) {
                    ' '
                } else {
                    code as char
                }
            }
            CharacterLayout::Cp437 => {
                if code == 0 || code == 255 {
                    ' '
                } else {
                    char::from_u32(CP437_TO_UNICODE[code as usize]).unwrap_or(' ')
                }
            }
        }
    }
}

/// An 8-pixel-wide bitmap font with 256 characters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BitmapFont {
    pub name: String,
    pub height: usize,
    pub bytes: Vec<u8>,
    pub layout: CharacterLayout,
}

impl BitmapFont {
    pub const WIDTH: usize = 8;

    pub fn new(name: &str, bytes: Vec<u8>, layout: CharacterLayout) -> Result<BitmapFont, Error> {
        if bytes.is_empty() || bytes.len() % 256 != 0 {
            return Err(Error::Unsupported(format!("Invalid font: size {} is not a multiple of 256.", bytes.len())));
        }
        Ok(BitmapFont { name: name.to_string(), height: bytes.len() / 256, bytes, layout })
    }

    /// Pixel row `y` of character `code`, most significant bit = leftmost pixel.
    #[inline]
    pub fn row(&self, code: u8, y: usize) -> u8 {
        self.bytes[code as usize * self.height + y]
    }
}

pub struct FontEntry {
    pub name: &'static str,
    pub group: &'static str,
    pub font: BitmapFont,
}

/// The fonts bundled with the app, under the names Moebius uses in SAUCE records.
pub struct FontLibrary;

impl FontLibrary {
    /// Used for new drawings and for files that don't name a font (no SAUCE, or SAUCE font "Default").
    pub const DEFAULT_NAME: &'static str = "Amiga Topaz 1+";

    pub fn entries() -> &'static [FontEntry] {
        static ENTRIES: OnceLock<Vec<FontEntry>> = OnceLock::new();
        ENTRIES.get_or_init(|| {
            FONT_DATA
                .iter()
                .filter_map(|&(name, layout, group, bytes)| {
                    BitmapFont::new(name, bytes.to_vec(), layout).ok().map(|font| FontEntry { name, group, font })
                })
                .collect()
        })
    }

    pub fn names() -> Vec<&'static str> {
        Self::entries().iter().map(|e| e.name).collect()
    }

    /// Font for a SAUCE font name. "Default" means no font was named, so it's the default (Amiga Topaz).
    /// "IBM VGA 437" and similar names map to the bundled IBM fonts.
    pub fn font(name: &str) -> Option<BitmapFont> {
        if let Some(e) = Self::entries().iter().find(|e| e.name == name) {
            return Some(e.font.clone());
        }
        match name {
            "Default" => Self::font(Self::DEFAULT_NAME),
            "IBM VGA 437" => Self::font("IBM VGA"),
            "IBM VGA50 437" | "IBM EGA43" | "IBM EGA43 437" => Self::font("IBM VGA50"),
            "IBM VGA25G 437" => Self::font("IBM VGA25G"),
            "IBM EGA 437" => Self::font("IBM EGA"),
            _ => None,
        }
    }

    pub fn default_font() -> BitmapFont {
        Self::font(Self::DEFAULT_NAME).expect("default font is bundled")
    }

    /// Identify an embedded (XBin) font by comparing it with the bundled ones.
    pub fn identify(bytes: &[u8]) -> Option<BitmapFont> {
        Self::entries().iter().find(|e| e.font.bytes == bytes).map(|e| e.font.clone())
    }
}
