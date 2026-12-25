//! A drawing window: canvas, colour bar, status line, and everything you can do to a drawing.

use crate::amiga_keys::{self, AltOutput, DeadKey};
use crate::app::app;
use crate::chat::Chat;
use crate::dialogs::{self, SaveChoice};
use crate::server::{Address, Connection, Event};
use gtk::prelude::*;
use gtk::{cairo, gdk, gio, glib, pango};
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use textmode::protocol::{self, Action, Message};
use textmode::{Cell, CellBlock, CellRect, Change, FileFormat, FontLibrary, Rgb, TextDocument, CELLBLOCK_MIME, WORKBENCH_BLUE};

/// F1-F12 characters (Moebius's default F-key set).
const FUNCTION_KEY_CODES: [u8; 12] = [176, 177, 178, 219, 223, 220, 221, 222, 254, 250, 32, 32];
const ZOOM_LEVELS: [usize; 4] = [1, 2, 3, 4];
const PALETTE_SWATCH: f64 = 24.0;
const PALETTE_GAP: f64 = 3.0;
const PALETTE_PREVIEW: f64 = 40.0;
/// Width the colour bar needs for the preview and all 16 colours.
pub const PALETTE_MIN_WIDTH: i32 = (40 + 10 + 16 * 27 - 3) as i32;

/// Another person on the server.
#[derive(Clone, Debug)]
pub struct RemoteUser {
    pub nick: String,
    pub status: i64,
    /// Where their cursor is, or None when hidden.
    pub cursor: Option<(usize, usize)>,
}

/// A colour per user id, for their cursor and their name in the chat.
pub fn user_color(id: i64) -> (f64, f64, f64) {
    const COLORS: [(f64, f64, f64); 6] =
        [(1.0, 0.33, 0.80), (0.25, 0.85, 1.0), (1.0, 0.85, 0.20), (0.40, 1.0, 0.45), (1.0, 0.55, 0.20), (0.65, 0.50, 1.0)];
    COLORS[id.rem_euclid(COLORS.len() as i64) as usize]
}

pub const STATUS_NAMES: [&str; 4] = ["active", "idle", "away", "web viewer"];

enum UndoStep {
    Cells { changes: Vec<(usize, Cell, Cell)>, before: (usize, usize), after: (usize, usize) },
    Document { before: Box<TextDocument>, after: Box<TextDocument>, cursor_before: (usize, usize), cursor_after: (usize, usize) },
}

struct State {
    doc: TextDocument,
    path: Option<PathBuf>,
    dirty: bool,
    cursor: (usize, usize),
    fg: u32,
    bg: u32,
    zoom: usize,
    selection: Option<CellRect>,
    anchor: Option<(i64, i64)>,
    undo: Vec<UndoStep>,
    redo: Vec<UndoStep>,
    /// The server drawing's name, kept after a disconnect for the window title.
    server_name: Option<String>,
    /// The name of an unsaved drawing that came from aSCIIaRENA.
    suggested_name: Option<String>,
    server_address: Option<Address>,
    remote_users: BTreeMap<i64, RemoteUser>,
    pending_accent: Option<DeadKey>,
    /// A desktop dead key / compose sequence waiting for its letter (the input method's preedit).
    preedit: String,
    im: Option<gtk::IMMulticontext>,
    right_alt_down: bool,
    close_confirmed: bool,
}

pub struct Editor {
    pub window: gtk::ApplicationWindow,
    canvas: gtk::DrawingArea,
    /// Scroll positions. The canvas is only as big as the window and draws the visible part: GTK can't draw a
    /// widget taller than about 32,000 pixels (a drawing of 2,000+ rows).
    hadj: gtk::Adjustment,
    vadj: gtk::Adjustment,
    hbar: gtk::Scrollbar,
    vbar: gtk::Scrollbar,
    palette: gtk::DrawingArea,
    status: gtk::Label,
    st: RefCell<State>,
    actions: RefCell<HashMap<&'static str, gio::SimpleAction>>,
    connection: RefCell<Option<Rc<Connection>>>,
    reconnecting: RefCell<Option<Rc<Connection>>>,
    chat: RefCell<Option<Rc<Chat>>>,
}

fn rgb(c: Rgb) -> (f64, f64, f64) {
    (c.r as f64 / 255.0, c.g as f64 / 255.0, c.b as f64 / 255.0)
}

impl Editor {
    pub fn new(doc: TextDocument, path: Option<PathBuf>, connection: Option<Rc<Connection>>, welcome: Map<String, Value>) -> Rc<Editor> {
        let window = gtk::ApplicationWindow::builder().application(&app().gtk).show_menubar(true).build();
        let canvas = gtk::DrawingArea::builder().focusable(true).can_focus(true).hexpand(true).vexpand(true).build();
        let hadj = gtk::Adjustment::new(0.0, 0.0, 1.0, 1.0, 1.0, 1.0);
        let vadj = gtk::Adjustment::new(0.0, 0.0, 1.0, 1.0, 1.0, 1.0);
        let scrolled = gtk::Grid::new();
        scrolled.attach(&canvas, 0, 0, 1, 1);
        let vbar = gtk::Scrollbar::new(gtk::Orientation::Vertical, Some(&vadj));
        let hbar = gtk::Scrollbar::new(gtk::Orientation::Horizontal, Some(&hadj));
        scrolled.attach(&vbar, 1, 0, 1, 1);
        scrolled.attach(&hbar, 0, 1, 1, 1);
        scrolled.add_css_class("ammoebius-canvas-background");
        let palette = gtk::DrawingArea::builder().content_height(34).content_width(PALETTE_MIN_WIDTH).halign(gtk::Align::Start).build();
        palette.set_margin_start(8);
        palette.set_margin_end(8);
        palette.set_margin_top(6);
        let status = gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::End).build();
        status.add_css_class("monospace");
        status.add_css_class("dim-label");
        status.set_margin_start(10);
        status.set_margin_end(10);
        status.set_margin_top(4);
        status.set_margin_bottom(6);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&scrolled);
        content.append(&palette);
        content.append(&status);
        window.set_child(Some(&content));

        let server_name = connection.as_ref().map(|c| c.display_name());
        let server_address = connection.as_ref().map(|c| c.address.borrow().clone());
        let editor = Rc::new(Editor {
            window,
            canvas,
            hadj,
            vadj,
            hbar,
            vbar,
            palette,
            status,
            st: RefCell::new(State {
                doc,
                path,
                dirty: false,
                cursor: (0, 0),
                fg: 7,
                bg: 0,
                zoom: 1,
                selection: None,
                anchor: None,
                undo: Vec::new(),
                redo: Vec::new(),
                server_name,
                suggested_name: None,
                server_address,
                remote_users: BTreeMap::new(),
                pending_accent: None,
                preedit: String::new(),
                im: None,
                right_alt_down: false,
                close_confirmed: false,
            }),
            actions: RefCell::new(HashMap::new()),
            connection: RefCell::new(connection.clone()),
            reconnecting: RefCell::new(None),
            chat: RefCell::new(None),
        });
        editor.setup_drawing();
        editor.setup_input();
        editor.setup_actions();
        editor.setup_window();
        editor.update_canvas_size();
        editor.fit_window();
        editor.update_title();
        editor.update_status();
        editor.sync_actions();
        if let Some(c) = connection {
            let w = Rc::downgrade(&editor);
            c.set_on_event(move |event| {
                if let Some(ed) = w.upgrade() {
                    ed.server_event(event);
                }
            });
            editor.start_chat(&c, &welcome);
            let (x, y) = editor.st.borrow().cursor;
            c.send(Action::Cursor, json!({"x": x, "y": y}));
        }
        editor
    }

    pub fn present(self: &Rc<Self>) {
        self.window.present();
        self.canvas.grab_focus();
        if let Some(chat) = self.chat.borrow().as_ref() {
            if !chat.shown_once() {
                chat.show();
            }
        }
    }

    // MARK: - Small helpers

    pub fn doc(&self) -> std::cell::Ref<'_, TextDocument> {
        std::cell::Ref::map(self.st.borrow(), |s| &s.doc)
    }

    pub fn path(&self) -> Option<PathBuf> {
        self.st.borrow().path.clone()
    }

    pub fn is_dirty(&self) -> bool {
        self.st.borrow().dirty
    }

    /// A new, untouched window (replaced when you open a file).
    pub fn is_pristine(&self) -> bool {
        let s = self.st.borrow();
        s.path.is_none() && !s.dirty && s.server_name.is_none() && s.suggested_name.is_none()
    }

    /// A name for a drawing that isn't saved yet but came from somewhere (aSCIIaRENA): the window title and the
    /// name Save As starts with.
    pub fn set_suggested_name(&self, name: &str) {
        self.st.borrow_mut().suggested_name = Some(name.to_string());
        self.update_title();
    }

    /// The selection, if there is one.
    pub fn selection(&self) -> Option<CellRect> {
        self.st.borrow().selection
    }

    pub fn is_connected(&self) -> bool {
        self.connection.borrow().is_some()
    }

    pub fn display_name(&self) -> String {
        let s = self.st.borrow();
        if let Some(p) = &s.path {
            return p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        }
        if let Some(name) = &s.suggested_name {
            return name.clone();
        }
        if let Some(name) = &s.server_name {
            return if self.is_connected() { name.clone() } else { format!("{name} (disconnected)") };
        }
        "Untitled".into()
    }

    fn set_dirty(&self, dirty: bool) {
        if self.st.borrow().dirty != dirty {
            self.st.borrow_mut().dirty = dirty;
            self.update_title();
        }
    }

    fn update_title(&self) {
        let prefix = if self.st.borrow().dirty { "*" } else { "" };
        self.window.set_title(Some(&format!("{prefix}{} \u{2014} AmMoebius", self.display_name())));
    }

    fn update_status(&self) {
        let s = self.st.borrow();
        let format = if self.is_connected() {
            "on server".to_string()
        } else {
            match s.path.as_deref() {
                None => "new".to_string(),
                Some(p) if FileFormat::from_path(p) == FileFormat::Ansi => {
                    if s.doc.amiga_ansi { "Amiga ANSI" } else { "PC ANSI" }.to_string()
                }
                Some(p) => FileFormat::from_path(p).display_name().to_string(),
            }
        };
        let ice = if s.doc.ice_colors { "ice" } else { "blink" };
        let mode = if app().insert_mode() { "insert" } else { "overwrite" };
        self.status.set_text(&format!(
            "Col {}, Row {}   {}\u{00D7}{}   {}   {}   {}   {}",
            s.cursor.0 + 1,
            s.cursor.1 + 1,
            s.doc.columns,
            s.doc.rows,
            s.doc.font.name,
            ice,
            mode,
            format
        ));
    }

    fn cell_size(&self) -> (f64, f64) {
        let s = self.st.borrow();
        ((8 * s.zoom) as f64, (s.doc.font.height * s.zoom) as f64)
    }

    /// The drawing's size in pixels at the current zoom.
    fn document_size(&self) -> (f64, f64) {
        let s = self.st.borrow();
        ((s.doc.columns * 8 * s.zoom) as f64, (s.doc.rows * s.doc.font.height * s.zoom) as f64)
    }

    /// The scroll ranges follow the drawing's size and the window's.
    fn update_canvas_size(&self) {
        let (w, h) = self.document_size();
        let (vw, vh) = (self.canvas.width().max(1) as f64, self.canvas.height().max(1) as f64);
        for (adj, bar, size, view) in [(&self.hadj, &self.hbar, w, vw), (&self.vadj, &self.vbar, h, vh)] {
            adj.configure(adj.value().min((size - view).max(0.0)), 0.0, size.max(view), view / 10.0, view * 0.9, view);
            // Scroll bars only when there's something to scroll.
            let needed = size > view;
            if bar.is_visible() != needed {
                bar.set_visible(needed);
            }
        }
        self.canvas.queue_draw();
    }

    /// Where the drawing's top-left corner is on the canvas: centred when it's smaller than the window,
    /// otherwise moved by the scroll position.
    fn origin(&self) -> (f64, f64) {
        let (w, h) = self.document_size();
        let (vw, vh) = (self.canvas.width() as f64, self.canvas.height() as f64);
        let ox = if w < vw { ((vw - w) / 2.0).floor() } else { -self.hadj.value().round() };
        let oy = if h < vh { ((vh - h) / 2.0).floor() } else { -self.vadj.value().round() };
        (ox, oy)
    }

    fn fit_window(&self) {
        let (w, h) = {
            let s = self.st.borrow();
            ((s.doc.columns * 8 * s.zoom) as i32, (s.doc.rows * s.doc.font.height * s.zoom) as i32)
        };
        let width = (w + 24).max(PALETTE_MIN_WIDTH + 16).min(1600);
        let height = (h + 24 + 34 + 60).min(900).max(260);
        self.window.set_default_size(width, height);
    }

    fn visible_rows(&self) -> usize {
        let (_, ch) = self.cell_size();
        ((self.canvas.height() as f64 / ch) as usize).max(1)
    }

    fn scroll_to_cursor(&self) {
        let (cw, ch) = self.cell_size();
        let (x, y) = self.st.borrow().cursor;
        for (adj, pos, size) in [(&self.hadj, x as f64 * cw, cw), (&self.vadj, y as f64 * ch, ch)] {
            let (value, page) = (adj.value(), adj.page_size());
            if pos < value {
                adj.set_value(pos);
            } else if pos + size > value + page {
                adj.set_value(pos + size - page);
            }
        }
    }

    fn redraw(&self) {
        self.canvas.queue_draw();
    }

    fn action(&self, name: &str) -> Option<gio::SimpleAction> {
        self.actions.borrow().get(name).cloned()
    }

    /// Menu item states that depend on this window.
    fn sync_actions(&self) {
        let (has_selection, font, ice, can_undo, can_redo) = {
            let s = self.st.borrow();
            (s.selection.is_some(), s.doc.font.name.clone(), s.doc.ice_colors, !s.undo.is_empty(), !s.redo.is_empty())
        };
        for name in ["copy", "cut", "delete"] {
            if let Some(a) = self.action(name) {
                a.set_enabled(has_selection);
            }
        }
        if let Some(a) = self.action("undo") {
            a.set_enabled(can_undo);
        }
        if let Some(a) = self.action("redo") {
            a.set_enabled(can_redo);
        }
        if let Some(a) = self.action("chat") {
            a.set_enabled(self.chat.borrow().is_some());
        }
        if let Some(a) = self.action("font") {
            a.set_state(&font.to_variant());
        }
        if let Some(a) = self.action("ice-colors") {
            a.set_state(&ice.to_variant());
        }
    }

    pub fn mode_changed(&self) {
        self.update_status();
        self.redraw();
        self.palette.queue_draw();
    }

    pub fn show_error(&self, message: &str, detail: &str) {
        dialogs::message(&self.window, gtk::MessageType::Error, message, detail);
    }

    fn show_warning(&self, message: &str, detail: &str) {
        dialogs::message(&self.window, gtk::MessageType::Warning, message, detail);
    }

    // MARK: - Drawing

    /// The cells as shown: in Amiga Mode, black text on Workbench blue whatever the colours are.
    fn render_shown(doc: &TextDocument, x0: i64, y0: i64, columns: usize, rows: usize) -> textmode::Image {
        if app().amiga_mode() {
            textmode::render_workbench(doc, WORKBENCH_BLUE, Rgb::BLACK, x0, y0, columns, rows)
        } else {
            textmode::render(doc, x0, y0, columns, rows)
        }
    }

    fn setup_drawing(self: &Rc<Self>) {
        let w = Rc::downgrade(self);
        self.canvas.set_draw_func(move |_, cr, _, _| {
            if let Some(ed) = w.upgrade() {
                let _ = ed.draw_canvas(cr);
            }
        });
        // A new window size: new scroll ranges.
        let w = Rc::downgrade(self);
        self.canvas.connect_resize(move |_, _, _| {
            if let Some(ed) = w.upgrade() {
                ed.update_canvas_size();
            }
        });
        for adj in [&self.hadj, &self.vadj] {
            let w = Rc::downgrade(self);
            adj.connect_value_changed(move |_| {
                if let Some(ed) = w.upgrade() {
                    ed.canvas.queue_draw();
                }
            });
        }
        // The mouse wheel and touchpad scroll the drawing (Shift + wheel sideways), at GTK's own speed.
        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        let w = Rc::downgrade(self);
        scroll.connect_scroll(move |c, dx, dy| {
            let Some(ed) = w.upgrade() else { return glib::Propagation::Proceed };
            let (mut dx, mut dy) = (dx, dy);
            if c.current_event_state().contains(gdk::ModifierType::SHIFT_MASK) && dx == 0.0 {
                (dx, dy) = (dy, 0.0);
            }
            for (adj, delta) in [(&ed.hadj, dx), (&ed.vadj, dy)] {
                if delta != 0.0 {
                    let step = adj.page_size().powf(2.0 / 3.0);
                    adj.set_value((adj.value() + delta * step).clamp(0.0, (adj.upper() - adj.page_size()).max(0.0)));
                }
            }
            glib::Propagation::Stop
        });
        self.canvas.add_controller(scroll);
        let w = Rc::downgrade(self);
        self.palette.set_draw_func(move |_, cr, _, h| {
            if let Some(ed) = w.upgrade() {
                let _ = ed.draw_palette(cr, h as f64);
            }
        });
    }

    fn draw_canvas(&self, cr: &cairo::Context) -> Result<(), cairo::Error> {
        // The background around the drawing, then the drawing at its place (centred or scrolled).
        cr.set_source_rgb(0x1f as f64 / 255.0, 0x1f as f64 / 255.0, 0x1f as f64 / 255.0);
        cr.paint()?;
        let (ox, oy) = self.origin();
        cr.translate(ox, oy);
        let s = self.st.borrow();
        let doc = &s.doc;
        let z = s.zoom as f64;
        let (cw, ch) = (8.0 * z, doc.font.height as f64 * z);
        let (x1, y1, x2, y2) = cr.clip_extents()?;
        let c0 = ((x1 / cw).floor().max(0.0) as usize).min(doc.columns);
        let c1 = ((x2 / cw).ceil().max(0.0) as usize).min(doc.columns);
        let r0 = ((y1 / ch).floor().max(0.0) as usize).min(doc.rows);
        let r1 = ((y2 / ch).ceil().max(0.0) as usize).min(doc.rows);
        if c1 > c0 && r1 > r0 {
            let image = Self::render_shown(doc, c0 as i64, r0 as i64, c1 - c0, r1 - r0);
            let stride = cairo::Format::Rgb24.stride_for_width(image.width as u32).map_err(|_| cairo::Error::InvalidStride)? as usize;
            let mut data = vec![0u8; stride * image.height];
            for y in 0..image.height {
                for x in 0..image.width {
                    let src = (y * image.width + x) * 3;
                    let dst = y * stride + x * 4;
                    data[dst] = image.pixels[src + 2];
                    data[dst + 1] = image.pixels[src + 1];
                    data[dst + 2] = image.pixels[src];
                }
            }
            let surface = cairo::ImageSurface::create_for_data(data, cairo::Format::Rgb24, image.width as i32, image.height as i32, stride as i32)?;
            cr.save()?;
            cr.translate(c0 as f64 * cw, r0 as f64 * ch);
            cr.scale(z, z);
            cr.set_source_surface(&surface, 0.0, 0.0)?;
            cr.source().set_filter(cairo::Filter::Nearest);
            cr.paint()?;
            cr.restore()?;
        }

        // Selection: a tinted area with a dashed outline.
        if let Some(sel) = s.selection {
            let (x, y, w, h) = (sel.x as f64 * cw, sel.y as f64 * ch, sel.width as f64 * cw, sel.height as f64 * ch);
            cr.set_source_rgba(0.35, 0.55, 1.0, 0.35);
            cr.rectangle(x, y, w, h);
            cr.fill()?;
            cr.set_source_rgb(1.0, 1.0, 1.0);
            cr.set_line_width(1.0);
            cr.set_dash(&[4.0, 3.0], 0.0);
            cr.rectangle(x + 0.5, y + 0.5, w - 1.0, h - 1.0);
            cr.stroke()?;
            cr.set_dash(&[], 0.0);
        }

        // Cursor: a white outline with a black inner outline, visible on any colour.
        let (cx, cy) = (s.cursor.0 as f64 * cw, s.cursor.1 as f64 * ch);
        cr.set_line_width(2.0);
        cr.set_source_rgb(1.0, 1.0, 1.0);
        cr.rectangle(cx + 1.0, cy + 1.0, cw - 2.0, ch - 2.0);
        cr.stroke()?;
        cr.set_line_width(1.0);
        cr.set_source_rgb(0.0, 0.0, 0.0);
        cr.rectangle(cx + 2.5, cy + 2.5, cw - 5.0, ch - 5.0);
        cr.stroke()?;

        // A dead key waiting for its letter (desktop compose/dead keys, or right Alt with F...K) is shown in the
        // cursor cell on a yellow background. Backspace cancels it.
        let accent = if s.preedit.is_empty() { s.pending_accent.map(|a| a.spacing().to_string()).unwrap_or_default() } else { s.preedit.clone() };
        if !accent.is_empty() {
            cr.set_source_rgb(1.0, 0.8, 0.0);
            cr.rectangle(cx + 2.0, cy + 2.0, cw - 4.0, ch - 4.0);
            cr.fill()?;
            let layout = self.canvas.create_pango_layout(Some(&accent));
            let size = ((ch * 0.6).max(7.0) * pango::SCALE as f64) as i32;
            let mut font = pango::FontDescription::from_string("Sans Bold");
            font.set_absolute_size(size as f64);
            layout.set_font_description(Some(&font));
            let (tw, th) = layout.pixel_size();
            cr.set_source_rgb(0.0, 0.0, 0.0);
            cr.move_to(cx + (cw - tw as f64) / 2.0, cy + (ch - th as f64) / 2.0);
            pangocairo::functions::show_layout(cr, &layout);
        }

        // Other people's cursors: a box in their colour with a name tag.
        for (&id, user) in &s.remote_users {
            let Some((ux, uy)) = user.cursor else { continue };
            if ux >= doc.columns || uy >= doc.rows {
                continue;
            }
            let (r, g, b) = user_color(id);
            let (x, y) = (ux as f64 * cw, uy as f64 * ch);
            cr.set_source_rgb(r, g, b);
            cr.set_line_width(2.0);
            cr.rectangle(x + 1.0, y + 1.0, cw - 2.0, ch - 2.0);
            cr.stroke()?;
            let layout = self.canvas.create_pango_layout(Some(&user.nick));
            layout.set_font_description(Some(&pango::FontDescription::from_string("Sans Bold 8")));
            let (tw, th) = layout.pixel_size();
            let (lw, lh) = (tw as f64 + 6.0, th as f64 + 2.0);
            let ly = if y - lh >= 0.0 { y - lh } else { y + ch };
            cr.rectangle(x, ly, lw, lh);
            cr.fill()?;
            cr.set_source_rgb(0.0, 0.0, 0.0);
            cr.move_to(x + 3.0, ly + 1.0);
            pangocairo::functions::show_layout(cr, &layout);
        }
        Ok(())
    }

    fn swatch_rect(index: usize, height: f64) -> (f64, f64, f64, f64) {
        (PALETTE_PREVIEW + 10.0 + index as f64 * (PALETTE_SWATCH + PALETTE_GAP), (height - PALETTE_SWATCH) / 2.0, PALETTE_SWATCH, PALETTE_SWATCH)
    }

    fn draw_palette(&self, cr: &cairo::Context, height: f64) -> Result<(), cairo::Error> {
        let s = self.st.borrow();
        // The real colours, also in Amiga Mode.
        let palette = &s.doc.palette;
        let color = |i: u32| rgb(palette.get(i as usize).copied().unwrap_or(Rgb::BLACK));
        // Preview: background colour with the foreground colour inside.
        let py = (height - PALETTE_SWATCH) / 2.0;
        let (r, g, b) = color(s.bg);
        cr.set_source_rgb(r, g, b);
        cr.rectangle(0.0, py, PALETTE_PREVIEW, PALETTE_SWATCH);
        cr.fill()?;
        let (r, g, b) = color(s.fg);
        cr.set_source_rgb(r, g, b);
        cr.rectangle(10.0, py + 6.0, PALETTE_PREVIEW - 20.0, PALETTE_SWATCH - 12.0);
        cr.fill()?;
        cr.set_source_rgba(0.5, 0.5, 0.5, 0.6);
        cr.set_line_width(1.0);
        cr.rectangle(0.5, py + 0.5, PALETTE_PREVIEW - 1.0, PALETTE_SWATCH - 1.0);
        cr.stroke()?;
        for i in 0..16usize {
            let (x, y, w, h) = Self::swatch_rect(i, height);
            let (r, g, b) = color(i as u32);
            cr.set_source_rgb(r, g, b);
            cr.rectangle(x, y, w, h);
            cr.fill()?;
            cr.set_source_rgba(0.5, 0.5, 0.5, 0.6);
            cr.set_line_width(1.0);
            cr.rectangle(x + 0.5, y + 0.5, w - 1.0, h - 1.0);
            cr.stroke()?;
            if i as u32 == s.fg {
                cr.set_source_rgb(0.2, 0.5, 1.0);
                cr.set_line_width(3.0);
                cr.rectangle(x + 1.5, y + 1.5, w - 3.0, h - 3.0);
                cr.stroke()?;
            }
            if i as u32 == s.bg {
                cr.arc(x + w / 2.0, y + h - 6.0, 3.0, 0.0, std::f64::consts::TAU);
                cr.set_source_rgb(1.0, 1.0, 1.0);
                cr.fill_preserve()?;
                cr.set_source_rgb(0.0, 0.0, 0.0);
                cr.set_line_width(1.0);
                cr.stroke()?;
            }
        }
        Ok(())
    }

    fn palette_index_at(&self, x: f64, y: f64) -> Option<u32> {
        let height = self.palette.height() as f64;
        (0..16).find(|&i| {
            let (rx, ry, w, h) = Self::swatch_rect(i, height);
            x >= rx && x < rx + w && y >= ry && y < ry + h
        }).map(|i| i as u32)
    }

    // MARK: - Input

    fn setup_input(self: &Rc<Self>) {
        // Mouse: click moves the cursor, drag selects a block, Shift-click extends the selection.
        let drag = gtk::GestureDrag::new();
        let w = Rc::downgrade(self);
        drag.connect_drag_begin(move |g, x, y| {
            let Some(ed) = w.upgrade() else { return };
            ed.canvas.grab_focus();
            // Clicking cancels a waiting desktop dead key.
            let im = ed.st.borrow().im.clone();
            if let Some(im) = im {
                if !ed.st.borrow().preedit.is_empty() {
                    im.reset();
                }
            }
            let shift = g.current_event_state().contains(gdk::ModifierType::SHIFT_MASK);
            let (cx, cy) = ed.cell_at(x, y);
            ed.begin_selection(cx, cy, shift);
        });
        let w = Rc::downgrade(self);
        drag.connect_drag_update(move |g, dx, dy| {
            let Some(ed) = w.upgrade() else { return };
            let Some((sx, sy)) = g.start_point() else { return };
            if dx.abs() < 2.0 && dy.abs() < 2.0 {
                return;
            }
            let (cx, cy) = ed.cell_at(sx + dx, sy + dy);
            ed.drag_selection(cx, cy);
        });
        self.canvas.add_controller(drag);

        // Colour bar: click = foreground, right-click or Ctrl/Alt-click = background.
        let click = gtk::GestureClick::new();
        click.set_button(0);
        let w = Rc::downgrade(self);
        click.connect_pressed(move |g, _, x, y| {
            let Some(ed) = w.upgrade() else { return };
            let Some(i) = ed.palette_index_at(x, y) else { return };
            let state = g.current_event_state();
            let background = g.current_button() == 3
                || state.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK);
            {
                let mut s = ed.st.borrow_mut();
                if background {
                    s.bg = i;
                } else {
                    s.fg = i;
                }
            }
            ed.palette.queue_draw();
            ed.canvas.grab_focus();
        });
        self.palette.add_controller(click);

        // Typing goes through an input method, so the desktop's compose and dead keys work too.
        let im = gtk::IMMulticontext::new();
        im.set_client_widget(Some(&self.canvas));
        let w = Rc::downgrade(self);
        im.connect_commit(move |_, text| {
            if let Some(ed) = w.upgrade() {
                ed.type_text(text);
            }
        });
        let w = Rc::downgrade(self);
        im.connect_preedit_changed(move |im| {
            if let Some(ed) = w.upgrade() {
                ed.st.borrow_mut().preedit = im.preedit_string().0.to_string();
                ed.redraw();
            }
        });
        self.st.borrow_mut().im = Some(im.clone());
        let keys = gtk::EventControllerKey::new();
        keys.set_im_context(Some(&im));
        let w = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, keyval, _, state| match w.upgrade() {
            Some(ed) if ed.key_pressed(keyval, state) => glib::Propagation::Stop,
            _ => glib::Propagation::Proceed,
        });
        self.canvas.add_controller(keys);
        let focus = gtk::EventControllerFocus::new();
        let im2 = im.clone();
        focus.connect_enter(move |_| im2.focus_in());
        focus.connect_leave(move |_| im.focus_out());
        self.canvas.add_controller(focus);

        // Amiga keyboard, before the input method sees the key: right Alt = Amiga Alt.
        let amiga = gtk::EventControllerKey::new();
        amiga.set_propagation_phase(gtk::PropagationPhase::Capture);
        let w = Rc::downgrade(self);
        amiga.connect_key_pressed(move |_, keyval, keycode, state| match w.upgrade() {
            Some(ed) if ed.amiga_key(keyval, keycode, state) => glib::Propagation::Stop,
            _ => glib::Propagation::Proceed,
        });
        let w = Rc::downgrade(self);
        amiga.connect_key_released(move |_, _, keycode, _| {
            if keycode == amiga_keys::RIGHT_ALT_KEYCODE {
                if let Some(ed) = w.upgrade() {
                    ed.st.borrow_mut().right_alt_down = false;
                }
            }
        });
        self.window.add_controller(amiga);
    }

    /// The cell under a point on the canvas.
    fn cell_at(&self, x: f64, y: f64) -> (i64, i64) {
        let (cw, ch) = self.cell_size();
        let (ox, oy) = self.origin();
        (((x - ox) / cw).floor() as i64, ((y - oy) / ch).floor() as i64)
    }

    /// Right Alt + key: the Amiga Alt layer and dead keys. Also finishes a pending dead key.
    fn amiga_key(&self, keyval: gdk::Key, keycode: u32, state: gdk::ModifierType) -> bool {
        if keycode == amiga_keys::RIGHT_ALT_KEYCODE {
            self.st.borrow_mut().right_alt_down = true;
            return false;
        }
        if !app().amiga_keyboard() || !self.canvas.has_focus() {
            self.set_pending_accent(None);
            return false;
        }
        let right_alt = self.st.borrow().right_alt_down;
        let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
        if right_alt && !state.contains(gdk::ModifierType::CONTROL_MASK) {
            let Some(key) = amiga_keys::entry(keycode) else { return false };
            match if shift { key.shift_alt } else { key.alt } {
                Some(AltOutput::Dead(accent)) => self.set_pending_accent(Some(accent)),
                Some(AltOutput::Char(c)) => self.type_after_accent(c),
                // No Alt character on this key: the Amiga types the plain character.
                None => self.type_after_accent(if shift { key.shifted } else { key.normal }),
            }
            return true;
        }
        // A plain key after an Alt dead key: combine them.
        let pending = self.st.borrow().pending_accent;
        self.set_pending_accent(None);
        if let Some(accent) = pending {
            if !state.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK) {
                if let Some(base) = keyval.to_unicode().filter(|c| *c >= ' ') {
                    let c = amiga_keys::compose(accent, base).unwrap_or(base);
                    self.type_text(&c.to_string());
                    return true;
                }
            }
        }
        false
    }

    /// The waiting Amiga dead key; it's shown in the cursor cell.
    fn set_pending_accent(&self, accent: Option<DeadKey>) {
        let changed = self.st.borrow().pending_accent != accent;
        self.st.borrow_mut().pending_accent = accent;
        if changed {
            self.redraw();
        }
    }

    fn type_after_accent(&self, c: char) {
        let pending = self.st.borrow().pending_accent;
        self.set_pending_accent(None);
        let out = pending.and_then(|accent| amiga_keys::compose(accent, c)).unwrap_or(c);
        self.type_text(&out.to_string());
    }

    /// Keys that aren't characters: arrows, Return, Delete, F-keys...
    fn key_pressed(&self, keyval: gdk::Key, state: gdk::ModifierType) -> bool {
        use gdk::Key;
        let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
        let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
        let (x, y) = {
            let s = self.st.borrow();
            (s.cursor.0 as i64, s.cursor.1 as i64)
        };
        let (columns, rows) = {
            let d = self.doc();
            (d.columns as i64, d.rows as i64)
        };
        if let Some(n) = [Key::F1, Key::F2, Key::F3, Key::F4, Key::F5, Key::F6, Key::F7, Key::F8, Key::F9, Key::F10, Key::F11, Key::F12]
            .iter()
            .position(|k| *k == keyval)
        {
            if !ctrl {
                self.put(FUNCTION_KEY_CODES[n]);
                return true;
            }
            return false;
        }
        if shift && !ctrl {
            let extend = match keyval {
                Key::Up | Key::KP_Up => Some((0, -1)),
                Key::Down | Key::KP_Down => Some((0, 1)),
                Key::Left | Key::KP_Left => Some((-1, 0)),
                Key::Right | Key::KP_Right => Some((1, 0)),
                _ => None,
            };
            if let Some((dx, dy)) = extend {
                self.extend_selection(dx, dy);
                return true;
            }
        }
        if ctrl {
            return match keyval {
                Key::Home | Key::KP_Home => {
                    self.clear_selection();
                    self.move_cursor(0, 0);
                    true
                }
                Key::End | Key::KP_End => {
                    self.clear_selection();
                    self.move_cursor(x, rows - 1);
                    true
                }
                _ => false,
            };
        }
        let page = self.visible_rows().saturating_sub(1).max(1) as i64;
        match keyval {
            Key::Escape => self.clear_selection(),
            Key::BackSpace => self.backspace(),
            Key::Delete | Key::KP_Delete => self.delete_forward(),
            Key::Insert | Key::KP_Insert => app().set_insert_mode(!app().insert_mode()),
            _ => {
                let target = match keyval {
                    Key::Up | Key::KP_Up => Some((x, y - 1)),
                    Key::Down | Key::KP_Down => Some((x, y + 1)),
                    Key::Left | Key::KP_Left => Some((x - 1, y)),
                    Key::Right | Key::KP_Right => Some((x + 1, y)),
                    Key::Home | Key::KP_Home => Some((0, y)),
                    Key::End | Key::KP_End => Some((columns - 1, y)),
                    Key::Page_Up | Key::KP_Page_Up => Some((x, y - page)),
                    Key::Page_Down | Key::KP_Page_Down => Some((x, y + page)),
                    _ => None,
                };
                if let Some((tx, ty)) = target {
                    self.clear_selection();
                    self.move_cursor(tx, ty);
                } else if matches!(keyval, Key::Return | Key::KP_Enter | Key::ISO_Enter) {
                    self.clear_selection();
                    self.new_line();
                } else {
                    return false;
                }
            }
        }
        true
    }

    // MARK: - Changing the drawing

    /// Cell changes as one undo step. On a server they're sent as they happen.
    fn apply(&self, changes: Vec<Change>, cursor: Option<(i64, i64)>) {
        if changes.is_empty() && cursor.is_none() {
            return;
        }
        let before = self.st.borrow().cursor;
        let recorded: Vec<(usize, Cell, Cell)> = {
            let mut s = self.st.borrow_mut();
            changes
                .iter()
                .map(|&(i, new)| {
                    let old = s.doc.cells[i];
                    s.doc.cells[i] = new;
                    (i, old, new)
                })
                .collect()
        };
        if let Some((cx, cy)) = cursor {
            self.move_cursor(cx, cy);
        }
        let after = self.st.borrow().cursor;
        {
            let mut s = self.st.borrow_mut();
            s.undo.push(UndoStep::Cells { changes: recorded, before, after });
            s.redo.clear();
        }
        self.send_cells(&changes);
        if !self.is_connected() {
            self.set_dirty(true);
        }
        self.redraw();
        self.sync_actions();
    }

    fn send_cells(&self, changes: &[Change]) {
        let connection = self.connection.borrow().clone();
        if let Some(c) = connection {
            let columns = self.doc().columns;
            for &(i, cell) in changes {
                c.send(Action::Draw, json!({"x": i % columns, "y": i / columns, "block": protocol::cell_json(cell)}));
            }
        }
    }

    /// Replace the whole document (resize, import, font change...) as one undoable step.
    /// On a server the changes are sent instead, and they can't be undone (like Moebius): undoing would
    /// bring back an old copy of the whole drawing over other people's work.
    fn replace_document(&self, new_doc: TextDocument, cursor: Option<(usize, usize)>) {
        let old = self.doc().clone();
        let cursor_before = self.st.borrow().cursor;
        self.show_document(new_doc.clone(), cursor);
        let connection = self.connection.borrow().clone();
        if let Some(c) = connection {
            {
                let mut s = self.st.borrow_mut();
                s.undo.clear();
                s.redo.clear();
            }
            send_changes(&c, &old, &new_doc);
        } else {
            let cursor_after = self.st.borrow().cursor;
            let mut s = self.st.borrow_mut();
            s.undo.push(UndoStep::Document { before: Box::new(old), after: Box::new(new_doc), cursor_before, cursor_after });
            s.redo.clear();
            drop(s);
            self.set_dirty(true);
        }
        self.sync_actions();
    }

    fn show_document(&self, new_doc: TextDocument, cursor: Option<(usize, usize)>) {
        {
            let mut s = self.st.borrow_mut();
            let (cx, cy) = cursor.unwrap_or(s.cursor);
            s.cursor = (cx.min(new_doc.columns - 1), cy.min(new_doc.rows - 1));
            if let Some(sel) = s.selection {
                if sel.clipped(new_doc.columns, new_doc.rows) != Some(sel) {
                    s.selection = None;
                    s.anchor = None;
                }
            }
            s.doc = new_doc;
        }
        self.update_canvas_size();
        self.palette.queue_draw();
        self.scroll_to_cursor();
        self.update_status();
        self.sync_actions();
    }

    pub fn undo(&self) {
        let Some(step) = self.st.borrow_mut().undo.pop() else { return };
        let redo = self.revert(step, true);
        self.st.borrow_mut().redo.push(redo);
        self.sync_actions();
    }

    pub fn redo(&self) {
        let Some(step) = self.st.borrow_mut().redo.pop() else { return };
        let undo = self.revert(step, false);
        self.st.borrow_mut().undo.push(undo);
        self.sync_actions();
    }

    /// Applies an undo step backwards (or forwards for redo) and returns the step to go the other way.
    fn revert(&self, step: UndoStep, backwards: bool) -> UndoStep {
        match step {
            UndoStep::Cells { changes, before, after } => {
                let sent: Vec<Change> = {
                    let mut s = self.st.borrow_mut();
                    changes
                        .iter()
                        .map(|&(i, old, new)| {
                            let value = if backwards { old } else { new };
                            s.doc.cells[i] = value;
                            (i, value)
                        })
                        .collect()
                };
                let target = if backwards { before } else { after };
                self.move_cursor(target.0 as i64, target.1 as i64);
                self.send_cells(&sent);
                if !self.is_connected() {
                    self.set_dirty(true);
                }
                self.redraw();
                UndoStep::Cells { changes, before, after }
            }
            UndoStep::Document { before, after, cursor_before, cursor_after } => {
                let (doc, cursor) = if backwards { ((*before).clone(), cursor_before) } else { ((*after).clone(), cursor_after) };
                self.show_document(doc, Some(cursor));
                self.set_dirty(true);
                UndoStep::Document { before, after, cursor_before, cursor_after }
            }
        }
    }

    pub fn move_cursor(&self, x: i64, y: i64) {
        let (columns, rows) = {
            let d = self.doc();
            (d.columns as i64, d.rows as i64)
        };
        let n = (x.clamp(0, columns - 1) as usize, y.clamp(0, rows - 1) as usize);
        let changed = self.st.borrow().cursor != n;
        self.st.borrow_mut().cursor = n;
        if changed {
            let connection = self.connection.borrow().clone();
            if let Some(c) = connection {
                c.send(Action::Cursor, json!({"x": n.0, "y": n.1}));
            }
        }
        self.redraw();
        self.scroll_to_cursor();
        self.update_status();
    }

    // MARK: - Typing

    pub fn type_text(&self, text: &str) {
        for ch in text.chars() {
            let code = self.doc().font.layout.encode(ch);
            if let Some(code) = code {
                self.put(code);
            }
        }
    }

    fn put(&self, code: u8) {
        self.clear_selection();
        let (x, y, fg, bg) = {
            let s = self.st.borrow();
            (s.cursor.0, s.cursor.1, s.fg, s.bg)
        };
        let mut changes = Vec::new();
        {
            let d = self.doc();
            if app().insert_mode() {
                // Push the rest of the line one to the right; the last character falls off the edge.
                for column in (x + 1..d.columns).rev() {
                    let moved = d.get(column - 1, y);
                    if d.get(column, y) != moved {
                        changes.push((d.index(column, y), moved));
                    }
                }
            }
            // Styles only exist in local files: the Moebius protocol can't carry them.
            let style = if self.is_connected() { 0 } else { app().typing_style() };
            changes.push((d.index(x, y), Cell::styled(code, fg, bg, style)));
        }
        let columns = self.doc().columns;
        self.apply(changes, Some(((x + 1).min(columns - 1) as i64, y as i64)));
    }

    fn new_line(&self) {
        let (y, rows, columns) = {
            let s = self.st.borrow();
            (s.cursor.1, s.doc.rows, s.doc.columns)
        };
        if y == rows - 1 {
            let mut grown = self.doc().clone();
            grown.resize(columns, rows + 1);
            self.replace_document(grown, Some((0, y + 1)));
        } else {
            self.move_cursor(0, y as i64 + 1);
        }
    }

    fn backspace(&self) {
        if self.st.borrow().selection.is_some() {
            return self.delete_selection();
        }
        let (x, y) = self.st.borrow().cursor;
        if x == 0 {
            return;
        }
        let changes = if app().insert_mode() { self.pull_line_left(x - 1) } else { vec![(self.doc().index(x - 1, y), Cell::BLANK)] };
        self.apply(changes, Some((x as i64 - 1, y as i64)));
    }

    fn delete_forward(&self) {
        if self.st.borrow().selection.is_some() {
            return self.delete_selection();
        }
        let (x, y) = self.st.borrow().cursor;
        let changes = if app().insert_mode() { self.pull_line_left(x) } else { vec![(self.doc().index(x, y), Cell::BLANK)] };
        self.apply(changes, None);
    }

    /// Removes the character at column `x` of the cursor's line and moves the rest of the line one to the left,
    /// with a blank at the end (insert mode's Delete and Backspace).
    fn pull_line_left(&self, x: usize) -> Vec<Change> {
        let y = self.st.borrow().cursor.1;
        let d = self.doc();
        (x..d.columns)
            .filter_map(|column| {
                let moved = if column + 1 < d.columns { d.get(column + 1, y) } else { Cell::BLANK };
                (d.get(column, y) != moved).then(|| (d.index(column, y), moved))
            })
            .collect()
    }

    // MARK: - Selection and clipboard

    fn set_selection(&self, rect: Option<CellRect>) {
        if self.st.borrow().selection == rect {
            return;
        }
        self.st.borrow_mut().selection = rect;
        self.redraw();
        self.sync_actions();
    }

    fn clear_selection(&self) {
        self.st.borrow_mut().anchor = None;
        self.set_selection(None);
    }

    fn cursor_i64(&self) -> (i64, i64) {
        let (x, y) = self.st.borrow().cursor;
        (x as i64, y as i64)
    }

    fn begin_selection(&self, x: i64, y: i64, extending: bool) {
        if extending {
            if self.st.borrow().anchor.is_none() {
                let c = self.cursor_i64();
                self.st.borrow_mut().anchor = Some(c);
            }
            self.move_cursor(x, y);
            let anchor = self.st.borrow().anchor.unwrap();
            self.set_selection(Some(CellRect::from_corners(anchor, self.cursor_i64())));
        } else {
            self.clear_selection();
            self.move_cursor(x, y);
            let c = self.cursor_i64();
            self.st.borrow_mut().anchor = Some(c);
        }
    }

    fn drag_selection(&self, x: i64, y: i64) {
        if self.st.borrow().anchor.is_none() {
            let c = self.cursor_i64();
            self.st.borrow_mut().anchor = Some(c);
        }
        self.move_cursor(x, y);
        // A drag that stays inside the cell it started in is just a click: it selects nothing.
        let anchor = self.st.borrow().anchor.unwrap();
        if anchor == self.cursor_i64() {
            self.set_selection(None);
        } else {
            self.set_selection(Some(CellRect::from_corners(anchor, self.cursor_i64())));
        }
    }

    fn extend_selection(&self, dx: i64, dy: i64) {
        let needs_anchor = {
            let s = self.st.borrow();
            s.selection.is_none() || s.anchor.is_none()
        };
        if needs_anchor {
            let c = self.cursor_i64();
            self.st.borrow_mut().anchor = Some(c);
        }
        let (x, y) = self.cursor_i64();
        self.move_cursor(x + dx, y + dy);
        let anchor = self.st.borrow().anchor.unwrap();
        self.set_selection(Some(CellRect::from_corners(anchor, self.cursor_i64())));
    }

    /// Backspace / Delete with a selection: clears it, and the selection goes away, so the next
    /// Backspace works on the cursor again.
    fn delete_selection(&self) {
        let Some(sel) = self.st.borrow().selection else { return };
        let changes = self.doc().clear_changes(sel);
        self.clear_selection();
        self.apply(changes, None);
    }

    /// Bold / italic / underline on or off for every cell in the selection (Tools window buttons).
    /// Does nothing without a selection, or on a server.
    pub fn set_style_on_selection(&self, bit: u8, on: bool) {
        if self.is_connected() {
            return;
        }
        let Some(sel) = self.st.borrow().selection else { return };
        let changes: Vec<Change> = {
            let d = self.doc();
            let Some(r) = sel.clipped(d.columns, d.rows) else { return };
            let mut changes = Vec::new();
            for y in r.y..=r.max_y() {
                for x in r.x..=r.max_x() {
                    let (x, y) = (x as usize, y as usize);
                    let mut cell = d.get(x, y);
                    cell.style = if on { cell.style | bit } else { cell.style & !bit };
                    if cell != d.get(x, y) {
                        changes.push((d.index(x, y), cell));
                    }
                }
            }
            changes
        };
        self.apply(changes, None);
    }

    pub fn select_all(&self) {
        let (columns, rows) = {
            let d = self.doc();
            (d.columns as i64, d.rows as i64)
        };
        self.st.borrow_mut().anchor = Some((0, 0));
        self.move_cursor(columns - 1, rows - 1);
        self.set_selection(Some(CellRect::new(0, 0, columns, rows)));
    }

    pub fn copy(&self) {
        let Some(sel) = self.st.borrow().selection else { return };
        let (block, layout) = {
            let d = self.doc();
            (d.block(sel), d.font.layout)
        };
        let text = block.text(layout);
        let provider = gdk::ContentProvider::new_union(&[
            gdk::ContentProvider::for_bytes(CELLBLOCK_MIME, &glib::Bytes::from_owned(block.encoded())),
            gdk::ContentProvider::for_value(&text.to_value()),
        ]);
        let _ = self.window.clipboard().set_content(Some(&provider));
    }

    pub fn cut(&self) {
        let Some(sel) = self.st.borrow().selection else { return };
        self.copy();
        let changes = self.doc().clear_changes(sel);
        self.apply(changes, None);
    }

    /// Pastes at the cursor: a block copied in AmMoebius with its colours, or plain text in the current colours.
    pub fn paste(self: &Rc<Self>) {
        let clipboard = self.window.clipboard();
        let w = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            if clipboard.formats().contain_mime_type(CELLBLOCK_MIME) {
                if let Ok((stream, _)) = clipboard.read_future(&[CELLBLOCK_MIME], glib::Priority::DEFAULT).await {
                    let mut data = Vec::new();
                    while let Ok(bytes) = stream.read_bytes_future(65536, glib::Priority::DEFAULT).await {
                        if bytes.is_empty() {
                            break;
                        }
                        data.extend_from_slice(&bytes);
                    }
                    if let (Some(ed), Some(block)) = (w.upgrade(), CellBlock::decode(&data)) {
                        ed.paste_block(&block);
                        return;
                    }
                }
            }
            if let Ok(Some(text)) = clipboard.read_text_future().await {
                if let Some(ed) = w.upgrade() {
                    ed.paste_text(&text);
                }
            }
        });
    }

    fn paste_block(&self, block: &CellBlock) {
        let (x, y) = self.cursor_i64();
        let changes = self.doc().paste_changes(block, x, y);
        self.apply(changes, None);
        self.select_pasted(CellRect::new(x, y, block.columns as i64, block.rows as i64));
    }

    fn paste_text(&self, text: &str) {
        if text.is_empty() {
            return;
        }
        let (x, y, fg, bg) = {
            let s = self.st.borrow();
            (s.cursor.0 as i64, s.cursor.1 as i64, s.fg, s.bg)
        };
        let (changes, rect) = self.doc().text_changes(text, x, y, fg, bg);
        self.apply(changes, None);
        self.select_pasted(rect);
    }

    /// Show what was pasted as the selection, so it can be copied or deleted again straight away.
    fn select_pasted(&self, rect: CellRect) {
        let (columns, rows) = {
            let d = self.doc();
            (d.columns, d.rows)
        };
        let Some(clipped) = rect.clipped(columns, rows) else { return };
        self.st.borrow_mut().anchor = Some((clipped.max_x(), clipped.max_y()));
        self.set_selection(Some(clipped));
    }

    pub fn delete(&self) {
        self.delete_selection();
    }

    // MARK: - Rows, lines, canvas

    pub fn insert_row(&self) {
        let y = self.st.borrow().cursor.1;
        let mut doc = self.doc().clone();
        doc.insert_row(y);
        self.replace_document(doc, None);
    }

    pub fn delete_row(&self) {
        let y = self.st.borrow().cursor.1;
        let mut doc = self.doc().clone();
        doc.delete_row(y);
        self.replace_document(doc, None);
    }

    /// Center (Ctrl+E): centres the selected block as a whole, or the cursor's line when nothing is selected.
    pub fn center(&self) {
        let selection = self.st.borrow().selection;
        let Some(sel) = selection else {
            return self.center_line();
        };
        let Some((changes, offset)) = self.doc().centered_block(sel) else { return };
        // The selection moves along with the block.
        let columns = self.doc().columns as i64;
        let shift = |x: i64| (x + offset).clamp(0, columns - 1);
        let (cx, cy) = self.cursor_i64();
        let anchor = self.st.borrow().anchor;
        let new_anchor = anchor.map(|(ax, ay)| (shift(ax), ay));
        self.apply(changes, Some((shift(cx), cy)));
        if let Some(a) = new_anchor {
            self.st.borrow_mut().anchor = Some(a);
            self.set_selection(Some(CellRect::from_corners(a, self.cursor_i64())));
        }
    }

    fn center_line(&self) {
        let y = self.st.borrow().cursor.1;
        let changes: Vec<Change> = {
            let d = self.doc();
            let Some(row) = d.centered_row(y) else { return };
            let base = y * d.columns;
            row.iter().enumerate().filter(|(x, c)| d.cells[base + x] != **c).map(|(x, c)| (base + x, *c)).collect()
        };
        self.apply(changes, None);
    }

    pub fn set_font(&self, name: &str) {
        let Some(font) = FontLibrary::font(name) else { return };
        if self.doc().font == font {
            return;
        }
        let mut doc = self.doc().clone();
        doc.font = font;
        self.replace_document(doc, None);
    }

    pub fn toggle_ice_colors(&self) {
        let mut doc = self.doc().clone();
        doc.ice_colors = !doc.ice_colors;
        self.replace_document(doc, None);
    }

    pub fn resize_canvas(&self, columns: usize, rows: usize) {
        let mut doc = self.doc().clone();
        if doc.columns == columns && doc.rows == rows {
            return;
        }
        doc.resize(columns, rows);
        self.replace_document(doc, None);
    }

    pub fn set_sauce(&self, sauce: textmode::SauceInfo) {
        if self.doc().sauce == sauce {
            return;
        }
        let mut doc = self.doc().clone();
        doc.sauce = sauce;
        self.replace_document(doc, None);
    }

    /// Put your author and group (Settings) into a blank new drawing, without making it unsaved.
    pub fn adopt_identity(&self, author: &str, group: &str) {
        let mut s = self.st.borrow_mut();
        s.doc.sauce.author = author.to_string();
        s.doc.sauce.group = group.to_string();
    }

    pub fn import_block(&self, block: CellBlock) {
        self.insert_block(block, "file");
    }

    /// Inserts a whole drawing below the cursor's line (Import File Below Cursor, and logos from aSCIIaRENA).
    pub fn insert_block(&self, block: CellBlock, what: &str) {
        if block.rows == 0 {
            return;
        }
        let y = self.st.borrow().cursor.1;
        let mut doc = self.doc().clone();
        let start = doc.insert_rows(&block, y as i64);
        let columns = doc.columns;
        self.replace_document(doc, Some((0, start)));
        if block.columns > columns {
            self.show_warning(
                if what == "file" { "Imported, with a warning" } else { "Inserted, with a warning" },
                &format!("The {what} is {} columns wide; everything past column {columns} was cut off.", block.columns),
            );
        }
    }

    pub fn zoom_by(&self, step: i64) {
        let zoom = self.st.borrow().zoom;
        let new = if step > 0 {
            ZOOM_LEVELS.iter().copied().find(|&z| z > zoom)
        } else if step < 0 {
            ZOOM_LEVELS.iter().rev().copied().find(|&z| z < zoom)
        } else {
            Some(1)
        };
        if let Some(z) = new.filter(|&z| z != zoom) {
            self.st.borrow_mut().zoom = z;
            self.update_canvas_size();
            let w = self.window.clone();
            let canvas = self.canvas.clone();
            glib::idle_add_local_once(move || {
                canvas.queue_resize();
                w.queue_draw();
            });
            self.scroll_to_cursor();
        }
    }

    // MARK: - Files

    /// Save to the current file; a new drawing, a .txt or a server drawing goes through Save As.
    pub fn save(self: &Rc<Self>, then: Option<Box<dyn Fn(bool)>>) {
        let path = self.path();
        let savable = path.as_deref().filter(|p| {
            matches!(p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref(), Some("ans" | "xb" | "bin"))
        });
        match (self.is_connected(), savable) {
            (false, Some(p)) => {
                let ok = self.write(p, None, true);
                if let Some(f) = then {
                    f(ok);
                }
            }
            _ => self.save_as(true, then),
        }
    }

    pub fn save_as(self: &Rc<Self>, include_sauce: bool, then: Option<Box<dyn Fn(bool)>>) {
        let current = {
            let s = self.st.borrow();
            s.path
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .or_else(|| s.server_address.as_ref().map(|a| if a.path.is_empty() { a.host.clone() } else { a.path.clone() }))
                .or_else(|| s.suggested_name.clone())
                .unwrap_or_else(|| "untitled".into())
        };
        let folder = self.path().and_then(|p| p.parent().map(Path::to_path_buf));
        let amiga_ansi = self.doc().amiga_ansi;
        let w = Rc::downgrade(self);
        dialogs::save_as(&self.window, &current, folder, include_sauce, amiga_ansi, move |path, choice| {
            let Some(ed) = w.upgrade() else { return };
            let format = match choice {
                SaveChoice::Drawing(format) => {
                    if format == FileFormat::Ansi {
                        ed.st.borrow_mut().doc.amiga_ansi = false;
                    }
                    Some(format)
                }
                SaveChoice::AmigaAnsi => {
                    ed.st.borrow_mut().doc.amiga_ansi = true;
                    Some(FileFormat::Ansi)
                }
                SaveChoice::AmigaAscii | SaveChoice::Png => None,
            };
            let ok = match format {
                // Amiga ASCII and PNG are exports: the window keeps its own file and stays unsaved.
                None if choice == SaveChoice::Png => ed.write_png(&path),
                None => ed.write_amiga(&path),
                Some(format) => {
                    let ok = ed.write(&path, Some(format), include_sauce);
                    // A copy of a server drawing stays connected to the server; it doesn't become this file.
                    if ok && include_sauce && !ed.is_connected() {
                        ed.st.borrow_mut().path = Some(path);
                        ed.set_dirty(false);
                        ed.update_title();
                        ed.update_status();
                    }
                    ok
                }
            };
            if let Some(f) = &then {
                f(ok);
            }
        });
    }

    fn write(&self, path: &Path, format: Option<FileFormat>, include_sauce: bool) -> bool {
        let result = self.doc().write_file(path, format, include_sauce);
        match result {
            Ok(()) => {
                if include_sauce && !self.is_connected() {
                    self.set_dirty(false);
                }
                true
            }
            Err(e) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.show_error(&format!("Couldn't save {name}"), &e.to_string());
                false
            }
        }
    }

    /// The whole drawing as a PNG, one image pixel per font pixel, in the colours shown on screen
    /// (so Amiga Mode's blue too). No cursor or selection.
    fn write_png(&self, path: &Path) -> bool {
        let image = {
            let d = self.doc();
            Self::render_shown(&d, 0, 0, d.columns, d.rows)
        };
        let bytes = glib::Bytes::from_owned(image.pixels);
        let texture = gdk::MemoryTexture::new(image.width as i32, image.height as i32, gdk::MemoryFormat::R8g8b8, &bytes, image.width * 3);
        match texture.save_to_png(path) {
            Ok(()) => true,
            Err(e) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.show_error(&format!("Couldn't save {name}"), &e.to_string());
                false
            }
        }
    }

    fn write_amiga(&self, path: &Path) -> bool {
        match self.doc().write_amiga_text(path) {
            Ok(odd) => {
                if !odd.is_empty() {
                    let codes: Vec<String> = odd.iter().map(|c| c.to_string()).collect();
                    self.show_warning(
                        "Saved, with a warning",
                        &format!(
                            "This drawing contains characters that don't print on the Amiga (codes {}). Did you draw with an Amiga font?",
                            codes.join(", ")
                        ),
                    );
                }
                true
            }
            Err(e) => {
                self.show_error("Couldn't save", &e.to_string());
                false
            }
        }
    }

    // MARK: - Server

    fn server_event(self: &Rc<Self>, event: Event) {
        match event {
            Event::Message(m) => self.server_message(m),
            Event::Disconnected | Event::Failed(_) | Event::Refused => self.connection_lost(),
            Event::Connected(..) => {}
        }
    }

    fn sender_name(&self, m: &Message) -> String {
        m.int("id").and_then(|id| self.st.borrow().remote_users.get(&id).map(|u| u.nick.clone())).unwrap_or_else(|| "Someone".into())
    }

    fn chat_notice(&self, text: &str) {
        if let Some(chat) = self.chat.borrow().as_ref() {
            chat.notice(text);
        }
    }

    /// Changes made by other people. They go straight into the drawing, without undo.
    fn server_message(self: &Rc<Self>, m: Message) {
        let own_id = self.connection.borrow().as_ref().and_then(|c| c.id());
        match m.action() {
            Some(Action::Draw) => {
                let (Some(x), Some(y), Some(cell)) = (m.int("x"), m.int("y"), protocol::cell_from(m.data.get("block"))) else { return };
                let mut s = self.st.borrow_mut();
                if !s.doc.contains(x, y) {
                    return;
                }
                s.doc.set(x as usize, y as usize, cell);
                drop(s);
                self.redraw();
            }
            Some(Action::SetCanvasSize) => {
                let (Some(columns), Some(rows)) = (m.int("columns"), m.int("rows")) else { return };
                if !(1..=10_000).contains(&columns) || !(1..=100_000).contains(&rows) {
                    return;
                }
                let mut doc = self.doc().clone();
                doc.resize(columns as usize, rows as usize);
                // Undo steps point at cells by position, which no longer match (Moebius clears them too).
                {
                    let mut s = self.st.borrow_mut();
                    s.undo.clear();
                    s.redo.clear();
                }
                self.show_document(doc, None);
                self.chat_notice(&format!("{} changed the canvas size to {columns}\u{00D7}{rows}.", self.sender_name(&m)));
            }
            Some(Action::ChangeFont) => {
                let name = m.str("font_name").map(str::to_string);
                let font = protocol::font_named(name.as_deref());
                let mut doc = self.doc().clone();
                doc.font = font.clone();
                self.show_document(doc, None);
                let who = self.sender_name(&m);
                match name.filter(|n| !n.is_empty() && n != "Default" && FontLibrary::font(n).is_none()) {
                    Some(n) => self.chat_notice(&format!("{who} changed the font to {n}, which AmMoebius doesn't have; showing {}.", font.name)),
                    None => self.chat_notice(&format!("{who} changed the font to {}.", font.name)),
                }
            }
            Some(Action::IceColors) => {
                let Some(value) = m.bool("value") else { return };
                let mut doc = self.doc().clone();
                doc.ice_colors = value;
                self.show_document(doc, None);
                self.chat_notice(&format!("{} turned ice colours {}.", self.sender_name(&m), if value { "on" } else { "off" }));
            }
            Some(Action::Sauce) => {
                let text = |k: &str| m.str(k).unwrap_or("").to_string();
                self.st.borrow_mut().doc.sauce =
                    textmode::SauceInfo { title: text("title"), author: text("author"), group: text("group"), comments: text("comments") };
                self.chat_notice(&format!("{} changed the SAUCE info.", self.sender_name(&m)));
            }
            Some(Action::Join) => {
                let Some(id) = m.int("id") else { return };
                if Some(id) == own_id {
                    return;
                }
                let Some(user) = remote_user(&m.data) else { return }; // web viewers have no nick
                self.chat_notice(&format!("{} has joined.", user.nick));
                self.st.borrow_mut().remote_users.insert(id, user);
                self.update_user_list();
            }
            Some(Action::Leave) => {
                let Some(id) = m.int("id") else { return };
                let removed = self.st.borrow_mut().remote_users.remove(&id);
                if let Some(user) = removed {
                    self.redraw();
                    self.chat_notice(&format!("{} has left.", user.nick));
                    self.update_user_list();
                }
            }
            Some(Action::Status) => {
                let (Some(id), Some(status)) = (m.int("id"), m.int("status")) else { return };
                if let Some(u) = self.st.borrow_mut().remote_users.get_mut(&id) {
                    u.status = status;
                } else {
                    return;
                }
                self.update_user_list();
            }
            Some(Action::Cursor | Action::Selection | Action::Operation) => {
                let (Some(id), Some(x), Some(y)) = (m.int("id"), m.int("x"), m.int("y")) else { return };
                let mut s = self.st.borrow_mut();
                let (columns, rows) = (s.doc.columns as i64, s.doc.rows as i64);
                if let Some(u) = s.remote_users.get_mut(&id) {
                    u.cursor = Some((x.clamp(0, columns - 1) as usize, y.clamp(0, rows - 1) as usize));
                    drop(s);
                    self.redraw();
                }
            }
            Some(Action::HideCursor) => {
                let Some(id) = m.int("id") else { return };
                if let Some(u) = self.st.borrow_mut().remote_users.get_mut(&id) {
                    u.cursor = None;
                }
                self.redraw();
            }
            Some(Action::Chat) => {
                let Some(text) = m.str("text") else { return };
                let id = m.int("id").unwrap_or(-1);
                let nick = m
                    .str("nick")
                    .map(str::to_string)
                    .or_else(|| self.st.borrow().remote_users.get(&id).map(|u| u.nick.clone()))
                    .unwrap_or_else(|| "?".into());
                if let Some(chat) = self.chat.borrow().as_ref() {
                    chat.message(&nick, text, user_color(id), None);
                }
            }
            _ => {}
        }
    }

    fn load_users(&self, connection: &Connection, welcome: &Map<String, Value>) {
        let mut s = self.st.borrow_mut();
        s.remote_users.clear();
        for item in welcome.get("users").and_then(Value::as_array).into_iter().flatten() {
            let Some(data) = item.as_object() else { continue };
            let Some(id) = protocol::int(data.get("id")) else { continue };
            if Some(id) == connection.id() {
                continue;
            }
            if let Some(user) = remote_user(data) {
                s.remote_users.insert(id, user);
            }
        }
    }

    fn start_chat(self: &Rc<Self>, connection: &Rc<Connection>, welcome: &Map<String, Value>) {
        self.load_users(connection, welcome);
        let chat = Chat::new(&self.window, &connection.display_name());
        for item in welcome.get("chat_history").and_then(Value::as_array).into_iter().flatten() {
            let Some(data) = item.as_object() else { continue };
            let Some(text) = data.get("text").and_then(Value::as_str) else { continue };
            let time = protocol::int(data.get("time"));
            chat.message(
                data.get("nick").and_then(Value::as_str).unwrap_or("?"),
                text,
                user_color(protocol::int(data.get("id")).unwrap_or(-1)),
                time,
            );
        }
        let a = connection.address.borrow().clone();
        chat.notice(&format!("Connected to {} as {}.", a.host, a.nick));
        let w = Rc::downgrade(self);
        chat.set_on_send(move |text| {
            if let Some(ed) = w.upgrade() {
                ed.send_chat(text);
            }
        });
        *self.chat.borrow_mut() = Some(chat);
        self.update_user_list();
        self.sync_actions();
    }

    fn send_chat(&self, text: &str) {
        let connection = self.connection.borrow().clone();
        let Some(c) = connection.filter(|c| c.is_ready()) else { return };
        // Moebius sends the nick and group with every message, so a changed Settings author shows up here.
        let settings = app().settings();
        let (nick, group) = (settings.nick(), settings.group.clone());
        {
            let mut a = c.address.borrow_mut();
            a.nick = nick.clone();
            a.group = group.clone();
        }
        c.send(Action::Chat, json!({"nick": nick, "group": group, "text": text}));
        if let Some(chat) = self.chat.borrow().as_ref() {
            chat.message(&nick, text, user_color(c.id().unwrap_or(-1)), None);
        }
        self.update_user_list();
    }

    fn update_user_list(&self) {
        let mut list: Vec<(String, i64, (f64, f64, f64))> = Vec::new();
        if let Some(c) = self.connection.borrow().as_ref() {
            list.push((format!("{} (you)", c.address.borrow().nick), 0, user_color(c.id().unwrap_or(-1))));
        }
        for (&id, user) in &self.st.borrow().remote_users {
            list.push((user.nick.clone(), user.status, user_color(id)));
        }
        if let Some(chat) = self.chat.borrow().as_ref() {
            chat.set_users(&list);
        }
    }

    pub fn show_chat(&self) {
        if let Some(chat) = self.chat.borrow().as_ref() {
            chat.show();
        }
    }

    fn connection_lost(self: &Rc<Self>) {
        if self.connection.borrow_mut().take().is_none() {
            return;
        }
        {
            let mut s = self.st.borrow_mut();
            s.remote_users.clear();
            s.undo.clear();
            s.redo.clear();
        }
        self.set_dirty(true);
        self.redraw();
        if let Some(chat) = self.chat.borrow().as_ref() {
            chat.disconnected();
        }
        self.update_user_list();
        self.update_title();
        self.update_status();
        self.sync_actions();
        self.ask_to_reconnect("Disconnected from the server", None);
    }

    fn ask_to_reconnect(self: &Rc<Self>, message: &str, reason: Option<&str>) {
        let detail = format!(
            "{}Reconnect loads the drawing from the server again; changes you made since the connection was lost aren't sent. \
             Work Offline keeps this copy: use Save As to keep it.",
            reason.map(|r| format!("{r}\n\n")).unwrap_or_default()
        );
        let w = Rc::downgrade(self);
        dialogs::choice(&self.window, gtk::MessageType::Warning, message, &detail, &["Work Offline", "Reconnect"], move |i| {
            if i == 1 {
                if let Some(ed) = w.upgrade() {
                    ed.reconnect();
                }
            }
        });
    }

    fn reconnect(self: &Rc<Self>) {
        let Some(mut address) = self.st.borrow().server_address.clone() else { return };
        if self.is_connected() || self.reconnecting.borrow().is_some() {
            return;
        }
        let settings = app().settings();
        address.nick = settings.nick();
        address.group = settings.group.clone();
        let attempt = Connection::start(address);
        self.chat_notice("Reconnecting\u{2026}");
        let w = Rc::downgrade(self);
        let weak_attempt = Rc::downgrade(&attempt);
        attempt.set_on_event(move |event| {
            if let (Some(ed), Some(a)) = (w.upgrade(), weak_attempt.upgrade()) {
                ed.reconnect_event(event, a);
            }
        });
        *self.reconnecting.borrow_mut() = Some(attempt);
    }

    fn reconnect_event(self: &Rc<Self>, event: Event, attempt: Rc<Connection>) {
        self.reconnecting.borrow_mut().take();
        match event {
            Event::Connected(doc, welcome) => {
                *self.connection.borrow_mut() = Some(attempt.clone());
                let w = Rc::downgrade(self);
                attempt.set_on_event(move |event| {
                    if let Some(ed) = w.upgrade() {
                        ed.server_event(event);
                    }
                });
                {
                    let mut s = self.st.borrow_mut();
                    s.undo.clear();
                    s.redo.clear();
                }
                self.show_document(doc, None);
                self.set_dirty(false);
                self.load_users(&attempt, &welcome);
                self.redraw();
                if let Some(chat) = self.chat.borrow().as_ref() {
                    chat.reconnected(&attempt.address.borrow().nick);
                }
                self.update_user_list();
                self.update_title();
                self.update_status();
                let (x, y) = self.st.borrow().cursor;
                attempt.send(Action::Cursor, json!({"x": x, "y": y}));
            }
            Event::Refused => self.ask_to_reconnect("Couldn't reconnect", Some("The server refused the connection: the password is wrong.")),
            Event::Failed(reason) => self.ask_to_reconnect("Couldn't reconnect", Some(&reason)),
            Event::Disconnected => self.ask_to_reconnect("Couldn't reconnect", Some("The connection was closed before the drawing arrived.")),
            Event::Message(_) => {}
        }
    }

    // MARK: - Window and actions

    fn setup_window(self: &Rc<Self>) {
        let w = Rc::downgrade(self);
        self.window.connect_close_request(move |_| {
            let Some(ed) = w.upgrade() else { return glib::Propagation::Proceed };
            if ed.st.borrow().close_confirmed || !ed.is_dirty() {
                ed.closed();
                return glib::Propagation::Proceed;
            }
            ed.confirm_close();
            glib::Propagation::Stop
        });
        let w = Rc::downgrade(self);
        self.window.connect_is_active_notify(move |win| {
            if win.is_active() {
                if let Some(ed) = w.upgrade() {
                    app().set_active(&ed);
                }
            } else if let Some(ed) = w.upgrade() {
                ed.st.borrow_mut().right_alt_down = false;
                ed.set_pending_accent(None);
            }
        });
    }

    fn confirm_close(self: &Rc<Self>) {
        let w = Rc::downgrade(self);
        dialogs::choice(
            &self.window,
            gtk::MessageType::Question,
            &format!("Save changes to \u{201C}{}\u{201D}?", self.display_name()),
            "Your changes will be lost if you don't save them.",
            &["Don't Save", "Cancel", "Save"],
            move |i| {
                let Some(ed) = w.upgrade() else { return };
                match i {
                    0 => {
                        ed.st.borrow_mut().close_confirmed = true;
                        ed.window.close();
                    }
                    2 => {
                        let w2 = Rc::downgrade(&ed);
                        ed.save(Some(Box::new(move |ok| {
                            if let (true, Some(ed)) = (ok, w2.upgrade()) {
                                ed.st.borrow_mut().close_confirmed = true;
                                ed.window.close();
                            }
                        })));
                    }
                    _ => app().cancel_quit(),
                }
            },
        );
    }

    fn closed(&self) {
        if let Some(c) = self.connection.borrow_mut().take() {
            c.disconnect();
        }
        if let Some(c) = self.reconnecting.borrow_mut().take() {
            c.disconnect();
        }
        if let Some(chat) = self.chat.borrow_mut().take() {
            chat.destroy();
        }
        app().editor_closed(&self.window);
    }

    fn setup_actions(self: &Rc<Self>) {
        type Handler = fn(&Rc<Editor>);
        let simple: [(&'static str, Handler); 22] = [
            ("import", |ed| dialogs::import(ed)),
            ("paste-to-arena", |ed| crate::arena::paste_dialog(ed)),
            ("save", |ed| ed.save(None)),
            ("save-as", |ed| ed.save_as(true, None)),
            ("save-without-sauce", |ed| ed.save_as(false, None)),
            ("close", |ed| ed.window.close()),
            ("undo", |ed| ed.undo()),
            ("redo", |ed| ed.redo()),
            ("cut", |ed| ed.cut()),
            ("copy", |ed| ed.copy()),
            ("paste", |ed| ed.paste()),
            ("delete", |ed| ed.delete()),
            ("select-all", |ed| ed.select_all()),
            ("insert-row", |ed| ed.insert_row()),
            ("delete-row", |ed| ed.delete_row()),
            ("center", |ed| ed.center()),
            ("canvas-size", |ed| dialogs::canvas_size(ed)),
            ("sauce", |ed| dialogs::sauce(ed)),
            ("zoom-in", |ed| ed.zoom_by(1)),
            ("zoom-out", |ed| ed.zoom_by(-1)),
            ("actual-size", |ed| ed.zoom_by(0)),
            ("chat", |ed| ed.show_chat()),
        ];
        let mut actions = self.actions.borrow_mut();
        for (name, handler) in simple {
            let action = gio::SimpleAction::new(name, None);
            let w = Rc::downgrade(self);
            action.connect_activate(move |_, _| {
                if let Some(ed) = w.upgrade() {
                    handler(&ed);
                }
            });
            self.window.add_action(&action);
            actions.insert(name, action);
        }
        let font_name = self.doc().font.name.clone();
        let font = gio::SimpleAction::new_stateful("font", Some(glib::VariantTy::STRING), &font_name.to_variant());
        let w = Rc::downgrade(self);
        font.connect_activate(move |_, param| {
            if let (Some(ed), Some(name)) = (w.upgrade(), param.and_then(|p| p.get::<String>())) {
                ed.set_font(&name);
            }
        });
        self.window.add_action(&font);
        actions.insert("font", font);
        let ice = gio::SimpleAction::new_stateful("ice-colors", None, &self.doc().ice_colors.to_variant());
        let w = Rc::downgrade(self);
        ice.connect_activate(move |_, _| {
            if let Some(ed) = w.upgrade() {
                ed.toggle_ice_colors();
            }
        });
        self.window.add_action(&ice);
        actions.insert("ice-colors", ice);
    }

}

fn remote_user(data: &Map<String, Value>) -> Option<RemoteUser> {
    let nick = data.get("nick")?.as_str()?.to_string();
    Some(RemoteUser { nick, status: protocol::int(data.get("status")).unwrap_or(0), cursor: None })
}

fn send_changes(c: &Rc<Connection>, old: &TextDocument, new: &TextDocument) {
    let changes = protocol::changes(old, new);
    if let Some((columns, rows)) = changes.canvas_size {
        c.send(Action::SetCanvasSize, json!({"columns": columns, "rows": rows}));
    }
    if let Some(name) = changes.font_name {
        c.send(Action::ChangeFont, json!({"font_name": name}));
    }
    if let Some(ice) = changes.ice_colors {
        c.send(Action::IceColors, json!({"value": ice}));
    }
    if let Some(s) = changes.sauce {
        c.send(Action::Sauce, json!({"title": s.title, "author": s.author, "group": s.group, "comments": s.comments}));
    }
    for (x, y, cell) in changes.draws {
        c.send(Action::Draw, json!({"x": x, "y": y, "block": protocol::cell_json(cell)}));
    }
}
