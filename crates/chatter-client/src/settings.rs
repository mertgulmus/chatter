use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Read},
    path::Path,
    time::Duration,
};

use chatter_filter::{Button, Input, MeasureFrom, Settings};
use evdev::KeyCode;
use serde::{Deserialize, Serialize};

use crate::{
    protocol::MAX_SETTINGS,
    shortcuts::{self, Bindings, Shortcut},
};

pub const MOUSE_BUTTONS: std::ops::RangeInclusive<u16> = KeyCode::BTN_LEFT.0..=KeyCode::BTN_TASK.0;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Timing {
    #[default]
    Press,
    Release,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct SettingsFile {
    version: u8,
    pub enabled: bool,
    pub global_threshold_ms: u32,
    pub minimum_chatter_ms: u32,
    pub measure_from: Timing,
    pub other_key_resets_timeout: bool,
    pub start_hidden: bool,
    pub resume_at_login: bool,
    pub close_to_tray: bool,
    pub hide_tray_icon: bool,
    pub shortcuts: Bindings,
    pub bypass_fullscreen: bool,
    pub bypass_only_on_focus: bool,
    pub bypass_programs: Vec<String>,
    pub play_chatter_sound: bool,
    pub save_stats: bool,
    pub save_chatter_log: bool,
    pub thresholds_ms: BTreeMap<String, u32>,
}

impl Default for SettingsFile {
    fn default() -> Self {
        Self {
            version: 1,
            enabled: false,
            global_threshold_ms: 100,
            minimum_chatter_ms: 0,
            measure_from: Timing::Press,
            other_key_resets_timeout: false,
            start_hidden: false,
            resume_at_login: true,
            close_to_tray: true,
            hide_tray_icon: false,
            shortcuts: Bindings::new(),
            bypass_fullscreen: false,
            bypass_only_on_focus: false,
            bypass_programs: Vec::new(),
            play_chatter_sound: false,
            save_stats: false,
            save_chatter_log: false,
            thresholds_ms: BTreeMap::new(),
        }
    }
}

impl SettingsFile {
    pub fn parse(text: &str) -> io::Result<Settings> {
        Self::from_toml(text)?.filter_settings()
    }

    pub fn from_toml(text: &str) -> io::Result<Self> {
        toml::from_str(text).map_err(invalid)
    }

    pub fn serialize(&self) -> io::Result<String> {
        toml::to_string(self).map_err(invalid)
    }

    pub fn filter_settings(&self) -> io::Result<Settings> {
        if self.version != 1 {
            return Err(invalid(format!(
                "unsupported settings version {}",
                self.version
            )));
        }
        shortcuts::compile(&self.shortcuts)?;
        let mut settings = Settings {
            enabled: self.enabled,
            global_threshold: millis(self.global_threshold_ms),
            minimum_chatter_time: millis(self.minimum_chatter_ms),
            measure_from: match self.measure_from {
                Timing::Press => MeasureFrom::Press,
                Timing::Release => MeasureFrom::Release,
            },
            other_key_resets_timeout: self.other_key_resets_timeout,
            ..Settings::default()
        };
        for (name, threshold) in &self.thresholds_ms {
            let input = parse_input_name(name)?;
            if settings
                .overrides
                .insert(input, millis(*threshold))
                .is_some()
            {
                return Err(invalid(format!("multiple thresholds for {name:?}")));
            }
        }
        Ok(settings)
    }

    pub fn import_windows(text: &str) -> (Self, Vec<String>) {
        Self::default().overlay_windows(text)
    }

    pub fn overlay_windows(mut self, text: &str) -> (Self, Vec<String>) {
        let mut diagnostics = Vec::new();
        for (index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((name, value)) = line.split_once(':') else {
                diagnostics.push(format!(
                    "line {}: expected a setting name and value",
                    index + 1
                ));
                continue;
            };
            let name = name.trim().to_ascii_lowercase();
            if let Err(message) = self.apply_windows(&name, value.trim()) {
                diagnostics.push(format!("line {} ({name}): {message}", index + 1));
            }
        }
        (self, diagnostics)
    }

    fn import_shortcut(&mut self, name: &str, value: &str) -> Result<(), &'static str> {
        let action = match name {
            "toggle" => Shortcut::Toggle,
            "enable" => Shortcut::Enable,
            "disable" => Shortcut::Disable,
            "tempenable" => Shortcut::TemporaryEnable,
            "tempdisable" => Shortcut::TemporaryDisable,
            "showform" => Shortcut::ShowHide,
            "tempblock" => Shortcut::HoldToBlock,
            _ => return Err("unknown shortcut"),
        };
        if value.is_empty() {
            return Ok(());
        }
        let keys = value
            .split('+')
            .map(|part| {
                let name = part.trim().to_ascii_lowercase();
                match name.as_str() {
                    "ctrl" | "control" => Some("Ctrl".into()),
                    "alt" => Some("Alt".into()),
                    "shift" => Some("Shift".into()),
                    "win" => Some("Meta".into()),
                    "pause" => Some("KEY_PAUSE".into()),
                    _ => windows_key(&name).filter(|key| key.starts_with("KEY_")),
                }
            })
            .collect::<Option<Vec<_>>>()
            .ok_or("map the shortcut to Linux key codes")?;
        let mut bindings = self.shortcuts.clone();
        bindings.insert(action, keys.join("+"));
        shortcuts::compile(&bindings)
            .map_err(|_| "shortcut conflicts with another binding or is reserved")?;
        self.shortcuts = bindings;
        Ok(())
    }

    fn apply_windows(&mut self, name: &str, value: &str) -> Result<(), &'static str> {
        match name {
            "is_enabled" => self.enabled = boolean(value)?,
            "global_chatter" => self.global_threshold_ms = threshold(value)?,
            "minimum_chatter_time" => self.minimum_chatter_ms = threshold(value)?,
            "measure_from" => {
                self.measure_from = match value.to_ascii_lowercase().as_str() {
                    "press" => Timing::Press,
                    "release" => Timing::Release,
                    _ => return Err("expected Press or Release"),
                };
            }
            "other_key_resets_timeout" => self.other_key_resets_timeout = boolean(value)?,
            "hide_in_system_tray" => {
                self.start_hidden = boolean(value)?;
            }
            "disable_tray_icon" => self.hide_tray_icon = boolean(value)?,
            "auto_disable_on_fullscreen" => self.bypass_fullscreen = boolean(value)?,
            "disable_only_on_focus" => self.bypass_only_on_focus = boolean(value)?,
            "save_stats" => self.save_stats = boolean(value)?,
            "save_chatter_log" => self.save_chatter_log = boolean(value)?,
            "auto_disable_programs" if value.is_empty() => {}
            "auto_disable_programs" => {
                return Err("map Windows program names to Linux executables")
            }
            "exclude_injected" => return Err("Linux excludes virtual input devices by default"),
            name if name.starts_with("hotkey_") => self.import_shortcut(&name[7..], value)?,
            name if name.starts_with("key.") => {
                let input =
                    windows_key(&name[4..]).ok_or("map this Windows key to an evdev code")?;
                self.thresholds_ms.insert(input, threshold(value)?);
            }
            _ => return Err("unknown setting"),
        }
        Ok(())
    }
}

pub fn parse_input_name(name: &str) -> io::Result<Input> {
    if name == "wheel_change" {
        return Ok(Input::VerticalWheel);
    }
    let key = name
        .parse::<KeyCode>()
        .map_err(|_| invalid(format!("unknown input {name:?}")))?;
    if MOUSE_BUTTONS.contains(&key.0) {
        Ok(Input::Button(Button::Mouse(key.0)))
    } else if name.starts_with("KEY_") && key != KeyCode::KEY_RESERVED {
        Ok(Input::Button(Button::Key(key.0)))
    } else {
        Err(invalid(format!("unsupported button {name:?}")))
    }
}

fn windows_key(name: &str) -> Option<String> {
    let code = match name {
        "mouse_left" => "BTN_LEFT",
        "mouse_right" => "BTN_RIGHT",
        "mouse_middle" => "BTN_MIDDLE",
        "mouse_forward" => "BTN_EXTRA",
        "mouse_backward" => "BTN_SIDE",
        "wheel_change" => "wheel_change",
        "back" => "KEY_BACKSPACE",
        "return" | "enter" => "KEY_ENTER",
        "escape" => "KEY_ESC",
        "capital" | "capslock" => "KEY_CAPSLOCK",
        "lshiftkey" => "KEY_LEFTSHIFT",
        "rshiftkey" => "KEY_RIGHTSHIFT",
        "lcontrolkey" => "KEY_LEFTCTRL",
        "rcontrolkey" => "KEY_RIGHTCTRL",
        "lmenu" => "KEY_LEFTALT",
        "rmenu" => "KEY_RIGHTALT",
        "lwin" => "KEY_LEFTMETA",
        "rwin" => "KEY_RIGHTMETA",
        "prior" | "pageup" => "KEY_PAGEUP",
        "next" | "pagedown" => "KEY_PAGEDOWN",
        "tab" | "space" | "left" | "right" | "up" | "down" | "home" | "end" | "insert"
        | "delete" | "numlock" => return Some(format!("KEY_{}", name.to_ascii_uppercase())),
        _ => {
            if name.len() == 1 && name.as_bytes()[0].is_ascii_lowercase() {
                return Some(format!("KEY_{}", name.to_ascii_uppercase()));
            }
            if let Some(digit) = name.strip_prefix('d') {
                if digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit() {
                    return Some(format!("KEY_{digit}"));
                }
            }
            if let Some(number) = name.strip_prefix('f') {
                if let Ok(number) = number.parse::<u8>() {
                    if (1..=24).contains(&number) {
                        return Some(format!("KEY_F{number}"));
                    }
                }
            }
            return None;
        }
    };
    Some(code.to_owned())
}

pub fn read_config(path: &Path) -> io::Result<String> {
    let mut text = String::new();
    File::open(path)?
        .take((MAX_SETTINGS + 1) as u64)
        .read_to_string(&mut text)?;
    if text.len() > MAX_SETTINGS {
        return Err(invalid("configuration file is too large"));
    }
    Ok(text)
}

pub fn invalid(message: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

fn threshold(value: &str) -> Result<u32, &'static str> {
    value
        .parse()
        .map_err(|_| "expected a nonnegative millisecond value")
}

fn boolean(value: &str) -> Result<bool, &'static str> {
    value
        .to_ascii_lowercase()
        .parse()
        .map_err(|_| "expected true or false")
}

fn millis(ms: u32) -> Duration {
    Duration::from_millis(u64::from(ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_requires_explicit_opt_in_even_for_existing_settings() {
        assert!(!SettingsFile::default().play_chatter_sound);
        let mut settings = SettingsFile::from_toml("version = 1\nenabled = true").unwrap();
        assert!(!settings.play_chatter_sound);
        settings.play_chatter_sound = true;
        assert!(
            SettingsFile::from_toml(&settings.serialize().unwrap())
                .unwrap()
                .play_chatter_sound
        );
    }

    #[test]
    fn imports_filter_settings_and_reports_unmapped_entries() {
        let (file, diagnostics) = SettingsFile::import_windows(concat!(
            "\u{feff}# Settings\r\n",
            "is_enabled: TRUE\r\n",
            "measure_from: Release\r\n",
            "global_chatter: 85\r\n",
            "key.L: 0\r\n",
            "key.mouse_forward: 30\r\n",
            "key.wheel_change: 45\r\n",
            "key.Oemtilde: 20\r\n",
            "auto_disable_programs: game.exe\r\n",
            "hotkey_toggle: Ctrl+Alt+G\r\n",
        ));
        assert_eq!(diagnostics.len(), 2);
        assert_eq!(file.shortcuts[&Shortcut::Toggle], "Ctrl+Alt+KEY_G");
        assert!(diagnostics[0].starts_with("line 8"));
        let settings = SettingsFile::parse(&file.serialize().unwrap()).unwrap();
        assert!(settings.enabled);
        assert_eq!(settings.measure_from, MeasureFrom::Release);
        assert_eq!(settings.global_threshold, millis(85));
        assert_eq!(
            settings.overrides[&Input::Button(Button::Key(KeyCode::KEY_L.0))],
            millis(0)
        );
        assert_eq!(
            settings.overrides[&Input::Button(Button::Mouse(KeyCode::BTN_EXTRA.0))],
            millis(30)
        );
        assert_eq!(settings.overrides[&Input::VerticalWheel], millis(45));
    }

    #[test]
    fn import_preserves_local_preferences_and_unmapped_entries() {
        let base = SettingsFile::from_toml(
            "resume_at_login = false\nplay_chatter_sound = true\nbypass_programs = ['game']",
        )
        .unwrap();
        let (draft, warnings) = base.overlay_windows(
            "key.H: 85\nhide_in_system_tray: false\nauto_disable_programs: game.exe",
        );
        assert!(!draft.resume_at_login);
        assert!(draft.close_to_tray && draft.play_chatter_sound);
        assert_eq!(draft.bypass_programs, ["game"]);
        assert_eq!(draft.thresholds_ms["KEY_H"], 85);
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn rejects_unrecognized_settings_versions_and_keys() {
        assert!(SettingsFile::parse("version = 2").is_err());
        assert!(SettingsFile::parse("[thresholds_ms]\nKEY_IMAGINARY = 0").is_err());
    }
}
