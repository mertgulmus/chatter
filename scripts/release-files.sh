#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# shellcheck source=PKGBUILD
source PKGBUILD
version=$pkgver
if [[ ${GITHUB_REF_TYPE:-} == tag ]]; then
    version=${GITHUB_REF_NAME#v}
    if [[ $GITHUB_REF_NAME != v* || ! $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-(alpha|beta|rc)\.[0-9]+)?$ || ${version%%-*} != "$pkgver" ]]; then
        echo "Expected v$pkgver or v$pkgver-{alpha,beta,rc}.N" >&2
        exit 1
    fi
fi
for manifest in crates/*/Cargo.toml; do
    grep -Fxq "version = \"$pkgver\"" "$manifest" || { echo "Version mismatch in $manifest" >&2; exit 1; }
done
git archive --format=tar.gz --prefix="chatter-$version/" -o "dist/chatter-$version.tar.gz" HEAD
cd dist
sha256sum "$pkgname-$pkgver-$pkgrel-x86_64.pkg.tar.zst" "${pkgname}_$pkgver-${pkgrel}_amd64.deb" \
    "$pkgname-$pkgver-$pkgrel.x86_64.rpm" "chatter-$version.tar.gz" > SHA256SUMS
sha256sum -c SHA256SUMS
