#!/bin/sh
# Builds mdview.app, installs it into /Applications and registers it for Markdown files.
set -e
cd "$(dirname "$0")"
./bundle.sh
rm -rf /Applications/mdview.app
ditto mdview.app /Applications/mdview.app
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f /Applications/mdview.app
# Keep the build copy out of "Open With", so mdview is listed once.
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -u "$PWD/mdview.app" 2>/dev/null || true
echo "Installed /Applications/mdview.app"
