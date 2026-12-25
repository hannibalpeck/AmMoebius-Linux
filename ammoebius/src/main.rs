//! AmMoebius for Linux: an ANSI, XBin and Amiga ASCII editor (GTK4).

mod about;
mod amiga_keys;
mod app;
mod arena;
mod chat;
mod dialogs;
mod editor;
mod server;
mod settings;
mod tools;

fn main() -> gtk::glib::ExitCode {
    app::run()
}
