//! Web API media and librespot profiles share a first page and page independently.
use super::*;
use crate::i18n as tr;
use account::{art, items, string};
use serde_json::Value;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Tab {
    #[default]
    All,
    Tracks,
    Artists,
    Albums,
    Playlists,
    Shows,
    Episodes,
    Books,
    Profiles,
}

const TAB_COUNT: usize = Tab::CATEGORIES.len() + 1;

impl Tab {
    pub const CATEGORIES: [Self; 8] = [
        Self::Tracks,
        Self::Artists,
        Self::Albums,
        Self::Playlists,
        Self::Profiles,
        Self::Shows,
        Self::Episodes,
        Self::Books,
    ];

    fn web_categories() -> impl Iterator<Item = Self> {
        Self::CATEGORIES
            .into_iter()
            .filter(|&t| t != Self::Profiles)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => tr::all(),
            Self::Tracks => tr::tracks(),
            Self::Artists => tr::artists(),
            Self::Albums => tr::albums(),
            Self::Playlists => tr::playlists(),
            Self::Shows => tr::podcasts(),
            Self::Episodes => tr::episodes(),
            Self::Books => tr::audiobooks(),
            Self::Profiles => tr::profiles(),
        }
    }

    pub fn types(self) -> &'static str {
        match self {
            Self::All => "track,artist,album,playlist,show,episode,audiobook",
            Self::Tracks => "track",
            Self::Artists => "artist",
            Self::Albums => "album",
            Self::Playlists => "playlist",
            Self::Shows => "show",
            Self::Episodes => "episode",
            Self::Books => "audiobook",
            Self::Profiles => "user",
        }
    }

    fn media(kind: Kind) -> Self {
        match kind {
            Kind::Artist => Self::Artists,
            Kind::Album => Self::Albums,
            Kind::Show => Self::Shows,
            Kind::Audiobook => Self::Books,
            Kind::Profile => Self::Profiles,
            Kind::Playlist | Kind::Dj | Kind::Radio => Self::Playlists,
        }
    }
    pub fn songs(self) -> bool {
        matches!(self, Self::Tracks | Self::Episodes)
    }
}

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct Query {
    pub term: String,
    pub tab: Tab,
    pub offset: usize,
    pub serial: u64,
}

impl Query {
    fn link(&self) -> Option<(&str, &str)> {
        if let Some(link) = self.term.strip_prefix("https://open.spotify.com/") {
            let path = link.split(['?', '#']).next()?.trim_end_matches('/');
            let path = if path.starts_with("intl-") {
                path.split_once('/')?.1
            } else {
                path
            };
            path.split_once('/')
        } else {
            crate::share::parts(&self.term)
        }
    }

    pub fn profile_id(&self) -> Option<String> {
        let ("user", id) = self.link()? else {
            return None;
        };
        let id = percent_encoding::percent_decode_str(id)
            .decode_utf8()
            .ok()?;
        account::valid_user(&id).then(|| id.into_owned())
    }

    pub fn direct(&self) -> Option<String> {
        let (kind, id) = self.link()?;
        (account::valid(id) && Tab::web_categories().any(|t| t.types() == kind))
            .then(|| format!("/{kind}s/{id}"))
    }
}

#[derive(Default)]
pub struct Batch {
    tracks: Vec<Track>,
    media: Vec<Item>,
    next: [Option<usize>; TAB_COUNT],
    best: String,
    profile_page: Option<Box<catalog::Batch>>,
}

fn names(value: &Value) -> String {
    items(value)
        .filter_map(|v| v["name"].as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

// Only use Spotify's next offset. The request itself stays on our regular
// search endpoint and changes from a mixed query to a single category.
fn next_offset(page: &Value, offset: usize) -> Option<usize> {
    let rows = page["items"].as_array()?;
    let end = offset.checked_add(rows.len())?;
    let next = if let Some(link) = page.get("next") {
        let link = link.as_str().filter(|s| !s.is_empty())?;
        if let Ok(url) = reqwest::Url::parse(link)
            && let Some((_, n)) = url.query_pairs().find(|(k, _)| k == "offset")
        {
            n.parse().ok()?
        } else {
            // Count raw slots, even if a result is null or already visible.
            end
        }
    } else {
        (page["total"].as_u64()? > end as u64).then_some(end)?
    };
    (next > offset).then_some(next)
}

impl Batch {
    pub fn profile(id: &str, page: catalog::Batch) -> Option<Self> {
        let info = page.profile.as_ref()?;
        Some(Self {
            media: vec![discovery::profile_item(id, &info.name, info.photo.clone())?],
            profile_page: Some(Box::new(page)),
            ..Default::default()
        })
    }

    pub fn with_profiles(mut self, page: catalog::Batch) -> Self {
        self.next[Tab::Profiles as usize] = page.next;
        self.media.extend(page.items);
        self
    }

    fn push(&mut self, v: &Value) {
        let uri = string(&v["uri"]);
        let Some((kind, _)) = crate::share::parts(&uri) else {
            return;
        };
        let name = string(&v["name"]);
        if name.is_empty() {
            return;
        }
        let (kind, subtitle) = match kind {
            "track" => {
                self.tracks.extend(account::track(v));
                return;
            }
            "episode" => {
                self.tracks.extend(crate::podcast::episode(v, None));
                return;
            }
            "artist" => (Kind::Artist, tr::artist().into()),
            "album" => {
                let year = v["release_date"]
                    .as_str()
                    .and_then(|d| d.get(..4))
                    .unwrap_or("");
                (
                    Kind::Album,
                    [year, &names(&v["artists"])]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(" • "),
                )
            }
            "playlist" => (Kind::Playlist, string(&v["owner"]["display_name"])),
            "show" => (Kind::Show, string(&v["publisher"])),
            "audiobook" => (Kind::Audiobook, names(&v["authors"])),
            _ => return,
        };
        let subtitle = if subtitle.is_empty() {
            kind.title().into()
        } else {
            subtitle
        };
        self.media
            .extend(discovery::item(v, kind, subtitle, art(&v["images"])).filter(Item::navigable));
    }

    pub fn parse(value: &Value, query: &Query) -> Self {
        let mut batch = Self::default();
        if query.direct().is_some() {
            batch.push(value);
            return batch;
        }
        for tab in Tab::web_categories() {
            if query.tab != Tab::All && tab != query.tab {
                continue;
            }
            let page = &value[format!("{}s", tab.types())];
            let rows = &page["items"];
            for row in items(rows) {
                batch.push(row)
            }
            batch.next[tab as usize] = next_offset(page, query.offset);
        }
        if query.tab == Tab::All {
            let best = &value["best_match"]["items"][0];
            batch.best = string(&best["uri"]);
            if !batch.best.is_empty()
                && !batch.tracks.iter().any(|t| t.uri == batch.best)
                && !batch.media.iter().any(|m| m.uri == batch.best)
            {
                batch.push(best);
            }
        }
        batch
    }
}

pub const HISTORY_LIMIT: usize = 30;
pub const QUICK_LIMIT: usize = 5;

// Keep display snapshots, never indices into a previous session's catalog.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub enum Recent {
    Query(String),
    Track(Track),
    Media(Item),
}

impl Recent {
    pub fn valid(&self) -> bool {
        match self {
            Self::Query(q) => !q.trim().is_empty() && q.chars().count() <= 250,
            Self::Track(t) => {
                !t.title.is_empty()
                    && matches!(share::parts(&t.uri), Some(("track" | "episode", _)))
            }
            Self::Media(m) => {
                !m.name.is_empty()
                    && m.navigable()
                    && share::parts(&m.uri)
                        .is_some_and(|(kind, _)| kind == Tab::media(m.kind).types())
            }
        }
    }

    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Query(a), Self::Query(b)) => a.to_lowercase() == b.to_lowercase(),
            (Self::Track(a), Self::Track(b)) if a.uri.is_empty() => {
                a.title == b.title && a.artist == b.artist
            }
            (Self::Track(a), Self::Track(b)) => a.uri == b.uri,
            (Self::Media(a), Self::Media(b)) => a.uri == b.uri,
            _ => false,
        }
    }
}

#[derive(Default)]
pub struct Results {
    pub term: String,
    pub tab: Tab,
    groups: [Vec<Id>; TAB_COUNT],
    pub strips: [scroll::Strip; TAB_COUNT],
    pub best: Option<(Tab, Id)>,
    next: [Option<usize>; TAB_COUNT],
    empty_pages: [u8; TAB_COUNT],
    pub pending: Option<Query>,
    pub error: Option<&'static str>,
    pub recent: Vec<Recent>,
    pub highlight: Option<usize>,
    pub scroll: f32,
    pub offline: bool,
    serial: u64,
}

impl Results {
    pub fn reset(&mut self, term: String) {
        *self = Self {
            term,
            recent: std::mem::take(&mut self.recent),
            serial: self.serial.wrapping_add(1),
            ..Default::default()
        };
    }

    pub fn ids(&self, tab: Tab) -> &[Id] {
        &self.groups[tab as usize]
    }

    pub fn tracks(&self) -> &[Id] {
        self.ids(if self.tab == Tab::All {
            Tab::Tracks
        } else if self.tab.songs() {
            self.tab
        } else {
            Tab::All
        })
    }

    pub fn more(&self) -> bool {
        self.has_more(self.tab)
    }
    pub fn has_more(&self, tab: Tab) -> bool {
        self.next[tab as usize].is_some()
    }

    // The top match and one result from each category come first. Reuse
    // the same IDs and first page as the full search, including offline.
    pub fn suggestions(&self) -> impl Iterator<Item = (Tab, Id)> + '_ {
        self.best
            .into_iter()
            .chain((0..QUICK_LIMIT).flat_map(move |i| {
                Tab::CATEGORIES.into_iter().filter_map(move |tab| {
                    let hit = (tab, *self.ids(tab).get(i)?);
                    (Some(hit) != self.best).then_some(hit)
                })
            }))
            .take(QUICK_LIMIT)
    }

    fn selection(&self, cmd: Command, rows: &[Id], player: &Player) -> Option<Recent> {
        use Command::*;
        let id = match cmd {
            Go(Page::Media(n)) | PlayFrom(Page::Media(n), _) => {
                let item = &player.catalog.entries.get(n)?.item;
                return self
                    .ids(Tab::media(item.kind))
                    .contains(&n)
                    .then(|| Recent::Media(item.clone()));
            }
            Choose(index) => *rows.get(index)?,
            PlaySingle(id) | Visit(id, _) | Like(id) | QueueAdd(id) => id,
            _ => return None,
        };
        (self.ids(Tab::Tracks).contains(&id) || self.ids(Tab::Episodes).contains(&id))
            .then(|| Recent::Track(player.tracks[id].clone()))
    }

    fn insert(&mut self, tab: Tab, id: Id) {
        let group = &mut self.groups[tab as usize];
        if !group.contains(&id) {
            group.push(id)
        }
    }

    fn rank(&mut self, p: &Player, best: &str) {
        let term = self.term.to_lowercase();
        self.best = Tab::CATEGORIES
            .into_iter()
            .flat_map(|tab| self.ids(tab).iter().map(move |&id| (tab, id)))
            .min_by_key(|&(tab, id)| {
                let (uri, title) = if tab.songs() {
                    let t = &p.tracks[id];
                    (&t.uri, &t.title)
                } else {
                    let m = &p.catalog.entries[id].item;
                    (&m.uri, &m.name)
                };
                if !best.is_empty() && uri == best {
                    0
                } else if title.to_lowercase() == term {
                    1
                } else {
                    2
                }
            });
    }

    pub fn apply(&mut self, q: Query, batch: Batch, live: &mut live::Live, p: &mut Player) {
        if self.pending.as_ref() != Some(&q) {
            return;
        }
        self.pending = None;
        let old_len = self.ids(q.tab).len();
        for t in batch.tracks {
            let tab = if t.uri.starts_with("spotify:episode:") {
                Tab::Episodes
            } else {
                Tab::Tracks
            };
            self.insert(tab, live.intern(p, t));
        }
        for m in batch.media {
            self.insert(Tab::media(m.kind), p.catalog.add(m));
        }
        // A pasted profile link already fetched the first page of public playlists.
        if let Some(page) = batch.profile_page
            && let [n] = self.ids(Tab::Profiles)
            && !p.catalog.entries[*n].data.busy
        {
            p.catalog.apply(Target::Detail(*n), 0, *page, vec![]);
        }
        if q.tab == Tab::All {
            self.next = batch.next;
            self.empty_pages = [0; TAB_COUNT];
            self.rank(p, &batch.best);
        } else {
            let i = q.tab as usize;
            self.next[i] = batch.next[i];
            // A whole page can be filtered or duplicated. Allow another page
            // automatically, then keep the cursor for manual continuation.
            self.empty_pages[i] = if self.ids(q.tab).len() == old_len {
                self.empty_pages[i].saturating_add(1)
            } else {
                0
            };
        }
    }

    fn local(&mut self, p: &Player, offline: bool) {
        self.offline = offline;
        for id in p.ids(Page::Search, &self.term, Sort::Custom, false) {
            if offline && id == 0 {
                continue;
            }
            let tab = if p.tracks[id].uri.starts_with("spotify:episode:") {
                Tab::Episodes
            } else {
                Tab::Tracks
            };
            self.groups[tab as usize].push(id);
        }
        let term = self.term.to_lowercase();
        for (i, e) in p.catalog.entries.iter().enumerate() {
            if !e.item.navigable() {
                continue;
            }
            if e.item.name.to_lowercase().contains(&term)
                || e.item.subtitle.to_lowercase().contains(&term)
            {
                self.insert(Tab::media(e.item.kind), i);
            }
        }
        self.rank(p, "");
    }
}

impl Spot {
    pub(super) fn search_history_open(&self, w: &Window, cx: &App) -> bool {
        self.page != Page::Search
            && self.popup.is_none()
            && self.search.focus_handle(cx).is_focused(w)
            && (!self.find.recent.is_empty() || !self.search.read(cx).content.trim().is_empty())
    }

    pub(super) fn submit_search(&mut self, cx: &mut Context<Self>) {
        if self.page != Page::Search {
            self.go(Page::Search, cx);
        }
        self.remember_search(Recent::Query(self.find.term.clone()));
        if self.search_delay.is_some() {
            self.send_search()
        } else if self.find.error.is_some() {
            self.load_search()
        }
    }

    pub(super) fn open_suggestion(
        &mut self,
        tab: Tab,
        id: Id,
        play: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.find.suggestions().any(|hit| hit == (tab, id)) {
            return;
        }
        let cmd = if tab.songs() {
            self.remember_search(Recent::Track(self.player.tracks[id].clone()));
            if play || tab == Tab::Episodes {
                if self.player.current == id {
                    Command::Toggle
                } else {
                    Command::PlaySingle(id)
                }
            } else {
                Command::Visit(id, Destination::Album)
            }
        } else {
            self.remember_search(Recent::Media(self.player.catalog.entries[id].item.clone()));
            Command::Go(Page::Media(id))
        };
        self.dispatch(cmd, w, cx);
    }

    pub(super) fn save_searches(&self) {
        if let Some(l) = &self.live
            && !l.user_id.is_empty()
        {
            l.request(account::Request::SaveSearches(
                l.user_id.clone(),
                self.find.recent.clone(),
            ));
        }
    }

    pub(super) fn remember_search(&mut self, entry: Recent) {
        if (self.live.is_some() || matches!(entry, Recent::Query(_))) && !entry.valid() {
            return;
        }
        self.find.recent.retain(|old| !old.same(&entry));
        self.find.recent.insert(0, entry);
        self.find.recent.truncate(HISTORY_LIMIT);
        self.save_searches();
    }

    pub(super) fn remember_result(&mut self, cmd: Command) {
        if self.page == Page::Search
            && !self.find.term.is_empty()
            && let Some(entry) = self.find.selection(cmd, &self.rows, &self.player)
        {
            self.remember_search(entry);
        }
    }

    pub(super) fn open_recent(
        &mut self,
        index: usize,
        play: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.find.recent.get(index).cloned() else {
            return;
        };
        let cmd = match entry.clone() {
            Recent::Query(term) => {
                self.remember_search(entry);
                self.search.update(cx, |f, cx| f.set(&term, cx));
                // Reopen on All, even if the previous search ended on a category.
                self.find.tab = Tab::All;
                self.go(Page::Search, cx);
                self.search_changed(term, cx);
                self.search.focus_handle(cx).focus(w);
                return;
            }
            Recent::Media(item) => {
                let n = self
                    .player
                    .catalog
                    .entries
                    .iter()
                    .position(|e| e.item.uri == item.uri)
                    .unwrap_or_else(|| self.player.catalog.add(item));
                let page = Page::Media(n);
                if play && self.player.source == page {
                    Command::Toggle
                } else if play {
                    Command::PlayFrom(page, None)
                } else if self.page == Page::Search {
                    self.card_command(ui::Preview::Page(page), Command::Go(page))
                } else {
                    Command::Go(page)
                }
            }
            Recent::Track(track) => {
                let id = if let Some(l) = &mut self.live {
                    l.intern_recent(&mut self.player, track)
                } else if let Some(id) = self
                    .player
                    .tracks
                    .iter()
                    .position(|t| t.title == track.title && t.artist == track.artist)
                {
                    id
                } else {
                    return;
                };
                let open = if play || self.player.tracks[id].uri.starts_with("spotify:episode:") {
                    if self.player.current == id && self.player.source == Page::Search {
                        Command::Toggle
                    } else {
                        Command::PlaySingle(id)
                    }
                } else {
                    Command::Visit(id, Destination::Album)
                };
                if !play && self.page == Page::Search {
                    self.card_command(ui::Preview::Track(id), open)
                } else {
                    open
                }
            }
        };
        // Keep the selected card under the pointer until it is opened.
        if !matches!(cmd, Command::Preview(_)) {
            self.remember_search(entry);
        }
        self.dispatch(cmd, w, cx);
    }

    pub(super) fn search_changed(&mut self, term: String, cx: &mut Context<Self>) {
        if self.find.term == term && !self.find.offline {
            return;
        }
        self.search_delay.take();
        self.find.reset(term);
        // Typing in the floating field must not disturb a scrolled playlist.
        if self.page == Page::Search {
            self.invalidate();
            self.controls_motion.reset();
            self.sort = Sort::Custom;
            self.desc = false;
        }
        if !self.find.term.is_empty() {
            if self.live.is_none()
                || self
                    .live
                    .as_ref()
                    .is_some_and(|l| l.issue == Some(auth::SessionIssue::Offline))
            {
                self.find.local(&self.player, self.live.is_some());
            } else if self.find.term.chars().count() > 250 {
                self.find.error = Some(tr::query_too_long());
            } else {
                self.find.pending = Some(Query {
                    term: self.find.term.clone(),
                    serial: self.find.serial,
                    ..Default::default()
                });
                self.search_delay = Some(cx.spawn(async move |weak, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(300))
                        .await;
                    let _ = weak.update(cx, |s, _| s.send_search());
                }));
            }
        }
        cx.notify();
    }

    pub(super) fn send_search(&mut self) {
        self.search_delay.take();
        if let (Some(l), Some(q)) = (&self.live, &self.find.pending) {
            l.request(account::Request::Search(q.clone()));
        }
    }

    pub(super) fn load_search(&mut self) {
        self.load_search_tab(self.find.tab);
    }

    pub(super) fn prefetch_search(&self, tab: Tab, cx: &mut Context<Self>) -> bool {
        let selected = self.find.tab;
        let serial = self.find.serial;
        let ready = move |s: &Self| {
            s.page == Page::Search
                && s.find.tab == selected
                && s.find.serial == serial
                && s.find.has_more(tab)
                && s.find.empty_pages[tab as usize] < 2
                && s.find.pending.is_none()
                && s.find.error.is_none()
                && !s.find.offline
                && s.live.as_ref().is_some_and(|l| l.issue.is_none())
        };
        if !ready(self) {
            return false;
        }
        let weak = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = weak.update(cx, |s, cx| {
                if ready(s) {
                    s.load_search_tab(tab);
                    cx.notify();
                }
            });
        });
        true
    }

    fn load_search_tab(&mut self, tab: Tab) {
        if self.live.is_none()
            || self.find.offline
            || self.find.pending.is_some()
            || self.find.term.is_empty()
            || self.find.term.chars().count() > 250
            || (tab != Tab::All && !self.find.has_more(tab))
        {
            return;
        }
        self.find.error = None;
        self.find.serial = self.find.serial.wrapping_add(1);
        self.find.pending = Some(Query {
            term: self.find.term.clone(),
            tab,
            offset: self.find.next[tab as usize].unwrap_or_default(),
            serial: self.find.serial,
        });
        self.send_search();
    }
}

#[cfg(test)]
mod tests {
    use super::{Batch, Player, Query, Results, Tab, Track, next_offset};
    use crate::{Kind, Page, Spot, input};
    use gpui::{TestAppContext, px, size};
    use serde_json::json;

    #[test]
    fn every_search_category_uses_its_own_advancing_offset() {
        let mut page = json!({});
        for tab in Tab::web_categories() {
            let n = 10 * tab as usize;
            page[format!("{}s", tab.types())] = json!({
                "items": [null],
                "next": format!("https://api.spotify.com/v1/search?q=test&offset={n}&limit=10"),
            });
        }
        let mixed = Batch::parse(&page, &Query::default());
        for tab in Tab::web_categories() {
            assert_eq!(mixed.next[tab as usize], Some(10 * tab as usize));
            let q = Query {
                tab,
                offset: 990,
                ..Default::default()
            };
            let mut last = json!({});
            last[format!("{}s", tab.types())] = json!({
                "items": [null], "next": "https://api.spotify.com/v1/search?offset=1000"
            });
            let results = Batch::parse(&last, &q);
            assert_eq!(results.next[tab as usize], Some(1000));
            assert_eq!(results.next.iter().flatten().count(), 1);
        }
    }

    #[test]
    fn search_offsets_stop_at_the_end_or_when_the_cursor_repeats() {
        let mut page = json!({"items":[null,null],"total":15});
        assert_eq!(next_offset(&page, 10), Some(12));
        assert_eq!(next_offset(&page, 13), None);
        page["next"] = json!(null);
        assert_eq!(next_offset(&page, 10), None);
        page["next"] = json!("https://api.spotify.com/v1/search?offset=10");
        assert_eq!(next_offset(&page, 10), None);
        assert_eq!(next_offset(&page, 20), None);
    }

    #[gpui::test]
    fn quick_search_keeps_the_playlist_in_place_and_opens_the_selected_match(
        cx: &mut TestAppContext,
    ) {
        cx.update(input::bind);
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        spot.update(cx, |s, cx| {
            s.motion[0].jump(110.);
            s.selected = Some(3);
            cx.notify();
        });
        cx.simulate_keystrokes("ctrl-l");
        cx.simulate_input("Kavinsky");
        cx.run_until_parked();
        spot.read_with(cx, |s, _| {
            assert_eq!(s.page, Page::List(0));
            assert_eq!(s.motion[0].y, 110.);
            assert_eq!(s.selected, Some(3));
            let top = s.find.best.unwrap();
            assert_eq!(top.0, Tab::Artists);
            assert_eq!(s.find.suggestions().next(), Some(top));
            assert_eq!(s.find.suggestions().filter(|hit| *hit == top).count(), 1);
        });
        let search = cx.debug_bounds("search").unwrap();
        let menu = cx.debug_bounds("search-history").unwrap();
        assert!(menu.top() >= search.bottom());
        assert!(menu.contains(&cx.debug_bounds("suggestion-0").unwrap().center()));
        cx.simulate_keystrokes("down enter");
        cx.run_until_parked();
        spot.read_with(cx, |s, _| {
            let Page::Media(i) = s.page else {
                panic!("expected an artist")
            };
            assert_eq!(s.player.catalog.entries[i].item.kind, Kind::Artist);
            assert!(matches!(
                s.find.recent.as_slice(),
                [super::Recent::Media(_)]
            ));
        });
    }

    #[gpui::test]
    fn quick_search_enter_opens_compact_results_with_a_single_filter_row(cx: &mut TestAppContext) {
        cx.update(input::bind);
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        cx.simulate_resize(size(px(760.), px(490.)));
        cx.simulate_keystrokes("ctrl-l");
        cx.simulate_input("Kavinsky");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        spot.read_with(cx, |s, _| {
            assert_eq!(s.page, Page::Search);
            assert_eq!(s.find.term, "Kavinsky");
            assert_eq!(s.find.tracks(), &[0, 6, 16]);
        });
        let all = cx.debug_bounds("search-All").unwrap();
        let album = cx.debug_bounds("search-Albums").unwrap();
        let best = cx.debug_bounds("best-match").unwrap();
        assert_eq!(all.top(), album.top());
        assert!(best.top() > all.bottom());
        assert_eq!(best.size.height, px(104.));
        assert!(best.contains(&cx.debug_bounds("best-play").unwrap().center()));
    }

    #[test]
    fn direct_links_are_bounded_to_supported_spotify_objects() {
        let id = "6rqhFgbbKwnb9MLmUQDhG6";
        let direct = |term| {
            Query {
                term,
                ..Default::default()
            }
            .direct()
        };
        for tab in Tab::web_categories() {
            let kind = tab.types();
            let path = Some(format!("/{kind}s/{id}"));
            assert_eq!(direct(format!("spotify:{kind}:{id}")), path);
            assert_eq!(
                direct(format!(
                    "https://open.spotify.com/intl-uk/{kind}/{id}?si=xyz"
                )),
                path
            );
        }
        assert_eq!(direct(format!("https://example.com/album/{id}")), None);
        assert_eq!(direct(format!("spotify:unknown:{id}")), None);
        assert_eq!(direct("artist:who?".into()), None);
    }

    #[test]
    fn profile_links_use_user_ids_and_never_request_media_paths() {
        let query = |term: &str| Query {
            term: term.into(),
            ..Default::default()
        };
        for term in [
            "spotify:user:public%20user",
            "https://open.spotify.com/intl-uk/user/public%20user?si=abc",
        ] {
            assert_eq!(query(term).profile_id().as_deref(), Some("public user"));
            assert_eq!(query(term).direct(), None);
        }
        assert_eq!(query("spotify:user:6rqhFgbbKwnb9MLmUQDhG6").direct(), None);
        for term in [
            "spotify:user:..",
            "spotify:user:x:playlist:xx",
            "https://open.spotify.com/user/..%2Fme",
            "https://example.com/user/name",
        ] {
            assert_eq!(query(term).profile_id(), None);
        }
    }

    #[test]
    fn compilation_artist_is_not_a_search_destination_but_albums_are() {
        let artist =
            json!({"uri":"spotify:artist:0LyfQWJT6nXafLPZqxe9Of","name":"Різні виконавці"});
        let page = json!({
            "best_match":{"items":[artist]},
            "artists":{"items":[artist,{"uri":"spotify:artist:1111111111111111111111","name":" various ARTISTS "}]},
            "albums":{"items":[{"uri":"spotify:album:2222222222222222222222","name":"Compilation","artists":[artist]}]}
        });
        let results = Batch::parse(&page, &Query::default());
        assert_eq!(results.media.len(), 1);
        assert_eq!(results.media[0].kind, Kind::Album);
        assert_eq!(results.media[0].subtitle, "Різні виконавці");
    }

    #[test]
    fn offline_results_exclude_idle_player_and_separate_episodes() {
        let mut player = Player::empty();
        player.tracks.push(Track {
            uri: "spotify:episode:6rqhFgbbKwnb9MLmUQDhG6".into(),
            title: "Грає".into(),
            ..Default::default()
        });
        let mut r = Results {
            term: "грає".into(),
            ..Default::default()
        };
        r.local(&player, true);
        assert_eq!(r.ids(Tab::Episodes), [1]);
        assert!(r.tracks().is_empty());
    }
}
