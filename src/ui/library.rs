//! Sorting, filtering and virtualized layouts for the library sidebar.
use super::*;

const HEAD: f32 = 60.;
const TOOLS: f32 = 84.;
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
            LibraryView::Grid => ((room / 134.) as usize).max(2),
            LibraryView::CompactGrid => ((room / 82.) as usize).max(3),
            _ => 1,
        };
        let step = room / cols as f32;
        let (stride, art) = match view {
            LibraryView::List => (64., 48.),
            LibraryView::Compact => (36., 0.),
            LibraryView::Grid => (step + 48., step - 16.),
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
    pub(super) fn library_sort(&self) -> LibrarySort {
        let sort = self.player.prefs.settings.library_sort;
        if sort == LibrarySort::Added && self.player.catalog.library_added.is_empty() {
            LibrarySort::Recent
        } else {
            sort
        }
    }

    pub(super) fn library_sort_menu(&self, cx: &Cx) -> Stateful<Div> {
        let settings = &self.player.prefs.settings;
        let mut menu = col()
            .id("library-sort-menu")
            .debug_selector(|| "menu".into())
            .absolute()
            .occlude()
            .shadow_lg()
            .rounded(px(6.))
            .bg(rgb(0x282828))
            .left((self.anchor.x - px(MENU_WIDTH)).max(px(8.)))
            .top(px(BAR + HEAD + TOOLS))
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
            let on = settings.library_view == mode;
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
        let searching = self.library_search.focus_handle(cx).is_focused(window)
            || !self.library_search.read(cx).content.is_empty();
        let settings = &self.player.prefs.settings;
        let sort = self.library_sort().label();
        row()
            .flex_none()
            .h(px(40.))
            .px(px(12.))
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
                    .when(!searching || width > 380., |v| {
                        v.child(label(sort, 13., SUB).max_w(px((width - 100.).min(156.))))
                    })
                    .child(settings.library_view.glyph(SUB))
                    .tooltip(|_, cx| cx.new(|_| Tip(tr::sort())).into())
                    .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                        if e.standard_click() {
                            s.anchor = point(px(width - 8.), e.position().y);
                            s.dispatch(Cmd::Open(Popup::LibrarySort), w, cx);
                            cx.stop_propagation();
                        }
                    })),
            )
    }

    fn sidebar_item(&self, layout: &Layout, folded: bool, i: usize, cx: &Cx) -> Stateful<Div> {
        let p = &self.player;
        let (page, pinned) = self.filtered_library[i];
        let current = p.source == page;
        let active = current && p.playing;
        let color = if active { GREEN } else { INK };
        let mut item = page_menu(action(("side", i), Cmd::Go(page), cx), p, page, cx)
            .w(px(layout.step))
            .h_full()
            .flex_none()
            .group("library-item")
            .debug_selector(|| match page {
                Page::List(i) => format!("side-{i}"),
                Page::Media(i) => format!("pin-{i}"),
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
        if !folded {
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
            .px(px(if layout.view == LibraryView::CompactGrid {
                4.
            } else {
                8.
            }))
            .when(grid, |v| v.flex_col().justify_center().gap(px(5.)))
            .when(!grid, |v| v.gap(px(12.)))
            .child(cover);
        if !folded && layout.view != LibraryView::CompactGrid {
            let waiting = page == Page::Liked
                && p.prefs.liked.is_empty()
                && self.live.as_ref().is_some_and(|l| l.loading_liked);
            let labels = col()
                .min_w_0()
                .gap(px(3.))
                .when(grid, |v| v.w_full())
                .when(!grid, |v| v.flex_1())
                .child(label(name.to_owned(), 15., color))
                .child(
                    row()
                        .gap(px(5.))
                        .when(pinned, |v| v.child(icon("pin", 13., GREEN)))
                        .when(waiting, |v| v.child(skeleton::line(0.55, 11.)))
                        .when(!waiting, |v| {
                            v.child(label(library_description(p, page), 13., SUB).flex_1())
                        }),
                );
            item = item
                .child(labels)
                .when(active && !grid, |v| v.child(icon("vol", 16., GREEN)));
        }
        item
    }

    pub(super) fn sidebar(&mut self, width: f32, height: f32, window: &Window, cx: &Cx) -> Div {
        let folded = width <= 72.;
        let settings = &self.player.prefs.settings;
        let layout = Layout::new(
            width,
            if folded {
                LibraryView::List
            } else {
                settings.library_view
            },
        );
        let mut sidebar = panel(width).child(
            row()
                .w_full()
                .flex_none()
                .h(px(HEAD))
                .px(px(if folded { 20. } else { 10. }))
                .gap(px(4.))
                .child(if folded && !settings.folded {
                    button("library", "panel", 20., SUB, Cmd::Go(Page::Library), cx)
                        .debug_selector(|| "library".into())
                } else {
                    button("fold", "panel", 20., SUB, Cmd::Fold, cx)
                })
                .when(!folded, |s| {
                    let wide = width >= 294.
                        && width
                            > text_width(tr::library(), 15., window)
                                + text_width(tr::create(), 13., window)
                                + 145.;
                    s.child(
                        clickable("library", Cmd::Go(Page::Library), cx)
                            .debug_selector(|| "library".into())
                            .flex_1()
                            .min_w_0()
                            .child(bold(tr::library(), 15., INK).min_w_0()),
                    )
                    .child(
                        clickable("create", Cmd::Open(Popup::Edit(None)), cx)
                            .debug_selector(|| "create-playlist".into())
                            .h(px(34.))
                            .px(px(if wide { 12. } else { 8. }))
                            .gap(px(6.))
                            .rounded_full()
                            .bg(rgb(0x252525))
                            .hover(|el| el.bg(rgb(0x333333)))
                            .child(icon("plus", 18., INK))
                            .when(wide, |v| v.child(bold(tr::create(), 13., INK)))
                            .tooltip(|_, cx| cx.new(|_| Tip(tr::new_playlist())).into()),
                    )
                    .when(width >= 270., |v| {
                        v.child(
                            button(
                                "expand-library",
                                "open-panel",
                                17.,
                                SUB,
                                Cmd::Go(Page::Library),
                                cx,
                            )
                            .debug_selector(|| "expand-library".into())
                            .tooltip(|_, cx| cx.new(|_| Tip(tr::expand())).into()),
                        )
                    })
                }),
        );
        if !folded {
            sidebar = sidebar
                .child(div().flex_none().h(px(44.)).pl(px(8.)).child(filter_strip(
                    self.library_filter,
                    &mut self.filter_motion,
                    width - 16.,
                    window,
                    cx,
                )))
                .child(self.library_tools(width, window, cx));
        }
        let h = height - HEAD - if folded { 0. } else { TOOLS };
        let pending = self.filtered_pending();
        let order = &self.filtered_library;
        let m = &mut self.motion[Pane::Library as usize];
        let rows = order.len().div_ceil(layout.cols);
        m.constrain(rows as f32 * layout.stride, h);
        let mut content = viewport(Pane::Library, h, cx).debug_selector(|| "playlists".into());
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
        sidebar.child(content.child(thumb(
            &self.motion[Pane::Library as usize],
            h,
            Pane::Library,
            cx,
        )))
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
