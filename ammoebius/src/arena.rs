//! aSCIIaRENA (asciiarena.se): File → Open from aSCIIaRENA (search collections and logos, open one, or put a logo
//! below the cursor) and File → Paste to aSCIIaRENA (the drawing on asciiarena.se/paste, with a link to share).
//! The same as the Mac version. The network runs on a thread; answers come back to the GTK main loop.

use crate::app::app;
use crate::dialogs;
use crate::editor::Editor;
use gtk::prelude::*;
use gtk::{gdk, glib};
use serde_json::Value;
use std::cell::{Cell as StdCell, RefCell};
use std::io::Read;
use std::rc::{Rc, Weak};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use textmode::arena::{self, PasteOutcome, SITE};
use textmode::{AnsiFormat, CellRect, FileFormat, Rgb, SauceRecord, WORKBENCH_BLUE};

// MARK: - Network

/// Runs `work` on a thread and gives its result to `done` on the main loop.
fn background<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(T) + 'static) {
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let _ = tx.send_blocking(work());
    });
    glib::spawn_future_local(async move {
        if let Ok(value) = rx.recv().await {
            done(value);
        }
    });
}

fn new_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(30))
        .user_agent("AmMoebius (Linux)")
        .try_proxy_from_env(true)
        .build()
}

/// For the public API.
fn api_agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(new_agent)
}

fn describe(error: ureq::Error) -> String {
    match error {
        ureq::Error::Status(429, _) => "aSCIIaRENA is getting too many requests. Wait a minute and try again.".into(),
        ureq::Error::Status(code, _) => format!("aSCIIaRENA answered with an error ({code})."),
        ureq::Error::Transport(_) => "aSCIIaRENA can't be reached. Check your internet connection.".into(),
    }
}

/// GET /api/v1/<path> as JSON.
fn get_json(path: &str, query: &[(String, String)]) -> Result<Value, String> {
    let mut request = api_agent().get(&format!("{SITE}/api/v1{path}")).set("Accept", "application/json");
    for (k, v) in query {
        request = request.query(k, v);
    }
    let text = request.call().map_err(describe)?.into_string().map_err(|_| "aSCIIaRENA's answer didn't arrive.".to_string())?;
    serde_json::from_str(&text).map_err(|_| "aSCIIaRENA sent an answer AmMoebius doesn't understand.".into())
}

/// GET /api/v1/<path> as bytes (a collection's original file: /collys/<id>/raw).
fn get_bytes(path: &str) -> Result<Vec<u8>, String> {
    let response = api_agent().get(&format!("{SITE}/api/v1{path}")).call().map_err(describe)?;
    let mut bytes = Vec::new();
    response.into_reader().take(64 << 20).read_to_end(&mut bytes).map_err(|_| "aSCIIaRENA's answer didn't arrive.".to_string())?;
    Ok(bytes)
}

// MARK: - Collections and logos

#[derive(Clone, Debug, Default)]
struct Item {
    id: i64,
    name: String,
    filename: String,
    kind: String,
    year: i64,
    filesize: i64,
    artists: Vec<String>,
    crews: Vec<String>,
    /// A logo's text (the API sends it with the logo).
    text: String,
    /// The collection a logo comes from.
    collection: Option<String>,
    html_url: Option<String>,
}

fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array).map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

impl Item {
    fn collection(d: &Value) -> Item {
        let s = |k: &str| d.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Item {
            id: d.get("id").and_then(Value::as_i64).unwrap_or(0),
            name: s("name"),
            filename: s("filename"),
            kind: s("type"),
            year: d.get("year").and_then(Value::as_i64).unwrap_or(0),
            filesize: d.get("filesize").and_then(Value::as_i64).unwrap_or(0),
            artists: strings(d.get("artists")),
            crews: strings(d.get("crews")),
            html_url: d.get("html_url").and_then(Value::as_str).map(str::to_string),
            ..Item::default()
        }
    }

    fn logo(d: &Value) -> Item {
        let s = |k: &str| d.get(k).and_then(Value::as_str).map(str::to_string);
        let label = s("label").unwrap_or_default();
        Item {
            id: d.get("id").and_then(Value::as_i64).unwrap_or(0),
            name: if label.is_empty() { "Logo".into() } else { label },
            filename: s("filename").unwrap_or_default(),
            artists: s("artist").into_iter().collect(),
            crews: s("crew").into_iter().collect(),
            text: s("text").unwrap_or_default(),
            collection: s("colly_name"),
            html_url: s("html_url"),
            ..Item::default()
        }
    }

    fn title(&self) -> &str {
        if self.name.is_empty() {
            &self.filename
        } else {
            &self.name
        }
    }

    /// LhA and zip files: there's no drawing to open in these.
    fn is_archive(&self) -> bool {
        let ext = self.filename.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        self.kind.eq_ignore_ascii_case("archive") || ["lha", "lzh", "lzx", "zip"].contains(&ext.as_str())
    }
}

/// The orders in the Sort list, also chosen by clicking a column heading.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Order {
    Rating,
    Views,
    Downloads,
    Title,
    Artist,
    Crew,
    Year,
}

impl Order {
    const ALL: [Order; 7] = [Order::Rating, Order::Views, Order::Downloads, Order::Title, Order::Artist, Order::Crew, Order::Year];
    const TITLES: [&'static str; 7] = ["Top rated", "Most viewed", "Most downloaded", "Title", "Artist", "Crew", "Year"];

    fn column(self) -> Option<usize> {
        match self {
            Order::Title => Some(0),
            Order::Artist => Some(1),
            Order::Crew => Some(2),
            Order::Year => Some(3),
            _ => None,
        }
    }
}

const PAGE_SIZE: usize = 50;
/// Sorting by artist, crew or year happens here (the API can't), on up to this many results.
const LOCAL_SORT_LIMIT: usize = 1000;
const COLUMN_WIDTHS: [i32; 5] = [0, 150, 150, 54, 64];

struct State {
    logos: bool,
    items: Vec<Item>,
    page: i64,
    pages: i64,
    total: i64,
    /// Which search the answers belong to; older answers are dropped.
    generation: u64,
    loading: bool,
    order: Order,
    /// Logos come in the site's order until a heading is clicked.
    logo_order: Option<Order>,
    opening: bool,
    editor: Weak<Editor>,
}

pub struct ArenaWindow {
    window: gtk::Window,
    logos: gtk::ToggleButton,
    search: gtk::SearchEntry,
    field: gtk::DropDown,
    year: gtk::Entry,
    sort: gtk::DropDown,
    headings: Vec<gtk::Button>,
    list: gtk::ListBox,
    scroller: gtk::ScrolledWindow,
    preview: gtk::Picture,
    preview_box: gtk::ScrolledWindow,
    status: gtk::Label,
    from: gtk::Label,
    note: gtk::Label,
    site: gtk::Button,
    cancel: gtk::Button,
    insert: gtk::Button,
    open: gtk::Button,
    st: RefCell<State>,
    year_token: StdCell<u64>,
}

thread_local! {
    static WINDOW: RefCell<Option<Rc<ArenaWindow>>> = const { RefCell::new(None) };
}

/// File → Open from aSCIIaRENA. Logos go into `editor` (the drawing in front) with Insert Below Cursor.
pub fn show(editor: Option<Rc<Editor>>) {
    let window = WINDOW.with(|w| w.borrow().clone()).unwrap_or_else(|| {
        let made = ArenaWindow::new();
        WINDOW.with(|w| *w.borrow_mut() = Some(made.clone()));
        made
    });
    window.st.borrow_mut().editor = editor.as_ref().map(Rc::downgrade).unwrap_or_default();
    window.window.present();
    window.search.grab_focus();
    if window.st.borrow().items.is_empty() {
        window.load(false);
    } else {
        window.selected_changed();
    }
}

impl ArenaWindow {
    fn new() -> Rc<ArenaWindow> {
        let window = gtk::Window::builder().title("Open from aSCIIaRENA").default_width(820).default_height(600).build();
        window.set_hide_on_close(true);

        let collections = gtk::ToggleButton::with_label("Collections");
        let logos = gtk::ToggleButton::with_label("Logos");
        logos.set_group(Some(&collections));
        collections.set_active(true);
        let kind = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        kind.add_css_class("linked");
        kind.append(&collections);
        kind.append(&logos);
        kind.set_halign(gtk::Align::Start);

        let search = gtk::SearchEntry::builder().placeholder_text("Search collections").hexpand(true).build();
        let field = gtk::DropDown::from_strings(&["Title", "Artist", "Crew"]);
        let year = gtk::Entry::builder().placeholder_text("Year").width_chars(5).max_width_chars(5).max_length(4).hexpand(false).build();
        let sort = gtk::DropDown::from_strings(&Order::TITLES);
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        bar.append(&search);
        bar.append(&field);
        bar.append(&year);
        bar.append(&sort);

        // The column headings: click to sort.
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let headings: Vec<gtk::Button> = (0..5)
            .map(|i| {
                let label = gtk::Label::builder().xalign(0.0).build();
                label.add_css_class("heading");
                let b = gtk::Button::builder().child(&label).build();
                b.add_css_class("flat");
                if COLUMN_WIDTHS[i] > 0 {
                    b.set_size_request(COLUMN_WIDTHS[i], -1);
                } else {
                    b.set_hexpand(true);
                }
                header.append(&b);
                b
            })
            .collect();

        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::Single).activate_on_single_click(false).build();
        let scroller = gtk::ScrolledWindow::builder().child(&list).vexpand(true).hscrollbar_policy(gtk::PolicyType::Never).build();
        let table = gtk::Box::new(gtk::Orientation::Vertical, 0);
        table.append(&header);
        table.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        table.append(&scroller);
        let frame = gtk::Frame::builder().child(&table).vexpand(true).build();

        let preview = gtk::Picture::builder().can_shrink(false).halign(gtk::Align::Start).valign(gtk::Align::Start).build();
        let preview_box = gtk::ScrolledWindow::builder().child(&preview).min_content_height(210).max_content_height(210).build();
        preview_box.set_visible(false);

        let status = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build();
        status.add_css_class("dim-label");
        let from = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).hexpand(true).build();
        from.add_css_class("dim-label");
        let status_row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        status_row.append(&status);
        status_row.append(&from);
        let note = gtk::Label::builder().xalign(0.0).wrap(true).build();
        note.add_css_class("warning");
        note.set_visible(false);

        let site = gtk::Button::with_label("View on asciiarena.se");
        site.add_css_class("flat");
        site.set_visible(false);
        let cancel = gtk::Button::with_label("Cancel");
        let insert = gtk::Button::with_label("Insert Below Cursor");
        insert.set_visible(false);
        let open = gtk::Button::with_label("Open");
        open.add_css_class("suggested-action");
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        buttons.append(&site);
        let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        buttons.append(&spacer);
        buttons.append(&cancel);
        buttons.append(&insert);
        buttons.append(&open);

        let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
        for m in [&content] {
            m.set_margin_top(14);
            m.set_margin_bottom(14);
            m.set_margin_start(16);
            m.set_margin_end(16);
        }
        content.append(&kind);
        content.append(&bar);
        content.append(&frame);
        content.append(&preview_box);
        content.append(&status_row);
        content.append(&note);
        content.append(&buttons);
        window.set_child(Some(&content));

        let this = Rc::new(ArenaWindow {
            window,
            logos,
            search,
            field,
            year,
            sort,
            headings,
            list,
            scroller,
            preview,
            preview_box,
            status,
            from,
            note,
            site,
            cancel,
            insert,
            open,
            st: RefCell::new(State {
                logos: false,
                items: Vec::new(),
                page: 0,
                pages: 0,
                total: 0,
                generation: 0,
                loading: false,
                order: Order::Rating,
                logo_order: None,
                opening: false,
                editor: Weak::new(),
            }),
            year_token: StdCell::new(0),
        });
        this.set_headings();
        this.connect();
        this
    }

    fn connect(self: &Rc<Self>) {
        let w = Rc::downgrade(self);
        self.logos.connect_toggled(move |b| {
            let Some(t) = w.upgrade() else { return };
            let logos = b.is_active();
            if logos == t.st.borrow().logos {
                return;
            }
            t.st.borrow_mut().logos = logos;
            t.search.set_placeholder_text(Some(if logos { "Search logos" } else { "Search collections" }));
            t.year.set_visible(!logos);
            t.sort.set_visible(!logos);
            t.preview_box.set_visible(logos);
            t.insert.set_visible(logos);
            t.set_headings();
            t.load(false);
        });
        let w = Rc::downgrade(self);
        self.search.connect_search_changed(move |_| {
            if let Some(t) = w.upgrade() {
                t.load(false);
            }
        });
        let w = Rc::downgrade(self);
        self.search.connect_activate(move |_| {
            let Some(t) = w.upgrade() else { return };
            if t.list.selected_row().is_some() {
                t.open_selected();
            } else {
                t.load(false);
            }
        });
        // Up / Down / Page Up / Page Down in the search field move through the list.
        let keys = gtk::EventControllerKey::new();
        let w = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            let Some(t) = w.upgrade() else { return glib::Propagation::Proceed };
            let step: i32 = match key {
                gdk::Key::Up => -1,
                gdk::Key::Down => 1,
                gdk::Key::Page_Up => -12,
                gdk::Key::Page_Down => 12,
                _ => return glib::Propagation::Proceed,
            };
            let count = t.st.borrow().items.len() as i32;
            if count > 0 {
                let current = t.list.selected_row().map(|r| r.index());
                let row = match current {
                    None => if step > 0 { 0 } else { count - 1 },
                    Some(i) => (i + step).clamp(0, count - 1),
                };
                if let Some(r) = t.list.row_at_index(row) {
                    t.list.select_row(Some(&r));
                    r.grab_focus();
                    t.search.grab_focus();
                }
            }
            glib::Propagation::Stop
        });
        self.search.add_controller(keys);
        let w = Rc::downgrade(self);
        self.field.connect_selected_notify(move |_| {
            let Some(t) = w.upgrade() else { return };
            if !t.search.text().trim().is_empty() {
                t.load(false);
            }
        });
        let w = Rc::downgrade(self);
        self.year.connect_changed(move |e| {
            let Some(t) = w.upgrade() else { return };
            let text = e.text().trim().to_string();
            if !(text.is_empty() || (text.len() == 4 && text.parse::<u32>().is_ok())) {
                return;
            }
            let token = t.year_token.get() + 1;
            t.year_token.set(token);
            let w = Rc::downgrade(&t);
            glib::timeout_add_local_once(Duration::from_millis(350), move || {
                if let Some(t) = w.upgrade() {
                    if t.year_token.get() == token {
                        t.load(false);
                    }
                }
            });
        });
        let w = Rc::downgrade(self);
        self.sort.connect_selected_notify(move |d| {
            let Some(t) = w.upgrade() else { return };
            let order = Order::ALL[(d.selected() as usize).min(6)];
            if t.st.borrow().order == order {
                return;
            }
            t.st.borrow_mut().order = order;
            t.set_headings();
            t.load(false);
        });
        for (i, b) in self.headings.iter().enumerate() {
            let w = Rc::downgrade(self);
            b.connect_clicked(move |_| {
                if let Some(t) = w.upgrade() {
                    t.heading_clicked(i);
                }
            });
        }
        let w = Rc::downgrade(self);
        self.list.connect_row_selected(move |_, _| {
            if let Some(t) = w.upgrade() {
                t.selected_changed();
            }
        });
        let w = Rc::downgrade(self);
        self.list.connect_row_activated(move |_, _| {
            if let Some(t) = w.upgrade() {
                t.open_selected();
            }
        });
        let w = Rc::downgrade(self);
        self.scroller.vadjustment().connect_value_changed(move |a| {
            let Some(t) = w.upgrade() else { return };
            if a.value() + a.page_size() > a.upper() - 120.0 {
                t.load(true);
            }
        });
        let w = Rc::downgrade(self);
        self.site.connect_clicked(move |_| {
            if let Some(t) = w.upgrade() {
                t.view_on_site();
            }
        });
        let w = Rc::downgrade(self);
        self.open.connect_clicked(move |_| {
            if let Some(t) = w.upgrade() {
                t.open_selected();
            }
        });
        let w = Rc::downgrade(self);
        self.insert.connect_clicked(move |_| {
            if let Some(t) = w.upgrade() {
                t.insert_selected();
            }
        });
        let window = self.window.clone();
        self.cancel.connect_clicked(move |_| window.close());
        let keys = gtk::EventControllerKey::new();
        let window = self.window.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                window.close();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        self.window.add_controller(keys);
    }

    fn current_order(&self) -> Option<Order> {
        let s = self.st.borrow();
        if s.logos {
            s.logo_order
        } else {
            Some(s.order)
        }
    }

    /// Titles of collections are sorted by the site, across all results; the rest are sorted here.
    fn sorts_here(&self) -> bool {
        match self.current_order() {
            None => false,
            Some(o) if self.st.borrow().logos => o != Order::Rating,
            Some(o) => matches!(o, Order::Artist | Order::Crew | Order::Year),
        }
    }

    fn set_headings(&self) {
        let logos = self.st.borrow().logos;
        let names = if logos { ["Logo", "Artist", "Crew", "", "Rows"] } else { ["Title", "Artist", "Crew", "Year", "Size"] };
        let sorted = self.current_order().and_then(Order::column);
        for (i, b) in self.headings.iter().enumerate() {
            let text = if sorted == Some(i) && !names[i].is_empty() { format!("{} \u{25B4}", names[i]) } else { names[i].to_string() };
            if let Some(l) = b.child().and_downcast::<gtk::Label>() {
                l.set_text(&text);
            }
        }
    }

    /// Clicking Title, Artist, Crew or Year sorts by it: titles, artists and crews alphabetically, years low to high.
    fn heading_clicked(self: &Rc<Self>, column: usize) {
        let Some(order) = Order::ALL.iter().copied().find(|o| o.column() == Some(column)) else { return };
        let logos = self.st.borrow().logos;
        if logos {
            if order == Order::Year {
                return; // logos have no year
            }
            self.st.borrow_mut().logo_order = Some(order);
        } else {
            self.st.borrow_mut().order = order;
            // Setting the list runs its own handler, which loads.
            if self.sort.selected() as usize != Order::ALL.iter().position(|o| *o == order).unwrap_or(0) {
                self.sort.set_selected(Order::ALL.iter().position(|o| *o == order).unwrap_or(0) as u32);
            }
        }
        self.set_headings();
        self.load(false);
    }

    fn set_status(&self, text: &str) {
        self.status.set_text(text);
    }

    /// Gets the first page of a new search, or the next page of this one.
    fn load(self: &Rc<Self>, more: bool) {
        {
            let s = self.st.borrow();
            // Sorted here: everything (up to the limit) is loaded at once, so there's nothing more to scroll to.
            if more && (self.sorts_here() || s.loading || s.page >= s.pages) {
                return;
            }
        }
        if !more {
            {
                let mut s = self.st.borrow_mut();
                s.items.clear();
                s.page = 0;
                s.pages = 0;
                s.generation += 1;
            }
            while let Some(row) = self.list.first_child() {
                self.list.remove(&row);
            }
            self.selected_changed();
        }
        self.set_status("Loading\u{2026}");
        self.fetch_page();
    }

    /// Fetches the next page. When sorting here, it goes on until everything (or the limit) is in, then sorts.
    fn fetch_page(self: &Rc<Self>) {
        let here = self.sorts_here();
        let (logos, page, order, generation) = {
            let mut s = self.st.borrow_mut();
            s.loading = true;
            (s.logos, s.page, s.order, s.generation)
        };
        let per_page = if here { 100 } else { PAGE_SIZE };
        let mut query = vec![("page".to_string(), (page + 1).to_string()), ("per_page".to_string(), per_page.to_string())];
        let mut year_filter = None;
        if !logos {
            let (key, direction) = match order {
                Order::Rating => ("rating", "desc"),
                Order::Views => ("views", "desc"),
                Order::Downloads => ("downloads", "desc"),
                _ => ("name", "asc"),
            };
            query.push(("sort".into(), key.into()));
            query.push(("order".into(), direction.into()));
            let y = self.year.text().trim().to_string();
            if y.len() == 4 && y.parse::<u32>().is_ok() {
                query.push(("year".into(), y.clone()));
                year_filter = Some(y);
            }
        }
        let text = self.search.text().trim().to_string();
        if !text.is_empty() {
            let key = ["q", "artist", "crew"][(self.field.selected() as usize).min(2)];
            query.push((key.into(), text));
        }
        let path = if logos { "/logos" } else { "/collys" };
        let w = Rc::downgrade(self);
        background(
            move || get_json(path, &query),
            move |result| {
                let Some(t) = w.upgrade() else { return };
                if t.st.borrow().generation != generation {
                    return; // a newer search has started
                }
                t.st.borrow_mut().loading = false;
                let json = match result {
                    Ok(json) => json,
                    Err(e) => return t.set_status(&e),
                };
                let what = if logos { "logos" } else { "collections" };
                let meta = &json["meta"];
                let data: Vec<Item> = json["data"]
                    .as_array()
                    .map(|a| a.iter().map(|d| if logos { Item::logo(d) } else { Item::collection(d) }).collect())
                    .unwrap_or_default();
                let got = data.len();
                {
                    let mut s = t.st.borrow_mut();
                    s.page = meta["page"].as_i64().unwrap_or(s.page + 1);
                    s.pages = meta["total_pages"].as_i64().unwrap_or(0);
                    s.total = meta["total"].as_i64().unwrap_or(0);
                    s.items.extend(data.iter().cloned());
                }
                let (count, total, page, pages) = {
                    let s = t.st.borrow();
                    (s.items.len(), s.total, s.page, s.pages)
                };
                if here {
                    if page < pages && count < LOCAL_SORT_LIMIT && got > 0 {
                        t.set_status(&format!("Loading {count} of {} {what} to sort\u{2026}", (total as usize).min(LOCAL_SORT_LIMIT)));
                        t.fetch_page();
                        return;
                    }
                    t.sort_here();
                    while let Some(row) = t.list.first_child() {
                        t.list.remove(&row);
                    }
                    let items = t.st.borrow().items.clone();
                    for item in &items {
                        t.add_row(item);
                    }
                } else {
                    for item in &data {
                        t.add_row(item);
                    }
                }
                let capped = here && (count as i64) < total;
                if total > 0 && capped {
                    t.set_status(&format!("Sorted the first {count} of {total} {what}. Narrow the search to sort them all."));
                } else if total > 0 {
                    t.set_status(&format!("{count} of {total} {what}"));
                } else if let Some(y) = &year_filter {
                    t.set_status(&format!("Nothing found from {y}. Try another search, or clear the year."));
                } else {
                    t.set_status("Nothing found. Try another search, or search by title, artist or crew.");
                }
            },
        );
    }

    /// Sorts the loaded results by the current order (for orders the API can't do).
    fn sort_here(&self) {
        let Some(order) = self.current_order() else { return };
        let key = |item: &Item| -> String {
            match order {
                Order::Artist => item.artists.join(", "),
                Order::Crew => item.crews.join(", "),
                _ => item.title().to_string(),
            }
        };
        let mut s = self.st.borrow_mut();
        s.items.sort_by(|a, b| {
            let primary = if order == Order::Year {
                // Low to high; unknown years at the end.
                let ya = if a.year > 0 { a.year } else { i64::MAX };
                let yb = if b.year > 0 { b.year } else { i64::MAX };
                ya.cmp(&yb)
            } else {
                let (ka, kb) = (key(a), key(b));
                // Without an artist or crew at the end.
                ka.is_empty().cmp(&kb.is_empty()).then_with(|| ka.to_lowercase().cmp(&kb.to_lowercase()))
            };
            primary.then_with(|| a.title().to_lowercase().cmp(&b.title().to_lowercase()))
        });
    }

    fn add_row(&self, item: &Item) {
        let logos = self.st.borrow().logos;
        let size = if logos {
            item.text.lines().count().to_string()
        } else if item.is_archive() {
            "archive".into()
        } else if item.filesize < 1024 {
            format!("{} B", item.filesize)
        } else {
            format!("{} K", (item.filesize as f64 / 1024.0).round() as i64)
        };
        let values = [
            item.title().to_string(),
            item.artists.join(", "),
            item.crews.join(", "),
            if item.year > 0 { item.year.to_string() } else { String::new() },
            size,
        ];
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        for (i, v) in values.iter().enumerate() {
            let label = gtk::Label::builder().label(v.as_str()).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).tooltip_text(v.as_str()).build();
            label.set_margin_start(10);
            label.set_margin_top(3);
            label.set_margin_bottom(3);
            if COLUMN_WIDTHS[i] > 0 {
                label.set_size_request(COLUMN_WIDTHS[i] - 10, -1);
                label.set_max_width_chars(1);
            } else {
                label.set_hexpand(true);
                label.set_max_width_chars(1);
            }
            if !self.can_open(item) {
                label.add_css_class("dim-label");
            }
            row.append(&label);
        }
        self.list.append(&row);
    }

    fn can_open(&self, item: &Item) -> bool {
        if item.is_archive() {
            return false;
        }
        !self.st.borrow().logos || !item.text.trim().is_empty()
    }

    fn selected(&self) -> Option<Item> {
        let row = self.list.selected_row()?;
        self.st.borrow().items.get(row.index() as usize).cloned()
    }

    fn selected_changed(&self) {
        let item = self.selected();
        let logos = self.st.borrow().logos;
        self.site.set_visible(item.is_some());
        self.update_preview(item.as_ref());
        let mut note = String::new();
        if let Some(item) = &item {
            let editor = self.st.borrow().editor.upgrade();
            if item.is_archive() {
                note = "This one is an archive (LhA or zip), which can't be opened here. You can get it on the site.".into();
            } else if logos && !self.can_open(item) {
                note = "aSCIIaRENA has no text for this logo.".into();
            } else if logos && arena::is_pc(&item.kind, &item.text) && editor.map_or(false, |e| !e.doc().font.name.starts_with("IBM")) {
                note = "This logo uses PC characters. Inserted in this drawing it needs an IBM font (Canvas \u{2192} Font).".into();
            }
        }
        self.note.set_text(&note);
        self.note.set_visible(!note.is_empty());
        let from = if logos { item.as_ref().and_then(|i| i.collection.clone()).map(|c| format!("From \u{201C}{c}\u{201D}")).unwrap_or_default() } else { String::new() };
        self.from.set_text(&from);
        self.update_buttons();
    }

    fn update_buttons(&self) {
        let item = self.selected();
        let ok = item.as_ref().map_or(false, |i| self.can_open(i)) && !self.st.borrow().opening;
        self.open.set_sensitive(ok);
        let editor_open = self.st.borrow().editor.upgrade().is_some();
        self.insert.set_sensitive(ok && self.st.borrow().logos && editor_open);
    }

    fn file_for(&self, item: &Item, text: &str) -> Vec<u8> {
        let logos = self.st.borrow().logos;
        arena::text_file(text, &item.name, &item.artists, &item.crews, &item.kind, logos)
    }

    /// The selected logo, drawn the same way as in the editor (Amiga Mode too).
    fn update_preview(&self, item: Option<&Item>) {
        let logos = self.st.borrow().logos;
        let Some(item) = item.filter(|i| logos && self.can_open(i)) else {
            self.preview.set_paintable(None::<&gdk::Paintable>);
            return;
        };
        let doc = AnsiFormat::read(&self.file_for(item, &item.text));
        let rows = doc.rows.min(400);
        let image = if app().amiga_mode() {
            textmode::render_workbench(&doc, WORKBENCH_BLUE, Rgb::BLACK, 0, 0, doc.columns, rows)
        } else {
            textmode::render(&doc, 0, 0, doc.columns, rows)
        };
        let bytes = glib::Bytes::from_owned(image.pixels);
        let texture = gdk::MemoryTexture::new(image.width as i32, image.height as i32, gdk::MemoryFormat::R8g8b8, &bytes, image.width * 3);
        self.preview.set_paintable(Some(&texture));
    }

    fn view_on_site(&self) {
        let Some(item) = self.selected() else { return };
        let name: String = item
            .filename
            .bytes()
            .map(|b| if b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
            .collect();
        let place = if self.st.borrow().logos { item.html_url.as_deref().and_then(|u| u.rfind('#').map(|i| u[i..].to_string())).unwrap_or_default() } else { String::new() };
        gtk::show_uri(Some(&self.window), &format!("{SITE}/release/{name}{place}"), gdk::CURRENT_TIME);
    }

    /// Opens the selection as a new drawing.
    fn open_selected(self: &Rc<Self>) {
        let Some(item) = self.selected() else { return };
        if !self.can_open(&item) || self.st.borrow().opening {
            return;
        }
        if self.st.borrow().logos {
            let clean: String = item.name.chars().filter(|c| c.is_alphanumeric() || " ._-".contains(*c)).collect();
            let clean = clean.trim();
            let name = format!("{}.txt", if clean.is_empty() { "logo".to_string() } else { clean.chars().take(40).collect() });
            return self.finish_open(&self.file_for(&item, &item.text), &name, FileFormat::Ansi);
        }
        self.set_status(&format!("Opening {}\u{2026}", item.title()));
        self.st.borrow_mut().opening = true;
        self.update_buttons();
        // The original file (ANSI colours, CP437, SAUCE), as the site has it.
        let id = item.id;
        let w = Rc::downgrade(self);
        background(
            move || get_bytes(&format!("/collys/{id}/raw")),
            move |result| {
                let Some(t) = w.upgrade() else { return };
                match result {
                    Ok(bytes) if !bytes.is_empty() => {
                        t.st.borrow_mut().opening = false;
                        t.update_buttons();
                        t.finish_open_raw(&bytes, &item);
                    }
                    // Without the original, the text version.
                    _ => t.open_text(item),
                }
            },
        );
    }

    /// The original file, read in the format its name says (.xb XBin, .bin BIN, anything else ANSI). Plain text
    /// without SAUCE doesn't say how wide it is, so it gets its width and SAUCE info here.
    fn finish_open_raw(&self, bytes: &[u8], item: &Item) {
        let mut name = if item.filename.is_empty() { "collection.txt".to_string() } else { item.filename.clone() };
        let format = FileFormat::from_path(std::path::Path::new(&name));
        if format == FileFormat::Ansi && !item.kind.eq_ignore_ascii_case("ansi") && !arena::has_sauce(bytes) {
            let text = arena::decode(bytes, item.kind.eq_ignore_ascii_case("cp437"));
            return self.finish_open(&self.file_for(item, &text), &name, FileFormat::Ansi);
        }
        // ANSI saved as .txt: an .ans name, so Save As keeps the colours instead of offering Amiga ASCII.
        let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        if item.kind.eq_ignore_ascii_case("ansi") && format == FileFormat::Ansi && ext != "ans" {
            let stem = name.rsplit_once('.').map(|(s, _)| s.to_string()).unwrap_or(name.clone());
            name = format!("{stem}.ans");
        }
        self.finish_open(bytes, &name, format);
    }

    fn open_text(self: &Rc<Self>, item: Item) {
        let id = item.id;
        let w = Rc::downgrade(self);
        background(
            move || get_json(&format!("/collys/{id}/text"), &[]),
            move |result| {
                let Some(t) = w.upgrade() else { return };
                t.st.borrow_mut().opening = false;
                t.update_buttons();
                match result {
                    Err(e) => t.set_status(&e),
                    Ok(json) => {
                        let text = json["data"]["text"].as_str().unwrap_or("").to_string();
                        if text.is_empty() {
                            return t.set_status("aSCIIaRENA has no text for this collection.");
                        }
                        let ext = item.filename.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
                        let name = if ext == "xb" || ext == "bin" { format!("{}.txt", item.filename) } else { item.filename.clone() };
                        t.finish_open(&t.file_for(&item, &text), &name, FileFormat::Ansi);
                    }
                }
            },
        );
    }

    fn finish_open(&self, bytes: &[u8], name: &str, format: FileFormat) {
        match format.read_bytes(bytes) {
            Ok(doc) => {
                self.window.close();
                app().open_unsaved(doc, name);
            }
            Err(e) => self.set_status(&format!("Couldn't open {name}: {e}")),
        }
    }

    /// Puts the selected logo in the drawing that was in front, below the cursor's line.
    fn insert_selected(&self) {
        let Some(item) = self.selected() else { return };
        let Some(editor) = self.st.borrow().editor.upgrade() else { return };
        if !self.st.borrow().logos || !self.can_open(&item) {
            return;
        }
        let doc = AnsiFormat::read(&self.file_for(&item, &item.text));
        self.window.close();
        editor.present();
        editor.insert_block(doc.trimmed_block(), "logo");
    }
}

// MARK: - Paste to aSCIIaRENA

const KEYRING_SERVICE: &str = "AmMoebius aSCIIaRENA";

fn keyring_password(handle: &str) -> Option<String> {
    keyring::Entry::new(KEYRING_SERVICE, handle).ok()?.get_password().ok()
}

fn keyring_save(handle: &str, password: &str) {
    if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, handle) {
        let _ = entry.set_password(password);
    }
}

fn keyring_delete(handle: &str) {
    if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, handle) {
        let _ = entry.delete_credential();
    }
}

/// Its own cookies, so the login stays with AmMoebius and ends when it quits.
fn paste_agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(new_agent)
}

/// The paste action's id (found again in the paste page if the site was rebuilt).
fn action_id() -> &'static Mutex<String> {
    static ID: OnceLock<Mutex<String>> = OnceLock::new();
    ID.get_or_init(|| Mutex::new(arena::KNOWN_ACTION_ID.to_string()))
}

/// A response's status and text, also for error statuses.
fn answer(result: Result<ureq::Response, ureq::Error>) -> Result<(u16, String), String> {
    let response = match result {
        Ok(r) => r,
        Err(ureq::Error::Status(_, r)) => r,
        Err(e) => return Err(describe(e)),
    };
    let status = response.status();
    Ok((status, response.into_string().unwrap_or_default()))
}

fn post_paste(body: &[u8]) -> Result<(u16, String), String> {
    let id = action_id().lock().map(|g| g.clone()).unwrap_or_else(|_| arena::KNOWN_ACTION_ID.to_string());
    answer(
        paste_agent()
            .post(&format!("{SITE}/paste"))
            .set("Content-Type", "text/plain;charset=UTF-8")
            .set("Accept", "text/x-component")
            .set("Origin", SITE)
            .set("Referer", &format!("{SITE}/paste"))
            .set("next-action", &id)
            .set("next-router-state-tree", arena::ROUTER_STATE_TREE)
            .send_bytes(body),
    )
}

/// The site's login form: a CSRF token, then the handle and password.
fn log_in(handle: &str, password: &str) -> Result<(), String> {
    let failed = || "Logging in to aSCIIaRENA didn't work.".to_string();
    let (_, csrf) = answer(paste_agent().get(&format!("{SITE}/api/auth/csrf")).call())?;
    let token = serde_json::from_str::<Value>(&csrf).ok().and_then(|v| v["csrfToken"].as_str().map(str::to_string)).ok_or_else(failed)?;
    let callback = format!("{SITE}/paste");
    let (_, reply) = answer(
        paste_agent()
            .post(&format!("{SITE}/api/auth/callback/credentials"))
            .set("Origin", SITE)
            // Answer with JSON instead of sending the browser to another page.
            .set("X-Auth-Return-Redirect", "1")
            .send_form(&[("csrfToken", &token), ("login", handle), ("password", password), ("rememberme", "1"), ("callbackUrl", &callback)]),
    )?;
    let url = serde_json::from_str::<Value>(&reply).ok().and_then(|v| v["url"].as_str().map(str::to_string)).unwrap_or_default();
    let wrong = "aSCIIaRENA didn't accept the handle and password.".to_string();
    if url.contains("error=") {
        return Err(wrong);
    }
    // Logged in when the session has a user.
    let (_, session) = answer(paste_agent().get(&format!("{SITE}/api/auth/session")).call())?;
    match serde_json::from_str::<Value>(&session) {
        Ok(Value::Object(o)) if o.contains_key("user") => Ok(()),
        _ => Err(wrong),
    }
}

/// Finds the paste action's new id in the paste page's scripts (after the site was rebuilt).
fn find_action() -> Result<(), String> {
    let (_, page) = answer(paste_agent().get(&format!("{SITE}/paste")).call())?;
    for path in arena::script_paths(&page) {
        let (_, script) = answer(paste_agent().get(&format!("{SITE}{path}")).call())?;
        if let Some(id) = arena::action_ids(&script).into_iter().next() {
            if let Ok(mut g) = action_id().lock() {
                *g = id;
            }
            return Ok(());
        }
    }
    Err("aSCIIaRENA's paste page has changed, and AmMoebius can't find how to paste there any more. Paste on the site instead.".into())
}

/// Pastes a request body (text, or an ANSI file); returns the link to the paste. Blocking: runs on a thread.
fn paste(body: &[u8], handle: &str, password: &str) -> Result<String, String> {
    let mut logged_in = false;
    let mut found_action = false;
    loop {
        let (status, reply) = post_paste(body)?;
        match arena::paste_outcome(status, &reply) {
            PasteOutcome::Pasted(id) => return Ok(arena::paste_link(&id)),
            PasteOutcome::PastedWithoutLink => {
                return Err("It was pasted, but aSCIIaRENA's answer had no link in it. You'll find it on the site.".into())
            }
            PasteOutcome::NeedsLogin => {
                if logged_in {
                    return Err("Logging in to aSCIIaRENA didn't work.".into());
                }
                log_in(handle, password)?;
                logged_in = true;
            }
            PasteOutcome::ActionMissing => {
                if found_action {
                    return Err("aSCIIaRENA's paste page has changed, and AmMoebius can't find how to paste there any more. Paste on the site instead.".into());
                }
                if !logged_in {
                    // The paste page (with its scripts) is only there when logged in.
                    log_in(handle, password)?;
                    logged_in = true;
                }
                find_action()?;
                found_action = true;
            }
            PasteOutcome::Failed(reason) => return Err(reason),
            PasteOutcome::Unknown => {
                return Err("aSCIIaRENA sent an answer AmMoebius doesn't understand. Check asciiarena.se/paste to see whether it was pasted.".into())
            }
        }
    }
}

/// File → Paste to aSCIIaRENA: the selection (or the whole drawing) on asciiarena.se/paste, as ANSI (with colours)
/// or as text, and a link to share it. Needs an aSCIIaRENA account; the password stays in the desktop keyring.
pub fn paste_dialog(ed: &Rc<Editor>) {
    let (block, text, doc) = {
        let doc = ed.doc().clone();
        let rect = ed.selection().unwrap_or(CellRect::new(0, 0, doc.columns as i64, doc.rows as i64));
        let block = doc.block(rect);
        let text = arena::paste_text(&block, doc.font.layout);
        (block, text, doc)
    };
    let has_selection = ed.selection().is_some();
    if text.trim().is_empty() && !arena::has_colours(&block) {
        dialogs::message(&ed.window, gtk::MessageType::Info, "Nothing to paste", if has_selection { "The selection is empty." } else { "The drawing is empty." });
        return;
    }
    let saved_handle = app().settings().arena_handle.clone();
    let saved_password = if saved_handle.is_empty() { None } else { keyring_password(&saved_handle) };

    let kind = gtk::DropDown::from_strings(&["ANSI (with colours)", "ASCII (text only)"]);
    kind.set_selected(if arena::has_colours(&block) { 0 } else { 1 });
    let handle = gtk::Entry::builder().text(saved_handle.as_str()).placeholder_text("Your aSCIIaRENA handle").activates_default(true).width_chars(24).build();
    let password = gtk::PasswordEntry::builder().activates_default(true).show_peek_icon(true).build();
    password.set_text(saved_password.as_deref().unwrap_or(""));
    let remember = gtk::CheckButton::with_label("Remember the password in the keyring");
    remember.set_active(saved_password.is_some());

    let dialog = gtk::Dialog::with_buttons(
        Some("Paste to aSCIIaRENA"),
        Some(&ed.window),
        gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
        &[("Cancel", gtk::ResponseType::Cancel), ("Paste", gtk::ResponseType::Ok)],
    );
    dialog.set_default_response(gtk::ResponseType::Ok);
    let grid = gtk::Grid::builder().row_spacing(8).column_spacing(10).margin_top(16).margin_bottom(12).margin_start(16).margin_end(16).build();
    let what = if has_selection { "The selection" } else { "The drawing" };
    let info = gtk::Label::builder()
        .label(format!("{what} goes to asciiarena.se/paste, and you get a link to share. You need an aSCIIaRENA account."))
        .wrap(true)
        .xalign(0.0)
        .max_width_chars(46)
        .build();
    info.add_css_class("dim-label");
    grid.attach(&info, 0, 0, 2, 1);
    for (row, (label, widget)) in [("Send as:", kind.upcast_ref::<gtk::Widget>()), ("Handle:", handle.upcast_ref()), ("Password:", password.upcast_ref())].iter().enumerate() {
        grid.attach(&gtk::Label::builder().label(*label).xalign(1.0).build(), 0, row as i32 + 1, 1, 1);
        widget.set_hexpand(true);
        grid.attach(*widget, 1, row as i32 + 1, 1, 1);
    }
    grid.attach(&remember, 1, 4, 1, 1);
    dialog.content_area().append(&grid);
    if saved_handle.is_empty() {
        handle.grab_focus();
    } else {
        password.grab_focus();
    }
    let w = Rc::downgrade(ed);
    dialog.connect_response(move |d, response| {
        d.destroy();
        let Some(ed) = w.upgrade() else { return };
        if response != gtk::ResponseType::Ok {
            return;
        }
        let name = handle.text().trim().to_string();
        let secret = password.text().to_string();
        if name.is_empty() || secret.is_empty() {
            dialogs::message(&ed.window, gtk::MessageType::Info, "Paste to aSCIIaRENA", "Fill in your aSCIIaRENA handle and password.");
            return;
        }
        app().update_settings(|s| s.arena_handle = name.clone());
        if remember.is_active() {
            keyring_save(&name, &secret);
        } else {
            keyring_delete(&name);
        }
        let body = if kind.selected() == 0 {
            let stem = ed.display_name();
            let stem = stem.rsplit_once('.').map(|(s, _)| s.to_string()).unwrap_or(stem);
            let mut filename: String = stem.chars().filter(|c| c.is_alphanumeric() || "._-! ".contains(*c)).take(60).collect();
            if filename.is_empty() || filename == "Untitled" {
                filename = "drawing".into();
            }
            arena::paste_ansi_body(&arena::ansi_file(&block, &doc, &SauceRecord::today()), &format!("{filename}.ans"))
        } else {
            arena::paste_text_body(&text)
        };
        let busy = dialogs::Connecting::new(Some(ed.window.upcast_ref()), "aSCIIaRENA");
        busy.set_text("Pasting to aSCIIaRENA\u{2026}");
        let w = Rc::downgrade(&ed);
        background(
            move || paste(&body, &name, &secret),
            move |result| {
                busy.close();
                let Some(ed) = w.upgrade() else { return };
                match result {
                    Ok(link) => show_link(&ed, &link),
                    Err(e) => ed.show_error("Couldn't paste to aSCIIaRENA", &e),
                }
            },
        );
    });
    dialog.present();
}

/// The link to the new paste, to copy or open.
fn show_link(ed: &Rc<Editor>, link: &str) {
    let dialog = gtk::Dialog::with_buttons(
        Some("Pasted to aSCIIaRENA"),
        Some(&ed.window),
        gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
        &[("Done", gtk::ResponseType::Close), ("Open in Browser", gtk::ResponseType::Apply), ("Copy Link", gtk::ResponseType::Ok)],
    );
    dialog.set_default_response(gtk::ResponseType::Ok);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
    for m in [&body] {
        m.set_margin_top(16);
        m.set_margin_bottom(12);
        m.set_margin_start(16);
        m.set_margin_end(16);
    }
    let info = gtk::Label::builder().label("Anyone with this link can see it:").xalign(0.0).build();
    let field = gtk::Entry::builder().text(link).editable(false).width_chars(44).build();
    body.append(&info);
    body.append(&field);
    dialog.content_area().append(&body);
    let link = link.to_string();
    let window = ed.window.clone();
    dialog.connect_response(move |d, response| {
        d.destroy();
        match response {
            gtk::ResponseType::Ok => window.clipboard().set_text(&link),
            gtk::ResponseType::Apply => gtk::show_uri(Some(&window), &link, gdk::CURRENT_TIME),
            _ => {}
        }
    });
    dialog.present();
}
