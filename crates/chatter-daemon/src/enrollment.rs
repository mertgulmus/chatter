use std::{io, path::Path};

use chatter_client::settings::{invalid, read_config};
use serde::Deserialize;

use crate::device::{Device, Identity, Kind};

pub const MAX_NODES: usize = 16;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Enrollment {
    pub automatic_keyboards: bool,
    pub automatic_mice: bool,
    pub devices: Vec<Selector>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selector {
    identity: Identity,
    pub kind: Kind,
    name: Option<String>,
}

impl Enrollment {
    pub fn automatic(&self, device: &Device) -> bool {
        device.automatic
            && match device.kind {
                Some(Kind::Keyboard) => self.automatic_keyboards,
                Some(Kind::Mouse) => self.automatic_mice,
                None => false,
            }
    }

    pub fn has_targets(&self) -> bool {
        self.automatic_keyboards || self.automatic_mice || !self.devices.is_empty()
    }

    pub fn load(path: &Path) -> io::Result<Self> {
        let config: Self = toml::from_str(&read_config(path)?).map_err(invalid)?;
        if config.devices.len() > MAX_NODES {
            return Err(invalid("too many enrolled devices"));
        }
        for (index, selector) in config.devices.iter().enumerate() {
            if match selector.kind {
                Kind::Keyboard => config.automatic_keyboards,
                Kind::Mouse => config.automatic_mice,
            } {
                return Err(invalid(
                    "choose automatic or explicit selection for each device type",
                ));
            }
            if selector.identity.phys.is_empty() {
                return Err(invalid("device physical path must be nonempty"));
            }
            if config.devices[..index].iter().any(|other| {
                selector.identity == other.identity
                    && selector.kind == other.kind
                    && (selector.name.is_none()
                        || other.name.is_none()
                        || selector.name == other.name)
            }) {
                return Err(invalid("overlapping device selectors"));
            }
        }
        Ok(config)
    }
}

impl Selector {
    pub fn matches(&self, device: &Device) -> bool {
        self.identity == device.identity
            && Some(self.kind) == device.kind
            && self.name.as_ref().is_none_or(|name| *name == device.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(kind: Kind) -> Device {
        Device {
            name: "test".into(),
            path: "/dev/input/event1".into(),
            kind: Some(kind),
            automatic: true,
            identity: Identity {
                vendor: 1,
                product: 2,
                phys: "usb-port".into(),
                uniq: String::new(),
            },
        }
    }

    #[test]
    fn packaged_policy_is_keyboard_only_and_legacy_files_stay_manual() {
        let policy: Enrollment =
            toml::from_str(include_str!("../../../deploy/devices.toml")).unwrap();
        let mut keyboard = candidate(Kind::Keyboard);
        let mouse = candidate(Kind::Mouse);
        assert!(policy.has_targets());
        assert!(policy.automatic(&keyboard));
        assert!(!policy.automatic(&mouse));
        keyboard.automatic = false;
        assert!(!policy.automatic(&keyboard));
        let empty: Enrollment = toml::from_str("").unwrap();
        assert!(!empty.has_targets());
        let manual: Enrollment = toml::from_str(
            r#"
[[devices]]
kind = "mouse"
identity = {vendor=1, product=2, phys="usb-port", uniq=""}
"#,
        )
        .unwrap();
        assert!(manual.devices[0].matches(&mouse));
        assert!(!manual.automatic(&candidate(Kind::Keyboard)));
    }

    #[test]
    fn explicit_mouse_can_coexist_with_automatic_keyboards() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("devices.toml");
        let text = r#"automatic_keyboards = true
[[devices]]
kind = "mouse"
identity = {vendor=1, product=2, phys="usb-port", uniq=""}
"#;
        std::fs::write(&path, text).unwrap();
        assert!(Enrollment::load(&path).is_ok());
        std::fs::write(&path, text.replace("mouse", "keyboard")).unwrap();
        assert!(Enrollment::load(&path).is_err());
    }
}
