use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SettingsTab {
    #[default]
    General,
    Visualizer,
    Keyboard,
}

const CARD: u32 = 0x1d1d1d;
pub(super) fn card() -> Div {
    col()
        .flex_none()
        .w_full()
        .rounded(px(12.))
        .bg(rgb(CARD))
        .px(px(20.))
        .py(px(8.))
}

pub(super) fn heading(text: &'static str) -> Div {
    bold(text, 18., INK).flex_none().mt(px(10.)).mb(px(6.))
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
        .child(bold(text, 13., INK))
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
        .w_full()
        .flex_none()
        .gap(px(18.))
        .py(px(13.))
        .child(
            col()
                .flex_1()
                .min_w_0()
                .gap(px(3.))
                .child(label(name, 15., INK))
                .when(!description.is_empty(), |el| el.child(note(description))),
        )
        .child(
            row()
                .flex_none()
                .w(px(42.))
                .h(px(24.))
                .p(px(3.))
                .rounded_full()
                .bg(rgb(if on { GREEN } else { 0x686868 }))
                .group_hover("switch-row", move |s| {
                    s.bg(rgb(if on { 0x36e77c } else { 0x878787 }))
                })
                .when(on, |s| s.justify_end())
                .child(div().size(px(18.)).rounded_full().bg(rgb(SIDE))),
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
                .child(bold(title, 15., INK))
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
                        .child(label(status.to_owned(), 13., SUB).min_w_0()),
                ),
        )
        .child(action)
}

impl Spot {
    pub(super) fn settings(&self, width: f32, h: f32, window: &mut Window, cx: &mut Cx) -> Div {
        let inset = ((width - 784.) * 0.5).max(if width < 600. { 16. } else { 28. });
        let inner = width - 2. * inset;
        let short = h < 480.;
        let mut tabs = row()
            .flex_none()
            .w_full()
            .gap(px(if inner < 520. { 20. } else { 30. }))
            .border_b_1()
            .border_color(rgb(0x333333));
        for (tab, id, title) in [
            (SettingsTab::General, "settings-general", "Загальні"),
            (
                SettingsTab::Visualizer,
                "settings-visualizer",
                "Візуалізатор",
            ),
            (SettingsTab::Keyboard, "settings-keyboard", "Клавіатура"),
        ] {
            let selected = self.settings_tab == tab;
            tabs = tabs.child(
                clickable(id, Cmd::SettingsTab(tab), cx)
                    .debug_selector(move || id.into())
                    .group("settings-tab")
                    .relative()
                    .flex_none()
                    .h(px(if short { 39. } else { 48. }))
                    .child(
                        bold(title, 14., if selected { INK } else { SUB })
                            .group_hover("settings-tab", |s| s.text_color(rgb(INK))),
                    )
                    .when(selected, |s| {
                        s.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left_0()
                                .w_full()
                                .h(px(3.))
                                .rounded_full()
                                .bg(rgb(GREEN)),
                        )
                    }),
            );
        }
        let mut shell = panel(width)
            .debug_selector(|| "settings-page".into())
            .child(
                col()
                    .flex_none()
                    .px(px(inset))
                    .pt(px(if short { 12. } else { 25. }))
                    .gap(px(6.))
                    .child(bold("Налаштування", if short { 24. } else { 30. }, INK))
                    .child(tabs),
            );
        // Independent scroll positions keep switching tabs from displacing the form.
        let body = col()
            .id(("settings-body", self.settings_tab as usize))
            .flex_1()
            .min_h_0()
            .w_full()
            .px(px(inset))
            .pt(px(if short { 10. } else { 16. }))
            .pb(px(28.))
            .gap(px(14.))
            .overflow_y_scroll();
        let body = match self.settings_tab {
            SettingsTab::General => body
                .child(self.connections(inner, cx))
                .child(self.appearance(cx))
                .when(self.live.is_some(), |s| s.child(self.lyric_settings(cx)))
                .when_some(
                    self.live
                        .as_ref()
                        .filter(|_| std::env::var_os("SPOTVORENY_SOLOIST_ADDR").is_none()),
                    |s, l| s.child(self.soloist_settings(l, cx)),
                ),
            SettingsTab::Visualizer => {
                shell = shell.child(
                    div()
                        .px(px(inset))
                        .pt(px(if short { 10. } else { 16. }))
                        .flex_none()
                        .child(self.visual_preview((h * 0.22).clamp(78., 154.), window, cx)),
                );
                body.child(self.visual_settings(inner, cx))
            }
            SettingsTab::Keyboard => body.child(shortcuts()),
        };
        shell.child(body)
    }

    fn connections(&self, width: f32, cx: &Cx) -> Div {
        let live = self.live.as_ref();
        let name = live.map_or("Деморежим", |l| {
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
                        if live.is_some() {
                            "Обліковий запис Spotify"
                        } else {
                            "Локальна медіатека"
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
                        if l.busy {
                            "Скасувати"
                        } else {
                            "Оновити доступ"
                        },
                        Cmd::Reauthorize,
                        cx,
                    ))
                })
                .when(!l.busy, |s| {
                    s.child(action_button("logout-page", "Вийти", Cmd::Logout, cx))
                });
            identity = identity
                .when(width < 530., |s| s.flex_wrap())
                .child(actions);
        }
        let mut group = card().child(identity).child(divider()).child(connection(
            "devices",
            "Soloist",
            if let Some(l) = live {
                if connected {
                    if l.status.name.is_empty() || l.status.name == "Soloist" {
                        "Підключено"
                    } else {
                        &l.status.name
                    }
                } else {
                    "Не підключено"
                }
            } else {
                "Демонстраційний плеєр"
            },
            connected,
            action_button("settings-device", "Пристрої", Cmd::Open(Popup::Device), cx),
        ));
        if let Some(l) = live
            && !l.profile.is_empty()
        {
            group = group
                .child(divider())
                .child(connection(
                    "album",
                    "librespot",
                    if l.metadata_ready {
                        "Підключено"
                    } else {
                        "Не підключено"
                    },
                    l.metadata_ready,
                    action_button(
                        "link-session",
                        if l.busy {
                            "Скасувати"
                        } else if l.metadata_ready {
                            "Перепідключити"
                        } else {
                            "Підключити"
                        },
                        Cmd::LinkSession,
                        cx,
                    ),
                ))
                .when(!l.metadata_ready, |s| {
                    s.child(
                        note("Для міксів, DJ і текстів пісень увійди в той самий акаунт Spotify.")
                            .mb(px(10.)),
                    )
                });
        }
        group
    }

    fn soloist_settings(&self, l: &live::Live, cx: &Cx) -> Div {
        let status = &l.status;
        let info = [status.version.as_str(), status.quality.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let group = |name, buttons: Div| {
            col()
                .w_full()
                .flex_none()
                .gap(px(10.))
                .py(px(12.))
                .child(bold(name, 14., INK))
                .child(buttons)
        };
        card()
            .child(heading("Soloist"))
            .when(!info.is_empty(), |el| el.child(note(info)))
            .child(group(
                "Персональний API-ключ",
                row()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(action_button(
                        "settings-key-open",
                        "Отримати ключ ↗",
                        Cmd::Dashboard,
                        cx,
                    ))
                    .child(action_button(
                        "settings-key-paste",
                        "Вставити ключ із буфера",
                        Cmd::PasteKey,
                        cx,
                    )),
            ))
            .child(divider())
            .child(group(
                "Керування плеєром",
                row()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(action_button(
                        "settings-update",
                        "Перевірити оновлення",
                        Cmd::Update,
                        cx,
                    ))
                    .when(engine::directory().join("enabled").exists(), |el| {
                        el.child(action_button(
                            "settings-restart",
                            "Перезапустити",
                            Cmd::Restart,
                            cx,
                        ))
                    }),
            ))
    }

    fn appearance(&self, cx: &Cx) -> Div {
        let p = self.player.prefs.settings;
        card()
            .child(heading("Вигляд"))
            .child(toggle(
                "dense-setting",
                "Компактний список треків",
                "",
                p.dense,
                Cmd::Dense,
                cx,
            ))
            .child(divider())
            .child(toggle(
                "fold-setting",
                "Згорнути медіатеку",
                "",
                p.folded,
                Cmd::Fold,
                cx,
            ))
            .child(divider())
            .child(toggle(
                "scroll-setting",
                "Плавне прокручування коліщатком",
                "",
                !p.instant_scroll,
                Cmd::ScrollMode,
                cx,
            ))
            .when(self.live.is_some(), |s| {
                s.child(divider()).child(toggle(
                    "canvas-setting",
                    "Spotify Canvas",
                    "Показувати відео в панелі «Зараз грає».",
                    !p.disable_canvas,
                    Cmd::ToggleCanvas,
                    cx,
                ))
            })
    }
    fn lyric_settings(&self, cx: &Cx) -> Div {
        let p = self.player.prefs.settings;
        card().child(heading("Тексти пісень"))
            .child(toggle("sync-setting","Стежити за поточним рядком","",!p.manual_lyrics,Cmd::FollowLyrics,cx))
            .child(divider()).child(toggle("source-setting","Шукати тексти на LRCLIB","Якщо Spotify не надав текст, LRCLIB отримає назву треку, виконавця, альбом і тривалість.",!p.disable_lrclib,Cmd::LyricSource,cx))
    }
}

fn shortcut_group(title: &'static str, bindings: &[(&'static str, &[&'static str])]) -> Div {
    let mut group = card().child(heading(title));
    for (i, &(name, keys)) in bindings.iter().enumerate() {
        if i > 0 {
            group = group.child(divider())
        }
        let mut line = row()
            .w_full()
            .gap(px(5.))
            .flex_none()
            .h(px(50.))
            .child(label(name, 14., INK).min_w_0().flex_1());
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
    group
}
fn shortcuts() -> Div {
    col()
        .debug_selector(|| "settings-shortcuts".into())
        .w_full()
        .flex_none()
        .gap(px(14.))
        .child(shortcut_group(
            "Відтворення",
            &[
                ("Пауза або відтворення", &["Пробіл"]),
                ("Перемотати на 5 секунд", &["← / →"]),
                ("Попередній або наступний трек", &["Ctrl", "← / →"]),
                ("Змінити гучність", &["Ctrl", "↑ / ↓"]),
            ],
        ))
        .child(shortcut_group(
            "Навігація",
            &[
                ("Пошук", &["Ctrl", "K"]),
                ("Черга", &["Q"]),
                ("Налаштування", &["Ctrl", ","]),
                ("Оновити список треків", &["Ctrl", "R"]),
                ("Закрити панель або меню", &["Esc"]),
            ],
        ))
}
