use std::{
    collections::{BTreeMap, HashSet},
    io,
    os::fd::AsRawFd,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant, UNIX_EPOCH},
};

use chatter_filter::{Button, Decision, Filter, Input, Settings};
use evdev::{raw_stream::RawDevice, uinput::VirtualDevice, EventType, InputEvent, KeyCode};
use signal_hook::{
    consts::signal::{SIGHUP, SIGINT, SIGTERM},
    flag,
};

use crate::{
    device::{create_output, Device, Identity, Kind},
    frame::Frame,
};

const POLL_INTERVAL: Duration = Duration::from_millis(100);
const REGISTER_DELAY: Duration = Duration::from_millis(500);
const EMERGENCY: [KeyCode; 3] = [
    KeyCode::KEY_LEFTCTRL,
    KeyCode::KEY_LEFTALT,
    KeyCode::KEY_ESC,
];

nix::ioctl_write_ptr!(set_clock, b'E', 0xa0, libc::c_int);

pub struct Options {
    pub identity: Identity,
    pub kind: Kind,
    pub name: Option<String>,
    pub seconds: u32,
    pub watch: bool,
    pub diagnostics: bool,
}

pub fn run(options: Options, settings: Settings) -> io::Result<()> {
    let Options {
        identity,
        kind,
        name,
        seconds,
        watch,
        diagnostics,
    } = options;
    let stop = Stop::new(seconds)?;
    eprintln!(
        "Probe expires in {seconds}s. Release with Ctrl+C, SIGTERM, or Left Ctrl+Left Alt+Esc on the selected keyboard."
    );
    let mut matched = false;
    while !stop.requested()? {
        let devices = Device::list()?;
        let mut candidates = devices.iter().filter(|device| {
            device.identity == identity
                && device.kind == Some(kind)
                && name.as_deref().is_none_or(|name| device.name == name)
        });
        let Some(device) = candidates.next() else {
            if !watch && !matched {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "no physical device matches that identity",
                ));
            }
            thread::sleep(POLL_INTERVAL);
            continue;
        };
        if candidates.next().is_some() {
            return Err(io::Error::other(
                "multiple devices match that identity and kind. Specify --name",
            ));
        }
        matched = true;
        match relay(device, kind, settings.clone(), &stop, diagnostics) {
            Ok(()) => return Ok(()),
            Err(error) if disconnected(&error) && watch => {
                eprintln!("Source disconnected. Waiting for the same device.");
                thread::sleep(POLL_INTERVAL);
            }
            Err(error) => return Err(error),
        }
    }
    if !matched && !stop.signaled.load(Ordering::Relaxed) {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "no physical device appeared before the deadline",
        ));
    }
    Ok(())
}

fn relay(
    device: &Device,
    kind: Kind,
    settings: Settings,
    stop: &Stop,
    show_diagnostics: bool,
) -> io::Result<()> {
    let mut source = device.open()?;
    // SAFETY: source is a live evdev descriptor. The ioctl reads one clock ID.
    unsafe { set_clock(source.as_raw_fd(), &libc::CLOCK_MONOTONIC)? };
    let output = create_output(&source, kind)?;
    // Give the desktop time to register the output while physical input
    // remains available. The evdev descriptor is opened before this delay.
    thread::sleep(REGISTER_DELAY);
    eprintln!(
        "Waiting for all keys and buttons on {} to be released.",
        device.name
    );
    if !grab_idle(&mut source, stop)? {
        return Ok(());
    }

    eprintln!("Forwarding {} from {}.", device.name, device.path.display());
    let mut relay = Relay {
        source,
        output,
        physical_down: HashSet::new(),
        forwarded_down: HashSet::new(),
    };
    let mut diagnostics = show_diagnostics.then(Diagnostics::default);
    let result = relay.run(Filter::new(settings), stop, diagnostics.as_mut());
    drop(relay);
    if let Some(diagnostics) = diagnostics {
        diagnostics.print();
    }
    result
}

fn grab_idle(source: &mut RawDevice, stop: &Stop) -> io::Result<bool> {
    while !stop.requested()? {
        let drained = match source.fetch_events() {
            Ok(events) => events.count() == 0,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => true,
            Err(error) => return Err(error),
        };
        if drained && source.get_key_state()?.iter().next().is_none() {
            source.grab()?;
            if source.get_key_state()?.iter().next().is_none() {
                return Ok(true);
            }
            source.ungrab()?;
        }
        poll(source, POLL_INTERVAL)?;
    }
    Ok(false)
}

struct Relay {
    source: RawDevice,
    output: VirtualDevice,
    physical_down: HashSet<KeyCode>,
    forwarded_down: HashSet<KeyCode>,
}

impl Relay {
    fn run(
        &mut self,
        mut filter: Filter,
        stop: &Stop,
        mut diagnostics: Option<&mut Diagnostics>,
    ) -> io::Result<()> {
        let mut frame = Frame::default();
        let mut forwarded = Vec::new();
        while !stop.requested()? {
            if !poll(&self.source, POLL_INTERVAL)? {
                continue;
            }
            let events = match self.source.fetch_events() {
                Ok(events) => events,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
                Err(error) => return Err(error),
            };
            for event in events {
                if emergency_pressed(event, &mut self.physical_down) {
                    eprintln!("Emergency release activated.");
                    return Ok(());
                }
                if !frame.push(event)? {
                    continue;
                }
                let timestamp = event
                    .timestamp()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default();
                frame.filter_into(&mut filter, timestamp, &mut forwarded, |input, decision| {
                    if let Some(diagnostics) = diagnostics.as_deref_mut() {
                        diagnostics.observe(input, decision);
                    }
                });
                if !forwarded.is_empty() {
                    for &event in &forwarded {
                        track_key(event, &mut self.forwarded_down);
                    }
                    self.output.emit(&forwarded)?;
                }
            }
        }
        Ok(())
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        let releases: Vec<_> = self
            .forwarded_down
            .iter()
            .map(|code| InputEvent::new(EventType::KEY.0, code.0, 0))
            .collect();
        if !releases.is_empty() {
            let _ = self.output.emit(&releases);
        }
        let _ = self.source.ungrab();
    }
}

#[derive(Default)]
struct Diagnostics {
    counts: BTreeMap<String, (u64, u64)>,
}

impl Diagnostics {
    fn observe(&mut self, input: Input, decision: Decision) {
        let name = match input {
            Input::Button(Button::Key(code) | Button::Mouse(code)) => {
                format!("{:?}", KeyCode(code))
            }
            Input::VerticalWheel => String::from("wheel_change"),
        };
        let (forwarded, blocked) = self.counts.entry(name.clone()).or_default();
        match decision {
            Decision::Forward => *forwarded += 1,
            Decision::Chatter { elapsed } => {
                *blocked += 1;
                eprintln!(
                    "Blocked {name} after {:.3} ms.",
                    elapsed.as_secs_f64() * 1000.0
                );
            }
            Decision::Suppress => {}
        }
    }

    fn print(self) {
        for (name, (forwarded, blocked)) in self.counts {
            eprintln!("{name}  forwarded={forwarded}  blocked={blocked}");
        }
    }
}

fn emergency_pressed(event: InputEvent, down: &mut HashSet<KeyCode>) -> bool {
    track_key(event, down);
    event.event_type() == EventType::KEY
        && event.value() == 1
        && EMERGENCY.contains(&KeyCode(event.code()))
        && EMERGENCY.iter().all(|key| down.contains(key))
}

fn track_key(event: InputEvent, down: &mut HashSet<KeyCode>) {
    if event.event_type() == EventType::KEY {
        let code = KeyCode(event.code());
        match event.value() {
            0 => {
                down.remove(&code);
            }
            1 => {
                down.insert(code);
            }
            _ => {}
        }
    }
}

fn disconnected(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
        || matches!(error.raw_os_error(), Some(libc::ENODEV | libc::ENXIO))
}

fn poll(device: &RawDevice, interval: Duration) -> io::Result<bool> {
    let mut fd = libc::pollfd {
        fd: device.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: fd points to an initialized one-element pollfd array.
    let result = unsafe { libc::poll(&mut fd, 1, interval.as_millis() as libc::c_int) };
    if result < 0 {
        let error = io::Error::last_os_error();
        return match error.kind() {
            io::ErrorKind::Interrupted => Ok(false),
            _ => Err(error),
        };
    }
    if fd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
        return Err(io::Error::from_raw_os_error(libc::ENODEV));
    }
    Ok(fd.revents & libc::POLLIN != 0)
}

struct Stop {
    signaled: Arc<AtomicBool>,
    started: Instant,
    boot_started: Duration,
    timeout: Duration,
}

impl Stop {
    fn new(seconds: u32) -> io::Result<Self> {
        let signaled = Arc::new(AtomicBool::new(false));
        for signal in [SIGHUP, SIGINT, SIGTERM] {
            flag::register(signal, Arc::clone(&signaled))?;
        }
        let stop = Self {
            signaled,
            started: Instant::now(),
            boot_started: boot_time()?,
            timeout: Duration::from_secs(u64::from(seconds)),
        };
        // SAFETY: process-wide deadline for this single-probe CLI. SIGALRM
        // has its default action so a stalled relay still loses its grab.
        unsafe { libc::alarm(seconds + 2) };
        Ok(stop)
    }

    fn requested(&self) -> io::Result<bool> {
        let elapsed = self.started.elapsed();
        let boot_elapsed = boot_time()?.saturating_sub(self.boot_started);
        Ok(self.signaled.load(Ordering::Relaxed)
            || elapsed >= self.timeout
            || boot_elapsed.saturating_sub(elapsed) > Duration::from_secs(1))
    }
}

impl Drop for Stop {
    fn drop(&mut self) {
        // SAFETY: disarms the process-wide alarm after all devices are closed.
        unsafe { libc::alarm(0) };
    }
}

fn boot_time() -> io::Result<Duration> {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: time is valid writable storage for CLOCK_BOOTTIME.
    if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut time) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Duration::new(time.tv_sec as u64, time.tv_nsec as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emergency_triggers_only_on_the_complete_chord() {
        let mut down = HashSet::new();
        for (code, value, expected) in [
            (KeyCode::KEY_LEFTCTRL, 1, false),
            (KeyCode::KEY_LEFTALT, 1, false),
            (KeyCode::KEY_ESC, 2, false),
            (KeyCode::KEY_LEFTCTRL, 0, false),
            (KeyCode::KEY_ESC, 1, false),
            (KeyCode::KEY_LEFTCTRL, 1, true),
        ] {
            let event = InputEvent::new(EventType::KEY.0, code.0, value);
            assert_eq!(emergency_pressed(event, &mut down), expected);
        }
    }
}
