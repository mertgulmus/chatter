# Chatter · Keyboard Chatter Blocker for Linux

Chatter is an independent Rust port of
[KeyboardChatterBlocker](https://github.com/FreneticLLC/KeyboardChatterBlocker),
the original Windows app by Alex “mcmonkey” Goodwin and Frenetic LLC.

**Keyboard chatter** happens when a switch registers multiple presses from
one tap. You press **H** once and get `hh`.

Chatter sends the first press to your app immediately. By default, it blocks
any new press of the same key within **100 ms** of that first press. Holding
a key still repeats normally.

![Configure Keys with separate thresholds for H and Space](docs/keys.png)

## Install on Linux

Chatter is built and tested primarily on **Arch Linux and CachyOS**.
Most hands-on testing has been on CachyOS with KDE Plasma 6 on Wayland.
We also build experimental DEB and RPM packages. Installation and removal
have been tested in Ubuntu 24.04 and Fedora 45 containers. Live keyboard
filtering on those distributions still needs testing.

All packages target x86_64 and require systemd, logind, udev and uinput.
The desktop app needs a working Vulkan driver. Other desktops are untested.
Focused-window and fullscreen bypass require KWin on Plasma Wayland.

> **Before your first test**, keep an SSH session open. Chatter takes exclusive
> control of eligible keyboards, which can include a spare USB keyboard.
> Press **Left Ctrl + Left Alt + Esc** together on one keyboard to release
> all devices. If that fails, run `sudo systemctl stop chatter.service` over SSH.

### Install a prebuilt package

Download the package for your distribution and `SHA256SUMS` from the same
[GitHub release](https://github.com/mertgulmus/chatter/releases). In the
download directory, run the following command and check that your package
is listed as **OK**.

```sh
sha256sum --check --ignore-missing SHA256SUMS
```

Use the command for your distribution, replacing the example filename with
the one you downloaded. The DEB and RPM builds require glibc 2.39 or newer.

| Distribution | Install command |
| --- | --- |
| Arch Linux, CachyOS | `sudo pacman -U ./chatter-daemon-0.1.0-7-x86_64.pkg.tar.zst` |
| Ubuntu 24.04 and compatible Debian-based systems | `sudo apt install ./chatter-daemon_0.1.0-7_amd64.deb` |
| Fedora | `sudo dnf install ./chatter-daemon-0.1.0-7.x86_64.rpm` |

On a fresh install, the package starts `chatter.service` automatically.
For an existing installation, follow the [upgrade steps](docs/guide.md#system-daemon).

### Build from source on Arch Linux or CachyOS

Run these commands as your regular user. If you use rustup, select a stable
Rust toolchain before running `makepkg`.

```sh
sudo pacman -S --needed base-devel git
git clone https://github.com/mertgulmus/chatter.git
cd chatter
makepkg -si
```

The [package recipe](PKGBUILD) installs build dependencies through pacman,
builds the Rust workspace, runs the tests and packages both the desktop app
and the background service.

## First run and tuning

1. Open **Keyboard Chatter Blocker** from the app launcher or run
   `chatter-desktop`. Make sure **Enable** is checked.
2. Type “coffee” and “bookkeeper” at your usual speed. **Chatter Log** shows
   which presses were blocked and how many milliseconds apart they were.
3. In **Configure Keys**, choose **Add Key** to adjust just the affected key.
   Lower its threshold if deliberate double letters disappear. Raise it
   slightly if accidental duplicates still get through.
4. Choose **Save Settings** and try the same words again.

The desktop app starts at login by default. Turn off **Enable** to pause
filtering while keeping input forwarding active. Use **Release** to give
control back to the physical keyboards and **Resume** to start forwarding again.

## How it works

The Rust service reads keyboard events through Linux **evdev**. It grabs each
selected keyboard so applications receive only the events it forwards through
a matching **uinput** virtual keyboard.

With the default settings, the filter measures time from the last accepted
press of each key. Here's what happens when you tap **H** twice and the
first tap bounces.

| Time | Keyboard event | What Chatter does |
| --- | --- | --- |
| 0 ms | First H press | Forwards `h` immediately |
| 8 ms | Switch bounces and registers another H press | Drops the extra press and its release |
| 140 ms | Second deliberate H press | Forwards another `h` |

The result is `hh` instead of `hhh`. Each key has its own timer, so typing
a different letter during that 100 ms window still works.

The service runs under a dedicated `chatter` account. The GPUI desktop app
communicates with it over a Unix socket and needs no direct device access.
The service reads raw input, including passwords. It keeps up to 500 recent
blocked events in memory. Saving logs and statistics to disk is off by default.

## Useful commands

```sh
chatter-daemon list              # List physical input devices
chatter-daemon control status    # Check forwarding and device status
chatter-daemon control release   # Return control to physical devices
chatter-daemon control resume    # Start forwarding again
```

## More information

- [User guide](docs/guide.md) covers shortcuts, app bypass, mouse support, Windows settings import and removal.
- [Service design](DESIGN.md) · [Input privacy](docs/guide.md#input-privacy) · [Security](SECURITY.md)
- [Contributing](CONTRIBUTING.md) · [Beta checklist](docs/release.md) · [Changelog](CHANGELOG.md)
- [MIT license](LICENSE) · [Third-party notices](THIRD_PARTY.md)
