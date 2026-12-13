//! Filter for an ordered event stream from one physical input device.
//!
//! Use one instance per evdev node so identical codes on separate devices have
//! independent press/release state. Callers supply monotonic event timestamps.

use std::{collections::HashMap, time::Duration};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Button {
    Key(u16),
    Mouse(u16),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Press,
    Repeat,
    Release,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    Positive,
    Negative,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Input {
    Button(Button),
    VerticalWheel,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    Button(Button, Action),
    /// Submit one logical scroll movement. Apply the result to both evdev
    /// representations if the frame contains legacy and high-resolution values.
    VerticalScroll(Direction),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Decision {
    Forward,
    /// The press or direction change that started a suppressed sequence.
    Chatter {
        elapsed: Duration,
    },
    /// A duplicate press, repeat or release belonging to a suppressed press.
    Suppress,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MeasureFrom {
    Press,
    Release,
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub enabled: bool,
    pub global_threshold: Duration,
    pub minimum_chatter_time: Duration,
    pub measure_from: MeasureFrom,
    pub other_key_resets_timeout: bool,
    /// An absent entry uses the keyboard default (zero for mouse input).
    /// A zero entry explicitly opts that input out.
    pub overrides: HashMap<Input, Duration>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            global_threshold: Duration::from_millis(100),
            minimum_chatter_time: Duration::ZERO,
            measure_from: MeasureFrom::Press,
            other_key_resets_timeout: false,
            overrides: HashMap::new(),
        }
    }
}

#[derive(Default)]
struct Timing {
    press: Option<Duration>,
    release: Option<Duration>,
}

#[derive(Clone, Copy)]
enum Held {
    Forwarded,
    Suppressed,
}

impl Held {
    fn decision(self) -> Decision {
        match self {
            Self::Forwarded => Decision::Forward,
            Self::Suppressed => Decision::Suppress,
        }
    }
}

#[derive(Default)]
struct ButtonState {
    timing: Timing,
    held: Option<Held>,
}

#[derive(Default)]
pub struct Filter {
    settings: Settings,
    buttons: HashMap<Button, ButtonState>,
    wheel_timing: Timing,
    wheel_direction: Option<Direction>,
    last_pressed: Option<Input>,
}

impl Filter {
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            ..Self::default()
        }
    }

    /// Keep pairing in-flight events even when the blocker is turned off.
    pub fn set_settings(&mut self, settings: Settings) {
        self.set_enabled(settings.enabled);
        self.settings = settings;
    }

    pub fn monitored(&self, input: Input) -> bool {
        self.settings.enabled
            && (self.settings.overrides.contains_key(&input)
                || (matches!(input, Input::Button(Button::Key(_)))
                    && !self.settings.global_threshold.is_zero()))
    }

    pub fn process(&mut self, event: Event, at: Duration) -> Decision {
        self.process_with_block(event, at, false)
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if enabled && !self.settings.enabled {
            // Keep held keys paired, but start a new timing window after bypass.
            self.buttons.retain(|_, state| {
                state.timing = Timing::default();
                state.held.is_some()
            });
            self.last_pressed = None;
            self.wheel_timing = Timing::default();
            self.wheel_direction = None;
        }
        self.settings.enabled = enabled;
    }

    /// The hold shortcut blocks new presses and repeats. Forwarded presses
    /// retain their release, so ending a hold cannot leave a modifier down.
    pub fn process_with_block(&mut self, event: Event, at: Duration, block: bool) -> Decision {
        match event {
            Event::Button(button, action) => self.button(button, action, at, block),
            Event::VerticalScroll(_) if block => Decision::Suppress,
            Event::VerticalScroll(direction) => self.scroll(direction, at),
        }
    }

    fn button(&mut self, button: Button, action: Action, at: Duration, block: bool) -> Decision {
        let state = self.buttons.entry(button).or_default();
        match action {
            Action::Press => {
                if let Some(held) = state.held {
                    return held.decision();
                }

                let decision = if block {
                    Decision::Suppress
                } else {
                    press(
                        &self.settings,
                        &mut self.last_pressed,
                        Input::Button(button),
                        &mut state.timing,
                        at,
                    )
                };
                state.held = Some(match decision {
                    Decision::Forward => Held::Forwarded,
                    _ => Held::Suppressed,
                });
                decision
            }
            Action::Repeat if block => Decision::Suppress,
            Action::Repeat => state.held.map_or(Decision::Forward, Held::decision),
            Action::Release => match state.held.take() {
                Some(Held::Suppressed) => Decision::Suppress,
                _ => {
                    if state.timing.press.is_some() {
                        state.timing.release = Some(at);
                    }
                    Decision::Forward
                }
            },
        }
    }

    fn scroll(&mut self, direction: Direction, at: Duration) -> Decision {
        if self.wheel_direction == Some(direction) {
            return Decision::Forward;
        }

        let decision = press(
            &self.settings,
            &mut self.last_pressed,
            Input::VerticalWheel,
            &mut self.wheel_timing,
            at,
        );
        if decision == Decision::Forward {
            self.wheel_direction = Some(direction);
            self.wheel_timing.release = Some(at);
        }
        decision
    }
}

fn press(
    settings: &Settings,
    last_pressed: &mut Option<Input>,
    input: Input,
    timing: &mut Timing,
    at: Duration,
) -> Decision {
    let different_input = last_pressed.replace(input) != Some(input);
    let threshold = settings
        .overrides
        .get(&input)
        .copied()
        .unwrap_or(match input {
            Input::Button(Button::Key(_)) => settings.global_threshold,
            _ => Duration::ZERO,
        });

    if settings.enabled && !(settings.other_key_resets_timeout && different_input) {
        let previous = match settings.measure_from {
            MeasureFrom::Press => timing.press,
            MeasureFrom::Release => timing.release,
        };
        if let Some(elapsed) = previous.and_then(|previous| at.checked_sub(previous)) {
            if elapsed >= settings.minimum_chatter_time && elapsed < threshold {
                return Decision::Chatter { elapsed };
            }
        }
    }

    timing.press = Some(at);
    Decision::Forward
}
