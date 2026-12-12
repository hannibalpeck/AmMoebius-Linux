use crate::document::TextDocument;

/// SAUCE metadata record (https://www.acid.org/info/sauce/sauce.htm), read and written the way Moebius does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SauceRecord {
    pub title: String,
    pub author: String,
    pub group: String,
    pub date: String,
    pub file_size: usize,
    pub data_type: u8,
    pub file_type: u8,
    pub columns: Option<usize>,
    pub rows: Option<usize>,
    pub ice_colors: bool,
    pub use_9px_font: bool,
    pub font_name: String,
    pub comments: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SauceDataType {
    Character = 1,
    Bin = 5,
    XBin = 6,
}

fn text(bytes: &[u8], offset: usize, length: usize) -> String {
    if offset + length > bytes.len() {
        return String::new();
    }
    String::from_utf8_lossy(&bytes[offset..offset + length]).into_owned()
}

/// Trims spaces and NULs at both ends.
pub(crate) fn trimmed(s: &str) -> String {
    s.trim_matches(|c| c == ' ' || c == '\0').to_string()
}

fn put(bytes: &mut [u8], offset: usize, s: &str, length: usize, padding: u8) {
    let source = s.as_bytes();
    for i in 0..length {
        bytes[offset + i] = if i < source.len() { source[i] } else { padding };
    }
}

impl SauceRecord {
    /// Parse a SAUCE record at the end of `bytes`. Returns None if there is none.
    pub fn parse(bytes: &[u8]) -> Option<SauceRecord> {
        if bytes.len() < 128 {
            return None;
        }
        let s = &bytes[bytes.len() - 128..];
        if &s[0..7] != b"SAUCE00" {
            return None;
        }
        let mut file_size = s[90] as usize | (s[91] as usize) << 8 | (s[92] as usize) << 16 | (s[93] as usize) << 24;
        let data_type = s[94];
        let file_type = s[95];
        let comment_count = s[104] as usize;
        if file_size == 0 || file_size > bytes.len() {
            // Work it out: everything before the SAUCE, comments and the EOF marker.
            let mut size = bytes.len() as i64 - 128;
            if comment_count > 0 {
                size -= (comment_count * 64 + 5) as i64;
            }
            if size > 0 && bytes[size as usize - 1] == 0x1A {
                size -= 1;
            }
            file_size = size.max(0) as usize;
        }
        let (mut columns, mut rows) = (None, None);
        if data_type == SauceDataType::Bin as u8 {
            let c = s[95] as usize * 2;
            if c > 0 {
                columns = Some(c);
                rows = Some(file_size / c / 2);
            }
        } else {
            let c = s[96] as usize | (s[97] as usize) << 8;
            let r = s[98] as usize | (s[99] as usize) << 8;
            if c > 0 {
                columns = Some(c);
            }
            if r > 0 {
                rows = Some(r);
            }
        }
        let mut comments = String::new();
        if comment_count > 0 {
            let start = bytes.len() as i64 - 128 - (comment_count * 64) as i64;
            if start >= 0 {
                let lines: Vec<String> =
                    (0..comment_count).map(|i| trimmed(&text(bytes, start as usize + i * 64, 64))).collect();
                comments = lines.join("\n");
            }
        }
        let flags = s[105];
        let font = trimmed(&text(s, 106, 22).replace('\0', ""));
        Some(SauceRecord {
            title: trimmed(&text(s, 7, 35)),
            author: trimmed(&text(s, 42, 20)),
            group: trimmed(&text(s, 62, 20)),
            date: text(s, 82, 8),
            file_size,
            data_type,
            file_type,
            columns,
            rows,
            ice_colors: flags & 1 == 1,
            use_9px_font: (flags >> 1) & 3 == 2,
            font_name: if font.is_empty() { "Default".to_string() } else { font },
            comments,
        })
    }

    /// The bytes to append after the file content: EOF marker, optional comment block, SAUCE record.
    /// Matches Moebius's writer, including where it leaves fields empty. `date` is "YYYYMMDD".
    pub fn trailer(doc: &TextDocument, data_type: SauceDataType, content_length: usize, date: &str) -> Vec<u8> {
        let mut s = vec![0u8; 128];
        put(&mut s, 0, "SAUCE00", 7, 32);
        put(&mut s, 7, &doc.sauce.title, 35, 32);
        put(&mut s, 42, &doc.sauce.author, 20, 32);
        put(&mut s, 62, &doc.sauce.group, 20, 32);
        put(&mut s, 82, date, 8, 32);
        s[90] = (content_length & 0xFF) as u8;
        s[91] = ((content_length >> 8) & 0xFF) as u8;
        s[92] = ((content_length >> 16) & 0xFF) as u8;
        s[93] = ((content_length >> 24) & 0xFF) as u8;
        s[94] = data_type as u8;
        if data_type == SauceDataType::Bin {
            s[95] = (doc.columns / 2) as u8;
        } else {
            s[95] = if data_type == SauceDataType::Character { 1 } else { 0 };
            s[96] = (doc.columns & 0xFF) as u8;
            s[97] = ((doc.columns >> 8) & 0xFF) as u8;
            s[98] = (doc.rows & 0xFF) as u8;
            s[99] = ((doc.rows >> 8) & 0xFF) as u8;
        }
        let comment_lines = split_comments(&doc.sauce.comments);
        s[104] = comment_lines.len().min(255) as u8;
        if data_type != SauceDataType::XBin {
            let mut flags: u8 = if doc.ice_colors { 1 } else { 0 };
            flags += if doc.use_9px_font { 1 << 2 } else { 1 << 1 };
            s[105] = flags;
            let name_len = doc.font.name.len().min(22);
            put(&mut s, 106, &doc.font.name, name_len, 0);
        }
        let mut out = vec![0x1A];
        if !comment_lines.is_empty() {
            out.extend_from_slice(b"COMNT");
            for line in &comment_lines {
                let mut bytes = line.as_bytes().to_vec();
                bytes.resize(bytes.len().max(64), 32);
                out.extend_from_slice(&bytes[..64]);
            }
        }
        out.extend_from_slice(&s);
        out
    }

    /// Today's date as SAUCE wants it.
    pub fn today() -> String {
        chrono::Local::now().format("%Y%m%d").to_string()
    }
}

/// Comment text split into SAUCE lines of up to 64 characters (long lines are wrapped).
pub(crate) fn split_comments(comments: &str) -> Vec<String> {
    let mut lines = Vec::new();
    if comments.is_empty() {
        return lines;
    }
    for line in comments.split('\n') {
        let chars: Vec<char> = line.chars().collect();
        let mut start = 0;
        while start < chars.len() {
            let end = (start + 64).min(chars.len());
            let chunk: String = chars[start..end].iter().collect();
            let chunk = chunk.trim_matches(|c: char| c == ' ' || c == '\t').to_string();
            if chunk.is_empty() {
                break;
            }
            lines.push(chunk);
            start = end;
        }
    }
    lines
}
