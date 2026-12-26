use super::*;
use crate::release::{Group, Release};
use catalog::{ArtistTab, LoadError, PageData};

fn has_artist_tabs(detail: &catalog::Details) -> bool {
    detail
        .artist_pages
        .iter()
        .filter(|page| !page.ids.is_empty())
        .count()
        > 1
}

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
pub(super) fn recovery(error: LoadError, target: Target) -> (&'static str, &'static str, Cmd) {
    match error {
        LoadError::Access => (tr::more_access(), tr::settings(), Cmd::Go(Page::Settings)),
        LoadError::RateLimit => (tr::request_limit(), tr::retry(), Cmd::LoadMore(target)),
        LoadError::Unavailable => (tr::load_failed(), tr::retry(), Cmd::LoadMore(target)),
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
                tr::show_more(),
                false,
                Cmd::LoadMore(target),
                cx,
            )
            .debug_selector(|| "more-results".into()),
        );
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
            tr::hours_minutes(total / 3600, total / 60 % 60)
        } else {
            tr::minutes_seconds(total / 60, total % 60)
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
    pub(crate) fn toggle_popular(&mut self) {
        let Page::Media(n) = self.page else { return };
        let entry = &mut self.player.catalog.entries[n];
        if entry.item.kind != Kind::Artist || self.rows.len() <= POPULAR_PREVIEW {
            return;
        }
        entry.details.popular_expanded ^= true;
        if !entry.details.popular_expanded {
            self.selected = self.selected.filter(|i| *i < POPULAR_PREVIEW);
            // Keep the toggle in view when collapsing near the bottom of the list.
            let stride = if self.player.prefs.settings.dense {
                40.
            } else {
                56.
            };
            let motion = &mut self.motion[Pane::Main as usize];
            motion.jump(motion.y - (self.rows.len() - POPULAR_PREVIEW) as f32 * stride);
        }
    }

    pub(super) fn shelf(
        &self,
        g: &Grid,
        y: f32,
        r: usize,
        data: &PageData,
        h: f32,
        cx: &mut Cx,
    ) -> Div {
        let p = &self.player;
        let artist_tabs = (7..=9).contains(&r)
            && matches!(self.page, Page::Media(n) if has_artist_tabs(&p.catalog.entries[n].details));
        let title: &str = match r {
            6 => tr::discography(),
            7..=9 if artist_tabs => tr::explore_artist(),
            7..=9 => ArtistTab::ALL[r - 7].title(),
            10.. => &p.catalog.sections[r - 10].0,
            3 => tr::recently_played(),
            _ => unreachable!("unknown shelf"),
        };
        let tabs = r == 6;
        let card_top = if tabs || artist_tabs { 82. } else { 36. };
        let mut shelf = at(y, g.height + card_top - 36.);
        let recent = r == 3;
        let mut seen = std::collections::HashSet::new();
        let indices: Cow<'_, [Id]> = if recent {
            p.recent
                .iter()
                .enumerate()
                .filter_map(|(i, id)| seen.insert(id).then_some(i))
                .collect()
        } else if self.page == Page::Home && r >= 10 && self.home_filter != HomeFilter::All {
            self.home_cards(data).collect()
        } else {
            Cow::Borrowed(&data.ids)
        };
        let total = indices.len();
        let expanded = self.page == Page::Home && self.expanded_shelf == Some(r);
        let strip = (!expanded)
            .then(|| strip::CardStrip::new(data.strip.get_or_init(Default::default), g, r, total));
        let target = match (r, self.page) {
            (10.., Page::Home) => data
                .section_id
                .map(|id| Target::Section(r - 10, id, crate::i18n::current())),
            (6, Page::Media(n)) => Some(Target::Releases(n, p.catalog.entries[n].details.group)),
            _ => None,
        };
        let near_end = strip.as_ref().map_or_else(
            || y + total.div_ceil(g.columns) as f32 * (g.height - 44.) <= h + g.height,
            strip::CardStrip::near_end,
        );
        if let (Some(target), Some(offset)) = (target, data.next)
            && near_end
            && total > 0
            && !data.busy
            && !data.stalled
            && data.error.is_none()
            && self.live.is_some()
        {
            let weak = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = weak.update(cx, |s, cx| {
                    s.prefetch_catalog(target, offset, cx);
                });
            });
        }
        let mut head = row().px(px(24.)).w_full().h(px(36.)).gap(px(5.)).child(
            bold(
                title.to_owned(),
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
        let all_label = if g.stride * (g.columns as f32) < 420. {
            tr::all()
        } else {
            tr::show_all()
        };
        if recent {
            head = head.child(
                clickable("all-recent", Cmd::Go(Page::Recent), cx)
                    .child(bold(all_label, 13., SUB).hover_underline(None)),
            )
        } else if self.page == Page::Home && (expanded || total > g.columns) {
            head = head.child(
                clickable(("all-shelf", r), Cmd::ExpandShelf(r), cx)
                    .debug_selector(|| format!("all-shelf-{r}"))
                    .child(
                        bold(if expanded { tr::collapse() } else { all_label }, 13., SUB)
                            .hover_underline(None),
                    ),
            );
        }
        if let Some(strip) = &strip {
            head = strip.controls(head, cx);
            if total > g.columns {
                shelf = shelf.child(strip.gestures(cx));
            }
        }
        if total > 0 && data.next.is_some() {
            if data.busy {
                head = head.child(skeleton::block(12.).size(px(24.)));
            } else if data.stalled
                && let Some(target) = target
            {
                head = head.child(
                    clickable(("continue-shelf", r), Cmd::LoadMore(target), cx)
                        .child(bold(tr::more(), 13., SUB).hover_underline(None)),
                );
            } else if let (Some(error), Some(target)) = (data.error, target) {
                let (_, text, cmd) = recovery(error, target);
                head = head.child(
                    clickable(("retry-shelf", r), cmd, cx)
                        .child(bold(text, 13., SUB).hover_underline(None)),
                );
            }
        }
        shelf = shelf.child(head);
        if artist_tabs && let Page::Media(n) = self.page {
            let detail = &p.catalog.entries[n].details;
            let mut filters = row().gap(px(6.)).h_full().w_full();
            for tab in ArtistTab::ALL {
                if detail.artist_pages[tab as usize].ids.is_empty() {
                    continue;
                }
                filters = filters.child(
                    pill(
                        ("artist-tab", tab as usize),
                        tab.title(),
                        detail.artist_tab == tab,
                        Cmd::ArtistTab(tab),
                        cx,
                    )
                    .px(px(if g.stride * (g.columns as f32) < 460. {
                        8.
                    } else {
                        13.
                    }))
                    .debug_selector(move || format!("artist-tab-{tab:?}")),
                );
            }
            shelf = shelf.child(at(42., 34.).px(px(24.)).child(filters));
        }
        if tabs && let Page::Media(n) = self.page {
            let group = p.catalog.entries[n].details.group;
            let mut filters = row().gap(px(7.)).h_full();
            for (id, name, tab) in [
                ("releases-all", tr::all_releases(), Group::All),
                ("releases-albums", tr::albums(), Group::Albums),
                ("releases-singles", tr::singles(), Group::Singles),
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
                        tr::no_releases(),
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
                    skeleton::card(g.d, r == 8)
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
                let (msg, text, cmd) = recovery(
                    error,
                    target.unwrap_or(Target::Home(crate::i18n::current())),
                );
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
                    3 => tr::empty_history(),
                    _ => tr::no_collections(),
                };
                row().child(label(msg, 14., SUB))
            };
            return shelf.child(at(42., 42.).px(px(24.)).child(info));
        }
        if let Some(strip) = strip {
            return shelf.child(strip.cards(self, &indices, card_top, cx));
        }
        let stride = g.height - 44.;
        let rows = scroll::visible(y + card_top, h, stride, total.div_ceil(g.columns));
        for (pos, &id) in indices
            .iter()
            .enumerate()
            .take(rows.end * g.columns)
            .skip(rows.start * g.columns)
        {
            let top = card_top + (pos / g.columns) as f32 * stride;
            shelf = shelf.child(
                self.shelf_card(g, r, pos, id, cx)
                    .absolute()
                    .top(px(top))
                    .left(px(12. + (pos % g.columns) as f32 * g.stride)),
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
                        .unwrap_or_else(|| m.subtitle_text())
                } else if m.kind == Kind::Audiobook {
                    tr::spotify_link(&m.subtitle)
                } else {
                    m.subtitle_text()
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
        if item.kind == Kind::Playlist {
            return self.playlist_page(n, width, h, window, cx);
        }
        let artist = item.kind == Kind::Artist;
        let verified = artist && detail.verified;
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
        let count = self.table_len();
        let column_header = if artist || count == 0 { 0. } else { 51. };
        let tracks_end = header + column_header + count as f32 * stride;
        let expandable = artist && self.rows.len() > POPULAR_PREVIEW;
        let end = tracks_end + if expandable { 44. } else { 0. };
        let empty = self.rows.is_empty() && !entry.data.busy && entry.data.error.is_none();
        let artist_status = show_discography
            && ((entry.data.busy && !self.rows.is_empty()) || entry.data.error.is_some());
        let gap = if empty || artist_status { 68. } else { 24. };
        let more_space = if (!show_discography
            && ((page.busy && !page.ids.is_empty()) || page.next.is_some() || page.error.is_some()))
            || (show_discography && page.error.is_some() && page.ids.is_empty())
        {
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
        let artist_page = &detail.artist_pages[detail.artist_tab as usize];
        let related = if artist_page.ids.is_empty() {
            0.
        } else if has_artist_tabs(detail) {
            grid.height + 46.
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
                                            .gap(px(7.))
                                            .when(verified, |el| {
                                                el.child(artist::verified_badge(
                                                    "profile-verified",
                                                    21.,
                                                    0x4cb3ff,
                                                ))
                                            })
                                            .child(
                                                bold(
                                                    if verified {
                                                        tr::verified_artist()
                                                    } else {
                                                        release.map_or(item.kind.title(), |r| {
                                                            r.format.title()
                                                        })
                                                    },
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
                                            && !item.has_subtitle(),
                                        |s| s.child(skeleton::line(0.47, 13.)),
                                    )
                                    .when(
                                        release.is_none()
                                            && self.playlist_description(self.page).is_none()
                                            && item.has_subtitle(),
                                        |e| e.child(label(item.subtitle_text(), 14., INK)),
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
                    (true, _) => tr::saving(),
                    (_, None) => tr::renew(),
                    (_, Some(true)) => tr::following(),
                    _ => tr::follow(),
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
                                .child(bold(tr::about_artist(), 14., INK).hover_underline(None)),
                        )
                    });
                v = v.child(at(hero + 85. - y, 37.).px(px(24.)).child(
                    bold(tr::popular(), 23., INK).debug_selector(|| "popular-heading".into()),
                ));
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
        if count > 0 && header - y < h && tracks_end > y {
            v = v.child(self.table(width, h, header - y, stride, window, cx));
        }
        if expandable && tracks_end - y < h && end > y {
            let text = if detail.popular_expanded {
                tr::see_less()
            } else {
                tr::see_more()
            };
            v = v.child(
                at(tracks_end - y, 44.).px(px(24.)).child(
                    row().h_full().child(
                        clickable("popular-toggle", Cmd::TogglePopular, cx)
                            .debug_selector(|| "popular-toggle".into())
                            .h_full()
                            .px(px(8.))
                            .child(bold(text, 13., SUB).hover_underline(Some(INK))),
                    ),
                ),
            );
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
                                tr::artist_requires_session()
                            } else {
                                tr::no_spotify_tracks()
                            },
                            14.,
                            SUB,
                        ))
                        .when(needs_session, |el| {
                            el.child(pill(
                                "setup-artist",
                                tr::settings(),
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
                v = v.child(self.shelf(&grid, pos, 6, discography, h, cx))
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
                v = v.child(self.shelf(
                    &grid,
                    pos,
                    7 + detail.artist_tab as usize,
                    artist_page,
                    h,
                    cx,
                ))
            }
            pos += related;
        }
        if has_about && pos < h {
            let bio = if detail.bio.is_empty() {
                tr::photos()
            } else {
                &detail.bio
            };
            v = v.child(
                at(pos, 196.)
                    .px(px(24.))
                    .child(bold(tr::about_artist(), 23., INK))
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
