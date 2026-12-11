# Keyboard Chatter Blocker for Linux

The Rust workspace contains the chatter filter, a bounded foreground probe,
and a systemd-supervised daemon with CLI and GPUI controls for the active
desktop user. See
[PLAN.md](PLAN.md) for v1 status and [DESIGN.md](DESIGN.md) for the service and
session agent design.

## Build and check

The daemon links against `libsystemd` and `libacl` (provided by `systemd-libs`
and `acl` on Arch).

```sh
cargo build --workspace --locked
cargo test --workspace --locked
cargo test -p chatter-daemon --locked created_uinput_device -- --ignored
```

The last test uses `/dev/uinput` to create and remove an isolated virtual node.
It emits no input events and needs write access to `/dev/uinput`.

## Desktop controls

With the daemon running, launch the GPUI app from the repository root.

```sh
cargo run --locked -p chatter-desktop
```

The window follows the original app's compact layout. **Chatter Log** shows
blocked presses and their timing. **Stats** shows per-input counts and rates.
In **Configure Keys**, use **Add Key** to capture an input or enter an evdev
name such as `KEY_H`, `BTN_LEFT`, or `wheel_change`. Keyboard capture follows
the desktop layout. Use the evdev name for a specific physical key when that
differs from the layout's symbol.

Choose **Save Settings** to apply changes. **Other Settings** includes timing
options and the Windows `config.txt` import, which lists entries that need
manual mapping before you save. **Resume** and **Release** control forwarding
independently of the filter settings. [Original app and screenshots](https://github.com/FreneticLLC/KeyboardChatterBlocker#screenshots)

In **Other Settings**, **Save Stats Across Restarts** retains per-input totals
and **Save Chatter Log as CSV** retains up to 5,000 blocked events. Both are
daemon-wide settings and are off by default. The daemon saves activity
collected while each option is enabled
under `/var/lib/chatter/diagnostics/<uid>/` as `stats.json` or `chatter_log.csv`.
Disabling an option stops collecting new activity for that file. Pending saves
can finish and the existing file is kept. The
Chatter Log tab shows the newest 64 events. The daemon checkpoints changed
files every five seconds and flushes them on a clean stop.

Sound is off by default, even if a WAV file is already present. Put a WAV file
at `${XDG_CONFIG_HOME:-$HOME/.config}/chatter/chatter.wav`, enable **Play Sound
When Chatter Is Blocked** in **Other Settings**, and choose **Save Settings**.
Playback uses `pw-play` from Arch's
`pipewire-audio` package and plays once for a burst received in a single update.
[PipeWire playback manual](https://man.archlinux.org/man/pw-cat.1.en)

### Automatic bypass

In **Other Settings**, enter one executable name or absolute path per line
under **Bypass Executables**, then save. Matching is case-sensitive and uses
the executable reported by Linux. Background rules check programs running
under your user account. **Match Executables Only When Focused** checks the
process that owns the active window. **Bypass While the Focused Window Is
Fullscreen** also applies to apps outside the executable list.

The desktop app must be running to apply these rules. Focus and fullscreen
rules use KDE Plasma 6 on Wayland. The status shows the matched rule while
the daemon continues forwarding input, and the emergency release chord still
works. [KWin scripting API](https://develop.kde.org/docs/plasma/kwin/api/)

### Shortcuts and tray

Configure shortcuts in **Other Settings** using evdev key names joined by
`+`, such as `Ctrl+Alt+KEY_F9` or `KEY_PAUSE`. The names `Ctrl`, `Alt`,
`Shift`, and `Meta` accept either side. Use `KEY_LEFTCTRL` or another
explicit evdev name to choose a side. Leave a field blank to clear it.
Shortcuts are active on enrolled devices while the daemon is forwarding.
Left Ctrl + Left Alt + Esc always releases the devices.

**Toggle**, **Enable**, and **Disable** change the saved filter setting.
**Temporarily Bypass Filtering** pauses filtering until **End Temporary
Bypass** is used or forwarding is released. **Hold to Block** suppresses new
keyboard presses, repeats, and configured mouse inputs while held and filtering
is active. A release for an already forwarded press still goes through.

The tray menu can show or hide the window and quit. On quit the session agent
requests that the daemon release all devices. When **Keep Running When Window
Closes** is enabled, closing the window keeps the tray, automatic bypass, and
optional sound running. **Hide Tray Icon** removes the icon. To reopen the
controls, use the app launcher, run `chatter-desktop`, or use the configured
show/hide shortcut. To quit with the tray icon hidden, run
`chatter-desktop --quit`.

The Arch package starts the agent at graphical login through XDG Autostart.
Enable **Start Hidden at Login** to launch with the controls closed. To disable
login startup, disable Keyboard Chatter Blocker in the desktop's Autostart
settings.

**Start Forwarding When the App Starts** is on by default. A new agent
requests forwarding once the daemon is ready and retries transient failures.
Starting a second copy only shows the existing window. After **Release**, an
emergency release, or a device error, use **Resume** to start forwarding again.
Restarting the daemon while the agent is already running also requires **Resume**.
Quitting the agent while forwarding releases devices until the next app start.
The filter's enabled switch is independent of forwarding.
[Desktop Application Autostart Specification](https://specifications.freedesktop.org/autostart/latest/)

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

## System daemon

Build the [Arch package](PKGBUILD) with `makepkg` from the repository root.
Install the resulting package using `pacman -U`. The package provides the
daemon, desktop launcher and login entry, systemd system unit, dedicated
`chatter` account configuration, udev rules, and an empty enrollment file. The daemon starts released, and
the default enrollment grants no access to physical input nodes.
Quit the desktop agent with `chatter-desktop --quit` before upgrading an existing
installation. After the upgrade, run `sudo systemctl restart chatter.service`
to load the new daemon before opening the updated desktop app.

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

After installing the package or changing enrollment, apply the rules and start
the service. For an enrollment change, stop the running service before editing
the file so it releases its existing device descriptors.

```sh
sudo modprobe uinput
sudo udevadm trigger --action=change --subsystem-match=misc --sysname-match=uinput --settle
sudo udevadm trigger --action=change --subsystem-match=input --sysname-match='event*' --settle
sudo systemctl enable --now chatter.service
```

The udev rules give the dedicated account read-write access to `/dev/uinput`
and read-only access to the exact enrolled interfaces. Package removal stops
the service and revokes its device ACLs. [Arch package lifecycle](https://man.archlinux.org/man/PKGBUILD.5.en.html) · [udev rules and triggers](https://www.freedesktop.org/software/systemd/man/latest/udevadm.html)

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
enrolled keyboard, a seat change, before system sleep, or a relay error that
makes continued forwarding unsafe. On wake or cancelled sleep it resumes only
if it was armed before sleep and no release or seat change intervened.
While armed, it waits for an enrolled
interface that disconnects and reconnects. If a node appears before its udev
permissions, `status` reports `awaiting_permissions` while the daemon retries.
Diagnostics include per-input counts and the last 64 blocked events for the
current seat session, or the user's saved data when persistence is enabled.
