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
install -Dm644 packaging/muxify.desktop "$root/usr/share/applications/muxify.desktop"
install -Dm644 README.md "$root/usr/share/doc/muxify/README.md"

portable="$tmp/Muxify-$version-linux-x86_64"
mkdir -p "$portable"
install -m755 "$binary" "$portable/muxify"
install -m644 README.md assets/muxify.svg "$portable"
tar -czf "$dist/Muxify-$version-linux-x86_64.tar.gz" -C "$tmp" "$(basename "$portable")"

top=$tmp/rpm
mkdir -p "$top/SOURCES"
tar -czf "$top/SOURCES/muxify-files.tar.gz" -C "$root" .
rpmbuild -bb --define "_topdir $top" --define "muxify_version $version" packaging/muxify.spec
cp "$top/RPMS/x86_64/"muxify-*.rpm "$dist/"

mkdir -p "$root/DEBIAN"
cat >"$root/DEBIAN/control" <<EOF
Package: muxify
Version: $version
Architecture: amd64
Section: video
Priority: optional
Maintainer: Muxify <arazgray@users.noreply.github.com>
Depends: ffmpeg, libgl1, libegl1, libxkbcommon0
Recommends: xdg-desktop-portal
Homepage: https://github.com/arazgray/Muxify
Description: Edit audio and subtitle tracks without re-encoding video or audio
 Muxify keeps the movie's container and works with local files.
EOF
dpkg-deb --build --root-owner-group "$root" "$dist/muxify_${version}_amd64.deb"
