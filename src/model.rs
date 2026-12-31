use crate::i18n as tr;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;

pub type Id = usize;

#[derive(Serialize, Deserialize, Default, Clone, PartialEq)]
#[serde(default)]
pub struct Track {
    pub uri: String,
    pub image: String,
    pub thumbnail: String,
    pub artist_id: String,
    pub artists: Vec<(String, String)>,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explicit: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playable: Option<bool>,
    pub artist: String,
    pub album: String,
    pub album_uri: String,
    pub art: usize,
    pub seconds: u32,
    pub subsec_ms: u16,
    pub date: String,
    pub release_date: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub episode: Option<Box<crate::podcast::Episode>>,
}

impl Track {
    // Older snapshots and partial playback updates may have no availability data.
    pub fn unavailable(&self) -> bool {
        self.playable == Some(false)
    }

    pub fn artist_link(&self, index: usize) -> Option<(&str, &str)> {
        let (id, name) = self
            .artists
            .get(index)
            .map(|(id, name)| (id.as_str(), name.as_str()))
            .or_else(|| (index == 0).then_some((self.artist_id.as_str(), self.artist.as_str())))?;
        (!crate::catalog::various_artists(id, name)).then_some((id, name))
    }

    // Keep playback and individual rows in seconds, but add the fractional
    // parts before formatting a whole album or playlist.
    pub fn with_duration_ms(ms: u64) -> Self {
        let ms = ms.clamp(1_000, u64::from(u32::MAX) * 1_000);
        Self {
            seconds: (ms / 1_000) as u32,
            subsec_ms: (ms % 1_000) as u16,
            ..Default::default()
        }
    }

    pub fn duration_ms(&self) -> u64 {
        u64::from(self.seconds) * 1_000 + u64::from(self.subsec_ms)
    }

    pub fn display_duration(&self) -> String {
        duration(
            self.seconds
                .saturating_add(u32::from(self.subsec_ms >= 500)),
        )
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Playlist {
    #[serde(skip)]
    pub credits: crate::playlist::credits::Credits,
    #[serde(default)]
    pub uri: String,
    #[serde(default)]
    pub image: String,
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub owner_id: String,
    #[serde(default)]
    pub collaborative: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saves: Option<u64>,
    #[serde(default)]
    pub description: String,
    pub title: String,
    pub art: usize,
    pub tracks: Vec<Id>,
}
impl Playlist {
    pub fn remove(&mut self, id: Id) {
        self.credits.remove(&self.tracks, id);
        self.tracks.retain(|&track| track != id);
    }
}
#[derive(Deserialize)]
pub struct Library {
    pub tracks: Vec<Track>,
    pub playlists: Vec<Playlist>,
    pub liked: Vec<Id>,
}
#[derive(Serialize, Deserialize, Default)]
pub struct Preferences {
    pub liked: Vec<Id>,
    pub playlists: Vec<Playlist>,
    #[serde(flatten)]
    pub settings: Settings,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum LibrarySort {
    #[default]
    Recent,
    Added,
    Alphabetical,
    Creator,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum LibraryView {
    Compact,
    #[default]
    List,
    CompactGrid,
    Grid,
}

#[derive(Default, Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    #[serde(skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub hidden_tracks: std::collections::HashMap<String, std::collections::HashSet<String>>,
    pub columns: crate::mix::Columns,
    pub hide_contributors: bool,
    pub language: tr::Language,
    pub visualizer: crate::visualizer::Style,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub eq_presets: Vec<crate::equalizer::Preset>,
    pub instant_scroll: bool,
    pub disable_lrclib: bool,
    pub disable_canvas: bool,
    pub disable_now_playing: bool,
    pub manual_lyrics: bool,
    pub remaining_time: bool,
    pub dense: bool,
    pub column_navigation: bool,
    pub folded: bool,
    pub library_width: Option<u16>,
    pub player_width: Option<u16>,
    pub library_sort: LibrarySort,
    pub library_view: LibraryView,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expanded_library_view: Option<LibraryView>,
}
fn state_file(name: &str) -> Option<PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))?;
    Some(base.join("spotvoreny").join(name))
}
fn save_state(name: &str, value: &impl Serialize) -> anyhow::Result<()> {
    let path = state_file(name).ok_or_else(|| anyhow::anyhow!("missing state directory"))?;
    fs::create_dir_all(path.parent().unwrap())?;
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&temp, serde_json::to_vec_pretty(value)?)?;
    fs::rename(temp, path)?;
    Ok(())
}
impl Settings {
    pub fn read() -> Option<Self> {
        serde_json::from_slice(&fs::read(state_file("settings.json")?).ok()?).ok()
    }
    pub fn save(&self) -> anyhow::Result<()> {
        save_state("settings.json", self)
    }
}
impl Preferences {
    pub fn save(&self) -> anyhow::Result<()> {
        save_state("demo-v1.json", self)
    }
    pub fn read(total: usize) -> Option<Self> {
        let data: Self =
            serde_json::from_slice(&fs::read(state_file("demo-v1.json")?).ok()?).ok()?;
        (!data.playlists.is_empty()
            && data.liked.iter().all(|i| *i < total)
            && data
                .playlists
                .iter()
                .all(|p| p.art <= 16 && p.tracks.iter().all(|i| *i < total)))
        .then_some(data)
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    Browse(Option<crate::browse::Id>),
    Media(usize),
    Episode(Id),
    About(usize),
    List(usize),
    Recent,
    Liked,
    Home,
    Library,
    Profile,
    Settings,
    Search,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sort {
    Custom,
    Title,
    Artist,
    Album,
    AddedBy,
    Duration,
    Bpm,
    Key,
    Released,
    Date,
    Plays,
}
// A missing value belongs at the bottom in either direction.
// Stable comparisons also preserve playlist order inside tied groups.
pub fn order<T: Copy, K: Ord>(ids: &mut [T], down: bool, key: impl Fn(T) -> Option<K>) {
    if down {
        ids.sort_by_cached_key(|&id| std::cmp::Reverse(key(id)))
    } else {
        ids.sort_by_cached_key(|&id| {
            let k = key(id);
            (k.is_none(), k)
        })
    }
}

impl Sort {
    pub const ALL: [Sort; 11] = [
        Self::Custom,
        Self::Title,
        Self::Artist,
        Self::Album,
        Self::AddedBy,
        Self::Date,
        Self::Duration,
        Self::Bpm,
        Self::Key,
        Self::Released,
        Self::Plays,
    ];
    pub fn part(self) -> Option<crate::mix::Part> {
        match self {
            Self::Bpm | Self::Key => Some(crate::mix::Part::Attributes),
            Self::Released => Some(crate::mix::Part::Release),
            _ => None,
        }
    }
    pub fn descending(self, reverse: bool) -> bool {
        reverse ^ matches!(self, Self::Date | Self::Released | Self::Plays)
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Custom => tr::custom_order(),
            Self::Title => tr::title(),
            Self::Artist => tr::artist(),
            Self::Album => tr::album(),
            Self::Bpm => "BPM",
            Self::Key => tr::musical_key(),
            Self::Released => tr::release_date(),
            Self::Duration => tr::duration(),
            Self::Date => tr::date_added(),
            Self::AddedBy => tr::added_by(),
            Self::Plays => tr::plays(),
        }
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Device {
    Soloist,
    Phone,
    Offline,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Repeat {
    Off,
    All,
    One,
}

pub fn duration(s: u32) -> String {
    format!("{}:{:02}", s / 60, s % 60)
}
pub fn count(n: usize) -> String {
    tr::track_count(n)
}

/// Track IDs index the current session catalog. The local queue simulator is demo-only.
pub struct Player {
    pub catalog: crate::catalog::Catalog,
    pub tracks: Vec<Track>,
    pub prefs: Preferences,
    pub recent: Vec<Id>,
    pub current: Id,
    pub source: Page,
    pub playing: bool,
    pub position: u32,
    pub volume: f32,
    pub last_volume: f32,
    pub device: Device,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub manual: VecDeque<Id>,
    pub upcoming: VecDeque<Id>,
    previous: Vec<Id>,
    order: Vec<Id>,
    resume: bool,
}
impl Player {
    pub fn can_add_playlist(&self, page: Page) -> bool {
        self.dj_uri(page).is_none()
            && match page {
                Page::Liked => true,
                Page::List(i) => i < self.prefs.playlists.len(),
                Page::Media(i) => self
                    .catalog
                    .entries
                    .get(i)
                    .is_some_and(|e| e.item.kind == crate::Kind::Playlist),
                _ => false,
            }
    }
    pub fn playlist_saved(&self, n: usize) -> Option<bool> {
        let e = self.catalog.entries.get(n)?;
        if e.item.kind == crate::Kind::Show {
            let shows = &self.catalog.shows;
            return (self.catalog.episodes != Some(n) && shows.loaded && !shows.busy)
                .then(|| shows.ids.contains(&n));
        }
        if e.item.kind == crate::Kind::Album {
            // libraryV3 contains albums. Without a streaming grant this
            // membership comes from the Web API's separate album list.
            let c = &self.catalog;
            if c.saved.busy || c.albums.busy || !(c.saved.loaded || c.albums.loaded) {
                return None;
            }
            return Some(c.saved.ids.contains(&n) || c.albums.ids.contains(&n));
        }
        if !matches!(e.item.kind, crate::Kind::Playlist | crate::Kind::Dj)
            || !self.catalog.saved.loaded
            || self.catalog.saved.busy
            || self
                .prefs
                .playlists
                .iter()
                .any(|p| p.uri == e.item.uri && p.owner_id != "spotify")
        {
            return None;
        }
        Some(self.catalog.saved.ids.contains(&n))
    }
    pub fn dj_uri(&self, page: Page) -> Option<&str> {
        let uri = match page {
            Page::Media(i) => &self.catalog.entries.get(i)?.item.uri,
            Page::List(i) => &self.prefs.playlists.get(i)?.uri,
            _ => return None,
        };
        crate::dj::is_dj(uri).then_some(uri)
    }
    pub fn empty() -> Self {
        Self {
            catalog: Default::default(),
            tracks: vec![Track {
                title: tr::idle().into(),
                seconds: 1,
                ..Default::default()
            }],
            prefs: Preferences::default(),
            recent: vec![],
            current: 0,
            source: Page::Home,
            playing: false,
            position: 0,
            volume: 0.,
            last_volume: 0.68,
            device: Device::Offline,
            shuffle: false,
            repeat: Repeat::Off,
            manual: VecDeque::new(),
            upcoming: VecDeque::new(),
            previous: vec![],
            order: vec![],
            resume: false,
        }
    }
    pub fn demo() -> Self {
        let Library {
            tracks,
            playlists,
            liked,
        } = serde_json::from_str(include_str!("../assets/library.json"))
            .expect("packaged demo catalog");
        let order = playlists[0].tracks.clone();
        let catalog = crate::catalog::Catalog::demo(&tracks, &playlists);
        Self {
            tracks,
            catalog,
            prefs: Preferences {
                liked,
                playlists,
                ..Default::default()
            },
            recent: vec![0, 5, 1, 2, 8, 7, 4, 10, 11, 18, 20, 12],
            current: 0,
            source: Page::List(0),
            playing: true,
            position: 83,
            volume: 0.68,
            last_volume: 0.68,
            device: Device::Soloist,
            shuffle: false,
            repeat: Repeat::Off,
            manual: VecDeque::new(),
            upcoming: order.iter().skip(1).copied().collect(),
            previous: vec![],
            order,
            resume: false,
        }
    }
    pub fn order_from_preferences(&mut self) {
        let ids = self.prefs.playlists[0].tracks.clone();
        if let Some(&id) = ids.first() {
            self.start(Page::List(0), ids, id);
            self.position = self.track().seconds.min(83)
        } else {
            self.playing = false;
            self.upcoming.clear();
            self.order.clear()
        }
    }
    pub fn credits(&self, page: Page) -> Option<(&[Id], &crate::playlist::credits::Credits)> {
        let (source, credits) = match page {
            Page::List(i) => {
                let list = self.prefs.playlists.get(i)?;
                (&list.tracks, &list.credits)
            }
            Page::Media(n) => {
                let entry = self.catalog.entries.get(n)?;
                (&entry.data.ids, &entry.details.playlist.as_ref()?.credits)
            }
            _ => return None,
        };
        (!credits.is_empty()).then_some((source, credits))
    }
    pub fn profile_playlists(&self, page: Page) -> Option<impl Iterator<Item = Page> + '_> {
        let data = self.catalog.profile_data(page)?;
        let library: std::collections::HashMap<_, _> = self
            .prefs
            .playlists
            .iter()
            .enumerate()
            .map(|(i, list)| (list.uri.as_str(), Page::List(i)))
            .collect();
        Some(data.ids.iter().map(move |&n| {
            let item = &self.catalog.entries[n].item;
            library
                .get(item.uri.as_str())
                .copied()
                .unwrap_or(Page::Media(n))
        }))
    }

    pub fn ids(&self, page: Page, query: &str, sort: Sort, desc: bool) -> Vec<Id> {
        let ids = match page {
            Page::List(i) => self.prefs.playlists[i].tracks.clone(),
            Page::Liked => self.prefs.liked.clone(),
            Page::Recent => self.recent.clone(),
            Page::Home | Page::Browse(_) => vec![],
            Page::Episode(id) => vec![id],
            Page::Media(n) | Page::About(n) => self.catalog.entries[n].track_ids().to_vec(),
            Page::Settings | Page::Profile => vec![],
            Page::Search | Page::Library => (0..self.tracks.len()).collect(),
        };
        self.filter_ids(ids, query, sort, desc)
    }
    pub fn filter_ids(&self, mut ids: Vec<Id>, query: &str, sort: Sort, desc: bool) -> Vec<Id> {
        let term = query.trim().to_lowercase();
        if !term.is_empty() {
            ids.retain(|i| {
                let t = &self.tracks[*i];
                [&t.title, &t.album, &t.artist]
                    .iter()
                    .any(|s| s.to_lowercase().contains(&term))
            })
        }
        let mix = &self.catalog.mix;
        let down = sort.descending(desc);
        match sort {
            Sort::Title => order(&mut ids, down, |i| {
                Some(self.tracks[i].title.to_lowercase())
            }),
            Sort::Artist => order(&mut ids, down, |i| {
                Some(self.tracks[i].artist.to_lowercase())
            }),
            Sort::Album => order(&mut ids, down, |i| {
                Some(self.tracks[i].album.to_lowercase())
            }),
            Sort::Duration => order(&mut ids, down, |i| Some(self.tracks[i].seconds)),
            Sort::Plays => order(&mut ids, down, |i| {
                self.catalog.plays.get(&self.tracks[i].uri).copied()
            }),
            Sort::Date | Sort::Released => order(&mut ids, down, |i| {
                let track = &self.tracks[i];
                let date = if sort == Sort::Released {
                    mix.release(track)
                } else {
                    &track.date
                };
                (!date.is_empty()).then_some(date)
            }),
            Sort::Bpm => order(&mut ids, down, |i| mix.attrs.get(&self.tracks[i].uri)?.bpm),
            Sort::Key => order(&mut ids, down, |i| {
                let key = &mix.attrs.get(&self.tracks[i].uri)?.key.as_ref()?.0;
                let number = key.strip_suffix(['A', 'B'])?.parse::<u8>().ok()?;
                Some((number, key.ends_with('B')))
            }),
            // Per-occurrence keys are ordered alongside their playlist positions.
            Sort::AddedBy | Sort::Custom => {}
        }
        ids
    }
    pub fn track(&self) -> &Track {
        &self.tracks[self.current]
    }
    pub fn playable_uris<'a>(&'a self, ids: impl Iterator<Item = &'a Id>) -> Vec<&'a str> {
        ids.map(|&id| &self.tracks[id])
            .filter(|t| !t.unavailable())
            .map(|t| t.uri.as_str())
            .collect()
    }
    pub fn like(&mut self, id: Id) {
        let likes = &mut self.prefs.liked;
        if likes.contains(&id) {
            likes.retain(|i| *i != id)
        } else {
            likes.insert(0, id)
        }
    }
    pub fn connect(&mut self, to: Device) {
        if self.device == to {
            return;
        }
        if to == Device::Offline {
            self.resume = self.playing;
            self.playing = false
        } else if self.device == Device::Offline {
            self.playing = self.resume
        }
        self.device = to;
    }
    pub fn start(&mut self, page: Page, mut order: Vec<Id>, id: Id) {
        order.retain(|&i| !self.tracks[i].unavailable());
        let Some(index) = order.iter().position(|i| *i == id) else {
            return;
        };
        self.upcoming = if self.shuffle {
            order.iter().copied().filter(|i| *i != id).collect()
        } else {
            order[index + 1..].iter().copied().collect()
        };
        self.order = order;
        self.source = page;
        self.previous.clear();
        if self.shuffle {
            self.mix_queue()
        }
        self.select(id);
    }
    fn select(&mut self, id: Id) {
        self.current = id;
        self.position = 0;
        self.playing = self.device != Device::Offline;
        self.recent.retain(|i| *i != id);
        self.recent.insert(0, id);
    }
    fn mix_queue(&mut self) {
        use rand::seq::SliceRandom;
        self.upcoming
            .make_contiguous()
            .shuffle(&mut rand::thread_rng());
    }
    pub fn toggle_shuffle(&mut self) {
        self.shuffle = !self.shuffle;
        if self.shuffle {
            self.mix_queue()
        } else {
            let order: std::collections::HashMap<_, _> = self
                .order
                .iter()
                .enumerate()
                .map(|(i, id)| (*id, i))
                .collect();
            self.upcoming
                .make_contiguous()
                .sort_by_key(|id| order.get(id));
        }
    }
    pub fn advance(&mut self, automatic: bool) {
        if automatic && self.repeat == Repeat::One {
            self.position = 0;
            return;
        }
        if self.manual.is_empty() && self.upcoming.is_empty() {
            if automatic && self.repeat == Repeat::Off {
                self.playing = false;
                self.position = 0;
                return;
            }
            self.upcoming = self.order.iter().copied().collect();
            if self.shuffle {
                self.mix_queue()
            }
        }
        if let Some(id) = self
            .manual
            .pop_front()
            .or_else(|| self.upcoming.pop_front())
        {
            self.previous.push(self.current);
            self.select(id);
        }
    }
    pub fn back(&mut self) {
        if self.position <= 3
            && let Some(id) = self.previous.pop()
        {
            self.manual.push_front(self.current);
            self.select(id)
        } else {
            self.position = 0
        }
    }
    pub fn tick(&mut self) {
        if self.playing {
            self.position += 1;
            if self.position >= self.track().seconds {
                self.advance(true)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn row_duration_rounds_without_changing_playback_or_old_cache_entries() {
        let cached: Track = serde_json::from_str(r#"{"seconds":59}"#).unwrap();
        assert_eq!(cached.duration_ms(), 59_000);
        assert_eq!(cached.display_duration(), "0:59");
        assert_eq!(Track::with_duration_ms(59_499).display_duration(), "0:59");
        let song = Track::with_duration_ms(59_500);
        assert_eq!(song.display_duration(), "1:00");
        assert_eq!(song.seconds, 59);
        assert_eq!(song.duration_ms(), 59_500);
    }

    #[test]
    fn resume_and_queue() {
        let mut p = Player::demo();
        p.manual.push_back(8);
        p.connect(Device::Offline);
        p.tick();
        assert_eq!(p.position, 83);
        assert!(!p.playing);
        p.connect(Device::Soloist);
        assert!(p.playing);
        p.advance(false);
        assert_eq!(p.current, 8);
        p.back();
        assert_eq!(p.current, 0);
        p.advance(false);
        p.advance(false);
        assert_eq!(p.current, 1);
        p.playing = false;
        p.connect(Device::Offline);
        p.connect(Device::Soloist);
        assert!(!p.playing);
    }
    #[test]
    fn repeat_and_end() {
        let mut p = Player::demo();
        p.start(Page::Liked, vec![4, 7], 7);
        p.repeat = Repeat::One;
        p.position = p.track().seconds - 1;
        p.tick();
        assert_eq!((p.current, p.position), (7, 0));
        p.repeat = Repeat::Off;
        p.advance(true);
        assert!(!p.playing);
        p.repeat = Repeat::All;
        p.advance(true);
        assert_eq!(p.current, 4);
    }
    #[test]
    fn search_and_likes() {
        let mut p = Player::demo();
        assert_eq!(
            p.ids(Page::Search, "KAVINSKY", Sort::Custom, false),
            vec![0, 6, 16]
        );
        p.like(0);
        assert!(!p.ids(Page::Liked, "", Sort::Title, false).contains(&0));
        assert_eq!(count(24), "24 треки");
        assert_eq!(count(111), "111 треків")
    }
}

#[test]
fn older_preferences_keep_density_and_default_new_settings() {
    let prefs: Preferences =
        serde_json::from_str(r#"{"dense":true,"folded":false,"liked":[],"playlists":[]}"#).unwrap();
    assert!(prefs.settings.dense && !prefs.settings.disable_lrclib);
    let live = serde_json::to_value(prefs.settings).unwrap();
    assert!(live.get("liked").is_none() && live.get("playlists").is_none());
}
