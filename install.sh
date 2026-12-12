#!/bin/sh
# Builds AmMoebius and installs it for the current user (~/.local), or system-wide with PREFIX=/usr/local (sudo).
#   ./install.sh                     install to ~/.local
#   sudo PREFIX=/usr/local ./install.sh
#   ./install.sh --uninstall
set -e
cd "$(dirname "$0")"
PREFIX="${PREFIX:-$HOME/.local}"
ID=io.github.hannibalpeck.AmMoebius

if [ "$1" = "--uninstall" ]; then
    rm -f "$PREFIX/bin/ammoebius" "$PREFIX/share/applications/$ID.desktop" \
          "$PREFIX/share/icons/hicolor/256x256/apps/$ID.png"
    echo "AmMoebius removed from $PREFIX."
    exit 0
fi

if [ ! -x target/release/ammoebius ] || [ -n "$(find ammoebius textmode -newer target/release/ammoebius -name '*.rs' 2>/dev/null | head -1)" ]; then
    cargo build --release
fi
install -Dm755 target/release/ammoebius "$PREFIX/bin/ammoebius"
install -Dm644 packaging/$ID.desktop "$PREFIX/share/applications/$ID.desktop"
python3 - "$PREFIX" "$ID" <<'PY' 2>/dev/null || install -Dm644 assets/AppIcon.png "$PREFIX/share/icons/hicolor/256x256/apps/$ID.png"
import sys, shutil, os
prefix, ident = sys.argv[1], sys.argv[2]
d = os.path.join(prefix, "share/icons/hicolor/256x256/apps")
os.makedirs(d, exist_ok=True)
try:
    from PIL import Image
    Image.open("assets/AppIcon.png").resize((256, 256), Image.LANCZOS).save(os.path.join(d, ident + ".png"))
except ImportError:
    shutil.copy("assets/AppIcon.png", os.path.join(d, ident + ".png"))
PY
command -v update-desktop-database >/dev/null && update-desktop-database "$PREFIX/share/applications" 2>/dev/null || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q "$PREFIX/share/icons/hicolor" 2>/dev/null || true
echo "AmMoebius installed in $PREFIX/bin. It's in your applications menu; or run: ammoebius"
case ":$PATH:" in *":$PREFIX/bin:"*) ;; *) echo "Note: $PREFIX/bin isn't in your PATH." ;; esac
