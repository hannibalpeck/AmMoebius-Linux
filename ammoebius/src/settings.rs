//! Settings kept between runs, in ~/.config/ammoebius/settings.json.

use serde_json::{json, Value};
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct Settings {
    /// Your SAUCE author and group: put in every new drawing, and your name on Moebius servers.
    pub author: String,
    pub group: String,
    pub server_host: String,
    pub server_port: u16,
    pub amiga_keyboard: bool,
    pub amiga_mode: bool,
    /// Your aSCIIaRENA handle, for Paste to aSCIIaRENA (the password is in the desktop keyring).
    pub arena_handle: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            author: String::new(),
            group: String::new(),
            server_host: String::new(),
            server_port: 8000,
            amiga_keyboard: true,
            amiga_mode: false,
            arena_handle: String::new(),
        }
    }
}

fn path() -> PathBuf {
    gtk::glib::user_config_dir().join("ammoebius").join("settings.json")
}

impl Settings {
    pub fn load() -> Settings {
        let mut s = Settings::default();
        let Ok(text) = std::fs::read_to_string(path()) else { return s };
        let Ok(v) = serde_json::from_str::<Value>(&text) else { return s };
        let string = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        if let Some(x) = string("author") {
            s.author = x;
        }
        if let Some(x) = string("group") {
            s.group = x;
        }
        if let Some(x) = string("server_host") {
            s.server_host = x;
        }
        if let Some(x) = v.get("server_port").and_then(Value::as_u64) {
            s.server_port = x.clamp(1, 65535) as u16;
        }
        if let Some(x) = v.get("amiga_keyboard").and_then(Value::as_bool) {
            s.amiga_keyboard = x;
        }
        if let Some(x) = v.get("amiga_mode").and_then(Value::as_bool) {
            s.amiga_mode = x;
        }
        if let Some(x) = string("arena_handle") {
            s.arena_handle = x;
        }
        s
    }

    pub fn save(&self) {
        let v = json!({
            "author": self.author,
            "group": self.group,
            "server_host": self.server_host,
            "server_port": self.server_port,
            "amiga_keyboard": self.amiga_keyboard,
            "amiga_mode": self.amiga_mode,
            "arena_handle": self.arena_handle,
        });
        let p = path();
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(p, serde_json::to_string_pretty(&v).unwrap_or_default());
    }

    /// The nickname to use on a server.
    pub fn nick(&self) -> String {
        if self.author.trim().is_empty() {
            "Anonymous".into()
        } else {
            self.author.trim().to_string()
        }
    }
}
