use std::{io, path::Path};

use chatter_client::settings::{invalid, read_config};
use serde::Deserialize;

use crate::device::{Device, Identity, Kind};

const MAX_NODES: usize = 16;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Enrollment {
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
    pub fn load(path: &Path) -> io::Result<Self> {
        let config: Self = toml::from_str(&read_config(path)?).map_err(invalid)?;
        if config.devices.len() > MAX_NODES {
            return Err(invalid("too many enrolled devices"));
        }
        for (index, selector) in config.devices.iter().enumerate() {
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
