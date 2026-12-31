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
    pub(super) inset: f32,
    pub(super) width: f32,
}
impl Grid {
    fn card_grid_height(&self, count: usize) -> f32 {
        self.height + count.div_ceil(self.columns).saturating_sub(1) as f32 * (self.height - 44.)
    }

    pub(super) fn shelf_height(&self, count: usize, data: &PageData) -> f32 {
        self.card_grid_height(count) + if data.next.is_some() { 68. } else { 0. }
    }

    pub(super) fn fit(width: f32, inset: f32) -> Self {
        Self::even(width, inset, 162., 132.)
    }

    pub(super) fn search(width: f32) -> Self {
        Self::even(width, content_inset(width) + 12., 184., 144.)
    }

    fn even(width: f32, inset: f32, min_stride: f32, extra: f32) -> Self {
        let room = width - 2. * (inset - 12.);
        let columns = ((room / min_stride) as usize).max(2);
        let stride = room / columns as f32;
        let d = stride - 24.;
        Self {
            columns,
            stride,
            d,
            height: d + extra,
            inset,
            width,
        }
    }

    pub(super) fn home(width: f32, inset: f32, expanded: bool) -> Self {
        if expanded {
            return Self::even(width, inset, 162., 148.);
        }
        Self::strip(width, inset, 178., 148.)
    }

    pub(super) fn search_playlists(width: f32) -> Self {
        Self::strip(width, content_inset(width) + 12., 134., 136.)
    }

    // Keep a constant cover size and let the next card peek into view.
    fn strip(width: f32, inset: f32, max_stride: f32, extra: f32) -> Self {
        let room = width - 2. * (inset - 12.);
        let stride = (room / 2.).min(max_stride);
        let d = stride - 24.;
        Self {
            columns: (room / stride).floor() as usize,
            stride,
            d,
            height: d + extra,
            inset,
            width,
        }
    }
}
pub(super) fn recovery(error: LoadError, target: Target) -> (&'static str, &'static str, Cmd) {
    match error {
        LoadError::Access => (
            tr::more_access(),
            tr::settings(),
            Cmd::SettingsTab(SettingsTab::Connections),
        ),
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
// Spotify renders the mix name into these personalized covers.
pub(super) fn has_mix_cover(item: &Item) -> bool {
    item.kind == Kind::Playlist && item.image.starts_with("https://pickasso.spotifycdn.com/")
}

pub(super) fn picture(item: &Item, d: f32, remote: bool) -> Div {
    if item.kind == Kind::Profile {
        return profile_photo(&item.name, &item.image, d);
    }
    if item.uri == catalog::EPISODES_URI {
        return row()
            .size(px(d))
            .flex_none()
            .justify_center()
            .rounded(px(5.))
            .bg(rgb(0x07503e))
            .child(icon("saved", d * 0.44, 0x7ae2bb));
    }
    art_shape(
        &item.image,
        item.art,
        d,
        remote,
        item.kind == Kind::Artist,
        has_mix_cover(item).then_some(item.name.as_str()),
    )
}
fn release_summary(
    n: usize,
    release: &Release,
    width: f32,
    spot: &Spot,
    window: &Window,
    cx: &Cx,
) -> Div {
    let catalog = &spot.player.catalog;
    let mut artists = row().min_w_0().overflow_hidden();
    let mut artist_width = 0.;
    for (i, (id, name)) in release.artists.iter().enumerate() {
        let linked = account::valid(id) && !catalog::various_artists(id, name);
        if i > 0 {
            artists = artists.child(label(", ", 14., INK).flex_none());
            artist_width += 8.;
        } else if linked
            && let Some(entry) = catalog.entries.iter().find(|e| {
                e.item.uri.strip_prefix("spotify:artist:") == Some(id.as_str())
                    && !e.item.image.is_empty()
            })
        {
            artists = artists.child(
                clickable("release-artist-avatar", Cmd::AlbumArtist(n, i), cx)
                    .mr(px(5.))
                    .child(picture(&entry.item, 24., true)),
            );
            artist_width += 29.;
        }
        artist_width += text_width(name, 14., window) * 1.1;
        let name = bold(name.clone(), 14., INK);
        artists = if linked {
            artists.child(
                clickable(("album-artist", i), Cmd::AlbumArtist(n, i), cx)
                    .min_w_0()
                    .debug_selector(move || format!("album-artist-{i}"))
                    .child(name.hover_underline(None)),
            )
        } else {
            artists.child(name)
        };
    }
    let year = release.date.split('-').next().unwrap_or_default();
    let mut facts = Vec::new();
    if release.total > 0 {
        facts.push(count(release.total));
    }
    let total = spot.total_ms / 1_000;
    if catalog.entries[n].data.next.is_none()
        && (release.total == 0 || release.total == spot.rows.len())
        && total > 0
    {
        facts.push(if total >= 3600 {
            tr::hours_minutes(total / 3600, total / 60 % 60)
        } else {
            tr::minutes_seconds(total / 60, total % 60)
        });
    }
    let tracks = facts.join(", ");
    let facts = [year, &tracks]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" • ");
    let inline = !release.artists.is_empty()
        && !facts.is_empty()
        && artist_width + 20. + text_width(&facts, 14., window) <= width;
    let size = if width < 280. { 13. } else { 14. };
    let summary = if inline {
        row().gap(px(4.))
    } else {
        col().gap(px(3.))
    };
    // Measure the second line against the header, independently of the
    // intrinsic width of the artist links above it.
    let metadata = if inline {
        label(facts, size, 0xd5d5d5)
    } else {
        div()
            .w(px(width))
            .flex_none()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_size(px(size))
            .line_height(px(size * 1.35))
            .text_color(rgb(0xd5d5d5))
            .child(single_line(&facts, width, size, window))
    };
    summary
        .min_w_0()
        .w_full()
        .when(!release.artists.is_empty(), |el| el.child(artists))
        .when(inline, |el| el.child(label("•", 14., 0xd5d5d5)))
        .child(metadata.debug_selector(|| "album-facts".into()))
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
    let date = release.date_text();
    if !date.is_empty() {
        block = block.child(label(date, 14., SUB).debug_selector(|| "release-date".into()));
        height += 23.;
    }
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
            && matches!(self.page, Page::Media(n) | Page::About(n) if has_artist_tabs(&p.catalog.entries[n].details));
        let title: &str = match r {
            6 => tr::discography(),
            7..=9 if artist_tabs => tr::explore_artist(),
            7..=9 => ArtistTab::ALL[r - 7].title(),
            10.. => match self.page {
                Page::Browse(id) => &p.catalog.browse[&id].rows[r - 10].title,
                _ => &p.catalog.sections[r - 10].0,
            },
            3 => tr::recently_played(),
            _ => unreachable!("unknown shelf"),
        };
        let tabs = r == 6;
        let card_top = if tabs || artist_tabs { 82. } else { 36. };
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
        let expanded = match self.page {
            Page::Home => self.expanded_shelf == Some(r),
            Page::Browse(id) => p.catalog.browse[&id].expanded_shelf == Some(r),
            _ => false,
        };
        let mut shelf = at(
            y,
            if expanded {
                g.shelf_height(total, data)
            } else {
                g.height + card_top - 36.
            },
        );
        let strip = (!expanded)
            .then(|| strip::CardStrip::new(data.strip.get_or_init(Default::default), g, r, total));
        let target = match (r, self.page) {
            // A cached preview may be replaced by different sections.
            (10.., Page::Home) if !p.catalog.home.busy => data
                .section_id
                .map(|id| Target::Section(r - 10, id, tr::current())),
            (10.., Page::Browse(page)) => {
                let root = &p.catalog.browse[&page].data;
                data.section_id
                    .filter(|_| !root.busy || root.next.is_some())
                    .map(|id| Target::BrowseSection(page, r - 10, id, tr::current()))
            }
            (6, Page::Media(n)) => Some(Target::Releases(n, p.catalog.entries[n].details.group)),
            _ => None,
        };
        // Show all requests the rest of this section while it's open. In
        // the horizontal view, only fetch when approaching the last card.
        if let (Some(target), Some(offset)) = (target, data.next)
            && strip.as_ref().is_none_or(strip::CardStrip::near_end)
            && total > 0
            && !data.busy
            && !data.stalled()
            && data.error.is_none()
            && self.live.is_some()
        {
            let weak = cx.weak_entity();
            let page = self.page;
            cx.defer(move |cx| {
                let _ = weak.update(cx, |s, cx| {
                    if s.page == page {
                        s.prefetch_catalog(target, offset, cx);
                    }
                });
            });
        }
        let title = if let Some((prefix, name)) = self.home_heading(r) {
            shelf = shelf.child(at(-18., 16.).px(px(g.inset)).child(label(
                prefix.to_owned(),
                12.,
                SUB,
            )));
            name
        } else {
            title
        };
        let expand = matches!(self.page, Page::Home | Page::Browse(_))
            && (expanded || total > g.columns || data.next.is_some());
        let heading = bold(
            title.to_owned(),
            if g.width < 460. { 20. } else { 24. },
            INK,
        );
        let mut head = row().px(px(g.inset)).w_full().h(px(36.)).gap(px(8.)).child(
            row().flex_1().min_w_0().child(if expand || recent {
                let cmd = if recent {
                    Cmd::Go(Page::Recent)
                } else {
                    Cmd::ExpandShelf(r)
                };
                clickable(("shelf-title", r), cmd, cx)
                    .debug_selector(move || format!("shelf-title-{r}"))
                    .max_w_full()
                    .child(heading.hover_underline(None))
                    .into_any_element()
            } else {
                heading.into_any_element()
            }),
        );
        let all_label = if g.width < 440. {
            tr::all()
        } else {
            tr::show_all()
        };
        if recent {
            head = head.child(
                clickable("all-recent", Cmd::Go(Page::Recent), cx)
                    .child(bold(all_label, 13., SUB).hover_underline(None)),
            )
        } else if expand {
            head = head.child(
                clickable(("all-shelf", r), Cmd::ExpandShelf(r), cx)
                    .debug_selector(|| format!("all-shelf-{r}"))
                    .mr(px(8.))
                    .flex_none()
                    .child(
                        bold(if expanded { tr::collapse() } else { all_label }, 14., SUB)
                            .hover_underline(None),
                    ),
            );
        }
        if let Some(strip) = &strip
            && total > g.columns
        {
            shelf = shelf.child(strip.gestures(cx));
        }
        if total > 0 && data.next.is_some() {
            if data.busy {
                head = head.child(skeleton::block(12.).size(px(24.)));
            } else if data.stalled()
                && data.error.is_none()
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
        if artist_tabs && let Page::Media(n) | Page::About(n) = self.page {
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
        if tabs && let Page::Media(n) | Page::About(n) = self.page {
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
                        .left(px(g.inset + pos as f32 * g.stride)),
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
        // The heading can be many screens above the last row. Keep loading
        // and retry controls in reach for every expanded section.
        let bottom = g.card_grid_height(total);
        if let Some(target) = target
            && data.next.is_some()
            && y + bottom < h
            && (data.busy || data.error.is_some() || data.stalled())
        {
            shelf = shelf.child(
                div()
                    .id(("section-status", r))
                    .absolute()
                    .inset_0()
                    .child(more(data, target, bottom, cx)),
            );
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
                    .left(px(g.inset - 12. + (pos % g.columns) as f32 * g.stride)),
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
        let caption_only = !recent && self.page == Page::Home && g.d >= 96. && {
            let item = &p.catalog.entries[i].item;
            has_mix_cover(item) && item.has_subtitle()
        };
        let (page, index, cover, title, subtitle, cmd, playable) = if recent {
            let t = &p.tracks[p.recent[i]];
            (
                Page::Recent,
                Some(i),
                track_art(t, g.d),
                t.title.clone(),
                if t.unavailable() {
                    tr::track_unavailable().into()
                } else {
                    t.artist.clone()
                },
                Cmd::Reveal(Page::Recent, i),
                !t.unavailable(),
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
                m.kind.context()
                    || matches!(m.kind, Kind::Dj | Kind::Show)
                    || (r >= 8 && m.kind == Kind::Artist),
            )
        };

        let amount = self.play_motion.amount(slot);
        let item = if recent {
            Preview::Track(p.recent[i])
        } else {
            Preview::Page(page)
        };
        let cmd = self.card_command(item, cmd);
        action(("shelf-item", r * 1000 + pos), cmd, cx)
            .when(self.column_preview() == Some(item), |s| s.bg(rgb(LINE)))
            .when(recent, |el| track_menu(el, p.recent[i], cx))
            .when(!recent, |el| page_menu(el, p, page, cx))
            .debug_selector(|| format!("card-{r}-{pos}"))
            .group("shelf-card")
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
                    .when(
                        !recent
                            && p.catalog.entries[i].item.kind == Kind::Show
                            && Link::Page(page).available(p),
                        |el| {
                            el.child(
                                episodes::show_options(i, cx)
                                    .absolute()
                                    .right(px(6.))
                                    .top(px(6.))
                                    .opacity(0.)
                                    .group_hover("shelf-card", |s| s.opacity(1.)),
                            )
                        },
                    )
                    .when(playable && amount > 0., |el| {
                        el.child(card_play(slot, amount, page, index, p, cx))
                    }),
            )
            .when(caption_only, |el| full_text_tip(el, &title))
            .when(!caption_only, |el| {
                el.child(
                    label(title, 16., INK)
                        .w_full()
                        .when(self.page == Page::Search, |el| {
                            el.whitespace_normal().line_clamp(2)
                        })
                        .hover_underline(None),
                )
            })
            .child(
                label(subtitle.replace(['\r', '\n'], " "), 14., SUB)
                    .w_full()
                    .when(self.page == Page::Home, |v| {
                        v.whitespace_normal().line_clamp(2)
                    })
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
        let album = item.kind == Kind::Album;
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
                || detail.world_rank.is_some()
                || detail.artist_profile.is_some());
        let about_width = (width - 48.).min(768.);
        let about_height =
            if self.live.is_some() && detail.gallery.is_empty() && item.image.is_empty() {
                184.
            } else {
                about_width.min((h * 0.72).clamp(236., 480.))
            };

        let grid = Grid::fit(width, content_inset(width));
        let banner = artist && !detail.banner.is_empty();
        let layout = MediaLayout::new(width, h);
        let pad = layout.pad;
        let hero = if banner {
            (h * 0.5).clamp(210., 360.)
        } else if album {
            layout.hero
        } else if h < 460. {
            164.
        } else {
            (width * 0.33).clamp(210., 287.)
        };
        let d = if album { layout.art } else { hero - 48. };
        let stride = if p.prefs.settings.dense { 40. } else { 56. };
        let toolbar = layout.toolbar;
        let header = hero + toolbar + if artist { 54. } else { 0. };
        let count = self.table_len();
        let column_header = if artist || count == 0 {
            0.
        } else {
            TRACK_HEADER
        };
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
                + if has_about { about_height + 76. } else { 22. },
            h,
        );
        if std::mem::take(&mut self.reveal_selection)
            && let Some(index) = self.selected
        {
            self.motion[0].show();
            self.motion[0].jump(header + column_header + (index as f32 + 0.5) * stride - h * 0.55);
        }
        let y = self.motion[0].y;
        let mut v = viewport(Pane::Main, h, cx);
        let tinted = artist || album || item.kind == Kind::Radio;
        let tone = if tinted {
            let image = if banner { &detail.banner } else { &item.image };
            cover_tone(image, item.art, self.live.is_some(), window, cx).unwrap_or(if artist {
                0x40655fff
            } else {
                0x484767ff
            })
        } else {
            0x484767ff
        };
        // Monochrome photography uses a charcoal toolbar, even when the
        // predominant area of a banner is completely black or white.
        let [red, green, blue, _] = tone.to_be_bytes();
        let neutral = red.max(green).max(blue) - red.min(green).min(blue) < 12;
        let (tone, dark) = if neutral && (artist || album) {
            (0x505050ff, 0x353535ff)
        } else {
            (tone, glow_base(tone))
        };
        if tinted && y < hero + GLOW_HEIGHT {
            v = v.child(glow_tail(hero - y, dark));
        }
        if y < hero {
            let title_width = width - 2. * pad - if banner { 0. } else { d + pad };
            // Leave room for the type, gaps, artist links and release facts
            // even in the compact header on short windows.
            let max_size = if banner {
                (width * 0.102).clamp(36., 92.).min((hero - 126.) / 1.2)
            } else if album {
                layout.title_size(
                    width,
                    release.is_some_and(|r| r.artists.len() > 1 || title_width < 345.),
                )
            } else {
                (d * 0.43).min(86.).min((d - 76.) / 1.2)
            };
            let kind = row()
                .gap(px(7.))
                .when(verified, |el| {
                    el.child(artist::verified_badge("profile-verified", 24., 0xbfeacb))
                })
                .child(
                    if verified {
                        bold(tr::verified_artist(), 14., INK)
                    } else {
                        label(
                            release.map_or(item.kind.title(), |r| r.format.title()),
                            14.,
                            INK,
                        )
                    }
                    .min_w_0()
                    .debug_selector(|| "media-kind".into()),
                );
            let title = page_heading(&item.name, title_width, max_size, window);
            let summary = col()
                .min_w_0()
                .flex_1()
                .gap(px(if album { 5. } else { 7. }));
            let summary = if artist {
                summary.child(title).child(kind)
            } else {
                summary.child(kind).child(title)
            };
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
                        .child(gradient(180., 0x00000000, 0x00000099))
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .bg(rgba(dark))
                                .opacity((y / (hero * 0.65)).min(1.)),
                        )
                    })
                    .when(!banner, |el| {
                        el.child(gradient(180., tone, if tinted { dark } else { 0x151619ff }))
                    })
                    .child(
                        page_menu(row().id("media-header"), p, Page::Media(n), cx)
                            .debug_selector(|| "media-header".into())
                            .relative()
                            .size_full()
                            .p(px(pad))
                            .when(banner, |s| s.pb(px(22.)))
                            .items_end()
                            .gap(px(pad))
                            .when(!banner, |el| {
                                if entry.data.busy && item.image.is_empty() {
                                    el.child(
                                        skeleton::block(if artist { d / 2. } else { 6. })
                                            .size(px(d)),
                                    )
                                } else {
                                    el.child(
                                        picture(item, d, self.live.is_some())
                                            .shadow_lg()
                                            .debug_selector(|| "media-art".into()),
                                    )
                                }
                            })
                            .child(
                                summary
                                    .children(self.description_link(title_width, window, cx))
                                    .when(
                                        entry.data.busy
                                            && release.is_none()
                                            && !item.has_subtitle(),
                                        |s| s.child(skeleton::line(0.47, 13.)),
                                    )
                                    .when(
                                        release.is_none()
                                            && self.playlist_description(self.page).is_none(),
                                        |e| {
                                            if let Some(value) = detail
                                                .artist_profile
                                                .as_deref()
                                                .and_then(|p| p.listeners)
                                            {
                                                e.child(label(tr::artist_audience(value), 15., INK))
                                            } else {
                                                e.when(item.has_subtitle(), |e| {
                                                    e.child(label(item.subtitle_text(), 14., INK))
                                                })
                                            }
                                        },
                                    )
                                    .when_some(release, |e, r| {
                                        e.child(release_summary(
                                            n,
                                            r,
                                            title_width,
                                            self,
                                            window,
                                            cx,
                                        ))
                                    }),
                            ),
                    ),
            );
        }
        if y < header {
            let mut controls = row()
                .w_full()
                .h(px(toolbar))
                .px(px(pad))
                .gap(px(if width < 480. { 8. } else { pad }));
            if item.kind.context() || !self.rows.is_empty() {
                controls = controls.child(
                    play("start", p.playing && p.source == self.page, true, cx)
                        .size(px(layout.play)),
                );
            }
            if (artist || album) && !self.rows.is_empty() {
                controls = controls.child(self.track_preview_button(cx)).when(
                    !self.live.as_ref().is_some_and(live::Live::dj_active),
                    |s| s.child(self.shuffle_button(true, cx)),
                );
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
                            clickable(
                                "follow",
                                if detail.follow.is_none() && !entry.data.busy {
                                    Cmd::SettingsTab(SettingsTab::Connections)
                                } else {
                                    Cmd::SaveItem(n)
                                },
                                cx,
                            )
                            .debug_selector(|| "follow".into())
                            .h(px(32.))
                            .min_w_0()
                            .px(px(16.))
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(0x888888))
                            .hover(|s| s.border_color(rgb(INK)))
                            .child(bold(follow, 13., INK).min_w_0()),
                        )
                    });
            }
            if let Some(saved) = p.playlist_saved(n) {
                controls = controls.child(playlist_button(n, saved, detail.saving, cx));
            }
            let link = Link::Page(Page::Media(n));
            if link.available(p) {
                controls = controls.child(
                    button(
                        "media-options",
                        "more",
                        24.,
                        SUB,
                        Cmd::Open(Popup::Media(Page::Media(n))),
                        cx,
                    )
                    .debug_selector(|| "media-options".into())
                    .tooltip(|_, cx| cx.new(|_| Tip(tr::actions())).into()),
                );
            }
            if has_about {
                controls = controls.child(space()).child(
                    clickable("artist-bio", Cmd::ShowBioCard, cx)
                        .debug_selector(|| "artist-bio".into())
                        .h(px(32.))
                        .min_w(px(32.))
                        .justify_center()
                        .tooltip(|_, cx| cx.new(|_| Tip(tr::about_artist())).into())
                        .child(if width >= 680. {
                            bold(tr::about_artist(), 14., INK)
                                .min_w_0()
                                .hover_underline(None)
                                .into_any_element()
                        } else {
                            icon("artist", 19., SUB).into_any_element()
                        }),
                );
            } else if album {
                controls = controls.child(space()).child(
                    action("album-density", Cmd::Dense, cx)
                        .h(px(32.))
                        .gap(px(8.))
                        .px(px(6.))
                        .when(width >= 510., |v| {
                            v.child(label(
                                if p.prefs.settings.dense {
                                    tr::compact()
                                } else {
                                    tr::list_view()
                                },
                                14.,
                                SUB,
                            ))
                        })
                        .child(icon(
                            if p.prefs.settings.dense {
                                "compact"
                            } else {
                                "list"
                            },
                            20.,
                            if p.prefs.settings.dense { GREEN } else { SUB },
                        ))
                        .debug_selector(|| "album-density".into())
                        .tooltip(|_, cx| cx.new(|_| Tip(tr::compact_list())).into()),
                );
            }
            v = v.child(at(hero - y, toolbar).child(controls));
        }
        if (artist || count > 0) && hero + toolbar - y < h && tracks_end > y {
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
                                Cmd::SettingsTab(SettingsTab::Connections),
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
            v = v.child(
                at(pos, about_height + 46.)
                    .px(px(24.))
                    .child(bold(tr::about_artist(), 23., INK))
                    .child(self.artist_preview(n, about_width, about_height, cx)),
            );
        }
        if !artist || !self.rows.is_empty() {
            v = v.children(self.pinned_playlist(width, hero - y, dark, window, cx));
        }
        panel(width).child(v.child(thumb(&self.motion[0], h, Pane::Main, cx)))
    }
}

#[cfg(test)]
mod tests {
    use crate::{Page, Player, Spot};
    use gpui::{Modifiers, ScrollDelta, ScrollWheelEvent, TestAppContext, point, px, size};

    #[gpui::test]
    fn album_and_artist_keep_playback_controls_while_scrolling(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            for shelf in [2, 3] {
                let i = p.catalog.sections[shelf].1.ids[0];
                p.catalog.entries[i].data.ids = (0..15).collect();
                p.catalog.entries[i].details.verified = shelf == 3;
            }
            Spot::new(w, cx, p)
        });
        cx.simulate_resize(size(px(1150.), px(750.)));
        for shelf in [2, 3] {
            let page = spot.update(cx, |s, cx| {
                let page = Page::Media(s.player.catalog.sections[shelf].1.ids[0]);
                s.go(page, cx);
                cx.notify();
                page
            });
            cx.run_until_parked();
            let header = cx.debug_bounds("media-header").unwrap();
            let title = cx.debug_bounds("page-heading").unwrap();
            let kind = cx.debug_bounds("media-kind").unwrap();
            if shelf == 3 {
                assert!(title.bottom() <= kind.top());
                assert!(cx.debug_bounds("profile-verified").unwrap().right() <= kind.left());
            } else {
                assert!(kind.bottom() <= title.top());
                assert!(cx.debug_bounds("media-art").unwrap().size.width < px(160.));
            }
            let preview = cx.debug_bounds("playlist-preview").unwrap();
            assert!(cx.debug_bounds("start").unwrap().right() <= preview.left());
            assert!(preview.right() <= cx.debug_bounds("mix").unwrap().left());
            cx.simulate_event(ScrollWheelEvent {
                delta: ScrollDelta::Pixels(point(px(0.), -header.size.height - px(100.))),
                position: header.center(),
                ..Default::default()
            });
            cx.run_until_parked();
            let bar = cx.debug_bounds("playlist-pinned").unwrap();
            if shelf == 2 {
                assert!(cx.debug_bounds("column-cell-Title").unwrap().top() >= bar.bottom());
            }
            let play = cx.debug_bounds("pinned-play").unwrap().center();
            cx.simulate_click(play, Modifiers::default());
            cx.run_until_parked();
            assert_eq!(spot.read_with(cx, |s, _| s.player.source), page);
        }
    }

    #[gpui::test]
    fn save_album_and_remove_from_either_library_source(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let p = Player::demo();
            let n = p.catalog.sections[2].1.ids[0];
            let mut s = Spot::new(w, cx, p);
            s.page = Page::Media(n);
            s
        });
        cx.simulate_resize(size(px(1150.), px(750.)));
        for fallback in [false, true] {
            spot.update(cx, |s, cx| {
                s.player.catalog.saved.loaded = !fallback;
                s.player.catalog.albums.loaded = fallback;
                cx.notify();
            });
            cx.run_until_parked();
            for on in [true, false] {
                let save = cx.debug_bounds("save-playlist").unwrap();
                cx.simulate_click(save.center(), Modifiers::default());
                cx.run_until_parked();
                spot.read_with(cx, |s, _| {
                    let Page::Media(n) = s.page else { panic!() };
                    assert_eq!(s.player.playlist_saved(n), Some(on));
                    assert_eq!(s.library_order.contains(&(s.page, false)), on);
                });
            }
        }
    }
}
