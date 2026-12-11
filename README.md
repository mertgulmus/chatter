# Keyboard Chatter Blocker for Linux

The Rust workspace contains the chatter filter, a bounded foreground probe,
and a systemd-supervised daemon with a CLI for the active desktop user. See
[PLAN.md](PLAN.md) for v1 status and [DESIGN.md](DESIGN.md) for the service and
session agent design.

## Build and check

The daemon links against `libsystemd` (provided by `systemd-libs` on Arch).

```sh
cargo build --workspace --locked
cargo test --workspace --locked
cargo test -p chatter-daemon --locked created_uinput_device -- --ignored
```

The last test uses `/dev/uinput` to create and remove an isolated virtual node.
It emits no input events and needs write access to `/dev/uinput`.

## Physical forwarding probe

1. Keep a second keyboard or SSH session available. Run
   `target/debug/chatter-daemon list` to see physical interfaces and their
   identities. This command works without input-device permissions.
2. Select one keyboard and run the probe with an account that can read that
   evdev node and write `/dev/uinput`. Use the selector from `list`.

   ```sh
   target/debug/chatter-daemon probe \
     --vendor <hex> --product <hex> --phys '<physical path>' \
     --seconds 20 --diagnostics
   ```

   Add `--uniq '<unique ID>'` if listed and `--name '<exact name>'` to resolve
   an ambiguous selector. The probe starts forwarding only after the selected
   interface is idle. The default keyboard threshold is 100 ms.
3. Type in another app and check a held modifier, key auto-repeat and a quick
   deliberate double letter. Use Left Ctrl + Left Alt + Esc on the selected
   keyboard to check emergency release. Use Ctrl+C from the terminal or
   SIGTERM from SSH if the selected interface lacks those keys.
4. Verify direct typing after normal exit, timeout, and killing the probe.
   Use `--watch` on a separate run to test unplug and reconnect within the
   deadline. Verify that suspend and resume return control to the physical
   keyboard.
5. For a separate mouse run, use `--kind mouse` and set
   `--mouse-threshold-ms` or `--wheel-threshold-ms`. Check motion, both
   directions of scroll, buttons, and the time limit. Horizontal scrolling
   is passed through. Keyboard interfaces exposed by a mouse are separate
   nodes and can be selected with `--kind keyboard`.

Probe mode is bounded to 60 seconds. It gives the desktop time to register the
virtual device before grabbing, checks key state on both sides of the grab,
and releases on queue overflow. Real-device LED mirroring is outside the probe.
The optional diagnostics print blocked-event timings and per-input totals to
stderr.

## Import Windows settings

```sh
target/debug/chatter-daemon import-windows config.txt > settings.toml
```

Review the warnings on stderr. Windows shortcuts, executable rules and
layout-specific key names may require manual mapping. Common key names, filter
and logging preferences, and the supported mouse and wheel thresholds carry
over. Pass the file to the probe with `--settings settings.toml`. The probe
uses its filter fields. The service accepts the same file with `chatter-daemon control apply settings.toml`.
Tray, application bypass, and persistent diagnostics are pending.


## System daemon

[deploy/chatter.service](deploy/chatter.service) defines the service account,
watchdog, and runtime directories. Deployment requires a dedicated
`chatter` account, the binary at `/usr/bin/chatter-daemon`, and write access
for that account to `/dev/uinput` plus read access to each enrolled evdev
node. Grant those permissions per interface. Keep the desktop user and the
service account outside the broad `input` group. Account setup and udev
enrollment rules are pending.

Create a root-managed `/etc/chatter/devices.toml` using the identity values
printed by `chatter-daemon list`. Prefix the hexadecimal vendor and product
values with `0x`. Repeat the table for each keyboard or relative mouse
interface.

```toml
[[devices]]
kind = "keyboard"
# Include name when needed to distinguish otherwise identical interfaces.
[devices.identity]
vendor = 0x1234
product = 0x5678
phys = "usb-0000:01:00.0-1/input0"
uniq = ""
```

From the active local desktop account, use the following commands.

```sh
chatter-daemon control status
chatter-daemon control settings
chatter-daemon control apply settings.toml
chatter-daemon control resume
chatter-daemon control diagnostics
chatter-daemon control release
```

`resume` arms forwarding. The settings file's `enabled` switch controls
chatter filtering independently. The daemon starts released, including after
a restart. It releases all enrolled devices on the emergency chord from an
enrolled keyboard, a seat change, suspend and resume, or a relay error that
makes continued forwarding unsafe. While armed, it waits for an enrolled
interface that disconnects and reconnects. Diagnostics include per-input
counts and the last 64 blocked events for the current seat session.
