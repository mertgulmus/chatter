# Keyboard Chatter Blocker Linux port

Target feature parity with FreneticLLC/KeyboardChatterBlocker in v1. The first hardware acceptance test will run on the user's Arch/CachyOS PC, which runs KDE Plasma on Wayland.

Use a privileged Rust daemon to grab selected input devices through `evdev` and forward accepted events through `uinput`. Keep the GPUI configuration and diagnostics app unprivileged, in a user-session agent that also supplies session data the daemon cannot see. [Linux uinput docs](https://www.kernel.org/doc/html/latest/input/uinput.html) · [GPUI Linux docs](https://gpui.rs/docs/platforms/linux/)

## Packaging revision 0.1.0-6

The live 0.1.0-5 upgrade stalled in the uinput trigger's inline `--settle`
even after the queue was empty. Stopping only that helper caused a scriptlet
error. Pacman completed the transaction and the subsequent device refresh
succeeded. Revision 6 separates the triggers from a bounded 10-second settle.
Repackaged and verified the hook and byte-identical desktop and daemon binaries.
The new hook still needs a live installation test. This PC runs 0.1.0-5.

## Release candidate 0.1.0-5

Fresh live Arch installs now enable the service and select seat0 typing
keyboards automatically. The agent requests forwarding on launch and the
default filter is enabled at 100 ms for a new automatic keyboard setup.
Explicit selectors and existing settings survive upgrades. Mouse access is
opt-in in the device policy. See [device selection](README.md#device-selection).

- [x] Build the Arch archive and verify the packaged policy and install script.
  The workspace passed 43 tests plus the isolated uinput test. Clippy and
  formatting passed. The desktop binary still triggers the makepkg source
  directory reference warning.
- [x] Check automatic eligibility without grabbing input. The packaged binary
  identified the ROYUAN and the second 2.4G Wireless typing interface. It
  excluded power, audio and DeathAdder keyboard interfaces. No mouse is
  selected under the packaged policy.
- [x] Run the packaged daemon with a user systemd watchdog and private /dev.
  With no accessible input devices, startup armed the fresh policy. Saved
  disabled settings remained disabled. Startup requests respected release.
- [x] Cover shortcut bounce, distinct shortcuts sharing a trigger, Windows
  import into existing preferences, bypass statistics, 500 recent events,
  the XDG login override and selection policy with automated tests.
- [x] Upgrade from 0.1.0-4 and verify the previous manual selection was
  preserved before switching to the packaged automatic keyboard policy.
  The original policy is backed up at /etc/chatter/devices.toml.pre-auto.0hseiW.
  Settings matched the baseline. Both keyboard interfaces (32c2:0066 and
  3151:4011) were forwarding with the watchdog active and no restarts.
  The daemon had read ACLs on those two interfaces only and mouse selection
  was false. The user confirmed normal typing and H was forwarded once
  with zero blocks. Cancelled the timed release and left filtering enabled.
- [ ] Verify a fresh live install, automatic keyboard hotplug, physical typing
  on the other interface and emergency release.
- [ ] Check special-key and program menus, login toggling and optional mouse setup.
- [ ] Repeat the outstanding login, sleep and opt-in mouse load checks below
  on the new package before publishing.

## Release candidate 0.1.0-4

The completed v1 checklist below records acceptance through `0.1.0-3`.
The new package changes startup and wake behavior, drains input bursts,
tracks shortcut releases across edits, resets timing after bypass, moves
diagnostic checkpoints off the input thread and makes sound opt-in.

- [x] Upgrade from `0.1.0-3`, preserve enrollment and settings, restart the
  service and verify the desktop agent starts forwarding.
  The live upgrade preserved the enrollment file byte for byte (one keyboard).
  The restarted daemon reported `startup` and zero forwarding devices. Launching
  the new agent with `--autostart` brought forwarding to one with filtering
  enabled, a 100 ms threshold, a 5 s watchdog and a sleep inhibitor. Sound
  stayed disabled in settings with the existing WAV file present.
  All 36 tests passed including the isolated uinput test. An isolated agent
  retried a failed startup request, then stopped retrying on success. A mock
  player verified sound switching. A supervised test daemon with a nonexistent
  selector preserved manual release across startup requests.
- [x] Verify emergency release on the enrolled keyboard. Left Ctrl + Left Alt
  + Esc changed the release reason to `emergency_chord` and forwarding to
  zero. The user confirmed direct typing worked. Manual resume restored
  forwarding on one keyboard with filtering enabled.
- [x] Check fresh Plasma login with automatic forwarding enabled.
  On Dec 13, Plasma Wayland started the packaged agent at 16:50:38.
  The kernel registered Chatter filtered input (input31) that same second.
- [ ] Check a fresh Plasma login with automatic forwarding disabled.
  In a separate test, the installed daemon ran with a user systemd watchdog,
  a private socket and a nonexistent device selector. After three seconds
  of desktop autostart, it stayed released with `resume_at_login = false`
  and armed with `true`. This did not exercise a fresh login.
- [x] Suspend while forwarding and verify automatic recovery on wake.
  The Dec 13 kernel journal shows deep sleep at 18:38:34 and a new Chatter
  input device (input35) at wake at 18:50:12. That device was still present
  with one keyboard forwarding, zero service restarts, the 5 s watchdog
  and a logind sleep delay lock. Physical H presses reached the filter.
- [ ] Suspend after manual and emergency release and verify devices stay released.
- [ ] Verify sustained high-rate mouse motion alongside keyboard input on an
  enrolled mouse. Check for queue overflow or unexpected release.
- [x] Clear bindings while holding the block key, release it, restore the
  binding and confirm normal typing.
  The daemon reported an active Right Ctrl hold on the YUNZII. Clearing
  the binding ended blocking. Six seconds later, after key release, adding
  the binding back left `holding_block` false and the user typed “hello”
  normally. Restored the original empty shortcuts and verified settings.
- [x] Check silence with an existing WAV file, then enable sound, verify a
  blocked event plays it, and disable it again.
  The user heard nothing when H was blocked at 97 ms with the existing
  WAV file. With sound enabled and a temporary 400 ms H threshold, the
  user heard playback and the H blocked count rose from 1 to 14. Restored
  and compared the full settings against the baseline. Sound is off.
- [ ] Tag and publish after hardware acceptance.

## Architecture

- **System daemon** (privileged): device grab, filter, `uinput` forwarding, hotplug, all shortcuts including hold-to-block, and the emergency release.
- **User-session agent** (unprivileged): GPUI controls and diagnostics, tray, KWin focus and fullscreen data, and running-program matching for automatic bypass.
- **IPC**: a Unix socket or D-Bus interface between the two, limited to the logged-in user. The agent sends settings and bypass state; the daemon sends blocked events and statistics.
- **Device access**: the daemon runs as a dedicated service user with access only to `/dev/uinput` and the input devices it grabs. Do not grant the desktop user access to all input devices (a `uaccess` rule), which would let any program in the session read keystrokes.
- **Settings**: a single Linux settings file with a defined location and owner, read by the daemon and edited through the agent.

## Scope

Parity covers keyboard and mouse filtering, tuning, diagnostics, shortcuts, automatic bypass, tray behavior, and start at login. Use the upstream source as the behavioral reference, including settings exposed through `config.txt`. [Upstream README](https://github.com/FreneticLLC/KeyboardChatterBlocker/blob/master/README.md) · [Upstream filter](https://github.com/FreneticLLC/KeyboardChatterBlocker/blob/master/KeyboardChatterBlocker/KeyBlocker.cs)

## Implementation

- [x] **Port the filter and its defaults as a pure, tested crate.** Preserve global and per-key thresholds, zero-threshold overrides, minimum chatter time, press- or release-based timing, and the option for another key to reset the timeout. Cover mouse buttons and scroll-wheel direction changes. Never treat a key repeat event (value 2) as a new press. Unit-test it with recorded event sequences: chatter, fast legitimate double letters such as "ll", held modifiers, and wheel reversal.

  The `chatter-filter` crate and synthetic event-sequence tests are in place. Hardware acceptance confirmed the filter on real chatter: diagnostics recorded the timing of natural F and L chatter. No raw evdev capture was added to the tests.
- [x] **Prove input forwarding and recovery on Arch/CachyOS.** Settle the daemon/agent split, IPC, and device access before writing the forwarding code. Start with a foreground CLI on one selected keyboard, grabbing only the keyboard, with a second keyboard or SSH available. Then verify:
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
  after the test. After a later CachyOS suspend and resume, the installed
  daemon reported `resume_from_suspend` with zero forwarded devices. Suspend while
  actively forwarding was later fixed and verified in `0.1.0-3`.
  The CachyOS kernel removed an isolated uinput device when its owner received
  `SIGKILL`. The test emitted no input events.
  Natural chatter, physical mouse forwarding, and recovery after killing the
  service were later verified. See CachyOS acceptance through 0.1.0-3.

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
  supports optional playback through PipeWire. Playback from a blocked
  hardware event was verified during v1 acceptance.

- [x] **Implement automatic bypass.** The desktop agent matches running programs by executable and uses KWin reports over D-Bus for focused-app and fullscreen rules. The desktop status shows the matched rule. Live Plasma Wayland checks with a separate daemon verified that all three rules activate and clear, and that the daemon restores filtering after the agent exits unexpectedly. Physical forwarding during bypass was verified during v1 acceptance. X11/EWMH support is deferred. [KWin scripting API](https://develop.kde.org/docs/plasma/kwin/api/) · [X11 EWMH specification](https://specifications.freedesktop.org/wm/latest-single/)
- [x] **Add shortcuts, tray, and login startup.** Handle all shortcuts in the daemon, since it already sees every key: toggle, enable, disable, temporary enable and disable, show or hide, and hold-to-block. This trades away configuring them in KDE's shortcut settings. Implement the tray as a StatusNotifierItem with a crate such as `ksni`, and check early that the GPUI agent can keep running with no window open. Reproduce start hidden, close to tray, hide tray icon, and quit. Start the daemon as a systemd system unit and the agent through XDG autostart or a systemd user unit. [Status Notifier specification](https://specifications.freedesktop.org/status-notifier-item/latest/)
  The daemon supports all seven shortcut actions. The desktop editor imports
  supported Windows bindings and accepts Linux evdev chords. Hold to block
  preserves the releases of already forwarded presses. On Plasma Wayland, an
  isolated agent verified start-hidden behavior, StatusNotifierItem
  registration and hide/show, window close with both close-to-tray settings,
  reopening via the launcher, and quit requesting device release. Physical
  shortcut presses and a fresh graphical login passed during acceptance.

- [x] **Package and verify v1.** Build an Arch `PKGBUILD` that installs the service user, the device-access rules, and both units. Run the upstream feature checklist on the test PC and verify that service stop and package removal restore direct keyboard and mouse input. Retain the upstream MIT notice for reused material.

  The Arch package includes the daemon, system unit, dedicated account, udev
  access rules, and upstream license. Live installation on CachyOS verified
  that the dedicated account receives read/write access to uinput and read
  access to the sole enrolled keyboard interface. The updated Arch archive
  also includes the desktop executable, launcher, and XDG autostart entry.
  A temporary pacman root verified a fresh install, upgrade from `0.1.0-1`
  with enrollment preserved, desktop entry validation, and removal with the
  modified enrollment saved as `devices.toml.pacsave`. The isolated test
  skipped host dependencies, hooks and scriptlets. The live upgrade on
  CachyOS preserved the YUNZII enrollment. After the service restarted, the
  packaged desktop app opened after reading settings and successfully
  requested release on quit. The YUNZII typed normally with forwarding
  active on `0.1.0-2`. Diagnostics recorded one H press blocked at 94 ms
  under the 100 ms threshold. The cause of the second press is unknown.
  The emergency shortcut released the YUNZII, and typing continued without
  incrementing the daemon's stats.
  Live removal on `0.1.0-3` and the remaining physical acceptance checks passed. [Upstream license](https://github.com/FreneticLLC/KeyboardChatterBlocker/blob/master/LICENSE.txt)

## CachyOS acceptance through 0.1.0-3

- [x] Upgrade to `0.1.0-2` and restart the service. Confirm the daemon starts
  released, retains the YUNZII enrollment, and responds to the packaged
  desktop controls.
- [x] Keep an independent input path available. Check deliberate rapid key
  presses and legitimate double letters, held modifiers and repeat, each
  configured shortcut, and actual key forwarding during automatic bypass.
  Verify diagnostics and optional sound from a blocked event. Save a
  reproduction of natural chatter if it occurs.
  With the YUNZII and Razer forwarding and a 100 ms global threshold, normal
  typing of double letters, held Shift, Ctrl chords and key repeat all
  behaved normally. Likely natural chatter occurred during ordinary typing:
  the daemon blocked an F press 96 ms after the previous one
  (`unix_ms` 1797005278760) and an L press after 78 ms (1797005321335).
  Diagnostics recorded both. No raw evdev capture was taken.
  Physical shortcut presses on the YUNZII passed for all seven actions:
  toggle twice, disable, enable, temporary bypass and its end (deliberate
  rapid H presses were blocked at 87–99 ms only outside the bypass),
  show/hide (two `window_toggles`), and Right Ctrl hold to block. The
  original settings were then restored.
  With a temporary `bypass_programs = ["sleep"]` rule and the packaged desktop
  app running, starting `sleep` turned filtering off. The YUNZII kept typing
  through the daemon while the bypass was active. Filtering was restored
  automatically after the process exited. The configured `chatter.wav` played
  through the desktop app when the daemon blocked a physical H press.
- [x] Enroll the physical mouse's relative interface and check motion, buttons,
  scrolling and wheel reversals. Verify that its separate keyboard interfaces
  remain available for direct input unless explicitly enrolled.
  The Razer DeathAdder V2 relative interface (`1532:0084`,
  `usb-0000:10:00.0-5.1/input0`) was enrolled alongside the preserved YUNZII
  entry. udev granted the `chatter` account read access only to that node.
  The mouse's keyboard-type and other interfaces received no ACL entry, so they
  remain direct. With forwarding active and default settings, motion, left,
  right, middle and both side buttons, and scrolling in both directions all
  forwarded with nothing blocked. A temporary 150 ms threshold on
  `BTN_MIDDLE` and `wheel_change` blocked 1 of 9 fast middle clicks at 149 ms
  and 9 of 40 wheel reversals at 57–138 ms. Slow reversals passed. The
  original settings were then restored and the devices released.
- [x] With forwarding active, confirm suspend and resume, service stop, and
  service termination by `SIGKILL` all restore direct input. After each test,
  check that neither keyboard nor mouse has a stuck input.
  With the YUNZII and Razer forwarding, `systemctl stop chatter.service`
  restored direct keyboard and mouse input. In a second run, Left Shift was
  held on the YUNZII while `systemctl kill -s SIGKILL` killed the service.
  The unit ended `failed (Result: signal)`. After Shift was released, the
  YUNZII typed lowercase, so no key stayed held. The mouse kept working.
  The service restarted cleanly and released.
  **Suspend failed.** During `systemctl suspend`, systemd killed the daemon
  with `Watchdog timeout (limit 5s)` as tasks thawed. Kernel timestamps show
  4.1 s of monotonic time from `PM: suspend entry` (28131.895) to `Restarting
  tasks: Done` (28135.998), while user space was frozen. The daemon pings
  every 2.5 s, so any ping more than about 0.9 s before the freeze expires
  during device suspend and resume. This does not depend on forwarding; the
  earlier idle suspend survived by timing. The unit has no `Restart=`, so the
  daemon stays down until it is started manually.
  `0.1.0-3` fixes this. The daemon holds a logind sleep delay lock. Before
  sleep it releases the devices and raises the watchdog timeout, then closes
  the lock. On wake it restores the 5 s timeout and takes a new lock. The unit
  also gained `Restart=on-failure`. After the live upgrade, `systemd-inhibit
  --list` showed the daemon's delay lock. A suspend while forwarding then
  spent 3.6 s of monotonic time in device suspend and resume. The daemon kept
  its PID with no watchdog kill, reported `resume_from_suspend`, and held a
  new lock. Keyboard and mouse input worked directly after wake, and
  forwarding worked again after `resume`.
- [x] Verify desktop autostart at a fresh Plasma Wayland login. Remove the
  package and verify direct keyboard and mouse input, service shutdown, and
  revocation of the daemon's device ACLs.
  After enabling `chatter.service` and rebooting into `0.1.0-3`, the service
  started at boot and held its sleep delay lock. At Plasma Wayland login, XDG
  autostart launched `chatter-desktop --autostart` and its window agent. The
  daemon was released with reason `seat_changed`, because the login changed
  the active seat session after the boot-time start. The daemon's ACL entries
  were limited to `/dev/uinput` (rw) and the two enrolled interfaces (r).
  With the YUNZII and Razer forwarding, `pacman -R chatter-daemon` stopped and
  disabled the service and removed the unit, saving the two-device
  enrollment as `devices.toml.pacsave`. Afterwards the keyboard typed
  directly. There was no daemon process, `/run/chatter`, sleep lock, or
  `Chatter filtered input` device, and no input node kept a `chatter` ACL
  entry. The running desktop app stayed open, since package scriptlets do not
  stop user-session processes. Reinstalling `0.1.0-3` and restoring the
  `.pacsave` brought back both enrolled devices, the three expected ACL
  entries and the sleep lock.
