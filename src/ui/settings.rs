use super::*;
mod audio;
mod presets;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SettingsTab {
    #[default]
    General,
    Playback,
    Visualizer,
    Connections,
    Keyboard,
}

pub(super) fn card() -> Div {
    col().flex_none().w_full()
}

fn section(title: &'static str, content: Div) -> Div {
    col()
        .w_full()
        .flex_none()
        .gap(px(6.))
        .child(bold(title, 16., INK))
        .child(content)
}

fn setting_name(text: &'static str) -> Div {
    div()
        .text_size(px(14.))
        .line_height(px(20.))
        .text_color(rgb(SUB))
        .child(text)
}

pub(super) fn note(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .line_height(px(18.))
        .text_color(rgb(SUB))
        .child(text.into())
}

pub(super) fn divider() -> Div {
    div().w_full().flex_none().h(px(1.)).bg(rgba(0xffffff12))
}

pub(super) fn action_button(
    id: &'static str,
    text: &'static str,
    cmd: Cmd,
    cx: &Cx,
) -> Stateful<Div> {
    clickable(id, cmd, cx)
        .debug_selector(move || id.into())
        .h(px(34.))
        .px(px(14.))
        .rounded_full()
        .border_1()
        .border_color(rgb(0x656565))
        .hover(|s| s.border_color(rgb(INK)).bg(rgb(0x2a2a2a)))
        .flex_none()
        .justify_center()
        .child(bold(text, 14., INK))
}

fn toggle(
    id: &'static str,
    name: &'static str,
    description: &'static str,
    on: bool,
    cmd: Cmd,
    cx: &Cx,
) -> Stateful<Div> {
    clickable(id, cmd, cx)
        .debug_selector(move || id.into())
        .group("switch-row")
        .when(tr::current().info().rtl, |s| {
            s.flex_row_reverse().text_right()
        })
        .w_full()
        .flex_none()
        .gap(px(24.))
        .py(px(if description.is_empty() { 6. } else { 10. }))
        .child(
            col()
                .flex_1()
                .min_w_0()
                .gap(px(3.))
                .child(setting_name(name))
                .when(!description.is_empty(), |el| el.child(note(description))),
        )
        .child(
            row()
                .flex_none()
                .w(px(42.))
                .h(px(24.))
                .p(px(2.))
                .rounded_full()
                .bg(rgb(if on { GREEN } else { 0x535353 }))
                .group_hover("switch-row", move |s| {
                    s.bg(rgb(if on { 0x36e77c } else { 0x878787 }))
                })
                .when(on, |s| s.justify_end())
                .child(div().size(px(20.)).rounded_full().bg(rgb(INK))),
        )
}

fn connection(
    symbol: &'static str,
    title: &'static str,
    status: &str,
    connected: bool,
    action: Stateful<Div>,
) -> Div {
    row()
        .w_full()
        .flex_none()
        .py(px(13.))
        .gap(px(14.))
        .child(
            row()
                .size(px(40.))
                .flex_none()
                .justify_center()
                .bg(rgb(0x2c2c2c))
                .rounded(px(9.))
                .child(icon(symbol, 21., INK)),
        )
        .child(
            col()
                .flex_1()
                .min_w_0()
                .gap(px(3.))
                .child(
                    setting_name(title)
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(INK)),
                )
                .child(
                    row()
                        .gap(px(6.))
                        .child(
                            div()
                                .size(px(7.))
                                .flex_none()
                                .rounded_full()
                                .bg(rgb(if connected { GREEN } else { 0x979797 })),
                        )
                        .child(note(status.to_owned()).min_w_0().flex_1()),
                ),
        )
        .child(action)
}

impl SettingsTab {
    pub(super) fn items() -> [(Self, &'static str, &'static str, &'static str); 5] {
        [
            (
                SettingsTab::General,
                "settings-general",
                "settings",
                tr::general(),
            ),
            (
                SettingsTab::Playback,
                "settings-playback",
                "vol",
                tr::playback(),
            ),
            (
                SettingsTab::Visualizer,
                "settings-visualizer",
                "eq",
                tr::visualizer(),
            ),
            (
                SettingsTab::Connections,
                "settings-connections",
                "devices",
                tr::connections(),
            ),
            (
                SettingsTab::Keyboard,
                "settings-keyboard",
                "keyboard",
                tr::keyboard(),
            ),
        ]
    }
}

impl Spot {
    pub(super) fn settings(&self, width: f32, h: f32, window: &mut Window, cx: &mut Cx) -> Div {
        let inset = ((width - 800.) * 0.5).max(if width < 480. { 20. } else { 32. });
        let inner = width - 2. * inset;
        let short = h < 480.;
        let items = SettingsTab::items();
        let wide = items
            .iter()
            .map(|(.., title)| text_width(title, 13., window) * 1.12)
            .sum::<f32>();
        let icons = wide + 300. < inner;
        let small = wide + 180. > inner;
        let compact = wide + 100. > inner;
        let mut tabs = row()
            .w_full()
            .flex_none()
            .flex_wrap()
            .gap(px(if small { 4. } else { 8. }))
            .when(tr::current().info().rtl, |s| s.flex_row_reverse());
        for (tab, id, glyph, title) in items {
            let selected = self.settings_tab == tab;
            let color = if selected { SIDE } else { INK };
            tabs = tabs.child(
                clickable(id, Cmd::SettingsTab(tab), cx)
                    .debug_selector(move || id.into())
                    .flex_none()
                    .gap(px(8.))
                    .px(px(if small { 8. } else { 14. }))
                    .h(px(32.))
                    .rounded_full()
                    .bg(rgb(if selected { INK } else { LINE }))
                    .hover(move |s| s.bg(rgb(if selected { 0xeeeeee } else { 0x393939 })))
                    .when(icons || compact, |s| s.child(icon(glyph, 16., color)))
                    .when(!compact, |s| {
                        s.child(
                            label(title, if small { 13. } else { 14. }, color)
                                .max_w(px((inner - 200.).max(60.))),
                        )
                    })
                    .when(compact, |s| {
                        s.tooltip(move |_, cx| cx.new(|_| Tip(title)).into())
                    }),
            );
        }
        let shell = panel(width)
            .debug_selector(|| "settings-page".into())
            .child(
                col()
                    .flex_none()
                    .px(px(inset))
                    .pt(px(if short { 10. } else { 30. }))
                    .pb(px(if short { 10. } else { 16. }))
                    .gap(px(if short { 6. } else { 14. }))
                    .child(
                        row()
                            .justify_between()
                            .child(
                                bold(
                                    if compact {
                                        format!(
                                            "{} · {}",
                                            tr::settings(),
                                            items[self.settings_tab as usize].3
                                        )
                                    } else {
                                        tr::settings().into()
                                    },
                                    if short { 24. } else { 32. },
                                    INK,
                                )
                                .min_w_0(),
                            )
                            .when(!self.back.is_empty(), |s| {
                                s.child(
                                    button(
                                        "settings-close",
                                        "close",
                                        18.,
                                        SUB,
                                        Cmd::History(false),
                                        cx,
                                    )
                                    .debug_selector(|| "settings-close".into())
                                    .rounded_full()
                                    .tooltip(|_, cx| cx.new(|_| Tip(tr::close_settings())).into()),
                                )
                            }),
                    )
                    .child(tabs),
            );
        let body = col()
            .id(("settings-body", self.settings_tab as usize))
            .debug_selector(|| "settings-body".into())
            .track_scroll(&self.settings_scroll[self.settings_tab as usize])
            .flex_1()
            .min_h_0()
            .w_full()
            .px(px(inset))
            .pt(px(if short { 2. } else { 6. }))
            .pb(px(28.))
            .gap(px(22.))
            .overflow_y_scroll();
        let body = match self.settings_tab {
            SettingsTab::General => body
                .child(self.appearance(cx))
                .child(self.player_panel_settings(cx))
                .when(self.live.is_some(), |s| s.child(self.lyric_settings(cx)))
                .child(about_app()),
            SettingsTab::Playback => {
                return shell
                    .child(body.child(self.audio_settings(cx)))
                    .child(self.audio_footer(inset, inner, cx));
            }
            SettingsTab::Connections => body.child(self.connections(inner, cx)),
            SettingsTab::Visualizer => body.child(self.visual_settings(inner, window, cx)),
            SettingsTab::Keyboard => body.child(shortcuts()),
        };
        shell.child(body)
    }

    fn connections(&self, width: f32, cx: &Cx) -> Div {
        let live = self.live.as_ref();
        let name = live.map_or(tr::demo_mode(), |l| {
            if l.profile.is_empty() {
                "Spotify"
            } else {
                l.profile.as_str()
            }
        });
        let connected = live.is_some_and(|l| l.status.logged_in);
        let mut identity = row()
            .gap(px(14.))
            .w_full()
            .flex_none()
            .py(px(14.))
            .child(avatar(name, live.map_or("", |l| l.avatar.as_str()), 44.))
            .child(
                col()
                    .min_w_0()
                    .flex_1()
                    .gap(px(2.))
                    .child(bold(name.to_owned(), 17., INK))
                    .child(label(
                        match live {
                            Some(l) if !l.user_id.is_empty() => format!("@{}", l.user_id),
                            Some(_) => tr::spotify_account().to_owned(),
                            None => tr::local_library().to_owned(),
                        },
                        13.,
                        SUB,
                    )),
            );
        if let Some(l) = live {
            let actions = row()
                .gap(px(8.))
                .flex_none()
                .when(!l.profile.is_empty(), |s| {
                    s.child(action_button(
                        "renew",
                        if l.busy { tr::cancel() } else { tr::renew() },
                        Cmd::Reauthorize,
                        cx,
                    ))
                })
                .when(!l.busy, |s| {
                    s.child(action_button("logout-page", tr::logout(), Cmd::Logout, cx))
                });
            identity = if width < 500. {
                col()
                    .w_full()
                    .flex_none()
                    .child(identity)
                    .child(actions.pb(px(12.)))
            } else {
                identity.child(actions)
            };
        }
        let mut group = card().child(identity);
        if let Some(l) = live
            && !l.profile.is_empty()
        {
            group = group
                .child(divider())
                .child(connection(
                    "album",
                    "librespot",
                    if l.metadata_ready {
                        tr::connected()
                    } else {
                        tr::not_connected()
                    },
                    l.metadata_ready,
                    action_button(
                        "link-session",
                        if l.busy {
                            tr::cancel()
                        } else if l.metadata_ready {
                            tr::reconnect()
                        } else {
                            tr::connect()
                        },
                        Cmd::LinkSession,
                        cx,
                    ),
                ))
                .child(
                    note(if l.metadata_ready {
                        tr::access_enabled()
                    } else {
                        tr::connect_hint()
                    })
                    .mb(px(10.)),
                );
        }
        let mut player = card().child(connection(
            "devices",
            "Soloist",
            if let Some(l) = live {
                if connected {
                    if l.status.name.is_empty() || l.status.name == "Soloist" {
                        tr::connected()
                    } else {
                        &l.status.name
                    }
                } else {
                    tr::not_connected()
                }
            } else {
                tr::demo_player()
            },
            connected,
            action_button(
                "settings-device",
                tr::devices(),
                Cmd::Open(Popup::Device),
                cx,
            ),
        ));
        if let Some(l) = live
            && std::env::var_os("SPOTVORENY_SOLOIST_ADDR").is_none()
        {
            player = player
                .child(divider())
                .child(self.soloist_settings(l, width, cx));
        }
        col()
            .flex_none()
            .w_full()
            .gap(px(22.))
            .child(section(tr::account(), group))
            .child(section(tr::playback(), player))
    }

    fn soloist_settings(&self, l: &live::Live, width: f32, cx: &Cx) -> Div {
        let status = &l.status;
        let info = [status.version.as_str(), status.quality.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let group = |name, buttons: Div| {
            let container = if width < 620. {
                col()
            } else {
                row().justify_between()
            };
            container
                .w_full()
                .flex_none()
                .gap(px(10.))
                .py(px(14.))
                .child(setting_name(name))
                .child(buttons)
        };
        col()
            .flex_none()
            .w_full()
            .when(!info.is_empty(), |el| el.child(note(info).pt(px(12.))))
            .child(group(
                tr::personal_key(),
                row()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(action_button(
                        "settings-key-open",
                        tr::get_key_link(),
                        Cmd::Dashboard,
                        cx,
                    ))
                    .child(action_button(
                        "settings-key-paste",
                        tr::paste_key(),
                        Cmd::PasteKey,
                        cx,
                    )),
            ))
            .child(divider())
            .child(group(
                tr::controls(),
                row()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(action_button(
                        "settings-update",
                        tr::check_updates(),
                        Cmd::Update,
                        cx,
                    ))
                    .when(engine::directory().join("enabled").exists(), |el| {
                        el.child(action_button(
                            "settings-restart",
                            tr::restart(),
                            Cmd::Restart,
                            cx,
                        ))
                    }),
            ))
    }

    fn appearance(&self, cx: &Cx) -> Div {
        let p = &self.player.prefs.settings;
        section(
            tr::window_layout(),
            card()
                .child(
                    row()
                        .w_full()
                        .py(px(4.))
                        .flex_wrap()
                        .gap(px(8.))
                        .justify_between()
                        .when(tr::current().info().rtl, |s| s.flex_row_reverse())
                        .child(setting_name(tr::language()))
                        .child(self.language_picker(cx)),
                )
                .child(toggle(
                    "dense-setting",
                    tr::compact_list(),
                    "",
                    p.dense,
                    Cmd::Dense,
                    cx,
                ))
                .child(toggle(
                    "fold-setting",
                    tr::collapse_library(),
                    "",
                    p.folded,
                    Cmd::Fold,
                    cx,
                ))
                .child(toggle(
                    "scroll-setting",
                    tr::smooth_scrolling(),
                    "",
                    !p.instant_scroll,
                    Cmd::ScrollMode,
                    cx,
                ))
                .child(toggle(
                    "column-navigation-setting",
                    tr::column_navigation(),
                    tr::column_navigation_hint(),
                    p.column_navigation,
                    Cmd::ToggleColumnNavigation,
                    cx,
                )),
        )
    }

    fn player_panel_settings(&self, cx: &Cx) -> Div {
        let p = &self.player.prefs.settings;
        section(
            tr::now_playing(),
            card()
                .child(toggle(
                    "now-setting",
                    tr::player_panel(),
                    tr::panel_hint(),
                    !p.disable_now_playing,
                    Cmd::ToggleNowPlaying,
                    cx,
                ))
                .when(self.live.is_some(), |s| {
                    s.child(toggle(
                        "canvas-setting",
                        "Spotify Canvas",
                        tr::canvas_hint(),
                        !p.disable_canvas,
                        Cmd::ToggleCanvas,
                        cx,
                    ))
                }),
        )
    }

    fn lyric_settings(&self, cx: &Cx) -> Div {
        let p = &self.player.prefs.settings;
        section(
            tr::lyrics_settings(),
            card()
                .child(toggle(
                    "sync-setting",
                    tr::follow_line(),
                    "",
                    !p.manual_lyrics,
                    Cmd::FollowLyrics,
                    cx,
                ))
                .child(toggle(
                    "source-setting",
                    tr::lrclib(),
                    tr::lrclib_hint(),
                    !p.disable_lrclib,
                    Cmd::LyricSource,
                    cx,
                )),
        )
    }
}

fn about_app() -> Div {
    section(
        tr::about_app(),
        card()
            .debug_selector(|| "about-app".into())
            .child(
                row()
                    .py(px(12.))
                    .gap(px(16.))
                    .child(icon("Spotvoreny-Mark.svg", 56., 0x24e678))
                    .child(
                        col()
                            .min_w_0()
                            .gap(px(2.))
                            .child(bold("Spotvoreny", 20., INK))
                            .child(label(tr::app_version(env!("CARGO_PKG_VERSION")), 14., SUB))
                            .child(note(tr::about_app_hint())),
                    ),
            )
            .child(divider())
            .child(
                row()
                    .flex_wrap()
                    .gap_x(px(22.))
                    .py(px(6.))
                    .child(external_link(
                        "about-github",
                        "GitHub",
                        env!("CARGO_PKG_REPOSITORY").into(),
                    ))
                    .child(external_link(
                        "about-aur",
                        "AUR",
                        "https://aur.archlinux.org/packages/spotvoreny-bin".into(),
                    ))
                    .child(external_link(
                        "about-license",
                        format!("{} · {}", tr::app_license(), env!("CARGO_PKG_LICENSE")),
                        "https://www.gnu.org/licenses/gpl-3.0.html".into(),
                    )),
            ),
    )
}

fn shortcut_group(title: &'static str, bindings: &[(&'static str, &[&'static str])]) -> Div {
    let mut group = card();
    for (i, &(name, keys)) in bindings.iter().enumerate() {
        if i > 0 {
            group = group.child(divider())
        }
        let mut line = row()
            .w_full()
            .gap(px(5.))
            .flex_none()
            .py(px(11.))
            .child(setting_name(name).min_w_0().flex_1());
        for &key in keys {
            line = line.child(
                row()
                    .h(px(27.))
                    .min_w(px(28.))
                    .justify_center()
                    .px(px(8.))
                    .rounded(px(5.))
                    .bg(rgb(0x303030))
                    .border_1()
                    .border_color(rgb(0x484848))
                    .child(bold(key, 13., INK)),
            );
        }
        group = group.child(line);
    }
    section(title, group)
}
fn shortcuts() -> Div {
    col()
        .debug_selector(|| "settings-shortcuts".into())
        .w_full()
        .flex_none()
        .gap(px(22.))
        .child(shortcut_group(
            tr::playback(),
            &[
                (tr::play_pause(), &[tr::space()]),
                (tr::seek(), &["← / →"]),
                (tr::skip(), &["Ctrl", "← / →"]),
                (tr::change_volume(), &["Ctrl", "↑ / ↓"]),
            ],
        ))
        .child(shortcut_group(
            tr::navigation(),
            &[
                (tr::search(), &["Ctrl", "K / L"]),
                (tr::new_playlist(), &["Ctrl", "N"]),
                (tr::queue(), &["Q"]),
                (tr::settings(), &["Ctrl", ","]),
                (tr::refresh_tracks(), &["Ctrl", "R"]),
                (tr::close_panel(), &["Esc"]),
            ],
        ))
}
