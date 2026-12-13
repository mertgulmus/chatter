mod agent;
mod autostart;
mod bypass;
mod sound;
mod view;

use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use chatter_client::{
    protocol::{self, Diagnostics, Request, Status, SOCKET_PATH},
    settings::{parse_input_name, read_config, SettingsFile},
    shortcuts::Shortcut,
};
use gpui::{
    px, size, App, AppContext, Application, Bounds, Context, Entity, FocusHandle, KeyDownEvent,
    PathPromptOptions, ScrollHandle, SharedString, TitlebarOptions, Window, WindowBounds,
    WindowOptions,
};
use gpui_component::{input::InputState, Root, Theme, ThemeMode};

const POLL_INTERVAL: Duration = Duration::from_secs(1);

struct Snapshot {
    status: Status,
    diagnostics: Diagnostics,
    settings: SettingsFile,
}

impl Snapshot {
    fn fetch(path: &Path) -> io::Result<Self> {
        Ok(Self {
            status: protocol::status(path)?,
            diagnostics: protocol::diagnostics(path)?,
            settings: protocol::settings(path)?,
        })
    }
}

enum Operation {
    Request(Request),
    Save {
        base: SettingsFile,
        draft: SettingsFile,
    },
}

impl Operation {
    fn execute(self, path: &Path) -> io::Result<Snapshot> {
        let request = match self {
            Self::Request(Request::Settings) => return Snapshot::fetch(path),
            Self::Request(request) => request,
            Self::Save { base, draft } => Request::Apply {
                toml: draft.serialize()?,
                expected: Some(base.serialize()?),
            },
        };
        protocol::request(path, request)?;
        Snapshot::fetch(path)
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Tab {
    Log,
    Stats,
    Keys,
    Other,
    About,
}

impl Tab {
    fn label(self) -> &'static str {
        match self {
            Self::Log => "Chatter Log",
            Self::Stats => "Stats",
            Self::Keys => "Configure Keys",
            Self::Other => "Other Settings",
            Self::About => "About",
        }
    }
}

struct Desktop {
    socket: PathBuf,
    focus: FocusHandle,
    snapshot: Option<Snapshot>,
    base: Option<SettingsFile>,
    draft: Option<SettingsFile>,
    global: Entity<InputState>,
    minimum: Entity<InputState>,
    bypass_programs: Entity<InputState>,
    input_name: Entity<InputState>,
    shortcut_fields: Vec<(Shortcut, Entity<InputState>)>,
    overrides: Vec<(String, Entity<InputState>)>,
    capturing: bool,
    login: Option<bool>,
    warnings: Vec<String>,
    tab: Tab,
    log_scroll: ScrollHandle,
    connection_error: Option<String>,
    feedback: Option<Result<&'static str, String>>,
    busy: bool,
    revision: usize,
}

impl Desktop {
    fn new(socket: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            socket,
            focus: cx.focus_handle(),
            snapshot: None,
            base: None,
            draft: None,
            global: millisecond_field("", window, cx),
            minimum: millisecond_field("", window, cx),
            bypass_programs: cx.new(|cx| {
                InputState::new(window, cx)
                    .multi_line(true)
                    .rows(3)
                    .placeholder("One executable name or absolute path per line")
            }),
            input_name: cx.new(|cx| InputState::new(window, cx).placeholder("KEY_H")),
            shortcut_fields: Shortcut::ALL
                .into_iter()
                .map(|action| {
                    (
                        action,
                        cx.new(|cx| InputState::new(window, cx).placeholder("Ctrl+KEY_F9")),
                    )
                })
                .collect(),
            overrides: Vec::new(),
            capturing: false,
            login: autostart::path().and_then(|path| autostart::enabled(&path).ok()),
            warnings: Vec::new(),
            tab: Tab::Log,
            log_scroll: ScrollHandle::new(),
            connection_error: None,
            feedback: None,
            busy: false,
            revision: 0,
        }
    }

    fn poll(&self, window: &Window, cx: &mut Context<Self>) {
        let socket = self.socket.clone();
        cx.spawn_in(window, async move |this, cx| loop {
            let Ok(revision) = cx.update(|_, cx| {
                this.read_with(cx, |view, _| (!view.busy).then_some(view.revision))
            }) else {
                break;
            };
            if let Ok(Some(revision)) = revision {
                let path = socket.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { Snapshot::fetch(&path) })
                    .await;
                let update = cx.update(|window, cx| {
                    this.update(cx, |view, cx| {
                        if view.revision != revision || view.busy {
                            return;
                        }
                        match result {
                            Ok(snapshot) => view.accept_snapshot(snapshot, false, window, cx),
                            Err(error) => {
                                view.connection_error = Some(error.to_string());
                                view.snapshot = None;
                            }
                        }
                        cx.notify();
                    })
                });
                if !matches!(update, Ok(Ok(()))) {
                    break;
                }
            } else if revision.is_err() {
                break;
            }
            cx.background_executor().timer(POLL_INTERVAL).await;
        })
        .detach();
    }

    fn accept_snapshot(
        &mut self,
        snapshot: Snapshot,
        replace_draft: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.base.is_none() || replace_draft {
            self.base = Some(snapshot.settings.clone());
            self.warnings.clear();
            self.set_draft(snapshot.settings.clone(), window, cx);
        }
        if let (Some(base), Some(draft)) = (&mut self.base, &mut self.draft) {
            if base.enabled == draft.enabled {
                draft.enabled = snapshot.settings.enabled;
                base.enabled = snapshot.settings.enabled;
            }
        }
        let follow_log = self.tab == Tab::Log
            && self.log_scroll.max_offset().height + self.log_scroll.offset().y <= px(2.);
        let next_event = snapshot
            .diagnostics
            .recent
            .back()
            .map(|event| event.unix_ms);
        let last_event = self
            .snapshot
            .as_ref()
            .and_then(|current| current.diagnostics.recent.back().map(|event| event.unix_ms));
        let new_chatter = self.snapshot.as_ref().is_some_and(|previous| {
            snapshot.diagnostics.live_blocked > previous.diagnostics.live_blocked
        });
        if follow_log && (new_chatter || next_event != last_event) {
            self.log_scroll.scroll_to_bottom();
        }
        self.connection_error = None;
        self.snapshot = Some(snapshot);
    }

    fn set_draft(&mut self, draft: SettingsFile, window: &mut Window, cx: &mut Context<Self>) {
        set_value(
            &self.bypass_programs,
            draft.bypass_programs.join("\n"),
            window,
            cx,
        );
        set_value(
            &self.global,
            draft.global_threshold_ms.to_string(),
            window,
            cx,
        );
        set_value(
            &self.minimum,
            draft.minimum_chatter_ms.to_string(),
            window,
            cx,
        );
        self.overrides = draft
            .thresholds_ms
            .iter()
            .map(|(key, value)| {
                (
                    key.clone(),
                    millisecond_field(value.to_string(), window, cx),
                )
            })
            .collect();
        set_value(&self.input_name, "", window, cx);
        for (action, field) in &self.shortcut_fields {
            set_value(
                field,
                draft.shortcuts.get(action).cloned().unwrap_or_default(),
                window,
                cx,
            );
        }
        self.capturing = false;
        self.draft = Some(draft);
    }

    fn run(&mut self, action: Operation, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let replacing = matches!(
            action,
            Operation::Save { .. } | Operation::Request(Request::Settings)
        );
        let feedback = match &action {
            Operation::Save { .. } => "Settings saved.",
            Operation::Request(Request::Settings) => "Settings reloaded.",
            Operation::Request(Request::Resume) => "Forwarding requested.",
            Operation::Request(Request::Release) => "Devices released.",
            _ => "Done.",
        };
        self.busy = true;
        self.revision = self.revision.wrapping_add(1);
        self.feedback = None;
        let path = self.socket.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { action.execute(&path) })
                .await;
            let _ = cx.update(|window, cx| {
                this.update(cx, |view, cx| {
                    view.busy = false;
                    view.feedback = Some(match result {
                        Ok(snapshot) => {
                            view.accept_snapshot(snapshot, replacing, window, cx);
                            Ok(feedback)
                        }
                        Err(error) => Err(error.to_string()),
                    });
                    cx.notify();
                })
            });
        })
        .detach();
        cx.notify();
    }

    fn collect_draft(&self, cx: &App) -> io::Result<SettingsFile> {
        let mut draft = self
            .draft
            .clone()
            .ok_or_else(|| io::Error::other("Settings unavailable"))?;
        draft.global_threshold_ms = value_ms(&self.global, "Default keyboard threshold", cx)?;
        draft.minimum_chatter_ms = value_ms(&self.minimum, "Minimum chatter time", cx)?;
        draft.bypass_programs = self
            .bypass_programs
            .read(cx)
            .value()
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect();
        draft.thresholds_ms = self
            .overrides
            .iter()
            .map(|(name, input)| Ok((name.clone(), value_ms(input, name, cx)?)))
            .collect::<io::Result<_>>()?;
        draft.shortcuts = self
            .shortcut_fields
            .iter()
            .filter_map(|(action, field)| {
                let value = field.read(cx).value().trim().to_owned();
                (!value.is_empty()).then_some((*action, value))
            })
            .collect();
        draft.filter_settings()?;
        Ok(draft)
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(base) = self.base.clone() else {
            return;
        };
        match self.collect_draft(cx) {
            Ok(draft) => self.run(Operation::Save { base, draft }, window, cx),
            Err(error) => {
                self.feedback = Some(Err(error.to_string()));
                cx.notify();
            }
        }
    }

    fn import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import Windows config.txt".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let path = match selection.await {
                Ok(Ok(Some(mut paths))) => paths.pop(),
                Ok(Ok(None)) => return,
                Ok(Err(error)) => {
                    let _ = this.update(cx, |view, cx| {
                        view.feedback = Some(Err(error.to_string()));
                        cx.notify();
                    });
                    return;
                }
                Err(_) => return,
            };
            let Some(path) = path else { return };
            let result = cx
                .background_executor()
                .spawn(async move { read_config(&path) })
                .await;
            let _ = cx.update(|window, cx| {
                this.update(cx, |view, cx| {
                    view.feedback = Some(
                        match result
                            .and_then(|text| Ok(view.collect_draft(cx)?.overlay_windows(&text)))
                        {
                            Ok((draft, warnings)) => {
                                view.set_draft(draft, window, cx);
                                view.warnings = warnings;
                                Ok("Import loaded. Save settings to apply it.")
                            }
                            Err(error) => Err(error.to_string()),
                        },
                    );
                    cx.notify();
                })
            });
        })
        .detach();
    }

    fn add_override(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(error) = parse_input_name(&name) {
            self.feedback = Some(Err(error.to_string()));
            cx.notify();
            return;
        }
        if let Some((_, entry)) = self.overrides.iter().find(|(key, _)| *key == name) {
            entry.update(cx, |field, cx| field.focus(window, cx));
        } else {
            let initial = if name.starts_with("KEY_") {
                self.global.read(cx).value().to_string()
            } else {
                "0".into()
            };
            let entry = millisecond_field(initial, window, cx);
            entry.update(cx, |field, cx| field.focus(window, cx));
            self.overrides.push((name, entry));
            self.overrides.sort_by(|(a, _), (b, _)| a.cmp(b));
        }
        set_value(&self.input_name, "", window, cx);
        self.capturing = false;
        self.feedback = None;
        cx.notify();
    }

    fn capture(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.capturing || self.busy || event.is_held {
            return;
        }
        cx.stop_propagation();
        if event.keystroke.key == "escape" {
            self.capturing = false;
            cx.notify();
            return;
        }
        self.add_override(key_name(&event.keystroke.key), window, cx);
    }
}

fn key_name(key: &str) -> String {
    let code = match key {
        "enter" | "return" => "enter",
        "shift_l" => "leftshift",
        "shift_r" => "rightshift",
        "control_l" => "leftctrl",
        "control_r" => "rightctrl",
        "alt_l" => "leftalt",
        "alt_r" => "rightalt",
        "super_l" => "leftmeta",
        "super_r" => "rightmeta",
        "caps_lock" => "capslock",
        "num_lock" => "numlock",
        "scroll_lock" => "scrolllock",
        "[" | "{" => "leftbrace",
        "]" | "}" => "rightbrace",
        "-" | "_" => "minus",
        "=" | "+" => "equal",
        ";" | ":" => "semicolon",
        "'" | "\"" => "apostrophe",
        "`" | "~" => "grave",
        "\\" | "|" => "backslash",
        "," | "<" => "comma",
        "." | ">" => "dot",
        "/" | "?" => "slash",
        "!" => "1",
        "@" => "2",
        "#" => "3",
        "$" => "4",
        "%" => "5",
        "^" => "6",
        "&" => "7",
        "*" => "8",
        "(" => "9",
        ")" => "0",
        _ => key,
    };
    format!("KEY_{}", code.to_ascii_uppercase())
}

fn millisecond_field(
    value: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    let field = cx.new(|cx| {
        InputState::new(window, cx)
            .validate(|text, _| text.len() <= 10 && text.bytes().all(|byte| byte.is_ascii_digit()))
    });
    set_value(&field, value, window, cx);
    field
}

fn set_value(
    field: &Entity<InputState>,
    value: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) {
    field.update(cx, |field, cx| field.set_value(value, window, cx));
}

fn value_ms(field: &Entity<InputState>, name: &str, cx: &App) -> io::Result<u32> {
    field
        .read(cx)
        .value()
        .parse()
        .map_err(|_| io::Error::other(format!("{name} needs a nonnegative millisecond value.")))
}

fn main() {
    let mut args = std::env::args_os().skip(1);
    let mut path = PathBuf::from(SOCKET_PATH);
    let mut mode = agent::Launch::Manual;
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--socket") => path = args.next().map(PathBuf::from).unwrap_or_else(|| usage(2)),
            Some("--autostart") => mode = agent::Launch::Autostart,
            Some("--window") => return run_window(path),
            Some("--quit") => mode = agent::Launch::Quit,
            Some("--help" | "-h") => usage(0),
            _ => usage(2),
        }
    }
    if let Err(error) = agent::run(path, mode) {
        eprintln!("chatter-desktop: {error}");
        std::process::exit(1);
    }
}

fn run_window(path: PathBuf) {
    use std::{io::BufRead, sync::mpsc};
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            if line.is_err() || send.send(()).is_err() {
                break;
            }
        }
    });
    Application::new()
        .with_assets(gpui_component_assets::Assets)
        .run(move |cx| {
            gpui_component::init(cx);
            cx.on_window_closed(|cx| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(620.), px(480.)), cx);
            let opened = cx.open_window(
                WindowOptions {
                    titlebar: Some(TitlebarOptions {
                        title: Some("Keyboard Chatter Blocker".into()),
                        ..Default::default()
                    }),
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(520.), px(415.))),
                    ..Default::default()
                },
                |window, cx| {
                    window.set_app_id("org.chatterblocker.Chatter");
                    window.set_window_title("Keyboard Chatter Blocker");
                    Theme::change(ThemeMode::Light, Some(window), cx);
                    let desktop = cx.new(|cx| Desktop::new(path, window, cx));
                    desktop.update(cx, |view, cx| view.poll(window, cx));
                    cx.new(|cx| Root::new(desktop, window, cx))
                },
            );
            match opened {
                Ok(handle) => {
                    cx.spawn(async move |cx| loop {
                        match receive.try_recv() {
                            Ok(()) => {
                                let _ = handle.update(cx, |_, window, _| window.activate_window());
                            }
                            Err(mpsc::TryRecvError::Disconnected) => {
                                let _ = cx.update(|cx| cx.quit());
                                break;
                            }
                            Err(mpsc::TryRecvError::Empty) => {}
                        }
                        cx.background_executor()
                            .timer(Duration::from_millis(100))
                            .await;
                    })
                    .detach();
                    cx.activate(true);
                }
                Err(error) => {
                    eprintln!("chatter-desktop: {error}");
                    std::process::exit(1);
                }
            }
        });
}

fn usage(code: i32) -> ! {
    println!("Usage: chatter-desktop [--socket PATH] [--autostart | --quit]");
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader, Write},
        os::unix::net::UnixListener,
        sync::mpsc,
        thread,
    };

    use chatter_client::protocol::{decode_request, encode, Reply};
    use gpui::{Modifiers, TestAppContext};
    use serde_json::{json, Value};

    use super::*;

    #[gpui::test]
    fn edits_thresholds_and_controls_forwarding(cx: &mut TestAppContext) {
        cx.update(gpui_component::init);
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("test.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let (sent, received) = mpsc::channel();

        let status = Status {
            enrolled: 1,
            watchdog: true,
            ..Default::default()
        };
        let mut service_status = status.clone();
        let service = thread::spawn(move || {
            let mut settings = SettingsFile::default();
            for stream in listener.incoming().take(12) {
                let mut stream = BufReader::new(stream.unwrap());
                let mut line = Vec::new();
                stream.read_until(b'\n', &mut line).unwrap();
                let data = match decode_request(&line).unwrap() {
                    Request::Settings => json!(settings.serialize().unwrap()),
                    Request::Apply { toml, expected } => {
                        assert_eq!(
                            SettingsFile::from_toml(&expected.unwrap()).unwrap(),
                            settings
                        );
                        settings = SettingsFile::from_toml(&toml).unwrap();
                        sent.send(settings.clone()).unwrap();
                        Value::Null
                    }
                    Request::Status => json!(service_status),
                    Request::Resume => {
                        service_status.armed = true;
                        service_status.forwarding = 1;
                        Value::Null
                    }
                    Request::Release => {
                        service_status.armed = false;
                        service_status.forwarding = 0;
                        Value::Null
                    }
                    Request::Diagnostics => json!(Diagnostics::default()),
                    Request::SetBypass { .. } | Request::AgentQuit | Request::ResumeAtStartup => {
                        Value::Null
                    }
                };
                stream
                    .get_mut()
                    .write_all(&encode(&Reply::Ok { data }).unwrap())
                    .unwrap();
            }
        });

        let (root, cx) = cx.add_window_view(|window, cx| {
            let desktop = cx.new(|cx| {
                let mut view = Desktop::new(socket, window, cx);
                view.accept_snapshot(
                    Snapshot {
                        status,
                        diagnostics: Diagnostics::default(),
                        settings: SettingsFile::default(),
                    },
                    false,
                    window,
                    cx,
                );
                view.tab = Tab::Keys;
                view
            });
            Root::new(desktop, window, cx)
        });
        let desktop =
            cx.update(|_, cx| root.read(cx).view().clone().downcast::<Desktop>().unwrap());
        cx.run_until_parked();

        let add_key = cx
            .debug_bounds("add-key")
            .expect("Add Key button is visible");
        cx.simulate_click(add_key.center(), Modifiers::none());
        cx.simulate_keystrokes("h");
        cx.update(|window, cx| {
            desktop.update(cx, |view, cx| {
                let (name, threshold) = view.overrides.first().expect("H was captured");
                assert_eq!(name, "KEY_H");
                assert!(!view.capturing);
                set_value(threshold, "83", window, cx);
                set_value(&view.global, "125", window, cx);
                set_value(
                    &view.bypass_programs,
                    "konsole\n\n/opt/game/game-bin",
                    window,
                    cx,
                );
                view.tab = Tab::Other;
                cx.notify();
            })
        });
        cx.run_until_parked();
        for checkbox in ["play-chatter-sound", "save-stats", "save-chatter-log"] {
            let bounds = cx
                .debug_bounds(checkbox)
                .expect("Settings checkbox is visible");
            cx.simulate_click(bounds.center(), Modifiers::none());
            cx.run_until_parked();
        }

        let save = cx
            .debug_bounds("save-settings")
            .expect("Save Settings button is visible");
        cx.simulate_click(save.center(), Modifiers::none());
        cx.run_until_parked();
        let settings = received.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(settings.global_threshold_ms, 125);
        assert_eq!(settings.thresholds_ms.get("KEY_H"), Some(&83));
        assert_eq!(settings.bypass_programs, ["konsole", "/opt/game/game-bin"]);
        assert!(settings.play_chatter_sound);
        assert!(settings.save_stats);
        assert!(settings.save_chatter_log);

        for armed in [true, false] {
            let toggle = cx
                .debug_bounds("forwarding")
                .expect("Forwarding button is visible");
            cx.simulate_click(toggle.center(), Modifiers::none());
            cx.run_until_parked();
            cx.update(|_, cx| {
                assert_eq!(
                    desktop.read(cx).snapshot.as_ref().unwrap().status.armed,
                    armed
                );
            });
        }
        service.join().unwrap();
    }
}
