use chatter_client::settings::SettingsFile;
use chatter_client::{
    protocol::{BypassReason, Request},
    settings::Timing,
};
use chrono::{DateTime, Local};
use gpui::{
    div, prelude::*, px, rgb, Context, Div, ElementId, Entity, FontWeight, IntoElement, Window,
};
use gpui_component::{
    button::{Button, ButtonCustomVariant, ButtonVariants},
    checkbox::Checkbox,
    input::{Input, InputState},
    menu::{DropdownMenu, PopupMenuItem},
    Disableable, Sizable,
};

use crate::{Desktop, Operation, Tab};

const BACKGROUND: u32 = 0xf2f3f5;
const SURFACE: u32 = 0xffffff;
const BORDER: u32 = 0xcfd4dc;
const TABLE_HEADER: u32 = 0xeff1f5;
const INK: u32 = 0x202631;
const MUTED: u32 = 0x536071;
const BLUE: u32 = 0x245d9c;

impl Render for Desktop {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_3()
            .bg(rgb(BACKGROUND))
            .text_color(rgb(INK))
            .font_family("Liberation Sans")
            .text_size(px(14.))
            .child(self.controls(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(self.tabs(cx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .gap_2()
                            .p_2()
                            .border_1()
                            .border_color(rgb(BORDER))
                            .bg(rgb(SURFACE))
                            .child(match self.tab {
                                Tab::Log => self.log(cx).into_any_element(),
                                Tab::Stats => self.stats().into_any_element(),
                                Tab::Keys => self.keys(cx).into_any_element(),
                                Tab::Other => self.other(cx).into_any_element(),
                                Tab::About => self.about(cx).into_any_element(),
                            }),
                    ),
            )
            .child(self.footer(cx))
    }
}

impl Desktop {
    fn controls(&self, cx: &Context<Self>) -> impl IntoElement {
        let status = self.snapshot.as_ref().map(|snapshot| &snapshot.status);
        let armed = status.is_some_and(|status| status.armed);
        let can_resume = status
            .is_some_and(|status| (status.automatic || status.enrolled > 0) && status.watchdog);
        let enabled = self.draft.as_ref().is_some_and(|draft| draft.enabled);
        let disabled = self.snapshot.is_none() || self.busy;
        let message = match status {
            None if self.connection_error.is_none() => "Connecting…",
            None => "Daemon offline",
            Some(status) if status.awaiting_permissions => "Waiting for permissions",
            Some(status)
                if status.forwarding > 0
                    && status.bypass_reason.is_some()
                    && self
                        .snapshot
                        .as_ref()
                        .is_some_and(|snapshot| snapshot.settings.enabled) =>
            {
                "Bypassing"
            }
            Some(status) if status.forwarding > 0 && status.holding_block => "Hold to block active",
            Some(status) if status.forwarding > 0 && status.temporary_bypass => "Temporary bypass",
            Some(status) if status.forwarding > 0 && status.filter_enabled => "Filtering",
            Some(status) if status.forwarding > 0 => "Forwarding",
            Some(status) if status.armed => "Waiting for device",
            Some(status) if status.release_reason.as_deref() == Some("emergency_chord") => {
                "Emergency release"
            }
            Some(_) => "Devices released",
        };
        let bypass = status
            .and_then(|status| status.bypass_reason.as_ref())
            .map(|reason| match reason {
                BypassReason::Fullscreen => "Bypass rule matched · Fullscreen window".to_owned(),
                BypassReason::Focused { executable } => {
                    format!("Bypass rule matched · Focused: {executable}")
                }
                BypassReason::Running { executable } => {
                    format!("Bypass rule matched · Running: {executable}")
                }
            });

        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .justify_center()
                    .text_size(px(23.))
                    .font_weight(FontWeight::BOLD)
                    .child(
                        Checkbox::new("enabled")
                            .label("Enable")
                            .large()
                            .text_size(px(24.))
                            .font_weight(FontWeight::BOLD)
                            .checked(enabled)
                            .disabled(disabled)
                            .on_click(cx.listener(|view, checked: &bool, _, cx| {
                                if let Some(draft) = &mut view.draft {
                                    draft.enabled = *checked;
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                neutral("forwarding", if armed { "Release" } else { "Resume" })
                                    .debug_selector(|| "forwarding".into())
                                    .small()
                                    .disabled(self.busy || (!armed && !can_resume))
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        let action = if armed {
                                            Request::Release
                                        } else {
                                            Request::Resume
                                        };
                                        view.run(Operation::Request(action), window, cx);
                                    })),
                            )
                            .child(div().text_sm().text_color(rgb(MUTED)).child(message)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().text_sm().child("Global Chatter Threshold"))
                            .child(div().w(px(100.)).child(ms_input(&self.global, disabled))),
                    ),
            )
            .when_some(bypass, |controls, reason| {
                controls.child(div().text_sm().text_color(rgb(MUTED)).child(reason))
            })
    }

    fn tabs(&self, cx: &Context<Self>) -> impl IntoElement {
        div().flex().items_end().gap_1().px_1().children(
            [Tab::Log, Tab::Stats, Tab::Keys, Tab::Other, Tab::About]
                .into_iter()
                .map(|tab| {
                    let active = self.tab == tab;
                    Button::new(tab.label())
                        .label(tab.label())
                        .small()
                        .custom(
                            ButtonCustomVariant::new(cx)
                                .color(rgb(if active { SURFACE } else { 0xe7eaf0 }).into())
                                .border(rgb(BORDER).into())
                                .foreground(rgb(if active { BLUE } else { INK }).into())
                                .hover(rgb(0xf8faff).into())
                                .active(rgb(0xdce9f7).into()),
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if tab == Tab::Log && view.tab != Tab::Log {
                                view.log_scroll.scroll_to_bottom();
                            }
                            if view.tab != tab {
                                view.capturing = false;
                            }
                            view.tab = tab;
                            cx.notify();
                        }))
                }),
        )
    }

    fn log(&self, cx: &Context<Self>) -> impl IntoElement {
        let recent = self
            .snapshot
            .as_ref()
            .map(|snapshot| &snapshot.diagnostics.recent);
        let columns = [
            ("Time", 1.0),
            ("Key", 1.0),
            ("Chatter Delay (ms)", 1.35),
            ("Configure", 0.9),
        ];
        table().child(head(&columns)).child(
            div()
                .id("log-scroll")
                .track_scroll(&self.log_scroll)
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(
                    div()
                        .children(
                            recent
                                .into_iter()
                                .flatten()
                                .enumerate()
                                .map(|(index, event)| {
                                    let key = event.input.clone();
                                    let time = DateTime::from_timestamp_millis(
                                        event.unix_ms.try_into().unwrap_or(i64::MAX),
                                    )
                                    .map(|time| {
                                        time.with_timezone(&Local).format("%H:%M:%S").to_string()
                                    })
                                    .unwrap_or_default();
                                    row(index)
                                        .child(cell(time, 1.0))
                                        .child(cell(display_key(&event.input), 1.0))
                                        .child(cell(
                                            format!("{:.2}", event.elapsed_us as f64 / 1000.),
                                            1.35,
                                        ))
                                        .child(cell(
                                            Button::new(("configure", index))
                                                .label("Edit")
                                                .link()
                                                .small()
                                                .disabled(self.busy)
                                                .on_click(cx.listener(
                                                    move |view, _, window, cx| {
                                                        view.tab = Tab::Keys;
                                                        view.add_override(key.clone(), window, cx);
                                                    },
                                                )),
                                            0.9,
                                        ))
                                }),
                        )
                        .when(recent.is_some_and(|events| events.is_empty()), |body| {
                            body.child(empty("No chatter to display."))
                        }),
                ),
        )
    }

    fn stats(&self) -> impl IntoElement {
        let mut counts: Vec<_> = self
            .snapshot
            .as_ref()
            .into_iter()
            .flat_map(|snapshot| &snapshot.diagnostics.counts)
            .collect();
        counts.sort_by(|(a, x), (b, y)| y.blocked.cmp(&x.blocked).then_with(|| a.cmp(b)));
        let columns = [
            ("Key", 1.3),
            ("Count", 1.0),
            ("Chatter", 1.0),
            ("Rate", 1.0),
        ];
        table().child(head(&columns)).child(
            div()
                .id("stats-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(
                    div()
                        .when(counts.is_empty() && self.snapshot.is_some(), |body| {
                            body.child(empty("No input counted yet."))
                        })
                        .children(counts.into_iter().enumerate().map(|(index, (key, count))| {
                            let total = count.forwarded.saturating_add(count.blocked);
                            let rate = if total > 0 {
                                count.blocked as f64 / total as f64 * 100.
                            } else {
                                0.
                            };
                            row(index)
                                .child(cell(display_key(key), 1.3))
                                .child(cell(total.to_string(), 1.0))
                                .child(cell(count.blocked.to_string(), 1.0))
                                .child(cell(format!("{rate:.1}%"), 1.0))
                        })),
                ),
        )
    }

    fn keys(&self, cx: &Context<Self>) -> impl IntoElement {
        let disabled = self.snapshot.is_none() || self.busy;
        let columns = [("Key", 1.4), ("Chatter Threshold", 1.4), ("Remove", 1.0)];
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_2()
            .child(
                neutral(
                    "capture",
                    if self.capturing {
                        "Cancel Add Key"
                    } else {
                        "Add Key"
                    },
                )
                .debug_selector(|| "add-key".into())
                .small()
                .w_full()
                .disabled(disabled)
                .on_click(cx.listener(|view, _, window, cx| {
                    view.capturing = !view.capturing;
                    if view.capturing {
                        view.focus.focus(window);
                    }
                    cx.notify();
                })),
            )
            .child(
                div()
                    .track_focus(&self.focus)
                    .on_key_down(cx.listener(Desktop::capture))
                    .when(self.capturing, |capture| {
                        capture
                            .border_1()
                            .border_color(rgb(0xc8d7e9))
                            .bg(rgb(0xf3f8ff))
                            .px_2()
                            .py_1()
                            .text_sm()
                            .child("Press a key to add it, or press Esc to cancel.")
                    }),
            )
            .when(self.snapshot.as_ref().is_some_and(|s| !s.status.mouse_selected)
                && self.overrides.iter().any(|(key,_)| key.starts_with("BTN_") || key == "wheel_change"), |body| {
                    body.child(div().text_sm().text_color(rgb(MUTED))
                        .child("Mouse access is off. To opt in, set automatic_mice = true in /etc/chatter/devices.toml and reapply device rules."))
                })
            .child(
                table().child(head(&columns)).child(
                    div()
                        .id("keys-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(
                            div()
                                .when(self.overrides.is_empty(), |body| {
                                    body.child(empty("No custom thresholds. Set a threshold to 0 ms to exclude a key."))
                                })
                                .children(self.overrides.iter().enumerate().map(
                                    |(index, (key, state))| {
                                        let name = key.clone();
                                        row(index)
                                            .child(cell(display_key(key), 1.4))
                                            .child(cell(ms_input(state, disabled), 1.4))
                                            .child(cell(
                                                neutral(("remove", state.entity_id()), "Remove")
                                                    .small()
                                                    .disabled(disabled)
                                                    .on_click(cx.listener(
                                                        move |view, _, _, cx| {
                                                            view.overrides
                                                                .retain(|(key, _)| *key != name);
                                                            cx.notify();
                                                        },
                                                    )),
                                                1.0,
                                            ))
                                    },
                                )),
                        ),
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child({
                        let view = cx.weak_entity();
                        neutral("special", "Special keys").small().disabled(disabled)
                            .dropdown_menu(move |menu, _, _| {
                                let mut menu = menu.scrollable(true).max_h(px(240.));
                                for (label, key) in [
                                    ("Mouse left", "BTN_LEFT"), ("Mouse right", "BTN_RIGHT"),
                                    ("Mouse middle", "BTN_MIDDLE"), ("Mouse back", "BTN_SIDE"),
                                    ("Mouse forward", "BTN_EXTRA"), ("Wheel reversal", "wheel_change"),
                                    ("Escape", "KEY_ESC"), ("Pause", "KEY_PAUSE"),
                                    ("Left Ctrl", "KEY_LEFTCTRL"), ("Right Ctrl", "KEY_RIGHTCTRL"),
                                    ("Left Shift", "KEY_LEFTSHIFT"), ("Right Shift", "KEY_RIGHTSHIFT"),
                                    ("Left Alt", "KEY_LEFTALT"), ("Right Alt", "KEY_RIGHTALT"),
                                    ("Left Meta", "KEY_LEFTMETA"), ("Right Meta", "KEY_RIGHTMETA"),
                                    ("Volume up", "KEY_VOLUMEUP"), ("Volume down", "KEY_VOLUMEDOWN"),
                                    ("Mute", "KEY_MUTE"), ("Print Screen", "KEY_SYSRQ"),
                                ] {
                                    let view = view.clone();
                                    menu = menu.item(PopupMenuItem::new(label).on_click(move |_,window,cx| {
                                        let _ = view.update(cx, |view,cx| view.add_override(key.into(),window,cx));
                                    }));
                                }
                                menu
                            })
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(148.))
                                    .child(Input::new(&self.input_name).small().disabled(disabled)),
                            )
                            .child(
                                neutral("add-name", "Add by name")
                                    .small()
                                    .disabled(disabled)
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        let value = view.input_name.read(cx).value();
                                        let name = value.trim();
                                        let name = if name.eq_ignore_ascii_case("wheel_change") {
                                            "wheel_change".into()
                                        } else {
                                            name.to_ascii_uppercase()
                                        };
                                        view.add_override(name, window, cx);
                                    })),
                            ),
                    ),
            )
    }

    fn other(&self, cx: &Context<Self>) -> impl IntoElement {
        let disabled = self.snapshot.is_none() || self.busy;
        let draft = self.draft.as_ref();
        let pressed = draft.is_none_or(|draft| draft.measure_from == Timing::Press);
        div()
            .id("other-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().w(px(144.)).child("Measure From"))
                            .children(
                                [
                                    (Timing::Press, "Press", pressed),
                                    (Timing::Release, "Release", !pressed),
                                ]
                                .into_iter()
                                .map(|(timing, label, active)| {
                                    let button = neutral(label, label).small().disabled(disabled);
                                    let button = if active { button.primary() } else { button };
                                    button.on_click(cx.listener(move |view, _, _, cx| {
                                        if let Some(draft) = &mut view.draft {
                                            draft.measure_from = timing;
                                        }
                                        cx.notify();
                                    }))
                                }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().w(px(144.)).child("Minimum Chatter Time"))
                            .child(div().w(px(100.)).child(ms_input(&self.minimum, disabled))),
                    )
                    .child(
                        Checkbox::new("reset")
                            .label("Other Keys Reset Timeout")
                            .checked(draft.is_some_and(|draft| draft.other_key_resets_timeout))
                            .disabled(disabled)
                            .on_click(cx.listener(|view, checked: &bool, _, cx| {
                                if let Some(draft) = &mut view.draft {
                                    draft.other_key_resets_timeout = *checked;
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        Checkbox::new("play-chatter-sound")
                            .debug_selector(|| "play-chatter-sound".into())
                            .label("Play Sound When Chatter Is Blocked")
                            .checked(draft.is_some_and(|draft| draft.play_chatter_sound))
                            .disabled(disabled)
                            .on_click(cx.listener(|view, checked: &bool, _, cx| {
                                if let Some(draft) = &mut view.draft {
                                    draft.play_chatter_sound = *checked;
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        Checkbox::new("save-stats")
                            .debug_selector(|| "save-stats".into())
                            .label("Save Stats Across Restarts")
                            .checked(draft.is_some_and(|draft| draft.save_stats))
                            .disabled(disabled)
                            .on_click(cx.listener(|view, checked: &bool, _, cx| {
                                if let Some(draft) = &mut view.draft {
                                    draft.save_stats = *checked;
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        Checkbox::new("save-chatter-log")
                            .debug_selector(|| "save-chatter-log".into())
                            .label("Save Chatter Log as CSV")
                            .checked(draft.is_some_and(|draft| draft.save_chatter_log))
                            .disabled(disabled)
                            .on_click(cx.listener(|view, checked: &bool, _, cx| {
                                if let Some(draft) = &mut view.draft {
                                    draft.save_chatter_log = *checked;
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                Checkbox::new("bypass-fullscreen")
                                    .label("Bypass While the Focused Window Is Fullscreen")
                                    .checked(draft.is_some_and(|draft| draft.bypass_fullscreen))
                                    .disabled(disabled)
                                    .on_click(cx.listener(|view, checked: &bool, _, cx| {
                                        if let Some(draft) = &mut view.draft {
                                            draft.bypass_fullscreen = *checked;
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child({
                                let view = cx.weak_entity();
                                div().flex().items_center().justify_between().child("Bypass Executables")
                                    .child(neutral("pick-program", "Add running program").small().disabled(disabled)
                                    .dropdown_menu(move |menu, _, _| {
                                        let mut menu = menu.scrollable(true).max_h(px(260.));
                                        for name in crate::bypass::running_programs() {
                                            let view = view.clone();
                                            menu = menu.item(PopupMenuItem::new(name.clone()).on_click(move |_,window,cx| {
                                                let _ = view.update(cx, |view,cx| {
                                                    let programs = view.bypass_programs.read(cx).value();
                                                    if !programs.lines().any(|line| line.trim() == name) {
                                                        let updated = format!("{}\n{}", programs.trim_end(), name);
                                                        crate::set_value(&view.bypass_programs, updated.trim_start().to_owned(), window,cx);
                                                    }
                                                });
                                            }));
                                        }
                                        menu
                                    }))
                            })
                            .child(Input::new(&self.bypass_programs).disabled(disabled))
                            .child(
                                Checkbox::new("bypass-focus")
                                    .label("Match Executables Only When Focused")
                                    .checked(draft.is_some_and(|draft| draft.bypass_only_on_focus))
                                    .disabled(disabled)
                                    .on_click(cx.listener(|view, checked: &bool, _, cx| {
                                        if let Some(draft) = &mut view.draft {
                                            draft.bypass_only_on_focus = *checked;
                                        }
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div().flex().flex_col().gap_1()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child("Desktop"))
                            .child(Checkbox::new("launch-login").label("Launch at Login (applies immediately)")
                                .checked(self.login == Some(true)).disabled(self.login.is_none())
                                .on_click(cx.listener(|view, checked: &bool, _, cx| {
                                    if let Some(path) = crate::autostart::path() {
                                        view.feedback = Some(match crate::autostart::set(&path, *checked) {
                                            Ok(()) => {view.login = Some(*checked); Ok("Login preference updated.")},
                                            Err(err) => Err(err.to_string()),
                                        });
                                        cx.notify();
                                    }
                                })))
                            .children([
                                ("resume-at-login", "Start Forwarding When the App Starts",
                                    draft.is_some_and(|draft| draft.resume_at_login),
                                    (|settings: &mut SettingsFile, value| settings.resume_at_login = value) as fn(&mut SettingsFile, bool)),
                                ("start-hidden", "Start Hidden at Login",
                                    draft.is_some_and(|draft| draft.start_hidden),
                                    |settings: &mut SettingsFile, value| settings.start_hidden = value),
                                ("close-to-tray", "Keep Running When Window Closes",
                                    draft.is_some_and(|draft| draft.close_to_tray),
                                    |settings: &mut SettingsFile, value| settings.close_to_tray = value),
                                ("hide-tray-icon", "Hide Tray Icon",
                                    draft.is_some_and(|draft| draft.hide_tray_icon),
                                    |settings: &mut SettingsFile, value| settings.hide_tray_icon = value),
                            ].into_iter().map(|(id, label, checked, set): (_, _, _, fn(&mut SettingsFile, bool))| {
                                Checkbox::new(id).label(label).checked(checked).disabled(disabled)
                                    .on_click(cx.listener(move |view, checked: &bool, _, cx| {
                                        if let Some(draft) = &mut view.draft {
                                            set(draft, *checked);
                                        }
                                        cx.notify();
                                    }))
                            })),
                    )
                    .child(
                        div().flex().flex_col().gap_1()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child("Shortcuts"))
                            .child(div().text_sm().text_color(rgb(MUTED))
                                .child("Use evdev key names, with optional Ctrl, Alt, Shift, or Meta. Shortcuts work on enrolled keyboards while forwarding."))
                            .children(self.shortcut_fields.iter().map(|(action, field)| {
                                div().flex().items_center().gap_2()
                                    .child(div().w(px(208.)).child(action.label()))
                                    .child(div().flex_1().child(Input::new(field).disabled(disabled)))
                            })),
                    )
                    .child(
                        div()
                            .border_t_1()
                            .border_color(rgb(BORDER))
                            .pt_3()
                            .flex()
                            .gap_2()
                            .child(
                                neutral("import", "Import Windows Config…")
                                    .small()
                                    .disabled(disabled)
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.import(window, cx);
                                    })),
                            )
                            .child(
                                neutral("reload", "Reload Settings")
                                    .small()
                                    .disabled(disabled)
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.run(Operation::Request(Request::Settings), window, cx);
                                    })),
                            ),
                    )
                    .when(!self.warnings.is_empty(), |body| {
                        body.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .text_sm()
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child("Import warnings"),
                                )
                                .children(
                                    self.warnings
                                        .iter()
                                        .map(|warning| div().child(warning.clone())),
                                ),
                        )
                    }),
            )
    }

    fn about(&self, _: &Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .p_3()
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Keyboard Chatter Blocker"),
            )
            .child(div().child(
                "Linux port of the MIT-licensed app by Alex “mcmonkey” Goodwin and Frenetic LLC.",
            ))
            .child(
                Button::new("upstream")
                    .label("View original project")
                    .link()
                    .on_click(|_, _, cx| {
                        cx.open_url("https://github.com/FreneticLLC/KeyboardChatterBlocker")
                    }),
            )
    }

    fn footer(&self, cx: &Context<Self>) -> impl IntoElement {
        let message = self
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.diagnostics.persistence_error.as_ref())
            .map(|error| (error.clone(), 0x9b2e2e))
            .or_else(|| {
                self.feedback.as_ref().map(|message| match message {
                    Ok(text) => (text.to_string(), MUTED),
                    Err(text) => (text.clone(), 0x9b2e2e),
                })
            })
            .or_else(|| {
                self.connection_error
                    .as_ref()
                    .map(|error| (format!("Daemon offline: {error}"), 0x9b2e2e))
            })
            .unwrap_or_else(|| {
                (
                    "Emergency release: Left Ctrl + Left Alt + Esc".to_owned(),
                    MUTED,
                )
            });
        div()
            .flex()
            .items_center()
            .gap_2()
            .justify_between()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .text_xs()
                    .text_color(rgb(message.1))
                    .child(message.0),
            )
            .child(
                Button::new("save")
                    .debug_selector(|| "save-settings".into())
                    .label("Save Settings")
                    .small()
                    .primary()
                    .disabled(self.snapshot.is_none() || self.busy)
                    .on_click(cx.listener(|view, _, window, cx| view.save(window, cx))),
            )
    }
}

fn table() -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .border_1()
        .border_color(rgb(BORDER))
        .rounded(px(3.))
        .overflow_hidden()
}

fn head(columns: &[(&str, f32)]) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .bg(rgb(TABLE_HEADER))
        .border_b_1()
        .border_color(rgb(BORDER))
        .font_weight(FontWeight::MEDIUM)
        .children(
            columns
                .iter()
                .map(|(label, width)| cell((*label).to_owned(), *width)),
        )
}

fn row(index: usize) -> Div {
    div()
        .flex()
        .bg(rgb(if index.is_multiple_of(2) {
            SURFACE
        } else {
            0xf8f9fb
        }))
        .border_b_1()
        .border_color(rgb(0xe4e7ed))
}

fn cell(value: impl IntoElement, fraction: f32) -> Div {
    let mut column = div()
        .flex()
        .items_center()
        .min_w_0()
        .flex_basis(px(0.))
        .min_h(px(29.))
        .px_2()
        .py_1()
        .child(value);
    column.style().flex_grow = Some(fraction);
    column
}

fn empty(text: &'static str) -> Div {
    div().p_2().text_sm().text_color(rgb(MUTED)).child(text)
}

fn neutral(id: impl Into<ElementId>, label: &'static str) -> Button {
    Button::new(id).label(label).outline()
}

fn ms_input(input: &Entity<InputState>, disabled: bool) -> Input {
    Input::new(input)
        .small()
        .disabled(disabled)
        .suffix(div().text_xs().text_color(rgb(MUTED)).child("ms"))
}

fn display_key(name: &str) -> String {
    if name == "wheel_change" {
        return "Wheel reversal".into();
    }
    name.strip_prefix("KEY_").unwrap_or(name).replace('_', " ")
}
