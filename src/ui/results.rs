use super::*;
use crate::search::{Recent, Tab};
use discover::Grid;

const TOP: f32 = 252.;
const COMPACT_CARD: f32 = 104.;
const COMPACT_ROW: f32 = 64.;
const ROW: f32 = 52.;

impl Spot {
    pub(super) fn search_page(
        &mut self,
        width: f32,
        h: f32,
        window: &mut Window,
        cx: &mut Cx,
    ) -> Div {
        let grid = Grid::search(width);
        let pad = content_inset(width);
        if self.find.term.is_empty() {
            return panel(width).child(self.search_landing(&grid, h, cx));
        }
        let Some(best) = self.find.best else {
            let mut body = col().size_full().p(px(24.)).gap(px(18.));
            if self.find.pending.is_some() {
                body = body
                    .debug_selector(|| "loading-search".into())
                    .child(
                        skeleton::block(16.)
                            .w(px((width - 48.).min(520.)))
                            .h(px(32.)),
                    )
                    .child(skeleton::line(0.32, 22.))
                    .child(
                        skeleton::block(8.)
                            .w_full()
                            .h(px(if width < 800. { COMPACT_CARD } else { 208. }))
                            .flex_none(),
                    )
                    .child(skeleton::line(0.24, 22.))
                    .child(
                        row()
                            .gap(px(24.))
                            .children((0..grid.columns).map(|_| skeleton::card(grid.d, true))),
                    );
            } else if let Some(msg) = self.find.error {
                body = body
                    .items_center()
                    .justify_center()
                    .child(bold(msg, 18., INK))
                    .when(self.find.term.chars().count() <= 250, |el| {
                        el.child(pill(
                            "retry-search",
                            tr::retry(),
                            false,
                            Cmd::SearchMore,
                            cx,
                        ))
                    });
            } else {
                body = body
                    .items_center()
                    .justify_center()
                    .child(bold(tr::nothing_found(&self.find.term), 22., INK).max_w_full())
                    .child(label(tr::check_spelling(), 14., SUB));
            }
            return panel(width).child(body);
        };

        let mut line = row().gap(px(FILTER_GAP)).flex_none();
        let mut ends = Vec::new();
        let mut used = 0.;
        let chip_padding = if width < 500. { 8. } else { 12. };
        for tab in [
            Tab::All,
            Tab::Tracks,
            Tab::Artists,
            Tab::Profiles,
            Tab::Playlists,
            Tab::Albums,
            Tab::Shows,
            Tab::Episodes,
            Tab::Books,
        ] {
            if tab != Tab::All
                && self.find.ids(tab).is_empty()
                && !(tab == Tab::Profiles && (self.find.has_more(tab) || tab == self.find.tab))
            {
                continue;
            }
            let size = text_width(tab.label(), 14., window).ceil() + chip_padding * 2.;
            line = line.child(
                pill(
                    ("search-tab", tab as usize),
                    tab.label(),
                    self.find.tab == tab,
                    Cmd::SearchTab(tab),
                    cx,
                )
                .debug_selector(move || format!("search-{tab:?}"))
                .w(px(size))
                .px(px(chip_padding - 2.))
                .justify_center()
                .flex_none(),
            );
            used += size;
            ends.push(used);
            used += FILTER_GAP;
        }
        let h = (h - 64.).max(0.);
        let filters = row().h(px(64.)).flex_none().px(px(pad)).child(chip_strip(
            line,
            &ends,
            &mut self.controls_motion,
            width - 2. * pad,
            true,
            cx,
        ));
        let tab = self.find.tab;
        let mut v = viewport(Pane::Main, h, cx);
        if tab == Tab::All {
            v = self.mixed_results(v, &grid, best, width, h, cx);
        } else {
            let ids = self.find.ids(tab);
            if ids.is_empty() && !self.find.more() {
                return panel(width).child(filters).child(
                    col()
                        .flex_1()
                        .justify_center()
                        .items_center()
                        .child(bold(tr::nothing_found(&self.find.term), 18., INK).max_w_full()),
                );
            }
            let stride = if self.player.prefs.settings.dense {
                40.
            } else {
                56.
            };
            let step = grid.d + 100.;
            let rows = ids.len().div_ceil(grid.columns);
            let end = if tab.songs() {
                TRACK_HEADER + ids.len() as f32 * stride
            } else {
                24. + rows as f32 * step
            };
            let m = &mut self.motion[0];
            m.constrain(end + if self.find.more() { 76. } else { 18. }, h);
            if tab.songs()
                && std::mem::take(&mut self.reveal_selection)
                && let Some(i) = self.selected
            {
                m.show();
                m.jump(TRACK_HEADER + (i as f32 + 0.5) * stride - h * 0.55);
            }
            let y = m.y;
            let ahead = if tab.songs() { stride * 3. } else { step };
            let loading = h > 0. && end - m.target() <= h + ahead && self.prefetch_search(tab, cx);
            if tab.songs() {
                v = v.child(self.table(width, h, -y, stride, window, cx));
            } else {
                for r in scroll::visible(24. - y, h, step, rows) {
                    v = v.child(self.search_cards(&grid, tab, r, 24. + r as f32 * step - y, cx));
                }
            }
            if self.find.more() && end - y < h {
                let mut more = row().gap(px(12.)).px(px(24.)).h_full();
                if loading || self.find.pending.is_some() {
                    more = more.child(skeleton::block(16.).w(px(130.)).h(px(32.)));
                } else {
                    if let Some(msg) = self.find.error {
                        more = more.child(label(msg, 14., SUB).min_w_0())
                    }
                    more = more.child(
                        pill(
                            "search-more",
                            if self.find.error.is_some() {
                                tr::retry()
                            } else {
                                tr::show_more()
                            },
                            false,
                            Cmd::SearchMore,
                            cx,
                        )
                        .debug_selector(|| "search-more".into())
                        .flex_none(),
                    );
                }
                v = v.child(at(end - y, 68.).child(more));
            }
        }
        panel(width)
            .child(filters)
            .child(v.child(thumb(&self.motion[0], h, Pane::Main, cx)))
    }

    pub(super) fn recent_dropdown(&self, width: f32, height: f32, cx: &Cx) -> Div {
        let w = search_width(width);
        // The home button sits to the left of the centered search group.
        let left = (width - w + NAV_BUTTON + NAV_GAP) * 0.5;
        let typing = !self.search.read(cx).content.trim().is_empty();
        let mut menu = col()
            .id("search-history")
            .debug_selector(|| "search-history".into())
            .absolute()
            .top(px(BAR - 4.))
            .left(px(left))
            .w(px(w))
            .max_h(px((height - BAR - 4.).min(398.)))
            .overflow_y_scroll()
            .p(px(8.))
            .occlude()
            .rounded(px(8.))
            .shadow_lg()
            .bg(rgb(0x292929));
        if typing {
            let hint = |key: &'static str| {
                label(key, 12., SUB)
                    .px(px(4.))
                    .border_1()
                    .border_color(rgb(0x999999))
                    .rounded(px(3.))
            };
            menu = menu
                .child(
                    row()
                        .h(px(20.))
                        .px(px(4.))
                        .gap(px(8.))
                        .flex_none()
                        .child(hint("↑"))
                        .child(hint("↓"))
                        .child(label(tr::navigation(), 12., SUB).min_w_0())
                        .child(space())
                        .child(hint("Enter"))
                        .child(label(tr::search(), 12., SUB)),
                )
                .child(
                    action("submit-search", Cmd::SearchSubmit, cx)
                        .debug_selector(|| "submit-search".into())
                        .h(px(56.))
                        .flex_none()
                        .px(px(8.))
                        .gap(px(12.))
                        .child(
                            row()
                                .size(px(44.))
                                .rounded_full()
                                .flex_none()
                                .justify_center()
                                .bg(rgb(0x292929))
                                .child(icon("search", 22., SUB)),
                        )
                        .child(label(self.find.term.clone(), 15., INK).min_w_0()),
                );
            if self.find.pending.is_some() && self.find.best.is_none() {
                for i in 0..3 {
                    menu = menu.child(
                        div()
                            .flex_none()
                            .h(px(64.))
                            .px(px(8.))
                            .py(px(8.))
                            .child(skeleton::track(i, 48.)),
                    );
                }
            }
            if self.find.pending.is_none() && self.find.best.is_none() {
                let message = self
                    .find
                    .error
                    .map(str::to_owned)
                    .unwrap_or_else(|| tr::nothing_found(&self.find.term));
                menu = menu.child(label(message, 14., SUB).m(px(8.)));
            }
            for (i, (tab, id)) in self.find.suggestions().enumerate() {
                let content = if tab.songs() {
                    self.track_content(&self.player.tracks[id], 48.)
                } else {
                    self.media_content(&self.player.catalog.entries[id].item, 48.)
                };
                let play = (tab.songs() && !self.player.tracks[id].unavailable())
                    .then_some(Cmd::QuickResult(tab, id, true));
                menu = menu.child(
                    self.quick_row(i, Cmd::QuickResult(tab, id, false), content, play, cx)
                        .debug_selector(move || format!("suggestion-{i}"))
                        .when(tab == Tab::Tracks, |el| {
                            el.child(heart(id, self.likes.contains(&id), cx))
                        }),
                );
            }
        } else {
            menu = menu.child(
                row()
                    .h(px(32.))
                    .px(px(8.))
                    .flex_none()
                    .justify_between()
                    .child(bold(tr::recent_searches(), 15., INK).min_w_0())
                    .child(
                        clickable("show-searches", Cmd::ShowSearches, cx)
                            .debug_selector(|| "show-searches".into())
                            .flex_none()
                            .child(bold(tr::show_all(), 13., SUB).hover_underline(None)),
                    ),
            );
            for (i, entry) in self
                .find
                .recent
                .iter()
                .take(search::QUICK_LIMIT)
                .enumerate()
            {
                let content = self.recent_content(entry, 48.);
                let play = matches!(entry, Recent::Track(t) if !t.unavailable())
                    .then_some(Cmd::RecentSearch(i, true));
                menu = menu.child(
                    self.quick_row(i, Cmd::RecentSearch(i, false), content, play, cx)
                        .debug_selector(move || format!("quick-search-{i}"))
                        .child(
                            forget(i, cx)
                                .opacity(0.)
                                .group_hover("quick-row", |s| s.opacity(1.)),
                        ),
                );
            }
            menu = menu.child(
                row()
                    .h(px(44.))
                    .flex_none()
                    .justify_center()
                    .child(clear_searches(cx)),
            );
        }
        div()
            .absolute()
            .inset_0()
            .child(at(BAR, height - BAR).occlude().on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, w, cx| s.dispatch(Cmd::Close, w, cx)),
            ))
            .child(menu)
    }

    fn quick_row(
        &self,
        i: usize,
        cmd: Cmd,
        (cover, title, caption): (Div, String, String),
        play: Option<Cmd>,
        cx: &Cx,
    ) -> Stateful<Div> {
        action(("quick-search", i), cmd, cx)
            .h(px(64.))
            .flex_none()
            .px(px(8.))
            .gap(px(12.))
            .group("quick-row")
            .when(self.find.highlight == Some(i), |s| s.bg(rgb(0x404040)))
            .child(
                div()
                    .relative()
                    .size(px(48.))
                    .flex_none()
                    .child(cover)
                    .when_some(play, |s, cmd| {
                        s.child(
                            clickable("quick-play", cmd, cx)
                                .absolute()
                                .inset_0()
                                .justify_center()
                                .bg(rgba(0x00000088))
                                .opacity(0.)
                                .group_hover("quick-row", |s| s.opacity(1.))
                                .child(icon("play", 18., INK)),
                        )
                    }),
            )
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(label(title, 16., INK).w_full())
                    .child(label(caption, 14., SUB).w_full()),
            )
    }

    fn recent_content(&self, entry: &Recent, d: f32) -> (Div, String, String) {
        match entry {
            Recent::Query(q) => (
                row()
                    .size(px(d))
                    .flex_none()
                    .rounded(px(6.))
                    .bg(rgb(0x373737))
                    .justify_center()
                    .child(icon("history", d * 0.46, SUB)),
                q.clone(),
                tr::search().into(),
            ),
            Recent::Track(t) => self.track_content(t, d),
            Recent::Media(m) => self.media_content(m, d),
        }
    }

    fn track_content(&self, t: &Track, d: f32) -> (Div, String, String) {
        let caption = if t.unavailable() {
            tr::track_unavailable().into()
        } else if t.uri.starts_with("spotify:episode:") {
            format!("{} • {}", tr::episode(), t.artist)
        } else {
            tr::track_by(&t.artist)
        };
        (track_art(t, d), t.title.clone(), caption)
    }

    fn media_content(&self, m: &Item, d: f32) -> (Div, String, String) {
        let caption = if m.kind == Kind::Artist || !m.has_subtitle() {
            m.kind.title().to_owned()
        } else {
            format!("{} • {}", m.kind.title(), m.subtitle_text())
        };
        (
            discover::picture(m, d, self.live.is_some()),
            m.name.clone(),
            caption,
        )
    }

    fn recent_card(&self, i: usize, g: &Grid, cx: &Cx) -> Stateful<Div> {
        let entry = &self.find.recent[i];
        let (cover, title, caption) = self.recent_content(entry, g.d);
        let p = &self.player;
        let (playable, current) = match entry {
            Recent::Query(_) => (false, false),
            Recent::Track(t) => (
                !t.unavailable(),
                p.source == Page::Search && p.track().uri == t.uri && p.track().title == t.title,
            ),
            Recent::Media(m) => (
                m.kind.context() || matches!(m.kind, Kind::Dj | Kind::Artist),
                matches!(p.source, Page::Media(n) if p.catalog.entries[n].item.uri == m.uri),
            ),
        };
        let slot = Slot::Shelf(7, i);
        let amount = self.play_motion.amount(slot);
        action(("recent-search", i), Cmd::RecentSearch(i, false), cx)
            .debug_selector(move || format!("recent-search-{i}"))
            .when(playable, |s| self.play_motion.watch(s, slot))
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
                    .child(
                        forget(i, cx)
                            .absolute()
                            .top(px(4.))
                            .right(px(4.))
                            .size(px(26.))
                            .rounded_full()
                            .bg(rgba(0x101010cf)),
                    )
                    .when(playable && amount > 0., |s| {
                        s.child(
                            clickable("recent-play", Cmd::RecentSearch(i, true), cx)
                                .debug_selector(move || format!("recent-play-{i}"))
                                .absolute()
                                .right(px(6.))
                                .bottom(px(6. - 8. * (1. - amount)))
                                .opacity(amount)
                                .size(px(44.))
                                .rounded_full()
                                .justify_center()
                                .shadow_md()
                                .bg(rgb(GREEN))
                                .hover(|s| s.bg(rgb(0x3cea77)))
                                .child(icon(
                                    if current && p.playing {
                                        "pause"
                                    } else {
                                        "play"
                                    },
                                    20.,
                                    SIDE,
                                )),
                        )
                    }),
            )
            .child(bold(title, 15., INK).w_full())
            .child(label(caption, 14., SUB).w_full())
    }

    fn search_landing(&mut self, g: &Grid, h: f32, cx: &mut Cx) -> Div {
        let count = self.find.recent.len();
        let stride = g.d + 86.;
        let rows = count.div_ceil(g.columns);
        let end = 56. + rows as f32 * stride;
        let inline_clear = h < 56. + stride + 46.;
        let top = if count == 0 {
            0.
        } else if inline_clear {
            end + 20.
        } else {
            end + 68.
        };
        let recent = !self.player.recent.is_empty();
        let m = &mut self.motion[0];
        m.constrain(top + if recent { g.height + 16. } else { 0. }, h);
        let y = m.y;
        let mut v = viewport(Pane::Main, h, cx);
        if count > 0 {
            v = v.child(
                at(18. - y, 34.)
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(g.inset - 12.))
                    .child(
                        bold(
                            tr::recent_searches(),
                            if inline_clear { 18. } else { 23. },
                            INK,
                        )
                        .flex_1()
                        .min_w_0(),
                    )
                    .when(inline_clear, |s| {
                        s.child(clear_searches(cx).max_w(relative(0.5)))
                    }),
            );
            for r in scroll::visible(56. - y, h, stride, rows) {
                let start = r * g.columns;
                v = v.child(
                    at(56. + r as f32 * stride - y, stride)
                        .flex()
                        .items_start()
                        .px(px(g.inset - 12.))
                        .children(
                            (start..(start + g.columns).min(count))
                                .map(|i| self.recent_card(i, g, cx)),
                        ),
                );
            }
            if !inline_clear {
                v = v.child(
                    at(end - y, 46.)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(clear_searches(cx)),
                );
            }
        }
        if recent {
            v = v.child(self.shelf(g, top + 12. - y, 3, &self.player.catalog.recent, h, cx));
        } else if count == 0 {
            v = v.child(
                col()
                    .size_full()
                    .gap(px(12.))
                    .items_center()
                    .justify_center()
                    .child(icon("search", 48., INK))
                    .child(bold(tr::search_prompt(), 24., INK))
                    .child(label(tr::search_help(), 14., SUB)),
            );
        }
        v.child(thumb(&self.motion[0], h, Pane::Main, cx))
    }

    fn search_cards(&self, g: &Grid, tab: Tab, r: usize, y: f32, cx: &Cx) -> Div {
        let mut cards = at(y, g.d + 100.).flex().px(px(g.inset - 12.)).items_start();
        for (i, &id) in self
            .find
            .ids(tab)
            .iter()
            .enumerate()
            .skip(r * g.columns)
            .take(g.columns)
        {
            cards = cards.child(self.shelf_card(g, 8 + tab as usize, i, id, cx))
        }
        cards
    }

    fn mixed_results(
        &mut self,
        mut v: Div,
        g: &Grid,
        best: (Tab, Id),
        width: f32,
        h: f32,
        cx: &mut Cx,
    ) -> Div {
        let has_tracks = !self.rows.is_empty();
        let compact = width < 800.;
        let pad = content_inset(width);
        let split = has_tracks && !compact;
        let card_height = if compact { COMPACT_CARD } else { TOP };
        let row_height = if compact { COMPACT_ROW } else { ROW };
        let left = if split {
            ((width - 64.) * 0.41).floor()
        } else {
            width - pad * 2.
        };
        // A compact artist result gets a small playlist strip ahead of songs.
        // Use the returned playlists and their order, even while paging.
        let playlists =
            (compact && best.0 == Tab::Artists && self.find.ids(Tab::Playlists).len() >= 3)
                .then(|| Grid::search_playlists(width));
        let mut sections = Vec::new();
        let tracks_y = if let Some(grid) = &playlists {
            let start = card_height + 36.;
            sections.push((Tab::Playlists, start, grid.height));
            start + grid.height
        } else if split {
            0.
        } else {
            card_height + 24.
        };
        let top = if split {
            card_height
        } else if !has_tracks {
            tracks_y - 24.
        } else {
            let heading = if playlists.is_some() { 0. } else { 44. };
            tracks_y + heading + row_height * self.rows.len().min(4) as f32
        };
        let mut end = top + 24.;
        for tab in Tab::CATEGORIES {
            let ids = self.find.ids(tab);
            if tab == Tab::Tracks
                || ids.is_empty()
                || (tab == Tab::Playlists && playlists.is_some())
            {
                continue;
            }
            let extent = if tab == Tab::Episodes {
                64. + row_height * ids.len().min(4) as f32
            } else {
                g.height + 8.
            };
            sections.push((tab, end, extent));
            end += extent;
        }
        self.motion[0].constrain(end, h);
        let y = self.motion[0].y;
        if y < card_height {
            v = v.child(
                at(-y, card_height)
                    .left(px(if compact { pad } else { 24. }))
                    .w(px(left))
                    .when(!compact, |s| s.child(bold(tr::top_result(), 23., INK)))
                    .child(
                        at(
                            if compact { 0. } else { 44. },
                            if compact { COMPACT_CARD } else { ROW * 4. },
                        )
                        .child(self.best_card(best, compact, cx)),
                    ),
            );
        }
        if has_tracks && y < top && tracks_y - y < h {
            let x = if split { left + 48. } else { pad };
            v = v.child(
                at(tracks_y - y, top - tracks_y)
                    .left(px(x))
                    .w(px(width - x - if compact { pad } else { 24. }))
                    .child(self.song_preview(Tab::Tracks, compact, playlists.is_none(), cx)),
            );
        }
        for (tab, start, extent) in sections {
            let start = start - y;
            if start >= h || start + extent < 0. {
                continue;
            }
            v = if tab == Tab::Episodes {
                v.child(
                    at(start, extent)
                        .px(px(24.))
                        .child(self.song_preview(tab, compact, true, cx)),
                )
            } else {
                let ids = self.find.ids(tab);
                let g = if tab == Tab::Playlists {
                    playlists.as_ref().unwrap_or(g)
                } else {
                    g
                };
                let strip = strip::CardStrip::new(
                    &self.find.strips[tab as usize],
                    g,
                    8 + tab as usize,
                    ids.len(),
                );
                if start + 36. + g.d / 2. < h && strip.near_end() {
                    self.prefetch_search(tab, cx);
                }
                let mut head = section_heading(tab, cx).gap(px(5.));
                if self.find.pending.as_ref().is_some_and(|q| q.tab == tab) {
                    head = head.child(skeleton::block(12.).size(px(24.)));
                }
                v.child(
                    at(start, g.height)
                        .child(at(0., 36.).px(px(pad)).child(head))
                        .child(strip.cards(self, ids, 36., cx))
                        .when(ids.len() > g.columns, |el| el.child(strip.gestures(cx))),
                )
            };
        }
        v
    }

    fn search_play(&self, tab: Tab, id: Id) -> Cmd {
        if self.player.current == id && self.player.source == Page::Search {
            Cmd::Toggle
        } else if tab == Tab::Episodes {
            Cmd::PlaySingle(id)
        } else {
            self.rows
                .iter()
                .position(|&i| i == id)
                .map(Cmd::Choose)
                .unwrap_or(Cmd::SearchTab(Tab::Tracks))
        }
    }

    fn best_card(&self, (tab, id): (Tab, Id), compact: bool, cx: &Cx) -> Stateful<Div> {
        let p = &self.player;
        let cover_size = if compact { 72. } else { 94. };
        let (cover, title, caption, cmd, play) = if tab.songs() {
            let t = &p.tracks[id];
            let cmd = self.search_play(tab, id);
            let caption = if t.unavailable() {
                tr::track_unavailable().into()
            } else if tab == Tab::Tracks {
                tr::track_by(&t.artist)
            } else {
                t.artist.clone()
            };
            let open = if tab == Tab::Tracks {
                Cmd::Visit(id, Destination::Album)
            } else {
                Cmd::Go(Page::Episode(id))
            };
            (
                track_art(t, cover_size),
                t.title.clone(),
                caption,
                open,
                (!t.unavailable()).then_some(cmd),
            )
        } else {
            let m = &p.catalog.entries[id].item;
            let cmd = Cmd::Go(Page::Media(id));
            let play = (m.kind.context() || matches!(m.kind, Kind::Artist | Kind::Dj | Kind::Show))
                .then_some(Cmd::PlayFrom(Page::Media(id), None));
            let caption = if m.kind == Kind::Audiobook {
                tr::audiobook_spotify()
            } else {
                m.kind.title()
            };
            (
                discover::picture(m, cover_size, self.live.is_some()),
                m.name.clone(),
                caption.into(),
                cmd,
                play,
            )
        };
        let slot = Slot::Tile(0);
        let amount = if compact {
            1.
        } else {
            self.play_motion.amount(slot)
        };
        let item = if tab.songs() {
            Preview::Track(id)
        } else {
            Preview::Page(Page::Media(id))
        };
        let card = clickable("best-match", self.card_command(item, cmd), cx)
            .debug_selector(|| "best-match".into())
            .relative()
            .size_full()
            .when(!compact, |s| s.flex_col().items_start())
            .when(compact, |s| s.gap(px(16.)))
            .bg(rgb(if compact { 0x292929 } else { 0x181818 }))
            .when(self.column_preview() == Some(item), |s| s.bg(rgb(0x343434)))
            .hover(move |s| s.bg(rgb(if compact { 0x393939 } else { 0x262626 })))
            .p(px(16.))
            .rounded(px(8.))
            .child(cover)
            .when(!compact, |s| s.child(space()))
            .child(
                col()
                    .min_w_0()
                    .gap(px(2.))
                    .when(compact, |s| s.flex_1())
                    .when(!compact, |s| {
                        s.w_full().when(play.is_some(), |s| s.pr(px(54.)))
                    })
                    .child(
                        bold(title, if compact { 20. } else { 27. }, INK)
                            .w_full()
                            .hover_underline(None),
                    )
                    .child(label(caption, 14., SUB).w_full()),
            )
            .when(play.is_some() && !compact, |s| {
                self.play_motion.watch(s, slot)
            })
            .when_some(play.filter(|_| amount > 0.), |s, play| {
                let playing = p.playing
                    && (matches!(play, Cmd::Toggle)
                        || matches!(play,Cmd::PlayFrom(page,_) if p.source==page));
                s.child(
                    clickable("best-play", if playing { Cmd::Toggle } else { play }, cx)
                        .debug_selector(|| "best-play".into())
                        .when(!compact, |s| {
                            s.absolute()
                                .right(px(16.))
                                .bottom(px(16. - 10. * (1. - amount)))
                        })
                        .opacity(amount)
                        .size(px(48.))
                        .flex_none()
                        .rounded_full()
                        .justify_center()
                        .bg(rgb(GREEN))
                        .shadow_md()
                        .child(icon(if playing { "pause" } else { "play" }, 22., SIDE)),
                )
            });
        if tab.songs() {
            track_menu(card, id, cx)
        } else {
            page_menu(card, p, Page::Media(id), cx)
        }
    }

    fn song_preview(&self, tab: Tab, compact: bool, heading: bool, cx: &Cx) -> Div {
        let cover_size = if compact { 48. } else { 40. };
        let mut list = col()
            .w_full()
            .when(heading, |s| s.child(section_heading(tab, cx).mb(px(8.))));
        for (i, &id) in self.find.ids(tab).iter().take(4).enumerate() {
            let t = &self.player.tracks[id];
            let cmd = self.search_play(tab, id);
            let playing = matches!(cmd, Cmd::Toggle) && self.player.playing;
            let item = row()
                .id(("preview-song", tab as usize * 4 + i))
                .debug_selector(move || format!("preview-{tab:?}-{i}"))
                .relative()
                .group("preview-song")
                .rounded(px(6.))
                .when(self.column_preview() == Some(Preview::Track(id)), |s| {
                    s.bg(rgb(LINE))
                })
                .hover(|s| s.bg(rgba(0xffffff1a)))
                .w_full()
                .h(px(if compact { COMPACT_ROW } else { ROW }))
                .flex_none()
                .px(px(if compact { 12. } else { 6. }))
                .gap(px(if compact { 12. } else { 10. }))
                .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                    if tab == Tab::Episodes {
                        let open = s.card_command(Preview::Track(id), Cmd::Go(Page::Episode(id)));
                        s.dispatch(open, w, cx)
                    } else if e.click_count() == 2 {
                        s.dispatch(cmd, w, cx)
                    } else if s.can_preview() {
                        s.dispatch(Cmd::Preview(Some(Preview::Track(id))), w, cx)
                    }
                }))
                .child(
                    div()
                        .relative()
                        .size(px(cover_size))
                        .flex_none()
                        .child(track_art(t, cover_size))
                        .when(!t.unavailable(), |s| {
                            s.child(
                                clickable("preview-play", cmd, cx)
                                    .absolute()
                                    .inset_0()
                                    .justify_center()
                                    .bg(rgba(0x00000088))
                                    .opacity(0.)
                                    .group_hover("preview-song", |s| s.opacity(1.))
                                    .child(icon(if playing { "pause" } else { "play" }, 17., INK)),
                            )
                        }),
                )
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .child(label(
                            t.title.clone(),
                            if compact { 16. } else { 15. },
                            if t.unavailable() {
                                SUB
                            } else if id == self.player.current {
                                GREEN
                            } else {
                                INK
                            },
                        ))
                        .child(
                            row()
                                .min_w_0()
                                .when(t.unavailable(), |s| {
                                    s.child(unavailable_badge(true).mr(px(4.)))
                                })
                                .when(t.explicit == Some(true), |s| {
                                    s.child(explicit_badge().mr(px(4.)))
                                })
                                .when(compact && tab == Tab::Tracks, |s| {
                                    s.child(label(tr::track_by(""), 14., SUB).flex_none())
                                })
                                .child(artist_line(
                                    t,
                                    Some((id, cx)),
                                    if compact { 14. } else { 13. },
                                    SUB,
                                    None,
                                )),
                        ),
                )
                .when(tab == Tab::Episodes, |s| {
                    s.child(
                        episodes::save(id, self.likes.contains(&id), cx).when(compact, |s| {
                            s.group_hover("preview-song", |s| s.mr(px(44.)))
                        }),
                    )
                })
                .when(tab == Tab::Tracks, |s| {
                    s.child(heart(id, self.likes.contains(&id), cx).when(compact, |s| {
                        s.group_hover("preview-song", |s| s.mr(px(44.)))
                    }))
                })
                .when(!compact, |s| {
                    s.child(label(t.display_duration(), 13., SUB).flex_none())
                })
                .child(
                    button("more", "more", 17., SUB, Cmd::Open(Popup::Track(id)), cx)
                        .when(compact, |s| s.absolute().right(px(4.)).top(px(16.)))
                        .opacity(0.)
                        .group_hover("preview-song", |s| s.opacity(1.)),
                );
            list = list.child(track_menu(item, id, cx));
        }
        list
    }
}

fn section_heading(tab: Tab, cx: &Cx) -> Div {
    row()
        .h(px(36.))
        .w_full()
        .child(
            clickable(("section", tab as usize), Cmd::SearchTab(tab), cx)
                .child(bold(tab.label(), 23., INK).hover_underline(None)),
        )
        .child(space())
        .child(
            clickable(("see-all", tab as usize), Cmd::SearchTab(tab), cx)
                .debug_selector(move || format!("see-all-{tab:?}"))
                .child(bold(tr::show_all(), 13., SUB).hover_underline(None)),
        )
}

fn forget(i: usize, cx: &Cx) -> Stateful<Div> {
    button("forget", "close", 15., INK, Cmd::ForgetSearch(i), cx)
        .debug_selector(move || format!("forget-search-{i}"))
        .tooltip(|_, cx| cx.new(|_| Tip(tr::forget_search())).into())
}

fn clear_searches(cx: &Cx) -> Stateful<Div> {
    clickable("clear-searches", Cmd::Open(Popup::ClearSearches), cx)
        .debug_selector(|| "clear-searches".into())
        .rounded_full()
        .border_1()
        .border_color(rgb(0x777777))
        .hover(|s| s.border_color(rgb(INK)))
        .h(px(32.))
        .px(px(16.))
        .child(bold(tr::clear_searches(), 13., INK))
}
