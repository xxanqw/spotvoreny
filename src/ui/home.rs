use super::*;
use catalog::PageData;
use discover::{Grid, picture};
use std::collections::HashSet;
use std::time::Instant;

pub(super) struct Tint {
    from: u32,
    to: u32,
    start: Instant,
}

impl Tint {
    // Retarget from the color on screen when crossing several shortcuts.
    fn frame(slot: &mut Option<Self>, color: u32, now: Instant) -> (u32, bool) {
        let state = slot.get_or_insert(Self {
            from: color,
            to: color,
            start: now,
        });
        let t = (now.saturating_duration_since(state.start).as_secs_f32() / 0.4).min(1.);
        let current = if t >= 1. || state.from == state.to {
            state.to
        } else {
            u32::from(rgba(state.from).blend(Rgba {
                a: t * (2. - t),
                ..rgba(state.to)
            }))
        };
        if color != state.to {
            *state = Self {
                from: current,
                to: color,
                start: now,
            };
        }
        (current, current != color)
    }
}

// The server supplies a localized heading including the display name. Keep
// that wording, and only split it at a complete name on the end of the line.
fn personal_title<'a>(heading: &'a str, profile: &'a str) -> Option<(&'a str, &'a str)> {
    let profile = profile.trim();
    let prefix = heading.trim().strip_suffix(profile)?;
    (!profile.is_empty() && prefix.ends_with(char::is_whitespace) && !prefix.trim().is_empty())
        .then(|| (prefix.trim_end(), profile))
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(crate) enum HomeFilter {
    #[default]
    All,
    Music,
    Shows,
    Books,
}
impl HomeFilter {
    pub(super) fn accepts(self, kind: Kind) -> bool {
        match self {
            Self::All => true,
            Self::Music => !matches!(kind, Kind::Show | Kind::Audiobook),
            Self::Shows => kind == Kind::Show,
            Self::Books => kind == Kind::Audiobook,
        }
    }
}

impl Spot {
    pub(super) fn home_heading(&self, row: usize) -> Option<(&str, &str)> {
        if self.page != Page::Home || row < 10 {
            return None;
        }
        let title = &self.player.catalog.sections[row - 10].0;
        personal_title(title, &self.live.as_ref()?.profile)
    }

    pub(super) fn shortcuts(&self, count: usize) -> Vec<Page> {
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
        let cols = if width >= 784. { 4 } else { 2 };
        let compact = cols == 2 && h < 400.;
        let inset = if width < 440. { 24. } else { 40. };
        let header = if compact { 54. } else { 68. };
        let height = if compact { 36. } else { 48. };
        let step = height + 8.;
        let order = self.shortcuts(8);
        let quick = if self.player.catalog.home.busy && order.is_empty() && self.home_filter == All
        {
            8
        } else {
            order.len()
        };
        let top = header
            + quick.div_ceil(cols) as f32 * step
            + if compact || quick == 0 { 8. } else { 22. };
        let setup = self.live.as_ref().is_some_and(|l| !l.metadata_ready);
        let grid = Grid::home(width, inset, false);
        let expanded_grid = Grid::home(width, inset, true);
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
            if self.home_heading(r).is_some() {
                cursor += 22.;
            }
            let expanded = self.expanded_shelf == Some(r);
            let height = if expanded {
                expanded_grid.shelf_height(self.home_cards(data).count(), data)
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
        let tile_width = (width - inset * 2. - 16.) / 2.;
        let tile_step = (tile_width * 1.24).clamp(285., 570.) + 42.;
        let tile_top = cursor;
        let end = tile_top + tiles.len().div_ceil(2) as f32 * tile_step;
        self.motion[0].constrain(end + 20., h);
        let y = self.motion[0].y;
        let mut v = viewport(Pane::Main, h, cx).debug_selector(|| "home-feed".into());
        if y < 264. {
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
                .unwrap_or(0x333333ff);
            let (tone, moving) = Tint::frame(&mut self.play_motion.tint, tone, Instant::now());
            if moving {
                window.request_animation_frame();
            }
            v = v.child(
                at(-y, 264.)
                    .child(gradient(180., tone, 0x121212ff))
                    .opacity(0.4),
            );
        }
        let w = (width - 2. * inset + 8.) / cols as f32;
        if y < top {
            for i in order.len()..quick {
                v = v.child(
                    row()
                        .absolute()
                        .left(px(inset + (i % cols) as f32 * w))
                        .top(px(header - y + (i / cols) as f32 * step))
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
                let playable = !matches!(page,Page::Media(n) if catalog.entries[n].item.kind == Kind::Audiobook);
                let cmd = self.card_command(Preview::Page(page), Cmd::Go(page));
                v = v.child(
                    page_menu(
                        self.play_motion
                            .watch(clickable(("quick", i), cmd, cx), slot),
                        p,
                        page,
                        cx,
                    )
                    .debug_selector(|| format!("shortcut-{i}"))
                    .absolute()
                    .left(px(inset + (i % cols) as f32 * w))
                    .top(px(header - y + (i / cols) as f32 * step))
                    .rounded(px(4.))
                    .bg(rgba(0xffffff17))
                    .when(self.column_preview() == Some(Preview::Page(page)), |s| {
                        s.bg(rgba(0xffffff36))
                    })
                    .hover(|e| e.bg(rgba(0xffffff32)))
                    .h(px(height))
                    .w(px(w - 8.))
                    .overflow_hidden()
                    .gap(px(8.))
                    .pr(px(8.))
                    .child(cover)
                    .child(
                        bold(title, 14., INK)
                            .flex_1()
                            .min_w_0()
                            .whitespace_normal()
                            .line_clamp(2)
                            .hover_underline(None),
                    )
                    .when(playable && amount > 0., |s| {
                        s.child(
                            card_play(slot, amount, page, None, p, cx)
                                .bottom(px((height - 32.) * 0.5 - (1. - amount) * 6.)),
                        )
                    }),
                );
            }
        }

        if setup && y < top + 92. {
            v = v.child(
                at(top - y, 76.).px(px(inset)).child(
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
                    .px(px(inset))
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
            if pos >= h + 22. || pos + height <= 0. {
                continue;
            }
            let cards = if self.expanded_shelf == Some(r) {
                &expanded_grid
            } else {
                &grid
            };
            v = v.child(self.shelf(cards, pos, r, &catalog.sections[r - 10].1, h, cx));
        }
        let rows = scroll::visible(tile_top - y, h, tile_step, tiles.len().div_ceil(2));
        for row in rows {
            for col in 0..2 {
                let i = row * 2 + col;
                let Some(&(heading, n)) = tiles.get(i) else {
                    break;
                };
                let left = inset + col as f32 * (tile_width + 16.);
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
        let mut filters = row().gap(px(8.)).px(px(inset));
        for (id, name, tab) in [
            ("home-all", tr::all(), All),
            ("home-music", tr::music(), Music),
            ("home-podcasts", tr::podcasts(), Shows),
            ("home-books", tr::audiobooks(), Books),
        ] {
            filters = filters.child(
                pill(id, name, self.home_filter == tab, Cmd::HomeFilter(tab), cx)
                    .debug_selector(move || id.into())
                    .when(self.home_filter != tab, |s| s.bg(rgba(0xffffff1a)))
                    .when(width < 475., |s| s.px(px(9.))),
            );
        }

        let header = at(0., header)
            .block_mouse_except_scroll()
            .pt(px(if compact { 11. } else { 20. }))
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
        let cmd = self.card_command(Preview::Page(page), Cmd::Go(page));
        let card = page_menu(clickable(("feature", n), cmd, cx), p, page, cx);
        card.when(playable, |el| self.play_motion.watch(el, slot))
            .debug_selector(move || format!("feature-{n}"))
            .w(px(w))
            .h(px(h))
            .rounded(radius)
            .overflow_hidden()
            .bg(rgb(0x242424))
            .when(self.column_preview() == Some(Preview::Page(page)), |s| {
                s.border_2().border_color(rgb(GREEN))
            })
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

    #[test]
    fn shortcut_tint_reverses_without_flashing_and_stops() {
        let mut state = None;
        let now = std::time::Instant::now();
        let mut frame = |color, ms| {
            super::Tint::frame(
                &mut state,
                color,
                now + std::time::Duration::from_millis(ms),
            )
        };
        let (red, blue) = (0xff0000ff, 0x0000ffff);
        assert_eq!(frame(red, 0), (red, false));
        assert_eq!(frame(blue, 10), (red, true));
        let mid = frame(blue, 210);
        assert_ne!(mid.0, red);
        assert_ne!(mid.0, blue);
        assert_eq!(mid.0 & 255, 255);
        assert_eq!(frame(red, 210), mid);
        assert_eq!(frame(red, 611), (red, false));
    }

    #[test]
    fn personal_heading_keeps_the_localized_prefix_and_multiword_name() {
        assert_eq!(
            super::personal_title("Спеціально для Ліна К.", "Ліна К."),
            Some(("Спеціально для", "Ліна К."))
        );
        assert_eq!(
            super::personal_title("Made For Alex", "Alex"),
            Some(("Made For", "Alex"))
        );
        assert_eq!(super::personal_title("Daily Mix", "ix"), None);
        assert_eq!(super::personal_title("New releases", ""), None);
        assert_eq!(super::personal_title("An artist", "An artist"), None);
    }

    #[gpui::test]
    fn home_keeps_fixed_covers_and_previews_the_next_card(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut s = Spot::new(w, cx, Player::demo());
            s.page = Page::Home;
            s.player.prefs.settings.instant_scroll = true;
            s
        });
        cx.simulate_resize(size(px(1440.), px(900.)));
        cx.run_until_parked();
        let feed = cx.debug_bounds("home-feed").unwrap();
        let first = cx.debug_bounds("card-10-0").unwrap();
        let fourth = cx.debug_bounds("card-10-3").unwrap();
        assert_eq!(first.size.width, px(178.));
        assert_eq!(first.left() + px(12.), feed.left() + px(40.));
        assert!(fourth.left() < feed.right() && fourth.right() > feed.right());
        let first_shortcut = cx.debug_bounds("shortcut-0").unwrap();
        let third = cx.debug_bounds("shortcut-2").unwrap();
        assert_eq!(third.top() - first_shortcut.top(), px(56.));
        let heading = cx.debug_bounds("shelf-title-10").unwrap();
        cx.simulate_click(heading.center(), Modifiers::default());
        cx.run_until_parked();
        assert_eq!(spot.read_with(cx, |s, _| s.expanded_shelf), Some(10));
        cx.simulate_click(heading.center(), Modifiers::default());
        cx.simulate_resize(size(px(1780.), px(900.)));
        cx.run_until_parked();
        assert_eq!(
            cx.debug_bounds("card-10-0").unwrap().size.width,
            first.size.width
        );
        assert_eq!(
            cx.debug_bounds("shortcut-2").unwrap().top(),
            first_shortcut.top()
        );
    }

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
