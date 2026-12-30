#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
source packaging/signing.sh
identity=-
if [[ -n "${OCE_SIGN_IDENTITY:-}" ]]; then
    identity=$(/usr/bin/security find-identity -v -p codesigning | select_identity "$OCE_SIGN_IDENTITY")
fi
if [[ -x "$PWD/.tools/cargo/bin/cargo" ]]; then
 export CARGO_HOME="$PWD/.tools/cargo" RUSTUP_HOME="$PWD/.tools/rustup" PATH="$PWD/.tools/cargo/bin:$PATH"
fi
cargo build --release --locked
mkdir -p dist .tools
dest=dist/OCE.app
work=$(mktemp -d "$PWD/dist/.build.XXXXXXXX")
app="$work/OCE.app"
cleanup() {
    if [[ -d "$work/old.app" && ! -e "$dest" ]]; then
        mv "$work/old.app" "$dest" || return 1
    fi
    rm -rf "$work"
}
trap cleanup EXIT
mkdir -p "$app/Contents/MacOS"
mkdir -p "$app/Contents/Resources"
cp assets/NotoSansSC-OFL.txt "$app/Contents/Resources/"
cp packaging/Info.plist "$app/Contents/"
icon=$(plutil -extract CFBundleIconFile raw "$app/Contents/Info.plist")
cp "assets/$icon" "$app/Contents/Resources/"
sips -g pixelWidth "$app/Contents/Resources/$icon" | grep -q 'pixelWidth: 1024'
cp target/release/oce "$app/Contents/MacOS/"
plutil -lint "$app/Contents/Info.plist"
/usr/bin/codesign --force --sign "$identity" "$app"
if [[ "$identity" == - ]]; then
    verify_local "$app"
else
    verify_oce "$app"
fi
if [[ -e "$dest" ]]; then verify_update "$dest" "$app"; fi
if [[ -e "$dest" ]]; then mv "$dest" "$work/old.app"; fi
mv "$app" "$dest"
file "$dest/Contents/MacOS/oce"
