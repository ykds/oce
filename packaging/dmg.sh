#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
app="$PWD/dist/OCE.app"
icon="$app/Contents/Resources/OCE.icns"
codesign --verify --strict "$app"
test -s "$icon"

work=$(mktemp -d "$PWD/dist/.dmg.XXXXXXXX")
mount="$work/volume"
mounted=false
cleanup() {
    if $mounted; then
        hdiutil detach "$mount" || return 1
    fi
    rm -rf "$work"
}
trap cleanup EXIT
mkdir "$work/source" "$mount"
ditto "$app" "$work/source/OCE.app"
ln -s /Applications "$work/source/Applications"
cp "$icon" "$work/source/.VolumeIcon.icns"
hdiutil create -volname OCE -srcfolder "$work/source" -format UDRW "$work/base.dmg"
hdiutil attach -nobrowse -noautoopen -mountpoint "$mount" "$work/base.dmg"
mounted=true
SetFile -a C "$mount"
hdiutil detach "$mount"
mounted=false

image="$work/OCE.dmg"
hdiutil convert "$work/base.dmg" -format UDZO -o "$image"
hdiutil verify "$image"
hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "$mount" "$image"
mounted=true
GetFileInfo -a "$mount" | grep -q C
cmp "$icon" "$mount/.VolumeIcon.icns"
cmp "$app/Contents/MacOS/oce" "$mount/OCE.app/Contents/MacOS/oce"
codesign --verify --strict "$mount/OCE.app"
test "$(readlink "$mount/Applications")" = /Applications
hdiutil detach "$mount"
mounted=false

# Finder stores the file icon separately from the mounted volume icon.
osascript -l JavaScript - "$icon" "$image" <<'JS'
ObjC.import('AppKit')
function run(args) {
    const icon = $.NSImage.alloc.initWithContentsOfFile(args[0])
    if (!icon.isValid || !$.NSWorkspace.sharedWorkspace.setIconForFileOptions(icon, args[1], 0))
        throw Error('Unable to set DMG icon')
}
JS
GetFileInfo -a "$image" | grep -q C
xattr -p com.apple.ResourceFork "$image" >/dev/null
mv "$image" dist/OCE.dmg
