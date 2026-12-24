use super::*;
use crate::release::{Group, Release};
use catalog::{LoadError, PageData};

pub(super) struct Grid {
    pub(super) columns: usize,
    pub(super) stride: f32,
    pub(super) d: f32,
    pub(super) height: f32,
}
impl Grid {
    pub(super) fn new(width: f32) -> Self {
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
        bar = bar.child(skeleton::block(6.).w(px(144.)).h(px(15.)))
    } else if let Some(error) = data.error {
        let (msg, text, cmd) = recovery(error, target);
        bar = bar.child(label(msg, 14., SUB).min_w_0()).child(
            pill(
                if matches!(target, Target::Detail(_)) {
                    "retry-detail"
                } else {
                    "retry"
                },
                text,
                false,
                cmd,
                cx,
            )
            .flex_none(),
        );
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
pub(super) fn picture(item: &Item, d: f32, remote: bool) -> Div {
    art_shape(&item.image, item.art, d, remote, item.kind == Kind::Artist)
}
fn release_summary(n: usize, release: &Release, total: u64, complete: bool, cx: &Cx) -> Div {
    let mut artists = row().min_w_0().overflow_hidden();
    for (i, (id, name)) in release.artists.iter().enumerate() {
        if i > 0 {
            artists = artists.child(label(", ", 14., INK).flex_none());
        }
        let name = bold(name.clone(), 14., INK);
        artists = if account::valid(id) {
            artists.child(
                clickable(("album-artist", i), Cmd::AlbumArtist(n, i), cx)
                    .min_w_0()
                    .child(name.hover_underline(None)),
            )
        } else {
            artists.child(name)
        };
    }
    let mut facts = vec![release.date_text()];
    if release.total > 0 {
        facts.push(count(release.total));
    }
    if complete && total > 0 {
        facts.push(if total >= 3600 {
            format!("{} год {} хв", total / 3600, total / 60 % 60)
        } else {
            format!("{} хв {} с", total / 60, total % 60)
        });
    }
    facts.retain(|v| !v.is_empty());
    col()
        .gap(px(4.))
        .when(!release.artists.is_empty(), |el| el.child(artists))
        .child(label(facts.join("  •  "), 14., INK).debug_selector(|| "album-facts".into()))
}

// The page uses absolute scroll offsets. Measure long rights notices at the
// actual column width so the last wrapped line is always reachable.
fn credits(release: &Release, width: f32, window: &Window) -> (Div, f32) {
    let mut block = col()
        .px(px(26.))
        .gap(px(4.))
        .debug_selector(|| "album-credits".into());
    let mut height = 0.;
    let wrap = px(width - 52.);
    for text in release
        .rights
        .iter()
        .chain(std::iter::once(&release.label))
        .filter(|v| !v.is_empty())
    {
        let run = window.text_style().to_run(text.len());
        let lines = window
            .text_system()
            .shape_text(text.clone().into(), px(13.), &[run], Some(wrap), None)
            .map(|lines| {
                lines
                    .iter()
                    .map(|line| 1 + line.wrap_boundaries().len())
                    .sum::<usize>()
            })
            .unwrap_or(1);
        height += 4. + lines as f32 * 18.;
        block = block.child(
            div()
                .text_size(px(13.))
                .line_height(px(18.))
                .text_color(rgb(SUB))
                .whitespace_normal()
                .flex_none()
                .child(text.clone()),
        );
    }
    (block, height)
}

impl Spot {
    fn track_height(&self, stride: f32) -> f32 {
        match self.table_len() {
            0 => 0.,
            count => 51. + count as f32 * stride,
        }
    }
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
        let quick = if self.library_pending() {
            cols * 2
        } else {
            order.len().min(cols * 2)
        };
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
            if (r == 3
                && (!p.recent.is_empty() || self.live.as_ref().is_some_and(|l| l.loading_recent)))
                || catalog.shelves[r].busy
                || !catalog.shelves[r].ids.is_empty()
            {
                grid.height
            } else {
                105.
            }
        });
        let rank_top = top + heights.iter().sum::<f32>();
        let header = rank_top + if width < 675. { 94. } else { 60. };
        let end = header + self.track_height(stride);
        self.motion[0].constrain(end + 91., h);
        let y = self.motion[0].y;
        let mut v = viewport(Pane::Main, h, cx)
            .child(at(-y, top + 125.).child(gradient(180., 0x304966ff, 0x121212ff)));
        let w = (width - 40.) / cols as f32;
        if y < top {
            for i in order.len()..quick {
                v = v.child(
                    row()
                        .absolute()
                        .left(px(24. + (i % cols) as f32 * w))
                        .top(px(24. - y + (i / cols) as f32 * 64.))
                        .h(px(56.))
                        .w(px(w - 8.))
                        .rounded(px(6.))
                        .bg(rgba(0xffffff0d))
                        .gap(px(10.))
                        .child(skeleton::block(6.).size(px(56.)))
                        .child(skeleton::line(0.5, 13.)),
                );
            }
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
                            .line_clamp(2)
                            .hover_underline(None),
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
            if !self.rows.is_empty() || rank.busy {
                v = v.child(self.table(width, h, header - y, stride, window, cx));
            }
            if !rank.busy || !self.rows.is_empty() {
                v = v.child(more(rank, Target::Top(catalog.period), end - y, cx));
            }
        }
        panel(width).child(v.child(thumb(&self.motion[0], h, Pane::Main, cx)))
    }
    pub(super) fn shelf(&self, g: &Grid, y: f32, r: usize, data: &PageData, cx: &Cx) -> Div {
        let p = &self.player;
        let title = match r {
            6 => "Дискографія",
            7 => "Схожі виконавці",
            _ => catalog::HEADINGS[r],
        };
        let tabs = r == 6;
        let card_top = if tabs { 82. } else { 36. };
        let mut shelf = at(y, g.height + card_top - 36.);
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
                    .child(bold("Показати все", 13., SUB).hover_underline(None)),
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
        if tabs && let Page::Media(n) = self.page {
            let group = p.catalog.entries[n].details.group;
            let mut filters = row().gap(px(7.)).h_full();
            for (id, name, tab) in [
                ("releases-all", "Усі", Group::All),
                ("releases-albums", "Альбоми", Group::Albums),
                ("releases-singles", "Сингли й EP", Group::Singles),
            ] {
                filters = filters.child(
                    pill(id, name, tab == group, Cmd::Discography(tab), cx)
                        .debug_selector(move || id.into()),
                );
            }
            shelf = shelf.child(at(42., 34.).px(px(24.)).child(filters));
            if total == 0 && !data.busy {
                if data.error.is_none() {
                    shelf = shelf.child(at(96., 32.).px(px(24.)).child(label(
                        "У цій категорії немає релізів",
                        14.,
                        SUB,
                    )));
                }
                return shelf;
            }
        }
        if total == 0
            && (data.busy || recent && self.live.as_ref().is_some_and(|l| l.loading_recent))
        {
            for pos in 0..g.columns {
                shelf = shelf.child(
                    skeleton::card(g.d, r == 5 || r == 7)
                        .debug_selector(move || format!("loading-card-{r}-{pos}"))
                        .absolute()
                        .top(px(card_top + 12.))
                        .left(px(24. + pos as f32 * g.stride)),
                );
            }
            return shelf;
        }
        if total == 0 {
            let info = if let Some(error) = data.error {
                let (msg, text, cmd) = recovery(error, Target::Shelf(r));
                row()
                    .gap(px(12.))
                    .child(label(msg, 14., SUB).min_w_0())
                    .child(
                        clickable(("retry-shelf", r), cmd, cx)
                            .flex_none()
                            .child(bold(text, 14., INK).hover_underline(None)),
                    )
            } else {
                let msg = match r {
                    3 => "Історія прослуховувань порожня",
                    4 => "У медіатеці ще немає подкастів",
                    _ => "Spotify поки не повернув добірок",
                };
                row().child(label(msg, 14., SUB))
            };
            return shelf.child(at(42., 42.).px(px(24.)).child(info));
        }
        for (pos, i) in indices.into_iter().skip(first).take(g.columns).enumerate() {
            shelf = shelf.child(
                self.shelf_card(g, r, pos, i, cx)
                    .absolute()
                    .top(px(card_top))
                    .left(px(12. + pos as f32 * g.stride)),
            );
        }
        shelf
    }
    pub(super) fn shelf_card(
        &self,
        g: &Grid,
        r: usize,
        pos: usize,
        i: usize,
        cx: &Cx,
    ) -> Stateful<Div> {
        let p = &self.player;
        let recent = r == 3;
        let tabs = r == 6;
        let slot = Slot::Shelf(r, pos);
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
                if tabs {
                    p.catalog.entries[i]
                        .details
                        .release
                        .as_deref()
                        .map(Release::caption)
                        .unwrap_or_else(|| m.subtitle.clone())
                } else if m.kind == Kind::Audiobook {
                    format!("Відкрити в Spotify • {}", m.subtitle)
                } else {
                    m.subtitle.clone()
                },
                Cmd::Go(Page::Media(i)),
                m.kind.context() || m.kind == Kind::Dj || (r >= 8 && m.kind == Kind::Artist),
            )
        };

        let amount = self.play_motion.amount(slot);
        action(("shelf-item", r * 1000 + pos), cmd, cx)
            .when(recent, |el| track_menu(el, p.recent[i], cx))
            .when(!recent, |el| page_menu(el, p, page, cx))
            .debug_selector(|| format!("card-{r}-{pos}"))
            .when(playable, |el| self.play_motion.watch(el, slot))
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
            .child(bold(title, 15., INK).w_full().hover_underline(None))
            .child(
                label(subtitle.replace(['\r', '\n'], " "), 14., SUB)
                    .w_full()
                    .hover_underline(None),
            )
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
        let release = detail.release.as_deref();
        let discography = &detail.discography[detail.group as usize];
        let all = &detail.discography[Group::All as usize];
        let show_discography = artist && (!all.ids.is_empty() || all.busy || all.error.is_some());
        let (page, target) = if show_discography {
            (discography, Target::Releases(n, detail.group))
        } else {
            (&entry.data, Target::Detail(n))
        };
        let has_about = artist
            && (!detail.bio.is_empty()
                || !detail.gallery.is_empty()
                || detail.world_rank.is_some());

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
        let end = header + self.track_height(stride);
        let empty = self.rows.is_empty() && !entry.data.busy && entry.data.error.is_none();
        let artist_status = show_discography
            && ((entry.data.busy && !self.rows.is_empty()) || entry.data.error.is_some());
        let gap = if empty || artist_status { 68. } else { 24. };
        let more_space =
            if (page.busy && !page.ids.is_empty()) || page.next.is_some() || page.error.is_some() {
                68.
            } else {
                0.
            };
        let albums = if !show_discography {
            0.
        } else if discography.ids.is_empty() && !page.busy {
            if page.error.is_some() { 82. } else { 140. }
        } else {
            grid.height + 46.
        };
        let (notices, notices_h) = release
            .filter(|_| entry.data.next.is_none())
            .map(|r| credits(r, width, window))
            .unwrap_or_else(|| (div(), 0.));
        let related = if detail.related.ids.is_empty() {
            0.
        } else {
            grid.height
        };
        self.motion[0].constrain(
            end + gap
                + more_space
                + notices_h
                + albums
                + related
                + if has_about { 228. } else { 22. },
            h,
        );
        let y = self.motion[0].y;
        let mut v = viewport(Pane::Main, h, cx);
        let tinted = matches!(item.kind, Kind::Playlist | Kind::Album | Kind::Radio);
        if tinted && y < hero + 83. {
            let tone = cover_tone(&item.image, item.art, self.live.is_some(), window, cx)
                .unwrap_or(0x484767ff);
            v = v.child(at(-y, hero).child(glow(tone, hero)));
        }
        if y < hero {
            let title_width = width - 48. - if banner { 0. } else { d + 23. };
            // Leave room for the type, gaps, artist links and release facts
            // even in the compact header on short windows.
            let max_size = (d * 0.43).min(86.).min((d - 76.) / 1.2);
            v = v.child(
                at(-y, hero)
                    .overflow_hidden()
                    .when(banner, |el| {
                        el.child(
                            img(original_art(&detail.banner))
                                .id("artist-banner")
                                .with_loading(|| skeleton::block(0.).size_full().into_any_element())
                                .absolute()
                                .inset_0()
                                .size_full()
                                .object_fit(ObjectFit::Cover),
                        )
                        .child(gradient(180., 0x00000012, 0x000000be))
                    })
                    .when(!banner && !tinted, |el| {
                        el.child(gradient(
                            175.,
                            if artist { 0x40655fff } else { 0x484767ff },
                            0x151619ff,
                        ))
                    })
                    .child(
                        page_menu(row().id("media-header"), p, Page::Media(n), cx)
                            .debug_selector(|| "media-header".into())
                            .relative()
                            .size_full()
                            .p(px(24.))
                            .items_end()
                            .gap(px(23.))
                            .when(!banner, |el| {
                                if entry.data.busy && item.image.is_empty() {
                                    el.child(
                                        skeleton::block(if artist { d / 2. } else { 6. })
                                            .size(px(d)),
                                    )
                                } else {
                                    el.child(picture(item, d, self.live.is_some()).shadow_lg())
                                }
                            })
                            .child(
                                col()
                                    .min_w_0()
                                    .flex_1()
                                    .gap(px(7.))
                                    .child(
                                        row()
                                            .gap(px(10.))
                                            .child(
                                                bold(
                                                    release.map_or(item.kind.title(), |r| {
                                                        r.format.title()
                                                    }),
                                                    13.,
                                                    INK,
                                                )
                                                .debug_selector(|| "media-kind".into()),
                                            )
                                            .when_some(detail.world_rank, |el, rank| {
                                                el.child(artist::rank_badge(rank))
                                            }),
                                    )
                                    .child(page_heading(&item.name, title_width, max_size, window))
                                    .children(self.description_link(title_width, window, cx))
                                    .when(
                                        entry.data.busy
                                            && release.is_none()
                                            && (item.subtitle.is_empty()
                                                || item.subtitle == item.kind.title()),
                                        |s| s.child(skeleton::line(0.47, 13.)),
                                    )
                                    .when(
                                        release.is_none()
                                            && self.playlist_description(self.page).is_none()
                                            && !item.subtitle.is_empty()
                                            && item.subtitle != item.kind.title(),
                                        |e| e.child(label(item.subtitle.clone(), 14., INK)),
                                    )
                                    .when_some(release, |e, r| {
                                        e.child(release_summary(
                                            n,
                                            r,
                                            self.total,
                                            entry.data.next.is_none()
                                                && (r.total == 0 || r.total == self.rows.len()),
                                            cx,
                                        ))
                                    }),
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
                    (_, None) => "Оновити доступ",
                    (_, Some(true)) => "Підписано",
                    _ => "Підписатися",
                };
                let pending = detail.follow.is_none() && entry.data.busy && !detail.saving;
                controls = controls
                    .when(pending, |s| {
                        s.child(skeleton::block(16.).w(px(116.)).h(px(32.)))
                    })
                    .when(!pending, |s| {
                        s.child(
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
                    })
                    .when(has_about, |el| {
                        el.child(
                            clickable("artist-bio", Cmd::ShowBioCard, cx)
                                .debug_selector(|| "artist-bio".into())
                                .child(bold("Про виконавця", 14., INK).hover_underline(None)),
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
                controls = controls.child(share_button("share-media", link, SUB, cx));
            }
            v = v.child(at(hero - y, 84.).child(controls));
        }
        if (!self.rows.is_empty() || entry.data.busy) && header - y < h && end > y {
            v = v.child(self.table(width, h, header - y, stride, window, cx));
        }

        if artist_status {
            v = v.child(more(&entry.data, Target::Detail(n), end - y, cx));
        } else if empty {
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
                v = v.child(self.shelf(&grid, pos, 6, discography, cx))
            }
            pos += albums;
        }
        if more_space > 0. {
            v = v.child(more(page, target, pos, cx));
            pos += more_space;
        }
        if notices_h > 0. && pos < h {
            v = v.child(at(pos, notices_h).child(notices));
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
                            .debug_selector(|| "artist-card".into())
                            .mt(px(12.))
                            .w_full()
                            .h(px(134.))
                            .overflow_hidden()
                            .p(px(17.))
                            .bg(rgb(0x202020))
                            .gap(px(18.))
                            .child(if let Some(url) = detail.gallery.first() {
                                artwork(url, 0, 100., true)
                            } else {
                                picture(item, 100., self.live.is_some())
                            })
                            .child(
                                artist::bio_preview(bio, 15., 22., INK)
                                    .debug_selector(|| "artist-preview".into())
                                    .flex_1()
                                    .min_w_0(),
                            ),
                    ),
            );
        }
        panel(width).child(v.child(thumb(&self.motion[0], h, Pane::Main, cx)))
    }
}
