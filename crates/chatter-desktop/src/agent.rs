use std::{
    env,
    error::Error,
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, RecvTimeoutError, Sender},
    time::{Duration, Instant},
};

use chatter_client::protocol::{self, Request, SOCKET_PATH};
use ksni::{blocking::TrayMethods, menu::StandardItem, MenuItem, Tray};
use zbus::{
    blocking::{Connection, Proxy},
    fdo::RequestNameFlags,
};

use crate::{bypass, sound::ChatterSound};

const BUS_NAME: &str = "org.chatterblocker.Chatter";
const OBJECT_PATH: &str = "/org/chatterblocker/Chatter";
const POLL: Duration = Duration::from_millis(500);

#[derive(Clone, Copy)]
pub enum Launch {
    Manual,
    Autostart,
    Quit,
}

enum Action {
    Show,
    Toggle,
    Quit,
}

struct Control(Sender<Action>);

#[zbus::interface(name = "org.chatterblocker.Chatter")]
impl Control {
    fn show(&self) {
        let _ = self.0.send(Action::Show);
    }

    fn quit(&self) {
        let _ = self.0.send(Action::Quit);
    }
}

struct TrayIcon(Sender<Action>);

impl Tray for TrayIcon {
    fn id(&self) -> String {
        BUS_NAME.into()
    }

    fn title(&self) -> String {
        "Keyboard Chatter Blocker".into()
    }

    fn icon_name(&self) -> String {
        "input-keyboard".into()
    }

    fn activate(&mut self, _: i32, _: i32) {
        let _ = self.0.send(Action::Toggle);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            StandardItem {
                label: "Show or Hide Window".into(),
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.0.send(Action::Toggle);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Quit".into(),
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.0.send(Action::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

fn bus_name(socket: &Path) -> String {
    if socket == Path::new(SOCKET_PATH) {
        return BUS_NAME.into();
    }
    let mut hasher = DefaultHasher::new();
    socket.hash(&mut hasher);
    format!("{BUS_NAME}.Socket{:016x}", hasher.finish())
}

pub fn run(socket: PathBuf, mode: Launch) -> Result<(), Box<dyn Error>> {
    let bus = Connection::session()?;
    let name = bus_name(&socket);
    let proxy = Proxy::new(&bus, name.as_str(), OBJECT_PATH, BUS_NAME)?;
    if matches!(mode, Launch::Quit) {
        proxy.call::<_, _, ()>("Quit", &())?;
        return Ok(());
    }

    let (send, receive) = mpsc::channel();
    bus.object_server().at(OBJECT_PATH, Control(send.clone()))?;
    match bus.request_name_with_flags(name.as_str(), RequestNameFlags::DoNotQueue.into()) {
        Err(zbus::Error::NameTaken) => {
            if matches!(mode, Launch::Manual) {
                proxy.call::<_, _, ()>("Show", &())?;
            }
            return Ok(());
        }
        result => {
            result?;
        }
    }

    let _bypass = bypass::Agent::start(socket.clone());
    let mut sound = None;
    let mut blocked = None;
    let mut last_toggle = None;
    let mut tray = None::<ksni::blocking::Handle<TrayIcon>>;
    let mut retry_tray_at = Instant::now();
    let mut window = None::<Child>;
    let mut show = matches!(mode, Launch::Manual);
    let mut awaiting_settings = matches!(mode, Launch::Autostart);
    // The daemon starts released and may come up after the agent at login.
    let mut next_resume = Some(Instant::now());
    let mut close_to_tray = true;
    let mut hide_tray_icon = false;
    let mut next_poll = Instant::now();
    loop {
        if let Some(child) = &mut window {
            if let Some(status) = child.try_wait()? {
                if child.stdin.is_some() {
                    show = false;
                    if status.success() && !close_to_tray {
                        break;
                    }
                }
                window = None;
            }
        }
        if show {
            if window.is_none() {
                window = Some(
                    Command::new(env::current_exe()?)
                        .arg("--socket")
                        .arg(&socket)
                        .arg("--window")
                        .stdin(Stdio::piped())
                        .spawn()?,
                );
            }
        } else if let Some(child) = &mut window {
            // Closing the pipe asks the GPUI process to quit and also
            // closes the window if its agent disappears unexpectedly.
            child.stdin.take();
        }

        if Instant::now() >= next_poll {
            next_poll = Instant::now() + POLL;
            if let Ok(settings) = protocol::settings(&socket) {
                if settings.play_chatter_sound {
                    sound.get_or_insert_with(ChatterSound::new);
                } else {
                    sound = None;
                }
                close_to_tray = settings.close_to_tray;
                hide_tray_icon = settings.hide_tray_icon;
                if awaiting_settings {
                    show = !settings.start_hidden;
                    awaiting_settings = false;
                }
                if next_resume.is_some_and(|at| Instant::now() >= at) {
                    next_resume = retry_startup(settings.resume_at_login, || {
                        protocol::request(&socket, Request::ResumeAtStartup).map(|_| ())
                    });
                }
            }
            if hide_tray_icon {
                if let Some(handle) = tray.take() {
                    handle.shutdown().wait();
                }
            } else if tray.as_ref().is_none_or(|handle| handle.is_closed())
                && Instant::now() >= retry_tray_at
            {
                tray = TrayIcon(send.clone()).spawn().ok();
                retry_tray_at = Instant::now() + Duration::from_secs(3);
            }
            let toggles = protocol::status(&socket)
                .ok()
                .map(|status| status.window_toggles);
            if let Some(delta) = toggles
                .zip(last_toggle)
                .and_then(|(now, previous)| now.checked_sub(previous))
            {
                if delta % 2 == 1 {
                    show = !show;
                }
            }
            last_toggle = toggles;
            if let Some(sound) = sound.as_mut() {
                let current = protocol::diagnostics(&socket)
                    .ok()
                    .map(|diagnostics| diagnostics.live_blocked);
                sound.update(
                    current
                        .zip(blocked)
                        .is_some_and(|(now, previous)| now > previous),
                );
                blocked = current;
            } else {
                blocked = None;
            }
        }

        match receive.recv_timeout(next_poll.saturating_duration_since(Instant::now())) {
            Ok(Action::Show) => {
                if let Some(child) = &mut window {
                    if child
                        .stdin
                        .as_mut()
                        .is_some_and(|stdin| writeln!(stdin, "show").is_err())
                    {
                        child.stdin.take();
                    }
                }
                show = true;
                awaiting_settings = false;
            }
            Ok(Action::Toggle) => {
                show = !show;
                awaiting_settings = false;
            }
            Ok(Action::Quit) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }

    if let Some(mut child) = window {
        child.stdin.take();
        let _ = child.wait();
    }
    if let Some(tray) = tray {
        tray.shutdown().wait();
    }
    if let Err(error) = protocol::request(&socket, Request::AgentQuit) {
        if error.kind() != io::ErrorKind::NotFound {
            eprintln!("chatter-desktop: unable to release forwarding on quit: {error}");
        }
    }
    Ok(())
}

fn retry_startup(enabled: bool, resume: impl FnOnce() -> io::Result<()>) -> Option<Instant> {
    if enabled {
        if let Err(error) = resume() {
            eprintln!("chatter-desktop: unable to start forwarding, retrying in 3s: {error}");
            return Some(Instant::now() + Duration::from_secs(3));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_only_failed_startup_requests() {
        assert!(retry_startup(true, || Err(io::Error::other("busy"))).is_some());
        assert!(retry_startup(true, || Ok(())).is_none());
        assert!(retry_startup(false, || panic!("disabled")).is_none());
    }
}
