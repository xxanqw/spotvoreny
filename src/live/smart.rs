//! A temporary playback order. Never insert recommendations into the saved
//! playlist, its snapshot or the user's manually queued items.
use super::*;
use rand::seq::SliceRandom;
use std::collections::HashSet;

#[derive(Default)]
pub(crate) struct Shuffle {
    pending: Option<(u64, String)>,
    mix: Option<Mix>,
    // Changing the mode while paused must not resume audio.
    resume: Option<String>,
}

struct Mix {
    uri: String,
    original: Vec<Id>,
    order: Vec<Id>,
    extras: HashSet<Id>,
}

impl Mix {
    fn new(list: &Playlist, candidates: Vec<Id>, current: Option<Id>) -> Self {
        let mut order = list.tracks.clone();
        let mut seen: HashSet<_> = order.iter().copied().collect();
        order.shuffle(&mut rand::thread_rng());
        if let Some(i) = current.and_then(|id| order.iter().position(|&n| n == id)) {
            order.swap(0, i);
        }
        let extras: Vec<_> = candidates
            .into_iter()
            .filter(|id| seen.insert(*id))
            .take(order.len().div_ceil(3))
            .collect();
        if !extras.is_empty() {
            // Spread a small recommendation pool over the full playlist.
            let stride = order.len().div_ceil(extras.len()).max(3);
            let mut rows = Vec::with_capacity(order.len() + extras.len());
            for (i, chunk) in order.chunks(stride).enumerate() {
                rows.extend_from_slice(chunk);
                if let Some(&id) = extras.get(i) {
                    rows.push(id);
                }
            }
            order = rows;
        }
        Self {
            uri: list.uri.clone(),
            original: list.tracks.clone(),
            order,
            extras: extras.into_iter().collect(),
        }
    }
}
impl Shuffle {
    fn for_list(&self, p: &Player, page: Page) -> Option<&Mix> {
        let Page::List(i) = page else { return None };
        let list = p.prefs.playlists.get(i)?;
        self.mix.as_ref().filter(|mix| mix.uri == list.uri)
    }
    pub fn loading(&self, p: &Player, page: Page) -> bool {
        let Page::List(i) = page else { return false };
        p.prefs.playlists.get(i).is_some_and(|list| {
            self.pending
                .as_ref()
                .is_some_and(|(_, uri)| *uri == list.uri)
        })
    }
    pub fn order(&self, p: &Player, page: Page) -> Option<&[Id]> {
        self.for_list(p, page).map(|mix| mix.order.as_slice())
    }
    pub fn enhanced(&self, p: &Player, page: Page) -> bool {
        self.for_list(p, page).is_some_and(|m| !m.extras.is_empty())
    }
    pub fn suggested(&self, p: &Player, page: Page, id: Id) -> bool {
        self.for_list(p, page)
            .is_some_and(|m| m.extras.contains(&id))
    }
    pub fn refresh(&mut self, p: &Player) {
        let Some(mix) = &mut self.mix else { return };
        if let Some(list) = p.prefs.playlists.iter().find(|list| list.uri == mix.uri)
            && list.tracks != mix.original
        {
            // Reconcile edits without reshuffling the remaining songs. Count
            // occurrences separately because Spotify allows duplicate tracks.
            let mut counts = HashMap::new();
            for id in &list.tracks {
                *counts.entry(*id).or_insert(0usize) += 1;
            }
            mix.extras.retain(|id| !counts.contains_key(id));
            mix.order.retain(|id| {
                if mix.extras.contains(id) {
                    return true;
                }
                if let Some(count) = counts.get_mut(id)
                    && *count > 0
                {
                    *count -= 1;
                    return true;
                }
                false
            });
            for id in &list.tracks {
                let count = counts.get_mut(id).unwrap();
                if *count > 0 {
                    mix.order.push(*id);
                    *count -= 1;
                }
            }
            mix.original.clone_from(&list.tracks);
        }
    }
}

impl Live {
    pub fn owned(&self, p: &Player, page: Page) -> bool {
        let Page::List(i) = page else { return false };
        p.prefs.playlists.get(i).is_some_and(|list| {
            !self.user_id.is_empty()
                && list.owner_id == self.user_id
                && list
                    .uri
                    .strip_prefix("spotify:playlist:")
                    .is_some_and(account::valid)
        })
    }
    pub(super) fn unshuffle_device(&self, p: &Player) {
        if p.shuffle && !self.control(Action::Shuffle(false)) {
            self.socket(with("set_shuffle", "enabled", false));
        }
    }
    // MPRIS has a boolean Shuffle switch. Turning it off leaves both Smart
    // Shuffle and ordinary local mixes in a single step.
    pub(super) fn clear_mix(&mut self, p: &Player) -> bool {
        if self.smart.loading(p, p.source) {
            self.smart.pending = None;
        }
        if self.smart.order(p, p.source).is_none() {
            return false;
        }
        self.smart.mix = None;
        self.switch_queue(p, p.source);
        true
    }
    fn switch_queue(&mut self, p: &Player, page: Page) {
        let Page::List(i) = page else { return };
        let list = &p.prefs.playlists[i];
        if p.source != page || p.track().uri.is_empty() {
            return;
        }
        if !p.playing {
            self.smart.resume = Some(list.uri.clone());
            return;
        }
        self.resume_mix(p, page);
    }
    pub(super) fn resume_mix(&mut self, p: &Player, page: Page) -> bool {
        let Page::List(i) = page else { return false };
        let Some(list) = p.prefs.playlists.get(i) else {
            return false;
        };
        if p.source != page
            || p.track().unavailable()
            || (!p.playing && self.smart.resume.as_ref() != Some(&list.uri))
        {
            return false;
        }
        self.smart.resume = None;
        let mixed = self.smart.order(p, page);
        let order = mixed.unwrap_or(&list.tracks);
        let mut body = if mixed.is_none()
            && let Some(pos) = order.iter().position(|&id| id == p.current)
        {
            json!({"context_uri":list.uri,"offset":{"position":pos}})
        } else {
            let mut uris = p.playable_uris(order.iter());
            if let Some(pos) = uris.iter().position(|&uri| uri == p.track().uri) {
                json!({"uris":uris,"offset":{"position":pos}})
            } else {
                // Finish a recommendation that is no longer in the new order.
                uris.insert(0, &p.track().uri);
                json!({"uris":uris})
            }
        };
        body["position_ms"] = json!(
            self.status
                .millis(p.playing)
                .unwrap_or(p.position as u64 * 1000)
        );
        self.unshuffle_device(p);
        self.play_on_device(page, body);
        true
    }
    pub(super) fn toggle_mix(
        &mut self,
        p: &Player,
        page: Page,
        include_smart: bool,
    ) -> Option<&'static str> {
        let Page::List(i) = page else { return None };
        let list = &p.prefs.playlists[i];
        if self.smart.loading(p, page) {
            self.smart.pending = None;
            return None;
        }
        if list.tracks.is_empty() {
            return Some(tr::no_tracks());
        }
        if self.loading_list.as_deref() == list.uri.strip_prefix("spotify:playlist:") {
            return Some(tr::refreshing());
        }
        self.smart.pending = None;
        let current = (p.source == page).then_some(p.current);
        if self.smart.enhanced(p, page) {
            self.smart.mix = Some(Mix::new(list, vec![], current));
        } else if self.smart.order(p, page).is_some() {
            self.smart.mix = None;
        } else if include_smart && self.metadata_ready {
            let key = rand::random();
            self.smart.pending = Some((key, list.uri.clone()));
            self.request(Request::Smart(key, list.uri.clone()));
            return None;
        } else {
            self.smart.mix = Some(Mix::new(list, vec![], current));
        }
        self.switch_queue(p, page);
        None
    }
    pub(super) fn accept_mix(
        &mut self,
        p: &mut Player,
        key: u64,
        tracks: Vec<Track>,
    ) -> Option<&'static str> {
        if self.smart.pending.as_ref().map(|v| v.0) != Some(key) {
            return None;
        }
        let (_, uri) = self.smart.pending.take()?;
        let i = p.prefs.playlists.iter().position(|list| list.uri == uri)?;
        let page = Page::List(i);
        if !self.owned(p, page)
            || p.prefs.playlists[i].tracks.is_empty()
            || self.devices.pending.is_some()
            || self.dj_active()
        {
            return None;
        }
        let mut known: HashSet<_> = p.prefs.playlists[i]
            .tracks
            .iter()
            .map(|&id| p.tracks[id].uri.as_str())
            .collect();
        let unique = tracks
            .iter()
            .filter(|t| {
                !t.unavailable()
                    && account::track_id(&t.uri).is_some()
                    && known.insert(t.uri.as_str())
            })
            .take(p.prefs.playlists[i].tracks.len().div_ceil(3))
            .cloned()
            .collect::<Vec<_>>();
        let candidates = unique
            .into_iter()
            .filter_map(|t| {
                let id = self.intern_recent(p, t);
                (!p.tracks[id].unavailable()).then_some(id)
            })
            .collect();
        let mix = Mix::new(
            &p.prefs.playlists[i],
            candidates,
            (p.source == page).then_some(p.current),
        );
        let empty = mix.extras.is_empty();
        self.smart.mix = Some(mix);
        self.switch_queue(p, page);
        empty.then_some(tr::tune_failed())
    }
}
