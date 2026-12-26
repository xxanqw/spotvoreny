//! Per-account metadata cache. Only complete collections are committed.
//! Track IDs and page handles belong to one UI process and are never reused.
use crate::{
    account::{Card, Collection, Reply, playlist, track, track_id, valid},
    catalog::{Batch, Item, Kind, Target},
    model::{Playlist, Track},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    collections::HashMap,
    fs,
    io::{BufWriter, Write},
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

const MINUTE: u64 = 60;
const SAVED_LIBRARY: &str = "library-v4";
const FOLLOWED_ARTISTS: &str = "followed-artists";
const LIBRARY_TTL: u64 = 10 * MINUTE;
const FULL_SYNC: u64 = 7 * 86400;

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn fresh(at: u64, time: u64, ttl: u64) -> bool {
    at > 0 && time.checked_sub(at).is_some_and(|age| age < ttl)
}

pub(crate) fn root() -> Option<PathBuf> {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
}

#[derive(Clone, Default)]
pub struct Store(Option<PathBuf>);
impl Store {
    pub fn account(user: &str) -> Self {
        Self::at(root(), user)
    }
    fn at(root: Option<PathBuf>, user: &str) -> Self {
        if user.is_empty() || user.len() > 120 {
            return Self::default();
        }
        let key = user
            .as_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        Self(root.map(|dir| dir.join("spotvoreny/library-v1").join(key)))
    }
    fn read<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let path = self.0.as_ref()?.join(key);
        serde_json::from_slice(&fs::read(path).ok()?).ok()
    }
    fn write(&self, key: &str, data: &impl Serialize) -> Result<()> {
        let Some(dir) = &self.0 else { return Ok(()) };
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        {
            let mut out = BufWriter::new(tmp.as_file_mut());
            serde_json::to_writer(&mut out, data)?;
            out.flush()?;
        }
        tmp.persist(dir.join(key))?;
        Ok(())
    }
    fn remove(&self, key: &str) {
        if let Some(dir) = &self.0 {
            let _ = fs::remove_file(dir.join(key));
        }
    }
    pub fn clear(&self) {
        if let Some(dir) = &self.0 {
            let _ = fs::remove_dir_all(dir);
        }
    }
    pub fn searches(&self) -> Vec<crate::search::Recent> {
        let mut entries = self
            .read::<Vec<crate::search::Recent>>("search-history-v1")
            .unwrap_or_default();
        entries.retain(crate::search::Recent::valid);
        entries.truncate(crate::search::HISTORY_LIMIT);
        entries
    }

    pub fn save_searches(&self, entries: &[crate::search::Recent]) -> Result<()> {
        self.write("search-history-v1", &entries)
    }
    // Only the first page of each home section is requested automatically.
    pub fn catalog_key(
        target: Target,
        offset: usize,
        item: Option<&Item>,
    ) -> Option<(String, u64)> {
        if let Target::Releases(_, group) = target {
            let id = item?
                .uri
                .strip_prefix("spotify:artist:")
                .filter(|id| valid(id))?;
            return Some((
                format!("releases-{id}-{}-{offset}", group as usize),
                30 * MINUTE,
            ));
        }
        if let Target::Detail(_) = target {
            let item = item?;
            if item.kind == Kind::Show {
                let id = item
                    .uri
                    .strip_prefix("spotify:show:")
                    .filter(|id| valid(id))?;
                return Some((format!("show-{id}-{offset}"), 30 * MINUTE));
            }
            if item.kind == Kind::Album {
                let id = item
                    .uri
                    .strip_prefix("spotify:album:")
                    .filter(|id| valid(id))?;
                return Some((format!("album-v2-{id}-{offset}"), 24 * 3600));
            }
            let id = item
                .uri
                .strip_prefix("spotify:playlist:")
                .filter(|id| valid(id))?;
            return (item.kind == Kind::Playlist)
                .then(|| (format!("mix-v2-{id}-{offset}"), LIBRARY_TTL));
        }
        if offset != 0 {
            return None;
        }
        Some(match target {
            Target::Home(lang) => (format!("home-feed-{}", lang.locale()), 30 * MINUTE),
            Target::ArtistFacts(_, lang) => {
                let id = item?
                    .uri
                    .strip_prefix("spotify:artist:")
                    .filter(|id| valid(id))?;
                (format!("artist-facts-{id}-{}", lang.locale()), 60 * MINUTE)
            }
            Target::Library => (SAVED_LIBRARY.into(), LIBRARY_TTL),
            Target::SavedAlbums => ("saved-albums".into(), LIBRARY_TTL),
            Target::FollowedArtists => (FOLLOWED_ARTISTS.into(), LIBRARY_TTL),
            Target::Profile => ("public-profile".into(), LIBRARY_TTL),
            Target::Detail(_) | Target::Releases(..) | Target::Section(..) => return None,
        })
    }
    pub fn mix(&self, part: crate::mix::Part, uri: &str) -> Option<crate::mix::Data> {
        let (at, data): (u64, crate::mix::Data) =
            self.read(&format!("mix-{part:?}-{}", track_id(uri)?))?;
        fresh(at, now(), FULL_SYNC).then_some(data)
    }
    pub fn save_mix(&self, part: crate::mix::Part, uri: &str, data: &crate::mix::Data) {
        if let Some(id) = track_id(uri) {
            let _ = self.write(&format!("mix-{part:?}-{id}"), &(now(), data));
        }
    }
    pub fn card(&self, uri: &str) -> Option<Card> {
        let (at, card): (u64, Card) = self.read(&format!("card-v2-{}", track_id(uri)?))?;
        fresh(at, now(), 30 * MINUTE).then_some(card)
    }
    pub fn save_card(&self, uri: &str, card: &Card) {
        if let Some(id) = track_id(uri)
            && valid(&card.id)
            && !card.name.is_empty()
            && (!card.bio.is_empty() || !card.stats.is_empty())
        {
            let _ = self.write(&format!("card-v2-{id}"), &(now(), card));
        }
    }
    pub fn page(&self, key: &str, ttl: u64, preview: impl FnOnce(Batch)) -> Option<Batch> {
        let (at, batch): (u64, Batch) = self.read(key)?;
        let time = now();
        if fresh(at, time, ttl) {
            return Some(batch);
        }
        if fresh(at, time, 24 * 3600) {
            preview(batch);
        }
        None
    }
    pub fn saved_item(&self, item: &Item, on: bool) {
        self.update_saved(SAVED_LIBRARY, item, on);
        if item.kind == Kind::Artist {
            self.update_saved(FOLLOWED_ARTISTS, item, on)
        }
    }
    fn update_saved(&self, key: &str, item: &Item, on: bool) {
        if let Some((at, mut batch)) = self.read::<(u64, Batch)>(key) {
            batch.items.retain(|x| x.uri != item.uri);
            if on {
                // A shelf subtitle describes the mix. libraryV3 uses this
                // field for the owner, which we learn on the next sync.
                let mut saved = item.clone();
                saved.subtitle.clear();
                batch.items.insert(0, saved)
            } else {
                batch.pinned.retain(|uri| uri != &item.uri)
            }
            if self.write(key, &(at, batch)).is_err() {
                self.remove(key);
            }
        }
    }
    pub fn save_home(&self, key: &str, batch: &Batch) {
        let _ = self.write(key, &(now(), batch));
    }
}
impl Collection {
    fn key(&self) -> String {
        match self {
            Self::Liked => "liked".into(),
            Self::Library => "playlists-v2".into(), // includes owner IDs and collaboration flags
            Self::Recent => "recent".into(),
            Self::List(id) => format!("list-{id}"),
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    checked: u64,
    full_sync: u64,
    total: Option<usize>,
    tracks: Vec<Track>,
    lists: Vec<Playlist>,
    versions: HashMap<String, String>,
    revision: Option<String>,
}
impl Saved {
    fn reply(self, c: Collection) -> Reply {
        if c == Collection::Library {
            Reply::Lists(0, self.lists)
        } else {
            Reply::Tracks(c, 0, self.tracks, true)
        }
    }
    // Liked Songs is newest first. Reuse the tail only when Spotify's count
    // and the overlapping saved tracks agree. Periodically reconcile deeper edits.
    fn extend_likes(&mut self, old: Self, time: u64) -> bool {
        let Some(total) = self.total else {
            return false;
        };
        let Some(added) = total.checked_sub(old.tracks.len()) else {
            return false;
        };
        if !fresh(old.full_sync, time, FULL_SYNC)
            || old.total != Some(old.tracks.len())
            || added >= self.tracks.len()
            || total <= self.tracks.len()
        {
            return false;
        }
        let overlap = &self.tracks[added..];
        if !overlap
            .iter()
            .zip(&old.tracks)
            .all(|(a, b)| a.uri == b.uri && (b.date.is_empty() || a.date == b.date))
        {
            return false;
        }
        self.tracks
            .extend(old.tracks.into_iter().skip(overlap.len()));
        self.full_sync = old.full_sync;
        true
    }
}
#[derive(Default)]
struct Pending {
    data: Saved,
    old_likes: Option<Saved>,
    refreshing: bool,
    offset: usize,
}
#[derive(Debug, PartialEq)]
pub enum Plan {
    Ready,
    Fetch,
    CheckRevision,
}
#[derive(Default)]
pub struct Cache {
    pub store: Store,
    versions: HashMap<String, String>,
    versions_at: u64,
    pending: HashMap<Collection, Pending>,
}
impl Cache {
    pub fn open(user: &str) -> Self {
        Self {
            store: Store::account(user),
            ..Self::default()
        }
    }
    fn revision(&self, c: &Collection, time: u64) -> Option<String> {
        if let Collection::List(id) = c
            && fresh(self.versions_at, time, LIBRARY_TTL)
        {
            self.versions.get(id).cloned()
        } else {
            None
        }
    }
    pub fn contains_track(&self, id: &str, uri: &str, time: u64) -> Option<bool> {
        let list = Collection::List(id.into());
        let saved = self.store.read::<Saved>(&list.key())?;
        let current = match self.revision(&list, time) {
            Some(version) => saved.revision.as_ref() == Some(&version),
            None => fresh(saved.checked, time, LIBRARY_TTL),
        };
        current.then(|| saved.tracks.iter().any(|t| t.uri == uri))
    }

    // A hit finishes this job before the network path. During a refresh keep
    // the old list usable until the last new page has arrived.
    pub fn begin(
        &mut self,
        c: &Collection,
        time: u64,
        events: &flume::Sender<Reply>,
        force: bool,
    ) -> Plan {
        if self.pending.contains_key(c) {
            return Plan::Ready;
        }
        let mut plan = Plan::Fetch;
        let mut load = Pending::default();
        let revision = self.revision(c, time);
        if force {
            load.refreshing = true;
        } else if let Some(old) = self.store.read::<Saved>(&c.key()) {
            let ttl = if *c == Collection::Recent {
                2 * MINUTE
            } else {
                LIBRARY_TTL
            };
            let hit = if let Some(current) = &revision {
                old.revision.as_ref() == Some(current)
            } else {
                fresh(old.checked, time, ttl)
            };
            if hit {
                if *c == Collection::Library {
                    self.versions_at = old.checked;
                    self.versions = old.versions.clone();
                }
                let _ = events.send(old.reply(c.clone()));
                return Plan::Ready;
            }
            if *c == Collection::Liked {
                let _ = events.send(Reply::Tracks(c.clone(), 0, old.tracks.clone(), true));
                load.old_likes = Some(old);
                load.refreshing = true;
            } else if *c == Collection::Recent
                || matches!(c, Collection::List(_)) && revision.is_none()
            {
                if matches!(c, Collection::List(_)) && old.revision.is_some() {
                    plan = Plan::CheckRevision;
                }
                let _ = events.send(old.reply(c.clone()));
                load.refreshing = true;
            }
        }
        load.data.revision = revision;
        self.pending.insert(c.clone(), load);
        plan
    }
    // Long-running clients may outlive the snapshot IDs from /me/playlists.
    pub fn check_revision(&mut self, c: &Collection, version: &str, time: u64) -> bool {
        if version.is_empty() {
            return false;
        }
        let key = c.key();
        if let Some(mut old) = self.store.read::<Saved>(&key)
            && old.revision.as_deref() == Some(version)
        {
            old.checked = time;
            let _ = self.store.write(&key, &old);
            self.pending.remove(c);
            return true;
        }
        if let Some(p) = self.pending.get_mut(c) {
            p.data.revision = Some(version.into());
        }
        false
    }
    pub fn page(
        &mut self,
        c: &Collection,
        offset: usize,
        page: &Value,
        time: u64,
        events: &flume::Sender<Reply>,
    ) -> Result<Option<usize>> {
        let rows = page["items"].as_array().context("missing items")?;
        let mut more = page["next"].is_string() && *c != Collection::Recent;
        ensure!(!more || !rows.is_empty(), "empty page");
        let p = self.pending.get_mut(c).context("no pending collection")?;
        ensure!(p.offset == offset, "out of order");
        p.offset += rows.len();
        let total = page["total"].as_u64().map(|n| n as usize);
        if offset == 0 {
            p.data.total = total;
        }
        ensure!(total == p.data.total, "collection changed");
        let start = p.data.tracks.len();
        if *c == Collection::Library {
            for row in rows {
                if let Some(pl) = playlist(row) {
                    if let Some(rev) = row["snapshot_id"].as_str().filter(|s| !s.is_empty())
                        && let Some(id) = row["id"].as_str()
                    {
                        p.data.versions.insert(id.into(), rev.into());
                    }
                    p.data.lists.push(pl);
                }
            }
        } else {
            p.data.tracks.extend(rows.iter().filter_map(track));
            if let Some(old) = p.old_likes.take()
                && more
                && p.data.tracks.len() == rows.len()
                && p.data.extend_likes(old, time)
            {
                more = false;
                p.offset = p.data.tracks.len();
            }
            if !p.refreshing && more {
                let _ = events.send(Reply::Tracks(
                    c.clone(),
                    offset,
                    p.data.tracks[start..].to_vec(),
                    false,
                ));
            }
        }
        if more {
            return Ok(Some(p.offset));
        }
        let p = self.pending.remove(c).unwrap();
        let mut data = p.data;
        data.checked = time;
        if data.full_sync == 0 {
            data.full_sync = time;
        }
        ensure!(
            total.is_none_or(|n| n == p.offset) || *c == Collection::Recent,
            "truncated collection"
        );
        if *c == Collection::Library {
            self.versions_at = time;
            self.versions = data.versions.clone();
        }
        let _ = self.store.write(&c.key(), &data);
        if *c == Collection::Library || p.refreshing || offset == 0 {
            let _ = events.send(data.reply(c.clone()));
        } else {
            let last = data.tracks.split_off(start);
            let _ = events.send(Reply::Tracks(c.clone(), offset, last, true));
        }
        Ok(None)
    }
    pub fn cancel(&mut self, c: &Collection) -> bool {
        self.pending.remove(c).is_some()
    }
    pub fn change_list(&mut self, id: Option<&str>) {
        self.store.remove(&Collection::Library.key());
        self.store.remove(SAVED_LIBRARY);
        self.store.remove("public-profile");
        if let Some(id) = id.filter(|s| valid(s)) {
            self.store.remove(&Collection::List(id.into()).key());
            self.versions.remove(id);
        }
    }
    pub fn like(&self, mut track: Track, on: bool) {
        let key = Collection::Liked.key();
        if let Some(mut old) = self.store.read::<Saved>(&key) {
            let before = old.tracks.len();
            old.tracks.retain(|t| t.uri != track.uri);
            if on {
                // Dates from other playlists are not the date this track was liked.
                track.date.clear();
                old.tracks.insert(0, track);
            }
            if let Some(n) = old.total {
                old.total = Some(n.saturating_sub(before) + old.tracks.len());
            }
            if self.store.write(&key, &old).is_err() {
                self.store.remove(&key);
            }
        }
    }
}

#[cfg(test)]
mod tests;
