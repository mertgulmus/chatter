pkgname=chatter-daemon
pkgver=0.1.0
pkgrel=7
pkgdesc='Keyboard and mouse chatter filtering service and desktop controls'
url='https://github.com/mertgulmus/chatter'
arch=('x86_64')
license=('MIT')
depends=('kmod' 'acl' 'fontconfig' 'glibc' 'libgcc' 'libxcb' 'libxkbcommon' 'libxkbcommon-x11' 'systemd' 'systemd-libs' 'vulkan-icd-loader' 'wayland')
makedepends=('cargo' 'cargo-about' 'pkgconf')
optdepends=('pipewire-audio: optional chatter sound playback')
backup=('etc/chatter/devices.toml')
# GCC LTO objects from bundled C libraries cannot be linked by Rust's lld.
options=('!lto' '!debug')
install=deploy/chatter.install

# Keep distributed builds portable even on hosts tuned for the local CPU.
_build_env() {
    export CFLAGS="${CFLAGS//-march=native/-march=x86-64}"
    export CXXFLAGS="${CXXFLAGS//-march=native/-march=x86-64}"
    local maps="-ffile-prefix-map=$startdir=/usr/src/chatter -ffile-prefix-map=${CARGO_HOME:-$HOME/.cargo}=/usr/src/cargo"
    CFLAGS+=" $maps"
    CXXFLAGS+=" $maps"
    export RUSTFLAGS="${RUSTFLAGS//target-cpu=native/target-cpu=x86-64}"
    RUSTFLAGS+=" --remap-path-prefix=$startdir=/usr/src/chatter"
    RUSTFLAGS+=" --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/usr/src/cargo"
}

build() {
    _build_env
    cd "$startdir"
    cargo fetch --locked
    cargo-about generate --workspace --frozen --fail scripts/notices.hbs -o "$srcdir/NOTICES"
    cargo build --release --locked --workspace --target-dir "$srcdir/target"
}

check() {
    _build_env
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
    install -Dm644 "$srcdir/NOTICES" "$pkgdir/usr/share/licenses/$pkgname/NOTICES"
    install -Dm644 docs/DEPENDENCY-NOTICES "$pkgdir/usr/share/licenses/$pkgname/DEPENDENCY-NOTICES"
    install -Dm644 docs/LICENSE-lucide "$pkgdir/usr/share/licenses/$pkgname/LICENSE-lucide"
    install -Dm644 -t "$pkgdir/usr/share/doc/$pkgname" README.md DESIGN.md SECURITY.md PLAN.md CHANGELOG.md THIRD_PARTY.md CONTRIBUTING.md
    install -Dm644 -t "$pkgdir/usr/share/doc/$pkgname/docs" docs/*.png docs/guide.md docs/release.md
    install -Dm644 LICENSE "$pkgdir/usr/share/licenses/$pkgname/LICENSE"
}
