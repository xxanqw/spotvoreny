//! Stable page handles for Spotify entities. Only the offline demo creates sample shelves.
use crate::i18n as tr;
use crate::model::{Id, Page, Playlist, Track};
use crate::release::{Format, Group, Release};
use serde::{Deserialize, Serialize};

pub const LIKED_URI: &str = "spotify:collection:tracks";
pub const EPISODES_URI: &str = "spotify:collection:your-episodes";

// Compilation credits can be localized, or arrive without an artist ID.
pub fn various_artists(id: &str, name: &str) -> bool {
    id.strip_prefix("spotify:artist:").unwrap_or(id) == "0LyfQWJT6nXafLPZqxe9Of"
        || name.trim().eq_ignore_ascii_case("Various Artists")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Playlist,
    Radio,
    Dj,
    Album,
    Artist,
    Show,
    Audiobook,
    Profile,
}
impl Kind {
    pub fn title(self) -> &'static str {
        match self {
            Self::Dj => "DJ Mix",
            Self::Radio => tr::track_radio(),
            Self::Playlist => tr::playlist(),
            Self::Album => tr::album(),
            Self::Artist => tr::artist(),
            Self::Show => tr::podcast(),
            Self::Audiobook => tr::audiobook(),
            Self::Profile => tr::profile(),
        }
    }
    pub fn context(self) -> bool {
        matches!(self, Self::Playlist | Self::Album)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Item {
    pub kind: Kind,
    pub uri: String,
    pub name: String,
    pub subtitle: String,
    pub image: String,
    pub art: usize,
}

impl Item {
    pub fn navigable(&self) -> bool {
        self.kind != Kind::Artist || !various_artists(&self.uri, &self.name)
    }

    pub fn subtitle_text(&self) -> String {
        match self.kind {
            Kind::Artist => tr::artist_stats(&self.subtitle),
            Kind::Profile => tr::profile().into(),
            _ => self.subtitle.clone(),
        }
    }
    pub fn has_subtitle(&self) -> bool {
        !self.subtitle.is_empty()
            && if self.kind == Kind::Artist {
                tr::credit(&self.subtitle) != tr::artist()
            } else {
                self.subtitle != self.kind.title()
            }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct PublicProfile {
    pub name: String,
    pub photo: String,
    pub followers: Option<u64>,
    pub following: Option<u64>,
    pub total: u64,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct ArtistProfile {
    pub followers: Option<u64>,
    pub listeners: Option<u64>,
    pub cities: Vec<ListenerCity>,
    pub links: Vec<(String, String)>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ListenerCity {
    pub name: String,
    pub listeners: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArtistFact {
    Verified,
    Releases(String),
    EditorialPlaylists(String),
    Tours(String),
    Registered(String),
    FreshFinds(String),
}

#[derive(Default)]
pub struct ArtistFacts {
    pub page: PageData,
    pub rows: Vec<ArtistFact>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct HomeSection {
    #[serde(default)]
    pub section_id: Option<SectionId>,
    #[serde(default)]
    pub next: Option<usize>,
    pub title: String,
    pub shortcuts: bool,
    pub cards: Vec<Item>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Batch {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_music_video: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browse: Option<crate::browse::Response>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dj_menu: Option<crate::dj::Menu>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playlist: Option<Box<crate::playlist::Info>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub credits: Vec<crate::playlist::credits::Attribution>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contributors: Vec<crate::playlist::credits::User>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mix: crate::mix::Rows,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub home: Vec<HomeSection>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub playlist_uris: Vec<String>,
    #[serde(default)]
    pub releases: std::collections::HashMap<String, Release>,
    #[serde(default)]
    pub profile: Option<PublicProfile>,
    #[serde(default)]
    pub pinned: Vec<String>,
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub library_added: std::collections::HashMap<String, i64>,
    pub tracks: Vec<Track>,
    pub items: Vec<Item>,
    pub related: Vec<Item>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub appears_on: Vec<Item>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub discovered_on: Vec<Item>,
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub plays: std::collections::HashMap<String, u64>,
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub playability: std::collections::HashMap<String, bool>,
    #[serde(default)]
    pub description: String,
    pub bio: String,
    pub banner: String,
    pub photo: String,
    pub stats: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified_artist: Option<String>,
    pub world_rank: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist_profile: Option<Box<ArtistProfile>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artist_facts: Vec<ArtistFact>,
    pub gallery: Vec<String>,
    pub follow: Option<bool>,
    pub next: Option<usize>,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SectionId([u8; 22]);
impl SectionId {
    pub fn parse(uri: &str) -> Option<Self> {
        let id = uri.strip_prefix("spotify:section:")?;
        crate::account::valid(id).then_some(Self(id.as_bytes().try_into().ok()?))
    }

    pub fn uri(self) -> String {
        format!("spotify:section:{}", String::from_utf8_lossy(&self.0))
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    Browse(Option<crate::browse::Id>, tr::Language),
    BrowseSection(Option<crate::browse::Id>, usize, SectionId, tr::Language),
    Home(crate::i18n::Language),
    Section(usize, SectionId, crate::i18n::Language),
    Profile,
    Library,
    SavedAlbums,
    SavedShows,
    FollowedArtists,
    Detail(usize),
    ArtistFacts(usize, tr::Language),
    Releases(usize, Group),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LoadError {
    Access,
    RateLimit,
    Unavailable,
}
#[derive(Default)]
pub struct PageData {
    pub ids: Vec<Id>,
    pub next: Option<usize>,
    pub busy: bool,
    pub error: Option<LoadError>,
    pub loaded: bool,
    pub section_id: Option<SectionId>,
    pub empty_pages: u8,
    pub strip: std::cell::OnceCell<crate::scroll::Strip>,
}
impl PageData {
    pub fn stalled(&self) -> bool {
        // A section can contain a page of duplicates or unsupported cards.
        // Allow one advancing empty page before requiring manual continuation.
        self.empty_pages >= if self.section_id.is_some() { 2 } else { 1 }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ArtistTab {
    #[default]
    AppearsOn,
    Related,
    DiscoveredOn,
}

impl ArtistTab {
    pub const ALL: [Self; 3] = [Self::AppearsOn, Self::Related, Self::DiscoveredOn];

    pub fn title(self) -> &'static str {
        match self {
            Self::AppearsOn => tr::appears_on(),
            Self::Related => tr::related(),
            Self::DiscoveredOn => tr::discovered_on(),
        }
    }
}

#[derive(Default)]
pub struct Details {
    pub playlist: Option<Box<crate::playlist::Info>>,
    pub public_profile: Option<Box<PublicProfile>>,
    pub tuning: bool,
    pub verified: bool,
    pub world_rank: Option<u32>,
    pub artist_profile: Option<Box<ArtistProfile>>,
    pub artist_facts: Option<Box<ArtistFacts>>,
    pub gallery: Vec<String>,
    pub photo_index: usize,
    pub release: Option<Box<Release>>,
    pub group: Group,
    pub discography: [PageData; 3],
    pub popular_expanded: bool,
    pub artist_tab: ArtistTab,
    pub artist_pages: [PageData; 3],
    pub bio: String,
    pub banner: String,
    pub follow: Option<bool>,
    pub saving: bool,
}
pub struct Entry {
    pub item: Item,
    pub data: PageData,
    pub details: Details,
}
impl Entry {
    pub fn track_ids(&self) -> &[Id] {
        // A public profile contains catalog handles for playlists.
        if self.item.kind == Kind::Profile {
            &[]
        } else {
            &self.data.ids
        }
    }
}
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum LibraryFilter {
    #[default]
    All,
    Playlists,
    Albums,
    Singles,
    Artists,
    Podcasts,
}
impl LibraryFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => tr::library(),
            Self::Playlists => tr::playlists(),
            Self::Albums => tr::albums(),
            Self::Singles => tr::singles(),
            Self::Artists => tr::artists(),
            Self::Podcasts => tr::podcasts(),
        }
    }

    pub fn matches(self, page: Page, catalog: &Catalog) -> bool {
        if self == Self::All {
            return true;
        }
        let Page::Media(i) = page else {
            return self == Self::Playlists;
        };
        let entry = &catalog.entries[i];
        match entry.item.kind {
            Kind::Artist => self == Self::Artists,
            Kind::Show => self == Self::Podcasts,
            Kind::Album => {
                let single = entry
                    .details
                    .release
                    .as_ref()
                    .is_some_and(|r| matches!(r.format, Format::Single | Format::Ep));
                self == if single { Self::Singles } else { Self::Albums }
            }
            _ => self == Self::Playlists,
        }
    }
}

#[derive(Default)]
pub struct Catalog {
    pub browse: std::collections::HashMap<Option<crate::browse::Id>, crate::browse::Page>,
    pub mix: crate::mix::Library,
    pub plays: std::collections::HashMap<String, u64>,
    pub home: PageData,
    pub sections: Vec<(String, PageData)>,
    pub features: Vec<(String, Id)>,
    pub shortcuts: Vec<Page>,
    pub profile_url: Option<reqwest::Url>,
    pub profile: PageData,
    pub profile_info: Option<PublicProfile>,
    pub saved: PageData,
    pub albums: PageData,
    pub shows: PageData,
    pub episodes: Option<usize>,
    pub artists: PageData,
    pub pinned: std::collections::HashSet<String>,
    pub library_added: std::collections::HashMap<String, i64>,
    pub owners: std::collections::HashMap<usize, String>,
    pub entries: Vec<Entry>,
    pub recent: PageData,
}
impl Catalog {
    pub fn profile_data(&self, page: Page) -> Option<&PageData> {
        match page {
            Page::Profile => Some(&self.profile),
            Page::Media(n) => self
                .entries
                .get(n)
                .filter(|e| e.item.kind == Kind::Profile)
                .map(|e| &e.data),
            _ => None,
        }
    }

    pub fn current(&self, target: Target) -> bool {
        match target {
            Target::Detail(n) | Target::Releases(n, _) => {
                self.entries.get(n).is_some_and(|e| e.item.navigable())
            }
            Target::ArtistFacts(n, language) => {
                language == tr::current()
                    && self
                        .entries
                        .get(n)
                        .is_some_and(|e| e.item.kind == Kind::Artist && e.item.navigable())
            }
            Target::Browse(_, language) | Target::Home(language) => {
                language == crate::i18n::current()
            }
            Target::BrowseSection(page, row, id, language) => {
                language == tr::current()
                    && self
                        .browse
                        .get(&page)
                        .and_then(|p| p.rows.get(row))
                        .and_then(|row| row.media.section_id)
                        == Some(id)
            }
            Target::Section(i, id, language) => {
                language == crate::i18n::current()
                    && self.sections.get(i).and_then(|(_, data)| data.section_id) == Some(id)
            }
            _ => true,
        }
    }

    pub fn data(&mut self, target: Target) -> &mut PageData {
        match target {
            Target::Browse(id, _) => &mut self.browse.entry(id).or_default().data,
            Target::BrowseSection(page, row, ..) => {
                &mut self.browse.get_mut(&page).unwrap().rows[row].media
            }
            Target::Home(_) => &mut self.home,
            Target::Section(i, ..) => &mut self.sections[i].1,
            Target::Library => &mut self.saved,
            Target::SavedAlbums => &mut self.albums,
            Target::SavedShows => &mut self.shows,
            Target::FollowedArtists => &mut self.artists,
            Target::Profile => &mut self.profile,
            Target::Detail(n) => &mut self.entries[n].data,
            Target::ArtistFacts(n, _) => {
                &mut self.entries[n]
                    .details
                    .artist_facts
                    .get_or_insert_with(Default::default)
                    .page
            }
            Target::Releases(n, group) => &mut self.entries[n].details.discography[group as usize],
        }
    }
    pub fn add(&mut self, item: Item) -> usize {
        if let Some((i, entry)) = self
            .entries
            .iter_mut()
            .enumerate()
            .find(|(_, v)| v.item.uri == item.uri)
        {
            // A refreshed shelf can rename a playlist or replace its cover.
            // Preserve the entry ID and any richer details from an open page.
            if !item.name.is_empty() {
                entry.item.name = item.name;
            }
            if entry.item.subtitle.is_empty() {
                entry.item.subtitle = item.subtitle;
            }
            if !item.image.is_empty()
                && (!entry.data.loaded
                    || entry.item.image.is_empty()
                    || item.kind == Kind::Playlist)
            {
                entry.item.image = item.image;
            }
            return i;
        }
        let i = self.entries.len();
        self.entries.push(Entry {
            item,
            data: Default::default(),
            details: Default::default(),
        });
        i
    }
    // Keep saved episodes on their own browsable page, separate from Liked
    // Songs. The page handle survives reloading either collection.
    pub fn episode_collection(&mut self) -> usize {
        if let Some(n) = self.episodes {
            return n;
        }
        let n = self.add(Item {
            kind: Kind::Show,
            uri: EPISODES_URI.into(),
            name: tr::saved_episodes().into(),
            subtitle: String::new(),
            image: String::new(),
            art: 0,
        });
        self.episodes = Some(n);
        n
    }

    pub fn saved_episodes(&self) -> &[Id] {
        self.episodes.map_or(&[], |n| &self.entries[n].data.ids)
    }

    pub fn clear_home(&mut self) {
        self.home = PageData::default();
        self.sections.clear();
        self.features.clear();
        self.shortcuts.clear();
    }
    pub fn apply(&mut self, target: Target, offset: usize, mut batch: Batch, tracks: Vec<Id>) {
        if let Target::Browse(id, _) = target {
            return self.apply_browse(id, offset, batch);
        }
        if let Target::ArtistFacts(n, _) = target {
            let facts = self.entries[n]
                .details
                .artist_facts
                .get_or_insert_with(Default::default);
            facts.rows = batch.artist_facts;
            facts.page = PageData {
                loaded: true,
                ..Default::default()
            };
            return;
        }
        if matches!(target, Target::Home(_)) {
            self.clear_home();
            let mut featured = std::collections::HashSet::new();
            for section in batch.home {
                let mut ids = Vec::new();
                for card in section.cards.into_iter().filter(Item::navigable) {
                    let release = batch.releases.remove(&card.uri);
                    let i = self.add(card);
                    let entry = &mut self.entries[i];
                    if let Some(release) = release
                        && entry.details.release.is_none()
                    {
                        entry.details.release = Some(Box::new(release));
                    }
                    if !ids.contains(&i) {
                        ids.push(i)
                    }
                }
                if section.shortcuts {
                    self.shortcuts.extend(ids.into_iter().map(Page::Media));
                } else if let [id] = ids.as_slice()
                    && section.next.is_none()
                {
                    // Spotify sends each discovery card as its own section.
                    // Classify before the UI filters a mixed shelf down to one item.
                    if featured.insert(*id) {
                        self.features.push((section.title, *id));
                    }
                } else if !ids.is_empty() {
                    self.sections.push((
                        section.title,
                        PageData {
                            ids,
                            section_id: section.section_id,
                            // The feed, including cached previews, may be a
                            // sample rather than a prefix of the full section.
                            next: section.next.map(|_| 0),
                            loaded: true,
                            ..Default::default()
                        },
                    ));
                }
            }
            self.home = PageData {
                loaded: true,
                ..Default::default()
            };
            return;
        }
        let ids: Vec<_> = batch
            .items
            .into_iter()
            .filter(Item::navigable)
            .map(|item| {
                let owner = (target == Target::Library
                    && item.kind == Kind::Playlist
                    && !item.subtitle.is_empty())
                .then(|| item.subtitle.clone());
                let description =
                    (matches!(target, Target::Section(..) | Target::BrowseSection(..))
                        && item.kind == Kind::Playlist)
                        .then(|| item.subtitle.clone());
                let release = batch.releases.remove(&item.uri);
                let i = self.add(item);
                let entry = &mut self.entries[i];
                if let Some(release) = release
                    && !entry.data.loaded
                {
                    entry.details.release = Some(Box::new(release));
                }
                if let Some(description) = description
                    && !description.is_empty()
                {
                    self.entries[i].item.subtitle = description;
                }
                if let Some(owner) = owner {
                    self.owners.insert(i, owner);
                }
                i
            })
            .collect();
        self.plays.extend(batch.plays);
        let artist_pages = [batch.appears_on, batch.related, batch.discovered_on].map(|cards| {
            cards
                .into_iter()
                .filter(Item::navigable)
                .map(|card| {
                    let release = batch.releases.remove(&card.uri);
                    let i = self.add(card);
                    if let Some(release) = release
                        && !self.entries[i].data.loaded
                    {
                        self.entries[i].details.release = Some(Box::new(release));
                    }
                    i
                })
                .collect::<Vec<_>>()
        });
        if target == Target::Library {
            self.pinned = batch.pinned.into_iter().collect();
            // The independently fetched shows can finish before libraryV3.
            self.library_added
                .retain(|uri, _| uri.starts_with("spotify:show:"));
            self.library_added.extend(batch.library_added);
            // The streaming grant can arrive after the Web API fallback.
            self.albums = PageData::default();
            self.artists = PageData::default();
        } else if matches!(target, Target::SavedAlbums | Target::SavedShows) {
            self.library_added.extend(batch.library_added);
        }
        let public_profile =
            matches!(target, Target::Detail(n) if self.entries[n].item.kind == Kind::Profile);
        if target == Target::Profile && offset == 0 {
            self.profile_info = batch.profile;
        } else if public_profile
            && offset == 0
            && let Target::Detail(n) = target
        {
            self.entries[n].details.public_profile = batch.profile.map(Box::new);
        }
        let data = self.data(target);
        data.error = None;
        data.busy = false;
        data.loaded = true;
        data.next = batch.next;
        if offset == 0 && !(matches!(target, Target::Section(..)) && ids.is_empty()) {
            data.ids.clear();
        }
        if let Target::Releases(n, Group::All) = target
            && offset == 0
        {
            let all = PageData {
                ids,
                loaded: true,
                next: batch.next,
                ..Default::default()
            };
            // A complete first page can serve every tab without another request.
            if all.next.is_none() {
                let mut pages = [
                    PageData::default(),
                    PageData::default(),
                    PageData::default(),
                ];
                for &id in &all.ids {
                    let group = match self.entries[id]
                        .details
                        .release
                        .as_deref()
                        .map(|r| r.format)
                    {
                        Some(Format::Single | Format::Ep) => Group::Singles,
                        Some(Format::Compilation) => continue,
                        _ => Group::Albums,
                    };
                    pages[group as usize].ids.push(id);
                }
                pages[Group::Albums as usize].loaded = true;
                pages[Group::Singles as usize].loaded = true;
                self.entries[n].details.discography = pages;
            }
            self.entries[n].details.discography[Group::All as usize] = all;
            return;
        }
        if public_profile
            || matches!(
                target,
                Target::Section(..)
                    | Target::BrowseSection(..)
                    | Target::Library
                    | Target::SavedAlbums
                    | Target::SavedShows
                    | Target::FollowedArtists
                    | Target::Profile
                    | Target::Releases(..)
            )
        {
            let previous = data.ids.len();
            for id in ids {
                if !data.ids.contains(&id) {
                    data.ids.push(id)
                }
            }
            // A duplicate-only page can still have a valid continuation.
            // Keep manual paging available without starting a request loop.
            data.empty_pages = if offset > 0 && data.ids.len() == previous {
                data.empty_pages.saturating_add(1)
            } else {
                0
            };
            data.next = data.next.filter(|&n| n > offset);
            return;
        }
        let start = data.ids.len();
        data.ids.extend(tracks);
        if let Target::Detail(n) = target {
            let entry = &mut self.entries[n];
            if offset == 0 {
                if let Some(release) = batch.releases.remove(&entry.item.uri) {
                    entry.details.release = Some(Box::new(release));
                }
                if entry.item.kind == Kind::Playlist && !batch.description.trim().is_empty() {
                    entry.item.subtitle = batch.description;
                }
                if !batch.photo.is_empty() {
                    entry.item.image = batch.photo;
                }
                if !batch.stats.is_empty() {
                    entry.item.subtitle = batch.stats;
                }
                if entry.item.kind == Kind::Artist {
                    entry.details.verified =
                        batch.verified_artist.as_deref() == Some(entry.item.uri.as_str());
                    entry.details.world_rank = batch.world_rank;
                    entry.details.artist_profile = batch.artist_profile;
                    entry.details.gallery = batch.gallery;
                    if entry.details.gallery.is_empty() {
                        for url in [&entry.item.image, &batch.banner] {
                            if !url.is_empty() && !entry.details.gallery.contains(url) {
                                entry.details.gallery.push(url.clone());
                            }
                        }
                    }
                    entry.details.photo_index = 0;
                }
                entry.details.bio = batch.bio;
                entry.details.banner = batch.banner;
                entry.details.playlist = batch.playlist;
                entry.details.follow = batch.follow;
                if entry.item.kind == Kind::Artist {
                    let detail = &mut entry.details;
                    for (page, ids) in detail.artist_pages.iter_mut().zip(artist_pages) {
                        page.ids = ids;
                    }
                    if detail.artist_pages[detail.artist_tab as usize]
                        .ids
                        .is_empty()
                        && let Some(tab) = ArtistTab::ALL
                            .into_iter()
                            .find(|tab| !detail.artist_pages[*tab as usize].ids.is_empty())
                    {
                        detail.artist_tab = tab;
                    }
                }
            }
            if let Some(info) = entry.details.playlist.as_mut()
                && batch.credits.len() == entry.data.ids.len() - start
            {
                info.credits.append(start, batch.credits);
                info.credits.include_authors(&batch.contributors);
            }
        }
    }

    pub fn set_saved(&mut self, n: usize, on: bool) {
        self.artists.ids.retain(|i| *i != n);
        self.albums.ids.retain(|i| *i != n);
        self.shows.ids.retain(|i| *i != n);
        self.saved.ids.retain(|i| *i != n);
        if on {
            self.library_added.insert(
                self.entries[n].item.uri.clone(),
                librespot_core::date::Date::now_utc().as_timestamp_ms(),
            );
            if self.entries[n].item.kind == Kind::Show {
                self.shows.ids.insert(0, n)
            } else if self.entries[n].item.kind == Kind::Album
                && self.albums.loaded
                && !self.saved.loaded
            {
                self.albums.ids.insert(0, n)
            } else {
                self.saved.ids.insert(0, n)
            }
        } else {
            self.library_added.remove(&self.entries[n].item.uri);
            self.pinned.remove(&self.entries[n].item.uri);
        }
    }
    // libraryV3 includes personalized Spotify playlists that /me/playlists
    // omits. Keep the Web API handles for editable lists and merge by URI.
    pub fn library(&self, lists: &[Playlist]) -> Vec<(Page, bool)> {
        let web: std::collections::HashMap<_, _> = lists
            .iter()
            .enumerate()
            .map(|(i, list)| (list.uri.as_str(), i))
            .collect();
        let mut order = Vec::with_capacity(lists.len() + self.saved.ids.len() + 1);
        let mut seen = std::collections::HashSet::new();
        for pinned in [true, false] {
            if !pinned && !seen.contains(LIKED_URI) {
                order.push((Page::Liked, false));
                seen.insert(LIKED_URI);
            }
            for &n in self
                .episodes
                .iter()
                .chain(&self.saved.ids)
                .chain(&self.albums.ids)
                .chain(&self.artists.ids)
                .chain(&self.shows.ids)
            {
                let item = &self.entries[n].item;
                let uri = item.uri.as_str();
                if self.pinned.contains(uri) != pinned || !seen.insert(uri) {
                    continue;
                }
                let page = if uri == LIKED_URI {
                    Page::Liked
                } else if item.kind != Kind::Dj
                    && let Some(&i) = web.get(uri)
                    && lists[i].owner_id != "spotify"
                {
                    Page::List(i)
                } else {
                    Page::Media(n)
                };
                order.push((page, pinned));
            }
        }
        for (i, p) in lists.iter().enumerate() {
            // A completed libraryV3 snapshot includes Spotify mixes. A stale
            // /me/playlists page must not resurrect one after an unsave.
            if p.owner_id == "spotify"
                && self.saved.loaded
                && !self.saved.busy
                && self.saved.error.is_none()
            {
                continue;
            }
            if !seen.contains(p.uri.as_str()) {
                let page = if crate::dj::is_dj(&p.uri)
                    && let Some(n) = self.entries.iter().position(|e| e.item.uri == p.uri)
                {
                    Page::Media(n)
                } else {
                    Page::List(i)
                };
                order.push((page, false));
            }
        }
        order
    }
    fn demo_sections() -> [(usize, &'static str); 4] {
        [
            (0, tr::made_for_you()),
            (1, tr::top_mixes()),
            (2, tr::new_releases()),
            (3, tr::top_artists()),
        ]
    }
    pub fn localize_demo(&mut self, tracks: &[Track]) {
        for entry in &mut self.entries {
            let item = &mut entry.item;
            if item.uri.starts_with("demo:playlist:0:") {
                item.subtitle = tr::demo_playlist().into();
            } else if let Some(i) = item
                .uri
                .strip_prefix("demo:playlist:1:")
                .and_then(|i| i.parse::<usize>().ok())
            {
                item.name = tr::mix(i + 1);
            } else if item.kind == Kind::Artist
                && let Some(&id) = entry.data.ids.last()
            {
                let t = &tracks[id];
                entry.details.bio = tr::demo_bio(&t.artist, &t.album);
            }
        }

        for ((title, _), (_, label)) in self.sections.iter_mut().zip(Self::demo_sections()) {
            *title = label.into();
        }
        for (title, _) in &mut self.features {
            *title = tr::for_you().into();
        }
    }
    pub fn demo(tracks: &[Track], lists: &[Playlist]) -> Self {
        let mut c = Self::default();
        c.shortcuts.push(Page::Liked);
        c.shortcuts.extend((0..lists.len()).map(Page::List));
        let mut shelves: [PageData; 4] = Default::default();
        for (i, t) in tracks.iter().enumerate() {
            let artist = c.add(Item {
                kind: Kind::Artist,
                uri: format!("demo:artist:{}", t.artist),
                name: t.artist.clone(),
                subtitle: tr::artist().into(),
                image: String::new(),
                art: t.art,
            });
            let album = c.add(Item {
                kind: Kind::Album,
                uri: format!("demo:album:{}", t.album),
                name: t.album.clone(),
                subtitle: t.artist.clone(),
                image: String::new(),
                art: t.art,
            });
            c.entries[artist].data.ids.push(i);
            c.entries[artist].details.follow = Some(false);
            c.entries[artist].details.bio = tr::demo_bio(&t.artist, &t.album);
            for group in [Group::All, Group::Albums] {
                c.entries[artist].details.discography[group as usize]
                    .ids
                    .push(album);
            }
            c.entries[album].data.ids.push(i);
            if !shelves[3].ids.contains(&artist) {
                shelves[3].ids.push(artist)
            }
            if !shelves[2].ids.contains(&album) {
                shelves[2].ids.push(album)
            }
        }
        for &a in &shelves[3].ids {
            c.entries[a].details.artist_tab = ArtistTab::Related;
            c.entries[a].details.artist_pages[ArtistTab::Related as usize].ids = shelves[3]
                .ids
                .iter()
                .copied()
                .filter(|&i| i != a)
                .take(6)
                .collect();
        }
        for (r, shelf) in shelves.iter_mut().enumerate().take(2) {
            for (i, list) in lists.iter().enumerate() {
                let t = &tracks[(i + 5 * r) % tracks.len()];
                let (name, subtitle, art) = if r == 0 {
                    (list.title.clone(), tr::demo_playlist().into(), list.art)
                } else {
                    (tr::mix(i + 1), t.artist.clone(), t.art)
                };
                let n = c.add(Item {
                    kind: Kind::Playlist,
                    uri: format!("demo:playlist:{r}:{i}"),
                    name,
                    subtitle,
                    image: String::new(),
                    art,
                });
                c.entries[n].data.ids = list.tracks.clone();
                shelf.ids.push(n);
            }
        }
        c.features = shelves[1]
            .ids
            .iter()
            .take(6)
            .map(|&id| (tr::for_you().into(), id))
            .collect();
        for e in &mut c.entries {
            e.data.loaded = true;
        }
        for (i, title) in Self::demo_sections() {
            let mut data = std::mem::take(&mut shelves[i]);
            data.loaded = true;
            c.sections.push((title.into(), data));
        }
        c
    }
}
