# Keyboard Chatter Blocker Linux port

Target feature parity with FreneticLLC/KeyboardChatterBlocker in v1. The first hardware acceptance test will run on the user's Arch/CachyOS PC, which runs KDE Plasma on Wayland.

Use a privileged Rust daemon to grab selected input devices through `evdev` and forward accepted events through `uinput`. Keep the GPUI configuration and diagnostics app unprivileged, in a user-session agent that also supplies session data the daemon cannot see. [Linux uinput docs](https://www.kernel.org/doc/html/latest/input/uinput.html) · [GPUI Linux docs](https://gpui.rs/docs/platforms/linux/)

## Architecture

- **System daemon** (privileged): device grab, filter, `uinput` forwarding, hotplug, all shortcuts including hold-to-block, and the emergency release.
- **User-session agent** (unprivileged): GPUI controls and diagnostics, tray, KWin focus and fullscreen data, and running-program matching for automatic bypass.
- **IPC**: a Unix socket or D-Bus interface between the two, limited to the logged-in user. The agent sends settings and bypass state; the daemon sends blocked events and statistics.
- **Device access**: the daemon runs as a dedicated service user with access only to `/dev/uinput` and the input devices it grabs. Do not grant the desktop user access to all input devices (a `uaccess` rule), which would let any program in the session read keystrokes.
- **Settings**: a single Linux settings file with a defined location and owner, read by the daemon and edited through the agent.

## Scope

Parity covers keyboard and mouse filtering, tuning, diagnostics, shortcuts, automatic bypass, tray behavior, and start at login. Use the upstream source as the behavioral reference, including settings exposed through `config.txt`. [Upstream README](https://github.com/FreneticLLC/KeyboardChatterBlocker/blob/master/README.md) · [Upstream filter](https://github.com/FreneticLLC/KeyboardChatterBlocker/blob/master/KeyboardChatterBlocker/KeyBlocker.cs)

## Implementation

- [ ] **Port the filter and its defaults as a pure, tested crate.** Preserve global and per-key thresholds, zero-threshold overrides, minimum chatter time, press- or release-based timing, and the option for another key to reset the timeout. Cover mouse buttons and scroll-wheel direction changes. Never treat a key repeat event (value 2) as a new press. Unit-test it with recorded event sequences: chatter, fast legitimate double letters such as "ll", held modifiers, and wheel reversal.

  The `chatter-filter` crate and synthetic event-sequence tests are in place. Add hardware captures during the forwarding milestone.
- [ ] **Prove input forwarding and recovery on Arch/CachyOS.** Settle the daemon/agent split, IPC, and device access before writing the forwarding code. Start with a foreground CLI on one selected keyboard, grabbing only the keyboard, with a second keyboard or SSH available. Then verify:
  - **Safe grab**: wait until no keys are held (`EVIOCGKEY`) before grabbing, so a key pressed to launch the CLI is not left stuck down.
  - **Clean event dropping**: a blocked press drops its `MSC_SCAN` and its matching release, and any `SYN_REPORT` frame left empty is dropped.
  - **Device identity**: select devices by vendor, product, `phys`, and `uniq`, not `eventN`, and handle mice that expose a second keyboard-type node.
  - **No self-grab**: the hotplug watcher must skip the daemon's own `uinput` device.
  - **Recovery**: a fixed release key combo the daemon always honors, plus a watchdog. Confirm the kernel releases the grab when the process exits, including on a crash, and that removing the `uinput` device releases any keys it held.
  - **Everyday behavior**: typing in other apps, held modifiers, repeat, hotplug, and suspend and resume.

  The packaged daemon forwarded typing from the YUNZII keyboard on CachyOS.
  A temporary per-key threshold blocked deliberate rapid H presses. The
  emergency chord and a timed release each restored direct input. The daemon
  resumed forwarding after unplugging and reconnecting the receiver, and udev
  reapplied read access to that interface. The temporary threshold was removed
  after the test. Natural chatter, physical mouse forwarding, suspend/resume,
  and recovery after killing the service remain to be verified.

  Mouse forwarding preserves motion and filters `REL_WHEEL` and
  `REL_WHEEL_HI_RES` together. Discovery excludes virtual input devices,
  including uinput devices. See [DESIGN.md](DESIGN.md) for the limits of this
  policy. [Linux input events](https://www.kernel.org/doc/html/latest/input/event-codes.html)
- [x] **Build the GPUI controls and diagnostics.** Implement press-to-add key capture, editable thresholds, blocked-event timing, per-key statistics, opt-in persistent CSV logs and stats, and optional `chatter.wav` playback. Import portable settings from Windows `config.txt` into the Linux settings file and report entries that need manual mapping.
  The TOML settings format and `import-windows` command are available. The probe
  can report blocked-event timing and per-input totals. The local control
  protocol supports reading and applying settings, fetching diagnostics, and
  arming or releasing the enrolled devices. The GPUI window supports editing
  filter thresholds, focused key capture, Windows settings import with
  warnings, diagnostics, and manual resume and release. The service can save
  per-user totals and a bounded CSV history across restarts. The desktop app
  supports optional playback through PipeWire. Physical playback from a blocked
  hardware event remains part of v1 acceptance testing.

- [x] **Implement automatic bypass.** The desktop agent matches running programs by executable and uses KWin reports over D-Bus for focused-app and fullscreen rules. The desktop status shows the matched rule. Live Plasma Wayland checks with a separate daemon verified that all three rules activate and clear, and that the daemon restores filtering after the agent exits unexpectedly. Physical forwarding during bypass remains part of v1 acceptance testing. X11/EWMH support is deferred. [KWin scripting API](https://develop.kde.org/docs/plasma/kwin/api/) · [X11 EWMH specification](https://specifications.freedesktop.org/wm/latest-single/)
- [x] **Add shortcuts, tray, and login startup.** Handle all shortcuts in the daemon, since it already sees every key: toggle, enable, disable, temporary enable and disable, show or hide, and hold-to-block. This trades away configuring them in KDE's shortcut settings. Implement the tray as a StatusNotifierItem with a crate such as `ksni`, and check early that the GPUI agent can keep running with no window open. Reproduce start hidden, close to tray, hide tray icon, and quit. Start the daemon as a systemd system unit and the agent through XDG autostart or a systemd user unit. [Status Notifier specification](https://specifications.freedesktop.org/status-notifier-item/latest/)
  The daemon supports all seven shortcut actions. The desktop editor imports
  supported Windows bindings and accepts Linux evdev chords. Hold to block
  preserves the releases of already forwarded presses. On Plasma Wayland, an
  isolated agent verified start-hidden behavior, StatusNotifierItem
  registration and hide/show, window close with both close-to-tray settings,
  reopening via the launcher, and quit requesting device release. Physical
  shortcut presses and a fresh graphical login remain part of acceptance.

- [ ] **Package and verify v1.** Build an Arch `PKGBUILD` that installs the service user, the device-access rules, and both units. Run the upstream feature checklist on the test PC and verify that service stop and package removal restore direct keyboard and mouse input. Retain the upstream MIT notice for reused material.

  The Arch package includes the daemon, system unit, dedicated account, udev
  access rules, and upstream license. Live installation on CachyOS verified
  that the dedicated account receives read/write access to uinput and read
  access to the sole enrolled keyboard interface. The updated Arch archive
  also includes the desktop executable, launcher, and XDG autostart entry.
  Installing and removing that archive on the test PC and completing physical
  acceptance checks are pending. [Upstream license](https://github.com/FreneticLLC/KeyboardChatterBlocker/blob/master/LICENSE.txt)
