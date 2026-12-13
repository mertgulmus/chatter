use std::collections::{BTreeMap, HashMap, HashSet};

use chatter_client::shortcuts::{Key, Shortcut};
use chatter_filter::{Action, Button, Decision, Event, Filter, Settings};
use evdev::{EventType, InputEvent, KeyCode};

#[derive(Default)]
pub struct Shortcuts {
    pub bindings: Vec<(Shortcut, Vec<Key>)>,
    pub temporary_bypass: bool,
    pub window_toggles: u64,
    debounce: HashMap<usize, BTreeMap<Shortcut, Filter>>,
    timing: Settings,
    pressed: HashMap<usize, HashSet<KeyCode>>,
}

impl Shortcuts {
    pub fn configure(&mut self, bindings: Vec<(Shortcut, Vec<Key>)>, settings: &Settings) {
        self.bindings = bindings;
        self.timing = settings.clone();
        // Toggle must debounce even after its first press disables filtering.
        self.timing.enabled = true;
        self.debounce.clear();
    }

    pub fn clear_devices(&mut self) {
        self.pressed.clear();
        self.debounce.clear();
        self.temporary_bypass = false;
    }

    pub fn disconnect(&mut self, device: usize) {
        self.pressed.remove(&device);
        self.debounce.remove(&device);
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
        let at = event
            .timestamp()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        let button = Button::Key(code.0);
        match event.value() {
            0 => {
                if let Some(filters) = self.debounce.get_mut(&device) {
                    for filter in filters.values_mut() {
                        filter.process(Event::Button(button, Action::Release), at);
                    }
                }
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
        let Some(action) = action else { return false };
        if action == Shortcut::HoldToBlock {
            return false;
        }
        let filter = self
            .debounce
            .entry(device)
            .or_default()
            .entry(action)
            .or_insert_with(|| Filter::new(self.timing.clone()));
        if filter.process(Event::Button(button, Action::Press), at) != Decision::Forward {
            // Consume the bounce as well, so it cannot reach the application.
            return true;
        }
        match action {
            Shortcut::Toggle => *enabled = !*enabled,
            Shortcut::Enable => *enabled = true,
            Shortcut::Disable => *enabled = false,
            Shortcut::TemporaryEnable => self.temporary_bypass = false,
            Shortcut::TemporaryDisable => self.temporary_bypass = true,
            Shortcut::ShowHide => self.window_toggles = self.window_toggles.wrapping_add(1),
            Shortcut::HoldToBlock => return false,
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
    fn shortcut_bounce_cannot_undo_toggle_and_release_is_paired() {
        let mut shortcuts = Shortcuts::default();
        shortcuts.configure(
            compile(&[(Shortcut::Toggle, "Ctrl+KEY_F9".into())].into()).unwrap(),
            &Settings::default(),
        );
        let mut enabled = true;
        let ctrl = InputEvent::new(1, KeyCode::KEY_LEFTCTRL.0, 1);
        shortcuts.event(0, ctrl, &mut enabled);
        for (ms, value, expected) in [
            (0, 1, false),
            (2, 0, false),
            (5, 1, false),
            (10, 0, false),
            (100, 1, true),
        ] {
            let event = InputEvent::new(1, KeyCode::KEY_F9.0, value);
            let mut raw = *event.as_ref();
            raw.time.tv_usec = ms * 1000;
            assert_eq!(shortcuts.event(0, raw.into(), &mut enabled), value == 1);
            assert_eq!(enabled, expected);
        }
    }

    #[test]
    fn distinct_actions_can_share_a_trigger_key() {
        let mut shortcuts = Shortcuts::default();
        shortcuts.configure(
            compile(
                &[
                    (Shortcut::Disable, "Ctrl+KEY_F9".into()),
                    (Shortcut::Enable, "Alt+KEY_F9".into()),
                ]
                .into(),
            )
            .unwrap(),
            &Settings::default(),
        );
        let mut enabled = true;
        for (modifier, expected) in [(KeyCode::KEY_LEFTCTRL, false), (KeyCode::KEY_LEFTALT, true)] {
            for (key, value) in [
                (modifier, 1),
                (KeyCode::KEY_F9, 1),
                (KeyCode::KEY_F9, 0),
                (modifier, 0),
            ] {
                shortcuts.event(0, InputEvent::new(1, key.0, value), &mut enabled);
            }
            assert_eq!(enabled, expected);
        }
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
