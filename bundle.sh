#!/bin/sh
# Builds mdview.app next to this script.
set -e
cd "$(dirname "$0")"
cargo build --release
A=mdview.app/Contents
mkdir -p $A/MacOS $A/Resources
cp assets/icon.icns assets/document.icns $A/Resources/
cp LICENSE assets/LICENSE-*.txt $A/Resources/
cp target/release/mdview $A/MacOS/mdview
cat > $A/Info.plist <<'P'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>mdview</string>
<key>CFBundleIdentifier</key><string>local.mdview</string>
<key>CFBundleExecutable</key><string>mdview</string>
<key>CFBundleIconFile</key><string>icon</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>VERSION</string>
<key>CFBundleVersion</key><string>VERSION</string>
<key>NSHighResolutionCapable</key><true/>
<key>LSMinimumSystemVersion</key><string>14.4</string>
<key>CFBundleDocumentTypes</key><array><dict>
<key>CFBundleTypeName</key><string>Markdown</string>
<key>CFBundleTypeIconFile</key><string>document</string>
<key>CFBundleTypeRole</key><string>Viewer</string>
<key>LSHandlerRank</key><string>Alternate</string>
<key>LSItemContentTypes</key><array><string>net.daringfireball.markdown</string></array>
</dict><dict>
<key>CFBundleTypeName</key><string>Folder</string>
<key>CFBundleTypeRole</key><string>Viewer</string>
<key>LSHandlerRank</key><string>Alternate</string>
<key>LSItemContentTypes</key><array><string>public.folder</string></array>
</dict></array>
<key>UTImportedTypeDeclarations</key><array><dict>
<key>UTTypeIdentifier</key><string>net.daringfireball.markdown</string>
<key>UTTypeDescription</key><string>Markdown document</string>
<key>UTTypeConformsTo</key><array><string>public.plain-text</string></array>
<key>UTTypeTagSpecification</key><dict><key>public.filename-extension</key><array><string>md</string><string>markdown</string></array></dict>
</dict></array>
</dict></plist>
P
sed -i '' "s/VERSION/$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)/" $A/Info.plist
# MDVIEW_SIGN_ID: a "Developer ID Application: …" identity; without one the app only runs trusted here.
if [ -n "$MDVIEW_SIGN_ID" ]; then
  codesign --force --options runtime --timestamp -s "$MDVIEW_SIGN_ID" mdview.app
else
  codesign --force -s - mdview.app
fi
echo "Built $(pwd)/mdview.app"
