//! A small window with buttons for the drawing in front: Insert on/off, Insert Row, Delete Row, Center Line,
//! Amiga Mode. It opens at every start; closing it hides it until Window → Tools.

use crate::app::app;
use gtk::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

pub struct Tools {
    window: gtk::Window,
    insert: gtk::ToggleButton,
    amiga: gtk::ToggleButton,
    syncing: Cell<bool>,
}

impl Tools {
    pub fn new() -> Rc<Tools> {
        let window = gtk::Window::builder().title("Tools").resizable(false).hide_on_close(true).build();
        let insert = gtk::ToggleButton::with_label("Insert: Off");
        insert.set_tooltip_text(Some("Typing pushes the rest of the line to the right (Edit \u{2192} Insert Mode, Insert key or Ctrl+Alt+I)"));
        let amiga = gtk::ToggleButton::with_label("Amiga Mode: Off");
        amiga.set_tooltip_text(Some("Show black as the Workbench 3.1 blue (View \u{2192} Amiga Mode). Files are not changed."));
        let insert_row = gtk::Button::with_label("Insert Row");
        insert_row.set_tooltip_text(Some("Insert an empty row at the cursor (Ctrl+\u{2191})"));
        let delete_row = gtk::Button::with_label("Delete Row");
        delete_row.set_tooltip_text(Some("Delete the row at the cursor (Ctrl+\u{2193})"));
        let center = gtk::Button::with_label("Center Line");
        center.set_tooltip_text(Some("Centre the cursor's line (Ctrl+E)"));
        let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).margin_top(10).margin_bottom(10).margin_start(10).margin_end(10).build();
        for b in [insert.upcast_ref::<gtk::Widget>(), insert_row.upcast_ref(), delete_row.upcast_ref(), center.upcast_ref(), amiga.upcast_ref()] {
            content.append(b);
        }
        window.set_child(Some(&content));
        let tools = Rc::new(Tools { window, insert, amiga, syncing: Cell::new(false) });

        let w = Rc::downgrade(&tools);
        tools.insert.connect_toggled(move |b| {
            if let Some(t) = w.upgrade() {
                if !t.syncing.get() {
                    app().set_insert_mode(b.is_active());
                    t.back_to_drawing();
                }
            }
        });
        let w = Rc::downgrade(&tools);
        tools.amiga.connect_toggled(move |b| {
            if let Some(t) = w.upgrade() {
                if !t.syncing.get() {
                    app().set_amiga_mode(b.is_active());
                    t.back_to_drawing();
                }
            }
        });
        for (button, f) in [
            (insert_row, (|e: &Rc<crate::editor::Editor>| e.insert_row()) as fn(&Rc<crate::editor::Editor>)),
            (delete_row, |e| e.delete_row()),
            (center, |e| e.center_line()),
        ] {
            let w = Rc::downgrade(&tools);
            button.connect_clicked(move |_| {
                if let Some(e) = app().front_editor() {
                    f(&e);
                }
                if let Some(t) = w.upgrade() {
                    t.back_to_drawing();
                }
            });
        }
        tools.sync();
        tools
    }

    /// The drawing keeps the keyboard: after a button, go back to it.
    fn back_to_drawing(&self) {
        if let Some(e) = app().front_editor() {
            e.present();
        }
    }

    /// Stay above the drawing in front.
    pub fn follow(&self, window: &gtk::ApplicationWindow) {
        if self.window.transient_for().as_ref() != Some(window.upcast_ref()) {
            self.window.set_transient_for(Some(window));
        }
    }

    pub fn show(&self) {
        self.window.present();
        self.back_to_drawing();
    }

    pub fn sync(&self) {
        self.syncing.set(true);
        let insert = app().insert_mode();
        self.insert.set_active(insert);
        self.insert.set_label(if insert { "Insert: On" } else { "Insert: Off" });
        let amiga = app().amiga_mode();
        self.amiga.set_active(amiga);
        self.amiga.set_label(if amiga { "Amiga Mode: On" } else { "Amiga Mode: Off" });
        self.syncing.set(false);
    }

    pub fn destroy(&self) {
        self.window.destroy();
    }
}
