use textmode::*;

fn sample() -> TextDocument {
    let mut doc = TextDocument::new(6, 4);
    for (i, ch) in "ABCDEF".bytes().enumerate() {
        doc.set(i, 1, Cell::new(ch, 3, 1));
    }
    doc
}

#[test]
fn rect_from_corners() {
    let r = CellRect::from_corners((4, 3), (1, 1));
    assert_eq!(r, CellRect::new(1, 1, 4, 3));
    assert_eq!(r.max_x(), 4);
    assert_eq!(CellRect::new(4, 2, 5, 5).clipped(6, 4), Some(CellRect::new(4, 2, 2, 2)));
}

#[test]
fn copy_block_and_text() {
    let doc = sample();
    let block = doc.block(CellRect::new(1, 1, 3, 2));
    assert_eq!(block.columns, 3);
    assert_eq!(block.cells[0], Cell::new(66, 3, 1));
    assert_eq!(block.text(CharacterLayout::Latin1), "BCD\n");
    assert_eq!(CellBlock::decode(&block.encoded()), Some(block));
}

#[test]
fn reads_blocks_copied_on_the_mac() {
    let json = br#"{"columns":2,"rows":1,"cells":[65,7,0,66,12,1]}"#;
    let block = CellBlock::decode(json).unwrap();
    assert_eq!(block.cells, vec![Cell::new(65, 7, 0), Cell::new(66, 12, 1)]);
}

#[test]
fn paste_block_is_clipped() {
    let mut doc = sample();
    let block = doc.block(CellRect::new(0, 1, 3, 1));
    let changes = doc.paste_changes(&block, 4, 3);
    assert_eq!(changes.len(), 2);
    for (i, c) in changes {
        doc.cells[i] = c;
    }
    assert_eq!(doc.get(4, 3).code, 65);
    assert_eq!(doc.get(5, 3).code, 66);
}

#[test]
fn clear() {
    assert_eq!(sample().clear_changes(CellRect::new(0, 0, 2, 4)).len(), 2);
}

#[test]
fn paste_text() {
    let doc = TextDocument::new(5, 3);
    let (changes, size) = doc.text_changes("Hi\r\nthere!", 1, 1, 7, 0);
    assert_eq!(size, CellRect::new(1, 1, 6, 2));
    assert_eq!(changes.len(), 6);
}
