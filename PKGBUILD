pkgname=chatter-daemon
pkgver=0.1.0
pkgrel=6
pkgdesc='Keyboard and mouse chatter filtering service and desktop controls'
arch=('x86_64')
license=('MIT')
depends=('kmod' 'acl' 'fontconfig' 'glibc' 'libgcc' 'libxcb' 'libxkbcommon' 'libxkbcommon-x11' 'systemd' 'systemd-libs' 'vulkan-icd-loader' 'wayland')
makedepends=('cargo' 'pkgconf')
optdepends=('pipewire-audio: optional chatter sound playback')
backup=('etc/chatter/devices.toml')
# GCC LTO objects from bundled C libraries cannot be linked by Rust's lld.
options=('!lto')
install=deploy/chatter.install

build() {
    cd "$startdir"
    cargo build --release --locked --workspace --target-dir "$srcdir/target"
}

check() {
    cd "$startdir"
    cargo test --locked --workspace --target-dir "$srcdir/target"
}

package() {
    cd "$startdir"
    install -Dm755 "$srcdir/target/release/chatter-daemon" "$pkgdir/usr/bin/chatter-daemon"
    install -Dm755 "$srcdir/target/release/chatter-desktop" "$pkgdir/usr/bin/chatter-desktop"
    install -Dm644 deploy/org.chatterblocker.Chatter.desktop "$pkgdir/usr/share/applications/org.chatterblocker.Chatter.desktop"
    install -Dm644 deploy/chatter-autostart.desktop "$pkgdir/etc/xdg/autostart/chatter-autostart.desktop"
    install -Dm644 deploy/chatter.service "$pkgdir/usr/lib/systemd/system/chatter.service"
    install -Dm644 deploy/chatter.sysusers "$pkgdir/usr/lib/sysusers.d/chatter.conf"
    install -Dm644 deploy/chatter.modules-load "$pkgdir/usr/lib/modules-load.d/chatter.conf"
    install -Dm644 deploy/90-chatter.rules "$pkgdir/usr/lib/udev/rules.d/90-chatter.rules"
    install -Dm644 deploy/devices.toml "$pkgdir/etc/chatter/devices.toml"
    install -Dm644 LICENSE "$pkgdir/usr/share/licenses/$pkgname/LICENSE"
}
