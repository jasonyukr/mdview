#!/bin/sh
# Builds mdview.app next to this script.
set -e
cd "$(dirname "$0")"
cargo build --release
A=mdview.app/Contents
mkdir -p $A/MacOS
cp target/release/mdview $A/MacOS/mdview
cat > $A/Info.plist <<'P'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>mdview</string>
<key>CFBundleIdentifier</key><string>local.mdview</string>
<key>CFBundleExecutable</key><string>mdview</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>0.1.0</string>
<key>NSHighResolutionCapable</key><true/>
<key>LSMinimumSystemVersion</key><string>14.4</string>
<key>CFBundleDocumentTypes</key><array><dict>
<key>CFBundleTypeName</key><string>Markdown</string>
<key>CFBundleTypeRole</key><string>Viewer</string>
<key>LSHandlerRank</key><string>Alternate</string>
<key>LSItemContentTypes</key><array><string>net.daringfireball.markdown</string><string>public.folder</string></array>
</dict></array>
</dict></plist>
P
codesign --force -s - mdview.app
echo "Built $(pwd)/mdview.app"
