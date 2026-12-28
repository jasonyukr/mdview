#!/bin/sh
# Builds the file to hand out for this system into dist/.
# macOS: set MDVIEW_SIGN_ID (see bundle.sh) and MDVIEW_NOTARY_PROFILE, the name given to
# `xcrun notarytool store-credentials`, to get an app that opens on other Macs without a warning.
set -e
cd "$(dirname "$0")"
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
ARCH=$(uname -m)
mkdir -p dist
if [ "$(uname)" = Darwin ]; then
  ./bundle.sh
  OUT=mdview-$V-macos-$ARCH.zip
  rm -f "dist/$OUT"
  ditto -c -k --keepParent mdview.app "dist/$OUT"
  if [ -n "$MDVIEW_SIGN_ID" ] && [ -n "$MDVIEW_NOTARY_PROFILE" ]; then
    xcrun notarytool submit "dist/$OUT" --keychain-profile "$MDVIEW_NOTARY_PROFILE" --wait
    xcrun stapler staple mdview.app
    rm "dist/$OUT"
    ditto -c -k --keepParent mdview.app "dist/$OUT"
  fi
else
  cargo build --release
  D=mdview-$V-linux-$ARCH OUT=mdview-$V-linux-$ARCH.tar.gz
  rm -rf "dist/$D"
  mkdir -p "dist/$D/assets"
  cp "${CARGO_TARGET_DIR:-target}/release/mdview" install-linux.sh README.md LICENSE "dist/$D/"
  cp assets/icon.svg assets/LICENSE-*.txt "dist/$D/assets/"
  tar -C dist -czf "dist/$OUT" "$D"
  rm -r "dist/$D"
fi
cd dist
if command -v sha256sum >/dev/null; then sha256sum "$OUT"; else shasum -a 256 "$OUT"; fi > "$OUT.sha256"
echo "Built dist/$OUT"
