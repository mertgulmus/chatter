#!/usr/bin/env bash
set -euo pipefail
archive=$(realpath "${1:?Pass one Arch package archive}")
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
bsdtar -xf "$archive" -C "$tmp"
cmp deploy/chatter.install "$tmp/.INSTALL"
cmp deploy/devices.toml "$tmp/etc/chatter/devices.toml"
cmp deploy/chatter.service "$tmp/usr/lib/systemd/system/chatter.service"
cmp deploy/90-chatter.rules "$tmp/usr/lib/udev/rules.d/90-chatter.rules"
cmp LICENSE "$tmp/usr/share/licenses/chatter-daemon/LICENSE"
cmp docs/DEPENDENCY-NOTICES "$tmp/usr/share/licenses/chatter-daemon/DEPENDENCY-NOTICES"
cmp docs/LICENSE-lucide "$tmp/usr/share/licenses/chatter-daemon/LICENSE-lucide"
grep -q '  gpui ' "$tmp/usr/share/licenses/chatter-daemon/NOTICES"
for bin in chatter-desktop chatter-daemon; do
    file="$tmp/usr/bin/$bin"
    if LC_ALL=C grep -aFq -e "$HOME/" -e "$PWD/" "$file"; then
        echo "Build path found in $bin" >&2
        exit 1
    fi
    "$file" --help >/dev/null
done
bash scripts/test-hooks.sh "$tmp/.INSTALL"
echo 'Package contents verified'
