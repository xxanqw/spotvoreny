//! Optional three-column browser. Keep the actual page in the middle so its
//! scroll position, selection and playback context stay independent of previews.
use super::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Preview {
    Page(Page),
    Track(Id),
}

impl Preview {
    pub(crate) fn open(self, player: &Player) -> Cmd {
        match self {
            Self::Page(page) => Cmd::Go(page),
            Self::Track(id) if player.tracks[id].uri.starts_with("spotify:episode:") => {
                Cmd::Go(Page::Episode(id))
            }
            Self::Track(id) => Cmd::PlaySingle(id),
        }
    }
}

#[derive(Default)]
pub(crate) struct Navigation {
    pub preview: Option<Preview>,
    parent: Option<Page>,
    entries: Vec<Preview>,
    origin: Option<Preview>,
    custom_rows: Option<Vec<Id>>,
    reveal_origin: bool,
}

impl Spot {
    // The Web API can replace the playlist index while the user is elsewhere.
    // Do not dereference an entry that disappeared during that refresh.
    pub(crate) fn previous_page(&self) -> Option<Page> {
        self.back.last().copied().filter(|page| {
            self.player.prefs.settings.column_navigation
                && !matches!(*page, Page::List(i) if i >= self.player.prefs.playlists.len())
        })
    }

    pub(super) fn previous_column(&self) -> Option<Page> {
        self.previous_page().filter(|_| !self.large)
    }

    pub(super) fn can_preview(&self) -> bool {
        self.player.prefs.settings.column_navigation
            && !self.large
            && !self.queue
            && !self.devices_open()
            && self
                .live
                .as_ref()
                .is_none_or(|l| !l.full_lyrics && !l.side_lyrics)
    }

    pub(crate) fn column_preview(&self) -> Option<Preview> {
        if !self.can_preview() {
            return None;
        }
        self.selected
            .and_then(|i| self.rows.get(i))
            .copied()
            .map(Preview::Track)
            .or(self.navigation.preview)
    }

    // One click selects a card. Clicking it again (or pressing Enter) opens it.
    // The card's dedicated play button always retains its normal action.
    pub(crate) fn card_command(&self, item: Preview, open: Cmd) -> Cmd {
        if self.can_preview() && self.navigation.preview != Some(item) {
            Cmd::Preview(Some(item))
        } else {
            open
        }
    }

    pub(crate) fn select_preview(&mut self, item: Option<Preview>) {
        if let Some(Preview::Page(Page::Media(n) | Page::About(n))) = item
            && !self.player.catalog.entries[n].item.navigable()
        {
            return;
        }
        self.selected = None;
        self.queue_selection = None;
        self.navigation.preview = item;
        if let Some(Preview::Page(Page::Media(n))) = item
            && let Some(entry) = self.player.catalog.entries.get(n)
            && !entry.data.loaded
            && !matches!(entry.item.kind, Kind::Dj | Kind::Audiobook | Kind::Profile)
        {
            self.load_catalog(Target::Detail(n));
        } else if let Some(Preview::Page(Page::List(i))) = item
            && let Some(list) = self.player.prefs.playlists.get(i)
            && list.tracks.is_empty()
            && list.owner_id != "spotify"
            && self.live.as_ref().is_some_and(|l| l.loading_list.is_none())
        {
            self.load_playlist(i);
        }
    }

    pub(crate) fn move_preview(&mut self, down: bool) -> bool {
        let table = matches!(
            self.page,
            Page::List(_) | Page::Media(_) | Page::Recent | Page::Liked
        ) || self.page == Page::Search && self.find.tab.songs();
        if !table || !self.can_preview() || self.rows.is_empty() {
            return false;
        }
        let last = self.table_len().saturating_sub(1);
        let index = match self.selected {
            None if down => 0,
            None => last,
            Some(i) if down => (i + 1).min(last),
            Some(i) => i.saturating_sub(1).min(last),
        };
        self.select_preview(None);
        self.selected = Some(index);
        self.reveal_selection = true;
        true
    }

    // The main page resets its sort and filter on navigation. Retain the
    // visible order for that one preceding page, without cloning normal lists.
    pub(crate) fn leave_page(&mut self, to: Page) {
        if !self.player.prefs.settings.column_navigation || to == self.page {
            return;
        }
        let parent = self.back.last() == Some(&self.page);
        self.navigation.origin = self.column_preview().filter(|_| parent);
        self.navigation.reveal_origin = true;
        self.navigation.custom_rows =
            (parent && (self.sort != Sort::Custom || self.filter_open) && !self.rows.is_empty())
                .then(|| self.rows[..self.table_len()].to_vec());
    }

    pub(crate) fn previous_track(&mut self, index: usize, id: Id, cx: &mut Cx) {
        self.travel(false, cx);
        self.refresh(cx);
        // A sorted playlist may now have its default order. Check the ID
        // while preserving the original occurrence of a repeated track.
        if let Some(i) = Some(index)
            .filter(|&i| self.rows.get(i) == Some(&id))
            .or_else(|| self.rows.iter().position(|&n| n == id))
        {
            self.selected = Some(i);
            self.reveal_selection = true;
        } else {
            self.select_preview(Some(Preview::Track(id)));
        }
    }

    // Both side columns use the same visible order as opening a page. A row
    // number therefore selects the right song even if some tracks are hidden.
    pub(crate) fn page_tracks(&self, page: Page) -> impl Iterator<Item = Id> + '_ {
        let p = &self.player;
        let mut hidden = None;
        let mut limit = usize::MAX;
        let rows: &[Id] = match page {
            Page::Liked => &p.prefs.liked,
            Page::Recent => &p.recent,
            Page::List(i) => &p.prefs.playlists[i].tracks,
            Page::Media(i) | Page::About(i) => {
                let entry = &p.catalog.entries[i];
                hidden = self.hidden_tracks(i);
                if entry.item.kind == Kind::Artist && !entry.details.popular_expanded {
                    limit = POPULAR_PREVIEW;
                }
                entry.track_ids()
            }
            Page::Search => self.find.tracks(),
            _ => &[],
        };
        self.live
            .as_ref()
            .and_then(|l| l.smart.order(p, page))
            .unwrap_or(rows)
            .iter()
            .copied()
            .filter(move |&id| hidden.is_none_or(|set| !set.contains(&p.tracks[id].uri)))
            .take(limit)
    }

    // Only keep IDs from the immediately preceding page. Never start a second
    // loader or clone the full catalog to render the narrow column.
    pub(crate) fn refresh_navigation(&mut self) {
        if !self.player.prefs.settings.column_navigation {
            return;
        }
        let parent = self.previous_page();
        if self.navigation.parent != parent {
            self.motion[Pane::Previous as usize].reset();
            self.navigation.parent = parent;
        }
        let mut entries = std::mem::take(&mut self.navigation.entries);
        entries.clear();
        let Some(page) = parent else { return };
        let catalog = &self.player.catalog;
        let media = |&n| Preview::Page(Page::Media(n));
        if let Some(rows) = &self.navigation.custom_rows {
            entries.extend(rows.iter().copied().map(Preview::Track));
        } else if let Some(pages) = self.player.profile_playlists(page) {
            entries.extend(pages.map(Preview::Page));
        } else {
            entries.extend(self.page_tracks(page).map(Preview::Track));
        }
        match page {
            Page::Home => {
                let mut seen = std::collections::HashSet::new();
                let mut playlists = Vec::new();
                for page in self.shortcuts(8) {
                    match page {
                        Page::Media(n) => {
                            seen.insert(n);
                        }
                        Page::List(i) => playlists.push(&self.player.prefs.playlists[i]),
                        _ => {}
                    }
                    entries.push(Preview::Page(page));
                }
                let shelves = catalog
                    .sections
                    .iter()
                    .flat_map(|(_, data)| self.home_cards(data));
                let features = catalog
                    .features
                    .iter()
                    .map(|&(_, n)| n)
                    .filter(|&n| self.home_filter.accepts(catalog.entries[n].item.kind));
                entries.extend(
                    shelves
                        .chain(features)
                        .filter(|&n| {
                            let item = &catalog.entries[n].item;
                            // A playlist can be both a shortcut and a shelf card,
                            // sometimes from two APIs with different local IDs.
                            seen.insert(n)
                                && !(item.kind == Kind::Playlist
                                    && playlists.iter().any(|list| {
                                        if self.live.is_none() {
                                            list.title == item.name && list.art == item.art
                                        } else {
                                            list.uri == item.uri
                                        }
                                    }))
                        })
                        .map(|n| Preview::Page(Page::Media(n))),
                );
            }
            Page::Library => {
                entries.extend(self.filtered_library.iter().map(|&(p, _)| Preview::Page(p)))
            }
            Page::Media(n) if catalog.entries[n].item.kind == Kind::Artist => {
                let info = &catalog.entries[n].details;
                let mut seen = std::collections::HashSet::new();
                entries.extend(
                    info.discography[info.group as usize]
                        .ids
                        .iter()
                        .chain(&info.artist_pages[info.artist_tab as usize].ids)
                        .filter(|&&id| seen.insert(id))
                        .map(media),
                );
            }
            Page::Search if self.find.term.is_empty() => {
                entries.extend(self.player.recent.iter().copied().map(Preview::Track));
            }
            Page::Search => {
                for tab in search::Tab::CATEGORIES {
                    if tab == search::Tab::Episodes && self.find.tab == search::Tab::All {
                        entries.extend(self.find.ids(tab).iter().copied().map(Preview::Track));
                    } else if !tab.songs()
                        && (self.find.tab == search::Tab::All || self.find.tab == tab)
                    {
                        entries.extend(self.find.ids(tab).iter().map(media));
                    }
                }
            }
            Page::Browse(id) => {
                if let Some(browse) = catalog.browse.get(&id) {
                    for row in &browse.rows {
                        entries.extend(row.media.ids.iter().map(media));
                        entries.extend(
                            row.tiles
                                .iter()
                                .map(|t| Preview::Page(Page::Browse(Some(t.id)))),
                        );
                    }
                }
            }
            _ => {}
        }
        self.navigation.entries = entries;
    }

    fn parent_item(&self, page: Page, index: usize, compact: bool, cx: &Cx) -> Stateful<Div> {
        if page == Page::Settings {
            let (tab, id, glyph, title) = SettingsTab::items()[index];
            return action(("parent-tab", index), Cmd::SettingsTab(tab), cx)
                .debug_selector(move || format!("parent-{id}"))
                .w_full()
                .h_full()
                .gap(px(12.))
                .px(px(12.))
                .when(compact, |s| s.justify_center())
                .tooltip(move |_, cx| cx.new(|_| Tip(title)).into())
                .child(icon(glyph, 20., SUB))
                .when(!compact, |s| s.child(label(title, 14., INK).min_w_0()));
        }
        let item = self.navigation.entries[index];
        let p = &self.player;
        let (title, subtitle, cover, cmd) = match item {
            Preview::Track(id) => {
                let track = &p.tracks[id];
                (
                    track.title.as_str(),
                    if track.unavailable() {
                        tr::track_unavailable().into()
                    } else {
                        track.artist.clone()
                    },
                    track_art(track, 40.),
                    Cmd::PreviousTrack(index, id),
                )
            }
            Preview::Page(Page::Browse(Some(id))) => {
                let tile = if let Page::Browse(parent) = page {
                    p.catalog
                        .browse
                        .get(&parent)
                        .and_then(|b| b.rows.iter().flat_map(|r| &r.tiles).find(|t| t.id == id))
                } else {
                    None
                };
                let title = tile.map_or(tr::browse_all(), |t| t.name.as_str());
                let image = tile.map_or("", |t| t.image.as_str());
                (
                    title,
                    tr::browse_all().into(),
                    artwork(image, 0, 40., true),
                    item.open(p),
                )
            }
            Preview::Page(page) => {
                let (title, art) = library_art(p, page, 40., self.live.is_some());
                (title, library_description(self, page), art, item.open(p))
            }
        };
        let active = item == self.navigation.origin.unwrap_or(Preview::Page(self.page));
        full_text_tip(
            action(("parent-item", index), cmd, cx)
                .debug_selector(move || format!("parent-item-{index}"))
                .w_full()
                .h_full()
                .gap(px(10.))
                .px(px(8.))
                .when(compact, |s| s.justify_center())
                .when(active, |s| s.bg(rgb(LINE)))
                .child(cover)
                .when(!compact, |s| {
                    s.child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(label(
                                title.to_owned(),
                                14.,
                                if active { GREEN } else { INK },
                            ))
                            .child(label(subtitle, 13., SUB)),
                    )
                }),
            title,
        )
    }

    pub(super) fn navigation_panel(&mut self, page: Page, width: f32, height: f32, cx: &Cx) -> Div {
        let compact = width <= 72.;
        let stride = 56.;
        let h = height - 112.;
        let count = if page == Page::Settings {
            SettingsTab::items().len()
        } else {
            self.navigation.entries.len()
        };
        let motion = &mut self.motion[Pane::Previous as usize];
        motion.constrain(count as f32 * stride, h);
        if std::mem::take(&mut self.navigation.reveal_origin) {
            let origin = self.navigation.origin.unwrap_or(Preview::Page(self.page));
            if let Some(i) = self
                .navigation
                .entries
                .iter()
                .position(|&entry| entry == origin)
            {
                motion.jump((i as f32 + 0.5) * stride - h * 0.5);
            }
        }
        let y = motion.y;
        let title = self.page_title(page);
        let back = full_text_tip(
            action("parent-page", Cmd::History(false), cx)
                .debug_selector(|| "parent-page".into())
                .flex_1()
                .min_w_0()
                .h(px(40.))
                .gap(px(6.))
                .when(compact, |s| s.justify_center())
                .child(icon("left", 22., SUB))
                .when(!compact, |s| {
                    s.child(bold(title.to_owned(), 16., INK).min_w_0())
                }),
            title,
        );
        let mut list = viewport(Pane::Previous, h, cx);
        for i in scroll::visible(-y, h, stride, count) {
            list = list.child(
                at(i as f32 * stride - y, stride)
                    .px(px(8.))
                    .child(self.parent_item(page, i, compact, cx)),
            );
        }
        let (shortcut, glyph, hint) = if self.page == Page::Library {
            (Page::Home, "home", tr::home())
        } else {
            (Page::Library, "library", tr::library())
        };
        panel(width)
            .debug_selector(|| "previous-column".into())
            .child(row().h(px(56.)).flex_none().px(px(8.)).child(back))
            .child(list.child(thumb(
                &self.motion[Pane::Previous as usize],
                h,
                Pane::Previous,
                cx,
            )))
            .child(
                row().h(px(56.)).flex_none().px(px(8.)).child(
                    action("parent-library", Cmd::Go(shortcut), cx)
                        .debug_selector(|| "parent-library".into())
                        .w_full()
                        .h(px(40.))
                        .px(px(10.))
                        .gap(px(10.))
                        .when(compact, |s| s.justify_center())
                        .tooltip(move |_, cx| cx.new(|_| Tip(hint)).into())
                        .child(icon(glyph, 20., SUB))
                        .when(!compact, |s| s.child(bold(hint, 14., SUB).min_w_0())),
                ),
            )
    }

    pub(super) fn preview_panel(
        &self,
        item: Preview,
        width: f32,
        h: f32,
        window: &Window,
        cx: &Cx,
    ) -> Div {
        let p = &self.player;
        let d = (width - 32.).min(h * 0.44).floor();
        let (kind, image, title, caption, play, menu) = match item {
            Preview::Track(id) => {
                let t = &p.tracks[id];
                let heading = if t.uri.starts_with("spotify:episode:") {
                    format!("{} · {}", tr::episode(), t.display_duration())
                } else {
                    tr::track_by(t.display_duration())
                };
                let cmd = if p.current == id && p.source == self.page {
                    Cmd::Toggle
                } else {
                    self.selected
                        .map(Cmd::Choose)
                        .unwrap_or(Cmd::PlaySingle(id))
                };
                (
                    heading,
                    track_art(t, d),
                    t.title.as_str(),
                    t.artist.clone(),
                    (!t.unavailable()).then_some(cmd),
                    Some(Popup::Track(id)),
                )
            }
            Preview::Page(page) => {
                let (title, art) = library_art(p, page, d, self.live.is_some());
                let kind = match page {
                    Page::Media(n) => p.catalog.entries[n].item.kind,
                    _ => Kind::Playlist,
                };
                let play = if p.source == page {
                    Some(Cmd::Toggle)
                } else if kind.context() || matches!(kind, Kind::Dj | Kind::Artist | Kind::Show) {
                    Some(Cmd::PlayFrom(page, None))
                } else {
                    None
                };
                let caption = match page {
                    Page::Media(n) => p.catalog.entries[n].item.subtitle_text(),
                    Page::List(n) if !p.prefs.playlists[n].owner.is_empty() => {
                        p.prefs.playlists[n].owner.clone()
                    }
                    Page::List(n) => count(p.prefs.playlists[n].tracks.len()),
                    _ => count(p.prefs.liked.len()),
                };
                (
                    kind.title().into(),
                    art,
                    title,
                    caption,
                    play,
                    has_page_menu(p, page).then_some(Popup::Media(page)),
                )
            }
        };
        let key = match item {
            Preview::Track(id) => ("preview-track", id),
            Preview::Page(Page::Media(n)) => ("preview-media", n),
            Preview::Page(Page::List(i)) => ("preview-playlist", i),
            _ => ("preview-liked", 0),
        };
        let mut body = col()
            .id(key)
            .min_h_0()
            .flex_1()
            .px(px(16.))
            .pb(px(16.))
            .gap(px(8.))
            .overflow_y_scroll()
            .child(row().w_full().flex_none().justify_center().child(image));
        let title = bold(title.to_owned(), 20., INK)
            .min_w_0()
            .flex_1()
            .whitespace_normal()
            .line_clamp(3);
        body = match item.open(p) {
            open @ Cmd::Go(_) => body.child(
                clickable("open-preview", open, cx)
                    .debug_selector(|| "open-preview".into())
                    .w_full()
                    .flex_none()
                    .gap(px(6.))
                    .child(title.hover_underline(None))
                    .child(icon("right", 20., SUB)),
            ),
            _ => body.child(row().w_full().flex_none().child(title)),
        };
        if !caption.is_empty() && caption != kind {
            let shown = single_line(&caption, width - 32., 15., window);
            let text = line_label(shown, 15., SUB)
                .debug_selector(|| "preview-caption".into())
                .w_full();
            let link = match item {
                Preview::Track(id)
                    if !p.tracks[id].uri.starts_with("spotify:episode:")
                        && p.tracks[id].artist_link(0).is_some() =>
                {
                    Some(Cmd::Visit(id, Destination::Artist(0)))
                }
                Preview::Track(id)
                    if matches!(share::parts(&p.tracks[id].album_uri), Some(("show", _))) =>
                {
                    Some(Cmd::Visit(id, Destination::Show))
                }
                _ => None,
            };
            body = if let Some(command) = link {
                body.child(
                    clickable("preview-artist", command, cx)
                        .debug_selector(|| "preview-artist".into())
                        .w_full()
                        .flex_none()
                        .child(text.hover_underline(None)),
                )
            } else {
                body.child(row().w_full().flex_none().child(text))
            };
        }
        body = body.child(
            row()
                .gap(px(8.))
                .flex_none()
                .py(px(6.))
                .when(
                    matches!(item, Preview::Track(id) if p.tracks[id].unavailable()),
                    |s| s.child(unavailable_badge(true)),
                )
                .when_some(play, |s, cmd| {
                    let playing = p.playing && matches!(cmd, Cmd::Toggle);
                    s.child(
                        clickable("preview-play", cmd, cx)
                            .debug_selector(|| "preview-play".into())
                            .size(px(42.))
                            .rounded_full()
                            .justify_center()
                            .bg(rgb(GREEN))
                            .hover(|el| el.bg(rgb(0x36e77c)))
                            .child(icon(if playing { "pause" } else { "play" }, 18., SIDE)),
                    )
                })
                .map(|s| match item {
                    Preview::Track(id) if p.tracks[id].uri.starts_with("spotify:episode:") => {
                        s.child(episodes::save(id, self.likes.contains(&id), cx))
                    }
                    Preview::Track(id) => s.child(heart(id, self.likes.contains(&id), cx)),
                    _ => s,
                })
                .when_some(menu, |s, menu| {
                    s.child(
                        button("preview-options", "more", 20., SUB, Cmd::Open(menu), cx)
                            .debug_selector(|| "preview-options".into()),
                    )
                }),
        );
        match item {
            Preview::Track(id) => {
                let track = &p.tracks[id];
                if let Some(episode) = &track.episode
                    && !episode.description.is_empty()
                {
                    body = body.child(
                        label(episode.description.clone(), 14., SUB)
                            .whitespace_normal()
                            .line_clamp(8)
                            .flex_none(),
                    );
                } else if !track.album.is_empty() && !track.uri.starts_with("spotify:episode:") {
                    body = body.child(
                        action("preview-album", Cmd::Visit(id, Destination::Album), cx)
                            .debug_selector(|| "preview-album".into())
                            .h(px(42.))
                            .flex_none()
                            .gap(px(10.))
                            .child(icon("album", 18., SUB))
                            .child(label(track.album.clone(), 14., INK).flex_1().min_w_0())
                            .child(icon("right", 16., SUB)),
                    );
                }
            }
            Preview::Page(page) => {
                for (i, id) in self.page_tracks(page).take(8).enumerate() {
                    let track = &p.tracks[id];
                    body = body.child(
                        action(("preview-row", i), Cmd::Reveal(page, i), cx)
                            .debug_selector(move || format!("preview-row-{i}"))
                            .gap(px(10.))
                            .h(px(42.))
                            .flex_none()
                            .child(track_art(track, 36.))
                            .child(
                                label(
                                    track.title.clone(),
                                    14.,
                                    if track.unavailable() { SUB } else { INK },
                                )
                                .min_w_0()
                                .flex_1(),
                            )
                            .when(track.unavailable(), |s| s.child(unavailable_badge(true)))
                            .child(label(track.display_duration(), 12., SUB)),
                    );
                }
            }
        }
        panel(width)
            .debug_selector(|| "preview-column".into())
            .child(
                row()
                    .h(px(52.))
                    .px(px(16.))
                    .flex_none()
                    .child(bold(kind, 14., SUB).min_w_0().flex_1())
                    .child(
                        button("preview-close", "close", 16., SUB, Cmd::Preview(None), cx)
                            .debug_selector(|| "preview-close".into())
                            .tooltip(|_, cx| cx.new(|_| Tip(tr::close_panel())).into()),
                    ),
            )
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::{Page, Player, Preview, Settings, SettingsTab, Sort, Spot};
    use gpui::{Modifiers, TestAppContext, VisualTestContext, px, size};

    fn click(cx: &mut VisualTestContext, id: &'static str) {
        let bounds = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"));
        cx.simulate_click(bounds.center(), Modifiers::default());
        cx.run_until_parked();
    }

    fn demo() -> Player {
        let mut p = Player::demo();
        p.prefs.settings.column_navigation = true;
        p
    }

    #[gpui::test]
    fn layout_is_opt_in_and_survives_saving(cx: &mut TestAppContext) {
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert!(!old.column_navigation);
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        cx.simulate_resize(size(px(1440.), px(900.)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("previous-column").is_none());
        assert!(cx.debug_bounds("expand-library").is_some());
        cx.simulate_keystrokes("ctrl-,");
        cx.run_until_parked();
        click(cx, "column-navigation-setting");
        assert!(cx.debug_bounds("previous-column").is_some());
        spot.read_with(cx, |s, _| {
            let saved = serde_json::to_string(&s.player.prefs.settings).unwrap();
            assert!(
                serde_json::from_str::<Settings>(&saved)
                    .unwrap()
                    .column_navigation
            );
            assert_eq!(s.previous_column(), Some(Page::List(0)));
        });
        click(cx, "settings-close");
        assert!(cx.debug_bounds("parent-page").is_some());
        spot.read_with(cx, |s, _| {
            let shelf = s.player.catalog.sections[0].1.ids[0];
            assert!(s.navigation.entries.contains(&Preview::Page(Page::List(0))));
            assert!(
                !s.navigation
                    .entries
                    .contains(&Preview::Page(Page::Media(shelf)))
            );
        });
        click(cx, "parent-page");
        spot.read_with(cx, |s, _| {
            assert_eq!(s.page, Page::Home);
            assert_eq!(s.previous_column(), None);
        });
        assert!(cx.debug_bounds("expand-library").is_some());
        click(cx, "shortcut-0");
        assert!(cx.debug_bounds("preview-column").is_some());
        click(cx, "shortcut-0");
        spot.read_with(cx, |s, _| assert_eq!(s.page, Page::Liked));
        cx.simulate_keystrokes("ctrl-,");
        cx.run_until_parked();
        click(cx, "home");
        click(cx, "parent-settings-keyboard");
        spot.read_with(cx, |s, _| {
            assert_eq!(s.page, Page::Settings);
            assert_eq!(s.settings_tab, SettingsTab::Keyboard);
        });
        click(cx, "settings-general");
        click(cx, "column-navigation-setting");
        spot.read_with(cx, |s, _| {
            assert!(!s.player.prefs.settings.column_navigation);
            assert_eq!(s.previous_column(), None);
        });
        assert!(cx.debug_bounds("expand-library").is_some());
    }

    #[gpui::test]
    fn preview_is_independent_of_playback_and_queue_at_all_widths(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, demo()));
        cx.simulate_resize(size(px(1440.), px(900.)));
        cx.run_until_parked();
        click(cx, "track-1");
        spot.read_with(cx, |s, _| {
            assert_eq!(s.column_preview(), Some(Preview::Track(1)));
            assert_eq!(s.player.current, 0);
            assert!(s.player.playing);
        });
        for (w, h) in [(760., 490.), (1040., 720.), (1366., 768.), (1920., 1080.)] {
            cx.simulate_resize(size(px(w), px(h)));
            cx.run_until_parked();
            let left = cx.debug_bounds("previous-column").unwrap();
            let right = cx.debug_bounds("preview-column").unwrap();
            let middle = cx.debug_bounds("track-1").unwrap();
            assert!(left.right() < middle.left() && middle.right() < right.left());
            assert!(right.right() <= px(w) && right.size.width >= px(238.));
            assert!(right.contains(&cx.debug_bounds("preview-close").unwrap().center()));
            assert!(left.contains(&cx.debug_bounds("parent-library").unwrap().center()));
        }
        click(cx, "queue");
        spot.read_with(cx, |s, _| {
            assert!(s.queue);
            assert_eq!(s.column_preview(), None);
        });
        click(cx, "queue");
        spot.read_with(cx, |s, _| {
            assert!(!s.queue);
            assert_eq!(s.column_preview(), Some(Preview::Track(1)));
        });
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        spot.read_with(cx, |s, _| {
            assert_eq!(s.column_preview(), Some(Preview::Track(2)));
            assert_eq!(s.player.current, 0);
        });
        click(cx, "preview-artist");
        spot.read_with(cx, |s, _| {
            assert!(matches!(s.page, Page::Media(_)));
            assert_eq!(s.previous_column(), Some(Page::List(0)));
        });
        click(cx, "parent-item-1");
        spot.read_with(cx, |s, _| {
            assert_eq!(s.page, Page::List(0));
            assert_eq!(s.column_preview(), Some(Preview::Track(1)));
            assert_eq!(s.player.current, 0);
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        spot.read_with(cx, |s, _| {
            assert_eq!(s.column_preview(), None);
            assert_eq!(s.now_track, Some(0));
        });
        assert!(cx.debug_bounds("now-hero").is_some());
    }

    #[gpui::test]
    fn library_cards_preview_and_open_without_playing(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, demo()));
        cx.simulate_resize(size(px(1440.), px(900.)));
        cx.run_until_parked();
        click(cx, "parent-library");
        click(cx, "playlist-1");
        spot.read_with(cx, |s, _| {
            assert_eq!(s.page, Page::Library);
            assert_eq!(s.previous_column(), Some(Page::List(0)));
            assert_eq!(s.column_preview(), Some(Preview::Page(Page::List(1))));
            assert_eq!(s.player.source, Page::List(0));
        });
        assert!(cx.debug_bounds("preview-row-0").is_some());
        let panel = cx.debug_bounds("preview-column").unwrap();
        let caption = cx.debug_bounds("preview-caption").unwrap();
        assert_eq!(caption.size.width, panel.size.width - px(32.));
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        spot.read_with(cx, |s, _| {
            assert_eq!(s.page, Page::List(1));
            assert_eq!(s.previous_column(), Some(Page::Library));
            assert_eq!(s.column_preview(), None);
            assert_eq!(s.player.source, Page::List(0));
        });
        click(cx, "parent-page");
        click(cx, "playlist-1");
        click(cx, "preview-row-0");
        spot.read_with(cx, |s, _| {
            assert_eq!(s.page, Page::List(1));
            assert_eq!(s.selected, Some(0));
            assert_eq!(s.player.source, Page::List(0));
        });
        click(cx, "preview-play");
        spot.read_with(cx, |s, _| assert_eq!(s.player.source, Page::List(1)));
    }

    #[gpui::test]
    fn previous_page_keeps_the_visible_order_and_resolves_tracks_by_id(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut s = Spot::new(w, cx, demo());
            s.sort = Sort::Title;
            s
        });
        cx.simulate_resize(size(px(1366.), px(768.)));
        cx.run_until_parked();
        let first = spot.read_with(cx, |s, _| s.rows[0]);
        assert_ne!(first, 0);
        click(cx, "parent-library");
        spot.read_with(cx, |s, _| {
            assert_eq!(s.navigation.entries.first(), Some(&Preview::Track(first)));
        });
        click(cx, "parent-item-0");
        spot.read_with(cx, |s, _| {
            assert_eq!(s.page, Page::List(0));
            assert_eq!(s.column_preview(), Some(Preview::Track(first)));
            assert_eq!(s.player.current, 0);
        });
    }

    #[gpui::test]
    fn previewing_a_recent_episode_keeps_the_search_order_and_current_song(
        cx: &mut TestAppContext,
    ) {
        use crate::search::Recent;
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut s = Spot::new(w, cx, demo());
            s.page = Page::Search;
            let t = &mut s.player.tracks[1];
            t.uri = "spotify:episode:0000000000000000000001".into();
            t.album_uri = "spotify:show:0000000000000000000002".into();
            s.find.recent = vec![Recent::Query("demo".into()), Recent::Track(t.clone())];
            s
        });
        cx.simulate_resize(size(px(1440.), px(900.)));
        cx.run_until_parked();
        click(cx, "recent-search-1");
        spot.read_with(cx, |s, _| {
            assert_eq!(s.page, Page::Search);
            assert_eq!(s.column_preview(), Some(Preview::Track(1)));
            assert!(matches!(s.find.recent[0], Recent::Query(_)));
            assert_eq!(s.player.current, 0);
        });
        click(cx, "preview-artist");
        spot.read_with(cx, |s, _| {
            assert!(matches!(s.page, Page::Media(n) if s.player.catalog.entries[n].item.kind == crate::Kind::Show));
            assert_eq!(s.player.current, 0);
        });
    }

    #[gpui::test]
    fn hidden_tracks_do_not_shift_preview_rows(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut s = Spot::new(w, cx, demo());
            s.player.prefs.settings.disable_now_playing = true;
            let n = s.player.catalog.sections[0].1.ids[0];
            let uri = "spotify:track:0000000000000000000001".to_owned();
            s.player.tracks[0].uri = uri.clone();
            let key = s.hidden_key(n);
            s.player
                .prefs
                .settings
                .hidden_tracks
                .insert(key, [uri].into());
            s
        });
        cx.simulate_resize(size(px(1440.), px(900.)));
        cx.run_until_parked();
        click(cx, "home");
        click(cx, "card-10-0");
        click(cx, "preview-row-0");
        spot.read_with(cx, |s, _| {
            assert_eq!(s.column_preview(), Some(Preview::Track(1)));
            assert_eq!(s.player.current, 0);
        });
        click(cx, "preview-artist");
        spot.read_with(cx, |s, _| {
            assert_eq!(s.navigation.entries.first(), Some(&Preview::Track(1)));
        });
    }
}
