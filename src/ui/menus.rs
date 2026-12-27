use super::*;

fn surface(id: &'static str) -> Stateful<Div> {
    col()
        .id(id)
        .debug_selector(|| "menu".into())
        .absolute()
        .occlude()
        .rounded(px(10.))
        .p(px(6.))
        .bg(rgb(0x282828))
        .shadow_lg()
}

fn entry(
    id: &'static str,
    glyph: &'static str,
    title: &'static str,
    cmd: Cmd,
    cx: &Cx,
) -> Stateful<Div> {
    action(id, cmd, cx)
        .debug_selector(move || id.into())
        .h(px(42.))
        .px(px(12.))
        .gap(px(12.))
        .flex_none()
        .child(icon(glyph, 17., SUB))
        .child(label(title, 14., INK).flex_1())
}

impl Spot {
    pub(super) fn profile_menu(&self, cx: &Cx) -> Stateful<Div> {
        let user = self.live.as_ref().filter(|l| !l.profile.is_empty());
        let mut menu = surface("account-menu")
            .top(px(BAR - 4.))
            .right(px(16.))
            .w(px(250.));
        if let Some(l) = user {
            menu = menu
                .child(
                    action("view-profile", Cmd::Go(Page::Profile), cx)
                        .debug_selector(|| "option-0".into())
                        .gap(px(12.))
                        .h(px(68.))
                        .px(px(10.))
                        .child(avatar(&l.profile, &l.avatar, 42.))
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .gap(px(2.))
                                .child(bold(l.profile.clone(), 15., INK))
                                .child(label(tr::view_profile(), 12., SUB)),
                        )
                        .child(icon("right", 15., SUB)),
                )
                .child(settings::divider().my(px(4.)))
                .child(entry(
                    "profile-recents",
                    "history",
                    tr::recently_played(),
                    Cmd::Go(Page::Recent),
                    cx,
                ));
        }
        menu = menu.child(
            entry(
                if user.is_some() {
                    "profile-settings"
                } else {
                    "option-0"
                },
                "settings",
                tr::settings(),
                Cmd::Go(Page::Settings),
                cx,
            )
            .child(label("Ctrl + ,", 12., SUB)),
        );
        if user.is_some() {
            if self.player.catalog.profile_url.is_some() {
                menu = menu.child(entry(
                    "profile-web",
                    "external",
                    tr::open_spotify(),
                    Cmd::OpenProfile,
                    cx,
                ));
            }
            menu = menu.child(settings::divider().my(px(4.))).child(entry(
                "profile-logout",
                "logout",
                tr::sign_out(),
                Cmd::Logout,
                cx,
            ));
        }
        menu
    }

    pub(super) fn device_menu(&self, height: f32, cx: &Cx) -> Stateful<Div> {
        let devices = &self.live.as_ref().unwrap().devices;
        let mut menu = surface("connect-menu")
            .bottom(px(self.footer_height() + 4.))
            .right(px(12.))
            .w(px(324.))
            .child(
                row()
                    .px(px(10.))
                    .h(px(50.))
                    .flex_none()
                    .child(bold("Spotify Connect", 17., INK).flex_1())
                    .when(!devices.loading && devices.pending.is_none(), |s| {
                        s.child(
                            button(
                                "refresh-devices",
                                "reload",
                                17.,
                                SUB,
                                Cmd::Open(Popup::Device),
                                cx,
                            )
                            .debug_selector(|| "refresh-devices".into())
                            .tooltip(|_, cx| cx.new(|_| Tip(tr::refresh())).into()),
                        )
                    })
                    .child(button("close-connect", "close", 16., SUB, Cmd::Close, cx)),
            )
            .child(settings::divider().mb(px(5.)));
        let mut list = col()
            .id("outputs")
            .max_h(px((height - self.footer_height() - 154.).min(380.)))
            .overflow_y_scroll();
        if devices.loading {
            for _ in 0..2 {
                list = list.child(
                    row()
                        .h(px(56.))
                        .gap(px(12.))
                        .px(px(10.))
                        .child(skeleton::block(6.).size(px(34.)))
                        .child(skeleton::block(4.).w(px(148.)).h(px(14.))),
                );
            }
        } else {
            if let Some(error) = devices.error {
                list = list.child(settings::note(error).p(px(12.)).text_color(rgb(0xffbb95)));
            } else if devices.list.is_empty() {
                list = list.child(settings::note(tr::no_devices()).p(px(12.)));
            }
            for (i, d) in devices.list.iter().enumerate() {
                let pending = devices.pending.as_ref() == Some(&d.id);
                let color = if d.active {
                    GREEN
                } else if d.restricted {
                    SUB
                } else {
                    INK
                };
                let status = if pending {
                    tr::switching()
                } else if d.restricted {
                    tr::no_control()
                } else if d.active {
                    tr::active_device()
                } else {
                    match d.kind.as_str() {
                        "computer" => tr::computer(),
                        "smartphone" => tr::phone(),
                        "speaker" => tr::speaker(),
                        "tv" => tr::tv(),
                        "tablet" => tr::tablet(),
                        _ => "Spotify Connect",
                    }
                };
                let subtitle = match d.volume {
                    Some(v) if !pending && !d.restricted => format!("{status} · {v}%"),
                    _ => status.to_owned(),
                };
                let content = row()
                    .w_full()
                    .h(px(58.))
                    .px(px(12.))
                    .gap(px(14.))
                    .child(icon(d.icon(), 21., color))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(bold(d.name.clone(), 14., color))
                            .child(label(subtitle, 12., SUB)),
                    )
                    .when(d.active, |s| s.child(icon("check", 16., GREEN)));
                list = list.child(if d.restricted || devices.pending.is_some() {
                    div().flex_none().child(content).into_any_element()
                } else {
                    action(("output", i), Cmd::Transfer(i), cx)
                        .debug_selector(move || format!("output-{i}"))
                        .flex_none()
                        .child(content)
                        .into_any_element()
                });
            }
        }
        menu = menu.child(list);
        menu
    }
}

impl Spot {
    pub(super) fn column_menu(&self, width: f32, height: f32, cx: &Cx) -> Stateful<Div> {
        let w = 186.;
        let h = 32. * mix::Column::ALL.len() as f32 + 40.;
        let x = (f32::from(self.anchor.x) - 16.).clamp(6., (width - w - 6.).max(6.));
        let y = f32::from(self.anchor.y);
        let top = if y + h + 18. <= height {
            y + 16.
        } else {
            (y - h - 16.).max(6.)
        };
        let mut card = surface("columns-menu")
            .w(px(w))
            .left(px(x))
            .top(px(top))
            .rounded(px(6.))
            .max_h(px(height - 12.))
            .overflow_y_scroll()
            .child(
                bold(tr::columns(), 11., SUB)
                    .h(px(28.))
                    .flex_none()
                    .pt(px(6.))
                    .pl(px(9.)),
            );
        for c in mix::Column::ALL {
            if c == mix::Column::Added && self.spotify_playlist() {
                continue;
            }
            let checked = self.player.prefs.settings.columns.0.contains(&c);
            card = card.child(
                action(c.name(), Cmd::ToggleColumn(c), cx)
                    .debug_selector(move || format!("toggle-{c:?}"))
                    .h(px(32.))
                    .flex_none()
                    .px(px(9.))
                    .justify_between()
                    .child(label(c.name(), 13., if checked { GREEN } else { INK }))
                    .child(
                        row()
                            .justify_center()
                            .size(px(16.))
                            .rounded(px(3.))
                            .border_1()
                            .border_color(rgb(if checked { GREEN } else { 0x8c8c8c }))
                            .when(checked, |s| {
                                s.bg(rgb(GREEN)).child(icon("check", 13., SIDE))
                            }),
                    ),
            );
        }
        card
    }
}
