//! The chat for one server connection, in its own window. Closing it only hides it (Window → Chat brings it back).

use crate::editor::STATUS_NAMES;
use gtk::prelude::*;
use gtk::{glib, pango};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub struct Chat {
    window: gtk::Window,
    log: gtk::TextView,
    users: gtk::Label,
    input: gtk::Entry,
    on_send: RefCell<Option<Box<dyn Fn(&str)>>>,
    shown_once: Cell<bool>,
}

fn darker((r, g, b): (f64, f64, f64)) -> String {
    // The cursor colours are light; darken them a bit so names are readable on light and dark themes.
    let f = |v: f64| ((v * 0.72) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", f(r), f(g), f(b))
}

impl Chat {
    pub fn new(parent: &gtk::ApplicationWindow, title: &str) -> Rc<Chat> {
        let window = gtk::Window::builder().title(format!("Chat \u{2014} {title}")).default_width(460).default_height(380).hide_on_close(true).transient_for(parent).build();
        let log = gtk::TextView::builder().editable(false).cursor_visible(false).wrap_mode(gtk::WrapMode::WordChar).left_margin(6).right_margin(6).top_margin(4).bottom_margin(4).build();
        let users = gtk::Label::builder().xalign(0.0).yalign(0.0).use_markup(true).margin_start(6).margin_top(4).build();
        let input = gtk::Entry::builder().placeholder_text("Message").build();
        let log_scroll = gtk::ScrolledWindow::builder().child(&log).hexpand(true).vexpand(true).has_frame(true).build();
        let users_scroll = gtk::ScrolledWindow::builder().child(&users).width_request(130).has_frame(true).build();
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        row.append(&log_scroll);
        row.append(&users_scroll);
        let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).margin_top(8).margin_bottom(8).margin_start(8).margin_end(8).build();
        content.append(&row);
        content.append(&input);
        window.set_child(Some(&content));
        let buffer = log.buffer();
        buffer.create_tag(Some("time"), &[("foreground", &"#8a8a8a"), ("scale", &0.9f64)]);
        buffer.create_tag(Some("notice"), &[("foreground", &"#8a8a8a"), ("style", &pango::Style::Italic)]);
        let chat = Rc::new(Chat { window, log, users, input, on_send: RefCell::new(None), shown_once: Cell::new(false) });
        let w = Rc::downgrade(&chat);
        chat.input.connect_activate(move |entry| {
            let text = entry.text().trim().to_string();
            if text.is_empty() {
                return;
            }
            entry.set_text("");
            if let Some(c) = w.upgrade() {
                if let Some(f) = c.on_send.borrow().as_ref() {
                    f(&text);
                }
            }
        });
        chat
    }

    pub fn set_on_send(&self, f: impl Fn(&str) + 'static) {
        *self.on_send.borrow_mut() = Some(Box::new(f));
    }

    pub fn shown_once(&self) -> bool {
        self.shown_once.get()
    }

    pub fn show(&self) {
        self.shown_once.set(true);
        self.window.present();
    }

    fn append(&self, parts: &[(&str, &str)]) {
        let buffer = self.log.buffer();
        let mut end = buffer.end_iter();
        if buffer.char_count() > 0 {
            buffer.insert(&mut end, "\n");
        }
        for (text, tag) in parts {
            if tag.is_empty() {
                buffer.insert(&mut end, text);
            } else {
                buffer.insert_with_tags_by_name(&mut end, text, &[tag]);
            }
        }
        let mark = buffer.create_mark(None, &buffer.end_iter(), false);
        self.log.scroll_mark_onscreen(&mark);
        buffer.delete_mark(&mark);
    }

    /// `time` is milliseconds since 1970 (from the server's history), or None for now.
    pub fn message(&self, nick: &str, text: &str, color: (f64, f64, f64), time: Option<i64>) {
        let when = match time {
            Some(ms) => glib::DateTime::from_unix_local(ms / 1000),
            None => glib::DateTime::now_local(),
        };
        let stamp = when.ok().and_then(|t| t.format("%H:%M").ok()).map(|s| s.to_string()).unwrap_or_default();
        let tag = format!("nick-{}", darker(color));
        let buffer = self.log.buffer();
        if buffer.tag_table().lookup(&tag).is_none() {
            buffer.create_tag(Some(&tag), &[("foreground", &darker(color)), ("weight", &700i32)]);
        }
        self.append(&[(&format!("{stamp} "), "time"), (&format!("{nick}: "), &tag), (text, "")]);
    }

    /// A grey line: joins, leaves, font changes...
    pub fn notice(&self, text: &str) {
        self.append(&[(text, "notice")]);
    }

    pub fn set_users(&self, list: &[(String, i64, (f64, f64, f64))]) {
        let lines: Vec<String> = list
            .iter()
            .map(|(nick, status, color)| {
                let status = STATUS_NAMES.get(*status as usize).filter(|_| *status != 0).map(|s| format!(" <span foreground=\"#8a8a8a\">({s})</span>")).unwrap_or_default();
                format!("<span foreground=\"{}\">\u{25A0}</span> {}{status}", darker(*color), glib::markup_escape_text(nick))
            })
            .collect();
        self.users.set_markup(&lines.join("\n"));
    }

    pub fn disconnected(&self) {
        self.notice("Disconnected from the server.");
        self.input.set_sensitive(false);
        self.input.set_placeholder_text(Some("Disconnected"));
    }

    pub fn reconnected(&self, nick: &str) {
        self.notice(&format!("Reconnected as {nick}."));
        self.input.set_sensitive(true);
        self.input.set_placeholder_text(Some("Message"));
    }

    pub fn destroy(&self) {
        self.window.destroy();
    }
}
