use super::*;
use crate::search::Tab;
use discover::Grid;

const TOP: f32 = 252.;
const ROW: f32 = 52.;

impl Spot {
    pub(super) fn search_page(
        &mut self,
        width: f32,
        h: f32,
        window: &mut Window,
        cx: &mut Cx,
    ) -> Div {
        let grid = Grid::new(width);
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
                    .child(skeleton::block(8.).w_full().h(px(208.)).flex_none())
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

        // Pack whole filter chips, including on narrow windows with both sidebars open.
        let mut filters = col().gap(px(8.)).px(px(24.)).pt(px(16.)).flex_none();
        let mut line = row().gap(px(8.));
        let mut used = 0.;
        let mut bar = 64.;
        for tab in std::iter::once(Tab::All).chain(Tab::CATEGORIES) {
            if tab != Tab::All && self.find.ids(tab).is_empty() {
                continue;
            }
            let size = text_width(tab.label(), 13., window).ceil() + 28.;
            if used > 0. && used + size > width - 48. {
                filters = filters.child(line);
                line = row().gap(px(8.));
                bar += 40.;
                used = 0.;
            }
            used += size + 8.;
            line = line.child(
                pill(
                    ("search-tab", tab as usize),
                    tab.label(),
                    self.find.tab == tab,
                    Cmd::SearchTab(tab),
                    cx,
                )
                .debug_selector(move || format!("search-{tab:?}"))
                .flex_none(),
            );
        }
        let h = (h - bar).max(0.);
        let filters = filters.child(line).h(px(bar));
        let tab = self.find.tab;
        let mut v = viewport(Pane::Main, h, cx);
        if tab == Tab::All {
            v = self.mixed_results(v, &grid, best, width, h, cx);
        } else {
            let ids = self.find.ids(tab);
            let stride = if self.player.prefs.settings.dense {
                40.
            } else {
                56.
            };
            let step = grid.d + 90.;
            let rows = ids.len().div_ceil(grid.columns);
            let end = if tab.songs() {
                51. + ids.len() as f32 * stride
            } else {
                rows as f32 * step
            };
            let m = &mut self.motion[0];
            m.constrain(end + if self.find.more() { 76. } else { 18. }, h);
            if tab.songs()
                && std::mem::take(&mut self.reveal_selection)
                && let Some(i) = self.selected
            {
                m.show();
                m.jump(51. + (i as f32 + 0.5) * stride - h * 0.55);
            }
            let y = m.y;
            if tab.songs() {
                v = v.child(self.table(width, h, -y, stride, window, cx));
            } else {
                for r in scroll::visible(-y, h, step, rows) {
                    v = v.child(self.search_cards(&grid, tab, r, r as f32 * step - y, cx));
                }
            }
            if self.find.more() && end - y < h {
                let mut more = row().gap(px(12.)).px(px(24.)).h_full();
                if self.find.pending.is_some() {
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

    fn search_landing(&mut self, g: &Grid, h: f32, cx: &mut Cx) -> Div {
        let terms = &self.find.recent;
        let top = if terms.is_empty() {
            0.
        } else {
            74. + terms.len() as f32 * 46.
        };
        let recent = !self.player.recent.is_empty();
        let m = &mut self.motion[0];
        m.constrain(top + if recent { g.height + 16. } else { 0. }, h);
        let y = m.y;
        let mut v = viewport(Pane::Main, h, cx);
        if !terms.is_empty() {
            v = v.child(
                at(16. - y, 38.)
                    .px(px(24.))
                    .child(bold(tr::recent_searches(), 23., INK)),
            );
            for (i, q) in terms.iter().enumerate() {
                v = v.child(
                    at(54. + i as f32 * 46. - y, 46.).px(px(12.)).child(
                        action(("recent-term", i), Cmd::SearchTerm(Some(i)), cx)
                            .px(px(12.))
                            .gap(px(14.))
                            .size_full()
                            .child(icon("search", 19., SUB))
                            .child(label(q.clone(), 16., INK).min_w_0().flex_1())
                            .child(button(
                                "forget",
                                "close",
                                16.,
                                SUB,
                                Cmd::ForgetSearch(i),
                                cx,
                            )),
                    ),
                );
            }
        }
        if recent {
            v = v.child(self.shelf(g, top + 12. - y, 3, &self.player.catalog.recent, h, cx));
        } else if terms.is_empty() {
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
        let mut cards = at(y, g.d + 88.).flex().px(px(12.)).items_start();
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
        let split = has_tracks && width >= 700.;
        let left = if split {
            ((width - 64.) * 0.41).floor()
        } else {
            width - 48.
        };
        let tracks_y = if split { 0. } else { TOP + 18. };
        let top = if !has_tracks || split {
            TOP
        } else {
            tracks_y + 44. + ROW * self.rows.len().min(4) as f32
        };
        let mut sections = Vec::new();
        let mut end = top + 24.;
        for tab in Tab::CATEGORIES {
            let ids = self.find.ids(tab);
            if tab == Tab::Tracks || ids.is_empty() {
                continue;
            }
            let extent = if tab == Tab::Episodes {
                64. + ROW * ids.len().min(4) as f32
            } else {
                g.height + 8.
            };
            sections.push((tab, end, extent));
            end += extent;
        }
        self.motion[0].constrain(end, h);
        let y = self.motion[0].y;
        if y < TOP {
            v = v.child(
                at(-y, TOP)
                    .left(px(24.))
                    .w(px(left))
                    .child(bold(
                        tr::top_result(),
                        if left < 282. { 20. } else { 23. },
                        INK,
                    ))
                    .child(at(44., ROW * 4.).child(self.best_card(best, cx))),
            );
        }
        if has_tracks && y < top && tracks_y - y < h {
            let x = if split { left + 48. } else { 24. };
            v = v.child(
                at(tracks_y - y, TOP)
                    .left(px(x))
                    .w(px(width - x - 24.))
                    .child(self.song_preview(Tab::Tracks, cx)),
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
                        .child(self.song_preview(tab, cx)),
                )
            } else {
                let ids = self.find.ids(tab);
                let strip = strip::CardStrip::new(
                    &self.find.strips[tab as usize],
                    g,
                    8 + tab as usize,
                    ids.len(),
                );
                if start + 36. + g.d / 2. < h
                    && strip.near_end()
                    && self.find.has_more(tab)
                    && self.find.pending.is_none()
                    && self.find.error.is_none()
                    && self.live.is_some()
                {
                    let weak = cx.weak_entity();
                    cx.defer(move |cx| {
                        let _ = weak.update(cx, |s, cx| {
                            if s.page == Page::Search
                                && s.find.tab == Tab::All
                                && s.find.has_more(tab)
                                && s.find.pending.is_none()
                                && s.find.error.is_none()
                            {
                                s.load_search_tab(tab);
                                cx.notify();
                            }
                        });
                    });
                }
                let mut head = strip.controls(section_heading(tab, cx).gap(px(5.)), cx);
                if self.find.pending.as_ref().is_some_and(|q| q.tab == tab) {
                    head = head.child(skeleton::block(12.).size(px(24.)));
                }
                v.child(
                    at(start, g.height)
                        .child(at(0., 36.).px(px(24.)).child(head))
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
            Cmd::PlayEpisode(id)
        } else {
            self.rows
                .iter()
                .position(|&i| i == id)
                .map(Cmd::Choose)
                .unwrap_or(Cmd::SearchTab(Tab::Tracks))
        }
    }

    fn best_card(&self, (tab, id): (Tab, Id), cx: &Cx) -> Stateful<Div> {
        let p = &self.player;
        let (cover, title, caption, cmd, play) = if tab.songs() {
            let t = &p.tracks[id];
            let cmd = self.search_play(tab, id);
            let caption = if tab == Tab::Tracks {
                tr::track_by(&t.artist)
            } else {
                t.artist.clone()
            };
            let open = if tab == Tab::Tracks {
                Cmd::Visit(id, Destination::Album)
            } else {
                cmd
            };
            (track_art(t, 94.), t.title.clone(), caption, open, Some(cmd))
        } else {
            let m = &p.catalog.entries[id].item;
            let cmd = Cmd::Go(Page::Media(id));
            let play = (m.kind.context() || matches!(m.kind, Kind::Artist | Kind::Dj))
                .then_some(Cmd::PlayFrom(Page::Media(id), None));
            let caption = if m.kind == Kind::Audiobook {
                tr::audiobook_spotify()
            } else {
                m.kind.title()
            };
            (
                discover::picture(m, 94., self.live.is_some()),
                m.name.clone(),
                caption.into(),
                cmd,
                play,
            )
        };
        let slot = Slot::Tile(0);
        let amount = self.play_motion.amount(slot);
        let card = clickable("best-match", cmd, cx)
            .debug_selector(|| "best-match".into())
            .relative()
            .size_full()
            .flex_col()
            .items_start()
            .bg(rgb(0x181818))
            .hover(|s| s.bg(rgb(0x262626)))
            .p(px(18.))
            .rounded(px(9.))
            .child(cover)
            .child(space())
            .child(bold(title, 27., INK).w_full().hover_underline(None))
            .child(label(caption, 14., SUB).mt(px(3.)).w_full())
            .when(play.is_some(), |s| self.play_motion.watch(s, slot))
            .when_some(play.filter(|_| amount > 0.), |s, play| {
                let playing = p.playing
                    && (matches!(play, Cmd::Toggle)
                        || matches!(play,Cmd::PlayFrom(page,_) if p.source==page));
                s.child(
                    clickable("best-play", if playing { Cmd::Toggle } else { play }, cx)
                        .absolute()
                        .right(px(16.))
                        .bottom(px(16. - 10. * (1. - amount)))
                        .opacity(amount)
                        .size(px(48.))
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

    fn song_preview(&self, tab: Tab, cx: &Cx) -> Div {
        let mut list = col().w_full().child(section_heading(tab, cx).mb(px(8.)));
        for (i, &id) in self.find.ids(tab).iter().take(4).enumerate() {
            let t = &self.player.tracks[id];
            let cmd = self.search_play(tab, id);
            let playing = matches!(cmd, Cmd::Toggle) && self.player.playing;
            let item = row()
                .id(("preview-song", tab as usize * 4 + i))
                .group("preview-song")
                .rounded(px(6.))
                .hover(|s| s.bg(rgba(0xffffff1a)))
                .w_full()
                .h(px(ROW))
                .px(px(6.))
                .gap(px(10.))
                .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                    if e.click_count() == 2 {
                        s.dispatch(cmd, w, cx)
                    }
                }))
                .child(
                    div()
                        .relative()
                        .size(px(40.))
                        .flex_none()
                        .child(track_art(t, 40.))
                        .child(
                            clickable("preview-play", cmd, cx)
                                .absolute()
                                .inset_0()
                                .justify_center()
                                .bg(rgba(0x00000088))
                                .opacity(0.)
                                .group_hover("preview-song", |s| s.opacity(1.))
                                .child(icon(if playing { "pause" } else { "play" }, 17., INK)),
                        ),
                )
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .child(label(
                            t.title.clone(),
                            15.,
                            if id == self.player.current {
                                GREEN
                            } else {
                                INK
                            },
                        ))
                        .child(artist_links(t, Some((id, cx)))),
                )
                .when(tab == Tab::Tracks, |s| {
                    s.child(heart(id, self.likes.contains(&id), cx))
                })
                .child(label(duration(t.seconds), 13., SUB).flex_none())
                .child(button(
                    "more",
                    "more",
                    17.,
                    SUB,
                    Cmd::Open(Popup::Track(id)),
                    cx,
                ));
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
                .child(bold(tr::show_all(), 13., SUB).hover_underline(None)),
        )
}
