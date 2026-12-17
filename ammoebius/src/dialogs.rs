//! Dialogs: messages, files, SAUCE, canvas size, settings, connect, about.

use crate::about;
use crate::app::{app, ICON_PNG};
use crate::editor::Editor;
use crate::server::Address;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use textmode::{FileFormat, TextDocument};

thread_local! {
    /// File choosers must be kept alive until they answer.
    static CHOOSERS: RefCell<Vec<gtk::FileChooserNative>> = const { RefCell::new(Vec::new()) };
}

fn keep(chooser: &gtk::FileChooserNative) {
    CHOOSERS.with(|c| c.borrow_mut().push(chooser.clone()));
}

fn release(chooser: &gtk::FileChooserNative) {
    CHOOSERS.with(|c| c.borrow_mut().retain(|x| x != chooser));
}

pub fn message(parent: &impl IsA<gtk::Window>, kind: gtk::MessageType, text: &str, detail: &str) {
    let dialog = gtk::MessageDialog::builder()
        .transient_for(parent)
        .modal(true)
        .message_type(kind)
        .buttons(gtk::ButtonsType::Ok)
        .text(text)
        .secondary_text(detail)
        .build();
    dialog.connect_response(|d, _| d.destroy());
    dialog.present();
}

/// A question with buttons; the callback gets the index of the button pressed (the last one is the default).
/// Closing the dialog counts as the second button if there are three, else the first.
pub fn choice(parent: &impl IsA<gtk::Window>, kind: gtk::MessageType, text: &str, detail: &str, buttons: &[&str], f: impl Fn(usize) + 'static) {
    let dialog = gtk::MessageDialog::builder()
        .transient_for(parent)
        .modal(true)
        .message_type(kind)
        .buttons(gtk::ButtonsType::None)
        .text(text)
        .secondary_text(detail)
        .build();
    for (i, label) in buttons.iter().enumerate() {
        dialog.add_button(label, gtk::ResponseType::Other(i as u16));
    }
    dialog.set_default_response(gtk::ResponseType::Other(buttons.len() as u16 - 1));
    let cancel = if buttons.len() == 3 { 1 } else { 0 };
    dialog.connect_response(move |d, response| {
        d.destroy();
        match response {
            gtk::ResponseType::Other(i) => f(i as usize),
            _ => f(cancel),
        }
    });
    dialog.present();
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

pub fn open_files(parent: Option<&gtk::Window>) {
    let chooser = gtk::FileChooserNative::new(Some("Open"), parent, gtk::FileChooserAction::Open, Some("Open"), Some("Cancel"));
    chooser.set_select_multiple(true);
    let filter = gtk::FileFilter::new();
    filter.set_name(Some("ANSI, XBin, BIN and text files"));
    for pattern in ["*.ans", "*.ANS", "*.xb", "*.XB", "*.bin", "*.BIN", "*.asc", "*.ASC", "*.txt", "*.TXT", "*.nfo", "*.NFO", "*.diz", "*.DIZ"] {
        filter.add_pattern(pattern);
    }
    chooser.add_filter(&filter);
    let all = gtk::FileFilter::new();
    all.set_name(Some("All files"));
    all.add_pattern("*");
    chooser.add_filter(&all);
    chooser.connect_response(|c, response| {
        if response == gtk::ResponseType::Accept {
            let files = c.files();
            for i in 0..files.n_items() {
                if let Some(path) = files.item(i).and_downcast::<gio::File>().and_then(|f| f.path()) {
                    app().open_path(&path);
                }
            }
        }
        release(c);
    });
    keep(&chooser);
    chooser.show();
}

pub fn import(ed: &Rc<Editor>) {
    let chooser = gtk::FileChooserNative::new(
        Some("Import File Below Cursor"),
        Some(&ed.window),
        gtk::FileChooserAction::Open,
        Some("Import"),
        Some("Cancel"),
    );
    let w = Rc::downgrade(ed);
    chooser.connect_response(move |c, response| {
        if response == gtk::ResponseType::Accept {
            if let (Some(ed), Some(path)) = (w.upgrade(), c.file().and_then(|f| f.path())) {
                match TextDocument::read_file(&path) {
                    Ok(doc) => ed.import_block(doc.trimmed_block()),
                    Err(e) => message(&ed.window, gtk::MessageType::Error, &format!("Couldn't import {}", file_name(&path)), &e.to_string()),
                }
            }
        }
        release(c);
    });
    keep(&chooser);
    chooser.show();
}

/// Save As with a Format choice. The callback gets the path (with the chosen format's extension) and the
/// format, or None for Amiga ASCII.
/// What Save As writes: a drawing format, Amiga ANSI, or an export (Amiga ASCII text, a PNG picture).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveChoice {
    Drawing(FileFormat),
    AmigaAnsi,
    AmigaAscii,
    Png,
}

pub fn save_as(
    parent: &gtk::ApplicationWindow,
    current: &str,
    folder: Option<PathBuf>,
    include_sauce: bool,
    amiga_ansi: bool,
    f: impl Fn(PathBuf, SaveChoice) + 'static,
) {
    let title = if include_sauce { "Save As" } else { "Save Without SAUCE" };
    let chooser = gtk::FileChooserNative::new(Some(title), Some(parent), gtk::FileChooserAction::Save, Some("Save"), Some("Cancel"));
    let ext = std::path::Path::new(current).extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).unwrap_or_default();
    let selected = match ext.as_str() {
        "ans" if amiga_ansi => "amiga-ans".to_string(),
        "xb" | "bin" | "ans" | "txt" | "png" => ext.clone(),
        _ => "ans".into(),
    };
    // The file name extension for each choice.
    let extension = |choice: &str| if choice == "amiga-ans" { "ans".to_string() } else { choice.to_string() };
    let base = std::path::Path::new(current).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "untitled".into());
    chooser.set_current_name(&format!("{base}.{}", extension(&selected)));
    if let Some(dir) = folder {
        let _ = chooser.set_current_folder(Some(&gio::File::for_path(dir)));
    }
    chooser.add_choice(
        "format",
        "Format:",
        &[
            ("ans", "PC ANSI (.ans): bold becomes the bright colour"),
            ("amiga-ans", "Amiga ANSI (.ans): keeps bold, italic and underline"),
            ("xb", "XBin (.xb)"),
            ("bin", "Binary Text (.bin)"),
            ("txt", "Amiga ASCII (.txt): characters only, no colours or SAUCE"),
            ("png", "PNG image (.png): a picture of the drawing as shown"),
        ],
    );
    chooser.set_choice("format", &selected);
    chooser.connect_response(move |c, response| {
        if response == gtk::ResponseType::Accept {
            if let Some(mut path) = c.file().and_then(|f| f.path()) {
                let choice = c.choice("format").map(|s| s.to_string()).unwrap_or_else(|| "ans".into());
                // The format comes from the choice, not the typed name: put the right extension on.
                let known = ["ans", "xb", "bin", "txt", "png"];
                let has_known = path.extension().and_then(|e| e.to_str()).map_or(false, |e| known.contains(&e.to_ascii_lowercase().as_str()));
                let ext = extension(&choice);
                if has_known {
                    path.set_extension(&ext);
                } else {
                    let name = format!("{}.{ext}", file_name(&path));
                    path.set_file_name(name);
                }
                let picked = match choice.as_str() {
                    "xb" => SaveChoice::Drawing(FileFormat::XBin),
                    "bin" => SaveChoice::Drawing(FileFormat::Bin),
                    "txt" => SaveChoice::AmigaAscii,
                    "png" => SaveChoice::Png,
                    "amiga-ans" => SaveChoice::AmigaAnsi,
                    _ => SaveChoice::Drawing(FileFormat::Ansi),
                };
                f(path, picked);
            }
        }
        release(c);
    });
    keep(&chooser);
    chooser.show();
}

/// A dialog with a grid of labelled fields and OK/Cancel.
fn form(parent: Option<&gtk::Window>, title: &str, info: &str, ok: &str, rows: &[(&str, &gtk::Widget)]) -> gtk::Dialog {
    let dialog = gtk::Dialog::with_buttons(Some(title), parent, gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT, &[("Cancel", gtk::ResponseType::Cancel), (ok, gtk::ResponseType::Ok)]);
    dialog.set_default_response(gtk::ResponseType::Ok);
    let grid = gtk::Grid::builder().row_spacing(8).column_spacing(10).margin_top(16).margin_bottom(12).margin_start(16).margin_end(16).build();
    let mut row = 0;
    if !info.is_empty() {
        let label = gtk::Label::builder().label(info).wrap(true).xalign(0.0).max_width_chars(46).build();
        label.add_css_class("dim-label");
        grid.attach(&label, 0, 0, 2, 1);
        row = 1;
    }
    for (label, widget) in rows {
        let l = gtk::Label::builder().label(*label).xalign(1.0).build();
        grid.attach(&l, 0, row, 1, 1);
        widget.set_hexpand(true);
        grid.attach(*widget, 1, row, 1, 1);
        row += 1;
    }
    dialog.content_area().append(&grid);
    dialog
}

fn entry(text: &str, max: i32) -> gtk::Entry {
    let e = gtk::Entry::builder().text(text).activates_default(true).width_chars(24).build();
    if max > 0 {
        e.set_max_length(max);
    }
    e
}

pub fn canvas_size(ed: &Rc<Editor>) {
    let (columns, rows) = {
        let d = ed.doc();
        (d.columns, d.rows)
    };
    let c = entry(&columns.to_string(), 5);
    let r = entry(&rows.to_string(), 6);
    let dialog = form(Some(ed.window.upcast_ref()), "Canvas Size", "Content outside the new size is cut off.", "Resize", &[("Columns:", c.upcast_ref()), ("Rows:", r.upcast_ref())]);
    let w = Rc::downgrade(ed);
    dialog.connect_response(move |d, response| {
        d.destroy();
        let Some(ed) = w.upgrade() else { return };
        if response != gtk::ResponseType::Ok {
            return;
        }
        match (c.text().trim().parse::<usize>(), r.text().trim().parse::<usize>()) {
            (Ok(columns), Ok(rows)) if (1..=2000).contains(&columns) && (1..=10000).contains(&rows) => ed.resize_canvas(columns, rows),
            _ => message(&ed.window, gtk::MessageType::Error, "Invalid size", "Columns must be 1\u{2013}2000 and rows 1\u{2013}10000."),
        }
    });
    dialog.present();
}

pub fn sauce(ed: &Rc<Editor>) {
    let current = ed.doc().sauce.clone();
    let title = entry(&current.title, 35);
    let author = entry(&current.author, 20);
    let group = entry(&current.group, 20);
    let comments = gtk::TextView::builder().wrap_mode(gtk::WrapMode::WordChar).accepts_tab(false).build();
    comments.buffer().set_text(&current.comments);
    let scroll = gtk::ScrolledWindow::builder().child(&comments).min_content_height(70).has_frame(true).build();
    let dialog = form(
        Some(ed.window.upcast_ref()),
        "SAUCE Info",
        "Title up to 35 characters, author and group up to 20. Comments are wrapped at 64 characters per line.",
        "OK",
        &[("Title:", title.upcast_ref()), ("Author:", author.upcast_ref()), ("Group:", group.upcast_ref()), ("Comments:", scroll.upcast_ref())],
    );
    let w = Rc::downgrade(ed);
    dialog.connect_response(move |d, response| {
        d.destroy();
        let Some(ed) = w.upgrade() else { return };
        if response != gtk::ResponseType::Ok {
            return;
        }
        let buffer = comments.buffer();
        let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).to_string();
        ed.set_sauce(textmode::SauceInfo {
            title: title.text().chars().take(35).collect(),
            author: author.text().chars().take(20).collect(),
            group: group.text().chars().take(20).collect(),
            comments: text.trim_end_matches('\n').to_string(),
        });
    });
    dialog.present();
}

pub fn settings(parent: Option<&gtk::Window>) {
    let s = app().settings();
    let (a, g) = (s.author.clone(), s.group.clone());
    let author = entry(&a, 20);
    author.set_placeholder_text(Some("Your name or handle"));
    let group = entry(&g, 20);
    let dialog = form(
        parent,
        "Your SAUCE Info",
        "Every new drawing gets this author and group in its SAUCE info, and they're your name and group on Moebius servers. Up to 20 characters each.",
        "OK",
        &[("Author:", author.upcast_ref()), ("Group:", group.upcast_ref())],
    );
    dialog.connect_response(move |d, response| {
        d.destroy();
        if response == gtk::ResponseType::Ok {
            app().update_settings(|s| {
                s.author = author.text().trim().chars().take(20).collect();
                s.group = group.text().trim().chars().take(20).collect();
            });
            app().identity_changed();
        }
    });
    dialog.present();
}

/// Moebius-style address: host[:port][/path], with or without ws:// or http://.
fn parse_address(text: &str, port_text: &str) -> Option<(String, u16, String)> {
    let mut host = text.trim().to_string();
    for prefix in ["ws://", "http://"] {
        if host.to_ascii_lowercase().starts_with(prefix) {
            host = host[prefix.len()..].to_string();
        }
    }
    let mut path = String::new();
    if let Some(slash) = host.find('/') {
        path = host[slash + 1..].trim_matches('/').to_string();
        host.truncate(slash);
    }
    let mut port = port_text.trim().to_string();
    if let Some(colon) = host.rfind(':') {
        if !host[..colon].contains(':') {
            let rest = host[colon + 1..].to_string();
            if !rest.is_empty() {
                port = rest;
            }
            host.truncate(colon);
        }
    }
    let port: u16 = port.parse().ok().filter(|p| *p > 0)?;
    (!host.is_empty()).then_some((host, port, path))
}

pub fn connect(parent: Option<&gtk::Window>) {
    let s = app().settings();
    let (h, p, nick, group, author_empty) = (s.server_host.clone(), s.server_port, s.nick(), s.group.clone(), s.author.trim().is_empty());
    let host = entry(&h, 0);
    host.set_placeholder_text(Some("thehostel.bbs.io"));
    let port = entry(&p.to_string(), 5);
    let password = gtk::PasswordEntry::builder().activates_default(true).show_peek_icon(true).build();
    let identity = if author_empty {
        "No author is set in Edit \u{2192} Settings, so you'll appear as Anonymous.".to_string()
    } else if group.is_empty() {
        format!("You'll appear as {nick} (set in Edit \u{2192} Settings).")
    } else {
        format!("You'll appear as {nick} / {group} (set in Edit \u{2192} Settings).")
    };
    let dialog = form(
        parent,
        "Connect to Server",
        &format!("{identity} Leave the password empty if the server has none."),
        "Connect",
        &[("Server address:", host.upcast_ref()), ("Port:", port.upcast_ref()), ("Password:", password.upcast_ref())],
    );
    if !h.is_empty() {
        password.grab_focus();
    }
    let parent = parent.cloned();
    dialog.connect_response(move |d, response| {
        d.destroy();
        if response != gtk::ResponseType::Ok {
            return;
        }
        let Some((host_name, port_number, path)) = parse_address(&host.text(), &port.text()) else {
            if let Some(w) = &parent {
                message(w, gtk::MessageType::Error, "Can't connect", "Fill in the server address and a port from 1 to 65535.");
            }
            return;
        };
        app().update_settings(|s| {
            s.server_host = host_name.clone();
            s.server_port = port_number;
        });
        let s = app().settings();
        let (nick, group) = (s.nick(), s.group.clone());
        app().connect_to(Address { host: host_name, port: port_number, path, password: password.text().to_string(), nick, group });
    });
    dialog.present();
}

/// A small window shown while connecting, with a Cancel button.
pub struct Connecting {
    window: gtk::Window,
    label: gtk::Label,
    on_cancel: RefCell<Option<Box<dyn Fn()>>>,
}

impl Connecting {
    pub fn new(parent: Option<&gtk::Window>, server: &str) -> Rc<Connecting> {
        let window = gtk::Window::builder().title(format!("Connecting to {server}")).modal(true).resizable(false).deletable(false).build();
        if let Some(p) = parent {
            window.set_transient_for(Some(p));
        }
        let label = gtk::Label::new(Some("Connecting\u{2026}"));
        let spinner = gtk::Spinner::new();
        spinner.start();
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.append(&spinner);
        row.append(&label);
        let cancel = gtk::Button::with_label("Cancel");
        cancel.set_halign(gtk::Align::End);
        let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).margin_top(16).margin_bottom(16).margin_start(20).margin_end(20).build();
        content.append(&row);
        content.append(&cancel);
        window.set_child(Some(&content));
        let this = Rc::new(Connecting { window, label, on_cancel: RefCell::new(None) });
        let w = Rc::downgrade(&this);
        cancel.connect_clicked(move |_| {
            if let Some(c) = w.upgrade() {
                c.close();
                if let Some(f) = c.on_cancel.borrow_mut().take() {
                    f();
                }
            }
        });
        this.window.present();
        this
    }

    pub fn set_on_cancel(&self, f: impl Fn() + 'static) {
        *self.on_cancel.borrow_mut() = Some(Box::new(f));
    }

    pub fn set_text(&self, text: &str) {
        self.label.set_text(text);
    }

    pub fn close(&self) {
        self.window.destroy();
    }
}

pub fn about(parent: Option<&gtk::Window>) {
    let dialog = gtk::AboutDialog::builder()
        .program_name(about::NAME)
        .version(about::VERSION)
        .comments(about::CREDITS)
        .copyright(about::COPYRIGHT)
        .website(about::WEBSITE)
        .license_type(gtk::License::Apache20)
        .modal(true)
        .build();
    if let Ok(texture) = gdk::Texture::from_bytes(&glib::Bytes::from_static(ICON_PNG)) {
        dialog.set_logo(Some(&texture));
    }
    if let Some(p) = parent {
        dialog.set_transient_for(Some(p));
    }
    dialog.present();
}

#[cfg(test)]
mod tests {
    use super::parse_address;

    #[test]
    fn addresses() {
        assert_eq!(parse_address("thehostel.bbs.io", "8000"), Some(("thehostel.bbs.io".into(), 8000, "".into())));
        assert_eq!(parse_address("mini:9000/server.xb", "8000"), Some(("mini".into(), 9000, "server.xb".into())));
        assert_eq!(parse_address("ws://mini/server.xb", "8000"), Some(("mini".into(), 8000, "server.xb".into())));
        assert_eq!(parse_address("", "8000"), None);
        assert_eq!(parse_address("mini", "x"), None);
    }
}
