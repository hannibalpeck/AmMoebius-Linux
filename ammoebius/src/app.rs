//! The application: menus, shortcuts, the shared modes (Insert, Amiga Mode, Amiga Keyboard), open/new.

use crate::dialogs;
use crate::editor::Editor;
use crate::server::{Address, Connection, Event};
use crate::settings::Settings;
use crate::tools::Tools;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use serde_json::Map;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use textmode::{FontLibrary, TextDocument};

pub const APP_ID: &str = "io.github.hannibalpeck.AmMoebius";
pub static ICON_PNG: &[u8] = include_bytes!("../../assets/AppIcon.png");

thread_local! {
    static APP: RefCell<Option<Rc<App>>> = const { RefCell::new(None) };
}

pub fn app() -> Rc<App> {
    APP.with(|a| a.borrow().clone().expect("app is running"))
}

pub struct App {
    pub gtk: gtk::Application,
    pub settings: RefCell<Settings>,
    editors: RefCell<Vec<Rc<Editor>>>,
    active: RefCell<Weak<Editor>>,
    insert_mode: Cell<bool>,
    /// Bold / italic / underline for typing (textmode::style bits), shared by all windows.
    typing_style: Cell<u8>,
    tools: RefCell<Option<Rc<Tools>>>,
    pending: RefCell<Vec<Rc<Connection>>>,
}

pub fn run() -> glib::ExitCode {
    let gtk_app = gtk::Application::builder().application_id(APP_ID).flags(gio::ApplicationFlags::HANDLES_OPEN | gio::ApplicationFlags::NON_UNIQUE).build();
    let state = Rc::new(App {
        gtk: gtk_app.clone(),
        settings: RefCell::new(Settings::load()),
        editors: RefCell::new(Vec::new()),
        active: RefCell::new(Weak::new()),
        insert_mode: Cell::new(false),
        typing_style: Cell::new(0),
        tools: RefCell::new(None),
        pending: RefCell::new(Vec::new()),
    });
    APP.with(|a| *a.borrow_mut() = Some(state));
    gtk_app.connect_startup(|_| app().startup());
    gtk_app.connect_activate(|_| {
        let a = app();
        if a.editors.borrow().is_empty() {
            a.new_document(80, 25);
        }
        a.show_tools();
    });
    gtk_app.connect_open(|_, files, _| {
        let a = app();
        for f in files {
            if let Some(p) = f.path() {
                a.open_path(&p);
            }
        }
        if a.editors.borrow().is_empty() {
            a.new_document(80, 25);
        }
        a.show_tools();
    });
    gtk_app.run()
}

impl App {
    fn startup(self: &Rc<Self>) {
        if let Some(display) = gdk::Display::default() {
            let css = gtk::CssProvider::new();
            css.load_from_data(
                ".ammoebius-canvas-background, .ammoebius-canvas-background > viewport { background-color: #1f1f1f; }\n\
                 .monospace { font-family: monospace; font-size: 9pt; }",
            );
            gtk::style_context_add_provider_for_display(&display, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
            // The icon, for windows and the About box (installed copies use the same name).
            let dir = glib::user_cache_dir().join("ammoebius").join("icons");
            let apps = dir.join("hicolor").join("256x256").join("apps");
            if std::fs::create_dir_all(&apps).is_ok() {
                let _ = std::fs::write(apps.join(format!("{APP_ID}.png")), ICON_PNG);
                gtk::IconTheme::for_display(&display).add_search_path(&dir);
            }
        }
        gtk::Window::set_default_icon_name(APP_ID);
        self.setup_actions();
        self.gtk.set_menubar(Some(&menubar()));
    }

    fn setup_actions(self: &Rc<Self>) {
        let simple: [(&str, fn()); 9] = [
            ("new", || app().new_document(80, 25)),
            ("new-file-id", || app().new_document(45, 10)),
            ("open", || dialogs::open_files(app().front_window().as_ref())),
            ("connect", || dialogs::connect(app().front_window().as_ref())),
            ("arena", || crate::arena::show(app().front_editor())),
            ("quit", || app().quit_all()),
            ("settings", || dialogs::settings(app().front_window().as_ref())),
            ("about", || dialogs::about(app().front_window().as_ref())),
            ("tools", || app().show_tools()),
        ];
        for (name, f) in simple {
            let action = gio::SimpleAction::new(name, None);
            action.connect_activate(move |_, _| f());
            self.gtk.add_action(&action);
        }
        let stateful: [(&str, bool, fn(bool)); 3] = [
            ("insert-mode", false, |v| app().set_insert_mode(v)),
            ("amiga-mode", self.settings.borrow().amiga_mode, |v| app().set_amiga_mode(v)),
            ("amiga-keyboard", self.settings.borrow().amiga_keyboard, |v| app().set_amiga_keyboard(v)),
        ];
        for (name, initial, f) in stateful {
            let action = gio::SimpleAction::new_stateful(name, None, &initial.to_variant());
            action.connect_activate(move |a, _| {
                let value = !a.state().and_then(|s| s.get::<bool>()).unwrap_or(false);
                f(value);
            });
            self.gtk.add_action(&action);
        }
        let accels: &[(&str, &[&str])] = &[
            ("app.new", &["<Control>n"]),
            ("app.new-file-id", &["<Control><Alt>n"]),
            ("app.open", &["<Control>o"]),
            ("app.connect", &["<Control><Shift>k"]),
            ("app.arena", &["<Control><Shift>o"]),
            ("app.quit", &["<Control>q"]),
            ("app.settings", &["<Control>comma"]),
            ("app.tools", &["<Control><Alt>t"]),
            ("app.insert-mode", &["<Control><Alt>i"]),
            ("win.import", &["<Control><Shift>i"]),
            ("win.close", &["<Control>w"]),
            ("win.save", &["<Control>s"]),
            ("win.save-as", &["<Control><Shift>s"]),
            ("win.undo", &["<Control>z"]),
            ("win.redo", &["<Control><Shift>z", "<Control>y"]),
            ("win.cut", &["<Control>x"]),
            ("win.copy", &["<Control>c"]),
            ("win.paste", &["<Control>v"]),
            ("win.select-all", &["<Control>a"]),
            ("win.insert-row", &["<Control>Up"]),
            ("win.delete-row", &["<Control>Down"]),
            ("win.center", &["<Control>e"]),
            ("win.canvas-size", &["<Control><Alt>r"]),
            ("win.sauce", &["<Control>i"]),
            ("win.zoom-in", &["<Control>equal", "<Control>plus", "<Control>KP_Add"]),
            ("win.zoom-out", &["<Control>minus", "<Control>KP_Subtract"]),
            ("win.actual-size", &["<Control>0"]),
            ("win.chat", &["<Control><Shift>c"]),
        ];
        for (action, keys) in accels {
            self.gtk.set_accels_for_action(action, keys);
        }
    }

    /// A copy of the settings.
    pub fn settings(&self) -> Settings {
        self.settings.borrow().clone()
    }

    /// Change the settings and save them.
    pub fn update_settings(&self, f: impl FnOnce(&mut Settings)) {
        f(&mut self.settings.borrow_mut());
        self.settings.borrow().save();
    }

    fn set_action_state(&self, name: &str, value: bool) {
        if let Some(a) = self.gtk.lookup_action(name).and_then(|a| a.downcast::<gio::SimpleAction>().ok()) {
            a.set_state(&value.to_variant());
        }
    }

    fn each_editor(&self, f: impl Fn(&Rc<Editor>)) {
        let editors = self.editors.borrow().clone();
        for e in &editors {
            f(e);
        }
    }

    // MARK: Modes

    pub fn insert_mode(&self) -> bool {
        self.insert_mode.get()
    }

    pub fn set_insert_mode(&self, value: bool) {
        self.insert_mode.set(value);
        self.set_action_state("insert-mode", value);
        self.each_editor(|e| e.mode_changed());
        if let Some(t) = self.tools.borrow().as_ref() {
            t.sync();
        }
    }

    /// Bold / italic / underline for typing. Not used on a server (the protocol has no room for them).
    pub fn typing_style(&self) -> u8 {
        self.typing_style.get()
    }

    pub fn set_typing_style(&self, value: u8) {
        self.typing_style.set(value);
        if let Some(t) = self.tools.borrow().as_ref() {
            t.sync();
        }
    }

    /// Amiga Mode: the drawing is shown as black text on Workbench 3.1 blue. Only how drawings look, not the files.
    pub fn amiga_mode(&self) -> bool {
        self.settings.borrow().amiga_mode
    }

    pub fn set_amiga_mode(&self, value: bool) {
        self.settings.borrow_mut().amiga_mode = value;
        self.settings.borrow().save();
        self.set_action_state("amiga-mode", value);
        self.each_editor(|e| e.mode_changed());
        if let Some(t) = self.tools.borrow().as_ref() {
            t.sync();
        }
    }

    pub fn amiga_keyboard(&self) -> bool {
        self.settings.borrow().amiga_keyboard
    }

    pub fn set_amiga_keyboard(&self, value: bool) {
        self.settings.borrow_mut().amiga_keyboard = value;
        self.settings.borrow().save();
        self.set_action_state("amiga-keyboard", value);
    }

    // MARK: Windows

    pub fn front_editor(&self) -> Option<Rc<Editor>> {
        let editors = self.editors.borrow();
        if let Some(e) = self.active.borrow().upgrade() {
            if editors.iter().any(|x| Rc::ptr_eq(x, &e)) {
                return Some(e);
            }
        }
        editors.last().cloned()
    }

    pub fn front_window(&self) -> Option<gtk::Window> {
        self.front_editor().map(|e| e.window.clone().upcast())
    }

    pub fn set_active(&self, editor: &Rc<Editor>) {
        *self.active.borrow_mut() = Rc::downgrade(editor);
        if let Some(t) = self.tools.borrow().as_ref() {
            t.follow(&editor.window);
        }
    }

    fn add(&self, editor: Rc<Editor>) {
        self.editors.borrow_mut().push(editor.clone());
        editor.present();
        if let Some(t) = self.tools.borrow().as_ref() {
            t.follow(&editor.window);
        }
    }

    pub fn editor_closed(&self, window: &gtk::ApplicationWindow) {
        self.editors.borrow_mut().retain(|e| &e.window != window);
        if self.editors.borrow().is_empty() {
            if let Some(t) = self.tools.borrow_mut().take() {
                t.destroy();
            }
        }
    }

    /// A drawing that doesn't have a file yet, with a name for its title and Save As (from aSCIIaRENA).
    pub fn open_unsaved(&self, doc: TextDocument, name: &str) {
        // Replace a fresh, untouched window instead of opening a second one.
        self.close_pristine_single();
        let editor = Editor::new(doc, None, None, Map::new());
        editor.set_suggested_name(name);
        self.add(editor);
    }

    fn close_pristine_single(&self) {
        let only = {
            let editors = self.editors.borrow();
            (editors.len() == 1 && editors[0].is_pristine()).then(|| editors[0].clone())
        };
        if let Some(e) = only {
            // Keep the app alive while the window is swapped.
            let hold = self.gtk.hold();
            e.window.close();
            glib::idle_add_local_once(move || drop(hold));
        }
    }

    pub fn new_document(&self, columns: usize, rows: usize) {
        let font = FontLibrary::font(FontLibrary::DEFAULT_NAME).unwrap_or_else(FontLibrary::default_font);
        let mut doc = TextDocument::with_font(columns, rows, font);
        {
            let s = self.settings.borrow();
            doc.sauce.author = s.author.clone();
            doc.sauce.group = s.group.clone();
        }
        self.add(Editor::new(doc, None, None, Map::new()));
    }

    pub fn open_path(&self, path: &Path) {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let existing = self.editors.borrow().iter().find(|e| e.path().map(|p| p.canonicalize().unwrap_or(p)) == Some(canonical.clone())).cloned();
        if let Some(e) = existing {
            e.present();
            return;
        }
        match TextDocument::read_file(path) {
            Ok(doc) => {
                // Replace a fresh, untouched window instead of opening a second one.
                self.close_pristine_single();
                self.add(Editor::new(doc, Some(PathBuf::from(path)), None, Map::new()));
                gtk::RecentManager::default().add_item(&gio::File::for_path(path).uri());
            }
            Err(e) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if let Some(w) = self.front_window() {
                    dialogs::message(&w, gtk::MessageType::Error, &format!("Couldn't open {name}"), &e.to_string());
                }
            }
        }
    }

    pub fn show_tools(&self) {
        if self.tools.borrow().is_none() {
            *self.tools.borrow_mut() = Some(Tools::new());
        }
        let front = self.front_editor();
        if let (Some(t), Some(e)) = (self.tools.borrow().as_ref(), front) {
            t.follow(&e.window);
            t.show();
        }
    }

    /// Settings changed: a blank new window that's still open gets the new author and group too.
    pub fn identity_changed(&self) {
        let (author, group) = {
            let s = self.settings.borrow();
            (s.author.clone(), s.group.clone())
        };
        self.each_editor(|e| {
            if e.is_pristine() {
                e.adopt_identity(&author, &group);
            }
        });
    }

    pub fn quit_all(&self) {
        let editors = self.editors.borrow().clone();
        for e in editors.iter().rev() {
            e.window.close();
        }
    }

    pub fn cancel_quit(&self) {}

    // MARK: Server

    pub fn connect_to(self: &Rc<Self>, address: Address) {
        let server = format!("{}:{}", address.host, address.port);
        let connection = Connection::start(address);
        self.pending.borrow_mut().push(connection.clone());
        let progress = dialogs::Connecting::new(self.front_window().as_ref(), &server);
        let weak = Rc::downgrade(&connection);
        progress.set_on_cancel(move || {
            if let Some(c) = weak.upgrade() {
                c.disconnect();
                app().pending.borrow_mut().retain(|p| !Rc::ptr_eq(p, &c));
            }
        });
        let p = progress.clone();
        connection.set_on_waiting(Some(Box::new(move || p.set_text("Connected. Downloading the drawing\u{2026}"))));
        let weak = Rc::downgrade(&connection);
        connection.set_on_event(move |event| {
            progress.close();
            let Some(c) = weak.upgrade() else { return };
            app().pending_event(event, c, &server);
        });
    }

    fn pending_event(&self, event: Event, connection: Rc<Connection>, server: &str) {
        connection.set_on_waiting(None);
        self.pending.borrow_mut().retain(|p| !Rc::ptr_eq(p, &connection));
        let parent = self.front_window();
        let alert = |message: &str, detail: &str| {
            if let Some(w) = &parent {
                dialogs::message(w, gtk::MessageType::Error, message, detail);
            }
        };
        match event {
            Event::Connected(doc, welcome) => {
                self.close_pristine_single();
                self.add(Editor::new(doc, None, Some(connection), welcome));
            }
            Event::Refused => alert(&format!("{server} refused the connection"), "The password is wrong."),
            Event::Failed(reason) => alert(&format!("Couldn't connect to {server}"), &reason),
            Event::Disconnected => alert(&format!("Couldn't connect to {server}"), "The connection was closed before the drawing arrived."),
            Event::Message(_) => {}
        }
    }
}

fn menubar() -> gio::Menu {
    let section = |items: &[(&str, &str)]| {
        let m = gio::Menu::new();
        for (label, action) in items {
            m.append(Some(label), Some(action));
        }
        m
    };
    let file = gio::Menu::new();
    file.append_section(None, &section(&[
        ("New", "app.new"),
        ("New file__id", "app.new-file-id"),
        ("Open\u{2026}", "app.open"),
        ("Open from aSCIIaRENA\u{2026}", "app.arena"),
        ("Connect to Server\u{2026}", "app.connect"),
        ("Import File Below Cursor\u{2026}", "win.import"),
    ]));
    file.append_section(None, &section(&[
        ("Save", "win.save"),
        ("Save As\u{2026}", "win.save-as"),
        ("Save Without SAUCE\u{2026}", "win.save-without-sauce"),
    ]));
    file.append_section(None, &section(&[("Paste to aSCIIaRENA\u{2026}", "win.paste-to-arena")]));
    file.append_section(None, &section(&[("Close", "win.close"), ("Quit", "app.quit")]));

    let edit = gio::Menu::new();
    edit.append_section(None, &section(&[("Undo", "win.undo"), ("Redo", "win.redo")]));
    edit.append_section(None, &section(&[
        ("Cut", "win.cut"),
        ("Copy", "win.copy"),
        ("Paste", "win.paste"),
        ("Delete", "win.delete"),
        ("Select All", "win.select-all"),
    ]));
    edit.append_section(None, &section(&[
        ("Insert Mode", "app.insert-mode"),
        ("Insert Row", "win.insert-row"),
        ("Delete Row", "win.delete-row"),
        ("Center", "win.center"),
    ]));
    edit.append_section(None, &section(&[("Amiga Keyboard (right Alt = Amiga Alt)", "app.amiga-keyboard"), ("Settings\u{2026}", "app.settings")]));

    let canvas = gio::Menu::new();
    let fonts = gio::Menu::new();
    let mut groups: Vec<(&str, gio::Menu)> = Vec::new();
    for entry in FontLibrary::entries() {
        if groups.last().map(|(g, _)| *g) != Some(entry.group) {
            groups.push((entry.group, gio::Menu::new()));
        }
        // Underscores in menu labels mark keyboard hints in GTK; double them to show them.
        let item = gio::MenuItem::new(Some(&entry.name.replace('_', "__")), None);
        item.set_action_and_target_value(Some("win.font"), Some(&entry.name.to_variant()));
        groups.last().unwrap().1.append_item(&item);
    }
    for (group, menu) in &groups {
        fonts.append_section(Some(group), menu);
    }
    canvas.append_submenu(Some("Font"), &fonts);
    canvas.append_section(None, &section(&[("Ice Colours", "win.ice-colors"), ("Canvas Size\u{2026}", "win.canvas-size"), ("SAUCE Info\u{2026}", "win.sauce")]));

    let view = gio::Menu::new();
    view.append_section(None, &section(&[("Amiga Mode", "app.amiga-mode")]));
    view.append_section(None, &section(&[("Zoom In", "win.zoom-in"), ("Zoom Out", "win.zoom-out"), ("Actual Size", "win.actual-size")]));

    let window = section(&[("Tools", "app.tools"), ("Chat", "win.chat")]);
    let help = section(&[("About AmMoebius", "app.about")]);

    let bar = gio::Menu::new();
    bar.append_submenu(Some("File"), &file);
    bar.append_submenu(Some("Edit"), &edit);
    bar.append_submenu(Some("Canvas"), &canvas);
    bar.append_submenu(Some("View"), &view);
    bar.append_submenu(Some("Window"), &window);
    bar.append_submenu(Some("Help"), &help);
    bar
}
