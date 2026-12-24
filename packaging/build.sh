#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
source packaging/signing.sh
pin=.tools/oce-signing-identity
requested=${OCE_SIGN_IDENTITY:-}
if [[ -z "$requested" && -e "$pin" ]]; then
    requested=$(cat "$pin")
    [[ -n "$requested" ]] || { echo "签名身份记录为空，请检查 $pin" >&2; exit 1; }
fi
identity=$(/usr/bin/security find-identity -v -p codesigning | select_identity "$requested")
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
verify_oce "$app"
if [[ -e "$dest" ]]; then verify_update "$dest" "$app"; fi
printf '%s\n' "$identity" > "$work/identity"
mv "$work/identity" "$pin"
if [[ -e "$dest" ]]; then mv "$dest" "$work/old.app"; fi
mv "$app" "$dest"
file "$dest/Contents/MacOS/oce"
