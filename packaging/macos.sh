#!/bin/bash
set -euo pipefail

cd "$(dirname "$0")/.."
version=$(cargo pkgid --locked -p statwisp)
version=${version##*#}
build=${version%%-*}
if [[ $version == *-* ]]; then
    case $version in
        *-alpha.*) stage_code=a ;;
        *-beta.*) stage_code=b ;;
        *-rc.*) stage_code="fc" ;;
        *) echo "Unsupported pre-release version: $version" >&2; exit 1 ;;
    esac
    sequence=${version##*.}
    if ! [[ $sequence =~ ^[1-9][0-9]{0,2}$ ]] || (( sequence > 255 )); then
        echo "Apple pre-release numbers must be between 1 and 255" >&2
        exit 1
    fi
    build="$build$stage_code$sequence"
fi
arch=$(uname -m)
identity=${STATWISP_MACOS_SIGN_IDENTITY:-}
profile=${STATWISP_MACOS_NOTARY_PROFILE:-}
bundle_id=${STATWISP_MACOS_BUNDLE_ID:-org.statwisp.StatWisp}
if [[ -n $identity && $identity != "Developer ID Application: "* ]] ||
   [[ -n $profile && -z $identity ]]; then
    echo "Set STATWISP_MACOS_SIGN_IDENTITY to the full Developer ID Application identity" >&2
    exit 1
fi
if [[ ! $bundle_id =~ ^[a-zA-Z0-9-]+(\.[a-zA-Z0-9-]+)+$ ]]; then
    echo "Invalid STATWISP_MACOS_BUNDLE_ID" >&2
    exit 1
fi
output=${STATWISP_DIST_DIR:-"$PWD/target/dist"}
mkdir -p "$output"
output=$(cd "$output" && pwd)
stage=$(mktemp -d "$output/.statwisp.XXXXXXXX")
previous="$stage/previous.app"
destination="$output/StatWisp.app"
published=false
cleanup() {
    if [[ $published == false && ( -e "$previous" || -L "$previous" ) ]]; then
        if [[ -e "$destination" || -L "$destination" ]] || ! mv "$previous" "$destination"; then
            echo "Previous StatWisp app retained at $previous" >&2
            return
        fi
    fi
    rm -rf "$stage"
}
trap cleanup EXIT

./packaging/build.sh
binary=target/release/statwisp
lipo "$binary" -verify_arch "$arch"
app="$stage/image/StatWisp.app"
contents="$app/Contents"
resources="$contents/Resources"
icons="$stage/StatWisp.iconset"
mkdir -p "$contents/MacOS" "$resources" "$icons"
install -m 755 "$binary" "$contents/MacOS/StatWisp"
install -m 644 LICENSE "$resources/LICENSE"

sips -s format png packaging/statwisp.svg --out "$stage/icon.png" >/dev/null
for size in 16 32 128 256 512; do
    sips -Z "$size" "$stage/icon.png" --out "$icons/icon_${size}x${size}.png" >/dev/null
    sips -Z "$((size * 2))" "$stage/icon.png" --out "$icons/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$resources/StatWisp.icns"

plist="$contents/Info.plist"
plutil -create xml1 "$plist"
plutil -insert CFBundleIdentifier -string "$bundle_id" "$plist"
plutil -insert CFBundleName -string StatWisp "$plist"
plutil -insert CFBundleExecutable -string StatWisp "$plist"
plutil -insert CFBundleIconFile -string StatWisp.icns "$plist"
plutil -insert CFBundlePackageType -string APPL "$plist"
plutil -insert CFBundleShortVersionString -string "${version%%-*}" "$plist"
plutil -insert CFBundleVersion -string "$build" "$plist"
plutil -insert LSApplicationCategoryType -string public.app-category.utilities "$plist"
plutil -insert NSHighResolutionCapable -bool true "$plist"
plutil -lint "$plist"

if [[ -n $identity ]]; then
    codesign --force --timestamp --options runtime --sign "$identity" "$app"
else
    codesign --force --sign - "$app"
fi
codesign --verify --strict --verbose "$app"
"$contents/MacOS/StatWisp" --help
ln -s /Applications "$stage/image/Applications"
dmg="StatWisp-$version-macos-$arch.dmg"
hdiutil create -quiet -volname StatWisp -srcfolder "$stage/image" -format UDZO "$stage/$dmg"
if [[ -n $identity ]]; then
    codesign --timestamp --sign "$identity" "$stage/$dmg"
    codesign --verify --strict "$stage/$dmg"
fi
if [[ -n $profile ]]; then
    xcrun notarytool submit "$stage/$dmg" --keychain-profile "$profile" --wait --output-format json > "$stage/submission.json"
    if [[ $(plutil -extract status raw -o - "$stage/submission.json") != Accepted ]]; then
        cat "$stage/submission.json" >&2
        exit 1
    fi
    xcrun stapler staple "$stage/$dmg"
    xcrun stapler validate "$stage/$dmg"
    codesign --verify --strict "$stage/$dmg"
fi
hdiutil verify -quiet "$stage/$dmg"
(
    mount="$stage/mounted"
    mkdir "$mount"
    hdiutil attach -quiet -readonly -nobrowse -mountpoint "$mount" "$stage/$dmg"
    trap 'hdiutil detach -quiet "$mount"' EXIT
    codesign --verify --strict "$mount/StatWisp.app"
    [[ $(plutil -extract CFBundleIdentifier raw -o - "$mount/StatWisp.app/Contents/Info.plist") == "$bundle_id" ]]
    binary="$mount/StatWisp.app/Contents/MacOS/StatWisp"
    "$binary" --help
    [[ $("$binary" --version) == "StatWisp $version" ]]
    [[ $("$binary" --update-source) == "${STATWISP_UPDATE_REPOSITORY:-disabled}" ]]
    [[ $("$binary" --update-public-key) == "${STATWISP_UPDATE_PUBLIC_KEY:-disabled}" ]]
)

(
    cd "$stage"
    shasum -a 256 "$dmg" | tee "$dmg.sha256"
)
mv "$stage/$dmg" "$stage/$dmg.sha256" "$output/"
if [[ -e "$destination" || -L "$destination" ]]; then
    mv "$destination" "$previous"
fi
mv "$app" "$destination"
published=true
