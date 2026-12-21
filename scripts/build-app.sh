#!/bin/bash
# Build and package a local ad-hoc signed Logi Mouse.app.
set -euo pipefail

export PATH="/opt/homebrew/bin:$PATH"
cd "$(dirname "$0")/.."

echo "==> cargo build --release"
cargo build --release

APP="dist/Logi Mouse.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "target/release/logi-mouse" "$APP/Contents/MacOS/logi-mouse"
cp "packaging/Info.plist" "$APP/Contents/Info.plist"
cp "icons/icon.icns" "$APP/Contents/Resources/icon.icns"

echo "==> ad-hoc codesign"
codesign --force --deep --sign - "$APP"
codesign --verify --deep --strict "$APP"

echo "==> Built: $(pwd)/$APP"
