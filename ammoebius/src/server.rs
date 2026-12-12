//! A connection to a Moebius collaboration server (`node server.js --file=... --server_port=...`).
//!
//! A background thread does the WebSocket work: connecting, TCP keep-alive and a ping every 30 seconds (so
//! routers don't drop a quiet connection while you're in another app), reading and writing. Everything else
//! (the Moebius protocol, idle/away status) runs on the GTK main thread.

use gtk::glib;
use serde_json::{Map, Value};
use std::cell::{Cell, RefCell};
use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::rc::{Rc, Weak};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use textmode::protocol::{self, Action, Message};
use textmode::TextDocument;

#[derive(Clone, Debug)]
pub struct Address {
    pub host: String,
    pub port: u16,
    /// The drawing's name on the server; empty unless typed after a slash in the address (like Moebius).
    pub path: String,
    pub password: String,
    pub nick: String,
    pub group: String,
}

pub enum Event {
    /// The drawing, plus the rest of the server's welcome ("users", "chat_history").
    Connected(TextDocument, Map<String, Value>),
    Refused,
    Failed(String),
    Disconnected,
    Message(Message),
}

enum Outgoing {
    Text(String),
    Close,
}

enum Net {
    Open,
    Text(String),
    Failed(String),
    Closed,
}

pub struct Connection {
    pub address: RefCell<Address>,
    out: mpsc::Sender<Outgoing>,
    id: Cell<Option<i64>>,
    open: Cell<bool>,
    ready: Cell<bool>,
    finished: Cell<bool>,
    queued: RefCell<Vec<Message>>,
    on_event: RefCell<Option<Rc<dyn Fn(Event)>>>,
    on_waiting: RefCell<Option<Rc<dyn Fn()>>>,
    status: Cell<i64>,
    /// Bumped to cancel pending idle/away timers.
    activity: Cell<u64>,
}

impl Connection {
    pub fn display_name(&self) -> String {
        let a = self.address.borrow();
        if a.path.is_empty() {
            a.host.clone()
        } else {
            format!("{} \u{2014} {}", a.path, a.host)
        }
    }

    pub fn id(&self) -> Option<i64> {
        self.id.get()
    }

    pub fn is_ready(&self) -> bool {
        self.ready.get()
    }

    pub fn set_on_event(&self, f: impl Fn(Event) + 'static) {
        *self.on_event.borrow_mut() = Some(Rc::new(f));
    }

    pub fn set_on_waiting(&self, f: Option<Box<dyn Fn()>>) {
        *self.on_waiting.borrow_mut() = f.map(|b| Rc::from(b) as Rc<dyn Fn()>);
    }

    fn emit(&self, event: Event) {
        let handler = self.on_event.borrow().clone();
        if let Some(h) = handler {
            h(event);
        }
    }

    /// Connects in the background; the result arrives as an Event.
    pub fn start(address: Address) -> Rc<Connection> {
        let (out_tx, out_rx) = mpsc::channel();
        let (net_tx, net_rx) = async_channel::unbounded();
        let connection = Rc::new(Connection {
            address: RefCell::new(address.clone()),
            out: out_tx,
            id: Cell::new(None),
            open: Cell::new(false),
            ready: Cell::new(false),
            finished: Cell::new(false),
            queued: RefCell::new(Vec::new()),
            on_event: RefCell::new(None),
            on_waiting: RefCell::new(None),
            status: Cell::new(0),
            activity: Cell::new(0),
        });
        std::thread::spawn(move || run(address, out_rx, net_tx));

        let weak = Rc::downgrade(&connection);
        glib::spawn_future_local(async move {
            while let Ok(net) = net_rx.recv().await {
                let Some(c) = weak.upgrade() else { break };
                c.net_event(net);
            }
        });

        // 15 seconds to open the connection. After that there's no limit: a big drawing can take a while.
        let weak = Rc::downgrade(&connection);
        glib::timeout_add_local_once(Duration::from_secs(15), move || {
            if let Some(c) = weak.upgrade() {
                if !c.open.get() {
                    c.finish(Event::Failed("Couldn't open a connection within 15 seconds. Check the address and port.".into()));
                }
            }
        });
        connection
    }

    /// Close without reporting an event (the window was closed).
    pub fn disconnect(&self) {
        if self.finished.replace(true) {
            return;
        }
        let _ = self.out.send(Outgoing::Close);
    }

    pub fn send(self: &Rc<Self>, action: Action, data: Value) {
        if self.finished.get() {
            return;
        }
        let mut data = data;
        if let (Some(id), Some(obj)) = (self.id.get(), data.as_object_mut()) {
            obj.insert("id".into(), id.into());
        }
        let _ = self.out.send(Outgoing::Text(protocol::encode(action, data)));
        // Like Moebius: anything you do makes you active; idle after a minute, away after five.
        if self.ready.get() && action != Action::Connected && action != Action::Status {
            self.set_status(0);
            self.start_away_timers();
        }
    }

    fn set_status(&self, status: i64) {
        let Some(id) = self.id.get() else { return };
        if self.finished.get() || self.status.replace(status) == status {
            return;
        }
        let _ = self.out.send(Outgoing::Text(protocol::encode(Action::Status, serde_json::json!({"id": id, "status": status}))));
    }

    fn start_away_timers(self: &Rc<Self>) {
        let generation = self.activity.get() + 1;
        self.activity.set(generation);
        let weak: Weak<Connection> = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_secs(60), move || {
            let Some(c) = weak.upgrade() else { return };
            if c.activity.get() != generation {
                return;
            }
            c.set_status(1);
            let weak = Rc::downgrade(&c);
            glib::timeout_add_local_once(Duration::from_secs(240), move || {
                if let Some(c) = weak.upgrade() {
                    if c.activity.get() == generation {
                        c.set_status(2);
                    }
                }
            });
        });
    }

    fn net_event(self: &Rc<Self>, net: Net) {
        if self.finished.get() {
            return;
        }
        match net {
            Net::Open => {
                self.open.set(true);
                let waiting = self.on_waiting.borrow().clone();
                if let Some(f) = waiting {
                    f();
                }
                // The same as Moebius's Connection.open(). Without a nick the server treats us as a web viewer.
                let a = self.address.borrow().clone();
                self.send(Action::Connected, serde_json::json!({"nick": a.nick, "group": a.group, "pass": a.password}));
            }
            Net::Text(text) => self.handle(&text),
            Net::Failed(reason) => self.finish(Event::Failed(reason)),
            Net::Closed => {
                let event = if self.ready.get() {
                    Event::Disconnected
                } else {
                    Event::Failed("The server closed the connection. If it uses a path, type it after a slash in the address (host/path).".into())
                };
                self.finish(event);
            }
        }
    }

    fn handle(self: &Rc<Self>, text: &str) {
        let Some(message) = protocol::parse(text) else { return };
        if self.ready.get() {
            self.emit(Event::Message(message));
            return;
        }
        match message.action() {
            Some(Action::Connected) => {
                let doc = match message.data.get("doc").and_then(Value::as_object) {
                    Some(d) => protocol::document_from(d),
                    None => Err(textmode::Error::UnexpectedHeader("The server didn't send a drawing.".into())),
                };
                match doc {
                    Ok(doc) => {
                        self.id.set(message.int("id"));
                        self.ready.set(true);
                        self.start_away_timers();
                        self.emit(Event::Connected(doc, message.data.clone()));
                        // Messages that arrived before the drawing (Moebius queues these too).
                        let pending: Vec<Message> = self.queued.borrow_mut().drain(..).collect();
                        for m in pending {
                            if self.finished.get() {
                                break;
                            }
                            self.emit(Event::Message(m));
                        }
                    }
                    Err(e) => self.finish(Event::Failed(e.to_string())),
                }
            }
            Some(Action::Refused) => self.finish(Event::Refused),
            _ => self.queued.borrow_mut().push(message),
        }
    }

    fn finish(&self, event: Event) {
        if self.finished.replace(true) {
            return;
        }
        let _ = self.out.send(Outgoing::Close);
        self.emit(event);
    }
}

fn describe_io(e: &std::io::Error) -> String {
    match e.kind() {
        ErrorKind::ConnectionRefused => "Nothing is listening on that port. Is the server running, and is the port right?".into(),
        ErrorKind::TimedOut | ErrorKind::WouldBlock => "The server can't be reached. Check the address.".into(),
        _ => format!("{e}. Check the address and port."),
    }
}

/// The background thread.
fn run(address: Address, out_rx: mpsc::Receiver<Outgoing>, net: async_channel::Sender<Net>) {
    let fail = |reason: String| {
        let _ = net.send_blocking(Net::Failed(reason));
    };
    let addrs: Vec<_> = match (address.host.as_str(), address.port).to_socket_addrs() {
        Ok(a) => a.collect(),
        Err(_) => return fail("The server name couldn't be found. Check the address.".into()),
    };
    let mut stream = None;
    let mut last_error = None;
    for addr in &addrs {
        match TcpStream::connect_timeout(addr, Duration::from_secs(15)) {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(e) => last_error = Some(e),
        }
    }
    let Some(stream) = stream else {
        return fail(last_error.map_or("The server name couldn't be found.".into(), |e| describe_io(&e)));
    };
    // TCP keep-alive, like Chromium (MoebiusXBIN) uses.
    let keepalive = socket2::TcpKeepalive::new()
        .with_time(Duration::from_secs(30))
        .with_interval(Duration::from_secs(10))
        .with_retries(6);
    let _ = socket2::SockRef::from(&stream).set_tcp_keepalive(&keepalive);
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));

    let host = if address.host.contains(':') { format!("[{}]", address.host) } else { address.host.clone() };
    let url = format!("ws://{}:{}/{}", host, address.port, address.path);
    let mut config = tungstenite::protocol::WebSocketConfig::default();
    config.max_message_size = Some(256 << 20);
    config.max_frame_size = Some(256 << 20);
    let mut ws = match tungstenite::client::client_with_config(url.as_str(), stream, Some(config)) {
        Ok((ws, _)) => ws,
        Err(tungstenite::HandshakeError::Failure(e)) => {
            return fail(format!(
                "The server didn't accept the connection ({e}). If it uses a path, type it after a slash in the address (host/path)."
            ))
        }
        Err(tungstenite::HandshakeError::Interrupted(_)) => {
            return fail("The server didn't answer. Check the address and port.".into())
        }
    };
    if net.send_blocking(Net::Open).is_err() {
        return;
    }
    let _ = ws.get_mut().set_read_timeout(Some(Duration::from_millis(30)));
    let mut last_ping = Instant::now();
    loop {
        loop {
            match out_rx.try_recv() {
                Ok(Outgoing::Text(text)) => {
                    if ws.send(tungstenite::Message::Text(text)).is_err() {
                        let _ = net.send_blocking(Net::Closed);
                        return;
                    }
                }
                Ok(Outgoing::Close) | Err(mpsc::TryRecvError::Disconnected) => {
                    let _ = ws.close(None);
                    let _ = ws.flush();
                    return;
                }
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        if last_ping.elapsed() >= Duration::from_secs(30) {
            // The server answers pings by itself, so the connection is never silent.
            if ws.send(tungstenite::Message::Ping(Vec::new())).is_err() {
                let _ = net.send_blocking(Net::Closed);
                return;
            }
            last_ping = Instant::now();
        }
        match ws.read() {
            Ok(tungstenite::Message::Text(text)) => {
                if net.send_blocking(Net::Text(text)).is_err() {
                    return;
                }
            }
            Ok(tungstenite::Message::Close(_)) => {
                let _ = net.send_blocking(Net::Closed);
                return;
            }
            Ok(_) => {}
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => {
                let _ = net.send_blocking(Net::Closed);
                return;
            }
        }
    }
}
