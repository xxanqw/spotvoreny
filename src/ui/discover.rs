use super::*;
use catalog::{LoadError, PageData};

struct Grid {
    columns: usize,
    stride: f32,
    d: f32,
    height: f32,
}
impl Grid {
    fn new(width: f32) -> Self {
        let columns = (((width - 24.) / 162.) as usize).max(2);
        let stride = (width - 24.) / columns as f32;
        let d = stride - 24.;
        Self {
            columns,
            stride,
            d,
            height: d + 132.,
        }
    }
}
fn recovery(error: LoadError, target: Target) -> (&'static str, &'static str, Cmd) {
    match error {
        LoadError::Access => (
            "Spotify потребує додаткового доступу",
            "Налаштування",
            Cmd::Go(Page::Settings),
        ),
        LoadError::RateLimit => ("Ліміт запитів Spotify", "Повторити", Cmd::LoadMore(target)),
        LoadError::Unavailable => (
            "Не вдалося завантажити зі Spotify",
            "Повторити",
            Cmd::LoadMore(target),
        ),
    }
}
pub(super) fn more(data: &PageData, target: Target, y: f32, cx: &Cx) -> Div {
    let mut bar = row().gap(px(15.)).px(px(24.)).h(px(68.));
    if data.busy {
        bar = bar.child(label("Завантаження…", 14., SUB))
    } else if let Some(error) = data.error {
        let (msg, text, cmd) = recovery(error, target);
        bar = bar
            .child(label(msg, 14., SUB).min_w_0())
            .child(pill("retry", text, false, cmd, cx).flex_none());
    } else if data.next.is_some() {
        bar = bar.child(
            pill(
                "more-results",
                "Показати ще",
                false,
                Cmd::LoadMore(target),
                cx,
            )
            .debug_selector(|| "more-results".into()),
        );
    } else if data.ids.is_empty() && matches!(target, Target::Top(_)) {
        bar = bar.child(label("Ще немає даних за цей період", 14., SUB))
    }
    at(y, 68.).child(bar)
}
fn picture(item: &Item, d: f32, remote: bool) -> Div {
    art_shape(&item.image, item.art, d, remote, item.kind == Kind::Artist)
}
impl Spot {
    pub(super) fn home(&mut self, width: f32, h: f32, window: &mut Window, cx: &mut Cx) -> Div {
        let p = &self.player;
        let order = &self.library_order;
        let cols = if width >= 890. {
            4
        } else if width >= 680. {
            3
        } else {
            2
        };
        let quick = order.len().min(cols * 2);
        let top = 24. + quick.div_ceil(cols) as f32 * 64. + 18.;
        let grid = Grid::new(width);
        let catalog = &p.catalog;
        let rank = &catalog.top[catalog.period];
        let stride = if p.prefs.settings.dense { 40. } else { 56. };
        let needs_login = self.live.as_ref().is_some_and(|l| !l.metadata_ready);
        let heights: [f32; 6] = std::array::from_fn(|r| {
            if needs_login && r < 3 {
                return if r == 0 {
                    if width < 610. { 152. } else { 113. }
                } else {
                    0.
                };
            }
            if (r == 3 && !p.recent.is_empty()) || !catalog.shelves[r].ids.is_empty() {
                grid.height
            } else {
                105.
            }
        });
        let rank_top = top + heights.iter().sum::<f32>();
        let header = rank_top + if width < 675. { 94. } else { 60. };
        let end = header
            + if self.rows.is_empty() {
                0.
            } else {
                51. + self.rows.len() as f32 * stride
            };
        self.motion[0].constrain(end + 91., h);
        let y = self.motion[0].y;
        let mut v = viewport(Pane::Main, h, cx)
            .child(at(-y, top + 125.).child(gradient(180., 0x304966ff, 0x121212ff)));
        let w = (width - 40.) / cols as f32;
        if y < top {
            for (i, &(page, _)) in order.iter().take(quick).enumerate() {
                let (title, cover) = library_art(p, page, 56., self.live.is_some());
                let title = title.to_owned();
                let slot = Slot::Shortcut(i);
                let amount = self.play_motion.amount(slot);
                v = v.child(
                    page_menu(
                        self.play_motion
                            .watch(clickable(("quick", i), Cmd::Go(page), cx), slot),
                        p,
                        page,
                        cx,
                    )
                    .debug_selector(|| format!("shortcut-{i}"))
                    .absolute()
                    .left(px(24. + (i % cols) as f32 * w))
                    .top(px(24. - y + (i / cols) as f32 * 64.))
                    .bg(rgba(0xffffff18))
                    .hover(|e| e.bg(rgba(0xffffff32)))
                    .h(px(56.))
                    .w(px(w - 8.))
                    .overflow_hidden()
                    .gap(px(10.))
                    .pr(px(10.))
                    .child(cover)
                    .child(
                        bold(title, 13., INK)
                            .flex_1()
                            .min_w_0()
                            .whitespace_normal()
                            .line_clamp(2),
                    )
                    .when(amount > 0., |s| {
                        s.child(card_play(slot, amount, page, None, p, cx))
                    }),
                );
            }
        }
        let mut pos = top - y;
        for (r, height) in heights.into_iter().enumerate() {
            if needs_login && r == 0 {
                let info = col()
                    .min_w_0()
                    .flex_1()
                    .gap(px(6.))
                    .child(bold("Зроблено для тебе", 22., INK))
                    .child(
                        label(
                            "Підключи librespot для міксів, нових релізів і текстів зі Spotify.",
                            14.,
                            SUB,
                        )
                        .whitespace_normal(),
                    );
                let link = pill(
                    "setup-session",
                    "Налаштувати",
                    true,
                    Cmd::Go(Page::Settings),
                    cx,
                );
                let body = if width < 610. {
                    col().items_start()
                } else {
                    row()
                };
                v = v.child(
                    at(pos, height - 19.).px(px(24.)).child(
                        body.size_full()
                            .gap(px(10.))
                            .px(px(18.))
                            .py(px(12.))
                            .rounded(px(9.))
                            .bg(rgba(0xffffff0e))
                            .child(info)
                            .child(link),
                    ),
                );
            } else if height > 0. && pos < h && pos + height > 0. {
                v = v.child(self.shelf(&grid, pos, r, &catalog.shelves[r], cx));
            }
            pos += height;
        }
        if pos < h {
            let mut tabs = row().gap(px(7.));
            for (n, (id, name)) in [
                ("weeks", "4 тижні"),
                ("months", "6 місяців"),
                ("year", "Рік"),
            ]
            .into_iter()
            .enumerate()
            {
                tabs = tabs.child(
                    pill(id, name, n == catalog.period, Cmd::Period(n), cx)
                        .debug_selector(|| format!("period-{n}")),
                );
            }
            let title = bold("Твої топтреки", 24., INK);
            v = v.child(
                at(pos, header - rank_top)
                    .px(px(24.))
                    .child(if width < 675. {
                        col().gap(px(12.)).child(title).child(tabs)
                    } else {
                        row().justify_between().child(title).child(tabs)
                    }),
            );
            if !self.rows.is_empty() {
                v = v.child(self.table(width, h, header - y, stride, window, cx));
            }
            v = v.child(more(rank, Target::Top(catalog.period), end - y, cx));
        }
        panel(width).child(v.child(thumb(&self.motion[0], h, Pane::Main, cx)))
    }
    fn shelf(&self, g: &Grid, y: f32, r: usize, data: &PageData, cx: &Cx) -> Div {
        let p = &self.player;
        let title = match r {
            6 => "Дискографія",
            7 => "Схожі виконавці",
            _ => catalog::HEADINGS[r],
        };
        let mut shelf = at(y, g.height);
        let recent = r == 3;
        let mut seen = std::collections::HashSet::new();
        let indices: Vec<_> = if recent {
            p.recent
                .iter()
                .enumerate()
                .filter_map(|(i, id)| seen.insert(id).then_some(i))
                .collect()
        } else {
            data.ids.clone()
        };
        let total = indices.len();
        let first = data.first.min(total.saturating_sub(g.columns));
        let mut head = row().px(px(24.)).w_full().h(px(36.)).gap(px(5.)).child(
            bold(
                title,
                if g.stride * (g.columns as f32) < 540. {
                    20.
                } else {
                    24.
                },
                INK,
            )
            .flex_1()
            .min_w_0(),
        );
        if recent {
            head = head.child(
                clickable("all-recent", Cmd::Go(Page::Recent), cx)
                    .child(bold("Показати все", 13., SUB).hover(|s| s.underline())),
            )
        }
        if first > 0 {
            head = head.child(
                button(
                    ("shelf-left", r),
                    "left",
                    17.,
                    INK,
                    Cmd::Slide(r, first.saturating_sub(g.columns)),
                    cx,
                )
                .rounded_full()
                .bg(rgb(LINE)),
            )
        }
        if first + g.columns < total {
            head = head.child(
                button(
                    ("shelf-right", r),
                    "right",
                    17.,
                    INK,
                    Cmd::Slide(r, (first + g.columns).min(total - g.columns)),
                    cx,
                )
                .rounded_full()
                .bg(rgb(LINE)),
            );
        } else if r < 6 && data.next.is_some() && !data.busy {
            head = head.child(button(
                ("load", r),
                "plus",
                17.,
                INK,
                Cmd::LoadMore(Target::Shelf(r)),
                cx,
            ));
        }
        shelf = shelf.child(head);
        if total == 0 {
            let info = if let Some(error) = data.error {
                let (msg, text, cmd) = recovery(error, Target::Shelf(r));
                row()
                    .gap(px(12.))
                    .child(label(msg, 14., SUB).min_w_0())
                    .child(
                        clickable(("retry-shelf", r), cmd, cx)
                            .flex_none()
                            .child(bold(text, 14., INK).hover(|s| s.underline())),
                    )
            } else {
                let msg = if data.busy {
                    "Завантаження…"
                } else {
                    match r {
                        3 => "Історія прослуховувань порожня",
                        4 => "У медіатеці ще немає подкастів",
                        _ => "Spotify поки не повернув добірок",
                    }
                };
                row().child(label(msg, 14., SUB))
            };
            return shelf.child(at(42., 42.).px(px(24.)).child(info));
        }
        for (pos, i) in indices.into_iter().skip(first).take(g.columns).enumerate() {
            let (page, index, cover, title, subtitle, cmd, playable) = if recent {
                let t = &p.tracks[p.recent[i]];
                (
                    Page::Recent,
                    Some(i),
                    track_art(t, g.d),
                    t.title.clone(),
                    t.artist.clone(),
                    Cmd::Reveal(Page::Recent, i),
                    true,
                )
            } else {
                let m = &p.catalog.entries[i].item;
                (
                    Page::Media(i),
                    None,
                    picture(m, g.d, self.live.is_some()),
                    m.name.clone(),
                    m.subtitle.clone(),
                    Cmd::Go(Page::Media(i)),
                    m.kind.context() || m.kind == Kind::Dj,
                )
            };
            let slot = Slot::Shelf(r, pos);
            let amount = self.play_motion.amount(slot);
            let card = action(("shelf-item", r * g.columns + pos), cmd, cx)
                .when(recent, |el| track_menu(el, p.recent[i], cx))
                .when(!recent, |el| page_menu(el, p, page, cx))
                .debug_selector(|| format!("card-{r}-{pos}"))
                .when(playable, |el| self.play_motion.watch(el, slot))
                .absolute()
                .top(px(36.))
                .left(px(12. + pos as f32 * g.stride))
                .w(px(g.stride))
                .flex_col()
                .items_start()
                .p(px(12.))
                .gap(px(5.))
                .child(
                    div()
                        .relative()
                        .size(px(g.d))
                        .mb(px(5.))
                        .child(cover)
                        .when(playable && amount > 0., |el| {
                            el.child(card_play(slot, amount, page, index, p, cx))
                        }),
                )
                .child(bold(title, 15., INK).w_full())
                .child(label(subtitle, 14., SUB).w_full());
            shelf = shelf.child(card)
        }
        shelf
    }
    pub(super) fn media(
        &mut self,
        n: usize,
        width: f32,
        h: f32,
        window: &mut Window,
        cx: &mut Cx,
    ) -> Div {
        let p = &self.player;
        let entry = &p.catalog.entries[n];
        let item = &entry.item;
        let detail = &entry.details;
        let artist = item.kind == Kind::Artist;
        let has_about = artist
            && (!detail.bio.is_empty()
                || !detail.gallery.is_empty()
                || detail.world_rank.is_some());
        let target = Target::Detail(n);
        let grid = Grid::new(width);
        let hero = if h < 460. {
            164.
        } else {
            (width * 0.33).clamp(210., 287.)
        };
        let banner = artist && !detail.banner.is_empty();
        let d = hero - 48.;
        let stride = if p.prefs.settings.dense { 40. } else { 56. };
        let header = hero + 85. + if artist { 37. } else { 0. };
        let end = header
            + if self.rows.is_empty() {
                0.
            } else {
                51. + self.rows.len() as f32 * stride
            };
        let empty = self.rows.is_empty() && !entry.data.busy && entry.data.error.is_none();
        let gap = if empty { 68. } else { 24. };
        let more_space =
            if entry.data.busy || entry.data.next.is_some() || entry.data.error.is_some() {
                68.
            } else {
                0.
            };
        let albums = if detail.albums.ids.is_empty() {
            0.
        } else {
            grid.height
        };
        let related = if detail.related.ids.is_empty() {
            0.
        } else {
            grid.height
        };
        self.motion[0].constrain(
            end + gap + more_space + albums + related + if has_about { 228. } else { 22. },
            h,
        );
        let y = self.motion[0].y;
        let mut v = viewport(Pane::Main, h, cx);
        if y < hero {
            let size = ((width - if banner { 0. } else { d } - 75.)
                / (item.name.chars().count().max(1) as f32 * 0.58))
                .clamp(23., (d * 0.43).min(86.));
            v = v.child(
                at(-y, hero)
                    .overflow_hidden()
                    .when(banner, |el| {
                        el.child(
                            img(ImageSource::Resource(Resource::Embedded(
                                format!("art/{}", detail.banner).into(),
                            )))
                            .absolute()
                            .inset_0()
                            .size_full()
                            .object_fit(ObjectFit::Cover),
                        )
                        .child(gradient(180., 0x00000012, 0x000000be))
                    })
                    .when(!banner, |el| {
                        el.child(gradient(
                            175.,
                            if artist { 0x40655fff } else { 0x484767ff },
                            0x151619ff,
                        ))
                    })
                    .child(
                        page_menu(row().id("media-header"), p, Page::Media(n), cx)
                            .relative()
                            .size_full()
                            .p(px(24.))
                            .items_end()
                            .gap(px(23.))
                            .when(!banner, |el| {
                                el.child(picture(item, d, self.live.is_some()).shadow_lg())
                            })
                            .child(
                                col()
                                    .min_w_0()
                                    .flex_1()
                                    .gap(px(7.))
                                    .child(
                                        row()
                                            .gap(px(10.))
                                            .child(bold(item.kind.title(), 13., INK))
                                            .when_some(detail.world_rank, |el, rank| {
                                                el.child(artist::rank_badge(rank))
                                            }),
                                    )
                                    .child(
                                        bold(item.name.clone(), size, INK)
                                            .whitespace_normal()
                                            .line_clamp(2),
                                    )
                                    .when(
                                        !item.subtitle.is_empty()
                                            && item.subtitle != item.kind.title(),
                                        |e| e.child(label(item.subtitle.clone(), 14., INK)),
                                    ),
                            ),
                    ),
            );
        }
        if y < header {
            let mut controls =
                row()
                    .h(px(84.))
                    .px(px(24.))
                    .gap(px(if width < 460. { 8. } else { 16. }));
            if item.kind.context() || !self.rows.is_empty() {
                controls =
                    controls.child(play("start", p.playing && p.source == self.page, true, cx));
            }
            if artist {
                let follow = match (detail.saving, detail.follow) {
                    (true, _) => "Збереження…",
                    (_, None) if entry.data.busy => "Завантаження…",
                    (_, None) => "Оновити доступ",
                    (_, Some(true)) => "Підписано",
                    _ => "Підписатися",
                };
                controls = controls
                    .child(
                        pill(
                            "follow",
                            follow,
                            false,
                            if detail.follow.is_none() && !entry.data.busy {
                                Cmd::Go(Page::Settings)
                            } else {
                                Cmd::SaveItem(n)
                            },
                            cx,
                        )
                        .debug_selector(|| "follow".into())
                        .border_1()
                        .border_color(rgb(0x727272)),
                    )
                    .when(has_about, |el| {
                        el.child(
                            clickable("artist-bio", Cmd::About(n), cx)
                                .debug_selector(|| "artist-bio".into())
                                .child(bold("Про виконавця", 14., INK).hover(|e| e.underline())),
                        )
                    });
                v = v.child(at(hero + 85. - y, 37.).px(px(24.)).child(bold(
                    "Популярні треки",
                    23.,
                    INK,
                )));
            }
            if let Some(saved) = p.playlist_saved(n) {
                controls = controls.child(playlist_button(n, saved, detail.saving, cx));
            }
            let link = Link::Page(Page::Media(n));
            if link.available(p) {
                controls = controls.child(share_button("share-media", link, cx));
            }
            v = v.child(at(hero - y, 84.).child(controls));
        }
        if !self.rows.is_empty() && header - y < h && end > y {
            v = v.child(self.table(width, h, header - y, stride, window, cx));
        }

        if empty {
            let needs_session = artist && self.live.as_ref().is_some_and(|l| !l.metadata_ready);
            v = v.child(
                at(end - y + 6., 42.).px(px(24.)).child(
                    row()
                        .gap(px(14.))
                        .child(label(
                            if needs_session {
                                "Підключи librespot для треків і біографії"
                            } else {
                                "Spotify не повернув треків"
                            },
                            14.,
                            SUB,
                        ))
                        .when(needs_session, |el| {
                            el.child(pill(
                                "setup-artist",
                                "Налаштування",
                                false,
                                Cmd::Go(Page::Settings),
                                cx,
                            ))
                        }),
                ),
            );
        }
        let mut pos = end - y + gap;
        if albums > 0. {
            if pos < h && pos + albums > 0. {
                v = v.child(self.shelf(&grid, pos, 6, &detail.albums, cx))
            }
            pos += albums;
        }
        if more_space > 0. {
            v = v.child(more(&entry.data, target, pos, cx));
            pos += more_space;
        }
        if related > 0. {
            if pos < h && pos + related > 0. {
                v = v.child(self.shelf(&grid, pos, 7, &detail.related, cx))
            }
            pos += related;
        }
        if has_about && pos < h {
            let bio = if detail.bio.is_empty() {
                "Переглянути фотографії"
            } else {
                &detail.bio
            };
            v = v.child(
                at(pos, 196.)
                    .px(px(24.))
                    .child(bold("Про виконавця", 23., INK))
                    .child(
                        action("about", Cmd::About(n), cx)
                            .mt(px(12.))
                            .w_full()
                            .p(px(17.))
                            .bg(rgb(0x202020))
                            .gap(px(18.))
                            .child(if let Some(url) = detail.gallery.first() {
                                artwork(url, 0, 100., true)
                            } else {
                                picture(item, 100., self.live.is_some())
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(15.))
                                    .line_height(px(22.))
                                    .line_clamp(4)
                                    .text_color(rgb(INK))
                                    .child(artist::biography(bio, INK)),
                            ),
                    ),
            );
        }
        panel(width).child(v.child(thumb(&self.motion[0], h, Pane::Main, cx)))
    }
}
