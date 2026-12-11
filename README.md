# Keyboard Chatter Blocker for Linux

The Rust workspace contains the chatter filter and a bounded foreground probe
for Linux evdev and uinput. See [PLAN.md](PLAN.md) for v1 status and
[DESIGN.md](DESIGN.md) for the planned system service and session agent.

## Build and check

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
stderr. The workspace does not install permissions, services, or autostart.

## Import Windows settings

```sh
target/debug/chatter-daemon import-windows config.txt > settings.toml
```

Review the warnings on stderr. Windows shortcuts, executable rules and
layout-specific key names may require manual mapping. Common key names, filter
and logging preferences, and the supported mouse and wheel thresholds carry
over. Pass the file to the probe with `--settings settings.toml`. The probe
uses its filter fields. Tray, application bypass and persistent logging are
reserved for the daemon and session agent.
