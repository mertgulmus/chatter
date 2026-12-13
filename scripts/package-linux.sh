#!/usr/bin/env bash
# Assemble DEB and RPM packages on Ubuntu from the verified Arch data files
# and a separate build targeting Ubuntu's glibc. Never run install hooks here.
set -euo pipefail
archive=$(realpath "${1:?Arch archive}")
bins=$(realpath "${2:?Ubuntu binary directory}")
out=$(realpath "${3:?output directory}")
cd "$(dirname "$0")/.."
repo=$PWD
# shellcheck source=PKGBUILD
source PKGBUILD
[[ $(basename "$archive") == "$pkgname-$pkgver-$pkgrel-x86_64.pkg.tar.zst" ]]
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
root=$tmp/payload
mkdir -p "$root" "$out" "$tmp/debian"
bsdtar -xf "$archive" -C "$root" --exclude usr/bin etc usr
install -Dm755 -t "$root/usr/bin" "$bins/chatter-daemon" "$bins/chatter-desktop"
strip --strip-unneeded "$root"/usr/bin/chatter-*
cd "$tmp"

# dpkg-shlibdeps determines the minimum library versions from the ELF symbols.
touch debian/control
libs=$(dpkg-shlibdeps -O payload/usr/bin/chatter-*)
[[ $libs == shlibs:Depends=*libsystemd0* ]]
deb=$out/${pkgname}_$pkgver-${pkgrel}_amd64.deb
mkdir payload/DEBIAN
cat > payload/DEBIAN/control <<CONTROL
Package: $pkgname
Version: $pkgver-$pkgrel
Architecture: amd64
Maintainer: Chatter contributors <97601558+mertgulmus@users.noreply.github.com>
Section: utils
Priority: optional
Homepage: $url
Depends: ${libs#shlibs:Depends=}, systemd, udev, kmod, fontconfig, libvulkan1, libwayland-client0
Suggests: pipewire-bin
Description: $pkgdesc
CONTROL
printf '%s\n' /etc/chatter/devices.toml /etc/xdg/autostart/chatter-autostart.desktop > payload/DEBIAN/conffiles
for hook in postinst prerm; do
    { echo '#!/bin/sh'; echo 'set -e'; cat "$repo/deploy/chatter.install"; } > "payload/DEBIAN/$hook"
    chmod 755 "payload/DEBIAN/$hook"
done
cat >> payload/DEBIAN/postinst <<'POST'
if [ "$1" = configure ]; then
    if [ -z "$2" ]; then post_install; else post_upgrade; fi
fi
POST
cat >> payload/DEBIAN/prerm <<'PRE'
if [ "$1" = remove ]; then pre_remove; fi
PRE
dpkg-deb --root-owner-group --build payload "$deb"
mv payload/DEBIAN debian/metadata

rpmbuild -bb --define "_topdir $tmp/rpm" --define "payload $root" \
    --define "hooks $repo/deploy/chatter.install" \
    --define "chatter_version $pkgver" --define "chatter_release $pkgrel" \
    "$repo/deploy/rpm/chatter.spec"
rpmfile=$pkgname-$pkgver-$pkgrel.x86_64.rpm
cp "rpm/RPMS/x86_64/$rpmfile" "$out/"
rpm -qpR "$out/$rpmfile" > requires
grep -q 'libsystemd.so.0' requires
rpm -qp --scripts "$out/$rpmfile" > scriptlets
grep -q 'device-access revoke-all' scriptlets
dpkg-deb -R "$deb" deb-check
diff -r debian/metadata deb-check/DEBIAN
mkdir rpm-check
rpm2cpio "$out/$rpmfile" | (cd rpm-check && cpio -idm --quiet)
for check in deb-check rpm-check; do
    diff -r payload/etc "$check/etc"
    diff -r --exclude=.build-id payload/usr/lib "$check/usr/lib"
    diff -r payload/usr/share "$check/usr/share"
    for bin in chatter-desktop chatter-daemon; do
        "$check/usr/bin/$bin" --help >/dev/null
    done
done
