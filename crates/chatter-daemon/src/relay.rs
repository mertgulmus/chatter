use std::{
    collections::HashSet,
    io,
    os::fd::AsRawFd,
    time::{Duration, Instant, UNIX_EPOCH},
};

use chatter_filter::{Decision, Filter, Input, Settings};
use evdev::{raw_stream::RawDevice, uinput::VirtualDevice, EventType, InputEvent, KeyCode};

use crate::{
    device::{create_output, Device, Kind},
    frame::{Frame, InputPolicy},
};

const REGISTER_DELAY: Duration = Duration::from_millis(500);
const EMERGENCY: [KeyCode; 3] = [
    KeyCode::KEY_LEFTCTRL,
    KeyCode::KEY_LEFTALT,
    KeyCode::KEY_ESC,
];

nix::ioctl_write_ptr!(set_clock, b'E', 0xa0, libc::c_int);

pub struct PendingRelay {
    source: RawDevice,
    output: VirtualDevice,
    ready_at: Instant,
}

impl PendingRelay {
    pub fn new(device: &Device, kind: Kind) -> io::Result<Self> {
        let source = device.open()?;
        // SAFETY: source is a live evdev descriptor. The ioctl reads one clock ID.
        unsafe { set_clock(source.as_raw_fd(), &libc::CLOCK_MONOTONIC)? };
        let output = create_output(&source, kind)?;
        Ok(Self {
            source,
            output,
            ready_at: Instant::now() + REGISTER_DELAY,
        })
    }

    pub fn try_grab(&mut self) -> io::Result<bool> {
        if Instant::now() < self.ready_at {
            return Ok(false);
        }
        let drained = match self.source.fetch_events() {
            Ok(events) => events.count() == 0,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => true,
            Err(error) => return Err(error),
        };
        if !drained || self.source.get_key_state()?.iter().next().is_some() {
            return Ok(false);
        }
        self.source.grab()?;
        if self.source.get_key_state()?.iter().next().is_none() {
            return Ok(true);
        }
        self.source.ungrab()?;
        Ok(false)
    }

    pub fn into_relay(self, settings: Settings) -> Relay {
        Relay {
            source: self.source,
            output: self.output,
            physical_down: HashSet::new(),
            forwarded_down: HashSet::new(),
            filter: Filter::new(settings),
            frame: Frame::default(),
            forwarded: Vec::new(),
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
pub enum RelayOutcome {
    Continue,
    Emergency,
}

pub struct Relay {
    source: RawDevice,
    output: VirtualDevice,
    physical_down: HashSet<KeyCode>,
    forwarded_down: HashSet<KeyCode>,
    filter: Filter,
    frame: Frame,
    forwarded: Vec<InputEvent>,
}

impl Relay {
    pub fn source(&self) -> &RawDevice {
        &self.source
    }

    pub fn set_settings(&mut self, settings: Settings) {
        self.filter.set_settings(settings);
    }

    pub fn step(
        &mut self,
        mut control: impl FnMut(Option<InputEvent>) -> Option<InputPolicy>,
        mut observe: impl FnMut(Input, Decision),
    ) -> io::Result<RelayOutcome> {
        drain_batches(|| {
            let events = match self.source.fetch_events() {
                Ok(events) => events,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    return Ok(Batch::Empty);
                }
                Err(error) => return Err(error),
            };
            for event in events {
                if emergency_pressed(event, &mut self.physical_down) {
                    return Ok(Batch::Emergency);
                }
                if !self.frame.push(event)? {
                    continue;
                }
                let timestamp = event
                    .timestamp()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default();
                self.frame.filter_into(
                    &mut self.filter,
                    timestamp,
                    &mut self.forwarded,
                    &mut control,
                    &mut observe,
                );
                if !self.forwarded.is_empty() {
                    for &event in &self.forwarded {
                        track_key(event, &mut self.forwarded_down);
                    }
                    self.output.emit(&self.forwarded)?;
                }
            }
            Ok(Batch::Processed)
        })
    }
}

// Limit work per device so a continuous stream cannot starve the keyboard,
// control socket, or watchdog. Readable descriptors wake the next poll immediately.
const MAX_BATCHES: usize = 16;

enum Batch {
    Empty,
    Processed,
    Emergency,
}

fn drain_batches(mut read: impl FnMut() -> io::Result<Batch>) -> io::Result<RelayOutcome> {
    for _ in 0..MAX_BATCHES {
        match read()? {
            Batch::Empty => break,
            Batch::Emergency => return Ok(RelayOutcome::Emergency),
            Batch::Processed => {}
        }
    }
    Ok(RelayOutcome::Continue)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drains_bursts_but_yields_under_continuous_input() {
        let mut burst = [Batch::Processed, Batch::Processed, Batch::Empty].into_iter();
        assert_eq!(
            drain_batches(|| Ok(burst.next().unwrap())).unwrap(),
            RelayOutcome::Continue
        );
        assert!(burst.next().is_none());

        let mut reads = 0;
        drain_batches(|| {
            reads += 1;
            assert!(reads <= MAX_BATCHES);
            Ok(Batch::Processed)
        })
        .unwrap();
        assert_eq!(reads, MAX_BATCHES);
    }

    #[test]
    fn emergency_stops_the_drain_immediately() {
        let mut burst = [Batch::Processed, Batch::Emergency].into_iter();
        assert_eq!(
            drain_batches(|| Ok(burst.next().unwrap())).unwrap(),
            RelayOutcome::Emergency
        );
    }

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
