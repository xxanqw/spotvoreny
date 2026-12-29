use super::*;
use crate::podcast::{Action as EpisodeAction, Latest, video};
use std::{collections::VecDeque, time::Instant};

#[derive(Default)]
pub(super) struct State {
    latest: Option<(usize, Latest)>,
    pending: Option<Pending>,
    serial: u64,
    loading: HashMap<u64, Id>,
    watch_after_load: Option<(Id, Id)>,
    details: VecDeque<(Id, Box<crate::podcast::Details>)>,
    failed: Option<Id>,
    pub(super) audio_only: Option<Id>,
    pub(super) video: Option<Id>,
    video_hidden: bool,
}

struct Pending {
    id: Id,
    since: Instant,
    action: Option<EpisodeAction>,
    resume_ms: Option<u64>,
}

impl State {
    pub(super) fn clear(&mut self) {
        // A late lookup from the previous account must not match a new action.
        *self = Self {
            serial: self.serial,
            ..Default::default()
        };
    }

    pub(super) fn cancel_pending(&mut self) {
        self.watch_after_load = None;
        self.latest = None;
        self.pending = None;
    }
}

impl Live {
    pub(crate) fn request_episode(&mut self, p: &Player, id: Id) {
        if !self.metadata_ready
            || self.episode_details(id).is_some()
            || self.finding_video(id)
            || self.podcasts.failed == Some(id)
        {
            return;
        }
        let Some(t) = p
            .tracks
            .get(id)
            .filter(|t| matches!(share::parts(&t.uri), Some(("episode", _))))
        else {
            return;
        };
        self.podcasts.serial = self.podcasts.serial.wrapping_add(1);
        let serial = self.podcasts.serial;
        if self
            .api
            .send(Request::EpisodeDetails(serial, t.uri.clone()))
            .is_ok()
        {
            self.podcasts.loading.insert(serial, id);
        }
    }

    pub(crate) fn episode_details(&self, id: Id) -> Option<&crate::podcast::Details> {
        self.podcasts
            .details
            .iter()
            .find(|(key, _)| *key == id)
            .map(|(_, data)| data.as_ref())
    }

    pub(crate) fn active_chapter(&self, player: &Player) -> Option<usize> {
        let ms = self
            .status
            .millis(player.playing)
            .unwrap_or(u64::from(player.position) * 1000);
        let chapters = self.chapters(player.current);
        chapters
            .partition_point(|c| c.start <= ms)
            .checked_sub(1)
            .filter(|i| ms < chapters[*i].end)
    }

    pub(crate) fn chapters(&self, id: Id) -> &[crate::podcast::Chapter] {
        self.episode_details(id)
            .map(|info| info.chapters.as_slice())
            .unwrap_or_default()
    }

    pub(crate) fn end_episode_video(&mut self, id: Id) {
        self.podcasts.audio_only = Some(id);
        self.podcasts.video = None;
        // Never retry a broken decoder automatically. Keep the transcript,
        // chapters and an explicit official-player fallback.
        if let Some((_, info)) = self.podcasts.details.iter_mut().find(|(key, _)| *key == id) {
            info.video = video::Source::Spotify;
        }
    }

    pub(crate) fn watching(&self, id: Id) -> bool {
        !self.podcasts.video_hidden && self.podcasts.video == Some(id)
    }

    // Keep the user's choice while a queue, column preview or collapsed
    // sidebar hides the picture. The next Watch action must reveal it.
    pub(crate) fn set_video_visible(&mut self, visible: bool) {
        self.podcasts.video_hidden = !visible;
    }

    pub(crate) fn video_source(&self, id: Id) -> Option<&video::Source> {
        self.episode_details(id).map(|data| &data.video)
    }

    pub(crate) fn finding_video(&self, id: Id) -> bool {
        self.podcasts.loading.values().any(|key| *key == id)
    }

    pub(crate) fn sync_episode(&mut self, p: &Player) {
        let id = p.current;
        if !self.lyrics_requested {
            self.lyrics_requested = true;
            if p.track().episode.is_none() && !self.profile.is_empty() {
                self.request(Request::Resolve(p.track().uri.clone()));
            }
            self.request_episode(p, id);
            self.loading = self.finding_video(id);
            self.words = self.episode_details(id).and_then(|d| d.words.clone());
            self.lyric_error = (!self.metadata_ready).then(tr::connect_librespot);
        }
        if p.playing
            && self.devices.remote.is_none()
            && self.podcasts.audio_only != Some(id)
            && self.podcasts.video != Some(id)
            && matches!(self.video_source(id), Some(video::Source::Native(_)))
        {
            self.podcasts.video = Some(id);
        }
    }

    pub(super) fn play_episode(&mut self, p: &mut Player, page: Page, id: Id) -> bool {
        let t = &p.tracks[id];
        if !matches!(share::parts(&t.uri), Some(("episode", _))) {
            return false;
        }
        let resume_ms = t
            .episode
            .as_ref()
            .filter(|e| !e.finished)
            .and_then(|e| e.resume_ms)
            .filter(|&ms| ms > 0 && ms < t.duration_ms());
        self.podcasts.video = None;
        self.podcasts.pending = None;
        if self.devices.remote.is_some() {
            self.play_on_device(
                page,
                json!({"uris":[t.uri], "position_ms":resume_ms.unwrap_or_default()}),
            );
        } else {
            if !self.status.active {
                self.socket(command("activate"));
            }
            if !self.socket(with("play", "uri", t.uri.as_str())) {
                return false;
            }
            p.source = page;
            if resume_ms.is_some() {
                self.podcasts.pending = Some(Pending {
                    id,
                    since: Instant::now(),
                    action: None,
                    resume_ms,
                });
            }
        }
        true
    }

    pub(super) fn record_episode(&self, p: &mut Player) {
        let Some(t) = p.tracks.get_mut(p.current) else {
            return;
        };
        let duration = t.duration_ms();
        if let Some(details) = &mut t.episode {
            let time = self
                .status
                .millis(p.playing)
                .unwrap_or(u64::from(p.position) * 1000)
                .min(duration);
            if time > 0 {
                details.resume_ms = Some(time);
                details.finished = time >= duration;
            }
        }
    }
}

impl Spot {
    pub(crate) fn check_sleep_timer(&mut self, now: Instant) -> bool {
        let Some((id, limit)) = self.sleep_timer else {
            return false;
        };
        let expired = if let Some(limit) = limit {
            now >= limit
        } else if self.player.current != id {
            self.sleep_timer = None;
            return true;
        } else {
            let time = self
                .live
                .as_ref()
                .and_then(|l| l.status.millis(self.player.playing))
                .unwrap_or(u64::from(self.player.position) * 1000);
            let duration = self.player.track().duration_ms();
            self.player.playing && duration > 0 && time.saturating_add(260) >= duration
        };
        if !expired {
            return false;
        }
        self.sleep_timer = None;
        if self.playing_or_buffering() {
            self.set_playing(false);
        }
        true
    }

    // A show card can be acted on before it has ever been opened. Resolve its
    // first page through the normal catalog instead of sending a show URI to
    // a playback endpoint that only accepts episodes.
    pub(crate) fn latest_episode(&mut self, n: usize, action: Latest) {
        let Some(l) = &mut self.live else { return };
        let Some(entry) = self.player.catalog.entries.get(n) else {
            return;
        };
        if !matches!(share::parts(&entry.item.uri), Some(("show", _))) {
            return;
        }
        l.podcasts.cancel_pending();
        l.podcasts.latest = Some((n, action));
        if !entry.data.loaded && entry.data.ids.is_empty() || entry.data.error.is_some() {
            self.load_catalog(Target::Detail(n));
        } else {
            self.complete_latest(n);
        }
    }

    pub(super) fn complete_latest(&mut self, n: usize) {
        let Some(l) = &mut self.live else { return };
        let Some((show, action)) = l.podcasts.latest else {
            return;
        };
        if n != show || self.player.catalog.entries[n].data.busy {
            return;
        }
        l.podcasts.latest = None;
        let data = &self.player.catalog.entries[n].data;
        if l.devices.pending.is_some() {
            self.message(tr::switching_device());
        } else if !l.status.logged_in && l.devices.remote.is_none() {
            self.open_devices();
        } else if data.error.is_some() {
            self.message(tr::spotify_offline());
        } else if let Some(&id) = data.ids.first() {
            match action {
                Latest::Play => {
                    if !l.play_episode(&mut self.player, Page::Media(n), id) {
                        self.message(tr::soloist_command_failed());
                    }
                }
                Latest::Queue => {
                    let uri = &self.player.tracks[id].uri;
                    if l.dj_active()
                        || (!l.control(Action::Queue(uri.clone()))
                            && !l.socket(with("add_to_queue", "uri", uri.as_str())))
                    {
                        self.message(tr::add_failed());
                    }
                }
            }
        } else {
            self.message(tr::no_tracks());
        }
    }

    pub(crate) fn episode_action(&mut self, id: Id, action: EpisodeAction, cx: &mut Context<Self>) {
        use crate::podcast::Tab;
        let Some(l) = &mut self.live else { return };
        let Some(t) = self.player.tracks.get(id) else {
            return;
        };
        if !matches!(share::parts(&t.uri), Some(("episode", _))) {
            return;
        }
        match action {
            EpisodeAction::Transcript | EpisodeAction::Chapters | EpisodeAction::Tab(_) => {
                let tab = match action {
                    EpisodeAction::Transcript => Tab::Transcript,
                    EpisodeAction::Chapters => Tab::Chapters,
                    EpisodeAction::Tab(tab) => tab,
                    _ => unreachable!(),
                };
                if self.page != Page::Episode(id) || self.large || l.full_lyrics {
                    self.go(Page::Episode(id), cx);
                }
                self.podcast.tab = tab;
                self.podcast.active_line = None;
                self.podcast.follow = tab == Tab::Transcript;
                self.motion[Pane::Main as usize].reset();
                return;
            }
            EpisodeAction::ExpandDescription => {
                self.podcast.expanded = !self.podcast.expanded;
                return;
            }
            EpisodeAction::Retry => {
                l.podcasts.failed = None;
                l.podcasts.details.retain(|(key, _)| *key != id);
                l.request_episode(&self.player, id);
                if self.player.current == id {
                    l.reset_lyrics();
                }
                return;
            }
            _ => {}
        }
        if l.devices.pending.is_some() {
            self.message(tr::switching_device());
            return;
        }
        l.podcasts.cancel_pending();
        if action == EpisodeAction::Watch {
            if l.watching(id) {
                l.podcasts.video = None;
                l.podcasts.audio_only = Some(id);
                return;
            }
            match l.video_source(id) {
                Some(video::Source::Native(_)) => {}
                Some(video::Source::Spotify) => {
                    let ms = if id == self.player.current {
                        l.status
                            .millis(self.player.playing)
                            .unwrap_or(u64::from(self.player.position) * 1000)
                    } else {
                        t.episode
                            .as_ref()
                            .and_then(|e| e.resume_ms)
                            .unwrap_or_default()
                    };
                    if let Some(url) = video::browser_url(&t.uri, ms) {
                        if self.player.playing {
                            self.set_playing(false);
                        }
                        cx.open_url(&url);
                    }
                    return;
                }
                Some(video::Source::Missing) => {
                    self.message(tr::no_video());
                    return;
                }
                None => {
                    if !l.metadata_ready {
                        self.message(tr::connect_librespot());
                        return;
                    }
                    l.podcasts.failed = None;
                    l.podcasts.watch_after_load = Some((id, self.player.current));
                    l.request_episode(&self.player, id);
                    return;
                }
            }
        }
        if id != self.player.current {
            if !l.status.logged_in && l.devices.remote.is_none() {
                self.open_devices();
                return;
            }
            let source = if self.rows.contains(&id) {
                self.page
            } else {
                Page::Episode(id)
            };
            if !l.play_episode(&mut self.player, source, id) {
                self.message(tr::soloist_command_failed());
                return;
            }
            let pending = l.podcasts.pending.get_or_insert(Pending {
                id,
                since: Instant::now(),
                action: None,
                resume_ms: None,
            });
            if matches!(action, EpisodeAction::Jump(_)) {
                pending.resume_ms = None;
            }
            pending.action = Some(action);
            return;
        }
        match action {
            EpisodeAction::Jump(ms) => {
                self.podcast.follow = true;
                self.seek_ms(ms);
            }
            EpisodeAction::Watch => {
                l.podcasts.video = Some(id);
                l.podcasts.audio_only = None;
                self.queue = false;
                l.devices.panel_open = false;
                if !l.full_lyrics && self.now_track.is_none() {
                    self.large = true;
                }
            }
            _ => {}
        }
    }

    pub(super) fn podcast_update(&mut self, cx: &mut Context<Self>) {
        let Some(l) = &mut self.live else { return };
        let Some(pending) = &l.podcasts.pending else {
            return;
        };
        if pending.since.elapsed() > Duration::from_secs(30) {
            l.podcasts.pending = None;
            return;
        }
        if pending.id != self.player.current || !self.player.playing {
            return;
        }
        let pending = l.podcasts.pending.take().unwrap();
        // Wait for this episode to be active before seeking. Some Soloist
        // versions already restore the saved position on their own.
        if let Some(ms) = pending.resume_ms
            && self.player.position < 2
        {
            self.seek_ms(ms);
        }
        // A new playback frame can already have opened the side video. A
        // pending request to watch must never toggle it straight back off.
        if let Some(action) = pending.action
            && !(action == EpisodeAction::Watch
                && self.live.as_ref().is_some_and(|l| l.watching(pending.id)))
        {
            self.episode_action(pending.id, action, cx);
        }
    }
}

impl Spot {
    pub(super) fn received_episode(
        &mut self,
        serial: u64,
        details: Option<Box<crate::podcast::Details>>,
        cx: &mut Context<Self>,
    ) {
        let Some(l) = &mut self.live else { return };
        let Some(id) = l.podcasts.loading.remove(&serial) else {
            return;
        };
        let requested = l
            .podcasts
            .watch_after_load
            .filter(|(wanted, _)| *wanted == id);
        if requested.is_some() {
            l.podcasts.watch_after_load = None;
        }
        if id == self.player.current {
            l.loading = false;
            l.lyrics_requested = true;
            l.words = details.as_ref().and_then(|data| data.words.clone());
            l.lyric_error = details.is_none().then(tr::request_failed);
            self.lyric_motion.reset_lines();
        }
        let Some(data) = details else {
            l.podcasts.failed = Some(id);
            if requested.is_some() {
                self.message(tr::request_failed());
            }
            return;
        };
        let native = matches!(data.video, video::Source::Native(_));
        let linked = matches!(data.video, video::Source::Spotify);
        l.podcasts.details.push_back((id, data));
        // Avoid retaining hours of transcript text or expiring CDN links as
        // the listener browses the show. Always keep the visible/playing pair.
        while l.podcasts.details.len() > 4 {
            let at = l
                .podcasts
                .details
                .iter()
                .position(|(key, _)| {
                    *key != self.player.current && self.page != Page::Episode(*key)
                })
                .unwrap_or(0);
            l.podcasts.details.remove(at);
        }
        if let Some((_, was_playing)) = requested
            && (self.player.current == was_playing || self.player.current == id)
        {
            if native {
                self.episode_action(id, EpisodeAction::Watch, cx);
            } else if linked {
                self.message(&tr::spotify_link(tr::watch_video()));
            } else {
                self.message(tr::no_video());
            }
        }
    }
}
