# Contributing to Chatter

For a bug report, include the package revision or commit, kernel, desktop,
session type and device connection type. Explain how to reproduce the issue
with harmless sample text. For input problems, mention whether emergency
release restored direct typing. Avoid raw logs and identifying device data.
Use [private reporting](SECURITY.md) for security issues.

## Development on Arch or CachyOS

Use current stable Rust with rustfmt and Clippy. With an existing Rust
toolchain, install the native build and runtime dependencies with

```sh
sudo pacman -S --needed base-devel acl fontconfig libxcb libxkbcommon libxkbcommon-x11 systemd vulkan-icd-loader wayland
```

From the repository root, run

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
bash scripts/test-hooks.sh
cargo build --workspace --locked
```

These checks do not require a live daemon. For filtering changes, add a
sequence in `crates/chatter-filter/tests/event_sequences.rs`. Cover press,
repeat and release, including a settings change while a key is held.
For service changes, test error recovery and document any permission changes.

The optional isolated test creates a virtual device and removes it without
sending events. Run it only if you already have write access to `/dev/uinput`.

```sh
cargo test --locked -p chatter-daemon created_uinput_device -- --ignored
```

Launching the desktop against a live service can start forwarding. Review
[recovery](README.md) before live testing. Never run the GUI as root.
On branch pushes and pull requests, CI runs lint and workspace
tests in parallel. For packaging changes, run **Linux checks** manually
from GitHub Actions on your branch to build and verify Arch, DEB and RPM
packages. The `release-files` artifact includes the source and checksums.
Only version tag pushes create a draft GitHub release.

See [release checks](docs/release.md) for package validation.

## Pull requests

Explain the user-visible change, list checks run and distinguish simulated
from physical tests. Update the README for changes to defaults, permissions
or recovery. Keep sound, persistent logs and mouse access opt-in. Contributions
use the project's [MIT license](LICENSE).
