use std::{
    collections::BTreeMap,
    io,
    os::fd::AsRawFd,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

use chatter_filter::{Button, Decision, Input, Settings};
use evdev::{raw_stream::RawDevice, KeyCode};
use signal_hook::{
    consts::signal::{SIGHUP, SIGINT, SIGTERM},
    flag,
};

use crate::{
    device::{Device, Identity, Kind},
    relay::{PendingRelay, RelayOutcome},
};

const POLL_INTERVAL: Duration = Duration::from_millis(100);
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
    let mut pending = PendingRelay::new(device, kind)?;
    eprintln!(
        "Waiting for all keys and buttons on {} to be released.",
        device.name
    );
    let mut relay = loop {
        if stop.requested()? {
            return Ok(());
        }
        if pending.try_grab()? {
            break pending.into_relay(settings);
        }
        thread::sleep(POLL_INTERVAL);
    };

    eprintln!("Forwarding {} from {}.", device.name, device.path.display());
    let mut diagnostics = show_diagnostics.then(Diagnostics::default);
    let result = (|| {
        while !stop.requested()? {
            if !poll(relay.source(), POLL_INTERVAL)? {
                continue;
            }
            if relay.step(
                |_| None,
                |input, decision| {
                    if let Some(diagnostics) = &mut diagnostics {
                        diagnostics.observe(input, decision);
                    }
                },
            )? == RelayOutcome::Emergency
            {
                eprintln!("Emergency release activated.");
                break;
            }
        }
        Ok(())
    })();
    drop(relay);
    if let Some(diagnostics) = diagnostics {
        diagnostics.print();
    }
    result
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

pub(crate) fn disconnected(error: &io::Error) -> bool {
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

pub(crate) fn boot_time() -> io::Result<Duration> {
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
