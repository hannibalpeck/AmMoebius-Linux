//! Text-mode art: ANSI, XBin and BIN files with SAUCE, the Moebius fonts, rendering, Amiga ASCII export,
//! block clipboard and the Moebius server protocol. A Rust port of AmMoebius's Swift TextModeKit.

mod ansi;
pub mod arena;
mod basics;
mod binary;
mod clipboard;
mod cp437;
mod document;
mod font;
mod font_data;
mod formats;
pub mod protocol;
mod render;
mod sauce;

pub use ansi::AnsiFormat;
pub use basics::{closest_ega, ega_to_ansi, style, Cell, CellBlock, Error, Rgb, EGA, WORKBENCH_BLUE};
pub use binary::{BinFormat, XBinFormat};
pub use clipboard::{CellRect, Change, CELLBLOCK_MIME};
pub use cp437::CP437_TO_UNICODE;
pub use document::{SauceInfo, TextDocument};
pub use font::{BitmapFont, CharacterLayout, FontEntry, FontLibrary};
pub use formats::{amiga_text, AmigaTextResult, FileFormat};
pub use render::{render, render_with_palette, render_workbench, styled, Image};
pub use sauce::{SauceDataType, SauceRecord};
