#!/usr/bin/env bash
set -euo pipefail

version=$1
binary=$2
dist=$(realpath -m "$3")
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
root=$tmp/root

mkdir -p "$dist"
install -Dm755 "$binary" "$root/usr/bin/muxify"
install -Dm644 assets/muxify.png "$root/usr/share/icons/hicolor/256x256/apps/muxify.png"
install -Dm644 assets/muxify.svg "$root/usr/share/icons/hicolor/scalable/apps/muxify.svg"
install -Dm644 packaging/com.arazgray.muxify.desktop "$root/usr/share/applications/com.arazgray.muxify.desktop"
install -Dm644 packaging/com.arazgray.muxify.metainfo.xml "$root/usr/share/metainfo/com.arazgray.muxify.metainfo.xml"
install -Dm644 README.md "$root/usr/share/doc/muxify/README.md"
install -Dm644 LICENSE "$root/usr/share/licenses/muxify/LICENSE"
install -Dm644 assets/fonts/Vazirmatn-OFL.txt "$root/usr/share/licenses/muxify/Vazirmatn-OFL.txt"

portable="$tmp/Muxify-$version-linux-x86_64"
mkdir -p "$portable"
install -m755 "$binary" "$portable/muxify"
install -m644 README.md LICENSE assets/fonts/Vazirmatn-OFL.txt assets/muxify.svg packaging/com.arazgray.muxify.metainfo.xml "$portable"
tar -czf "$dist/Muxify-$version-linux-x86_64.tar.gz" -C "$tmp" "$(basename "$portable")"

top=$tmp/rpm
mkdir -p "$top/SOURCES"
tar -czf "$top/SOURCES/muxify-files.tar.gz" -C "$root" .
rpmbuild -bb --define "_topdir $top" --define "muxify_version $version" packaging/muxify.spec
cp "$top/RPMS/x86_64/"muxify-*.rpm "$dist/"

mkdir -p "$root/DEBIAN"
{
    cat <<EOF
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: Muxify
Upstream-Contact: Araz Gray <33344330+arazgray@users.noreply.github.com>
Source: https://github.com/arazgray/Muxify

Files: *
Copyright: 2026 Araz Gray
License: MIT
EOF
    awk 'NR > 4 { print length ? " " $0 : " ." }' LICENSE
    cat <<EOF

Files: assets/fonts/*
Copyright: 2015 The Vazirmatn Project Authors
License: OFL-1.1
EOF
    awk 'NR > 2 { print length ? " " $0 : " ." }' assets/fonts/Vazirmatn-OFL.txt
} >"$root/usr/share/doc/muxify/copyright"
cat >"$root/DEBIAN/control" <<EOF
Package: muxify
Version: $version
Architecture: amd64
Section: video
Priority: optional
Maintainer: Araz Gray <33344330+arazgray@users.noreply.github.com>
Author: Araz Gray
License: MIT
Depends: ffmpeg, libgl1, libegl1, libxkbcommon0
Recommends: xdg-desktop-portal
Homepage: https://arazgray.com
Description: Muxify movie track editor
 Muxify keeps the movie's container and works with local files.
 .
 Author: Araz Gray
 Website: https://arazgray.com
 License: MIT
EOF
dpkg-deb --build --root-owner-group "$root" "$dist/muxify_${version}_amd64.deb"

deb="$dist/muxify_${version}_amd64.deb"
test "$(dpkg-deb -f "$deb" Author)" = "Araz Gray"
test "$(dpkg-deb -f "$deb" Homepage)" = "https://arazgray.com"
test "$(dpkg-deb -f "$deb" License)" = "MIT"
test "$(rpm -qp --qf '%{LICENSE} %{URL}' "$dist/muxify-$version-1.x86_64.rpm")" = "MIT https://arazgray.com"
