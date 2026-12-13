# Linux service design

The privileged daemon owns the selected evdev file descriptors and creates one
uinput device per selected input node. The session agent owns the GPUI window,
tray, KWin integration, and application matching. It has no device access.

## Device access

The packaged service runs as a dedicated `chatter` account. The installed
udev rules grant that account access to uinput and selected physical nodes.
The default policy selects seat0 typing keyboards with letters, space, Enter
and the emergency chord. USB devices with a primary mouse protocol are
excluded from keyboard discovery to avoid grabbing their macro interfaces.
Unusual composite receivers can require a manual selector. Relative mice
require separate opt-in. The helper and daemon share the selection policy.

Missing automatic flags default to false for compatibility with existing
configurations. Manual selectors match vendor, product, phys, uniq and
optionally name. Each type uses either automatic or explicit selection.
While armed, discovery reuses free slots without renumbering other relays.
The daemon rechecks identity after opening the device and before grabbing.
Access is read-only for enrolled evdev nodes and read-write for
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
pairing and the emergency chord. Re-enabling the filter starts a fresh timing
window for buttons and wheel reversals, including presses held across bypass.

The service polls forwarding descriptors with a 5 ms timeout. Each device
can drain up to 16 batches per turn before other devices, IPC and the watchdog
run. The daemon tracks physical keys even with no configured shortcuts.

Opt-in diagnostics are checkpointed every five seconds. At most one background
writer serializes and atomically replaces snapshots. New events accumulate in
memory during a write. Disabled outputs stop receiving events, and the cache
stays available until seat change. The daemon releases devices before waiting
for pending writes on session changes and shutdown. Settings changes still use
synchronous atomic writes.

## Forwarding probe

The foreground probe operates on one selected node. The probe has a
kernel-delivered deadline, a fixed Left Ctrl + Left Alt + Esc release chord,
and signal handling for clean shutdown. The persistent service uses the same
relay with a systemd watchdog. It starts released. A newly launched agent
requests forwarding by default and retries failed requests every three seconds.
The daemon checks the setting and release reason on each startup request.
A manual release, emergency chord or device error requires an explicit resume.
Normal agent quit records a separate reason so the next launch can resume.

The kernel keeps advancing the monotonic clock while it suspends and resumes
devices with user space frozen. On the test PC this took 4.1 s, enough to
expire the 5 s watchdog. The daemon therefore holds a logind delay inhibitor.
On `PrepareForSleep` it releases the devices, raises the watchdog timeout to
30 minutes so hibernation also fits, refuses resume, and only then closes the
lock. When logind reports wake-up, it restores the 5 s timeout and takes a
new lock. A jump of boot time past monotonic time also restores the timeout,
in case the wake-up signal is lost. Wake or cancellation restores forwarding
only if it was armed before sleep. A seat change or client release cancels
that intent. The unit restarts on failure, and a
restarted daemon starts released.


## Keyboard shortcuts and desktop lifecycle

The daemon matches shortcut chords against physical key state from enrolled
nodes, before chatter filtering. Non-hold actions use independent
timing per device and action, including while filtering is bypassed. Their
bounce presses are consumed. Emergency release is checked first in the relay.
A repeat cannot reactivate a chord. Removing
a device clears its held keys. Toggle, enable and disable commit through the
same atomic settings writer as the agent. The settings editor includes its
last saved settings in the apply request, so a shortcut cannot race the
editor into overwriting a change. Temporary bypass clears when forwarding is
released. Hold to block preserves releases for forwarded presses and keeps the
emergency release available.

The agent owns the StatusNotifierItem and the session D-Bus control name.
It starts the GPUI window in a child process because GPUI stops its Linux
event loop when the last window closes. The agent continues handling bypass
and optional sound while the window is closed. Playback defaults to off.
A second launcher invocation asks the
existing agent to show the window. A pipe lets the agent close the child and
ensures the child exits when the agent goes away. The XDG login entry starts
the agent in the graphical session.
