#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
source packaging/signing.sh
app="$PWD/dist/OCE.app"
icon="$app/Contents/Resources/OCE.icns"
verify=verify_oce
if verify_local "$app" 2>/dev/null; then verify=verify_local; fi
"$verify" "$app"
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
"$verify" "$mount/OCE.app"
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
# Preserve an existing architecture-specific hard link without creating a second image.
alias_path="dist/OCE-macOS-$(lipo -archs "$app/Contents/MacOS/oce").dmg"
if [[ "$alias_path" -ef dist/OCE.dmg ]]; then
    ln "$image" "$work/alias.dmg"
    mv "$work/alias.dmg" "$alias_path"
fi
mv "$image" dist/OCE.dmg
