pkgname=chatter-daemon
pkgver=0.1.0
pkgrel=1
pkgdesc='Keyboard and mouse chatter filtering service for Linux'
arch=('x86_64')
license=('MIT')
depends=('acl' 'glibc' 'systemd' 'systemd-libs')
makedepends=('cargo')
backup=('etc/chatter/devices.toml')
install=deploy/chatter.install

build() {
    cd "$startdir"
    cargo build --release --locked --package chatter-daemon --target-dir "$srcdir/target"
}

check() {
    cd "$startdir"
    cargo test --locked -p chatter-daemon -p chatter-client -p chatter-filter --target-dir "$srcdir/target"
}

package() {
    cd "$startdir"
    install -Dm755 "$srcdir/target/release/chatter-daemon" "$pkgdir/usr/bin/chatter-daemon"
    install -Dm644 deploy/chatter.service "$pkgdir/usr/lib/systemd/system/chatter.service"
    install -Dm644 deploy/chatter.sysusers "$pkgdir/usr/lib/sysusers.d/chatter.conf"
    install -Dm644 deploy/chatter.modules-load "$pkgdir/usr/lib/modules-load.d/chatter.conf"
    install -Dm644 deploy/90-chatter.rules "$pkgdir/usr/lib/udev/rules.d/90-chatter.rules"
    install -Dm644 deploy/devices.toml "$pkgdir/etc/chatter/devices.toml"
    install -Dm644 LICENSE "$pkgdir/usr/share/licenses/$pkgname/LICENSE"
}
