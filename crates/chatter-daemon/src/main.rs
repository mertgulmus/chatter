mod access;
mod device;
mod diagnostics;
mod enrollment;
mod frame;
mod ipc;
mod probe;
mod relay;
mod service;
mod shortcuts;
mod sleep;
mod systemd;

use std::{fs, io, path::PathBuf, process::ExitCode, time::Duration};

use chatter_client::{
    protocol::{self, Request, SOCKET_PATH},
    settings::{self, SettingsFile, MOUSE_BUTTONS},
};
use chatter_filter::{Button, Input, Settings};
use clap::{Parser, Subcommand};
use device::{parse_hex, Device, Identity, Kind};

#[derive(Parser)]
#[command(about = "Linux keyboard and mouse chatter blocker")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List physical event nodes and their stable selectors without reading input.
    List,
    /// Convert a Windows config.txt and print Linux settings as TOML.
    ImportWindows { path: PathBuf },
    /// Manage device access from udev and package hooks.
    #[command(hide = true)]
    DeviceAccess {
        #[command(subcommand)]
        command: access::Command,
    },
    /// Run the watchdog-supervised daemon for automatic or explicitly selected devices.
    Serve {
        #[arg(long, default_value = SOCKET_PATH)]
        socket: PathBuf,
        #[arg(long, default_value = access::ENROLLMENT_PATH)]
        devices: PathBuf,
        #[arg(long, default_value = "/var/lib/chatter/settings.toml")]
        settings: PathBuf,
    },
    /// Control the daemon from the active local seat.
    Control {
        #[arg(long, default_value = SOCKET_PATH)]
        socket: PathBuf,
        #[command(subcommand)]
        command: Control,
    },
    /// Forward and filter a single selected input node for a bounded time.
    Probe {
        #[arg(long, value_parser = parse_hex)]
        vendor: u16,
        #[arg(long, value_parser = parse_hex)]
        product: u16,
        #[arg(long)]
        phys: String,
        #[arg(long, default_value = "")]
        uniq: String,
        #[arg(long, value_enum, default_value = "keyboard")]
        kind: Kind,
        /// Device name used to distinguish nodes sharing the same identity and kind.
        #[arg(long)]
        name: Option<String>,
        /// Time allowed for device discovery and forwarding.
        #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u32).range(1..=60))]
        seconds: u32,
        /// Wait for this identity to appear or reconnect until the deadline.
        #[arg(long)]
        watch: bool,
        /// Report blocked input timings and per-input totals to stderr.
        #[arg(long)]
        diagnostics: bool,
        /// Use filter settings from a Linux TOML file.
        #[arg(long, conflicts_with_all = ["threshold_ms", "mouse_threshold_ms", "wheel_threshold_ms"])]
        settings: Option<PathBuf>,
        /// Global keyboard chatter threshold.
        #[arg(long, default_value_t = 100)]
        threshold_ms: u32,
        /// Chatter threshold for standard mouse buttons.
        #[arg(long, default_value_t = 0)]
        mouse_threshold_ms: u32,
        /// Chatter threshold for vertical wheel reversals.
        #[arg(long, default_value_t = 0)]
        wheel_threshold_ms: u32,
    },
}

#[derive(Subcommand)]
enum Control {
    Status,
    Settings,
    Apply { path: PathBuf },
    Diagnostics,
    Resume,
    Release,
}

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("chatter-daemon: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command) -> io::Result<()> {
    match command {
        Command::List => {
            for Device {
                path,
                name,
                identity,
                kind,
                automatic,
            } in Device::list()?
            {
                println!("{}  {name:?}", path.display());
                println!(
                    "  vendor={:04x} product={:04x} phys={:?} uniq={:?} kind={:?} eligible={automatic}",
                    identity.vendor, identity.product, identity.phys, identity.uniq, kind
                );
            }
            Ok(())
        }
        Command::ImportWindows { path } => {
            let (settings, diagnostics) = SettingsFile::import_windows(&fs::read_to_string(path)?);
            for diagnostic in diagnostics {
                eprintln!("{diagnostic}");
            }
            print!("{}", settings.serialize()?);
            Ok(())
        }
        Command::DeviceAccess { command } => access::run(command),
        Command::Serve {
            socket,
            devices,
            settings,
        } => service::run(&socket, &devices, settings),
        Command::Control { socket, command } => {
            let request = match command {
                Control::Status => Request::Status,
                Control::Settings => Request::Settings,
                Control::Apply { path } => Request::Apply {
                    expected: None,
                    toml: settings::read_config(&path)?,
                },
                Control::Diagnostics => Request::Diagnostics,
                Control::Resume => Request::Resume,
                Control::Release => Request::Release,
            };
            let response = protocol::request(&socket, request)?;
            match response {
                serde_json::Value::Null => {}
                serde_json::Value::String(text) => print!("{text}"),
                value => println!("{}", serde_json::to_string_pretty(&value)?),
            }
            Ok(())
        }
        Command::Probe {
            vendor,
            product,
            phys,
            uniq,
            kind,
            name,
            seconds,
            watch,
            diagnostics,
            settings,
            threshold_ms,
            mouse_threshold_ms,
            wheel_threshold_ms,
        } => {
            let identity = Identity {
                vendor,
                product,
                phys,
                uniq,
            };
            let options = probe::Options {
                identity,
                kind,
                name,
                seconds,
                watch,
                diagnostics,
            };
            if let Some(path) = settings {
                let settings = SettingsFile::parse(&fs::read_to_string(path)?)?;
                return probe::run(options, settings);
            }
            let mut settings = Settings {
                enabled: true,
                global_threshold: Duration::from_millis(u64::from(threshold_ms)),
                ..Settings::default()
            };
            for code in MOUSE_BUTTONS {
                settings.overrides.insert(
                    Input::Button(Button::Mouse(code)),
                    Duration::from_millis(u64::from(mouse_threshold_ms)),
                );
            }
            settings.overrides.insert(
                Input::VerticalWheel,
                Duration::from_millis(u64::from(wheel_threshold_ms)),
            );
            probe::run(options, settings)
        }
    }
}
