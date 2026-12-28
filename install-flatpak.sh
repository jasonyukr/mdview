#!/bin/sh
# Builds mdview as a Flatpak and installs it for the current user; works on distributions without
# WebKitGTK 4.1 too. With --bundle it also writes a file to hand out into dist/.
# Needs flatpak and flatpak-builder. The first run downloads the GNOME SDK.
set -e
cd "$(dirname "$0")"
ID=io.github.jasonyukr.mdview
W=target/flatpak
mkdir -p "$W"
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak-builder --user --install --force-clean --install-deps-from=flathub \
  --state-dir="$W/state" --repo="$W/repo" "$W/build" "linux/flatpak/$ID.yml"
if [ "$1" = --bundle ]; then
  V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
  OUT=mdview-$V-linux-$(uname -m).flatpak
  mkdir -p dist
  flatpak build-bundle --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo "$W/repo" "dist/$OUT" "$ID"
  (cd dist && sha256sum "$OUT" > "$OUT.sha256")
  echo "Built dist/$OUT"
fi
echo "Installed. Start it from the applications menu, or with: flatpak run $ID"
