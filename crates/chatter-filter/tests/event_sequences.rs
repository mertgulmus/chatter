use chatter_filter::{
    Action, Button, Decision, Direction, Event, Filter, Input, MeasureFrom, Settings,
};
use std::time::Duration;

use Action::{Press, Release, Repeat};
use Decision::{Forward, Suppress};

const L: Button = Button::Key(38);
const LEFT_SHIFT: Button = Button::Key(42);
const LEFT_CLICK: Button = Button::Mouse(272);

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

fn chatter(elapsed_ms: u64) -> Decision {
    Decision::Chatter {
        elapsed: ms(elapsed_ms),
    }
}

fn enabled() -> Settings {
    Settings {
        enabled: true,
        ..Settings::default()
    }
}

fn check(filter: &mut Filter, events: impl IntoIterator<Item = (u64, Event, Decision)>) {
    for (time, event, expected) in events {
        assert_eq!(
            filter.process(event, ms(time)),
            expected,
            "{event:?} at {time} ms"
        );
    }
}

fn key(button: Button, action: Action) -> Event {
    Event::Button(button, action)
}

#[test]
fn defaults_are_inactive_until_enabled() {
    check(
        &mut Filter::default(),
        [
            (0, key(L, Press), Forward),
            (5, key(L, Release), Forward),
            (10, key(L, Press), Forward),
        ],
    );
}

#[test]
fn rejects_bounces_without_extending_the_threshold() {
    check(
        &mut Filter::new(enabled()),
        [
            (0, key(L, Press), Forward),
            (10, key(L, Release), Forward),
            (16, key(L, Press), chatter(16)),
            (17, key(L, Repeat), Suppress),
            (18, key(L, Release), Suppress),
            (32, key(L, Press), chatter(32)),
            (34, key(L, Release), Suppress),
            (100, key(L, Press), Forward),
            (113, key(L, Release), Forward),
        ],
    );
}

#[test]
fn tuned_threshold_preserves_fast_double_l() {
    let mut settings = enabled();
    settings.overrides.insert(Input::Button(L), ms(50));
    check(
        &mut Filter::new(settings),
        [
            (0, key(L, Press), Forward),
            (12, key(L, Release), Forward),
            (18, key(L, Press), chatter(18)),
            (20, key(L, Release), Suppress),
            (65, key(L, Press), Forward),
            (79, key(L, Release), Forward),
        ],
    );
}

#[test]
fn held_modifier_and_auto_repeat_leave_press_timing_unchanged() {
    check(
        &mut Filter::new(enabled()),
        [
            (0, key(LEFT_SHIFT, Press), Forward),
            (5, key(L, Press), Forward),
            (50, key(L, Repeat), Forward),
            (100, key(L, Repeat), Forward),
            (102, key(L, Release), Forward),
            (105, key(L, Press), Forward),
            (120, key(L, Release), Forward),
            (121, key(LEFT_SHIFT, Release), Forward),
        ],
    );
}

#[test]
fn release_mode_uses_the_last_forwarded_release_after_a_long_hold() {
    let mut settings = enabled();
    settings.measure_from = MeasureFrom::Release;
    check(
        &mut Filter::new(settings),
        [
            (0, key(L, Press), Forward),
            (300, key(L, Release), Forward),
            (310, key(L, Press), chatter(10)),
            (320, key(L, Release), Suppress),
            (400, key(L, Press), Forward),
        ],
    );
}

#[test]
fn minimum_exempts_events_strictly_below_it() {
    let mut settings = enabled();
    settings.minimum_chatter_time = ms(5);
    check(
        &mut Filter::new(settings),
        [
            (0, key(L, Press), Forward),
            (1, key(L, Release), Forward),
            (4, key(L, Press), Forward),
            (6, key(L, Release), Forward),
            (9, key(L, Press), chatter(5)),
        ],
    );
}

#[test]
fn another_press_resets_the_timeout_but_a_held_key_repeat_does_not() {
    for measure_from in [MeasureFrom::Press, MeasureFrom::Release] {
        let mut settings = enabled();
        settings.other_key_resets_timeout = true;
        settings.measure_from = measure_from;
        let elapsed = match measure_from {
            MeasureFrom::Press => 2,
            MeasureFrom::Release => 1,
        };
        check(
            &mut Filter::new(settings),
            [
                (0, key(LEFT_SHIFT, Press), Forward),
                (5, key(L, Press), Forward),
                (6, key(L, Release), Forward),
                (7, key(LEFT_SHIFT, Repeat), Forward),
                (7, key(L, Press), chatter(elapsed)),
                (8, key(L, Release), Suppress),
                (9, key(LEFT_SHIFT, Release), Forward),
                (10, key(LEFT_SHIFT, Press), Forward),
                (11, key(L, Press), Forward),
            ],
        );
    }
}

#[test]
fn per_input_thresholds_override_keyboard_and_mouse_defaults() {
    let mut settings = enabled();
    settings.overrides.insert(Input::Button(L), Duration::ZERO);
    let mut filter = Filter::new(settings.clone());
    check(
        &mut filter,
        [
            (0, key(L, Press), Forward),
            (1, key(L, Release), Forward),
            (2, key(L, Press), Forward),
            (3, key(LEFT_CLICK, Press), Forward),
            (4, key(LEFT_CLICK, Release), Forward),
            (5, key(LEFT_CLICK, Press), Forward),
            (6, key(LEFT_CLICK, Release), Forward),
        ],
    );

    settings.overrides.insert(Input::Button(LEFT_CLICK), ms(8));
    filter.set_settings(settings);
    check(
        &mut filter,
        [
            (7, key(LEFT_CLICK, Press), chatter(2)),
            (8, key(LEFT_CLICK, Release), Suppress),
            (13, key(LEFT_CLICK, Press), Forward),
        ],
    );
}

#[test]
fn wheel_filters_only_reversals_and_keeps_the_last_forwarded_direction() {
    let mut settings = enabled();
    settings.overrides.insert(Input::VerticalWheel, ms(30));
    check(
        &mut Filter::new(settings),
        [
            (0, Event::VerticalScroll(Direction::Positive), Forward),
            (5, Event::VerticalScroll(Direction::Positive), Forward),
            (10, Event::VerticalScroll(Direction::Negative), chatter(10)),
            (15, Event::VerticalScroll(Direction::Positive), Forward),
            (29, Event::VerticalScroll(Direction::Negative), chatter(29)),
            (30, Event::VerticalScroll(Direction::Negative), Forward),
            (40, Event::VerticalScroll(Direction::Positive), chatter(10)),
        ],
    );
}

#[test]
fn disabling_filtering_mid_press_keeps_the_blocked_sequence_paired() {
    let mut filter = Filter::new(enabled());
    check(
        &mut filter,
        [
            (0, key(L, Press), Forward),
            (1, key(L, Release), Forward),
            (2, key(L, Press), chatter(2)),
        ],
    );
    filter.set_settings(Settings::default());
    check(
        &mut filter,
        [
            (3, key(L, Repeat), Suppress),
            (4, key(L, Release), Suppress),
            (5, key(L, Press), Forward),
            (6, key(L, Release), Forward),
        ],
    );
}

#[test]
fn hold_block_preserves_releases_and_discards_the_rest_of_a_blocked_press() {
    let mut filter = Filter::new(enabled());
    for (time, button, action, block, expected) in [
        (0, LEFT_SHIFT, Press, false, Forward),
        (10, L, Press, true, Suppress),
        (15, LEFT_SHIFT, Repeat, true, Suppress),
        (16, LEFT_SHIFT, Release, true, Forward),
        (18, L, Repeat, false, Suppress),
        (20, L, Release, false, Suppress),
        (25, L, Press, false, Forward),
    ] {
        assert_eq!(
            filter.process_with_block(key(button, action), ms(time), block),
            expected,
        );
    }
}

#[test]
fn bypass_does_not_seed_keyboard_or_wheel_timing() {
    for mode in [MeasureFrom::Press, MeasureFrom::Release] {
        let mut settings = enabled();
        settings.measure_from = mode;
        settings.overrides.insert(Input::VerticalWheel, ms(100));
        let mut filter = Filter::new(settings.clone());
        filter.set_enabled(false);
        check(
            &mut filter,
            [
                (0, key(L, Press), Forward),
                (10, key(L, Release), Forward),
                (20, key(LEFT_SHIFT, Press), Forward),
                (30, Event::VerticalScroll(Direction::Positive), Forward),
            ],
        );
        filter.set_settings(settings);
        check(
            &mut filter,
            [
                (40, key(LEFT_SHIFT, Release), Forward),
                (50, key(LEFT_SHIFT, Press), Forward),
                (60, Event::VerticalScroll(Direction::Negative), Forward),
                (80, key(L, Press), Forward),
                (81, key(L, Release), Forward),
                (
                    90,
                    key(L, Press),
                    chatter(if mode == MeasureFrom::Press { 10 } else { 9 }),
                ),
            ],
        );
    }
}
