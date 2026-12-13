# Chatter · Keyboard Chatter Blocker for Linux

Chatter filters accidental double presses from mechanical keyboards. If one
tap of **H** produces **hh**, you can shorten or lengthen the filter window
for that key without changing the rest of the keyboard.

**Beta preview** · Start with a spare keyboard or an existing SSH session
available. Chatter takes exclusive control of selected input devices while
forwarding. Automatic selection can include a second keyboard too.

> **Emergency release** — Press **Left Ctrl + Left Alt + Esc** together on
> one enrolled keyboard. This releases all devices. If the shortcut fails,
> run `sudo systemctl stop chatter.service` from another session.
> Use **Resume** to re-arm after a release. Turning off **Enable** only
> disables filtering and leaves forwarding active.

![Configure Keys with separate thresholds for H and Space](docs/keys.png)

*Linux desktop app with example settings. [View sample statistics](docs/stats.png).*

- Tune individual keys, review blocked presses and import Windows settings.
- Pause filtering with shortcuts or bypass it for specific applications.
- Optionally filter mouse buttons and wheel reversals or play a sound on a block.
- Keep diagnostic files off by default. [Read about input privacy](#input-privacy).

## Compatibility

| Component | Beta scope |
| --- | --- |
| Package | Arch Linux and CachyOS on x86_64. Live testing has focused on CachyOS. |
| System | systemd, logind, udev, evdev and uinput on seat0 |
| Desktop | KDE Plasma 6 on Wayland. The GPUI window needs a working Vulkan driver. |
| Other desktops | Untested. Focus and fullscreen bypass require KWin on Plasma Wayland. |
| Devices | Physical typing keyboards by default. Mouse support is experimental and opt-in. |

See the [changelog](CHANGELOG.md), [roadmap](PLAN.md) and
[beta test checklist](docs/release.md).

## Install on Arch or CachyOS

From a checkout or extracted source archive, review the
[package recipe](PKGBUILD) and [install hooks](deploy/chatter.install).
For an upgrade, follow the [service instructions](#system-daemon) first.
For a fresh build, install the build tools, then run `makepkg` as your regular
user. If using rustup, select a stable toolchain before building.

```sh
sudo pacman -S --needed base-devel
makepkg -si
```

For a prebuilt package, download the package and `SHA256SUMS` to the same
directory. Confirm that the package is listed as **OK** before installing.

```sh
sha256sum --check --ignore-missing SHA256SUMS
sudo pacman -U ./chatter-daemon-0.1.0-7-x86_64.pkg.tar.zst
```

Open **Keyboard Chatter Blocker** from the app launcher. On a fresh live install
the service starts automatically and the app arms forwarding. It starts at
future graphical logins by default.

The default policy covers physical typing keyboards on seat0, including
keyboards connected later. Filtering starts at 100 ms when there are no saved
settings. **Left Ctrl + Left Alt + Esc** immediately releases all devices.
Use **Resume** to re-arm. Mouse input and notification sounds are opt-in.
See [device selection](#device-selection) for mouse access and manual overrides.

### First typing test

Type a few words with double letters, such as “coffee” and “bookkeeper”.
If Chatter blocks deliberate repeats, lower the threshold and save. Check
**Chatter Log** for the measured delays. Test emergency release before
relying on the app. A service restart also leaves forwarding released.

### Uninstall

Quit the desktop agent first. The removal hook stops and disables the service
and revokes the service account’s device permissions.

```sh
chatter-desktop --quit
sudo pacman -R chatter-daemon
```

Pacman can keep a modified device policy as a `.pacsave`. Service state,
personal sound files and login overrides can also remain after removal.

## Input privacy

The service reads raw input from selected devices, including while you type
passwords. It forwards accepted events locally through virtual devices.
The desktop app does not need direct access to those devices.

- While filtering, the service keeps per-input totals and up to 500 recent
  blocked events in memory. A blocked event includes the input name, time
  and delay. These records can reveal sensitive activity.
- Saving totals and CSV logs is opt-in. Settings are shared across users.
  Saved diagnostics are separated by user ID. Turning saving off leaves
  existing files in place. See [desktop controls](#desktop-controls) for paths.
- Local processes running as the active seat user can request diagnostics
  and change settings. Program bypass checks local process information.
  See [service design](DESIGN.md) and [security reporting](SECURITY.md).

## Build and check

See [CONTRIBUTING.md](CONTRIBUTING.md) for dependencies, checks and
isolated testing. The workspace contains the Rust filter, client, daemon
and GPUI desktop application.

## Desktop controls

With the daemon running, launch the GPUI app from the repository root.

```sh
cargo run --locked -p chatter-desktop
```

The window follows the original app's compact layout. **Chatter Log** shows
blocked presses and their timing. **Stats** counts monitored inputs while
filtering is active. Disabled and bypassed activity does not dilute chatter rates.
In **Configure Keys**, use **Add Key** to capture an input, choose **Special keys**, or enter an evdev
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
Chatter Log tab shows the newest 500 events. The daemon checkpoints changed
files every five seconds and flushes them on a clean stop.

Sound is off by default, even if a WAV file is already present. Put a WAV file
at `${XDG_CONFIG_HOME:-$HOME/.config}/chatter/chatter.wav`, enable **Play Sound
When Chatter Is Blocked** in **Other Settings**, and choose **Save Settings**.
Playback uses `pw-play` from Arch's
`pipewire-audio` package and plays once for a burst received in a single update.
[PipeWire playback manual](https://man.archlinux.org/man/pw-cat.1.en)

### Automatic bypass

In **Other Settings**, choose **Add running program** or enter one executable name or absolute path per line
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
Enable **Start Hidden at Login** to launch with the controls closed. **Launch at Login** changes the current user's XDG autostart preference
immediately. It is independent of the forwarding preference.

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

The desktop importer overlays the current draft. It preserves local settings
such as forwarding at startup, sound, close-to-tray and Linux executable names.
Review the draft and save to apply it. The standalone command below converts
a file using defaults and has no access to the editor draft.

```sh
target/debug/chatter-daemon import-windows config.txt > settings.toml
```

Review the warnings on stderr. Windows shortcuts, executable rules and
layout-specific key names may require manual mapping. Common key names, filter
and logging preferences, and the supported mouse and wheel thresholds carry
over. Pass the file to the probe with `--settings settings.toml`. The probe
uses its filter fields. The service accepts the same file with `chatter-daemon control apply settings.toml`.

## System daemon

On a fresh install in a running systemd system the package creates the service
account, loads uinput, applies device rules and enables and starts the daemon.
The daemon waits for the desktop agent before taking any devices.
For an upgrade, quit with `chatter-desktop --quit`, install the new package,
restart with `sudo systemctl restart chatter.service` and reopen the app.
Pacman preserves customized device selections. Existing explicit selectors
stay manual. To switch, remove the keyboard tables and set
`automatic_keyboards = true` at the top of the file.

### Device selection

The packaged [devices.toml](deploy/devices.toml) at `/etc/chatter/devices.toml`
sets `automatic_keyboards = true` and `automatic_mice = false`. Use
`chatter-daemon list` to see physical interfaces. `eligible=true` describes
eligibility for that device type, independent of whether the type is enabled.
The daemon supports up to 16 simultaneous interfaces.

Stop the service with `sudo systemctl stop chatter.service` before editing the
file. To opt in to all eligible relative mice, set `automatic_mice = true`.
Alternatively, leave it false and add a single mouse selector. In the app,
choose a button or wheel reversal under **Special keys** and save a nonzero
threshold. Mouse thresholds alone do not grant access.

For manual selection, disable automatic selection for the corresponding type
and use the values from `chatter-daemon list`. Prefix the hexadecimal vendor
and product with `0x`. This example enrolls one keyboard.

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

After changing selection or installing offline, apply the rules and start the service.

```sh
sudo modprobe uinput
sudo udevadm trigger --action=change --subsystem-match=misc --sysname-match=uinput
sudo udevadm trigger --action=change --subsystem-match=input --sysname-match='event*'
sudo udevadm settle --timeout=10
sudo systemctl enable --now chatter.service
```

The udev rules give the dedicated account read-write access to `/dev/uinput`
and read-only access to selected interfaces. Package removal stops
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
Diagnostics include per-input counts and the last 500 blocked events for the
current seat session, or the user's saved data when persistence is enabled.


## Credits and license

Chatter is an independent Rust port of
[KeyboardChatterBlocker](https://github.com/FreneticLLC/KeyboardChatterBlocker)
by Alex “mcmonkey” Goodwin and Frenetic LLC. The Linux code and the original
project use the [MIT license](LICENSE). See [third-party notices](THIRD_PARTY.md)
for bundled code and dependencies.
