#!/bin/sh
# Installs mdview for the current user: the binary next to this script, or else a fresh build.
set -e
cd "$(dirname "$0")"
SRC=./mdview
if [ ! -x "$SRC" ]; then
  cargo build --release
  SRC="${CARGO_TARGET_DIR:-target}/release/mdview"
fi
BIN="$HOME/.local/bin"
APPS="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
ICONS="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps"
mkdir -p "$BIN" "$APPS" "$ICONS"
install -m 644 assets/icon.svg "$ICONS/mdview.svg"
install -m 755 "$SRC" "$BIN/mdview"
cat > "$APPS/mdview.desktop" <<D
[Desktop Entry]
Type=Application
Name=mdview
Comment=Fast viewer for Obsidian vaults
Exec="$BIN/mdview" %f
Icon=mdview
Terminal=false
Categories=Office;Viewer;
MimeType=text/markdown;inode/directory;
D
command -v update-desktop-database >/dev/null && update-desktop-database "$APPS" || true
echo "Installed $BIN/mdview"
