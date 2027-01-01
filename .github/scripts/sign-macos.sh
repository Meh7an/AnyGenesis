#!/usr/bin/env bash
# Signs the macOS disk image with a Developer ID and has Apple notarize it. package-macos.yml's
# `sign` job runs the steps in this order, each a call of its own, so only `import` sees the
# certificate and only `notarize` the notary key:
#   sign-macos.sh import            the certificate, into a temporary keychain
#   sign-macos.sh unpack <dir>      the ad hoc image of the `package` job
#   sign-macos.sh sign              anygenesis, then the app around it
#   sign-macos.sh notarize app
#   sign-macos.sh pack              the stapled app, back in the image
#   sign-macos.sh forget            the keychain
#   sign-macos.sh notarize dmg
#   sign-macos.sh finish            the stapled image
#   sign-macos.sh check             all of it, the way a user's Mac would
# It runs only tools of macOS and Xcode. The files lie in $SIGN_DIR, the result in
# $SIGN_DIR/out.
#
# With SIGN_IDENTITY=- the steps `unpack`, `sign`, `pack` and `finish` run ad hoc and staple
# nothing, to try the repacking without a certificate. `check` never passes such an image.
set -euo pipefail

work=${SIGN_DIR:?names the folder to work in}
out=$work/out
app=$work/app/AnyGenesis.app
keychain=$work/signing.keychain-db

die() {
    echo "::error::$1" >&2
    exit 1
}

need() {
    local name
    for name in "$@"; do
        [[ -n ${!name:-} ]] || die "$name is not set; see Code signing in docs/RELEASE.md"
    done
}

is_ad_hoc() {
    [[ $SIGN_IDENTITY == - ]]
}

load_image() {
    dmg=$out/$(cat "$work/name")
}

# What only this team's Developer ID certificate meets.
requirement() {
    printf '%s' "anchor apple generic" \
        " and certificate 1[field.1.2.840.113635.100.6.2.6] exists" \
        " and certificate leaf[field.1.2.840.113635.100.6.1.13] exists" \
        " and certificate leaf[subject.OU] = \"$APPLE_TEAM_ID\""
}

sign() {
    local options=(--force --sign "$SIGN_IDENTITY")
    is_ad_hoc || options+=(--keychain "$keychain" --timestamp)
    codesign "${options[@]}" "$@"
}

staple() {
    is_ad_hoc && return
    xcrun stapler staple "$1"
}

import_certificate() {
    need MACOS_CERTIFICATE_P12 MACOS_CERTIFICATE_PASSWORD GITHUB_ENV
    local p12=$work/certificate.p12 password identities others
    umask 077
    mkdir -p "$work"
    password=$(uuidgen)
    trap 'rm -f "$work/certificate.p12"' EXIT
    base64 -D <<<"$MACOS_CERTIFICATE_P12" >"$p12"
    security create-keychain -p "$password" "$keychain"
    security set-keychain-settings -lut 21600 "$keychain"
    security unlock-keychain -p "$password" "$keychain"
    # For codesign alone, not for every program as `-A` would.
    security import "$p12" -P "$MACOS_CERTIFICATE_PASSWORD" -f pkcs12 -k "$keychain" \
        -T /usr/bin/codesign >/dev/null
    security set-key-partition-list -S apple-tool:,apple: -s -k "$password" "$keychain" \
        >/dev/null
    # codesign builds the certificate chain from the search list, which keeps its others.
    others=()
    while IFS= read -r line; do
        others+=("$line")
    done < <(security list-keychains -d user | sed -E 's/^ *"(.*)"$/\1/')
    # Spelled this way because bash 3.2 takes an empty array for an unset one.
    security list-keychains -d user -s "$keychain" ${others[@]+"${others[@]}"}
    identities=$(security find-identity -v -p codesigning "$keychain" |
        awk '/"Developer ID Application: / { print $2 }')
    [[ $(grep -c . <<<"$identities") == 1 ]] ||
        die "the .p12 must hold one valid Developer ID Application certificate with its key"
    echo "SIGN_IDENTITY=$identities" >>"$GITHUB_ENV"
}

# Also when `import` stopped halfway or never ran.
forget_certificate() {
    [[ ! -e $keychain ]] || security delete-keychain "$keychain"
}

unpack() {
    local images mount=$work/mount
    images=("$1"/AnyGenesis-*-macos-arm64.dmg)
    [[ ${#images[@]} == 1 && -f ${images[0]} ]] || die "$1 does not hold one disk image"
    mkdir -p "$work/app" "$out" "$mount"
    basename "${images[0]}" >"$work/name"
    cp "${images[0]}" "$work/unsigned.dmg"
    hdiutil attach "$work/unsigned.dmg" -readonly -nobrowse -noautoopen -mountpoint "$mount" \
        -quiet
    ditto "$mount/AnyGenesis.app" "$app"
    hdiutil detach "$mount" -quiet
}

# Inside out: the app's seal covers the program in it.
sign_app() {
    need SIGN_IDENTITY
    sign --options runtime --identifier tech.mehran.anygenesis.cli \
        "$app/Contents/MacOS/anygenesis"
    sign --options runtime "$app"
    codesign --verify --strict --deep "$app"
}

notarize() {
    need NOTARY_KEY NOTARY_KEY_ID NOTARY_ISSUER_ID
    load_image
    local file key=$work/notary.p8 result=$work/notary-$1.json id status
    case $1 in
        app)
            file=$work/notarize.zip
            ditto -c -k --keepParent "$app" "$file"
            ;;
        dmg) file=$dmg ;;
        *) die "notarize takes app or dmg, not $1" ;;
    esac
    umask 077
    trap 'rm -f "$work/notary.p8"' EXIT
    printf '%s\n' "$NOTARY_KEY" >"$key"
    local credentials=(--key "$key" --key-id "$NOTARY_KEY_ID" --issuer "$NOTARY_ISSUER_ID")
    # Its exit status does not say whether Apple accepted the file; the JSON does.
    xcrun notarytool submit "$file" "${credentials[@]}" --wait --timeout 45m \
        --output-format json >"$result" || true
    id=$(jq -r '.id // empty' "$result") || id=
    status=$(jq -r '.status // empty' "$result") || status=
    [[ -n $id ]] || die "the notary service took no submission of the $1: $(cat "$result")"
    echo "submission $id of the $1: ${status:-no status}"
    # It also lists warnings about a file that was accepted. There is none while Apple works.
    xcrun notarytool log "$id" "${credentials[@]}" || true
    [[ $status == Accepted ]] || die "Apple did not notarize the $1: ${status:-no status}"
}

# The image keeps the window the `package` job laid out: its app is swapped for the signed one
# in a writable copy, so dmgbuild never runs beside the certificate.
pack() {
    need SIGN_IDENTITY
    load_image
    local mount=$work/mount writable=$work/writable.dmg
    staple "$app"
    hdiutil convert "$work/unsigned.dmg" -format UDRW -o "$writable" -quiet
    # The image is cut to what it holds; the space this adds compresses to nothing.
    hdiutil resize -size 512m "$writable"
    hdiutil attach "$writable" -nobrowse -noautoopen -mountpoint "$mount" -quiet
    # macOS can drop or rewrite the window's layout once the app in it changes, so it goes back
    # last, and the finished image has to hold the same one.
    cp "$mount/.DS_Store" "$work/layout"
    mv "$mount/AnyGenesis.app" "$work/ad-hoc.app"
    ditto "$app" "$mount/AnyGenesis.app"
    cp "$work/layout" "$mount/.DS_Store"
    hdiutil detach "$mount" -quiet
    hdiutil convert "$writable" -format ULFO -o "$dmg" -quiet
    hdiutil attach "$dmg" -readonly -nobrowse -noautoopen -mountpoint "$mount" -quiet
    cmp "$work/layout" "$mount/.DS_Store" || die "the disk image lost its window layout"
    hdiutil detach "$mount" -quiet
    sign "$dmg"
}

finish() {
    need SIGN_IDENTITY
    load_image
    staple "$dmg"
}

# From the image, not from what it was made of.
check() {
    need APPLE_TEAM_ID
    load_image
    local mount=$work/mount signed=$work/mount/AnyGenesis.app file
    codesign --verify --strict -R="$(requirement)" "$dmg"
    xcrun stapler validate "$dmg"
    spctl --assess --type open --context context:primary-signature --verbose=2 "$dmg"
    hdiutil attach "$dmg" -readonly -nobrowse -noautoopen -mountpoint "$mount" -quiet
    codesign --verify --strict --deep "$signed"
    for file in "$signed" "$signed/Contents/MacOS/anygenesis"; do
        codesign --verify --strict -R="$(requirement)" "$file"
        codesign --verify --check-notarization -R="notarized" "$file"
    done
    xcrun stapler validate "$signed"
    spctl --assess --type execute --verbose=2 "$signed"
    "$signed/Contents/MacOS/anygenesis" --version
    [[ $(readlink "$mount/Applications") == /Applications ]]
    [[ -f $mount/.DS_Store ]]
    hdiutil detach "$mount" -quiet
    echo "$(basename "$dmg") is signed by $APPLE_TEAM_ID and notarized"
}

case ${1:-} in
    import) import_certificate ;;
    unpack) unpack "${2:?names the folder of the ad hoc image}" ;;
    sign) sign_app ;;
    notarize) notarize "${2:?is app or dmg}" ;;
    pack) pack ;;
    forget) forget_certificate ;;
    finish) finish ;;
    check) check ;;
    *) die "unknown step: ${1:-none}" ;;
esac
