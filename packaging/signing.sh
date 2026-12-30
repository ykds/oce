# Shared by the macOS application and disk image builds.
select_identity() {
    local requested="$1" candidates
    candidates=$(awk '$1 ~ /^[0-9]+\)$/ && length($2) == 40 && $2 ~ /^[[:xdigit:]]+$/ && /"(Apple Development|Developer ID Application): / {print toupper($2)}' | sort -u)
    if [[ -n "$requested" ]]; then
        requested=$(printf '%s' "$requested" | tr '[:lower:]' '[:upper:]')
        if [[ ! "$requested" =~ ^[0-9A-F]{40}$ ]] || ! grep -Fxq "$requested" <<< "$candidates"; then
            echo "指定的 OCE 签名身份不可用，请核对证书、私钥及有效期。" >&2
            return 1
        fi
        printf '%s\n' "$requested"
    elif [[ -z "$candidates" ]]; then
        echo "未找到 Apple Development 或 Developer ID Application 签名身份，请先在钥匙串中安装证书和配套私钥。" >&2
        return 1
    elif [[ "$candidates" == *$'\n'* ]]; then
        echo "存在多个签名身份，请用 OCE_SIGN_IDENTITY 指定证书的 40 位指纹。" >&2
        return 1
    else
        printf '%s\n' "$candidates"
    fi
}

verify_local() {
    /usr/bin/codesign --verify --strict -R='identifier "local.oce.database"' "$1" || return 1
    /usr/bin/codesign -dv "$1" 2>&1 | grep -Fx 'Signature=adhoc' >/dev/null
}

verify_oce() {
    local requirement='identifier "local.oce.database" and anchor apple generic and ((certificate 1[field.1.2.840.113635.100.6.2.6] exists and certificate leaf[field.1.2.840.113635.100.6.1.13] exists) or (certificate 1[field.1.2.840.113635.100.6.2.1] exists and certificate leaf[field.1.2.840.113635.100.6.1.12] exists))'
    /usr/bin/codesign --verify --strict -R="$requirement" "$1" || return 1
    /usr/bin/codesign -dv "$1" 2>&1 | grep -Eq '^TeamIdentifier=[A-Z0-9]{10}$' || {
        echo "缺少有效的 Apple 团队标识。" >&2
        return 1
    }
}

# A signed update must satisfy the previous app's designated requirement.
# A first upgrade from ad-hoc signing necessarily changes that requirement.
verify_update() {
    local previous requirement
    /usr/bin/codesign --verify --strict "$1" || return 1
    previous=$(/usr/bin/codesign -dv "$1" 2>&1) || return 1
    if grep -Fxq 'Signature=adhoc' <<< "$previous"; then return 0; fi
    requirement=$(/usr/bin/codesign -dr - "$1" 2>&1 | sed -En 's/^(# )?designated => //p') || return 1
    if [[ -z "$requirement" ]]; then
        echo "无法读取旧包签名要求。" >&2
        return 1
    fi
    /usr/bin/codesign --verify --strict -R="$requirement" "$2"
}
