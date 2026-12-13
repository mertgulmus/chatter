#!/usr/bin/env bash
# Exercise the pacman callbacks in isolation, including on hosts without systemd.
set -euo pipefail
cd "$(dirname "$0")/.."
hooks=${1:-deploy/chatter.install}
# Substitute the runtime-directory probe so the same test runs in containers.
source <(sed 's|\[ -d /run/systemd/system \]|true|g' "$hooks")
calls=()
record() {
    calls+=("$*")
    [[ "$*" != "${fail:-}" ]]
}
systemd-detect-virt() { [[ ${chroot:-no} == yes ]]; }
systemd-sysusers() { record systemd-sysusers "$@"; }
chatter-daemon() { record chatter-daemon "$@"; }
systemctl() { record systemctl "$@"; }
udevadm() { record udevadm "$@"; }
modprobe() { record modprobe "$@"; }
# No external programs may run from a callback.
PATH=/nonexistent
expect() {
    local IFS=$'\n'
    if [[ "${calls[*]}" != "$*" ]]; then
        printf 'Expected\n%s\nObserved\n%s\n' "$*" "${calls[*]}" >&2
        exit 1
    fi
    calls=()
}
refresh=(
    'udevadm control --reload'
    'modprobe uinput'
    'udevadm trigger --action=change --subsystem-match=misc --sysname-match=uinput'
    'udevadm trigger --action=change --subsystem-match=input --sysname-match=event*'
    'udevadm settle --timeout=10'
)
setup=(
    'systemd-sysusers /usr/lib/sysusers.d/chatter.conf'
    'chatter-daemon device-access enable'
    'systemctl daemon-reload'
    'systemctl enable chatter.service'
)
post_install
expect "${setup[@]}" "${refresh[@]}" 'systemctl start chatter.service'
post_upgrade
expect "${refresh[@]}"
pre_remove
expect 'systemctl stop chatter.service' 'systemctl disable chatter.service' 'chatter-daemon device-access revoke-all'
fail='udevadm settle --timeout=10'
if post_install; then echo 'Unexpected success after settle timeout' >&2; exit 1; fi
expect "${setup[@]}" "${refresh[@]}"
chroot=yes
post_install
post_upgrade
pre_remove
expect
echo 'Package hook simulations passed'
