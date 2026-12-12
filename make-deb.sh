#!/bin/sh
# Builds a .deb for this machine's architecture (amd64, arm64...): ammoebius_<version>_<arch>.deb
# Needs: cargo, libgtk-4-dev, dpkg-deb. The package runs on Debian 12+, Ubuntu 22.04+ and similar.
set -e
cd "$(dirname "$0")"
cargo build --release
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
ARCH=$(dpkg --print-architecture)
ID=io.github.hannibalpeck.AmMoebius
ROOT=$(mktemp -d)
chmod 755 "$ROOT"
install -Dm755 target/release/ammoebius "$ROOT/usr/bin/ammoebius"
install -Dm644 packaging/$ID.desktop "$ROOT/usr/share/applications/$ID.desktop"
install -Dm644 assets/AppIcon.png "$ROOT/usr/share/icons/hicolor/1024x1024/apps/$ID.png"
install -Dm644 LICENSE-Moebius.txt "$ROOT/usr/share/doc/ammoebius/copyright"
mkdir -p "$ROOT/DEBIAN"
SIZE=$(du -sk "$ROOT/usr" | cut -f1)
cat > "$ROOT/DEBIAN/control" <<CONTROL
Package: ammoebius
Version: $VERSION
Architecture: $ARCH
Maintainer: hannibalpeck <hannibalpeck@users.noreply.github.com>
Installed-Size: $SIZE
Depends: libgtk-4-1 (>= 4.6), libc6 (>= 2.34)
Section: graphics
Priority: optional
Homepage: https://github.com/hannibalpeck/AmMoebius
Description: ANSI, XBin and Amiga ASCII editor
 AmMoebius is the Amiga edition of MoebiusXBIN: draw ANSI, XBin and BIN art,
 export Amiga ASCII, type with the Amiga keymap, and draw together on
 Moebius collaboration servers with chat.
CONTROL
dpkg-deb --root-owner-group --build "$ROOT" "ammoebius_${VERSION}_${ARCH}.deb"
rm -rf "$ROOT"
