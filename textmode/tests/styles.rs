//! Bold / italic / underline, Amiga ANSI, centred blocks and the Workbench view.

use textmode::{style, styled, AnsiFormat, Cell, CellBlock, CellRect, Rgb, TextDocument, WORKBENCH_BLUE};

fn styled_doc() -> TextDocument {
    let mut doc = TextDocument::new(4, 1);
    doc.set(0, 0, Cell::styled(65, 7, 0, style::BOLD));
    doc.set(1, 0, Cell::styled(66, 7, 0, style::ITALIC));
    doc.set(2, 0, Cell::styled(67, 7, 0, style::UNDERLINE));
    doc.set(3, 0, Cell::new(68, 12, 0));
    doc
}

#[test]
fn amiga_ansi_keeps_styles() {
    let back = AnsiFormat::read(&AnsiFormat::write_as(&styled_doc(), true, true, "20261217"));
    assert!(back.amiga_ansi);
    assert_eq!(back.get(0, 0), Cell::styled(65, 7, 0, style::BOLD));
    assert_eq!(back.get(1, 0), Cell::styled(66, 7, 0, style::ITALIC));
    assert_eq!(back.get(2, 0), Cell::styled(67, 7, 0, style::UNDERLINE));
    assert_eq!(back.get(3, 0), Cell::new(68, 12, 0)); // bright red, written as 91
}

#[test]
fn pc_ansi_bold_becomes_bright() {
    let back = AnsiFormat::read(&AnsiFormat::write_as(&styled_doc(), false, true, "20261217"));
    assert!(!back.amiga_ansi);
    assert_eq!(back.get(0, 0), Cell::new(65, 15, 0)); // bold grey -> white
    assert_eq!(back.get(1, 0), Cell::styled(66, 7, 0, style::ITALIC));
    assert_eq!(back.get(2, 0), Cell::styled(67, 7, 0, style::UNDERLINE));
    assert_eq!(back.get(3, 0), Cell::new(68, 12, 0));
}

#[test]
fn styled_rows() {
    assert_eq!(styled(0b0100_0000, style::BOLD, 0, 8), 0b0110_0000);
    assert_eq!(styled(0b1000_0000, style::ITALIC, 0, 8), 0b0001_0000);
    assert_eq!(styled(0b1000_0000, style::ITALIC, 6, 8), 0b1000_0000);
    assert_eq!(styled(0, style::UNDERLINE, 7, 8), 0xFF);
    assert_eq!(styled(0, style::UNDERLINE, 6, 8), 0);
}

#[test]
fn clipboard_keeps_styles_and_reads_old_blocks() {
    let block = CellBlock { columns: 1, rows: 1, cells: vec![Cell::styled(65, 7, 0, style::BOLD | style::ITALIC)] };
    assert_eq!(CellBlock::decode(&block.encoded()), Some(block));
    let old = br#"{"columns":1,"rows":1,"cells":[65,7,0]}"#;
    assert_eq!(CellBlock::decode(old).unwrap().cells[0], Cell::new(65, 7, 0));
}

#[test]
fn centered_block_moves_as_one() {
    let mut doc = TextDocument::new(10, 3);
    doc.set(0, 0, Cell::ch(65));
    doc.set(2, 1, Cell::ch(66));
    doc.set(9, 2, Cell::ch(67));
    let (changes, offset) = doc.centered_block(CellRect::new(0, 0, 4, 2)).unwrap();
    assert_eq!(offset, 3);
    for (i, c) in changes {
        doc.cells[i] = c;
    }
    assert_eq!(doc.get(3, 0).code, 65);
    assert_eq!(doc.get(5, 1).code, 66);
    assert!(doc.get(0, 0).is_blank());
    assert_eq!(doc.get(9, 2).code, 67);
    assert!(doc.centered_block(CellRect::new(3, 0, 3, 2)).is_none());
}

#[test]
fn workbench_view() {
    let mut doc = TextDocument::new(2, 1);
    doc.set(0, 0, Cell::new(65, 14, 4));
    let shown = doc.workbench_view(WORKBENCH_BLUE, Rgb::BLACK);
    assert_eq!(shown.color(shown.get(0, 0).bg), WORKBENCH_BLUE);
    assert_eq!(shown.color(shown.get(0, 0).fg), Rgb::BLACK);
    assert_eq!(shown.color(shown.get(1, 0).bg), WORKBENCH_BLUE);
    assert_eq!(shown.get(0, 0).code, 65);
}
