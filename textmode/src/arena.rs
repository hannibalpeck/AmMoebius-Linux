//! aSCIIaRENA (asciiarena.se): turning its texts into drawings, and pasting to it. The same as the Mac version's
//! ArenaText and ArenaPaste.
//!
//! Collections open as their original files (the API's /raw); plain text without SAUCE, and logos (which come as
//! Unicode text), become an 8-bit file with SAUCE info here. Pasting goes the way the site's paste page sends it:
//! a Next.js server action (POST /paste with a `next-action` header), answered in Next's RSC stream format.

use crate::ansi::AnsiFormat;
use crate::cp437::CP437_TO_UNICODE;
use crate::{CellBlock, CharacterLayout, TextDocument};
use serde_json::{json, Map, Value};

pub const SITE: &str = "https://asciiarena.se";

/// PC (CP437) art: the collection says so, or the text has characters only CP437 has (box drawing...).
pub fn is_pc(kind: &str, text: &str) -> bool {
    kind.eq_ignore_ascii_case("cp437") || text.chars().any(|c| c as u32 >= 0x100)
}

/// Whether a file ends with SAUCE info (then it knows its own width and font).
pub fn has_sauce(bytes: &[u8]) -> bool {
    bytes.len() >= 128 && &bytes[bytes.len() - 128..bytes.len() - 121] == b"SAUCE00"
}

/// An original text file's bytes as text: CP437 for PC files, Latin-1 (the Amiga's) otherwise.
/// A DOS end-of-file mark (26) and anything after it goes.
pub fn decode(bytes: &[u8], cp437: bool) -> String {
    bytes
        .iter()
        .take_while(|&&b| b != 26)
        .filter_map(|&b| char::from_u32(if cp437 && b >= 128 { CP437_TO_UNICODE[b as usize] } else { b as u32 }))
        .collect()
}

/// Text from aSCIIaRENA as a drawing file: the text as bytes, then SAUCE (title, artist, crew, width, font).
/// `logo`: a single logo: blank lines at the end go, and the canvas is as high as the logo.
pub fn text_file(text: &str, title: &str, artists: &[String], crews: &[String], kind: &str, logo: bool) -> Vec<u8> {
    let pc = is_pc(kind, text);
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines: Vec<Vec<char>> = normalized
        .split('\n')
        .map(|line| {
            let mut out: Vec<char> = Vec::new();
            for c in line.chars() {
                if c == '\t' {
                    let spaces = 8 - out.len() % 8;
                    out.extend(std::iter::repeat(' ').take(spaces));
                } else if c as u32 >= 32 {
                    out.push(c);
                }
            }
            while out.last() == Some(&' ') {
                out.pop();
            }
            out
        })
        .collect();
    if logo {
        while lines.len() > 1 && lines.last().map_or(false, |l| l.is_empty()) {
            lines.pop();
        }
    }
    // As wide as the art. Far longer lines are text or lost cursor codes, and wrap.
    let columns = lines.iter().filter(|l| l.len() <= 200).map(|l| l.len()).max().unwrap_or(0).max(80);
    let code = |c: char| -> u8 {
        let n = c as u32;
        if n < 128 {
            n as u8
        } else if pc {
            (128..256).find(|&i| CP437_TO_UNICODE[i] == n).map_or(63, |i| i as u8)
        } else if n < 256 {
            n as u8
        } else {
            63
        }
    };
    let mut bytes = Vec::new();
    let mut rows = 0;
    for line in &lines {
        bytes.extend(line.iter().map(|&c| code(c)));
        // A full line already moved the cursor to the next one.
        if line.is_empty() || line.len() % columns != 0 {
            bytes.push(10);
        }
        rows += ((line.len() + columns - 1) / columns).max(1);
    }

    let mut sauce = vec![0u8; 129];
    sauce[0] = 26;
    let mut put = |offset: usize, value: &str, length: usize| {
        // UTF-8, cut at a whole character, padded with spaces (like the web version and the SAUCE reader).
        let mut encoded: Vec<u8> = Vec::new();
        for ch in value.chars() {
            let mut buf = [0u8; 4];
            let utf8 = ch.encode_utf8(&mut buf).as_bytes();
            if encoded.len() + utf8.len() > length {
                break;
            }
            encoded.extend_from_slice(utf8);
        }
        for i in 0..length {
            sauce[1 + offset + i] = *encoded.get(i).unwrap_or(&32);
        }
    };
    put(0, "SAUCE00", 7);
    put(7, title, 35);
    put(42, &artists.join(", "), 20);
    put(62, &crews.join(", "), 20);
    put(82, "", 8);
    let size = bytes.len();
    for k in 0..4 {
        sauce[1 + 90 + k] = (size >> (8 * k)) as u8;
    }
    sauce[1 + 94] = 1; // character data...
    sauce[1 + 95] = 1; // ...ANSI
    sauce[1 + 96] = columns as u8;
    sauce[1 + 97] = (columns >> 8) as u8;
    if logo {
        sauce[1 + 98] = rows as u8;
        sauce[1 + 99] = (rows >> 8) as u8;
    }
    sauce[1 + 105] = 2; // 8-pixel letter spacing
    if pc {
        sauce[1 + 106..1 + 106 + 7].copy_from_slice(b"IBM VGA");
    }
    bytes.extend(sauce);
    bytes
}

// MARK: - Pasting

/// The paste action's id when this was written (December 2026). It changes when the site is rebuilt.
pub const KNOWN_ACTION_ID: &str = "703ebc5c8e54b919931f14524720a3ede2da7b1ceb";

/// The router state the paste page sends along (the page it's on: /paste).
pub const ROUTER_STATE_TREE: &str = "%5B%22%22%2C%7B%22children%22%3A%5B%22paste%22%2C%7B%22children%22%3A%5B%22__PAGE__%22%2C%7B%7D%2Cnull%2Cnull%2C0%5D%7D%2Cnull%2Cnull%2C0%5D%7D%2Cnull%2Cnull%2C16%5D";

/// The page where a paste can be seen, by anyone.
pub fn paste_link(id: &str) -> String {
    format!("{SITE}/paste/{id}")
}

/// The request body for text, as the paste page sends typed text: ["", null, {"kind": "ascii", "content": text}].
pub fn paste_text_body(text: &str) -> Vec<u8> {
    let content = if text.ends_with('\n') { text.to_string() } else { format!("{text}\n") };
    json!(["", null, {"kind": "ascii", "content": content}]).to_string().into_bytes()
}

/// The request body for an ANSI file (with colours), as the paste page sends a file:
/// ["name.ans", null, {"kind": "ansi", "content": <the whole file, SAUCE included, in base64>}].
pub fn paste_ansi_body(file: &[u8], filename: &str) -> Vec<u8> {
    json!([filename, null, {"kind": "ansi", "content": base64(file)}]).to_string().into_bytes()
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(TABLE[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Whether a drawing has anything an ANSI paste would show and a text paste wouldn't: colours or styles.
pub fn has_colours(block: &CellBlock) -> bool {
    block.cells.iter().any(|c| c.fg != 7 || c.bg != 0 || c.style != 0)
}

/// A drawing as text for pasting: one line per row, no trailing spaces or empty lines at the end.
pub fn paste_text(block: &CellBlock, layout: CharacterLayout) -> String {
    let mut lines: Vec<String> = block.text(layout).split('\n').map(|l| l.trim_end_matches(' ').to_string()).collect();
    while lines.last().map_or(false, |l| l.is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

/// The selection (or drawing) as an ANSI file for pasting: PC ANSI (what the site's ANSI viewer reads), with
/// SAUCE (title, author, group, font), without empty rows at the end.
pub fn ansi_file(block: &CellBlock, doc: &TextDocument, date: &str) -> Vec<u8> {
    let mut rows = block.rows;
    while rows > 1 && (0..block.columns).all(|x| block.cells[(rows - 1) * block.columns + x].is_blank()) {
        rows -= 1;
    }
    let mut part = doc.clone();
    part.resize(block.columns, rows);
    part.cells = block.cells[..block.columns * rows].to_vec();
    AnsiFormat::write_as(&part, false, true, date)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasteOutcome {
    /// Pasted; the id is the last part of the link.
    Pasted(String),
    /// Pasted, but the answer had no id or link in it.
    PastedWithoutLink,
    /// The site wants a login first ("Log in to paste.").
    NeedsLogin,
    /// The site said no, with its reason.
    Failed(String),
    /// The site doesn't know the action (it was rebuilt): find the new id.
    ActionMissing,
    /// An answer AmMoebius doesn't understand.
    Unknown,
}

/// Reads the action's answer: lines like `1:{"success":false,"error":"Log in to paste."}`.
pub fn paste_outcome(status: u16, body: &str) -> PasteOutcome {
    if status == 404 || body.to_lowercase().contains("server action not found") {
        return PasteOutcome::ActionMissing;
    }
    for line in body.lines() {
        let Some((_, json)) = line.split_once(':') else { continue };
        let Ok(Value::Object(object)) = serde_json::from_str::<Value>(json) else { continue };
        let Some(success) = object.get("success").and_then(Value::as_bool) else { continue };
        if !success {
            let error = object.get("error").or(object.get("message")).and_then(Value::as_str).unwrap_or("");
            let lower = error.to_lowercase();
            if lower.contains("log in") || lower.contains("login") {
                return PasteOutcome::NeedsLogin;
            }
            return PasteOutcome::Failed(if error.is_empty() { "aSCIIaRENA didn't take the paste.".into() } else { error.into() });
        }
        if let Some(id) = paste_id(&object).or_else(|| link_id(body)) {
            return PasteOutcome::Pasted(id);
        }
        return PasteOutcome::PastedWithoutLink;
    }
    link_id(body).map_or(PasteOutcome::Unknown, PasteOutcome::Pasted)
}

fn is_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_')
}

/// An id in the answer's object: as "id", "slug"... or in a link to /paste/<id>.
fn paste_id(object: &Map<String, Value>) -> Option<String> {
    for key in ["id", "slug", "pasteId", "paste_id", "shortId", "short_id", "hash", "key"] {
        match object.get(key) {
            Some(Value::String(s)) if is_id(s) => return Some(s.clone()),
            Some(Value::Number(n)) if n.is_i64() => return Some(n.to_string()),
            _ => {}
        }
    }
    for key in ["url", "path", "href", "link", "redirect", "location"] {
        if let Some(id) = object.get(key).and_then(Value::as_str).and_then(link_id) {
            return Some(id);
        }
    }
    object.values().filter_map(Value::as_object).find_map(paste_id)
}

/// The id from a link like /paste/c95aae998294da98 anywhere in the text.
fn link_id(text: &str) -> Option<String> {
    let mut rest = text;
    while let Some(at) = rest.find("/paste/") {
        rest = &rest[at + 7..];
        let id: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
        if id.len() >= 4 && id.len() <= 64 && id != "__PAGE__" {
            return Some(id);
        }
    }
    None
}

/// Server action ids in one of the paste page's scripts, the paste ones first. Next's client code refers to an
/// action as createServerReference("<id>", callServer, void 0, findSourceMapURL, "<name>").
pub fn action_ids(script: &str) -> Vec<String> {
    let mut paste = Vec::new();
    let mut other = Vec::new();
    let mut rest = script;
    while let Some(at) = rest.find("createServerReference") {
        rest = &rest[at + "createServerReference".len()..];
        let call = rest.trim_start_matches(')');
        let Some(call) = call.strip_prefix("(\"") else { continue };
        let id: String = call.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
        if !(40..=44).contains(&id.len()) || !call[id.len()..].starts_with('"') {
            continue;
        }
        // The action's name is the last string before the call's closing parenthesis.
        let tail = &call[id.len() + 1..];
        let end = tail.find(')').unwrap_or(tail.len()).min(240);
        let args = &tail[..end.min(tail.len())];
        let name = args.rsplit('"').nth(1).unwrap_or("");
        if name.to_lowercase().contains("paste") {
            paste.push(id);
        } else {
            other.push(id);
        }
    }
    if paste.is_empty() && other.len() == 1 {
        other
    } else {
        paste
    }
}

/// The scripts a page loads (their paths), to look for the action id in.
pub fn script_paths(html: &str) -> Vec<String> {
    let mut seen = Vec::new();
    let mut rest = html;
    while let Some(at) = rest.find("src=\"/_next/static/chunks/") {
        rest = &rest[at + 5..];
        let Some(end) = rest.find('"') else { break };
        let path = &rest[..end];
        if path.ends_with(".js") && !seen.iter().any(|p: &String| p == path) {
            seen.push(path.to_string());
        }
    }
    seen
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cell, CellRect};

    #[test]
    fn amiga_text_keeps_latin1_and_default_font() {
        let bytes = text_file("Hello\tthere \u{00A9}\r\n\n", "ZourSour", &["plur".into()], &["Twisted".into()], "ASCII", false);
        let doc = AnsiFormat::read(&bytes);
        assert_eq!(doc.columns, 80);
        assert_eq!(doc.get(0, 0).code, b'H');
        assert_eq!(doc.get(8, 0).code, b't');
        assert_eq!(doc.get(14, 0).code, 0xA9);
        assert_eq!(doc.sauce.title, "ZourSour");
        assert_eq!(doc.sauce.author, "plur");
        assert_eq!(doc.sauce.group, "Twisted");
        assert!(doc.font.name.starts_with("Amiga"));
    }

    #[test]
    fn pc_art_gets_cp437_and_ibm_font() {
        let doc = AnsiFormat::read(&text_file("\u{2554}\u{2550}\u{2557}\n\u{2591}\u{2592}\u{2593}", "Box", &[], &[], "", true));
        assert_eq!(doc.get(0, 0).code, 201);
        assert_eq!(doc.get(1, 0).code, 205);
        assert_eq!(doc.get(0, 1).code, 176);
        assert_eq!(doc.rows, 2);
        assert!(doc.font.name.starts_with("IBM"));
    }

    #[test]
    fn wide_art_widens_the_canvas() {
        let line = "x".repeat(120);
        let doc = AnsiFormat::read(&text_file(&format!("{line}\n{line}"), "", &[], &[], "", true));
        assert_eq!((doc.columns, doc.rows), (120, 2));
        assert_eq!(doc.get(119, 1).code, b'x');
    }

    #[test]
    fn long_sauce_fields_are_cut_at_whole_characters() {
        let bytes = text_file("a", &"\u{00E9}".repeat(30), &[], &[], "", false);
        let sauce = &bytes[bytes.len() - 128..];
        assert_eq!(&sauce[..7], b"SAUCE00");
        assert_eq!(String::from_utf8_lossy(&sauce[7..42]).trim_end(), "\u{00E9}".repeat(17));
    }

    #[test]
    fn original_bytes_decode_as_amiga_or_pc() {
        assert_eq!(decode(&[0x48, 0xA9, 0x0D, 0x0A, 0x1A, 0x41], false), "H\u{00A9}\r\n");
        assert_eq!(decode(&[0xC9, 0xCD, 0xBB], true), "\u{2554}\u{2550}\u{2557}");
        assert!(has_sauce(&AnsiFormat::write_as(&TextDocument::new(4, 1), false, true, "20261225")));
        assert!(!has_sauce(b"plain text"));
    }

    #[test]
    fn bodies_are_what_the_paste_page_sends() {
        let v: Value = serde_json::from_slice(&paste_text_body("test")).unwrap();
        assert_eq!(v, json!(["", null, {"kind": "ascii", "content": "test\n"}]));
        let v: Value = serde_json::from_slice(&paste_ansi_body(b"\x1b[0mhi", "diertjes.ans")).unwrap();
        assert_eq!(v, json!(["diertjes.ans", null, {"kind": "ansi", "content": "G1swbWhp"}]));
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(base64(b"a"), "YQ==");
    }

    #[test]
    fn answers() {
        let not_logged_in = "0:{\"a\":\"$@1\",\"f\":\"\",\"q\":\"\",\"i\":false,\"b\":\"xx\"}\n1:{\"success\":false,\"error\":\"Log in to paste.\"}\n";
        assert_eq!(paste_outcome(200, not_logged_in), PasteOutcome::NeedsLogin);
        assert_eq!(paste_outcome(200, "1:{\"success\":false,\"error\":\"Paste is too long.\"}"), PasteOutcome::Failed("Paste is too long.".into()));
        assert_eq!(paste_outcome(200, "0:{}\n1:{\"success\":true,\"id\":\"c95aae998294da98\"}"), PasteOutcome::Pasted("c95aae998294da98".into()));
        assert_eq!(paste_outcome(200, "1:{\"success\":true,\"url\":\"/paste/c95aae998294da98\"}"), PasteOutcome::Pasted("c95aae998294da98".into()));
        assert_eq!(paste_outcome(200, "1:{\"success\":true,\"paste\":{\"slug\":\"abc123\"}}"), PasteOutcome::Pasted("abc123".into()));
        assert_eq!(paste_outcome(200, "1:{\"success\":true}"), PasteOutcome::PastedWithoutLink);
        assert_eq!(paste_outcome(404, "Server action not found."), PasteOutcome::ActionMissing);
        assert_eq!(paste_link("c95aae998294da98"), "https://asciiarena.se/paste/c95aae998294da98");
    }

    #[test]
    fn finds_the_paste_action_in_a_script() {
        let script = "var a=(0,r.createServerReference)(\"7f00aa11bb22cc33dd44ee55ff6600aa11bb22cc33\",r.callServer,void 0,r.findSourceMapURL,\"logOut\");\
                      var b=(0,r.createServerReference)(\"703ebc5c8e54b919931f14524720a3ede2da7b1ceb\",r.callServer,void 0,r.findSourceMapURL,\"createPaste\");";
        assert_eq!(action_ids(script), vec!["703ebc5c8e54b919931f14524720a3ede2da7b1ceb".to_string()]);
        let page = "<script src=\"/_next/static/chunks/0abc.js\" async=\"\"></script><script src=\"/_next/static/chunks/0abc.js\"></script>";
        assert_eq!(script_paths(page), vec!["/_next/static/chunks/0abc.js".to_string()]);
    }

    #[test]
    fn paste_text_and_ansi_file() {
        let mut doc = TextDocument::new(10, 5);
        doc.sauce.author = "orlingo".into();
        doc.set(0, 0, Cell::new(b'A', 12, 1));
        doc.set(3, 1, Cell::new(b'B', 14, 0));
        let block = doc.block(CellRect::new(0, 0, 10, 5));
        assert!(has_colours(&block));
        assert_eq!(paste_text(&block, doc.font.layout), "A\n   B");
        let back = AnsiFormat::read(&ansi_file(&block, &doc, "20261225"));
        assert_eq!(back.rows, 2);
        assert_eq!(back.get(0, 0), Cell::new(b'A', 12, 1));
        assert_eq!(back.get(3, 1), Cell::new(b'B', 14, 0));
        assert_eq!(back.sauce.author, "orlingo");
        assert_eq!(back.font.name, doc.font.name);
        assert!(!has_colours(&TextDocument::new(3, 1).block(CellRect::new(0, 0, 3, 1))));
    }
}
