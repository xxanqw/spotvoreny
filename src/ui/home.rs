use super::*;
use catalog::PageData;
use discover::{Grid, picture};
use std::collections::HashSet;

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(crate) enum HomeFilter {
    #[default]
    All,
    Music,
    Shows,
    Books,
}
impl HomeFilter {
    fn accepts(self, kind: Kind) -> bool {
        match self {
            Self::All => true,
            Self::Music => !matches!(kind, Kind::Show | Kind::Audiobook),
            Self::Shows => kind == Kind::Show,
            Self::Books => kind == Kind::Audiobook,
        }
    }
}

impl Spot {
    fn shortcuts(&self, count: usize) -> Vec<Page> {
        let c = &self.player.catalog;
        let mut pages = Vec::with_capacity(count);
        let mut seen = HashSet::new();
        for &page in &c.shortcuts {
            let (uri, kind) = match page {
                Page::Liked => (catalog::LIKED_URI, Kind::Playlist),
                Page::List(i) if i < self.player.prefs.playlists.len() => {
                    (self.player.prefs.playlists[i].uri.as_str(), Kind::Playlist)
                }
                Page::Media(n) => {
                    let item = &c.entries[n].item;
                    (item.uri.as_str(), item.kind)
                }
                _ => continue,
            };
            if self.home_filter.accepts(kind) && (uri.is_empty() || seen.insert(uri)) {
                pages.push(page);
                if pages.len() == count {
                    break;
                }
            }
        }
        pages
    }

    pub(crate) fn home_cards<'a>(&'a self, data: &'a PageData) -> impl Iterator<Item = usize> + 'a {
        data.ids.iter().copied().filter(|&n| {
            self.home_filter
                .accepts(self.player.catalog.entries[n].item.kind)
        })
    }

    fn home_rows(&self) -> Vec<(usize, &PageData)> {
        self.player
            .catalog
            .sections
            .iter()
            .enumerate()
            .filter(|(_, (_, data))| self.home_cards(data).next().is_some())
            .map(|(i, (_, data))| (10 + i, data))
            .collect()
    }

    pub(super) fn home(&mut self, width: f32, h: f32, window: &mut Window, cx: &mut Cx) -> Div {
        use HomeFilter::*;
        let cols = if width >= 700. { 4 } else { 2 };
        let compact = cols == 2 && h < 400.;
        let height = if compact { 40. } else { 50. };
        let step = height + 8.;
        let order = self.shortcuts(8);
        let quick = if self.player.catalog.home.busy && order.is_empty() && self.home_filter == All
        {
            8
        } else {
            order.len()
        };
        let top = 72. + quick.div_ceil(cols) as f32 * step;
        let setup = self.live.as_ref().is_some_and(|l| !l.metadata_ready);
        let grid = Grid::new(width);
        let p = &self.player;
        let catalog = &p.catalog;
        let rows = self.home_rows();
        let tiles: Vec<_> = catalog
            .features
            .iter()
            .filter(|(_, n)| self.home_filter.accepts(catalog.entries[*n].item.kind))
            .collect();
        let mut layout = Vec::new();
        let mut cursor = top + if setup { 92. } else { 0. };
        for (r, data) in rows {
            let expanded = self.expanded_shelf == Some(r);
            let height = if expanded {
                grid.shelf_height(self.home_cards(data).count(), data)
            } else {
                grid.height
            };
            layout.push((r, cursor, height));
            cursor += height;
        }
        let empty = layout.is_empty() && tiles.is_empty() && order.is_empty();
        if empty && !setup {
            cursor += 120.;
        }
        let tile_width = (width - 64.) / 2.;
        let tile_step = (tile_width * 1.24).clamp(285., 570.) + 42.;
        let tile_top = cursor;
        let end = tile_top + tiles.len().div_ceil(2) as f32 * tile_step;
        self.motion[0].constrain(end + 20., h);
        let y = self.motion[0].y;
        let mut v = viewport(Pane::Main, h, cx).debug_selector(|| "home-feed".into());
        if y < top + 195. {
            let selected = match self.play_motion.target.get() {
                Some(Slot::Shortcut(i)) => order.get(i),
                _ => order.first(),
            };
            let tone = selected
                .and_then(|page| match *page {
                    Page::List(i) => {
                        let pl = &p.prefs.playlists[i];
                        cover_tone(&pl.image, pl.art, self.live.is_some(), window, cx)
                    }
                    Page::Media(i) => {
                        let m = &catalog.entries[i].item;
                        cover_tone(&m.image, m.art, self.live.is_some(), window, cx)
                    }
                    Page::Liked => Some(0x413782ff),
                    _ => None,
                })
                .unwrap_or(0x304966ff);
            v = v.child(at(-y, top + 195.).child(gradient(180., tone, 0x121212ff)));
        }
        let w = (width - 40.) / cols as f32;
        if y < top {
            for i in order.len()..quick {
                v = v.child(
                    row()
                        .absolute()
                        .left(px(24. + (i % cols) as f32 * w))
                        .top(px(60. - y + (i / cols) as f32 * step))
                        .h(px(height))
                        .w(px(w - 8.))
                        .rounded(px(6.))
                        .bg(rgba(0xffffff0d))
                        .gap(px(10.))
                        .child(skeleton::block(6.).size(px(height)))
                        .child(skeleton::line(0.5, 13.)),
                );
            }
            for (i, &page) in order.iter().take(quick).enumerate() {
                let (title, cover) = library_art(p, page, height, self.live.is_some());
                let title = title.to_owned();
                let slot = Slot::Shortcut(i);
                let amount = self.play_motion.amount(slot);
                let playable = !matches!(page,Page::Media(n) if matches!(catalog.entries[n].item.kind,Kind::Show | Kind::Audiobook));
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
                    .top(px(60. - y + (i / cols) as f32 * step))
                    .bg(rgba(0xffffff18))
                    .hover(|e| e.bg(rgba(0xffffff32)))
                    .h(px(height))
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
                    .when(playable && amount > 0., |s| {
                        s.child(
                            card_play(slot, amount, page, None, p, cx)
                                .bottom(px((height - 38.) * 0.5 - (1. - amount) * 6.)),
                        )
                    }),
                );
            }
        }

        if setup && y < top + 92. {
            v = v.child(
                at(top - y, 76.).px(px(24.)).child(
                    row()
                        .size_full()
                        .gap(px(10.))
                        .px(px(14.))
                        .rounded(px(9.))
                        .bg(rgba(0xffffff0e))
                        .child(
                            label(tr::home_requires_session(), 14., INK)
                                .flex_1()
                                .whitespace_normal(),
                        )
                        .child(
                            pill(
                                "setup-session",
                                tr::setup(),
                                true,
                                Cmd::SettingsTab(SettingsTab::Connections),
                                cx,
                            )
                            .flex_none(),
                        ),
                ),
            );
        }
        if empty && !setup {
            let text = match self.home_filter {
                Shows => tr::no_podcasts(),
                Books => tr::no_books(),
                _ => tr::no_shelves(),
            };
            v = v.child(
                at(tile_top - y - 120., 96.)
                    .px(px(24.))
                    .child(if catalog.home.busy {
                        skeleton::line(0.65, 20.).debug_selector(|| "loading-home".into())
                    } else if let Some(error) = catalog.home.error {
                        let (message, action, cmd) =
                            discover::recovery(error, Target::Home(crate::i18n::current()));
                        col()
                            .gap(px(14.))
                            .items_start()
                            .child(bold(message, 18., INK))
                            .child(pill("retry-home", action, true, cmd, cx))
                    } else {
                        col()
                            .gap(px(14.))
                            .items_start()
                            .child(bold(text, 18., INK))
                            .child(pill(
                                "find-media",
                                tr::go_search(),
                                true,
                                Cmd::Go(Page::Search),
                                cx,
                            ))
                    }),
            );
        }
        for (r, offset, height) in layout {
            let pos = offset - y;
            if pos >= h || pos + height <= 0. {
                continue;
            }
            v = v.child(self.shelf(&grid, pos, r, &catalog.sections[r - 10].1, h, cx));
        }
        let rows = scroll::visible(tile_top - y, h, tile_step, tiles.len().div_ceil(2));
        for row in rows {
            for col in 0..2 {
                let i = row * 2 + col;
                let Some(&(heading, n)) = tiles.get(i) else {
                    break;
                };
                let left = 24. + col as f32 * (tile_width + 16.);
                let top = tile_top - y + row as f32 * tile_step;
                v = v
                    .child(
                        label(heading.clone(), 13., SUB)
                            .absolute()
                            .top(px(top))
                            .left(px(left))
                            .w(px(tile_width)),
                    )
                    .child(
                        self.discovery_tile(*n, tile_width, tile_step - 50., cx)
                            .absolute()
                            .top(px(top + 24.))
                            .left(px(left)),
                    );
            }
        }
        let mut filters = row().gap(px(7.)).px(px(24.));
        for (id, name, tab) in [
            ("home-all", tr::all(), All),
            ("home-music", tr::music(), Music),
            ("home-podcasts", tr::podcasts(), Shows),
            ("home-books", tr::audiobooks(), Books),
        ] {
            filters = filters.child(
                pill(id, name, self.home_filter == tab, Cmd::HomeFilter(tab), cx)
                    .debug_selector(move || id.into())
                    .when(width < 475., |s| s.px(px(9.))),
            );
        }

        let header = at(0., 60.)
            .block_mouse_except_scroll()
            .pt(px(14.))
            .when(y > 0., |s| {
                s.bg(rgba(0x12121200 | (255. * (y / 24.).min(1.)) as u32))
            })
            .child(filters);
        panel(width).child(
            v.child(header)
                .child(thumb(&self.motion[0], h, Pane::Main, cx)),
        )
    }

    fn discovery_tile(&self, n: usize, w: f32, h: f32, cx: &Cx) -> Stateful<Div> {
        let p = &self.player;
        let item = &p.catalog.entries[n].item;
        let page = Page::Media(n);
        let slot = Slot::Feature(n);
        let playable = item.kind.context() || matches!(item.kind, Kind::Dj | Kind::Artist);
        let amount = if playable {
            self.play_motion.amount(slot)
        } else {
            0.
        };
        let radius = px(PANEL_RADIUS);
        let image = if item.image.is_empty() {
            ImageSource::Resource(Resource::Embedded(format!("c{}.webp", item.art).into()))
        } else {
            square_art(&item.image, w)
        };
        let card = page_menu(clickable(("feature", n), Cmd::Go(page), cx), p, page, cx);
        card.when(playable, |el| self.play_motion.watch(el, slot))
            .debug_selector(move || format!("feature-{n}"))
            .w(px(w))
            .h(px(h))
            .rounded(radius)
            .overflow_hidden()
            .bg(rgb(0x242424))
            .when(self.live.is_none() || !item.image.is_empty(), |s| {
                s.child(
                    img(image)
                        .id("feature-bg")
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .rounded(radius),
                )
            })
            .child(at(0., 145.).child(gradient(180., 0x000000e0, 0x00000000)))
            .child(at(h - 126., 126.).child(gradient(0., 0x000000ed, 0x00000000)))
            .child(
                row()
                    .absolute()
                    .left(px(14.))
                    .right(px(14.))
                    .top(px(14.))
                    .gap(px(12.))
                    .child(picture(
                        item,
                        if w < 245. { 38. } else { 54. },
                        self.live.is_some(),
                    ))
                    .child(
                        bold(item.name.clone(), if w < 245. { 15. } else { 20. }, INK)
                            .flex_1()
                            .min_w_0()
                            .whitespace_normal()
                            .line_clamp(2),
                    ),
            )
            .child(
                label(item.subtitle_text(), 13., INK)
                    .whitespace_normal()
                    .line_clamp(2)
                    .absolute()
                    .left(px(16.))
                    .bottom(px(18.))
                    .right(px(if amount > 0. { 62. } else { 16. })),
            )
            .when(amount > 0., |s| {
                s.child(card_play(slot, amount, page, None, p, cx))
            })
            .child(corners_on(BG))
    }
}

#[cfg(test)]
mod tests {
    use super::{Page, PageData, Player, Spot};
    use gpui::{Modifiers, TestAppContext, px, size};

    #[gpui::test]
    fn home_keeps_real_recommendations_in_pairs(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            let c = &mut p.catalog;
            c.features = (0..3).map(|id| ("Made for you".into(), id)).collect();
            c.sections.clear();
            p.recent.clear();
            let mut spot = Spot::new(w, cx, p);
            spot.page = Page::Home;
            spot
        });
        for width in [1920., 1360., 760.] {
            cx.simulate_resize(size(px(width), px(1100.)));
            cx.run_until_parked();
            let left = cx.debug_bounds("feature-0").unwrap();
            let right = cx.debug_bounds("feature-1").unwrap();
            let next = cx.debug_bounds("feature-2").unwrap();
            let feed = cx.debug_bounds("home-feed").unwrap();
            assert_eq!(left.top(), right.top());
            assert!(left.right() < right.left() && right.right() < feed.right());
            assert_eq!(next.left(), left.left());
            assert!(next.top() > left.bottom());
        }
        let center = cx.debug_bounds("feature-1").unwrap().center();
        cx.simulate_click(center, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::Media(1));
    }

    #[gpui::test]
    fn home_keeps_spotify_sections_in_server_order(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            let c = &mut p.catalog;
            let ids = &c.sections[0].1.ids;
            let section = |ids| {
                (
                    "Mix".into(),
                    PageData {
                        ids,
                        ..Default::default()
                    },
                )
            };
            c.sections = vec![
                section(vec![ids[2], ids[1]]),
                section(vec![ids[2], ids[1], c.sections[2].1.ids[0]]),
                section(vec![ids[2], ids[1], c.sections[2].1.ids[1]]),
            ];
            Spot::new(w, cx, p)
        });
        spot.read_with(cx, |s, _| {
            let dynamic: Vec<_> = s.home_rows().into_iter().map(|(r, _)| r).collect();
            assert_eq!(dynamic, [10, 11, 12]);
        });
    }
}
