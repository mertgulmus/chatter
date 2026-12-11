# Linux service design

The privileged daemon owns the selected evdev file descriptors and creates one
uinput device per selected input node. The session agent owns the GPUI window,
tray, KWin integration, and application matching. It has no device access.

## Device access

The packaged service runs as a dedicated `chatter` account. The installed
udev rules grant that account access to uinput and explicitly enrolled physical
nodes. Enrollment matches each interface by vendor, product, phys and uniq.
Each interface is enrolled separately, including keyboard interfaces exposed
by mice. The udev helper applies a named ACL using the same selectors that the
daemon uses. Access is read-only for enrolled evdev nodes and read-write for
uinput. Unenrolling a node and reapplying the rules removes its ACL. The
desktop account receives no new device grants. Devices under
`/sys/devices/virtual` and the daemon's own uinput devices are excluded.
This covers devices created with uinput. It does not distinguish an emulated
USB device from hardware if the kernel presents it as physical USB input.

## Settings and IPC

The daemon owns `/var/lib/chatter/settings.toml` with private service-account
permissions. The agent reads settings and requests changes through a
versioned Unix stream protocol. The daemon validates updates and atomically
replaces the settings file. Device enrollment is an administrator action.

The service listens on `/run/chatter/agent.sock`. The unprivileged agent can
connect, but the service authenticates each peer using `SO_PEERCRED` and
the active local seat session from logind before accepting requests or
delivering events. Access ends when the session loses the seat. The CLI uses one versioned JSON request and response per Unix stream
connection. Diagnostics expose aggregate counts and a bounded buffer of
blocked events. The daemon clears those records when the active session
changes.

The session agent matches executable names or paths through `/proc`. On Plasma
Wayland, it loads a KWin script that reports the active window's PID and
fullscreen state over the session bus. The agent accepts reports from KWin's
unique bus name and sends the matching rule to the daemon through the existing
seat-authorized socket. The daemon checks the rule against saved settings and
expires reports after three seconds without renewal. Bypass changes the
effective filter while the relay keeps forwarding and preserves press/release
pairing and the emergency chord.

## Forwarding probe

The foreground probe operates on one selected node. The probe has a
kernel-delivered deadline, a fixed Left Ctrl + Left Alt + Esc release chord,
and signal handling for clean shutdown. The persistent service uses the same
relay with a systemd watchdog. It starts released and requires an explicit
resume from the active session before grabbing. An emergency release leaves
all enrolled devices ungrabbed until the user resumes forwarding.
