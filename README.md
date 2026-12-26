# AmMoebius for Linux

The Linux version of [AmMoebius](https://github.com/hannibalpeck/AmMoebius), written in Rust with GTK4: an ANSI,
XBin and Amiga ASCII editor, the Amiga edition of MoebiusXBIN. Same features and file handling as the Mac app,
with Linux keyboard conventions.

- `textmode/`: the core (ANSI, XBin, BIN, SAUCE, fonts, rendering, Amiga ASCII, clipboard blocks, the Moebius
  server protocol). A port of the Mac app's Swift TextModeKit, tested against the same Moebius-made fixtures
  (`textmode/tests/fixtures`), including byte-for-byte file writing.
- `ammoebius/`: the GTK4 app.

## Screenshots

The drawings are Divine Stylers collections from [aSCIIaRENA](https://asciiarena.se): "Nova" by ne7 and
"SYNTAX CYBER DISCO COOL" by Goto80.

![Two drawings open, with the Tools window](screenshots/linux-editor.png)

![Open from aSCIIaRENA: Divine Stylers collections, newest first](screenshots/linux-arena.png)

![Amiga Mode: black text on Workbench blue](screenshots/linux-amiga-mode.png)

![Paste to aSCIIaRENA](screenshots/linux-paste.png)

## Install

Downloads (x86-64, needs GTK 4.6 or newer):

- [ammoebius_0.1.0_amd64.deb](download/ammoebius_0.1.0_amd64.deb?raw=1): package for Debian 12+, Ubuntu 22.04+
  and similar. Install with `sudo apt install ./ammoebius_0.1.0_amd64.deb`.
- [ammoebius-linux-x86_64.tar.gz](download/ammoebius-linux-x86_64.tar.gz?raw=1): the program on its own, for
  other distributions. Unpack with `tar xzf ammoebius-linux-x86_64.tar.gz` and run `./ammoebius`.

Build it yourself (any distribution with GTK 4.6 or newer):

    # Debian/Ubuntu: sudo apt install build-essential pkg-config libgtk-4-dev
    # Fedora:        sudo dnf install gcc pkgconf gtk4-devel
    # Rust:          https://rustup.rs
    ./install.sh               # builds and installs into ~/.local (menu entry and icon included)
    ./install.sh --uninstall
    ./make-deb.sh              # or build a .deb for this machine (amd64, arm64...)

Or just run it from here: `cargo run --release`. Tests: `cargo test`.

## Using it

Everything from the Mac version is here; the shortcuts use Ctrl where the Mac uses ⌘.

| | |
|---|---|
| File | New Ctrl+N, New file_id (45×10) Ctrl+Alt+N, Open Ctrl+O, Connect to Server Ctrl+Shift+K, Import File Below Cursor Ctrl+Shift+I, Save Ctrl+S, Open from aSCIIaRENA Ctrl+Shift+O, Paste to aSCIIaRENA, Save As Ctrl+Shift+S (with a Format choice: PC ANSI, Amiga ANSI, XBin, Binary Text, Amiga ASCII, PNG image), Save Without SAUCE |
| Edit | Undo Ctrl+Z, Redo Ctrl+Shift+Z, Cut/Copy/Paste Ctrl+X/C/V, Select All Ctrl+A, Insert Mode Ctrl+Alt+I (or the Insert key), Insert Row Ctrl+↑, Delete Row Ctrl+↓, Center Ctrl+E (the selected block, or the cursor's line), Amiga Keyboard, Settings Ctrl+, |
| Canvas | Font, Ice Colours, Canvas Size Ctrl+Alt+R, SAUCE Info Ctrl+I |
| View | Amiga Mode (black text on Workbench 3.1 blue, whatever the colours), Zoom In/Out Ctrl+= / Ctrl+-, Actual Size Ctrl+0 |
| Window | Tools Ctrl+Alt+T (opens at every start), Chat Ctrl+Shift+C |

- **Amiga Keyboard** (on by default): the **right Alt key (AltGr)** is the Amiga's Alt key. Right Alt + key types the
  Amiga USA keymap's Alt character (A æ, S ß, O ø, L £...; with Shift: Æ § Ø...); right Alt with F G H J K are the
  dead keys ´ ` ^ ~ ¨. Keys are taken by position, whatever keyboard layout you use. Left Alt and Ctrl work as usual.
- **Selecting**: drag with the mouse, Shift+arrows or Shift-click; Esc clears. Blocks copied in AmMoebius keep their
  colours (also between the Linux and Mac versions' format); other apps get plain text.
- **Insert mode**: typing pushes the rest of the line right; Delete and Backspace pull it back.
- **Bold, italic, underline**: the B / I / U buttons in the Tools window. They apply to what you type next, and to
  the selection if there is one. Drawn like the Amiga console draws them. Only ANSI files keep them: Amiga ANSI keeps
  all three; PC ANSI saves bold as the bright colour. Not used on a server.
- **Dead keys**: a desktop dead key or right Alt with F–K shows its accent in the cursor cell (yellow) until you type
  the letter; Backspace cancels it.
- **PNG**: the PNG image choice in Save As saves a picture of the whole drawing as shown, one pixel per font pixel.
- **Open from aSCIIaRENA** (File, Ctrl+Shift+O): search [asciiarena.se](https://asciiarena.se) by title, artist or crew,
  with a year filter and sorting (top rated, most viewed, most downloaded, title, artist, crew, year); clicking the Title,
  Artist, Crew or Year heading sorts by it, clicking it again turns the order round (artist, crew and year are sorted here, on up to 1,000 results). Collections
  open as their original files (ANSI colours, CP437, SAUCE); plain text without SAUCE gets its width and title, artist and
  crew. Archives (LhA, zip) can't be opened.
- **Paste to aSCIIaRENA** (File): the selection or drawing on asciiarena.se/paste, as ANSI (with colours) or text, with a
  link to share. Needs an aSCIIaRENA account; the password can be kept in the desktop keyring (GNOME Keyring, KWallet...).
- **Long drawings**: the canvas draws only the visible part, so drawings of any length show (GTK can't draw a widget
  taller than about 32,000 pixels).
- **F1–F12** type the Moebius block characters.
- **Colour bar**: click = foreground, right-click (or Ctrl-click) = background.
- **Servers**: address, port and password, as in MoebiusXBIN (`host:port/path` works too). Your name and group are
  the author and group in Settings. A chat window opens with the drawing; other people's cursors show with their
  names. The connection is kept alive in the background (TCP keep-alive, with the same timing as MoebiusXBIN); if it's lost anyway, the window
  offers to reconnect.
- **Settings** are kept in `~/.config/ammoebius/settings.json`.
- **About text**: `ammoebius/src/about.rs`.

## License

Apache 2.0, like Moebius and MoebiusXBIN (`LICENSE-Moebius.txt`). Based on Moebius by Andy Herbert and MoebiusXBIN
by Heikki Lotvonen.
