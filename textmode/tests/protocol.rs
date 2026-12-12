//! The CONNECTED fixtures were made with Moebius's own libtextmode.compress.

use std::path::PathBuf;
use textmode::protocol::{self, Action};
use textmode::*;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn connected(name: &str) -> TextDocument {
    let message = protocol::parse(&std::fs::read_to_string(fixture(name)).unwrap()).unwrap();
    assert_eq!(message.action(), Some(Action::Connected));
    assert_eq!(message.int("id"), Some(3));
    protocol::document_from(message.data["doc"].as_object().unwrap()).unwrap()
}

#[test]
fn connected_xbin_matches_file() {
    let remote = connected("connected_xb.json");
    let local = TextDocument::read_file(&fixture("sample.xb")).unwrap();
    assert_eq!((remote.columns, remote.rows), (local.columns, local.rows));
    assert_eq!(remote.cells, local.cells);
    assert_eq!(remote.palette, local.palette);
    assert_eq!(remote.font.name, "Amiga Topaz 1+");
    assert_eq!(remote.sauce.title, "Fixture");
    assert_eq!(remote.sauce.comments, "First comment line\nSecond line");
}

#[test]
fn connected_ansi_matches_file() {
    let remote = connected("connected_ans.json");
    let local = TextDocument::read_file(&fixture("sample.ans")).unwrap();
    assert_eq!(remote.cells, local.cells);
    assert_eq!(remote.sauce.author, "AmMoebius");
}

#[test]
fn server_font_names() {
    assert_eq!(protocol::font_named(None).name, "IBM VGA");
    assert_eq!(protocol::font_named(Some("Default")).name, "IBM VGA");
    assert_eq!(protocol::font_named(Some("Amiga MicroKnight")).name, "Amiga MicroKnight");
    assert_eq!(protocol::font_named(Some("Nope")).name, "Amiga Topaz 1+");
    let doc = protocol::document_from(serde_json::json!({"columns": 2, "rows": 1}).as_object().unwrap()).unwrap();
    assert_eq!(doc.font.name, "IBM VGA");
}

#[test]
fn font_bytes_forms() {
    use serde_json::json;
    assert_eq!(protocol::bytes_from(Some(&json!({"type": "Buffer", "data": [1, 2, 3]}))), Some(vec![1, 2, 3]));
    assert_eq!(protocol::bytes_from(Some(&json!({"1": 5, "0": 4}))), Some(vec![4, 5]));
    assert_eq!(protocol::bytes_from(Some(&json!([7, 8]))), Some(vec![7, 8]));
}

#[test]
fn draw_round_trip() {
    let text = protocol::encode(Action::Draw, serde_json::json!({"id": 2, "x": 5, "y": 9, "block": protocol::cell_json(Cell::new(219, 12, 1))}));
    let m = protocol::parse(&text).unwrap();
    assert_eq!(m.action(), Some(Action::Draw));
    assert_eq!(m.int("x"), Some(5));
    assert_eq!(protocol::cell_from(m.data.get("block")), Some(Cell::new(219, 12, 1)));
}

#[test]
fn changes_after_insert_row() {
    let mut old = TextDocument::new(3, 3);
    old.set(0, 0, Cell::ch(65));
    old.set(1, 1, Cell::ch(66));
    let mut new = old.clone();
    new.insert_row(0);
    let c = protocol::changes(&old, &new);
    assert!(c.canvas_size.is_none());
    assert_eq!(c.draws.len(), 4);
}

#[test]
fn changes_after_resize() {
    let mut old = TextDocument::new(4, 2);
    old.set(3, 1, Cell::ch(88));
    let mut new = old.clone();
    new.resize(2, 3);
    new.set(0, 2, Cell::ch(89));
    new.ice_colors = false;
    let c = protocol::changes(&old, &new);
    assert_eq!(c.canvas_size, Some((2, 3)));
    assert_eq!(c.ice_colors, Some(false));
    assert_eq!(c.draws.len(), 1);
}
