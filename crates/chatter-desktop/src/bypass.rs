use std::{
    ffi::OsStr,
    fs,
    io::{self, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use chatter_client::{
    protocol::{self, BypassReason, Request},
    settings::SettingsFile,
};
use zbus::{
    blocking::{connection::Builder, fdo::DBusProxy, Connection, Proxy},
    message::Header,
    names::OwnedUniqueName,
};

const POLL: Duration = Duration::from_millis(500);
const WINDOW_TIMEOUT: Duration = Duration::from_secs(2);
const RETRY: Duration = Duration::from_secs(3);
const KWIN_NAME: &str = "org.kde.KWin";
const KWIN_PLUGIN: &str = "org.chatterblocker.Chatter.window";
const WINDOW_PATH: &str = "/org/chatterblocker/Chatter/Window";

pub struct Agent {
    stop: mpsc::Sender<()>,
    worker: Option<JoinHandle<()>>,
}

impl Agent {
    pub fn start(socket: PathBuf) -> Self {
        let (stop, receiver) = mpsc::channel();
        let worker = thread::spawn(move || run(&socket, receiver));
        Self {
            stop,
            worker: Some(worker),
        }
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn run(socket: &Path, stop: mpsc::Receiver<()>) {
    let wayland = std::env::var("XDG_SESSION_TYPE").as_deref() == Ok("wayland");
    let uid = fs::metadata("/proc/self")
        .ok()
        .map(|metadata| metadata.uid());
    let mut kwin = None::<KWin>;
    let mut retry_at = Instant::now();
    let mut reported = false;
    loop {
        if let Ok(settings) = protocol::settings(socket) {
            let needs_window = settings.bypass_fullscreen
                || (settings.bypass_only_on_focus && !settings.bypass_programs.is_empty());
            if wayland && needs_window {
                if kwin.as_ref().is_some_and(KWin::expired) {
                    kwin = None;
                }
                if kwin.is_none() && Instant::now() >= retry_at {
                    match KWin::start() {
                        Ok(window) => kwin = Some(window),
                        Err(error) => {
                            eprintln!("chatter-desktop: KWin bypass unavailable: {error}")
                        }
                    }
                    retry_at = Instant::now() + RETRY;
                }
            } else {
                kwin = None;
                retry_at = Instant::now();
            }

            let window = kwin.as_ref().and_then(KWin::window);
            let reason = match_reason(&settings, uid, window);
            if reason.is_some() || reported {
                let active = reason.is_some();
                if protocol::request(socket, Request::SetBypass { reason }).is_ok() {
                    reported = active;
                }
            }
        }
        if stop.recv_timeout(POLL) != Err(mpsc::RecvTimeoutError::Timeout) {
            break;
        }
    }
    if reported {
        let _ = protocol::request(socket, Request::SetBypass { reason: None });
    }
}

fn match_reason(
    settings: &SettingsFile,
    uid: Option<u32>,
    window: Option<WindowInfo>,
) -> Option<BypassReason> {
    if settings.bypass_fullscreen && window.is_some_and(|window| window.fullscreen) {
        return Some(BypassReason::Fullscreen);
    }
    if settings.bypass_programs.is_empty() {
        return None;
    }
    let uid = uid?;
    if settings.bypass_only_on_focus {
        let pid = window?.pid;
        let path = executable(&Path::new("/proc").join(pid.to_string()), uid)?;
        return match_executable(&settings.bypass_programs, &path).map(|name| {
            BypassReason::Focused {
                executable: name.to_owned(),
            }
        });
    }
    fs::read_dir("/proc").ok()?.flatten().find_map(|entry| {
        entry.file_name().to_str()?.parse::<u32>().ok()?;
        let path = executable(&entry.path(), uid)?;
        match_executable(&settings.bypass_programs, &path).map(|name| BypassReason::Running {
            executable: name.to_owned(),
        })
    })
}

pub fn running_programs() -> Vec<String> {
    let mut names = Vec::new();
    if let (Ok(entries), Ok(me)) = (fs::read_dir("/proc"), fs::metadata("/proc/self")) {
        for entry in entries.flatten() {
            if entry
                .file_name()
                .to_str()
                .and_then(|name| name.parse::<u32>().ok())
                .is_none()
            {
                continue;
            }
            if let Some(path) = executable(&entry.path(), me.uid()) {
                if let Some(name) = path.file_name().and_then(OsStr::to_str) {
                    if !name.contains(['\n', '\r']) && !name.ends_with(" (deleted)") {
                        names.push(name.to_owned());
                    }
                }
            }
        }
    }
    names.sort();
    names.dedup();
    names
}

fn executable(process: &Path, uid: u32) -> Option<PathBuf> {
    if process.metadata().ok()?.uid() != uid {
        return None;
    }
    fs::read_link(process.join("exe")).ok()
}

fn match_executable<'a>(rules: &'a [String], path: &Path) -> Option<&'a str> {
    rules.iter().map(String::as_str).find(|rule| {
        if rule.starts_with('/') {
            path == Path::new(rule)
        } else {
            path.file_name() == Some(OsStr::new(rule))
        }
    })
}

#[derive(Clone, Copy)]
struct WindowInfo {
    pid: u32,
    fullscreen: bool,
}

type WindowReport = Arc<Mutex<Option<(Instant, WindowInfo)>>>;

struct Reporter {
    owner: OwnedUniqueName,
    report: WindowReport,
}

#[zbus::interface(name = "org.chatterblocker.Chatter.Window")]
impl Reporter {
    fn report(
        &self,
        pid: &str,
        fullscreen: bool,
        #[zbus(header)] header: Header<'_>,
    ) -> zbus::fdo::Result<()> {
        if header.sender() != Some(&*self.owner) {
            return Err(zbus::fdo::Error::AccessDenied("Expected KWin".into()));
        }
        let pid = pid
            .parse()
            .map_err(|_| zbus::fdo::Error::InvalidArgs("Invalid PID".into()))?;
        *self.report.lock().unwrap() = Some((Instant::now(), WindowInfo { pid, fullscreen }));
        Ok(())
    }
}

struct KWin {
    connection: Connection,
    owner: OwnedUniqueName,
    report: WindowReport,
    started: Instant,
}

impl KWin {
    fn start() -> Result<Self, Box<dyn std::error::Error>> {
        let connection = Builder::session()?
            .method_timeout(Duration::from_secs(1))
            .build()?;
        let owner = DBusProxy::new(&connection)?.get_name_owner(KWIN_NAME.try_into()?)?;
        connection.request_name("org.chatterblocker.Chatter.WindowAgent")?;
        let report = WindowReport::default();
        connection.object_server().at(
            WINDOW_PATH,
            Reporter {
                owner: owner.clone(),
                report: report.clone(),
            },
        )?;
        let kwin = Self {
            connection,
            owner,
            report,
            started: Instant::now(),
        };
        kwin.load_script()?;
        Ok(kwin)
    }

    fn load_script(&self) -> Result<(), Box<dyn std::error::Error>> {
        let scripting = self.scripting()?;
        let _: bool = scripting.call("unloadScript", &(KWIN_PLUGIN,))?;
        let mut file = tempfile::Builder::new().suffix(".js").tempfile()?;
        let name = self
            .connection
            .unique_name()
            .ok_or_else(|| io::Error::other("missing D-Bus name"))?;
        file.write_all(
            include_str!("kwin.js")
                .replace("CHATTER_BUS_NAME", name.as_str())
                .as_bytes(),
        )?;
        let path = file
            .path()
            .to_str()
            .ok_or_else(|| io::Error::other("invalid KWin script path"))?;
        let id: i32 = scripting.call("loadScript", &(path, KWIN_PLUGIN))?;
        if id < 0 {
            return Err(io::Error::other("KWin rejected the bypass script").into());
        }
        let script = Proxy::new(
            &self.connection,
            self.owner.as_str(),
            format!("/Scripting/Script{id}"),
            "org.kde.kwin.Script",
        )?;
        script.call::<_, _, ()>("run", &())?;
        Ok(())
    }

    fn scripting(&self) -> zbus::Result<Proxy<'_>> {
        Proxy::new(
            &self.connection,
            self.owner.as_str(),
            "/Scripting",
            "org.kde.kwin.Scripting",
        )
    }

    fn expired(&self) -> bool {
        let last = self
            .report
            .lock()
            .unwrap()
            .map_or(self.started, |(at, _)| at);
        last.elapsed() > WINDOW_TIMEOUT
    }

    fn window(&self) -> Option<WindowInfo> {
        let (at, window) = (*self.report.lock().unwrap())?;
        (at.elapsed() <= WINDOW_TIMEOUT).then_some(window)
    }
}

impl Drop for KWin {
    fn drop(&mut self) {
        if let Ok(scripting) = self.scripting() {
            let _ = scripting.call::<_, _, bool>("unloadScript", &(KWIN_PLUGIN,));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_executable_name_or_full_path() {
        let rules = ["/opt/game/game-bin".into(), "konsole".into()];
        assert_eq!(
            match_executable(&rules, Path::new("/opt/game/game-bin")),
            Some(rules[0].as_str())
        );
        assert_eq!(
            match_executable(&rules, Path::new("/usr/bin/konsole")),
            Some("konsole")
        );
        assert_eq!(
            match_executable(&rules, Path::new("/usr/bin/game-bin")),
            None
        );
        assert_eq!(
            match_executable(&rules, Path::new("/usr/bin/Konsole")),
            None
        );
    }
}
