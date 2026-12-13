use std::{io, time::Duration};

use chatter_client::settings::MOUSE_BUTTONS;
use chatter_filter::{Action, Button, Decision, Direction, Event, Filter, Input};
use evdev::{EventType, InputEvent, MiscCode, RelativeAxisCode, SynchronizationCode};

const MAX_FRAME_EVENTS: usize = 1024;

pub struct InputPolicy {
    pub filtering: bool,
    pub block: bool,
}

#[derive(Default)]
pub struct Frame {
    events: Vec<InputEvent>,
}

impl Frame {
    pub fn push(&mut self, event: InputEvent) -> io::Result<bool> {
        if event.event_type() == EventType::SYNCHRONIZATION {
            match SynchronizationCode(event.code()) {
                SynchronizationCode::SYN_DROPPED => {
                    return Err(io::Error::other("evdev reported lost events"));
                }
                SynchronizationCode::SYN_REPORT => return Ok(true),
                _ => {}
            }
        }
        if self.events.len() == MAX_FRAME_EVENTS {
            return Err(io::Error::other("evdev frame exceeded its size limit"));
        }
        self.events.push(event);
        Ok(false)
    }

    pub fn filter_into(
        &mut self,
        filter: &mut Filter,
        at: Duration,
        output: &mut Vec<InputEvent>,
        mut control: impl FnMut(Option<InputEvent>) -> Option<InputPolicy>,
        mut observe: impl FnMut(Input, Decision),
    ) {
        output.clear();
        let scroll = wheel_direction(&self.events, RelativeAxisCode::REL_WHEEL_HI_RES)
            .or_else(|| wheel_direction(&self.events, RelativeAxisCode::REL_WHEEL));
        let drop_scroll = scroll.is_some_and(|direction| {
            let block = apply_control(filter, control(None));
            let decision = filter.process_with_block(Event::VerticalScroll(direction), at, block);
            if filter.monitored(Input::VerticalWheel) {
                observe(Input::VerticalWheel, decision);
            }
            decision != Decision::Forward
        });
        let mut scans = Vec::new();
        for event in self.events.drain(..) {
            match event.event_type() {
                EventType::MISC if event.code() == MiscCode::MSC_SCAN.0 => scans.push(event),
                EventType::KEY => {
                    let block = apply_control(filter, control(Some(event)));
                    if filter_key(filter, event, at, block, &mut observe) == Decision::Forward {
                        output.append(&mut scans);
                        output.push(event);
                    }
                    scans.clear();
                }
                EventType::RELATIVE if drop_scroll && is_vertical_wheel(event) => {}
                _ => {
                    // Linux places MSC_SCAN immediately before its EV_KEY.
                    scans.clear();
                    output.push(event);
                }
            }
        }
    }
}

fn wheel_direction(events: &[InputEvent], axis: RelativeAxisCode) -> Option<Direction> {
    let count: i64 = events
        .iter()
        .filter(|event| event.event_type() == EventType::RELATIVE && event.code() == axis.0)
        .map(|event| i64::from(event.value()))
        .sum();
    match count.cmp(&0) {
        std::cmp::Ordering::Greater => Some(Direction::Positive),
        std::cmp::Ordering::Less => Some(Direction::Negative),
        std::cmp::Ordering::Equal => None,
    }
}

fn is_vertical_wheel(event: InputEvent) -> bool {
    matches!(
        RelativeAxisCode(event.code()),
        RelativeAxisCode::REL_WHEEL | RelativeAxisCode::REL_WHEEL_HI_RES
    )
}

fn apply_control(filter: &mut Filter, control: Option<InputPolicy>) -> bool {
    match control {
        Some(policy) => {
            filter.set_enabled(policy.filtering);
            policy.block
        }
        None => false,
    }
}

fn filter_key(
    filter: &mut Filter,
    event: InputEvent,
    at: Duration,
    block: bool,
    observe: &mut impl FnMut(Input, Decision),
) -> Decision {
    let action = match event.value() {
        0 => Action::Release,
        1 => Action::Press,
        2 => Action::Repeat,
        _ => return Decision::Forward,
    };
    let button = if MOUSE_BUTTONS.contains(&event.code()) {
        Button::Mouse(event.code())
    } else {
        Button::Key(event.code())
    };
    let decision = filter.process_with_block(Event::Button(button, action), at, block);
    if action == Action::Press && filter.monitored(Input::Button(button)) {
        observe(Input::Button(button), decision);
    }
    decision
}

#[cfg(test)]
mod tests {
    use super::*;
    use chatter_filter::{Input, Settings};
    use evdev::KeyCode;

    fn key(value: i32) -> InputEvent {
        InputEvent::new(EventType::KEY.0, KeyCode::KEY_A.0, value)
    }

    fn rel(axis: RelativeAxisCode, value: i32) -> InputEvent {
        InputEvent::new(EventType::RELATIVE.0, axis.0, value)
    }

    fn settings() -> Settings {
        Settings {
            enabled: true,
            ..Settings::default()
        }
    }

    fn run(
        frame: &mut Frame,
        filter: &mut Filter,
        ms: u64,
        events: &[InputEvent],
    ) -> Vec<(u16, u16, i32)> {
        for &event in events {
            assert!(!frame.push(event).unwrap());
        }
        assert!(frame
            .push(InputEvent::new(0, SynchronizationCode::SYN_REPORT.0, 0))
            .unwrap());
        let mut output = Vec::new();
        frame.filter_into(
            filter,
            Duration::from_millis(ms),
            &mut output,
            |_| None,
            |_, _| {},
        );
        output
            .into_iter()
            .map(|event| (event.event_type().0, event.code(), event.value()))
            .collect()
    }

    #[test]
    fn drops_chatter_scan_code_repeat_and_release_without_empty_reports() {
        let mut frame = Frame::default();
        let mut filter = Filter::new(settings());
        let scan = InputEvent::new(EventType::MISC.0, MiscCode::MSC_SCAN.0, 30);
        assert_eq!(
            run(&mut frame, &mut filter, 0, &[scan, key(1)]),
            [(4, MiscCode::MSC_SCAN.0, 30), (1, KeyCode::KEY_A.0, 1)]
        );
        assert_eq!(run(&mut frame, &mut filter, 3, &[scan, key(0)]).len(), 2);
        for (ms, value) in [(7, 1), (12, 2), (13, 0)] {
            assert!(run(&mut frame, &mut filter, ms, &[scan, key(value)]).is_empty());
        }
    }

    #[test]
    fn wheel_reversal_drops_both_resolutions_and_preserves_motion_and_horizontal_scroll() {
        let mut frame = Frame::default();
        let mut settings = settings();
        settings
            .overrides
            .insert(Input::VerticalWheel, Duration::from_millis(40));
        let mut filter = Filter::new(settings);
        let forward = [
            rel(RelativeAxisCode::REL_WHEEL, 1),
            rel(RelativeAxisCode::REL_WHEEL_HI_RES, 120),
        ];
        let reversed = [
            rel(RelativeAxisCode::REL_WHEEL_HI_RES, -120),
            rel(RelativeAxisCode::REL_X, 3),
            rel(RelativeAxisCode::REL_WHEEL, -1),
            rel(RelativeAxisCode::REL_HWHEEL, 1),
        ];
        assert_eq!(run(&mut frame, &mut filter, 0, &forward).len(), 2);
        assert_eq!(
            run(&mut frame, &mut filter, 10, &reversed),
            [
                (2, RelativeAxisCode::REL_X.0, 3),
                (2, RelativeAxisCode::REL_HWHEEL.0, 1)
            ]
        );
        assert_eq!(run(&mut frame, &mut filter, 40, &reversed).len(), 4);
    }

    #[test]
    fn stats_skip_bypass_and_unmonitored_inputs() {
        let mut frame = Frame::default();
        let mut filter = Filter::new(settings());
        let mut observed = Vec::new();
        for enabled in [false, true] {
            for event in [key(1), key(0), rel(RelativeAxisCode::REL_WHEEL, 1)] {
                frame.push(event).unwrap();
                frame.filter_into(
                    &mut filter,
                    Duration::ZERO,
                    &mut Vec::new(),
                    |_| {
                        Some(InputPolicy {
                            filtering: enabled,
                            block: false,
                        })
                    },
                    |input, _| observed.push(input),
                );
            }
        }
        assert_eq!(observed, [Input::Button(Button::Key(KeyCode::KEY_A.0))]);
    }

    #[test]
    fn queue_overflow_is_a_forwarding_error() {
        let mut frame = Frame::default();
        assert!(frame
            .push(InputEvent::new(0, SynchronizationCode::SYN_DROPPED.0, 0))
            .is_err());
    }
}
