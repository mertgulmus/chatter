use std::{
    collections::{BTreeMap, VecDeque},
    fs::File,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use chatter_filter::{Button, Decision, Input, Settings};
use evdev::KeyCode;
use serde::Serialize;
use serde_json::{json, Value};
use signal_hook::{
    consts::signal::{SIGINT, SIGTERM},
    flag,
};

use crate::{
    device::Device,
    enrollment::Enrollment,
    ipc::{Request, Server, MAX_SETTINGS},
    probe::{boot_time, disconnected},
    relay::{PendingRelay, Relay, RelayOutcome},
    settings::{invalid, read_config, SettingsFile},
    systemd::{self, Watchdog},
};

const DISCOVERY_INTERVAL: Duration = Duration::from_secs(1);
const MAX_RECENT: usize = 64;

enum Node {
    Pending(Box<PendingRelay>),
    Forwarding(Box<Relay>),
}

struct State {
    enrollment: Enrollment,
    nodes: Vec<Option<Node>>,
    settings_path: PathBuf,
    settings_file: SettingsFile,
    filter: Settings,
    armed: bool,
    release_reason: &'static str,
    awaiting_permissions: bool,
    next_discovery: Instant,
    diagnostics: Diagnostics,
}

pub fn run(socket: &Path, enrollment: &Path, settings: PathBuf) -> io::Result<()> {
    let enrollment = Enrollment::load(enrollment)?;
    let settings_file = match read_config(&settings) {
        Ok(text) => SettingsFile::from_toml(&text)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => SettingsFile::default(),
        Err(error) => return Err(error),
    };
    let filter = settings_file.filter_settings()?;
    let stop = Arc::new(AtomicBool::new(false));
    for signal in [SIGINT, SIGTERM] {
        flag::register(signal, Arc::clone(&stop))?;
    }
    let mut server = Server::bind(socket)?;
    let mut watchdog = Watchdog::ready()?;
    let mut state = State {
        nodes: (0..enrollment.devices.len()).map(|_| None).collect(),
        enrollment,
        settings_path: settings,
        settings_file,
        filter,
        armed: false,
        release_reason: "startup",
        awaiting_permissions: false,
        next_discovery: Instant::now(),
        diagnostics: Diagnostics::default(),
    };

    let mut active = systemd::active_session();
    let mut sleep_offset = boot_time()?;
    let monotonic_start = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        let offset = boot_time()?.saturating_sub(monotonic_start.elapsed());
        if offset.saturating_sub(sleep_offset) > Duration::from_millis(100) {
            state.release("resume_from_suspend");
        }
        sleep_offset = offset;

        let session = systemd::active_session();
        if active != session {
            state.release("seat_changed");
            state.diagnostics = Diagnostics::default();
            server.clear();
            active = session;
        }

        if let Err(error) = state.step_devices() {
            eprintln!("Releasing enrolled devices: {error}");
            state.release("device_error");
        }

        server.step(active.as_ref().map(|session| session.uid), |request| {
            state.handle(request, watchdog.is_active())
        })?;
        watchdog.tick()?;
        thread::sleep(Duration::from_millis(if state.armed { 5 } else { 20 }));
    }
    Ok(())
}

impl State {
    fn release(&mut self, reason: &'static str) {
        self.armed = false;
        self.release_reason = reason;
        self.awaiting_permissions = false;
        for node in &mut self.nodes {
            *node = None;
        }
    }

    fn discover(&mut self) -> io::Result<()> {
        self.next_discovery = Instant::now() + DISCOVERY_INTERVAL;
        let devices = Device::list()?;
        self.awaiting_permissions = false;
        for (node, selector) in self.nodes.iter_mut().zip(&self.enrollment.devices) {
            if node.is_some() {
                continue;
            }
            let mut candidates = devices.iter().filter(|device| selector.matches(device));
            if let Some(device) = candidates.next() {
                if candidates.next().is_some() {
                    return Err(invalid(
                        "multiple physical devices match an enrolled selector",
                    ));
                }
                match PendingRelay::new(device, selector.kind) {
                    Ok(pending) => *node = Some(Node::Pending(Box::new(pending))),
                    Err(error) if disconnected(&error) => {}
                    Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                        // Discovery can see a new node before udev has applied its ACL.
                        self.awaiting_permissions = true;
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        Ok(())
    }

    fn step_devices(&mut self) -> io::Result<()> {
        if !self.armed {
            return Ok(());
        }
        if Instant::now() >= self.next_discovery {
            self.discover()?;
        }
        for i in 0..self.nodes.len() {
            let Some(node) = self.nodes[i].take() else {
                continue;
            };
            let result = match node {
                Node::Pending(mut pending) => match pending.try_grab() {
                    Ok(true) => Ok(Node::Forwarding(Box::new(
                        pending.into_relay(self.filter.clone()),
                    ))),
                    Ok(false) => Ok(Node::Pending(pending)),
                    Err(error) => Err(error),
                },
                Node::Forwarding(mut relay) => {
                    match relay.step(|input, decision| self.diagnostics.observe(input, decision)) {
                        Ok(RelayOutcome::Continue) => Ok(Node::Forwarding(relay)),
                        Ok(RelayOutcome::Emergency) => {
                            drop(relay);
                            self.release("emergency_chord");
                            return Ok(());
                        }
                        Err(error) => Err(error),
                    }
                }
            };
            match result {
                Ok(node) => self.nodes[i] = Some(node),
                Err(error) if disconnected(&error) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    fn handle(&mut self, request: Request, supervised: bool) -> io::Result<Value> {
        match request {
            Request::Status => Ok(json!({
                "armed": self.armed,
                "enrolled": self.nodes.len(),
                "forwarding": self.nodes.iter().filter(|node| matches!(node, Some(Node::Forwarding(_)))).count(),
                "filter_enabled": self.filter.enabled,
                "release_reason": (!self.armed).then_some(self.release_reason),
                "watchdog": supervised,
                "awaiting_permissions": self.awaiting_permissions,
            })),
            Request::Settings => Ok(json!(self.settings_file.serialize()?)),
            Request::Apply { toml } => {
                if toml.len() > MAX_SETTINGS {
                    return Err(invalid("settings file is too large"));
                }
                let settings = SettingsFile::from_toml(&toml)?;
                let filter = settings.filter_settings()?;
                self.save_settings(&settings)?;
                self.settings_file = settings;
                self.filter = filter;
                for node in self.nodes.iter_mut().flatten() {
                    if let Node::Forwarding(relay) = node {
                        relay.set_settings(self.filter.clone());
                    }
                }
                Ok(Value::Null)
            }
            Request::Diagnostics => Ok(serde_json::to_value(&self.diagnostics)?),
            Request::Resume => {
                if !supervised {
                    return Err(io::Error::other("grabbing requires the systemd watchdog"));
                }
                if self.nodes.is_empty() {
                    return Err(invalid("no devices are enrolled"));
                }
                self.armed = true;
                self.next_discovery = Instant::now();
                Ok(Value::Null)
            }
            Request::Release => {
                self.release("client_request");
                Ok(Value::Null)
            }
        }
    }

    fn save_settings(&self, settings: &SettingsFile) -> io::Result<()> {
        let parent = self
            .settings_path
            .parent()
            .ok_or_else(|| invalid("settings need a parent directory"))?;
        let text = settings.serialize()?;
        if text.len() > MAX_SETTINGS {
            return Err(invalid("serialized settings file is too large"));
        }
        let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
        temporary.write_all(text.as_bytes())?;
        temporary.as_file().sync_all()?;
        temporary.persist(&self.settings_path)?;
        // The atomic rename is already visible. Keep the live settings in sync even
        // if the filesystem cannot confirm the directory entry is durable.
        if let Err(error) = File::open(parent).and_then(|directory| directory.sync_all()) {
            eprintln!("Could not sync settings directory: {error}");
        }
        Ok(())
    }
}

#[derive(Default, Serialize)]
struct Diagnostics {
    counts: BTreeMap<String, Counts>,
    recent: VecDeque<Blocked>,
}

#[derive(Default, Serialize)]
struct Counts {
    forwarded: u64,
    blocked: u64,
}

#[derive(Serialize)]
struct Blocked {
    input: String,
    elapsed_us: u64,
    unix_ms: u64,
}

impl Diagnostics {
    fn observe(&mut self, input: Input, decision: Decision) {
        if decision == Decision::Suppress {
            return;
        }
        let name = match input {
            Input::Button(Button::Key(code) | Button::Mouse(code)) => {
                format!("{:?}", KeyCode(code))
            }
            Input::VerticalWheel => String::from("wheel_change"),
        };
        let counts = self.counts.entry(name.clone()).or_default();
        match decision {
            Decision::Forward => counts.forwarded = counts.forwarded.saturating_add(1),
            Decision::Chatter { elapsed } => {
                counts.blocked = counts.blocked.saturating_add(1);
                if self.recent.len() == MAX_RECENT {
                    self.recent.pop_front();
                }
                self.recent.push_back(Blocked {
                    input: name,
                    elapsed_us: elapsed.as_micros().try_into().unwrap_or(u64::MAX),
                    unix_ms: SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis()
                        .try_into()
                        .unwrap_or(u64::MAX),
                });
            }
            Decision::Suppress => {}
        }
    }
}
