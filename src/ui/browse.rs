use super::*;
use crate::browse::{Id as Category, Tile};
use discover::Grid;

fn tile(card: &Tile, index: usize, w: f32, h: f32, cx: &Cx) -> Stateful<Div> {
    clickable(
        ("browse-category", index),
        Cmd::Go(Page::Browse(Some(card.id))),
        cx,
    )
    .debug_selector(move || format!("browse-category-{index}"))
    .w(px(w))
    .h(px(h))
    .items_start()
    .rounded(px(8.))
    .overflow_hidden()
    .bg(rgb(card.color))
    .hover(|s| s.opacity(0.9))
    .when(!card.image.is_empty(), |s| {
        let resource = art_resource(&card.image);
        let image = ImageSource::from(move |window: &mut Window, cx: &mut App| {
            window.use_asset::<assets::BrowseArt>(&resource, cx)
        });
        s.child(
            img(image)
                .absolute()
                .size(px(h * 1.04))
                .bottom(px(-h * 0.19))
                .right(px(-h * 0.2)),
        )
    })
    .child(
        bold(card.name.clone(), (w * 0.08).clamp(14., 23.), INK)
            .m(px(14.))
            .w(px(w * 0.69))
            .whitespace_normal()
            .line_clamp(3),
    )
}

impl Spot {
    pub(super) fn browse_page(
        &mut self,
        id: Option<Category>,
        width: f32,
        h: f32,
        window: &mut Window,
        cx: &mut Cx,
    ) -> Div {
        let target = Target::Browse(id, tr::current());
        let Some(page) = self.player.catalog.browse.get(&id) else {
            return panel(width).child(discover::more(
                &catalog::PageData {
                    error: Some(catalog::LoadError::Unavailable),
                    ..Default::default()
                },
                target,
                16.,
                cx,
            ));
        };
        let data = &page.data;
        let gap = if width < 480. { 12. } else { 20. };
        let cols = ((width / 216.) as usize).max(2);
        let w = (width - 32. - gap * (cols - 1) as f32) / cols as f32;
        let step = (w * 0.56).max(106.) + gap;
        let grid = Grid::new(width);
        let mut offset = if !page.title.is_empty() { 144. } else { 48. };
        let mut positions = Vec::new();
        for (i, row) in page.rows.iter().enumerate() {
            let media = !row.media.ids.is_empty();
            let expanded = media && page.expanded_shelf == Some(10 + i);
            let tile_y = offset
                + if expanded {
                    grid.shelf_height(row.media.ids.len(), &row.media)
                } else if media {
                    grid.height
                } else if !row.title.is_empty() {
                    50.
                } else {
                    0.
                };
            positions.push((offset, tile_y));
            offset = tile_y + step * row.tiles.len().div_ceil(cols) as f32;
        }
        let more = data.busy || data.next.is_some() || data.error.is_some();
        let m = &mut self.motion[0];
        let pending = data.busy && page.rows.is_empty();
        if !pending {
            m.constrain(offset + if more { 80. } else { 12. }, h);
        }
        let y = m.y;
        let mut view = viewport(Pane::Main, h, cx).debug_selector(|| "browse-page".into());
        if pending {
            for i in 0..cols * (h / step).ceil() as usize {
                view = view.child(
                    skeleton::block(8.)
                        .absolute()
                        .left(px(16. + (i % cols) as f32 * (w + gap)))
                        .top(px(84. + (i / cols) as f32 * step))
                        .w(px(w))
                        .h(px(step - gap)),
                );
            }
            return panel(width).child(view);
        }
        if !page.title.is_empty() && y < 238. {
            view = view
                .child(at(-y, 238.).child(gradient(180., page.color << 8 | 0xff, 0x121212ff)))
                .child(at(46. - y, 76.).px(px(20.)).child(page_heading(
                    &page.title,
                    width - 40.,
                    54.,
                    window,
                )));
        }
        let mut base = 0;
        for (i, (row, (start, tiles))) in page.rows.iter().zip(positions).enumerate() {
            if start - y > h {
                break;
            }
            if !row.media.ids.is_empty() {
                if tiles > y {
                    view = view.child(self.shelf(&grid, start - y, 10 + i, &row.media, h, cx));
                }
            } else if !row.title.is_empty() && tiles > y {
                view = view.child(at(start - y, 50.).px(px(16.)).child(bold(
                    row.title.clone(),
                    24.,
                    INK,
                )));
            }
            for line in scroll::visible(tiles - y, h, step, row.tiles.len().div_ceil(cols)) {
                let top = tiles - y + line as f32 * step;
                for (j, card) in row.tiles.iter().enumerate().skip(line * cols).take(cols) {
                    view = view.child(
                        tile(card, base + j, w, step - gap, cx)
                            .absolute()
                            .top(px(top))
                            .left(px(16. + (j % cols) as f32 * (w + gap))),
                    );
                }
            }
            base += row.tiles.len();
        }
        if more {
            view = view.child(discover::more(data, target, offset - y, cx));
            if let Some(next) = data.next
                && self.live.is_some()
                && !data.busy
                && !data.stalled()
                && data.error.is_none()
                && offset - y < h + grid.height
            {
                let weak = cx.weak_entity();
                cx.defer(move |cx| {
                    let _ = weak.update(cx, |s, cx| {
                        if s.page == Page::Browse(id) {
                            s.prefetch_catalog(target, next, cx);
                        }
                    });
                });
            }
        } else if page.rows.is_empty() {
            let missing = self.live.as_ref().is_some_and(|l| !l.metadata_ready);
            view = view.child(
                at(48., 102.).px(px(20.)).child(
                    col()
                        .gap(px(14.))
                        .items_start()
                        .child(
                            label(
                                if missing {
                                    tr::connect_librespot()
                                } else {
                                    tr::category_empty()
                                },
                                14.,
                                SUB,
                            )
                            .whitespace_normal(),
                        )
                        .child(if missing {
                            pill(
                                "browse-connect",
                                tr::settings(),
                                false,
                                Cmd::SettingsTab(SettingsTab::Connections),
                                cx,
                            )
                        } else {
                            pill(
                                "browse-search",
                                tr::go_search(),
                                false,
                                Cmd::Go(Page::Search),
                                cx,
                            )
                        }),
                ),
            );
        }
        panel(width).child(view.child(thumb(&self.motion[0], h, Pane::Main, cx)))
    }
}
