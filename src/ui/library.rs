//! Sorting, filtering and virtualized layouts for the library sidebar.
use super::*;

const HEAD: f32 = 68.;
const TOOLS: f32 = 82.;
const MENU_WIDTH: f32 = 208.;

impl LibrarySort {
    fn label(self) -> &'static str {
        match self {
            Self::Recent => tr::recent(),
            Self::Added => tr::date_added(),
            Self::Alphabetical => tr::alphabetical(),
            Self::Creator => tr::creator(),
        }
    }
}

impl LibraryView {
    fn label(self) -> &'static str {
        match self {
            Self::Compact => tr::compact(),
            Self::List => tr::list_view(),
            Self::CompactGrid => tr::compact_grid(),
            Self::Grid => tr::grid_view(),
        }
    }

    fn glyph(self, color: u32) -> Div {
        let n = match self {
            Self::Compact => return div().child(icon("compact", 18., color)),
            Self::List => return div().child(icon("list", 18., color)),
            Self::CompactGrid => 3,
            Self::Grid => 2,
        };
        let d = if n == 3 { 3. } else { 6. };
        col().gap(px(2.)).children((0..n).map(|_| {
            row().gap(px(2.)).children((0..n).map(|_| {
                div()
                    .size(px(d))
                    .when(n == 2, |v| v.border_1().border_color(rgb(color)))
                    .when(n == 3, |v| v.bg(rgb(color)))
            }))
        }))
    }
}

struct Layout {
    view: LibraryView,
    cols: usize,
    step: f32,
    stride: f32,
    art: f32,
}
impl Layout {
    fn new(width: f32, view: LibraryView) -> Self {
        let room = width - if width <= 72. { 8. } else { 16. };
        let cols = match view {
            LibraryView::Grid => ((room / 156.) as usize).max(2),
            LibraryView::CompactGrid => ((room / 82.) as usize).max(3),
            _ => 1,
        };
        let step = room / cols as f32;
        let (stride, art) = match view {
            LibraryView::List => (64., 48.),
            LibraryView::Compact => (36., 0.),
            LibraryView::Grid => (step + 52., step - 24.),
            LibraryView::CompactGrid => (step, step - 8.),
        };
        Self {
            view,
            cols,
            step,
            stride,
            art,
        }
    }
}

impl Spot {
    pub(crate) fn expanded_library(&self) -> bool {
        self.page == Page::Library && !self.live.as_ref().is_some_and(|l| l.full_lyrics)
    }

    fn library_view(&self) -> LibraryView {
        let prefs = &self.player.prefs.settings;
        if self.expanded_library() {
            prefs.expanded_library_view.unwrap_or(LibraryView::Grid)
        } else {
            prefs.library_view
        }
    }

    pub(super) fn library_sort(&self) -> LibrarySort {
        let sort = self.player.prefs.settings.library_sort;
        if sort == LibrarySort::Added && self.player.catalog.library_added.is_empty() {
            LibrarySort::Recent
        } else {
            sort
        }
    }

    pub(super) fn library_sort_menu(&self, height: f32, cx: &Cx) -> Stateful<Div> {
        let view = self.library_view();
        let mut menu = col()
            .id("library-sort-menu")
            .debug_selector(|| "menu".into())
            .absolute()
            .occlude()
            .shadow_lg()
            .rounded(px(6.))
            .bg(rgb(0x282828))
            .left((self.anchor.x - px(MENU_WIDTH)).max(px(8.)))
            .top((self.anchor.y + px(22.)).min(px(height - 306.)))
            .w(px(MENU_WIDTH))
            .p(px(4.))
            .child(bold(tr::sort(), 11., SUB).p(px(12.)));
        for sort in [
            LibrarySort::Recent,
            LibrarySort::Added,
            LibrarySort::Alphabetical,
            LibrarySort::Creator,
        ] {
            if sort == LibrarySort::Added && self.player.catalog.library_added.is_empty() {
                continue;
            }
            let on = sort == self.library_sort();
            menu = menu.child(
                action(("library-order", sort as usize), Cmd::SortLibrary(sort), cx)
                    .debug_selector(move || format!("library-order-{sort:?}"))
                    .h(px(40.))
                    .px(px(12.))
                    .child(
                        label(sort.label(), 14., if on { GREEN } else { INK })
                            .min_w_0()
                            .flex_1(),
                    )
                    .when(on, |v| v.child(icon("check", 16., GREEN))),
            );
        }
        let mut layouts = row().rounded(px(5.)).p(px(4.)).bg(rgb(0x202020));
        for mode in [
            LibraryView::Compact,
            LibraryView::List,
            LibraryView::CompactGrid,
            LibraryView::Grid,
        ] {
            let on = view == mode;
            layouts = layouts.child(
                action(("library-view", mode as usize), Cmd::ViewLibrary(mode), cx)
                    .debug_selector(move || format!("library-view-{mode:?}"))
                    .flex_1()
                    .h(px(32.))
                    .justify_center()
                    .when(on, |s| s.bg(rgb(0x393939)))
                    .child(mode.glyph(if on { GREEN } else { SUB }))
                    .tooltip(move |_, cx| cx.new(|_| Tip(mode.label())).into()),
            );
        }
        menu.child(settings::divider().mt(px(4.)))
            .child(bold(tr::view_as(), 11., SUB).p(px(12.)))
            .child(layouts)
    }

    fn library_tools(&self, width: f32, window: &Window, cx: &Cx) -> Div {
        let expanded = self.expanded_library();
        let searching = expanded
            || self.library_search.focus_handle(cx).is_focused(window)
            || !self.library_search.read(cx).content.is_empty();
        let view = self.library_view();
        let sort = self.library_sort().label();
        row()
            .flex_none()
            .w(px(width))
            .h(px(40.))
            .px(px(16.))
            .gap(px(8.))
            .child(div().min_w_0().flex_1().child(if searching {
                collections::search_field("library-search", &self.library_search, cx)
            } else {
                row()
                    .id("library-search")
                    .debug_selector(|| "library-search".into())
                    .size(px(32.))
                    .rounded_full()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(0x292929)))
                    .child(icon("search", 17., SUB))
                    .tooltip(|_, cx| cx.new(|_| Tip(tr::search())).into())
                    .on_click(cx.listener(|s, e: &ClickEvent, w, cx| {
                        if e.standard_click() {
                            s.library_search.focus_handle(cx).focus(w);
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }))
            }))
            .child(
                row()
                    .id("library-sort")
                    .debug_selector(|| "library-sort".into())
                    .cursor_pointer()
                    .gap(px(7.))
                    .h(px(32.))
                    .px(px(6.))
                    .rounded(px(5.))
                    .hover(|s| s.bg(rgb(0x292929)))
                    .when(expanded || !searching || width > 380., |v| {
                        v.child(label(sort, 14., SUB).max_w(px((width - 100.).min(132.))))
                    })
                    .child(view.glyph(SUB))
                    .tooltip(|_, cx| cx.new(|_| Tip(tr::sort())).into())
                    .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                        if e.standard_click() {
                            let left = s.panel_widths(f32::from(w.viewport_size().width));
                            let edge = if expanded {
                                left.0 + left.1 + 8.
                            } else {
                                left.0
                            };
                            s.anchor = point(px(edge - 12.), e.position().y);
                            s.dispatch(Cmd::Open(Popup::LibrarySort), w, cx);
                            cx.stop_propagation();
                        }
                    })),
            )
    }

    fn sidebar_item(&self, layout: &Layout, folded: bool, i: usize, cx: &Cx) -> Stateful<Div> {
        let p = &self.player;
        let (page, pinned) = self.filtered_library[i];
        let expanded = self.expanded_library();
        let current = p.source == page;
        let active = current && p.playing;
        let color = if active { GREEN } else { INK };
        let mut item = page_menu(action(("side", i), Cmd::Go(page), cx), p, page, cx)
            .w(px(layout.step))
            .h_full()
            .flex_none()
            .group("library-item")
            .debug_selector(|| match (page, expanded) {
                (Page::List(i), true) => format!("playlist-{i}"),
                (Page::Media(i), true) => format!("tile-pin-{i}"),
                (Page::List(i), false) => format!("side-{i}"),
                (Page::Media(i), false) => format!("pin-{i}"),
                (_, true) => "liked-tile".into(),
                _ => "liked".into(),
            })
            .when(self.page == page, |s| s.bg(rgb(0x292929)));
        if layout.view == LibraryView::Compact {
            let name = self.page_title(page);
            return item
                .px(px(8.))
                .gap(px(6.))
                .when(pinned, |v| v.child(icon("pin", 13., GREEN)))
                .child(label(name.to_owned(), 14., color).flex_1().min_w_0())
                .when(active, |v| v.child(icon("vol", 15., GREEN)));
        }
        let (name, artwork) = library_art(p, page, layout.art, self.live.is_some());
        let grid = layout.cols > 1;
        let mut cover = div()
            .relative()
            .flex_none()
            .size(px(layout.art))
            .child(artwork);
        // In the collapsed sidebar the cover is the entire navigation target.
        if layout.view == LibraryView::Grid {
            let slot = Slot::Tile(i);
            let amount = self.play_motion.amount(slot);
            item = self.play_motion.watch(item, slot);
            if amount > 0. {
                cover = cover.child(card_play(slot, amount, page, None, p, cx));
            }
        } else if !folded {
            let cmd = if current {
                Cmd::Toggle
            } else {
                Cmd::PlayFrom(page, None)
            };
            let btn = clickable(("play-side", i), cmd, cx)
                .absolute()
                .justify_center()
                .debug_selector(move || format!("play-side-{i}"))
                .opacity(0.)
                .group_hover("library-item", |v| v.opacity(1.));
            cover = cover.child(if grid {
                    btn.right(px(4.)).bottom(px(4.)).size(px(32.)).rounded_full()
                        .bg(rgb(GREEN)).shadow_md().child(icon(if active {"pause"} else {"play"},16.,SIDE))
                } else {
                    btn.inset_0().bg(rgba(0x00000088))
                        .when(matches!(page,Page::Media(n) if p.catalog.entries[n].item.kind==Kind::Artist),|v| v.rounded_full())
                        .child(icon(if active {"pause"} else {"play"},20.,INK))
                });
        }
        item = item
            .px(px(match layout.view {
                LibraryView::CompactGrid => 4.,
                LibraryView::Grid => 12.,
                _ => 8.,
            }))
            .when(grid, |v| {
                v.flex_col()
                    .pt(px(if layout.view == LibraryView::Grid {
                        12.
                    } else {
                        4.
                    }))
                    .gap(px(8.))
            })
            .when(!grid, |v| v.gap(px(12.)))
            .child(cover);
        if !folded && layout.view != LibraryView::CompactGrid {
            let waiting = page == Page::Liked
                && p.prefs.liked.is_empty()
                && self.live.as_ref().is_some_and(|l| l.loading_liked);
            let labels = col()
                .min_w_0()
                .gap(px(1.))
                .when(grid, |v| v.w(px(layout.art)))
                .when(!grid, |v| v.flex_1())
                .child(label(name.to_owned(), 16., color).w_full())
                .child(
                    row()
                        .gap(px(5.))
                        .when(pinned, |v| v.child(icon("pin", 13., GREEN)))
                        .when(waiting, |v| v.child(skeleton::line(0.55, 11.)))
                        .when(!waiting, |v| {
                            v.child(label(library_description(self, page), 14., SUB).flex_1())
                        }),
                );
            item = item
                .child(labels)
                .when(active && !grid, |v| v.child(icon("vol", 16., GREEN)));
        }
        item
    }

    fn library_header(&self, width: f32, reveal: bool, window: &Window, cx: &Cx) -> Div {
        let expanded = self.expanded_library();
        let wide = width >= 344.
            && width
                > text_width(tr::library(), 16., window)
                    + text_width(tr::create(), 14., window)
                    + 172.;
        let create = clickable("create", Cmd::Open(Popup::Edit(None)), cx)
            .debug_selector(|| "create-playlist".into())
            .flex_none()
            .h(px(36.))
            .px(px(if wide { 16. } else { 9. }))
            .gap(px(8.))
            .rounded_full()
            .bg(rgb(0x252525))
            .hover(|el| el.bg(rgb(0x333333)))
            .child(icon("plus", 18., SUB))
            .when(wide, |v| v.child(bold(tr::create(), 14., INK)))
            .tooltip(|_, cx| cx.new(|_| Tip(tr::new_playlist())).into());
        if width <= 72. {
            let cmd = if self.player.prefs.settings.folded {
                Cmd::Fold
            } else {
                Cmd::Go(Page::Library)
            };
            return col()
                .flex_none()
                .items_center()
                .justify_center()
                .gap(px(12.))
                .h(px(115.))
                .child(
                    button("library", "library", 21., SUB, cmd, cx)
                        .debug_selector(|| "library".into())
                        .tooltip(|_, cx| cx.new(|_| Tip(tr::library())).into()),
                )
                .child(create);
        }
        let (id, icon, cmd, tip) = if expanded {
            (
                "shrink-library",
                "shrink-panel",
                Cmd::History(false),
                tr::collapse(),
            )
        } else {
            (
                "expand-library",
                "open-panel",
                Cmd::Go(Page::Library),
                tr::expand(),
            )
        };
        row()
            .w_full()
            .flex_none()
            .h(px(HEAD))
            .pl(px(if reveal { 4. } else { 20. }))
            .pr(px(16.))
            .when(reveal, |s| {
                s.child(
                    button("fold", "fold-library", 18., SUB, Cmd::Fold, cx)
                        .debug_selector(|| "fold".into())
                        .tooltip(|_, cx| cx.new(|_| Tip(tr::collapse())).into()),
                )
            })
            .child(
                clickable("library", cmd, cx)
                    .debug_selector(|| "library".into())
                    .flex_1()
                    .min_w_0()
                    .pl(px(if reveal { 4. } else { 0. }))
                    .child(bold(tr::library(), 16., INK).min_w_0()),
            )
            .child(create)
            .child(
                button(id, icon, 17., SUB, cmd, cx)
                    .ml(px(8.))
                    .debug_selector(move || id.into())
                    .tooltip(move |_, cx| cx.new(|_| Tip(tip)).into()),
            )
    }

    pub(super) fn sidebar(
        &mut self,
        width: f32,
        height: f32,
        window: &mut Window,
        cx: &mut Cx,
    ) -> Div {
        let folded = width <= 72.;
        let expanded = self.expanded_library();
        let pane = if expanded { Pane::Main } else { Pane::Library };
        let layout = Layout::new(
            width,
            if folded {
                LibraryView::List
            } else {
                self.library_view()
            },
        );
        let hover = window.use_keyed_state("library-hover", cx, |_, _| false);
        let reveal = !expanded && *hover.read(cx);
        let mut sidebar = col()
            .size_full()
            .id("library-panel")
            .on_hover(move |on, _, cx| {
                hover.update(cx, |v, cx| {
                    *v = *on;
                    cx.notify();
                })
            })
            .child(self.library_header(width, reveal, window, cx));
        let controls = if folded {
            115.
        } else if expanded && width >= 760. {
            let tools = 320.;
            sidebar = sidebar.child(
                row()
                    .h(px(42.))
                    .flex_none()
                    .pl(px(16.))
                    .child(filter_strip(
                        self.library_filter,
                        &mut self.filter_motion,
                        width - tools - 16.,
                        window,
                        cx,
                    ))
                    .child(self.library_tools(tools, window, cx)),
            );
            HEAD + 42.
        } else {
            sidebar = sidebar
                .child(div().flex_none().h(px(42.)).pl(px(16.)).child(filter_strip(
                    self.library_filter,
                    &mut self.filter_motion,
                    width - 32.,
                    window,
                    cx,
                )))
                .child(self.library_tools(width, window, cx));
            HEAD + TOOLS
        };
        let h = height - controls;
        let pending = self.filtered_pending();
        let order = &self.filtered_library;
        let m = &mut self.motion[pane as usize];
        let rows = order.len().div_ceil(layout.cols);
        m.constrain(rows as f32 * layout.stride, h);
        let mut content = viewport(pane, h, cx).debug_selector(|| "playlists".into());
        if order.is_empty() && !pending && !folded {
            content = content.child(at(18., 36.).px(px(16.)).child(label(
                tr::category_empty(),
                13.,
                SUB,
            )));
        }
        let y = m.y;
        let rows = if pending {
            rows.max((h / layout.stride).ceil() as usize)
        } else {
            rows
        };
        for r in scroll::visible(-y, h, layout.stride, rows) {
            let mut line = at(r as f32 * layout.stride - y, layout.stride)
                .flex()
                .pl(px(if folded { 4. } else { 8. }));
            for c in 0..layout.cols {
                let i = r * layout.cols + c;
                if i >= order.len() {
                    if pending {
                        line = line.child(div().w(px(layout.step)).p(px(8.)).child(
                            match layout.view {
                                LibraryView::Compact => skeleton::line(0.7, 13.),
                                LibraryView::List if !folded => skeleton::track(i, 48.),
                                _ => skeleton::block(5.).size(px(layout.art)),
                            },
                        ));
                    }
                    continue;
                };
                line = line.child(self.sidebar_item(&layout, folded, i, cx));
            }
            content = content.child(line);
        }
        panel(width).child(sidebar.child(content.child(thumb(
            &self.motion[pane as usize],
            h,
            pane,
            cx,
        ))))
    }
}

#[cfg(test)]
mod tests {
    use super::{LibraryView, Page, Player, Settings, Spot};
    use gpui::{Modifiers, TestAppContext, VisualTestContext, px, size};

    fn click(cx: &mut VisualTestContext, id: &'static str) {
        let b = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"));
        cx.simulate_mouse_move(b.center(), None, Modifiers::default());
        cx.simulate_click(b.center(), Modifiers::default());
        cx.run_until_parked();
    }

    #[gpui::test]
    fn expanded_library_remembers_its_own_layout(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        cx.simulate_resize(size(px(1440.), px(900.)));
        cx.run_until_parked();
        let initial = spot.read_with(cx, |s, _| s.page);
        let side = cx.debug_bounds("liked").unwrap();
        click(cx, "expand-library");
        let tile = cx.debug_bounds("liked-tile").unwrap();
        assert_eq!(tile.top(), cx.debug_bounds("playlist-0").unwrap().top());
        assert!(tile.size.height > side.size.height);
        click(cx, "library-sort");
        click(cx, "library-view-Compact");
        let compact = cx.debug_bounds("liked-tile").unwrap();
        assert!(compact.size.height < side.size.height);
        assert!(compact.bottom() <= cx.debug_bounds("playlist-0").unwrap().top());
        click(cx, "shrink-library");
        assert_eq!(cx.debug_bounds("liked").unwrap(), side);
        spot.read_with(cx, |s, _| {
            assert_eq!(s.page, initial);
            let saved: Settings =
                serde_json::from_slice(&serde_json::to_vec(&s.player.prefs.settings).unwrap())
                    .unwrap();
            assert_eq!(saved.library_view, LibraryView::List);
            assert_eq!(saved.expanded_library_view, Some(LibraryView::Compact));
        });
        click(cx, "expand-library");
        assert_eq!(cx.debug_bounds("liked-tile").unwrap(), compact);
    }

    #[gpui::test]
    fn sidebar_view_sort_and_cover_play_are_independent(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            p.prefs.playlists[0].owner = "Zoe".into();
            p.prefs.playlists[1].owner = "Amy".into();
            p.prefs.playlists[0].uri = "demo:pl:0".into();
            p.prefs.playlists[1].uri = "demo:pl:1".into();
            p.catalog.library_added.insert("demo:pl:0".into(), 10);
            p.catalog.library_added.insert("demo:pl:1".into(), 20);
            Spot::new(w, cx, p)
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        let initial = spot.read_with(cx, |s, _| s.page);
        click(cx, "play-side-2");
        spot.read_with(cx, |s, _| {
            assert_eq!(s.page, initial);
            assert_eq!(s.player.source, Page::List(1));
            assert!(s.player.playing);
        });
        click(cx, "play-side-2");
        assert!(!spot.read_with(cx, |s, _| s.player.playing));
        click(cx, "library-sort");
        click(cx, "library-order-Added");
        spot.read_with(cx, |s, _| {
            assert_eq!(s.filtered_library[0].0, Page::List(1));
            assert_eq!(s.filtered_library[1].0, Page::List(0));
            assert_eq!(s.filtered_library[2].0, Page::Liked);
        });
        click(cx, "library-sort");
        click(cx, "library-order-Alphabetical");
        spot.read_with(cx, |s, _| {
            let names = s
                .filtered_library
                .iter()
                .map(|(page, _)| s.page_title(*page).to_lowercase());
            assert!(names.is_sorted());
        });
        click(cx, "library-sort");
        click(cx, "library-order-Creator");
        spot.read_with(cx, |s, _| {
            let index = |page| {
                s.filtered_library
                    .iter()
                    .position(|&(p, _)| p == page)
                    .unwrap()
            };
            assert!(index(Page::List(1)) < index(Page::List(0)));
        });
        click(cx, "library-sort");
        click(cx, "library-order-Recent");
        spot.read_with(cx, |s, _| assert_eq!(s.filtered_library, s.library_order));
        for (id, view) in [
            ("library-view-Compact", LibraryView::Compact),
            ("library-view-CompactGrid", LibraryView::CompactGrid),
            ("library-view-Grid", LibraryView::Grid),
            ("library-view-List", LibraryView::List),
        ] {
            click(cx, "library-sort");
            click(cx, id);
            let liked = cx.debug_bounds("liked").unwrap();
            let next = cx.debug_bounds("side-0").unwrap();
            let grid = matches!(view, LibraryView::CompactGrid | LibraryView::Grid);
            assert_eq!(liked.top() == next.top(), grid);
            assert_eq!(liked.left() == next.left(), !grid);
            spot.read_with(cx, |s, _| {
                let settings = &s.player.prefs.settings;
                let saved: Settings =
                    serde_json::from_slice(&serde_json::to_vec(settings).unwrap()).unwrap();
                assert_eq!(saved.library_view, view);
                assert_eq!(s.page, initial);
            });
        }
        click(cx, "side-1");
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::List(1));
    }
}
