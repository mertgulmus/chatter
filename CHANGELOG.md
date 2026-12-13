# Changelog

## 0.1.0-beta.1 (unreleased)

First Linux beta, packaged as `chatter-daemon 0.1.0-7` for Arch and CachyOS.

- Filter bouncing keyboard presses with a global threshold and per-key
  overrides. Review blocked events, statistics and imported Windows settings.
- Automatically select seat0 typing keyboards, including newly connected
  devices. Mouse buttons and wheel filtering require separate opt-in.
- Control forwarding with a desktop window, tray, shortcuts or CLI.
  Use application rules to bypass filtering, including focused or fullscreen
  windows on Plasma Wayland.
- Release devices on **Left Ctrl + Left Alt + Esc**, seat changes, sleep and
  relay failures. A systemd watchdog supervises the service.
- Keep sound, persistent statistics and CSV logging off by default.

### For testers upgrading local builds

Quit the app, upgrade, restart the service and reopen the app. Existing
settings and manual device policies are preserved. See the [upgrade
instructions](docs/guide.md#system-daemon). The package refreshes device rules
with a bounded wait and includes third-party notices.

### Known limitations

Automatic selection can miss unusual receivers. A global 100 ms threshold
can suppress intentional repeats. Tune affected keys before everyday use.
High-rate mice, fresh installs and recovery across different hardware still
need testing. See the [release checklist](docs/release.md).
