use super::*;

fn surface(id: &'static str) -> Stateful<Div> {
    col()
        .id(id)
        .debug_selector(|| "menu".into())
        .absolute()
        .occlude()
        .rounded(px(8.))
        .p(px(8.))
        .bg(rgb(MENU))
        .shadow_lg()
}

fn account_entry(id: &'static str, title: &'static str, cmd: Cmd, cx: &Cx) -> Stateful<Div> {
    action(id, cmd, cx)
        .debug_selector(move || id.into())
        .h(px(32.))
        .px(px(12.))
        .gap(px(12.))
        .flex_none()
        .child(label(title, 14., INK).flex_1())
}

impl Spot {
    pub(super) fn profile_menu(&self, cx: &Cx) -> Stateful<Div> {
        let signed_in = self.live.as_ref().is_some_and(|l| !l.profile.is_empty());
        surface("account-menu")
            .top(px(BAR))
            .right(px(10.))
            .w(px(272.))
            .when(signed_in, |s| {
                s.child(account_entry(
                    "option-0",
                    tr::profile(),
                    Cmd::Go(Page::Profile),
                    cx,
                ))
                .child(account_entry(
                    "profile-recents",
                    tr::recently_played(),
                    Cmd::Go(Page::Recent),
                    cx,
                ))
                .when(self.player.catalog.profile_url.is_some(), |s| {
                    s.child(
                        account_entry(
                            "profile-web",
                            tr::open_spotify(),
                            Cmd::OpenSpotify(Link::Page(Page::Profile)),
                            cx,
                        )
                        .child(icon("external", 16., SUB)),
                    )
                })
            })
            .child(
                account_entry(
                    if signed_in {
                        "profile-settings"
                    } else {
                        "option-0"
                    },
                    tr::settings(),
                    Cmd::Go(Page::Settings),
                    cx,
                )
                .child(label("Ctrl + ,", 12., SUB)),
            )
            .when(signed_in, |s| {
                s.child(settings::divider().my(px(4.))).child(account_entry(
                    "profile-logout",
                    tr::sign_out(),
                    Cmd::Logout,
                    cx,
                ))
            })
    }

    pub(super) fn device_panel(&self, width: f32, cx: &Cx) -> Div {
        let devices = &self.live.as_ref().unwrap().devices;
        let header = row()
            .pl(px(16.))
            .pr(px(8.))
            .h(px(64.))
            .flex_none()
            .child(bold("Connect", 16., INK).flex_1())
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
            .child(
                button("close-connect", "close", 16., SUB, Cmd::CloseDevices, cx)
                    .debug_selector(|| "close-connect".into())
                    .tooltip(|_, cx| cx.new(|_| Tip(tr::close_panel())).into()),
            );
        let mut list = col()
            .id("outputs")
            .min_h_0()
            .flex_1()
            .px(px(8.))
            .pb(px(8.))
            .overflow_y_scroll();
        if let Some(jam) = self.jam_panel(cx) {
            list = list.child(jam);
        }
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
            // Keep the original index for Transfer even if the active device
            // was returned in the middle of the list.
            let indexed = devices.list.iter().enumerate();
            for (i, d) in indexed
                .clone()
                .filter(|(_, d)| d.active)
                .chain(indexed.filter(|(_, d)| !d.active))
            {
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
                    .h(px(if d.active { 76. } else { 56. }))
                    .px(px(if d.active { 20. } else { 12. }))
                    .gap(px(12.))
                    .when(d.active, |s| s.bg(rgb(MENU)).rounded(px(8.)))
                    .child(icon(d.icon(), 24., color))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(label(d.name.clone(), 16., color))
                            .child(label(subtitle, 13., SUB)),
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
                if d.active {
                    list = list.child(div().flex_none().h(px(12.)));
                }
            }
        }
        panel(width)
            .debug_selector(|| "connect-panel".into())
            .child(header)
            .child(list)
    }
}

impl Spot {
    pub(super) fn sort_menu(&self, width: f32, height: f32, cx: &Cx) -> Stateful<Div> {
        let prefs = &self.player.prefs.settings;
        let sorts: Vec<_> = Sort::ALL
            .into_iter()
            .filter(|&sort| {
                if sort == Sort::AddedBy {
                    return self.has_contributors() && !prefs.hide_contributors;
                }
                if sort == Sort::Date && self.spotify_playlist() {
                    return false;
                }
                (sort.part().is_none() && sort != Sort::Plays)
                    || (self.customizable()
                        && prefs.columns.0.iter().any(|c| c.sort() == Some(sort)))
            })
            .collect();
        let h = 16. + 32. * (sorts.len() + 4) as f32;
        let top = (f32::from(self.anchor.y) + 22.)
            .min(height - h - 8.)
            .max(8.);
        let right = (width - f32::from(self.anchor.x) - 86.).clamp(8., (width - 264.).max(8.));
        let header = |text| {
            row()
                .h(px(32.))
                .flex_none()
                .pl(px(8.))
                .child(bold(text, 11., SUB))
        };
        let mut menu = surface("sort-menu")
            .min_w(px(172.))
            .max_w(px(256.))
            .right(px(right))
            .top(px(top))
            .max_h(px(height - 16.))
            .overflow_y_scroll()
            .child(header(tr::sort()));
        for sort in sorts {
            let on = sort == self.sort;
            let color = if on { GREEN } else { INK };
            menu = menu.child(
                action(("sort-by", sort as usize), Cmd::Sort(sort), cx)
                    .debug_selector(move || format!("sort-by-{sort:?}"))
                    .h(px(32.))
                    .flex_none()
                    .gap(px(8.))
                    .px(px(12.))
                    .child(label(sort.name(), 14., color))
                    .child(space())
                    .when(on && sort != Sort::Custom, |s| {
                        s.child(label(
                            if sort.descending(self.desc) {
                                "↓"
                            } else {
                                "↑"
                            },
                            14.,
                            GREEN,
                        ))
                    })
                    .when(on, |s| s.child(icon("check", 16., GREEN))),
            );
        }
        menu = menu.child(header(tr::view_as()));
        for (id, name, glyph, dense) in [
            ("view-compact", tr::compact(), "compact", true),
            ("view-list", tr::list_view(), "list", false),
        ] {
            let on = prefs.dense == dense;
            let color = if on { GREEN } else { INK };
            menu = menu.child(
                action(id, if on { Cmd::Close } else { Cmd::Dense }, cx)
                    .debug_selector(move || id.into())
                    .h(px(32.))
                    .flex_none()
                    .px(px(12.))
                    .gap(px(12.))
                    .child(icon(glyph, 16., color))
                    .child(label(name, 14., color))
                    .child(space())
                    .when(on, |s| s.child(icon("check", 16., GREEN))),
            );
        }
        menu
    }

    pub(super) fn column_menu(&self, width: f32, height: f32, cx: &Cx) -> Stateful<Div> {
        let w = 186.;
        let columns = mix::Column::ALL
            .into_iter()
            .filter(|c| match c {
                mix::Column::Added => !self.spotify_playlist(),
                mix::Column::AddedBy => self.has_contributors(),
                _ => true,
            })
            .collect::<Vec<_>>();
        let h = 32. * columns.len() as f32 + 40.;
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
        for c in columns {
            let checked = if c == mix::Column::AddedBy {
                !self.player.prefs.settings.hide_contributors
            } else {
                self.player.prefs.settings.columns.0.contains(&c)
            };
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
