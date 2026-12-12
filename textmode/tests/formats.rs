//! The fixtures were made with Moebius itself (its own reader and writer), so these tests check that the
//! Rust core reads and writes files exactly like Moebius does. They're shared with the Swift tests in the Mac repository.

use std::path::PathBuf;
use textmode::*;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn bytes(name: &str) -> Vec<u8> {
    std::fs::read(fixture(name)).unwrap_or_else(|e| panic!("missing fixture {name}: {e}"))
}

struct Expected {
    columns: usize,
    rows: usize,
    cells: Vec<[i64; 3]>,
    palette: Option<Vec<[i64; 3]>>,
    ice_colors: Option<bool>,
}

fn expected(name: &str) -> Expected {
    let v: serde_json::Value = serde_json::from_slice(&bytes(name)).unwrap();
    let triple = |x: &serde_json::Value| {
        let a = x.as_array().unwrap();
        [a[0].as_i64().unwrap(), a[1].as_i64().unwrap(), a[2].as_i64().unwrap()]
    };
    Expected {
        columns: v["columns"].as_u64().unwrap() as usize,
        rows: v["rows"].as_u64().unwrap() as usize,
        cells: v["cells"].as_array().unwrap().iter().map(triple).collect(),
        palette: v.get("palette").and_then(|p| p.as_array()).map(|p| p.iter().map(triple).collect()),
        ice_colors: v.get("ice_colors").and_then(|b| b.as_bool()),
    }
}

fn assert_matches(doc: &TextDocument, exp: &Expected) {
    assert_eq!(doc.columns, exp.columns, "columns");
    assert_eq!(doc.rows, exp.rows, "rows");
    assert_eq!(doc.cells.len(), exp.cells.len(), "cell count");
    for (i, (cell, e)) in doc.cells.iter().zip(&exp.cells).enumerate() {
        assert_eq!([cell.code as i64, cell.fg as i64, cell.bg as i64], *e, "cell {i}");
    }
    if let Some(p) = &exp.palette {
        let ours: Vec<[i64; 3]> = doc.palette.iter().map(|c| [c.r as i64, c.g as i64, c.b as i64]).collect();
        assert_eq!(&ours, p, "palette");
    }
    if let Some(ice) = exp.ice_colors {
        assert_eq!(doc.ice_colors, ice, "ice colours");
    }
}

#[test]
fn read_ansi() {
    let doc = TextDocument::read_file(&fixture("sample.ans")).unwrap();
    assert_matches(&doc, &expected("sample.ans.json"));
    assert_eq!(doc.font.name, "Amiga Topaz 1+");
    assert_eq!(doc.font.layout, CharacterLayout::Latin1);
    assert_eq!(doc.sauce.title, "Fixture");
    assert_eq!(doc.sauce.author, "AmMoebius");
    assert_eq!(doc.sauce.comments, "First comment line\nSecond line");
}

#[test]
fn read_xbin() {
    let doc = TextDocument::read_file(&fixture("sample.xb")).unwrap();
    assert_matches(&doc, &expected("sample.xb.json"));
    assert_eq!(doc.font.name, "Amiga Topaz 1+", "embedded font recognised as the bundled Topaz");
}

#[test]
fn read_bin() {
    let doc = TextDocument::read_file(&fixture("sample.bin")).unwrap();
    assert_matches(&doc, &expected("sample.bin.json"));
}

#[test]
fn read_true_color_ansi() {
    let doc = TextDocument::read_file(&fixture("truecolor.ans")).unwrap();
    assert_matches(&doc, &expected("truecolor.ans.json"));
}

#[test]
fn read_plain_text() {
    let doc = TextDocument::read_file(&fixture("plain.txt")).unwrap();
    assert_matches(&doc, &expected("plain.txt.json"));
    assert_eq!(doc.font.name, "Amiga Topaz 1+", "no SAUCE: the default font");
}

fn sample_document() -> TextDocument {
    let exp = expected("sample_expected.json");
    let mut doc = TextDocument::with_font(exp.columns, exp.rows, FontLibrary::font("Amiga Topaz 1+").unwrap());
    doc.cells = exp.cells.iter().map(|c| Cell::new(c[0] as u8, c[1] as u32, c[2] as u32)).collect();
    doc.ice_colors = true;
    doc.sauce = SauceInfo {
        title: "Fixture".into(),
        author: "AmMoebius".into(),
        group: "Tests".into(),
        comments: "First comment line\nSecond line".into(),
    };
    doc
}

/// Byte-for-byte, ignoring the SAUCE date.
fn assert_same_ignoring_date(ours: &[u8], theirs: &[u8]) {
    assert_eq!(ours.len(), theirs.len(), "length");
    let date = ours.len() - 128 + 82..ours.len() - 128 + 90;
    for i in 0..ours.len() {
        if !date.contains(&i) {
            assert_eq!(ours[i], theirs[i], "first difference at byte {i}");
        }
    }
}

#[test]
fn write_ansi_matches_moebius() {
    let out = FileFormat::Ansi.encode(&sample_document(), true, "20260101").unwrap();
    assert_same_ignoring_date(&out, &bytes("sample.ans"));
}

#[test]
fn write_bin_matches_moebius() {
    let out = FileFormat::Bin.encode(&sample_document(), true, "20260101").unwrap();
    assert_same_ignoring_date(&out, &bytes("sample.bin"));
}

#[test]
fn write_xbin_matches_moebius() {
    let out = FileFormat::XBin.encode(&sample_document(), true, "20260101").unwrap();
    assert_same_ignoring_date(&out, &bytes("sample.xb"));
}

#[test]
fn true_color_round_trip() {
    let doc = TextDocument::read_file(&fixture("truecolor.ans")).unwrap();
    let again = FileFormat::Ansi.read_bytes(&FileFormat::Ansi.encode(&doc, true, "20260101").unwrap()).unwrap();
    assert_eq!(again.cells, doc.cells);
    assert_eq!(again.palette, doc.palette);
}

#[test]
fn files_written_to_disk_read_back() {
    let dir = std::env::temp_dir().join(format!("ammoebius-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let doc = sample_document();
    // (ANSI swaps control codes 10, 13, 26 and 27 for look-alikes, like Moebius, so it's checked separately.)
    for format in [FileFormat::XBin, FileFormat::Bin] {
        let path = dir.join(format!("t.{}", format.extension()));
        doc.write_file(&path, None, true).unwrap();
        let back = TextDocument::read_file(&path).unwrap();
        assert_eq!(back.cells, doc.cells, "{format:?}");
        assert_eq!(back.sauce.title, "Fixture");
    }
    let path = dir.join("t.ans");
    doc.write_file(&path, None, true).unwrap();
    let back = TextDocument::read_file(&path).unwrap();
    assert_eq!(back.cells.len(), doc.cells.len());
    assert_eq!(back.sauce.comments, doc.sauce.comments);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn amiga_export_matches_moebius_patch() {
    assert_eq!(amiga_text(&sample_document()).bytes, bytes("sample_amiga.txt"));
}

#[test]
fn amiga_export_basics() {
    let mut doc = TextDocument::new(10, 4);
    for (i, c) in "Hi \u{e4}".chars().enumerate() {
        doc.set(i, 1, Cell::ch(c as u32 as u8));
    }
    let r = amiga_text(&doc);
    assert_eq!(r.bytes, vec![10, 72, 105, 32, 0xE4, 10]);
    assert!(r.unprintable_codes.is_empty());
}

#[test]
fn import_below_cursor() {
    let mut doc = TextDocument::new(4, 3);
    for y in 0..3 {
        doc.set(0, y, Cell::ch(65 + y as u8));
    }
    let block = CellBlock { columns: 2, rows: 2, cells: vec![Cell::ch(120), Cell::ch(121), Cell::ch(122), Cell::ch(123)] };
    assert_eq!(doc.insert_rows(&block, 0), 1);
    assert_eq!(doc.rows, 5);
    assert_eq!((0..5).map(|y| doc.get(0, y).code).collect::<Vec<_>>(), vec![65, 120, 122, 66, 67]);
    assert_eq!(doc.get(1, 1).code, 121);
    assert_eq!(doc.get(2, 1), Cell::BLANK);
}

#[test]
fn insert_row_keeps_size_when_bottom_row_is_empty() {
    let mut doc = TextDocument::new(3, 4);
    for y in 0..3 {
        doc.set(0, y, Cell::ch(65 + y as u8));
    }
    assert!(!doc.insert_row(1));
    assert_eq!(doc.rows, 4);
    assert_eq!((0..4).map(|y| doc.get(0, y).code).collect::<Vec<_>>(), vec![65, 32, 66, 67]);
}

#[test]
fn insert_row_grows_when_bottom_row_is_used() {
    let mut doc = TextDocument::new(3, 3);
    for y in 0..3 {
        doc.set(0, y, Cell::ch(65 + y as u8));
    }
    assert!(doc.insert_row(0));
    assert_eq!(doc.rows, 4);
    assert_eq!((0..4).map(|y| doc.get(0, y).code).collect::<Vec<_>>(), vec![32, 65, 66, 67]);
}

#[test]
fn delete_row() {
    let mut doc = TextDocument::new(3, 3);
    for y in 0..3 {
        doc.set(0, y, Cell::new(65 + y as u8, 14, 0));
    }
    doc.delete_row(1);
    assert_eq!(doc.rows, 3);
    assert_eq!((0..3).map(|y| doc.get(0, y).code).collect::<Vec<_>>(), vec![65, 67, 32]);
    assert_eq!(doc.get(0, 2), Cell::BLANK);
}

#[test]
fn centered_row() {
    let mut doc = TextDocument::new(10, 2);
    doc.set(0, 0, Cell::ch(65));
    doc.set(2, 0, Cell::ch(66));
    let row = doc.centered_row(0).unwrap();
    assert_eq!(row.iter().map(|c| c.code).collect::<Vec<_>>(), vec![32, 32, 32, 65, 32, 66, 32, 32, 32, 32]);
    doc.cells[0..10].copy_from_slice(&row);
    assert!(doc.centered_row(0).is_none(), "already centred");
    assert!(doc.centered_row(1).is_none(), "empty row");
    doc.set(9, 1, Cell::new(32, 7, 4));
    assert_eq!(doc.centered_row(1).unwrap()[4].bg, 4, "a coloured space counts as content");
}

#[test]
fn amiga_mode_replaces_black_only() {
    let doc = TextDocument::new(2, 1);
    let shown = doc.replacing_black(WORKBENCH_BLUE);
    assert_eq!(shown.color(0), Rgb::new(0x66, 0x88, 0xBB));
    assert_eq!(shown.color(1), doc.color(1));
}

#[test]
fn trimmed_block_drops_padding() {
    let block = TextDocument::read_file(&fixture("plain.txt")).unwrap().trimmed_block();
    assert_eq!(block.rows, 3);
    assert_eq!(block.columns, 80);
}

#[test]
fn bundled_fonts() {
    assert_eq!(FontLibrary::entries().len(), 17);
    assert_eq!(FontLibrary::font("Default").unwrap().name, "Amiga Topaz 1+");
    assert_eq!(FontLibrary::font("IBM VGA 437").unwrap().name, "IBM VGA");
    assert_eq!(FontLibrary::font("Amiga Topaz 1+").unwrap().height, 16);
    assert_eq!(FontLibrary::font("IBM VGA50").unwrap().height, 8);
}

#[test]
fn character_layouts() {
    assert_eq!(CharacterLayout::Latin1.encode('\u{e4}'), Some(0xE4));
    assert_eq!(CharacterLayout::Cp437.encode('\u{e4}'), Some(0x84));
    assert_eq!(CharacterLayout::Cp437.encode('\u{2591}'), Some(176));
    assert_eq!(CharacterLayout::Latin1.encode('\u{2591}'), None);
    assert_eq!(CharacterLayout::Latin1.encode('A'), Some(65));
    assert_eq!(CharacterLayout::Latin1.decode(0xE4), '\u{e4}');
    assert_eq!(CharacterLayout::Cp437.decode(0xDB), '\u{2588}');
    assert_eq!(CharacterLayout::Latin1.decode(10), ' ');
}

#[test]
fn renderer() {
    let mut doc = TextDocument::with_font(2, 1, FontLibrary::font("IBM VGA").unwrap());
    doc.set(0, 0, Cell::new(219, 15, 0));
    let image = render(&doc, 0, 0, 2, 1);
    assert_eq!((image.width, image.height), (16, 16));
    assert_eq!(&image.pixels[0..3], &[255, 255, 255]);
    assert_eq!(&image.pixels[8 * 3..8 * 3 + 3], &[0, 0, 0]);
}
