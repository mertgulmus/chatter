use std::{
    io,
    os::fd::AsFd,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

use chatter_client::{
    protocol::{BypassReason, Request, Status, MAX_SETTINGS},
    settings::{invalid, read_config, SettingsFile, MOUSE_BUTTONS},
    shortcuts,
};
use chatter_filter::{Button, Input, Settings};
use nix::poll::{poll, PollFd, PollFlags};
use serde_json::{json, Value};
use signal_hook::{
    consts::signal::{SIGINT, SIGTERM},
    flag,
};

use crate::{
    device::Device,
    diagnostics::{write_atomic, History},
    enrollment::{Enrollment, MAX_NODES},
    frame::InputPolicy,
    ipc::Server,
    probe::{boot_time, disconnected},
    relay::{PendingRelay, Relay, RelayOutcome},
    shortcuts::Shortcuts,
    sleep::{self, SleepEvent},
    systemd::{self, Watchdog},
};

const DISCOVERY_INTERVAL: Duration = Duration::from_secs(1);
const SAVE_INTERVAL: Duration = Duration::from_secs(5);
const BYPASS_TIMEOUT: Duration = Duration::from_secs(3);
/// Watchdog timeout while sleep is pending. Device suspend, resume and
/// hibernation image writes advance the monotonic clock with user space frozen.
const SLEEP_WATCHDOG: Duration = Duration::from_secs(30 * 60);

enum Node {
    Pending(Box<PendingRelay>),
    Forwarding(Box<Relay>),
}

struct State {
    enrollment: Enrollment,
    nodes: Vec<Option<Node>>,
    // Fixed selector slots come first. Automatic slots keep stable shortcut
    // state across unrelated hotplug events and are reused after disconnect.
    automatic_paths: Vec<PathBuf>,
    settings_path: PathBuf,
    settings_file: SettingsFile,
    filter: Settings,
    shortcuts: Shortcuts,
    bypass: Option<(BypassReason, Instant)>,
    armed: bool,
    sleeping: bool,
    /// Forwarding was armed when sleep began and resumes on wake.
    resume_after_sleep: bool,
    release_reason: &'static str,
    awaiting_permissions: bool,
    next_discovery: Instant,
    diagnostics: History,
}

pub fn run(socket: &Path, enrollment: &Path, settings: PathBuf) -> io::Result<()> {
    let enrollment = Enrollment::load(enrollment)?;
    let settings_file = match read_config(&settings) {
        Ok(text) => SettingsFile::from_toml(&text)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let mut defaults = SettingsFile::default();
            defaults.enabled = enrollment.automatic_keyboards;
            defaults
        }
        Err(error) => return Err(error),
    };
    let filter = settings_file.filter_settings()?;
    let mut shortcuts = Shortcuts::default();
    shortcuts.configure(shortcuts::compile(&settings_file.shortcuts)?, &filter);
    let state_directory = settings
        .parent()
        .ok_or_else(|| invalid("settings need a parent directory"))?
        .to_owned();
    let stop = Arc::new(AtomicBool::new(false));
    for signal in [SIGINT, SIGTERM] {
        flag::register(signal, Arc::clone(&stop))?;
    }
    let mut server = Server::bind(socket)?;
    let mut state = State {
        automatic_paths: Vec::new(),
        nodes: (0..enrollment.devices.len()).map(|_| None).collect(),
        enrollment,
        settings_path: settings,
        settings_file,
        filter,
        shortcuts,
        bypass: None,
        armed: false,
        sleeping: false,
        resume_after_sleep: false,
        release_reason: "startup",
        awaiting_permissions: false,
        next_discovery: Instant::now(),
        diagnostics: History::default(),
    };

    let mut active = systemd::active_session();
    state.diagnostics.switch_session(
        &state_directory,
        active.as_ref().map(|session| session.uid),
        &state.settings_file,
    );
    let sleep_events = sleep::monitor();
    let mut watchdog = Watchdog::ready()?;
    let mut next_save = Instant::now() + SAVE_INTERVAL;
    let mut sleep_offset = boot_time()?;
    let monotonic_start = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        let offset = boot_time()?.saturating_sub(monotonic_start.elapsed());
        if offset.saturating_sub(sleep_offset) > Duration::from_millis(100) {
            // Devices were reset while asleep, so reopen them before resuming.
            state.resume_after_sleep |= state.armed;
            if state.armed || state.resume_after_sleep {
                state.release("resume_from_suspend");
            }
            state.set_bypass(None);
            state.sleeping = false;
            watchdog.set_timeout(None)?;
            state.wake();
        }
        sleep_offset = offset;

        while let Ok(event) = sleep_events.try_recv() {
            match event {
                SleepEvent::Preparing(lock) => {
                    if state.armed {
                        state.resume_after_sleep = true;
                        state.release("prepare_for_sleep");
                    }
                    state.set_bypass(None);
                    state.sleeping = true;
                    watchdog.set_timeout(Some(SLEEP_WATCHDOG))?;
                    // Closing the lock lets logind proceed.
                    drop(lock);
                }
                SleepEvent::Resumed => {
                    state.sleeping = false;
                    watchdog.set_timeout(None)?;
                    state.wake();
                }
            }
        }

        let session = systemd::active_session();
        if active != session {
            state.resume_after_sleep = false;
            state.release("seat_changed");
            state.set_bypass(None);
            server.clear();
            state.diagnostics.switch_session(
                &state_directory,
                session.as_ref().map(|session| session.uid),
                &state.settings_file,
            );
            active = session;
        }
        if state
            .bypass
            .as_ref()
            .is_some_and(|(_, until)| Instant::now() >= *until)
        {
            state.set_bypass(None);
        }

        if let Err(error) = state.step_devices() {
            eprintln!("Releasing enrolled devices: {error}");
            state.release("device_error");
        }

        server.step(active.as_ref().map(|session| session.uid), |request| {
            state.handle(request, watchdog.is_active())
        })?;
        watchdog.tick()?;
        if Instant::now() >= next_save {
            state.diagnostics.checkpoint();
            next_save = Instant::now() + SAVE_INTERVAL;
        }
        state.wait_for_input()?;
    }
    state.release("shutdown");
    state.diagnostics.flush()
}

impl State {
    fn effective_filter(&self) -> Settings {
        let mut filter = self.filter.clone();
        filter.enabled &= self.bypass.is_none() && !self.shortcuts.temporary_bypass;
        filter
    }

    fn refresh_filter(&mut self) {
        let filter = self.effective_filter();
        for node in self.nodes.iter_mut().flatten() {
            if let Node::Forwarding(relay) = node {
                relay.set_settings(filter.clone());
            }
        }
    }

    fn set_bypass(&mut self, reason: Option<BypassReason>) {
        let was_bypassed = self.bypass.is_some();
        self.bypass = reason.map(|reason| (reason, Instant::now() + BYPASS_TIMEOUT));
        if self.bypass.is_some() != was_bypassed {
            self.refresh_filter();
        }
    }

    fn arm(&mut self) {
        self.armed = true;
        self.next_discovery = Instant::now();
    }

    /// Resumes forwarding that sleep interrupted.
    fn wake(&mut self) {
        if std::mem::take(&mut self.resume_after_sleep) && !self.armed {
            self.arm();
        }
    }

    fn release(&mut self, reason: &'static str) {
        self.armed = false;
        self.release_reason = reason;
        self.awaiting_permissions = false;
        self.shortcuts.clear_devices();
        self.nodes.truncate(self.enrollment.devices.len());
        self.automatic_paths.clear();
        self.nodes.fill_with(|| None);
    }

    fn discover(&mut self) -> io::Result<()> {
        self.next_discovery = Instant::now() + DISCOVERY_INTERVAL;
        let devices = Device::list()?;
        self.awaiting_permissions = false;
        self.discover_automatic(&devices);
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

    fn discover_automatic(&mut self, devices: &[Device]) {
        let fixed = self.enrollment.devices.len();
        let automatic = &mut self.nodes[fixed..];
        for (slot, path) in self.automatic_paths.iter().enumerate() {
            if automatic[slot].is_some()
                && !devices
                    .iter()
                    .any(|d| d.path == *path && self.enrollment.automatic(d))
            {
                automatic[slot] = None;
                self.shortcuts.disconnect(fixed + slot);
            }
        }
        for device in devices.iter().filter(|d| self.enrollment.automatic(d)) {
            if self
                .automatic_paths
                .iter()
                .enumerate()
                .any(|(slot, path)| *path == device.path && self.nodes[fixed + slot].is_some())
            {
                continue;
            }
            let slot = self.nodes[fixed..]
                .iter()
                .position(Option::is_none)
                .unwrap_or(self.automatic_paths.len());
            if fixed + slot >= MAX_NODES {
                break;
            }
            match PendingRelay::new(device, device.kind.expect("automatic device kind")) {
                Ok(pending) => {
                    let node = Some(Node::Pending(Box::new(pending)));
                    if slot == self.automatic_paths.len() {
                        self.automatic_paths.push(device.path.clone());
                        self.nodes.push(node);
                    } else {
                        self.automatic_paths[slot] = device.path.clone();
                        self.nodes[fixed + slot] = node;
                    }
                }
                Err(error) if disconnected(&error) => {}
                Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                    self.awaiting_permissions = true;
                }
                Err(error) => eprintln!("Skipping {}: {error}", device.path.display()),
            }
        }
    }

    fn wait_for_input(&self) -> io::Result<()> {
        if !self.armed {
            thread::sleep(Duration::from_millis(20));
            return Ok(());
        }
        let mut fds: Vec<_> = self
            .nodes
            .iter()
            .filter_map(|node| match node {
                Some(Node::Forwarding(relay)) => {
                    Some(PollFd::new(relay.source().as_fd(), PollFlags::POLLIN))
                }
                _ => None,
            })
            .collect();
        // Keep the existing upper bound for IPC, pending grabs and sleep events.
        match poll(&mut fds, 5u16) {
            Ok(_) | Err(nix::errno::Errno::EINTR) => Ok(()),
            Err(error) => Err(error.into()),
        }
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
                        pending.into_relay(self.effective_filter()),
                    ))),
                    Ok(false) => Ok(Node::Pending(pending)),
                    Err(error) => Err(error),
                },
                Node::Forwarding(mut relay) => {
                    let shortcuts = &mut self.shortcuts;
                    let enabled = &mut self.filter.enabled;
                    let overrides = &self.filter.overrides;
                    let auto_bypass = self.bypass.is_some();
                    let outcome = relay.step(
                        |event| {
                            let consume =
                                event.is_some_and(|event| shortcuts.event(i, event, enabled));
                            let filtering = *enabled && !auto_bypass && !shortcuts.temporary_bypass;
                            let block = filtering
                                && shortcuts.blocking()
                                && match event {
                                    Some(event) if !MOUSE_BUTTONS.contains(&event.code()) => true,
                                    event => {
                                        let input = event.map_or(Input::VerticalWheel, |event| {
                                            Input::Button(Button::Mouse(event.code()))
                                        });
                                        overrides
                                            .get(&input)
                                            .is_some_and(|threshold| !threshold.is_zero())
                                    }
                                };
                            Some(InputPolicy {
                                filtering,
                                block: consume || block,
                            })
                        },
                        |input, decision| self.diagnostics.observe(input, decision),
                    );
                    self.save_shortcut_enabled();
                    match outcome {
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
                Err(error) if disconnected(&error) => self.shortcuts.disconnect(i),
                Err(error)
                    if i >= self.enrollment.devices.len()
                        && error.raw_os_error() == Some(libc::EBUSY) =>
                {
                    self.shortcuts.disconnect(i)
                }
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    fn handle(&mut self, request: Request, supervised: bool) -> io::Result<Value> {
        match request {
            Request::Status => Ok(serde_json::to_value(Status {
                armed: self.armed,
                automatic: self.enrollment.automatic_keyboards || self.enrollment.automatic_mice,
                mouse_selected: self.enrollment.automatic_mice
                    || self
                        .enrollment
                        .devices
                        .iter()
                        .any(|d| d.kind == crate::device::Kind::Mouse),
                enrolled: self.enrollment.devices.len()
                    + self.nodes[self.enrollment.devices.len()..]
                        .iter()
                        .flatten()
                        .count(),
                forwarding: self
                    .nodes
                    .iter()
                    .filter(|node| matches!(node, Some(Node::Forwarding(_))))
                    .count(),
                filter_enabled: self.filter.enabled
                    && self.bypass.is_none()
                    && !self.shortcuts.temporary_bypass,
                temporary_bypass: self.shortcuts.temporary_bypass,
                holding_block: self.filter.enabled
                    && self.bypass.is_none()
                    && !self.shortcuts.temporary_bypass
                    && self.shortcuts.blocking(),
                window_toggles: self.shortcuts.window_toggles,
                release_reason: (!self.armed).then(|| self.release_reason.to_owned()),
                watchdog: supervised,
                awaiting_permissions: self.awaiting_permissions,
                bypass_reason: self.bypass.as_ref().map(|(reason, _)| reason.clone()),
            })?),
            Request::Settings => Ok(json!(self.settings_file.serialize()?)),
            Request::Apply { toml, expected } => {
                if toml.len() > MAX_SETTINGS
                    || expected
                        .as_ref()
                        .is_some_and(|text| text.len() > MAX_SETTINGS)
                {
                    return Err(invalid("settings file is too large"));
                }
                if let Some(expected) = expected {
                    if SettingsFile::from_toml(&expected)? != self.settings_file {
                        return Err(io::Error::other(
                            "Settings changed in another client. Reload before saving.",
                        ));
                    }
                }
                let settings = SettingsFile::from_toml(&toml)?;
                let filter = settings.filter_settings()?;
                let bindings = shortcuts::compile(&settings.shortcuts)?;
                if self.settings_file.save_stats != settings.save_stats
                    || self.settings_file.save_chatter_log != settings.save_chatter_log
                {
                    self.diagnostics.checkpoint();
                }
                self.save_settings(&settings)?;
                self.diagnostics.configure(&settings);
                if self.settings_file.bypass_fullscreen != settings.bypass_fullscreen
                    || self.settings_file.bypass_only_on_focus != settings.bypass_only_on_focus
                    || self.settings_file.bypass_programs != settings.bypass_programs
                {
                    self.bypass = None;
                }
                self.settings_file = settings;
                self.filter = filter;
                self.shortcuts.configure(bindings, &self.filter);
                self.refresh_filter();
                Ok(Value::Null)
            }
            Request::Diagnostics => Ok(serde_json::to_value(self.diagnostics.snapshot())?),
            Request::SetBypass { reason } => {
                if reason
                    .as_ref()
                    .is_some_and(|reason| !matches_bypass_rule(&self.settings_file, reason))
                {
                    return Err(invalid("bypass reason does not match the saved rules"));
                }
                self.set_bypass(reason);
                Ok(Value::Null)
            }
            Request::ResumeAtStartup
                if self.armed
                    || !self.settings_file.resume_at_login
                    || !supervised
                    || !self.enrollment.has_targets()
                    || !allows_startup(self.release_reason) =>
            {
                Ok(Value::Null)
            }
            Request::Resume | Request::ResumeAtStartup => {
                if !supervised {
                    return Err(io::Error::other("grabbing requires the systemd watchdog"));
                }
                if self.sleeping {
                    return Err(io::Error::other("the system is preparing to sleep"));
                }
                if !self.enrollment.has_targets() {
                    return Err(invalid("no devices are enrolled"));
                }
                self.arm();
                Ok(Value::Null)
            }
            Request::AgentQuit => {
                if self.armed || self.resume_after_sleep {
                    self.resume_after_sleep = false;
                    self.release("agent_quit");
                }
                Ok(Value::Null)
            }
            Request::Release => {
                self.resume_after_sleep = false;
                self.release("client_request");
                Ok(Value::Null)
            }
        }
    }

    fn save_shortcut_enabled(&mut self) {
        if self.filter.enabled == self.settings_file.enabled {
            return;
        }
        let mut settings = self.settings_file.clone();
        settings.enabled = self.filter.enabled;
        match self.save_settings(&settings) {
            Ok(()) => self.settings_file = settings,
            Err(error) => {
                self.filter.enabled = self.settings_file.enabled;
                self.refresh_filter();
                eprintln!("Could not save setting changed by keyboard shortcut: {error}");
            }
        }
    }

    fn save_settings(&self, settings: &SettingsFile) -> io::Result<()> {
        let text = settings.serialize()?;
        if text.len() > MAX_SETTINGS {
            return Err(invalid("serialized settings file is too large"));
        }
        write_atomic(&self.settings_path, text.as_bytes())
    }
}

fn matches_bypass_rule(settings: &SettingsFile, reason: &BypassReason) -> bool {
    match reason {
        BypassReason::Fullscreen => settings.bypass_fullscreen,
        BypassReason::Focused { executable } => {
            settings.bypass_only_on_focus && settings.bypass_programs.contains(executable)
        }
        BypassReason::Running { executable } => {
            !settings.bypass_only_on_focus && settings.bypass_programs.contains(executable)
        }
    }
}

fn allows_startup(reason: &str) -> bool {
    matches!(
        reason,
        "startup" | "seat_changed" | "agent_quit" | "resume_from_suspend" | "prepare_for_sleep"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_retries_respect_explicit_releases() {
        for reason in ["emergency_chord", "client_request", "device_error"] {
            assert!(!allows_startup(reason));
        }
        for reason in ["startup", "seat_changed", "agent_quit"] {
            assert!(allows_startup(reason));
        }
    }
}
