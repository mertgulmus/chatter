use std::{
    fs::{self, File, OpenOptions},
    io,
    os::{fd::OwnedFd, unix::fs::OpenOptionsExt},
    path::{Path, PathBuf},
};

use serde::Deserialize;

use evdev::{
    raw_stream::RawDevice, uinput::VirtualDevice, EventType, KeyCode, RelativeAxisCode,
    UinputAbsSetup,
};

const OUTPUT_NAME: &str = "Chatter filtered input";

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    pub vendor: u16,
    pub product: u16,
    pub phys: String,
    pub uniq: String,
}

pub struct Device {
    pub path: PathBuf,
    pub name: String,
    pub identity: Identity,
    pub kind: Option<Kind>,
    pub automatic: bool,
}

impl Device {
    pub fn list() -> io::Result<Vec<Self>> {
        let mut devices = Vec::new();
        for entry in fs::read_dir("/sys/class/input")? {
            let entry = entry?;
            let name = entry.file_name();
            if !name.to_str().is_some_and(is_event_name) {
                continue;
            }

            // Removal can race any of the sysfs reads.
            match Self::read(entry.path(), Path::new("/dev/input").join(name)) {
                Ok(Some(device)) => devices.push(device),
                Ok(None) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        devices.sort_by(|first, second| first.path.cmp(&second.path));
        Ok(devices)
    }

    pub fn read_event(name: &str) -> io::Result<Option<Self>> {
        if !is_event_name(name) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected eventN",
            ));
        }
        Self::read(
            Path::new("/sys/class/input").join(name),
            Path::new("/dev/input").join(name),
        )
    }

    fn read(path: PathBuf, node: PathBuf) -> io::Result<Option<Self>> {
        if fs::canonicalize(&path)?.starts_with("/sys/devices/virtual") {
            return Ok(None);
        }
        let input = path.join("device");
        let read = |file: &str| {
            fs::read(input.join(file)).map(|bytes| {
                String::from_utf8_lossy(bytes.strip_suffix(b"\n").unwrap_or(&bytes)).into_owned()
            })
        };
        let phys = read("phys")?;
        let name = read("name")?;
        if name == OUTPUT_NAME {
            return Ok(None);
        }
        let keys = read("capabilities/key")?;
        let relative = read("capabilities/rel")?;
        let kind = classify(
            (1..KeyCode::BTN_0.0).any(|code| bit_set(&keys, code)),
            bit_set(&keys, KeyCode::BTN_LEFT.0),
            bit_set(&relative, RelativeAxisCode::REL_X.0),
            bit_set(&relative, RelativeAxisCode::REL_Y.0),
        );
        let automatic = match kind {
            Some(Kind::Keyboard) => typing_keyboard(&keys) && !primary_usb_mouse(&path),
            Some(Kind::Mouse) => true,
            None => false,
        } && crate::systemd::on_local_seat(&path);
        Ok(Some(Self {
            automatic,
            path: node,
            kind,
            name,
            identity: Identity {
                vendor: parse_hex(&read("id/vendor")?)?,
                product: parse_hex(&read("id/product")?)?,
                phys,
                uniq: read("uniq")?,
            },
        }))
    }

    pub fn open(&self) -> io::Result<RawDevice> {
        let source = open_node(&self.path)?;
        let id = source.input_id();
        if id.vendor() != self.identity.vendor
            || id.product() != self.identity.product
            || source.physical_path().unwrap_or_default() != self.identity.phys
            || source.name().unwrap_or_default() != self.name
            || source.unique_name().unwrap_or_default() != self.identity.uniq
        {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "device identity changed",
            ));
        }
        Ok(source)
    }
}

pub fn is_event_name(name: &str) -> bool {
    name.strip_prefix("event").is_some_and(|suffix| {
        !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit())
    })
}

fn bit_set(mask: &str, code: u16) -> bool {
    let code = u32::from(code);
    mask.split_ascii_whitespace()
        .rev()
        .nth((code / usize::BITS) as usize)
        .and_then(|word| usize::from_str_radix(word, 16).ok())
        .is_some_and(|word| word & (1 << (code % usize::BITS)) != 0)
}

fn typing_keyboard(keys: &str) -> bool {
    [
        KeyCode::KEY_A,
        KeyCode::KEY_Z,
        KeyCode::KEY_SPACE,
        KeyCode::KEY_ENTER,
        KeyCode::KEY_LEFTCTRL,
        KeyCode::KEY_LEFTALT,
        KeyCode::KEY_ESC,
    ]
    .iter()
    .all(|key| bit_set(keys, key.0))
}

// Gaming mice may expose full keyboard maps for macros. Check the first
// interface on the same USB device, never an upstream hub or another port.
fn primary_usb_mouse(event: &Path) -> bool {
    let Ok(path) = fs::canonicalize(event) else {
        return true;
    };
    for parent in path.ancestors() {
        let Some((device, interface)) = parent
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|name| name.split_once(':'))
        else {
            continue;
        };
        let Some((config, _)) = interface.split_once('.') else {
            continue;
        };
        if !parent.join("bInterfaceProtocol").exists() {
            continue;
        }
        let primary = parent.with_file_name(format!("{device}:{config}.0"));
        return fs::read_to_string(primary.join("bInterfaceProtocol"))
            .is_ok_and(|value| value.trim() == "02");
    }
    false
}

fn classify(has_keys: bool, left_button: bool, rel_x: bool, rel_y: bool) -> Option<Kind> {
    if left_button && rel_x && rel_y {
        Some(Kind::Mouse)
    } else if has_keys && !rel_x && !rel_y {
        Some(Kind::Keyboard)
    } else {
        None
    }
}

pub fn parse_hex(value: &str) -> io::Result<u16> {
    u16::from_str_radix(value.strip_prefix("0x").unwrap_or(value), 16)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))
}

pub fn open_node(path: &Path) -> io::Result<RawDevice> {
    let file: File = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)?;
    RawDevice::from_fd(OwnedFd::from(file))
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Keyboard,
    Mouse,
}

pub fn create_output(source: &RawDevice, kind: Kind) -> io::Result<VirtualDevice> {
    let keys = source
        .supported_keys()
        .ok_or_else(|| io::Error::other("selected device has no EV_KEY capability"))?;
    let relative = source.supported_relative_axes();
    let has_axis = |axis| relative.is_some_and(|axes| axes.contains(axis));
    let actual_kind = classify(
        keys.iter().any(|key| key.0 > 0 && key.0 < KeyCode::BTN_0.0),
        keys.contains(KeyCode::BTN_LEFT),
        has_axis(RelativeAxisCode::REL_X),
        has_axis(RelativeAxisCode::REL_Y),
    );

    // Refuse to grab nodes whose events this probe cannot preserve.
    let supported = source.supported_events().iter().all(|event| {
        matches!(
            event,
            EventType::SYNCHRONIZATION
                | EventType::KEY
                | EventType::MISC
                | EventType::ABSOLUTE
                | EventType::RELATIVE
                | EventType::REPEAT
                | EventType::LED
        )
    });
    if actual_kind != Some(kind) || !supported {
        return Err(io::Error::other(
            "selected node is not a supported keyboard or relative mouse",
        ));
    }

    let mut builder = VirtualDevice::builder()?
        .name(OUTPUT_NAME)
        .input_id(source.input_id())
        .with_keys(keys)?
        .with_properties(source.properties())?;
    if let Some(axes) = relative {
        builder = builder.with_relative_axes(axes)?;
    }
    if let Some(misc) = source.misc_properties() {
        builder = builder.with_msc(misc)?;
    }
    for (axis, info) in source.get_absinfo()? {
        if axis.0 >= evdev::AbsoluteAxisCode::ABS_MT_SLOT.0 {
            return Err(io::Error::other(
                "the probe does not relay multitouch nodes",
            ));
        }
        builder = builder.with_absolute_axis(&UinputAbsSetup::new(axis, info))?;
    }
    builder.build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use evdev::AttributeSet;

    #[test]
    fn distinguishes_mouse_and_keyboard_interfaces() {
        assert_eq!(classify(true, false, false, false), Some(Kind::Keyboard));
        assert_eq!(classify(false, true, true, true), Some(Kind::Mouse));
        assert_eq!(classify(false, false, false, false), None);
        let mask = format!("1 {:x}", 1usize << KeyCode::KEY_A.0);
        assert!(bit_set(&mask, KeyCode::KEY_A.0));
        assert!(bit_set(&mask, usize::BITS as u16));
        assert!(!bit_set(&mask, KeyCode::KEY_B.0));
    }

    #[test]
    fn typing_profile_excludes_power_consumer_and_mouse_companions() {
        assert!(!typing_keyboard("0 0 0 1000000000000000 0"));
        assert!(typing_keyboard("fffffffffffffffe"));
        let temp = tempfile::tempdir().unwrap();
        let primary = temp.path().join("1-2:1.0");
        let companion = temp.path().join("1-2:1.2");
        fs::create_dir(&primary).unwrap();
        fs::create_dir_all(companion.join("input/event1")).unwrap();
        fs::write(companion.join("bInterfaceProtocol"), "01").unwrap();
        fs::write(primary.join("bInterfaceProtocol"), "02").unwrap();
        assert!(primary_usb_mouse(&companion.join("input/event1")));
        fs::write(primary.join("bInterfaceProtocol"), "01").unwrap();
        assert!(!primary_usb_mouse(&companion.join("input/event1")));
    }

    #[test]
    #[ignore = "requires write access to /dev/uinput"]
    fn created_uinput_device_is_excluded_and_removed_on_close() {
        let mut keys = AttributeSet::new();
        keys.insert(KeyCode::KEY_UNKNOWN);
        let mut device = VirtualDevice::builder()
            .unwrap()
            .name(OUTPUT_NAME)
            .with_keys(&keys)
            .unwrap()
            .build()
            .unwrap();
        let node = device
            .enumerate_dev_nodes_blocking()
            .unwrap()
            .next()
            .unwrap()
            .unwrap();
        let sysfs = Path::new("/sys/class/input").join(node.file_name().unwrap());
        assert_eq!(
            fs::read_to_string(sysfs.join("device/name"))
                .unwrap()
                .trim_end(),
            OUTPUT_NAME
        );
        assert!(Device::list()
            .unwrap()
            .iter()
            .all(|device| device.path != node));
        drop(device);
        assert!(!sysfs.exists());
    }
}
