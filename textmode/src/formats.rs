use crate::ansi::AnsiFormat;
use crate::basics::Error;
use crate::binary::{BinFormat, XBinFormat};
use crate::document::TextDocument;
use crate::sauce::SauceRecord;
use std::path::Path;

/// The drawing formats. Like Moebius: .xb is XBin, .bin is BIN, everything else (.ans, .asc, .txt, .nfo, .diz...)
/// is read as ANSI.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileFormat {
    Ansi,
    XBin,
    Bin,
}

impl FileFormat {
    pub const ALL: [FileFormat; 3] = [FileFormat::Ansi, FileFormat::XBin, FileFormat::Bin];

    pub fn from_path(path: &Path) -> FileFormat {
        match path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
            Some("xb") => FileFormat::XBin,
            Some("bin") => FileFormat::Bin,
            _ => FileFormat::Ansi,
        }
    }

    /// The extension a file in this format is saved with.
    pub fn extension(self) -> &'static str {
        match self {
            FileFormat::Ansi => "ans",
            FileFormat::XBin => "xb",
            FileFormat::Bin => "bin",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            FileFormat::Ansi => "ANSI",
            FileFormat::XBin => "XBin",
            FileFormat::Bin => "Binary Text",
        }
    }

    pub fn read_bytes(self, bytes: &[u8]) -> Result<TextDocument, Error> {
        match self {
            FileFormat::Ansi => Ok(AnsiFormat::read(bytes)),
            FileFormat::XBin => XBinFormat::read(bytes),
            FileFormat::Bin => Ok(BinFormat::read(bytes)),
        }
    }

    pub fn encode(self, doc: &TextDocument, include_sauce: bool, date: &str) -> Result<Vec<u8>, Error> {
        match self {
            FileFormat::Ansi => Ok(AnsiFormat::write(doc, include_sauce, date)),
            FileFormat::XBin => Ok(XBinFormat::write(doc, include_sauce, date)),
            FileFormat::Bin => BinFormat::write(doc, include_sauce, date),
        }
    }
}

impl TextDocument {
    /// Reads a file in the format its extension says.
    pub fn read_file(path: &Path) -> Result<TextDocument, Error> {
        let bytes = std::fs::read(path)?;
        FileFormat::from_path(path).read_bytes(&bytes)
    }

    /// Writes in `format` (or the extension's format), replacing the file in one step.
    pub fn write_file(&self, path: &Path, format: Option<FileFormat>, include_sauce: bool) -> Result<(), Error> {
        let bytes = format.unwrap_or_else(|| FileFormat::from_path(path)).encode(self, include_sauce, &SauceRecord::today())?;
        write_atomic(path, &bytes)
    }
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = dir.join(format!(".{name}.ammoebius-tmp"));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        Error::from(e)
    })
}

/// Amiga ASCII export result.
pub struct AmigaTextResult {
    pub bytes: Vec<u8>,
    /// Codes that don't print on the Amiga (control characters and 127-159).
    pub unprintable_codes: Vec<u8>,
}

/// Amiga ASCII export: plain 8-bit text in the Amiga / ISO-8859-1 character set,
/// no colours, no escape codes, no SAUCE, LF line endings, trailing spaces trimmed.
pub fn amiga_text(doc: &TextDocument) -> AmigaTextResult {
    let mut lines: Vec<Vec<u8>> = Vec::with_capacity(doc.rows);
    let mut odd = std::collections::BTreeSet::new();
    for y in 0..doc.rows {
        let mut line: Vec<u8> = Vec::with_capacity(doc.columns);
        for x in 0..doc.columns {
            let mut code = doc.get(x, y).code;
            if code == 0 {
                code = 32;
            }
            if code < 32 || code == 127 || (128..160).contains(&code) {
                odd.insert(code);
            }
            line.push(code);
        }
        while line.last() == Some(&32) {
            line.pop();
        }
        lines.push(line);
    }
    while lines.last().map_or(false, |l| l.is_empty()) {
        lines.pop();
    }
    let mut bytes = Vec::new();
    for line in lines {
        bytes.extend(line);
        bytes.push(10);
    }
    AmigaTextResult { bytes, unprintable_codes: odd.into_iter().collect() }
}

impl TextDocument {
    /// Writes Amiga ASCII (see `amiga_text`) and returns the codes that don't print on the Amiga.
    pub fn write_amiga_text(&self, path: &Path) -> Result<Vec<u8>, Error> {
        let result = amiga_text(self);
        write_atomic(path, &result.bytes)?;
        Ok(result.unprintable_codes)
    }
}
