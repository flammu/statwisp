#!/bin/bash
set -euo pipefail

cd "$(dirname "$0")/.."
version=$(cargo pkgid --locked -p statwisp)
version=${version##*#}
[[ $(dpkg --print-architecture) == amd64 ]]
output=${STATWISP_DIST_DIR:-"$PWD/target/dist"}
mkdir -p "$output"
output=$(cd "$output" && pwd)
stage=$(mktemp -d "$output/.statwisp.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT

# Older dynamic loaders cannot process packed relative relocations.
link_args=()
libc=$(getconf GNU_LIBC_VERSION 2>/dev/null || true)
if [[ $libc == "glibc "* ]] && dpkg --compare-versions "${libc#glibc }" ge 2.36 &&
    printf 'int main(void) { return 0; }\n' | cc -x c - -Wl,--fatal-warnings,-z,pack-relative-relocs -o "$stage/link-check"; then
    link_args=(-C "link-arg=-Wl,-z,pack-relative-relocs")
fi
./packaging/build.sh "${link_args[@]}"

name="StatWisp-$version-linux-x86_64"
root="$stage/$name"
install -Dm755 target/release/statwisp "$root/usr/bin/statwisp"
strip --strip-unneeded "$root/usr/bin/statwisp"
if (( ${#link_args[@]} )); then
    readelf -d "$root/usr/bin/statwisp" | grep -F '(RELR)'
fi
install -Dm644 LICENSE "$root/usr/share/doc/statwisp/copyright"
printf '\nSinge (singe-core, singe-loader, singe-nvml, singe-nvml-sys)\nCopyright 2026 Tin Rabzelj\n' >> "$root/usr/share/doc/statwisp/copyright"
cat /usr/share/common-licenses/Apache-2.0 >> "$root/usr/share/doc/statwisp/copyright"
install -Dm644 packaging/statwisp.desktop "$root/usr/share/applications/statwisp.desktop"
install -Dm644 packaging/statwisp.svg "$root/usr/share/icons/hicolor/scalable/apps/statwisp.svg"
desktop-file-validate "$root/usr/share/applications/statwisp.desktop"
tar --owner=0 --group=0 --numeric-owner -C "$stage" -cf - "$name" |
    cargo run --locked --release -p statwisp-archive --target-dir target -- gzip "$stage/$name.tar.gz"
mkdir "$stage/portable"
tar -C "$stage/portable" -xzf "$stage/$name.tar.gz"
portable="$stage/portable/$name/usr/bin/statwisp"
"$portable" --help
[[ $("$portable" --version) == "StatWisp $version" ]]
[[ $("$portable" --update-source) == "${STATWISP_UPDATE_REPOSITORY:-disabled}" ]]
[[ $("$portable" --update-public-key) == "${STATWISP_UPDATE_PUBLIC_KEY:-disabled}" ]]

mkdir "$root/DEBIAN" "$stage/debian"
touch "$stage/debian/control"
deps=$(cd "$stage" && dpkg-shlibdeps -O "$root/usr/bin/statwisp")
[[ $deps == shlibs:Depends=* ]]
maintainer=${STATWISP_DEB_MAINTAINER:-"StatWisp maintainers <statwisp@localhost.invalid>"}
if [[ $maintainer == *$'\n'* || $maintainer == *$'\r'* ]]; then
    echo "Invalid Debian maintainer field" >&2
    exit 1
fi
cat > "$root/DEBIAN/control" <<CONTROL
Package: statwisp
Version: ${version/-/\~}
Architecture: amd64
Maintainer: $maintainer
Section: utils
Priority: optional
Depends: ${STATWISP_UPDATE_REPOSITORY:+curl, }${deps#shlibs:Depends=}, libwayland-client0, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxrandr2, libxcb1
Description: Desktop system monitor with a floating overlay and tray controls
CONTROL
if [[ -n ${STATWISP_UPDATE_REPOSITORY:-} ]]; then
    printf 'Homepage: https://github.com/%s\n' "$STATWISP_UPDATE_REPOSITORY" >> "$root/DEBIAN/control"
    if [[ -n ${STATWISP_UPDATE_PUBLIC_KEY:-} ]]; then
        echo 'Recommends: packagekit, shared-mime-info' >> "$root/DEBIAN/control"
    fi
fi
dpkg-deb --root-owner-group -Zxz -z6 --build "$root" "$stage/$name.deb"
dpkg-deb --info "$stage/$name.deb"
[[ $(dpkg-deb --field "$stage/$name.deb" Version) == "${version/-/\~}" ]]
dpkg-deb --extract "$stage/$name.deb" "$stage/installed"
cmp "$portable" "$stage/installed/usr/bin/statwisp"
mv "$stage/$name.tar.gz" "$stage/$name.deb" "$output/"
