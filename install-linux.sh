#!/bin/sh
# Builds mdview and installs it for the current user.
set -e
cd "$(dirname "$0")"
cargo build --release
BIN="$HOME/.local/bin"
APPS="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
ICONS="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps"
mkdir -p "$BIN" "$APPS" "$ICONS"
install -m 644 assets/icon.svg "$ICONS/mdview.svg"
install -m 755 "${CARGO_TARGET_DIR:-target}/release/mdview" "$BIN/mdview"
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
