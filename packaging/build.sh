#!/bin/bash
set -eu
cd "$(dirname "$0")/.."
if [[ -x "$PWD/.tools/cargo/bin/cargo" ]]; then
 export CARGO_HOME="$PWD/.tools/cargo" RUSTUP_HOME="$PWD/.tools/rustup" PATH="$PWD/.tools/cargo/bin:$PATH"
fi
cargo build --release --locked
app=dist/OCE.app
mkdir -p "$app/Contents/MacOS"
mkdir -p "$app/Contents/Resources"
cp assets/NotoSansSC-OFL.txt "$app/Contents/Resources/"
cp packaging/Info.plist "$app/Contents/"
icon=$(plutil -extract CFBundleIconFile raw "$app/Contents/Info.plist")
cp "assets/$icon" "$app/Contents/Resources/"
sips -g pixelWidth "$app/Contents/Resources/$icon" | grep -q 'pixelWidth: 1024'
cp target/release/oce "$app/Contents/MacOS/"
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
# Refresh the bundle timestamp when rebuilding in place for Finder.
touch "$app"
file "$app/Contents/MacOS/oce"
