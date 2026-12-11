use std::{collections::BTreeMap, io};

use evdev::KeyCode;
use serde::{Deserialize, Serialize};

use crate::settings::invalid;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Shortcut {
    Toggle,
    Enable,
    Disable,
    TemporaryEnable,
    TemporaryDisable,
    ShowHide,
    HoldToBlock,
}

impl Shortcut {
    pub const ALL: [Self; 7] = [
        Self::Toggle,
        Self::Enable,
        Self::Disable,
        Self::TemporaryEnable,
        Self::TemporaryDisable,
        Self::ShowHide,
        Self::HoldToBlock,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Toggle => "Toggle Filtering",
            Self::Enable => "Enable Filtering",
            Self::Disable => "Disable Filtering",
            Self::TemporaryEnable => "End Temporary Bypass",
            Self::TemporaryDisable => "Temporarily Bypass Filtering",
            Self::ShowHide => "Show or Hide Window",
            Self::HoldToBlock => "Hold to Block",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Key {
    Exact(KeyCode),
    Either(KeyCode, KeyCode),
}

impl Key {
    pub fn modifier(name: &str) -> Option<Self> {
        use KeyCode as K;
        let (left, right) = match name {
            "ctrl" => (K::KEY_LEFTCTRL, K::KEY_RIGHTCTRL),
            "alt" => (K::KEY_LEFTALT, K::KEY_RIGHTALT),
            "shift" => (K::KEY_LEFTSHIFT, K::KEY_RIGHTSHIFT),
            "meta" => (K::KEY_LEFTMETA, K::KEY_RIGHTMETA),
            _ => return None,
        };
        Some(Self::Either(left, right))
    }

    pub fn matches(self, key: KeyCode) -> bool {
        match self {
            Self::Exact(exact) => exact == key,
            Self::Either(left, right) => left == key || right == key,
        }
    }

    fn overlaps(self, other: Self) -> bool {
        match other {
            Self::Exact(key) => self.matches(key),
            Self::Either(left, right) => self.matches(left) || self.matches(right),
        }
    }
}

pub type Bindings = BTreeMap<Shortcut, String>;

pub fn compile(bindings: &Bindings) -> io::Result<Vec<(Shortcut, Vec<Key>)>> {
    let mut shortcuts = Vec::<(Shortcut, Vec<Key>)>::new();
    for (&action, value) in bindings {
        if value.trim().is_empty() {
            continue;
        }
        let mut keys = Vec::new();
        for part in value.split('+').map(str::trim) {
            let key = Key::modifier(&part.to_ascii_lowercase())
                .or_else(|| {
                    if !part.starts_with("KEY_") {
                        return None;
                    }
                    part.parse::<KeyCode>()
                        .ok()
                        .filter(|&key| key != KeyCode::KEY_RESERVED)
                        .map(Key::Exact)
                })
                .ok_or_else(|| {
                    invalid(format!("{} has an unknown key {part:?}", action.label()))
                })?;
            if keys.iter().any(|&other| key.overlaps(other)) {
                return Err(invalid(format!("{} repeats a key", action.label())));
            }
            keys.push(key);
        }
        keys.sort_unstable();
        if [
            KeyCode::KEY_LEFTCTRL,
            KeyCode::KEY_LEFTALT,
            KeyCode::KEY_ESC,
        ]
        .iter()
        .all(|&code| keys.iter().any(|key| key.matches(code)))
        {
            return Err(invalid(
                "Left Ctrl + Left Alt + Esc is reserved for emergency release",
            ));
        }
        if shortcuts.iter().any(|(_, other)| {
            keys.len() == other.len()
                && keys
                    .iter()
                    .all(|&key| other.iter().any(|&k| key.overlaps(k)))
                && other
                    .iter()
                    .all(|&key| keys.iter().any(|&k| key.overlaps(k)))
        }) {
            return Err(invalid(format!(
                "{} conflicts with another shortcut",
                action.label()
            )));
        }
        shortcuts.push((action, keys));
    }
    shortcuts.sort_by_key(|(_, keys)| std::cmp::Reverse(keys.len()));
    Ok(shortcuts)
}
