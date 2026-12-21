#!/bin/bash
# Build and package a local ad-hoc signed ButtonWeave.app.
set -euo pipefail

export PATH="/opt/homebrew/bin:$PATH"
cd "$(dirname "$0")/.."

echo "==> cargo build --release"
cargo build --release

echo "==> build macOS app icon"
python3 scripts/build-icon.py

APP="dist/ButtonWeave.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "target/release/buttonweave" "$APP/Contents/MacOS/buttonweave"
cp "packaging/Info.plist" "$APP/Contents/Info.plist"
cp "icons/icon.icns" "$APP/Contents/Resources/icon.icns"

echo "==> ad-hoc codesign"
codesign --force --deep --sign - "$APP"
codesign --verify --deep --strict "$APP"

echo "==> Built: $(pwd)/$APP"
