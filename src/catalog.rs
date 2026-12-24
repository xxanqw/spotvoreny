//! Stable page handles for Spotify entities. Only the offline demo creates sample shelves.
use crate::model::{Id, Page, Playlist, Track};
use crate::release::{Format, Group, Release};
use serde::{Deserialize, Serialize};

pub const LIKED_URI: &str = "spotify:collection:tracks";
pub const HEADINGS: [&str; 6] = [
    "Зроблено для тебе",
    "Твої найкращі мікси",
    "Нові релізи",
    "Нещодавно прослухане",
    "Твої подкасти",
    "Твої топвиконавці",
];
pub const PERIODS: [&str; 3] = ["short_term", "medium_term", "long_term"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Playlist,
    Radio,
    Dj,
    Album,
    Artist,
    Show,
    Audiobook,
}
impl Kind {
    pub fn title(self) -> &'static str {
        match self {
            Self::Dj => "DJ Mix",
            Self::Radio => "Радіо треку",
            Self::Playlist => "Плейліст",
            Self::Album => "Альбом",
            Self::Artist => "Виконавець",
            Self::Show => "Подкаст",
            Self::Audiobook => "Аудіокнига",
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

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct PublicProfile {
    pub name: String,
    pub photo: String,
    pub followers: Option<u64>,
    pub following: Option<u64>,
    pub total: u64,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Batch {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub playlist_uris: Vec<String>,
    #[serde(default)]
    pub releases: std::collections::HashMap<String, Release>,
    #[serde(default)]
    pub profile: Option<PublicProfile>,
    #[serde(default)]
    pub pinned: Vec<String>,
    pub tracks: Vec<Track>,
    pub items: Vec<Item>,
    pub related: Vec<Item>,
    #[serde(default)]
    pub description: String,
    pub bio: String,
    pub banner: String,
    pub photo: String,
    pub stats: String,
    pub world_rank: Option<u32>,
    pub gallery: Vec<String>,
    pub follow: Option<bool>,
    pub next: Option<usize>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    Profile,
    Library,
    SavedAlbums,
    FollowedArtists,
    Shelf(usize),
    Top(usize),
    Detail(usize),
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
    pub first: usize,
}
#[derive(Default)]
pub struct Details {
    pub world_rank: Option<u32>,
    pub gallery: Vec<String>,
    pub photo_index: usize,
    pub release: Option<Box<Release>>,
    pub group: Group,
    pub discography: [PageData; 3],
    pub related: PageData,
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
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum LibraryFilter {
    #[default]
    All,
    Playlists,
    Albums,
    Singles,
    Artists,
}
impl LibraryFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "Медіатека",
            Self::Playlists => "Плейлісти",
            Self::Albums => "Альбоми",
            Self::Singles => "Сингли й EP",
            Self::Artists => "Виконавці",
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
    pub profile_url: Option<reqwest::Url>,
    pub profile: PageData,
    pub profile_info: Option<PublicProfile>,
    pub saved: PageData,
    pub albums: PageData,
    pub artists: PageData,
    pub pinned: std::collections::HashSet<String>,
    pub owners: std::collections::HashMap<usize, String>,
    pub entries: Vec<Entry>,
    pub shelves: [PageData; 6],
    pub top: [PageData; 3],
    pub period: usize,
}
impl Catalog {
    pub fn data(&mut self, target: Target) -> &mut PageData {
        match target {
            Target::Library => &mut self.saved,
            Target::SavedAlbums => &mut self.albums,
            Target::FollowedArtists => &mut self.artists,
            Target::Profile => &mut self.profile,
            Target::Shelf(n) => &mut self.shelves[n],
            Target::Top(n) => &mut self.top[n],
            Target::Detail(n) => &mut self.entries[n].data,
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
    pub fn apply(&mut self, target: Target, offset: usize, mut batch: Batch, tracks: Vec<Id>) {
        let ids: Vec<_> = batch
            .items
            .into_iter()
            .map(|item| {
                let owner = (target == Target::Library
                    && item.kind == Kind::Playlist
                    && !item.subtitle.is_empty())
                .then(|| item.subtitle.clone());
                let description = (matches!(target, Target::Shelf(_))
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
        let related = batch
            .related
            .into_iter()
            .map(|item| self.add(item))
            .collect();
        if target == Target::Library {
            self.pinned = batch.pinned.into_iter().collect();
            // The streaming grant can arrive after the Web API fallback.
            self.albums = PageData::default();
            self.artists = PageData::default();
        }
        if target == Target::Profile && offset == 0 {
            self.profile_info = batch.profile;
        }
        let data = self.data(target);
        data.error = None;
        data.busy = false;
        data.loaded = true;
        data.next = batch.next;
        if offset == 0 {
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
        if matches!(
            target,
            Target::Shelf(_)
                | Target::Library
                | Target::SavedAlbums
                | Target::FollowedArtists
                | Target::Profile
                | Target::Releases(..)
        ) {
            for id in ids {
                if !data.ids.contains(&id) {
                    data.ids.push(id)
                }
            }
            return;
        }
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
                    entry.details.world_rank = batch.world_rank;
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
                entry.details.follow = batch.follow;
                entry.details.related.ids = related;
            }
        }
    }

    pub fn set_saved(&mut self, n: usize, on: bool) {
        self.artists.ids.retain(|i| *i != n);
        self.saved.ids.retain(|i| *i != n);
        if on {
            self.saved.ids.insert(0, n)
        } else {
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
                .saved
                .ids
                .iter()
                .chain(&self.albums.ids)
                .chain(&self.artists.ids)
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
                {
                    Page::List(i)
                } else {
                    Page::Media(n)
                };
                order.push((page, pinned));
            }
        }
        for (i, p) in lists.iter().enumerate() {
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
    pub fn demo(tracks: &[Track], lists: &[Playlist]) -> Self {
        let mut c = Self::default();
        for (i, t) in tracks.iter().enumerate() {
            let artist = c.add(Item {
                kind: Kind::Artist,
                uri: format!("demo:artist:{}", t.artist),
                name: t.artist.clone(),
                subtitle: "Виконавець".into(),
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
            c.entries[artist].details.bio = format!(
                "{} • {}. 🎧 У деморежимі доступні тільки треки з локальної колекції.",
                t.artist, t.album
            );
            for group in [Group::All, Group::Albums] {
                c.entries[artist].details.discography[group as usize]
                    .ids
                    .push(album);
            }
            c.entries[album].data.ids.push(i);
            if !c.shelves[5].ids.contains(&artist) {
                c.shelves[5].ids.push(artist)
            }
            if !c.shelves[2].ids.contains(&album) {
                c.shelves[2].ids.push(album)
            }
        }
        for &a in &c.shelves[5].ids {
            c.entries[a].details.related.ids = c.shelves[5]
                .ids
                .iter()
                .copied()
                .filter(|&i| i != a)
                .take(6)
                .collect();
        }
        for r in 0..2 {
            for (i, list) in lists.iter().enumerate() {
                let t = &tracks[(i + 5 * r) % tracks.len()];
                let (name, subtitle, art) = if r == 0 {
                    (list.title.clone(), "Демоплейліст".into(), list.art)
                } else {
                    (format!("Мікс {}", i + 1), t.artist.clone(), t.art)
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
                c.shelves[r].ids.push(n);
            }
        }
        for (i, d) in c.top.iter_mut().enumerate() {
            d.ids = (0..tracks.len().min(10))
                .map(|j| (j + i * 3) % tracks.len())
                .collect();
            d.next = Some(d.ids.len()).filter(|&n| n < tracks.len());
            d.loaded = true;
        }
        for e in &mut c.entries {
            e.data.loaded = true;
        }
        for s in &mut c.shelves {
            s.loaded = true;
        }
        c
    }
}
