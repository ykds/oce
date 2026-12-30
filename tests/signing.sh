#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
source packaging/signing.sh

dev=1111111111111111111111111111111111111111
release=2222222222222222222222222222222222222222
one="  1) $dev \"Apple Development: Test (ABCDEFGHIJ)\""
two="  2) $release \"Developer ID Application: Test (ABCDEFGHIJ)\""
reject() {
    if select_identity "$1" <<< "$2" 2>/dev/null; then
        echo "意外接受了不可用或不明确的签名身份" >&2
        exit 1
    fi
}
reject "" "0 valid identities found"
reject "" "  1) $dev \"OCE Local\""
reject "" "$one
$two"
reject "$dev" "$two"
reject "-" "$one"
test "$(select_identity "" <<< "$one")" = "$dev"
test "$(select_identity "$release" <<< "$one
$two")" = "$release"

work=$(mktemp -d "${TMPDIR:-/tmp}/oce signing.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
cp /usr/bin/true "$work/test"
codesign --force --sign - --identifier local.oce.database "$work/test"
codesign --verify --strict "$work/test"
if verify_oce "$work/test" 2>/dev/null; then
    echo "临时签名不应通过正式打包校验" >&2
    exit 1
fi
verify_local "$work/test"
cp /usr/bin/true "$work/other"
codesign --force --sign - --identifier local.other "$work/other"
if verify_local "$work/other" 2>/dev/null; then
    echo "不应接受其他应用的临时签名" >&2
    exit 1
fi
verify_update "$work/test" /usr/bin/true
verify_update /usr/bin/true /usr/bin/true
if verify_update /usr/bin/true /usr/bin/false 2>/dev/null; then
    echo "不应接受签名要求不同的更新" >&2
    exit 1
fi
echo "临时签名、正式签名选择及更新身份校验测试通过"
