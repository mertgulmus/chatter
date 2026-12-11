use std::collections::{HashMap, HashSet};

use chatter_client::shortcuts::{Key, Shortcut};
use evdev::{EventType, InputEvent, KeyCode};

#[derive(Default)]
pub struct Shortcuts {
    pub bindings: Vec<(Shortcut, Vec<Key>)>,
    pub temporary_bypass: bool,
    pub window_toggles: u64,
    pressed: HashMap<usize, HashSet<KeyCode>>,
}

impl Shortcuts {
    pub fn clear_devices(&mut self) {
        self.pressed.clear();
        self.temporary_bypass = false;
    }

    pub fn disconnect(&mut self, device: usize) {
        self.pressed.remove(&device);
    }

    fn down(&self, key: Key) -> bool {
        self.pressed
            .values()
            .any(|keys| keys.iter().any(|&code| key.matches(code)))
    }

    pub fn blocking(&self) -> bool {
        self.bindings.iter().any(|(action, keys)| {
            *action == Shortcut::HoldToBlock && keys.iter().all(|&key| self.down(key))
        })
    }

    pub fn event(&mut self, device: usize, event: InputEvent, enabled: &mut bool) -> bool {
        if event.event_type() != EventType::KEY {
            return false;
        }
        let code = KeyCode(event.code());
        match event.value() {
            0 => {
                if let Some(keys) = self.pressed.get_mut(&device) {
                    keys.remove(&code);
                }
                return false;
            }
            1 => {}
            _ => return false,
        }
        if self.down(Key::Exact(code)) {
            self.pressed.entry(device).or_default().insert(code);
            return false;
        }
        let action = self.bindings.iter().find_map(|(action, keys)| {
            let already_complete = keys.iter().all(|&key| self.down(key));
            (!already_complete && keys.iter().all(|&key| key.matches(code) || self.down(key)))
                .then_some(*action)
        });
        self.pressed.entry(device).or_default().insert(code);
        match action {
            Some(Shortcut::Toggle) => *enabled = !*enabled,
            Some(Shortcut::Enable) => *enabled = true,
            Some(Shortcut::Disable) => *enabled = false,
            Some(Shortcut::TemporaryEnable) => self.temporary_bypass = false,
            Some(Shortcut::TemporaryDisable) => self.temporary_bypass = true,
            Some(Shortcut::ShowHide) => self.window_toggles = self.window_toggles.wrapping_add(1),
            Some(Shortcut::HoldToBlock) | None => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chatter_client::shortcuts::compile;

    #[test]
    fn release_is_tracked_while_bindings_are_empty() {
        let mut shortcuts = Shortcuts::default();
        let mut enabled = true;
        let hold = compile(&[(Shortcut::HoldToBlock, "KEY_RIGHTCTRL".into())].into()).unwrap();
        shortcuts.bindings = hold.clone();
        let ctrl = |value| InputEvent::new(EventType::KEY.0, KeyCode::KEY_RIGHTCTRL.0, value);
        shortcuts.event(0, ctrl(1), &mut enabled);
        assert!(shortcuts.blocking());
        shortcuts.bindings.clear();
        shortcuts.event(0, ctrl(0), &mut enabled);
        shortcuts.bindings = hold;
        assert!(!shortcuts.blocking());
    }

    #[test]
    fn chords_track_both_devices_and_ignore_repeat() {
        let mut shortcuts = Shortcuts {
            bindings: compile(
                &[
                    (Shortcut::Toggle, "Ctrl+KEY_F9".into()),
                    (Shortcut::HoldToBlock, "KEY_PAUSE".into()),
                ]
                .into(),
            )
            .unwrap(),
            ..Default::default()
        };
        let mut enabled = false;
        let mut send = |shortcuts: &mut Shortcuts, node, key: KeyCode, value| {
            shortcuts.event(node, InputEvent::new(1, key.0, value), &mut enabled)
        };
        assert!(!send(&mut shortcuts, 0, KeyCode::KEY_RIGHTCTRL, 1));
        assert!(send(&mut shortcuts, 1, KeyCode::KEY_F9, 1));
        assert!(!send(&mut shortcuts, 1, KeyCode::KEY_F9, 2));
        assert!(!send(&mut shortcuts, 1, KeyCode::KEY_PAUSE, 1));
        assert!(shortcuts.blocking());
        shortcuts.disconnect(1);
        assert!(!shortcuts.blocking());
        assert!(enabled);
    }
}
