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

The kernel keeps advancing the monotonic clock while it suspends and resumes
devices with user space frozen. On the test PC this took 4.1 s, enough to
expire the 5 s watchdog. The daemon therefore holds a logind delay inhibitor.
On `PrepareForSleep` it releases the devices, raises the watchdog timeout to
30 minutes so hibernation also fits, refuses resume, and only then closes the
lock. When logind reports wake-up, it restores the 5 s timeout and takes a
new lock. A jump of boot time past monotonic time also restores the timeout,
in case the wake-up signal is lost. The unit restarts on failure, and a
restarted daemon starts released.


## Keyboard shortcuts and desktop lifecycle

The daemon matches shortcut chords against physical key state from enrolled
nodes, before chatter filtering. A repeat cannot reactivate a chord. Removing
a device clears its held keys. Toggle, enable and disable commit through the
same atomic settings writer as the agent. The settings editor includes its
last saved settings in the apply request, so a shortcut cannot race the
editor into overwriting a change. Temporary bypass clears when forwarding is
released. Hold to block preserves releases for forwarded presses and keeps the
emergency release available.

The agent owns the StatusNotifierItem and the session D-Bus control name.
It starts the GPUI window in a child process because GPUI stops its Linux
event loop when the last window closes. The agent continues handling bypass
and sound while the window is closed. A second launcher invocation asks the
existing agent to show the window. A pipe lets the agent close the child and
ensures the child exits when the agent goes away. The XDG login entry starts
the agent in the graphical session.
