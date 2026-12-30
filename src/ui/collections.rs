//! Local library search, track destinations and nested context menus.
use super::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Flyout {
    Add(AddSource),
    Artists(Id),
}

pub(crate) struct PlaylistMenu {
    pub(crate) field: Entity<TextInput>,
    pub(crate) child: Option<Flyout>,
    pub(crate) dismiss: Option<Task<()>>,
    changes: Vec<(Page, bool)>,
}

impl PlaylistMenu {
    pub fn new(cx: &mut Cx) -> Self {
        let field = cx.new(|cx| TextInput::new(tr::search, cx));
        cx.subscribe(&field, |s, _, _: &input::TextChanged, cx| {
            s.motion[Pane::Menu as usize].reset();
            cx.notify();
        })
        .detach();
        Self {
            field,
            child: None,
            dismiss: None,
            changes: vec![],
        }
    }
    pub fn reset(&mut self, cx: &mut Cx) {
        self.changes.clear();
        self.field.update(cx, |f, _| f.reset());
    }
}

pub(super) fn search_field(id: &'static str, field: &Entity<TextInput>, cx: &Cx) -> Stateful<Div> {
    let empty = field.read(cx).content.is_empty();
    let field = field.clone();
    row()
        .id(id)
        .debug_selector(move || id.into())
        .h(px(32.))
        .w_full()
        .flex_none()
        .px(px(8.))
        .gap(px(7.))
        .rounded(px(5.))
        .bg(rgba(0xffffff16))
        .hover(|s| s.bg(rgba(0xffffff22)))
        .child(icon("search", 16., SUB))
        .child(space().h_full().child(field.clone()))
        .when(!empty, |s| {
            s.child(
                row()
                    .id("clear")
                    .size(px(20.))
                    .flex_none()
                    .cursor_pointer()
                    .justify_center()
                    .child(icon("close", 16., SUB))
                    .on_click(cx.listener(move |_, _: &ClickEvent, w, cx| {
                        field.update(cx, |f, cx| f.set("", cx));
                        field.focus_handle(cx).focus(w);
                        cx.stop_propagation();
                    })),
            )
        })
}

impl Spot {
    pub(crate) fn update_library_results(&mut self, cx: &App) {
        let q = self.library_search.read(cx).content.trim().to_lowercase();
        self.filtered_library.clear();
        for &(page, pinned) in &self.library_order {
            if self.library_filter.matches(page, &self.player.catalog)
                && (q.is_empty()
                    || self.page_title(page).to_lowercase().contains(&q)
                    || match page {
                        Page::List(i) => self.player.prefs.playlists[i]
                            .owner
                            .to_lowercase()
                            .contains(&q),
                        Page::Media(n) => self.player.catalog.entries[n]
                            .item
                            .subtitle
                            .to_lowercase()
                            .contains(&q),
                        _ => false,
                    })
            {
                self.filtered_library.push((page, pinned));
            }
        }
        let sort = self.library_sort();
        if sort != LibrarySort::Recent {
            let p = &self.player;
            // Pinned entries keep the account order in every sort mode.
            let unpinned = self.filtered_library.partition_point(|&(_, pinned)| pinned);
            if sort == LibrarySort::Added {
                // Stable sorting puts missing timestamps last, in Spotify order.
                self.filtered_library[unpinned..].sort_by_cached_key(|&(page, _)| {
                    let uri = match page {
                        Page::List(i) => p.prefs.playlists[i].uri.as_str(),
                        Page::Media(n) => p.catalog.entries[n].item.uri.as_str(),
                        _ => catalog::LIKED_URI,
                    };
                    std::cmp::Reverse(p.catalog.library_added.get(uri).copied())
                });
                return;
            }
            self.filtered_library[unpinned..].sort_by_cached_key(|&(page, _)| {
                let (name, creator) = match page {
                    Page::List(i) => {
                        let pl = &p.prefs.playlists[i];
                        (pl.title.as_str(), pl.owner.as_str())
                    }
                    Page::Media(n) => {
                        let entry = &p.catalog.entries[n];
                        let creator = if entry.item.kind == Kind::Artist {
                            entry.item.name.as_str()
                        } else {
                            p.catalog
                                .owners
                                .get(&n)
                                .map(String::as_str)
                                .or_else(|| {
                                    entry
                                        .details
                                        .release
                                        .as_ref()?
                                        .artists
                                        .first()
                                        .map(|(_, artist)| artist.as_str())
                                })
                                .unwrap_or(&entry.item.subtitle)
                        };
                        (entry.item.name.as_str(), creator)
                    }
                    _ => (tr::liked_songs(), ""),
                };
                let group = if sort == LibrarySort::Creator {
                    creator.to_lowercase()
                } else {
                    String::new()
                };
                (group, name.to_lowercase())
            });
        }
    }

    pub(crate) fn filter_library(&mut self, cx: &App) {
        if !self.dirty {
            self.update_library_results(cx);
        }
        self.motion[Pane::Library as usize].reset();
        if self.page == Page::Library {
            self.motion[Pane::Main as usize].reset();
            self.play_motion = Default::default();
        }
    }

    pub(crate) fn open_submenu(&mut self, child: Flyout, w: &mut Window, cx: &mut Cx) {
        self.playlist_menu.dismiss.take();
        if self.playlist_menu.child != Some(child) {
            self.playlist_menu.reset(cx);
            self.motion[Pane::Menu as usize].reset();
            self.playlist_menu.child = Some(child);
            cx.notify();
        }
        if matches!(child, Flyout::Add(_)) {
            self.playlist_menu.field.focus_handle(cx).focus(w);
        } else {
            self.focus.focus(w);
        }
    }

    pub(super) fn hover_submenu(&mut self, child: Option<Flyout>, w: &mut Window, cx: &mut Cx) {
        if let Some(item) = child {
            self.open_submenu(item, w, cx);
        } else if self.playlist_menu.child.is_some() {
            // Give the pointer time to cross neighboring rows on a diagonal.
            self.playlist_menu.dismiss = Some(cx.spawn(async move |weak, cx| {
                Timer::after(Duration::from_millis(210)).await;
                let _ = weak.update(cx, |s, cx| {
                    s.playlist_menu.child = None;
                    cx.notify();
                });
            }));
        }
    }

    pub(super) fn submenu(
        &mut self,
        child: Flyout,
        (x, top, parent): (f32, f32, f32),
        (width, height): (f32, f32),
        cx: &Cx,
    ) -> Stateful<Div> {
        let desired = if matches!(child, Flyout::Add(_)) {
            294_f32
        } else {
            220.
        };
        let available = x.max(width - x - parent);
        let mw = desired.min((available - 4.).max(190.));
        let left = if width - x - parent >= mw + 4. {
            x + parent - 4.
        } else {
            (x - mw + 4.).max(6.)
        };
        let mut card = col()
            .id("submenu")
            .debug_selector(|| "submenu".into())
            .occlude()
            .absolute()
            .left(px(left))
            .w(px(mw))
            .p(px(6.))
            .rounded(px(6.))
            .bg(rgb(MENU))
            .shadow_lg()
            .on_hover(cx.listener(|s, over: &bool, _, _| {
                if *over {
                    s.playlist_menu.dismiss.take();
                }
            }));
        let extent = match child {
            Flyout::Artists(id) => {
                let mut artists = col()
                    .id("artist-options")
                    .max_h(px(height - 28.))
                    .overflow_y_scroll();
                let track = &self.player.tracks[id];
                let mut count = 0;
                for (i, (_, name)) in track.artists.iter().enumerate() {
                    if track.artist_link(i).is_none() {
                        continue;
                    }
                    count += 1;
                    artists = artists.child(
                        action(
                            ("artist-choice", i),
                            Cmd::Visit(id, Destination::Artist(i)),
                            cx,
                        )
                        .debug_selector(|| format!("artist-choice-{i}"))
                        .h(px(38.))
                        .px(px(10.))
                        .flex_none()
                        .child(label(name.clone(), 14., INK).min_w_0()),
                    );
                }
                card = card.child(artists);
                count as f32 * 38. + 12.
            }
            Flyout::Add(source) => {
                let (list, h) = self.destination_list(source, false, height, cx);
                card = card
                    .child(
                        row()
                            .gap(px(5.))
                            .h(px(40.))
                            .child(
                                row()
                                    .id("menu-back")
                                    .debug_selector(|| "menu-back".into())
                                    .size(px(24.))
                                    .flex_none()
                                    .justify_center()
                                    .cursor_pointer()
                                    .child(icon("left", 15., SUB))
                                    .on_click(cx.listener(|s, _: &ClickEvent, w, cx| {
                                        s.playlist_menu.child = None;
                                        s.focus.focus(w);
                                        cx.notify();
                                    })),
                            )
                            .child(space().child(search_field(
                                "playlist-search",
                                &self.playlist_menu.field,
                                cx,
                            ))),
                    )
                    .child(new_playlist(source, cx))
                    .child(settings::divider().my(px(4.)))
                    .child(list);
                101. + h
            }
        };
        card.top(px((top - 6.).clamp(6., (height - extent - 6.).max(6.))))
    }

    fn in_collection(&self, id: Id, page: Page) -> bool {
        match page {
            Page::Liked => self.likes.contains(&id),
            Page::List(i) => self.player.prefs.playlists[i].tracks.contains(&id),
            _ => false,
        }
    }

    pub(crate) fn toggle_saved(&mut self, id: Id, page: Page) {
        let add = !self.in_collection(id, page);
        let changes = &mut self.playlist_menu.changes;
        if let Some(i) = changes.iter().position(|&(p, _)| p == page) {
            changes.remove(i);
        } else {
            changes.push((page, add));
        }
    }

    pub(crate) fn apply_saved(&mut self, id: Id) {
        let changes = std::mem::take(&mut self.playlist_menu.changes);
        for (page, add) in changes {
            if let Page::List(i) = page
                && !AddSource::Track(id).accepts(
                    &self.player,
                    i,
                    self.live.as_ref().map(|l| l.user_id.as_str()),
                )
            {
                continue;
            }
            if self.in_collection(id, page) == add {
                continue;
            }
            if let Some(l) = &self.live {
                let track = &self.player.tracks[id];
                match page {
                    Page::Liked => l.request(account::Request::Like(Box::new(track.clone()), add)),
                    Page::List(i) => l.request(account::Request::Change(
                        l.list_id(&self.player, i),
                        track.uri.clone(),
                        add,
                    )),
                    _ => {}
                }
            } else {
                match page {
                    Page::Liked => self.player.like(id),
                    Page::List(i) if add => self.player.prefs.playlists[i].tracks.push(id),
                    Page::List(i) => self.player.prefs.playlists[i].tracks.retain(|&t| t != id),
                    _ => {}
                }
            }
        }
        if self.live.is_none() {
            self.save();
        }
    }

    fn destination_list(
        &mut self,
        source: AddSource,
        manage: bool,
        height: f32,
        cx: &Cx,
    ) -> (Div, f32) {
        let query = self
            .playlist_menu
            .field
            .read(cx)
            .content
            .trim()
            .to_lowercase();
        let user = self.live.as_ref().map(|l| l.user_id.as_str());
        let mut pages = Vec::new();
        if manage {
            pages.push(Page::Liked);
        }
        pages.extend(
            self.player
                .prefs
                .playlists
                .iter()
                .enumerate()
                .filter(|(i, _)| source.accepts(&self.player, *i, user))
                .map(|(i, _)| Page::List(i)),
        );
        let unfiltered = pages.len();
        pages.retain(|&page| {
            query.is_empty() || self.page_title(page).to_lowercase().contains(&query)
        });
        if manage && let AddSource::Track(id) = source {
            pages.sort_by_cached_key(|&page| !self.in_collection(id, page));
        }
        let stride = if manage { 56. } else { 38. };
        let limit = if manage {
            (height - 202.).min(280.)
        } else {
            (height - 120.).min(418.)
        };
        let extent = pages.len() as f32 * stride;
        // Keep the search box under the pointer as the result count changes.
        let h = (unfiltered.max(1) as f32 * stride).min(limit.max(stride));
        let m = &mut self.motion[Pane::Menu as usize];
        m.constrain(extent, h);
        let y = m.y;
        let mut list = viewport(Pane::Menu, h, cx);
        if pages.is_empty() {
            list = list.child(row().h_full().px(px(10.)).child(label(
                if query.is_empty() {
                    tr::category_empty().to_owned()
                } else {
                    tr::nothing_found(&query)
                },
                13.,
                SUB,
            )));
        }
        for i in scroll::visible(-y, h, stride, pages.len()) {
            let page = pages[i];
            let line = if manage && let AddSource::Track(id) = source {
                let (title, cover) = library_art(&self.player, page, 40., self.live.is_some());
                let checked = self
                    .playlist_menu
                    .changes
                    .iter()
                    .find(|(p, _)| *p == page)
                    .map(|&(_, on)| on)
                    .unwrap_or_else(|| self.in_collection(id, page));
                action(("saved-row", i), Cmd::ToggleSaved(page), cx)
                    .debug_selector(|| match page {
                        Page::List(n) => format!("saved-list-{n}"),
                        _ => "saved-liked".into(),
                    })
                    .gap(px(10.))
                    .child(cover)
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(3.))
                            .child(label(title.to_owned(), 14., INK))
                            .child(label(library_description(self, page), 12., SUB)),
                    )
                    .child(
                        row()
                            .size(px(17.))
                            .flex_none()
                            .rounded_full()
                            .justify_center()
                            .when(checked, |s| {
                                s.bg(rgb(GREEN)).child(icon("check", 13., SIDE))
                            })
                            .when(!checked, |s| s.border_1().border_color(rgb(SUB))),
                    )
            } else if let Page::List(index) = page {
                action(("add-to", index), Cmd::AddTo(source, index), cx)
                    .debug_selector(|| format!("add-to-{index}"))
                    .child(
                        label(self.page_title(page).to_owned(), 14., INK)
                            .flex_1()
                            .min_w_0(),
                    )
                    .when(
                        matches!(source,AddSource::Track(id) if self.in_collection(id,page)),
                        |s| s.child(icon("check", 16., GREEN)),
                    )
            } else {
                unreachable!()
            };
            list =
                list.child(at(i as f32 * stride - y, stride).child(line.size_full().px(px(10.))));
        }
        (
            list.child(thumb(&self.motion[Pane::Menu as usize], h, Pane::Menu, cx)),
            h,
        )
    }

    pub(super) fn saved_menu(&mut self, id: Id, width: f32, height: f32, cx: &Cx) -> Div {
        let source = AddSource::Track(id);
        let (list, h) = self.destination_list(source, true, height, cx);
        let mw = 306.;
        let left = (f32::from(self.anchor.x) - 16.).clamp(6., (width - mw - 6.).max(6.));
        let top = (f32::from(self.anchor.y) + 6.)
            .min(height - h - 194.)
            .max(6.);
        let card = col()
            .id("saved-popup")
            .debug_selector(|| "saved-popup".into())
            .occlude()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(mw))
            .rounded(px(10.))
            .bg(rgb(0x242424))
            .shadow_lg()
            .p(px(12.))
            .child(bold(tr::add_to_playlist(), 13., SUB).h(px(28.)))
            .child(search_field(
                "playlist-search",
                &self.playlist_menu.field,
                cx,
            ))
            .child(new_playlist(source, cx))
            .child(settings::divider().my(px(4.)))
            .child(list)
            .child(
                row()
                    .h(px(54.))
                    .gap(px(10.))
                    .justify_end()
                    .child(
                        action("saved-cancel", Cmd::Close, cx)
                            .debug_selector(|| "saved-cancel".into())
                            .h(px(32.))
                            .px(px(10.))
                            .child(bold(tr::cancel(), 13., SUB)),
                    )
                    .when(!self.playlist_menu.changes.is_empty(), |s| {
                        s.child(
                            clickable("saved-apply", Cmd::ApplySaved, cx)
                                .debug_selector(|| "saved-apply".into())
                                .rounded_full()
                                .bg(rgb(INK))
                                .hover(|s| s.bg(rgb(0xdddddd)))
                                .px(px(16.))
                                .h(px(32.))
                                .child(bold(tr::save(), 13., SIDE)),
                        )
                    }),
            );
        self.menu_overlay(card, false, cx)
    }
}

fn new_playlist(source: AddSource, cx: &Cx) -> Stateful<Div> {
    action("new-playlist", Cmd::Open(Popup::New(source)), cx)
        .debug_selector(|| "new-playlist".into())
        .h(px(40.))
        .flex_none()
        .gap(px(10.))
        .px(px(9.))
        .child(icon("plus", 17., INK))
        .child(label(tr::add_new(), 14., INK))
}

#[cfg(test)]
mod tests {
    use super::{Player, Spot};
    use gpui::{
        Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext, VisualTestContext,
        px, size,
    };

    fn click(cx: &mut VisualTestContext, id: &'static str) {
        let bounds = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"));
        cx.simulate_click(bounds.center(), Modifiers::default());
        cx.run_until_parked();
    }

    #[gpui::test]
    fn search_and_history_leave_playback_alone(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        let initial = spot.read_with(cx, |s, _| {
            (s.page, s.player.current, s.player.upcoming.clone())
        });
        click(cx, "library-search");
        cx.simulate_keystrokes("d e e p");
        cx.run_until_parked();
        spot.read_with(cx, |s, _| {
            assert_eq!(s.filtered_library.len(), 1);
            assert_eq!(s.page_title(s.filtered_library[0].0), "Deep Focus");
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        spot.read_with(cx, |s, _| assert_eq!(s.library_order, s.filtered_library));
        click(cx, "queue");
        click(cx, "history-tab");
        click(cx, "history-1");
        assert!(spot.read_with(cx, |s, _| s.queue_history
            && s.queue_selection == Some((1, s.player.recent[1]))));
        click(cx, "queue-tab");
        spot.read_with(cx, |s, _| {
            assert!(s.queue && !s.queue_history && s.queue_selection.is_none());
            assert_eq!(
                (s.page, s.player.current, s.player.upcoming.clone()),
                initial
            );
        });
    }

    #[gpui::test]
    fn hover_opens_searchable_destinations_and_all_artists(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            let track = p.prefs.playlists[0].tracks[2];
            p.tracks[track].artists =
                vec![("a".into(), "First".into()), ("b".into(), "Second".into())];
            Spot::new(w, cx, p)
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        let pos = cx.debug_bounds("track-2").unwrap().center();
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Right,
            position: pos,
            ..Default::default()
        });
        cx.simulate_event(MouseUpEvent {
            button: MouseButton::Right,
            position: pos,
            ..Default::default()
        });
        cx.run_until_parked();
        let hover = |cx: &mut VisualTestContext, name: &'static str| {
            let position = cx.debug_bounds(name).unwrap().center();
            cx.simulate_mouse_move(position, None, Modifiers::default());
            cx.run_until_parked();
        };
        hover(cx, "option-0");
        let parent = cx.debug_bounds("menu").unwrap();
        let child = cx.debug_bounds("submenu").unwrap();
        assert!(child.right() <= parent.left() + px(5.) || child.left() >= parent.right() - px(5.));
        assert!(child.top() >= px(0.) && child.bottom() <= px(860.));
        let before = cx.debug_bounds("playlist-search").unwrap();
        cx.simulate_keystrokes("d e e p");
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("playlist-search").unwrap(), before);
        assert!(
            spot.read_with(cx, |s, cx| s.playlist_menu.field.read(cx).content.as_ref()
                == "deep")
        );
        hover(cx, "option-5");
        click(cx, "artist-choice-1");
        spot.read_with(cx, |s, _| {
            assert_eq!(s.page_title(s.page), "Second");
            assert!(s.popup.is_none());
        });
    }
}
