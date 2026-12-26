use super::*;
use crate::playback::{
    Action,
    Setting::{self, *},
    Settings,
};

fn edit(setting: Setting) -> Cmd {
    Cmd::Audio(Action::Edit(setting))
}

impl Spot {
    pub(crate) fn audio_action(&mut self, action: Action) {
        let panel = &mut self.audio;
        if panel.pending.is_some() {
            return;
        }
        match action {
            Action::Edit(setting) => {
                panel.error = None;
                panel.edit(setting)
            }
            Action::ResetEq => {
                for i in 0..6 {
                    panel.edit(Gain(i, 0.))
                }
            }
            Action::Cancel => {
                panel.draft.clone_from(&panel.saved.fields);
                panel.error = None;
            }
            Action::Reload | Action::Save => {
                let changes = if matches!(action, Action::Save) {
                    let diff = panel.changes();
                    if diff.is_empty() {
                        return;
                    }
                    diff
                } else {
                    panel.draft.clone_from(&panel.saved.fields);
                    vec![]
                };
                panel.error = None;
                let Some(live) = &self.live else {
                    if panel.saved.fields.is_empty() {
                        panel.load(Settings::demo())
                    } else {
                        panel.saved.fields.clone_from(&panel.draft)
                    }
                    return;
                };
                if !live.metadata_ready {
                    panel.error = Some(tr::connect_librespot());
                    return;
                }
                if !live.status.logged_in || live.status.name.is_empty() {
                    panel.error = Some(tr::select_soloist());
                    return;
                }
                let key = rand::random();
                panel.pending = Some(key);
                live.request(account::Request::Audio(
                    key,
                    live.status.name.clone(),
                    panel.saved.device.clone(),
                    changes,
                ));
            }
        }
    }

    pub(super) fn audio_footer(&self, inset: f32, width: f32, cx: &Cx) -> Div {
        let panel = &self.audio;
        let dirty = panel.saved.fields != panel.draft;
        let enabled = dirty && panel.pending.is_none();
        let status = panel.error.unwrap_or_else(|| {
            if panel.pending.is_some() {
                if dirty {
                    tr::saving()
                } else {
                    tr::refreshing()
                }
            } else {
                ""
            }
        });
        let narrow = width < 580.;
        let message = label(
            status,
            13.,
            if panel.error.is_some() { 0xffaf9f } else { SUB },
        )
        .when(narrow, |s| s.w_full().h(px(20.)))
        .when(!narrow, |s| s.flex_1().min_w_0());
        let buttons = row()
            .flex_none()
            .gap(px(8.))
            .child(action_button(
                "audio-cancel",
                tr::cancel(),
                Cmd::Audio(Action::Cancel),
                cx,
            ))
            .child(
                clickable("audio-save", Cmd::Audio(Action::Save), cx)
                    .debug_selector(|| "audio-save".into())
                    .h(px(36.))
                    .rounded_full()
                    .px(px(20.))
                    .bg(rgb(GREEN))
                    .hover(|s| s.bg(rgb(0x36e77c)))
                    .child(bold(tr::save(), 14., SIDE)),
            )
            .when(!enabled, |s| {
                s.opacity(0.42).relative().child(
                    div()
                        .absolute()
                        .inset_0()
                        .id("disabled-buttons")
                        .block_mouse_except_scroll(),
                )
            });
        // Keep the scroll viewport and both button hit targets fixed across
        // edits, requests, errors and confirmation.
        let footer = if narrow { col().items_end() } else { row() };
        footer
            .debug_selector(|| "audio-footer".into())
            .w_full()
            .flex_none()
            .px(px(inset))
            .h(px(if narrow { 80. } else { 60. }))
            .py(px(10.))
            .gap(px(4.))
            .border_t_1()
            .border_color(rgb(LINE))
            .child(message)
            .child(buttons)
    }

    pub(super) fn audio_settings(&self, cx: &Cx) -> Div {
        let panel = &self.audio;
        if panel.pending.is_some() && panel.draft.is_empty() {
            return card().child(note(tr::refreshing()).py(px(16.)));
        }
        let (device, quality) = self.live.as_ref().map_or((tr::demo_mode(), ""), |l| {
            (
                l.status.name.as_str(),
                if l.status.active && l.devices.remote.is_none() {
                    l.status.quality.as_str()
                } else {
                    ""
                },
            )
        });
        let mut header = row()
            .w_full()
            .h(px(32.))
            .flex_none()
            .justify_between()
            .gap(px(8.))
            .child(bold(format!("Soloist · {device}"), 18., INK));
        if panel.pending.is_none() && panel.saved.fields == panel.draft {
            header = header.child(
                button(
                    "audio-refresh",
                    "reload",
                    18.,
                    SUB,
                    Cmd::Audio(Action::Reload),
                    cx,
                )
                .tooltip(|_, cx| cx.new(|_| Tip(tr::refresh())).into()),
            );
        }
        let mut local = card();
        let mut user = card();
        let mut has_user = false;
        let preview = self.slider.as_ref().and_then(SliderDrag::audio_setting);
        for &setting in &panel.draft {
            match setting {
                Quality(q) => {
                    let mut choices = row().w_full().flex_wrap().gap(px(6.));
                    let labels = [
                        tr::quality_automatic(),
                        tr::quality_low(),
                        tr::quality_normal(),
                        tr::quality_high(),
                        tr::quality_veryhigh(),
                        "Lossless 16 bit",
                        "Lossless 24 bit",
                    ];
                    for (i, title) in labels.into_iter().enumerate() {
                        choices = choices.child(
                            pill(
                                ("quality", i),
                                title,
                                i as i32 == q,
                                edit(Quality(i as i32)),
                                cx,
                            )
                            .flex_none()
                            .debug_selector(move || format!("quality-{i}").into()),
                        );
                    }
                    local = local.child(
                        col()
                            .w_full()
                            .gap(px(10.))
                            .py(px(14.))
                            .child(setting_name(tr::audio_quality()))
                            .child(choices)
                            .child(
                                label(
                                    if quality.is_empty() {
                                        String::new()
                                    } else {
                                        format!("{} · {quality}", tr::now_playing())
                                    },
                                    13.,
                                    GREEN,
                                )
                                .h(px(18.)),
                            ),
                    );
                }
                Normalize(on) => {
                    local = local.child(divider()).child(toggle(
                        "audio-normalize",
                        tr::normalize_volume(),
                        "",
                        on,
                        edit(Normalize(!on)),
                        cx,
                    ))
                }
                Equalizer(on) => {
                    local = local.child(divider()).child(toggle(
                        "audio-eq",
                        tr::equalizer(),
                        "",
                        on,
                        edit(Equalizer(!on)),
                        cx,
                    ));
                    if let Some(gains) = panel.gains() {
                        local = local.child(self.eq_controls(gains, cx));
                    }
                    if panel.draft.iter().any(|s| matches!(s, Gain(..))) {
                        local = local.child(equalizer(&panel.draft, preview, cx).when(!on, |s| {
                            s.opacity(0.42).relative().child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .id("disabled-bands")
                                    .block_mouse_except_scroll(),
                            )
                        }));
                    }
                }
                Gain(..) => (),
                _ => {
                    if has_user && !matches!(setting, DurationMs(_)) {
                        user = user.child(divider());
                    }
                    has_user = true;
                    user = match setting {
                        Gapless(on) => user.child(toggle(
                            "audio-gapless",
                            tr::gapless(),
                            "",
                            on,
                            edit(Gapless(!on)),
                            cx,
                        )),
                        SmartShuffle(on) => user.child(toggle(
                            "audio-smart",
                            "Smart Shuffle",
                            "",
                            on,
                            edit(SmartShuffle(!on)),
                            cx,
                        )),
                        Crossfade(on) => user.child(toggle(
                            "audio-crossfade",
                            tr::crossfade(),
                            "",
                            on,
                            edit(Crossfade(!on)),
                            cx,
                        )),
                        DurationMs(ms) => user.child(duration(ms, preview, cx).when(
                            !panel.draft.contains(&Crossfade(true)),
                            |s| {
                                s.opacity(0.42).relative().child(
                                    div()
                                        .absolute()
                                        .inset_0()
                                        .id("disabled-transition")
                                        .block_mouse_except_scroll(),
                                )
                            },
                        )),
                        _ => user,
                    };
                }
            }
        }
        col()
            .flex_none()
            .w_full()
            .gap(px(12.))
            .child(header)
            .when(!panel.draft.is_empty(), |s| s.child(local))
            .when(has_user, |s| {
                s.child(section(tr::account(), user).mt(px(10.)))
            })
            .when(panel.pending.is_some(), |s| s.opacity(0.55))
    }
}

fn duration(ms: i32, preview: Option<Setting>, cx: &Cx) -> Div {
    let drag = if let Some(DurationMs(value)) = preview {
        Some(value)
    } else {
        None
    };
    let value = drag.unwrap_or(ms);
    row()
        .w_full()
        .gap(px(14.))
        .pb(px(14.))
        .child(note("0 s"))
        .child(slider(
            Slider::Crossfade,
            value as f32 / 12000.,
            drag.is_some(),
            cx,
        ))
        .child(note("12 s"))
        .child(
            bold(format!("{:.1} s", value as f32 / 1000.), 14., INK)
                .w(px(54.))
                .text_right(),
        )
}

fn equalizer(settings: &[Setting], preview: Option<Setting>, cx: &Cx) -> Div {
    let mut bands = row().w_full().flex_wrap().gap(px(6.));
    for &setting in settings {
        let Gain(i, gain) = setting else { continue };
        let freq = ["60 Hz", "150 Hz", "400 Hz", "1 kHz", "2.4 kHz", "15 kHz"][i];
        let step = |plus: bool| {
            let value = (gain + if plus { 1. } else { -1. }).clamp(-12., 12.);
            action(
                ("gain", 2 * i + usize::from(plus)),
                edit(Gain(i, value)),
                cx,
            )
            .size(px(30.))
            .justify_center()
            .rounded_full()
            .child(bold(
                if plus { "+" } else { "−" },
                18.,
                if value == gain { SUB } else { INK },
            ))
        };
        let drag = if let Some(Gain(j, v)) = preview
            && i == j
        {
            Some(v)
        } else {
            None
        };
        let gain = drag.unwrap_or(gain);
        bands = bands.child(
            col()
                .flex_1()
                .min_w(px(54.))
                .items_center()
                .gap(px(5.))
                .child(label(format!("{gain:+.0} dB"), 12., INK))
                .child(step(true))
                .child(slider(
                    Slider::Gain(i),
                    (gain + 12.) / 24.,
                    drag.is_some(),
                    cx,
                ))
                .child(step(false))
                .child(label(freq, 12., SUB)),
        );
    }
    col()
        .w_full()
        .gap(px(12.))
        .pb(px(12.))
        .child(bands)
        .child(row().justify_end().child(action_button(
            "audio-flat",
            "0 dB",
            Cmd::Audio(Action::ResetEq),
            cx,
        )))
}
