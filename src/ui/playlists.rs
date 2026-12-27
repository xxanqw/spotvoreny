use super::*;
use crate::playlist::Info;

const PIN: f32 = 64.;

fn controls(
    info: &Info,
    busy: bool,
    motion: &mut Motion,
    width: f32,
    window: &Window,
    cx: &Cx,
) -> Div {
    if busy {
        return row()
            .h(px(32.))
            .gap(px(12.))
            .child(skeleton::block(16.).w(px(90.)).h(px(32.)))
            .child(label(tr::updating_mix(), 13., INK));
    }
    let mut line = row().gap(px(FILTER_GAP)).flex_none();
    let mut ends = Vec::new();
    let mut extent = 0.;
    let reset = info.active.is_some() && info.reset.is_some();
    let buttons = reset
        .then_some((usize::MAX, tr::reset_mix(), false))
        .into_iter()
        .chain(
            info.controls
                .iter()
                .enumerate()
                .map(|(i, c)| (i, c.label.as_str(), info.active.as_ref() == Some(&c.signal))),
        );
    for (i, text, active) in buttons {
        let w = (text_width(text, 13., window).ceil() + 28.).min(width - 40.);
        let button = pill(
            ("recommendation", i),
            &single_line(text, w - 26., 13., window),
            active,
            Cmd::Tune(if active && reset { usize::MAX } else { i }),
            cx,
        )
        .debug_selector(move || format!("mix-control-{i}"))
        .w(px(w))
        .flex_none()
        .justify_center()
        .when(!active, |s| s.bg(rgba(0xffffff21)));
        line = line.child(button);
        extent += w;
        ends.push(extent);
        extent += FILTER_GAP;
    }
    chip_strip(line, &ends, motion, width, true, cx)
}

impl Spot {
    pub(super) fn spotify_playlist(&self) -> bool {
        matches!(self.page,Page::Media(n) if self.player.catalog.entries[n].details.playlist.as_ref().is_some_and(|p|p.spotify))
    }
    pub(super) fn playlist_pin_height(&self) -> f32 {
        match self.page {
            Page::Liked | Page::List(_) => PIN,
            Page::Media(n) | Page::About(n)
                if matches!(
                    self.player.catalog.entries[n].item.kind,
                    Kind::Playlist | Kind::Album | Kind::Artist
                ) =>
            {
                PIN
            }
            _ => 0.,
        }
    }

    pub(super) fn pinned_playlist(
        &self,
        width: f32,
        hero_bottom: f32,
        dark: u32,
        window: &Window,
        cx: &Cx,
    ) -> Option<Div> {
        let pin = self.playlist_pin_height();
        if pin == 0. || hero_bottom >= pin {
            return None;
        }
        let progress = ((pin - hero_bottom) / 82.).min(1.);
        let active = self.player.playing && self.player.source == self.page;
        let title = single_line_weight(
            self.page_title(self.page),
            width - 98.,
            22.,
            FontWeight::BOLD,
            window,
        );
        Some(
            at(0., pin)
                .block_mouse_except_scroll()
                .bg(rgba(dark))
                .opacity(progress)
                .debug_selector(|| "playlist-pinned".into())
                .child(
                    row()
                        .size_full()
                        .px(px(17.))
                        .gap(px(12.))
                        .child(play("pinned-play", active, true, cx).size(px(46.)))
                        .child(
                            bold(title, 22., INK)
                                .min_w_0()
                                .debug_selector(|| "pinned-title".into()),
                        ),
                ),
        )
    }

    pub(super) fn playlist_page(
        &mut self,
        n: usize,
        width: f32,
        h: f32,
        window: &mut Window,
        cx: &mut Cx,
    ) -> Div {
        let entry = &self.player.catalog.entries[n];
        let item = &entry.item;
        let detail = &entry.details;
        let info = detail.playlist.as_deref();
        let data = &entry.data;
        let banner = !detail.banner.is_empty();
        let hero = if banner {
            (h * 0.50).clamp(210., 370.)
        } else {
            (width * 0.31).clamp(194., 264.).min((h * 0.49).max(168.))
        };
        let chips =
            info.filter(|p| !p.controls.is_empty() || (p.reset.is_some() && p.active.is_some()));
        let start = hero + 82. + if chips.is_some() { 46. } else { 0. };
        let stride = if self.player.prefs.settings.dense {
            40.
        } else {
            56.
        };
        let count = self.table_len();
        let end = start + 51. + stride * count as f32;
        let extra =
            data.error.is_some() || data.next.is_some() || (data.busy && !data.ids.is_empty());
        let motion = &mut self.motion[Pane::Main as usize];
        motion.constrain(end + if extra { 78. } else { 55. }, h);
        if std::mem::take(&mut self.reveal_selection)
            && let Some(index) = self.selected
        {
            motion.show();
            motion.jump(start + 51. + (index as f32 + 0.5) * stride - h * 0.55);
        }
        let y = motion.y;
        let mut v = viewport(Pane::Main, h, cx);
        let tone = cover_tone(&item.image, item.art, self.live.is_some(), window, cx)
            .unwrap_or(0x424859ff);
        let dark = ((tone >> 1) & 0x7f7f7f00) | 0xff;
        if y < start + 90. {
            v = v.child(at(hero - y, start - hero + 90.).child(gradient(180., dark, 0x121212ff)));
        }
        if y < hero {
            let pad = if width < 515. { 16. } else { 22. };
            let size = (width * 0.22).clamp(86., hero - 44.);
            let available = width - 2. * pad - if banner { 0. } else { size + 18. };
            let desc = self.description_link(available, window, cx);
            let name = page_heading(
                &item.name,
                available,
                if banner {
                    (width * 0.117).clamp(36., 94.)
                } else {
                    (size * 0.46).min(78.)
                },
                window,
            );
            let mut background = at(-y, hero)
                .overflow_hidden()
                .child(gradient(180., tone, dark));
            if banner {
                let fade = (y / (hero * 0.44)).clamp(0., 1.);
                background = background
                    .debug_selector(|| "playlist-banner".into())
                    .child(
                        img(original_art(&detail.banner))
                            .id("playlist-art")
                            .absolute()
                            .inset_0()
                            .size_full()
                            .object_fit(ObjectFit::Cover),
                    )
                    .child(gradient(180., 0x00000012, 0x000000b8))
                    .child(div().absolute().inset_0().bg(rgba(dark)).opacity(fade));
            }
            let mut metadata = row().min_w_0().gap(px(5.));
            if let Some(info) = info {
                let owner = if info.personalized {
                    let profile = self
                        .live
                        .as_ref()
                        .map_or(tr::demo(), |l| l.profile.as_str());
                    format!("{} {profile}", tr::made_for())
                } else if info.spotify {
                    "Spotify".to_owned()
                } else {
                    self.player
                        .catalog
                        .owners
                        .get(&n)
                        .cloned()
                        .unwrap_or_default()
                };
                let mut facts = Vec::new();
                if let Some(saves) = info.saves.filter(|&s| s > 0) {
                    facts.push(format!("{} {}", tr::grouped(saves), tr::saves()));
                }
                facts.push(crate::model::count(info.total));
                if data.next.is_none() && data.ids.len() == info.total && !data.ids.is_empty() {
                    let secs = data
                        .ids
                        .iter()
                        .map(|&id| u64::from(self.player.tracks[id].seconds))
                        .sum::<u64>();
                    facts.push(if secs >= 3600 {
                        tr::hours_minutes(secs / 3600, secs / 60 % 60)
                    } else {
                        tr::minutes(secs / 60)
                    });
                }
                if !owner.is_empty() {
                    let owner_w = (available * 0.48).min(text_width(&owner, 13., window) + 14.);
                    metadata = metadata.child(
                        bold(
                            single_line_weight(&owner, owner_w, 13., FontWeight::BOLD, window),
                            13.,
                            INK,
                        )
                        .flex_none(),
                    );
                    facts.insert(0, String::new());
                }
                let facts = facts.join(" • ");
                let room = available
                    - if owner.is_empty() {
                        0.
                    } else {
                        (available * 0.48).min(text_width(&owner, 13., window) + 14.) + 5.
                    };
                let shown = single_line(&facts, room - 2., 13., window);
                metadata = metadata.child(
                    label(shown.clone(), 13., 0xeeeeee)
                        .id("playlist-facts")
                        .when(shown != facts, |s| full_text_tip(s, &facts)),
                );
            } else if data.busy {
                metadata = metadata.child(skeleton::block(5.).w(px(136.)).h(px(14.)));
            }
            let text = col()
                .flex_1()
                .min_w_0()
                .gap(px(6.))
                .items_start()
                .child(label(
                    if info.is_some_and(|p| p.spotify) {
                        tr::public_playlist()
                    } else {
                        tr::playlist()
                    },
                    13.,
                    INK,
                ))
                .child(name)
                .children(desc)
                .child(metadata);
            v = v.child(background).child(
                at(-y, hero).child(
                    page_menu(row().id("media-header"), &self.player, self.page, cx)
                        .debug_selector(|| "media-header".into())
                        .size_full()
                        .p(px(pad))
                        .items_end()
                        .gap(px(18.))
                        .when(!banner, |e| {
                            e.child(
                                discover::picture(item, size, self.live.is_some())
                                    .shadow_lg()
                                    .flex_none()
                                    .debug_selector(|| "playlist-square".into()),
                            )
                        })
                        .child(text),
                ),
            );
        }
        if y < hero + 82. {
            v = v.child(at(hero - y, 82.).child(self.toolbar(width, cx)));
        }
        if let Some(info) = chips
            && y < start
        {
            v = v.child(at(start - 46. - y, 46.).px(px(20.)).child(controls(
                info,
                detail.tuning,
                &mut self.controls_motion,
                width - 40.,
                window,
                cx,
            )));
        }
        if start - y < h {
            v = v.child(self.table(width, h, start - y, stride, window, cx));
        }
        if extra {
            v = v.child(discover::more(data, Target::Detail(n), end - y, cx));
            if let Some(offset) = data.next
                && !data.busy
                && !detail.tuning
                && data.error.is_none()
                && end - y < h + stride * 3.
            {
                let weak = cx.weak_entity();
                cx.defer(move |cx| {
                    let _ = weak.update(cx, |s, cx| {
                        if s.page == Page::Media(n) {
                            s.prefetch_catalog(Target::Detail(n), offset, cx)
                        }
                    });
                });
            }
        }
        v = v.children(self.pinned_playlist(width, hero - y, dark, window, cx));
        panel(width).child(v.child(thumb(&self.motion[0], h, Pane::Main, cx)))
    }

    pub(super) fn track_preview_button(&self, cx: &Cx) -> Stateful<Div> {
        let tip = if self.popular_artist().is_some() {
            tr::popular()
        } else if matches!(self.page, Page::Media(n) if self.player.catalog.entries[n].item.kind == Kind::Album)
        {
            tr::tracks()
        } else {
            tr::playlist_preview()
        };
        clickable("browse-tracks", Cmd::Open(Popup::PlaylistPreview(0)), cx)
            .debug_selector(|| "playlist-preview".into())
            .w(px(33.))
            .h(px(42.))
            .flex_none()
            .justify_center()
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(SUB))
            .hover(|e| e.border_color(rgb(INK)))
            .tooltip(move |_, cx| cx.new(|_| Tip(tip)).into())
            .child(track_art(&self.player.tracks[self.rows[0]], 29.))
    }

    pub(super) fn playlist_preview(&self, index: usize, width: f32, height: f32, cx: &Cx) -> Div {
        let Some(&id) = self.rows.get(index) else {
            return div();
        };
        let t = &self.player.tracks[id];
        let size = (height - 248.).min(width - 90.).clamp(130., 340.);
        let arrow = |next: bool| {
            let i = if next {
                (index + 1) % self.rows.len()
            } else {
                (index + self.rows.len() - 1) % self.rows.len()
            };
            let icon = if next { "right" } else { "left" };
            button(
                icon,
                icon,
                21.,
                INK,
                Cmd::Open(Popup::PlaylistPreview(i)),
                cx,
            )
            .debug_selector(move || format!("preview-{icon}"))
        };
        let active = self.player.current == id && self.player.playing;
        let card = col()
            .id("preview-card")
            .occlude()
            .bg(rgb(0x202020))
            .p(px(18.))
            .rounded(px(12.))
            .w(px(size + 36.))
            .gap(px(9.))
            .shadow_lg()
            .child(
                row()
                    .justify_between()
                    .child(bold(
                        format!("{} / {}", index + 1, self.rows.len()),
                        14.,
                        SUB,
                    ))
                    .child(button("close", "close", 19., INK, Cmd::Close, cx)),
            )
            .child(track_art(t, size))
            .child(bold(t.title.clone(), 20., INK))
            .child(label(t.artist.clone(), 14., SUB))
            .child(
                row()
                    .gap(px(18.))
                    .justify_center()
                    .child(arrow(false))
                    .child(
                        clickable(
                            "preview-play",
                            if active {
                                Cmd::Toggle
                            } else {
                                Cmd::Choose(index)
                            },
                            cx,
                        )
                        .size(px(44.))
                        .rounded_full()
                        .bg(rgb(GREEN))
                        .justify_center()
                        .child(icon(
                            if active { "pause" } else { "play" },
                            20.,
                            SIDE,
                        )),
                    )
                    .child(arrow(true)),
            );
        self.menu_overlay(card, true, cx)
    }
}
