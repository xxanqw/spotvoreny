mod devices;
mod jams;
mod podcasts;
mod smart;
use super::*;
use crate::connect::Action;
use account::{Collection, Reply, Request, items, string};
use serde_json::{Value, json};
use soloist::{Control, Event, command, with};
use std::collections::HashMap;

fn context_page(p: &Player, uri: &str, metadata_ready: bool) -> Option<Page> {
    if uri.is_empty() {
        return None;
    }
    let web = p.prefs.playlists.iter().position(|list| list.uri == uri);
    if let Some(i) = web
        && !crate::dj::is_dj(uri)
        && (!metadata_ready || p.prefs.playlists[i].owner_id != "spotify")
    {
        return Some(Page::List(i));
    }
    p.catalog
        .entries
        .iter()
        .position(|e| e.item.uri == uri && (e.item.kind.context() || e.item.kind == Kind::Dj))
        .map(Page::Media)
        .or_else(|| web.map(Page::List))
}

#[derive(Clone, Copy)]
enum DjStart {
    Request,
    Accepted(std::time::Instant),
}
pub struct Live {
    pub link: soloist::Link,
    pub status: soloist::Status,
    pub devices: connect::Devices,
    pub jam: jams::State,
    pub smart: smart::Shuffle,
    api: flume::Sender<Request>,
    index: HashMap<String, Id>,
    pub profile: String,
    pub user_id: String,
    adding: bool,
    pub avatar: String,
    pub contributors: HashMap<String, playlist::credits::User>,
    pub contributors_busy: std::cell::Cell<bool>,
    pub contributors_retry: Option<std::time::Instant>,
    pub metadata_ready: bool,
    music_videos: HashMap<String, bool>,
    pub mix_queue: Vec<Id>,
    pub mix_busy: std::cell::Cell<bool>,
    pub mix_retry: Option<std::time::Instant>,
    dj_pending: Option<DjStart>,
    pub issue: Option<auth::SessionIssue>,
    pub retrying: bool,
    dj_narration: bool,
    pub dj_jumping: bool,
    pub requests: dj::Requests,
    pub busy: bool,
    cancel: Option<tokio::sync::oneshot::Sender<()>>,
    podcasts: podcasts::State,
    pub full_lyrics: bool,
    pub side_lyrics: bool,
    pub artist_loading: bool,
    lyrics_requested: bool,
    pub card: Option<account::Card>,
    pub words: Option<account::Words>,
    pub loading: bool,
    pub lyric_error: Option<&'static str>,
    pub last_line: Option<usize>,
    pub loading_list: Option<String>,
    pub loading_liked: bool,
    pub loading_library: bool,
    pub loading_recent: bool,
    pub recent_before: Option<i64>,
    pub recent_failed: bool,
    pending_liked: Option<usize>,
}
fn entity(v: &Value) -> Option<Track> {
    let uri = string(&v["uri"]);
    if uri.is_empty() {
        return None;
    }
    let d = &v["decorations"];
    let creators = &d["creators"];
    let title = string(&d["identity"]["name"]);
    let artist = items(creators)
        .filter_map(|c| c["entity"]["decorations"]["identity"]["name"].as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let covers = &d["visual_identity"]["cover"];
    let image = items(covers)
        .find(|c| c["size"] == "large")
        .or_else(|| items(covers).next())
        .map(|c| string(&c["url"]))
        .unwrap_or_default();
    Some(Track {
        uri,
        title,
        artist,
        artists: items(creators)
            .filter_map(|creator| {
                let entity = &creator["entity"];
                let id = entity["uri"]
                    .as_str()?
                    .strip_prefix("spotify:artist:")
                    .filter(|s| account::valid(s))?;
                Some((
                    id.into(),
                    entity["decorations"]["identity"]["name"].as_str()?.into(),
                ))
            })
            .collect(),
        artist_id: creators[0]["entity"]["uri"]
            .as_str()
            .and_then(|s| s.strip_prefix("spotify:artist:"))
            .unwrap_or_default()
            .into(),
        album_uri: string(&d["parent"]["entity"]["uri"]),
        album: string(&d["parent"]["entity"]["decorations"]["identity"]["name"]),
        thumbnail: items(covers)
            .find(|c| c["size"] == "small")
            .map(|c| string(&c["url"]))
            .unwrap_or_default(),
        image,
        ..Track::with_duration_ms(d["playback"]["duration_ms"].as_u64().unwrap_or_default())
    })
}
impl Live {
    fn new(link: soloist::Link, api: flume::Sender<Request>) -> Self {
        Self {
            link,
            api,
            index: HashMap::new(),
            profile: String::new(),
            user_id: String::new(),
            adding: false,
            avatar: String::new(),
            contributors: HashMap::new(),
            contributors_busy: Default::default(),
            contributors_retry: None,
            metadata_ready: false,
            music_videos: Default::default(),
            mix_busy: Default::default(),
            mix_queue: Vec::new(),
            mix_retry: None,
            dj_pending: None,
            issue: None,
            retrying: false,
            dj_narration: false,
            dj_jumping: false,
            requests: Default::default(),
            cancel: None,
            busy: false,
            status: Default::default(),
            devices: Default::default(),
            jam: Default::default(),
            smart: Default::default(),
            podcasts: Default::default(),
            full_lyrics: false,
            side_lyrics: false,
            artist_loading: false,
            lyrics_requested: false,
            words: None,
            card: None,
            loading: false,
            lyric_error: None,
            last_line: None,
            loading_list: None,
            loading_liked: false,
            loading_library: false,
            loading_recent: false,
            recent_before: None,
            recent_failed: false,
            pending_liked: None,
        }
    }

    fn login(&mut self, login: auth::Login) {
        self.podcasts.clear();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.cancel = Some(tx);
        self.busy = true;
        self.request(Request::Login(login, rx));
    }
    pub fn request(&self, job: Request) {
        let _ = self.api.send(job);
    }
    pub fn request_music_video(&mut self, uri: &str) {
        if self.metadata_ready
            && self.issue.is_none()
            && account::track_id(uri).is_some()
            && !self.music_videos.contains_key(uri)
        {
            // Hide the label while pending and avoid duplicate requests on redraw.
            self.music_videos.insert(uri.to_owned(), false);
            self.request(Request::MusicVideo(uri.to_owned()));
        }
    }

    pub fn has_music_video(&self, uri: &str) -> bool {
        self.music_videos.get(uri).copied().unwrap_or(false)
    }
    pub fn load_older_recent(&mut self) {
        if !self.loading_recent
            && let Some(before) = self.recent_before
        {
            self.loading_recent = self.api.send(Request::OlderRecent(before)).is_ok();
            self.recent_failed = !self.loading_recent;
        }
    }
    pub fn add_items(
        &mut self,
        p: &Player,
        source: AddSource,
        target: account::AddTo,
    ) -> &'static str {
        if self.adding {
            return tr::adding_busy();
        }
        let items = match source {
            AddSource::Track(id) => account::AddItems::Track(p.tracks[id].uri.clone()),
            AddSource::Playlist(Page::Liked) => account::AddItems::Liked,
            AddSource::Playlist(page) if p.can_add_playlist(page) => {
                let uri = match page {
                    Page::List(i) => &p.prefs.playlists[i].uri,
                    Page::Media(i) => &p.catalog.entries[i].item.uri,
                    _ => unreachable!(),
                };
                let Some(("playlist", id)) = crate::share::parts(uri) else {
                    return tr::no_playlist_access();
                };
                account::AddItems::Playlist(id.into())
            }
            _ => return tr::no_playlist_access(),
        };
        if self.api.send(Request::Add(items, target)).is_err() {
            return tr::spotify_offline();
        }
        self.adding = true;
        tr::adding()
    }
    pub fn list_id(&self, p: &Player, i: usize) -> String {
        p.prefs.playlists[i]
            .uri
            .trim_start_matches("spotify:playlist:")
            .into()
    }
    pub(super) fn intern_recent(&mut self, p: &mut Player, t: Track) -> Id {
        // Prefer current metadata to a snapshot from an earlier session.
        self.index
            .get(&t.uri)
            .copied()
            .unwrap_or_else(|| self.intern(p, t))
    }
    pub(super) fn intern(&mut self, p: &mut Player, mut t: Track) -> Id {
        if let Some(&id) = self.index.get(&t.uri) {
            let existing = &mut p.tracks[id];
            // Only a new availability signal can change the catalog decision.
            if t.playable.is_some() {
                existing.playable = t.playable;
            }
            if t.title.is_empty() {
                return id;
            }
            t.playable = existing.playable;
            t.explicit = t.explicit.or(existing.explicit);
            if t.uri.starts_with("spotify:episode:") {
                crate::podcast::merge_episode(&mut t, existing);
            }
            if t.date.is_empty() {
                t.date = existing.date.clone()
            }
            if t.release_date.is_empty() {
                t.release_date = std::mem::take(&mut existing.release_date);
            }
            if t.image.is_empty() {
                t.image = existing.image.clone()
            }
            if t.thumbnail.is_empty() {
                t.thumbnail = existing.thumbnail.clone()
            }
            if t.artist.is_empty() {
                t.artist = existing.artist.clone()
            }
            if t.artists.is_empty() {
                t.artists = std::mem::take(&mut existing.artists);
            }
            if t.artist_id.is_empty() {
                t.artist_id = existing.artist_id.clone()
            }
            if t.album_uri.is_empty() {
                t.album_uri = existing.album_uri.clone()
            }
            if t.album.is_empty() {
                t.album = existing.album.clone()
            }
            if t.seconds == 1 {
                t.seconds = existing.seconds;
                t.subsec_ms = existing.subsec_ms;
            }
            *existing = t;
            return id;
        }
        let id = p.tracks.len();
        self.index.insert(t.uri.clone(), id);
        if t.title.is_empty() {
            t.title = t.uri.clone()
        }
        p.tracks.push(t);
        id
    }
    pub fn dj_progress(&self) -> Option<&'static str> {
        self.dj_pending.map(|state| match state {
            DjStart::Request => tr::dj_starting(),
            DjStart::Accepted(_) => tr::dj_waiting(),
        })
    }

    pub fn dj_timed_out(&mut self, now: std::time::Instant) -> bool {
        if matches!(self.dj_pending, Some(DjStart::Accepted(deadline)) if now >= deadline) {
            self.dj_pending = None;
            if matches!(self.requests.state, dj::State::Starting(_)) {
                self.requests.state = dj::State::Error(tr::dj_unconfirmed());
            }
            self.socket(command("get_state"));
            return true;
        }
        false
    }

    pub fn dj_active(&self) -> bool {
        self.dj_pending.is_some() || crate::dj::is_dj(&self.status.context)
    }
    pub fn dj_speaking(&self) -> bool {
        self.dj_narration && crate::dj::is_dj(&self.status.context)
    }
    fn send_prompt(&mut self, text: Option<String>) {
        let key = rand::random();
        self.requests.state = dj::State::Sending(key);
        self.request(Request::AskDj(key, self.status.name.clone(), text));
    }
    pub fn load_dj_menu(&mut self, player: &Player, page: Page) {
        let track = &player.track().uri;
        let context = if dj::is_dj(&self.status.context) {
            self.status.context.as_str()
        } else {
            player.dj_uri(page).unwrap_or(dj::DJ)
        };
        let r = &mut self.requests;
        if r.context != context {
            r.context = context.to_owned();
            r.host = None;
            r.checked = None;
            r.loading = None;
        }
        let refresh = r
            .checked
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(60));
        if !self.metadata_ready || (r.track == *track && (!refresh || r.loading.is_some())) {
            return;
        }
        let key = rand::random();
        r.track.clone_from(track);
        r.loading = Some((key, refresh));
        let lookup = refresh.then(|| context.to_owned());
        self.request(Request::DjIdeas(key, track.clone(), lookup));
    }

    pub fn ask_dj(&mut self, page: Page, player: &Player, text: Option<String>) -> bool {
        if self.requests.busy() {
            return false;
        }
        let error = if self.devices.pending.is_some() {
            tr::switching_device()
        } else if self.devices.remote.is_some() || !self.status.logged_in {
            tr::dj_device()
        } else if !self.metadata_ready {
            tr::dj_requires_session()
        } else if self.dj_speaking() {
            tr::dj_talking()
        } else if self.dj_pending.is_some() || self.dj_jumping {
            tr::dj_starting()
        } else if dj::is_dj(&self.status.context) && self.status.active {
            self.send_prompt(text);
            return true;
        } else if let Some(uri) = player.dj_uri(page) {
            self.requests.state = dj::State::Starting(text);
            self.dj_pending = Some(DjStart::Request);
            self.request(Request::PlayDj(
                page,
                self.status.name.clone(),
                uri.to_owned(),
            ));
            return true;
        } else {
            tr::dj_request_failed()
        };
        self.requests.state = dj::State::Error(error);
        false
    }
    fn socket(&self, msg: Value) -> bool {
        self.status.logged_in && self.link.socket.try_send(msg).is_ok()
    }
    pub fn current_line(&self, player: &Player) -> Option<usize> {
        let words = self.words.as_ref().filter(|w| w.synced)?;
        let time = self
            .status
            .millis(player.playing)
            .unwrap_or(u64::from(player.position) * 1000);
        words
            .lines
            .partition_point(|(start, _)| *start <= time)
            .checked_sub(1)
    }
    pub fn reset_lyrics(&mut self) {
        self.words = None;
        self.last_line = None;
        self.lyric_error = None;
        self.loading = false;
        self.lyrics_requested = false;
    }
    fn reset_details(&mut self) {
        self.podcasts.video = None;
        self.podcasts.audio_only = None;
        self.card = None;
        self.artist_loading = false;
        self.reset_lyrics();
    }
    pub fn sync_details(&mut self, player: &Player, visible: bool) {
        let t = player.track();
        if t.uri.is_empty() || (!visible && !self.full_lyrics) {
            return;
        }
        if t.uri.starts_with("spotify:episode:") {
            self.sync_episode(player);
            return;
        }
        if visible
            && !self.side_lyrics
            && !self.profile.is_empty()
            && !self.artist_loading
            && self.card.is_none()
        {
            self.artist_loading = true;
            self.request(Request::Artist(t.uri.clone(), t.artist_id.clone()));
        }
        if !self.lyrics_requested
            && self.words.is_none()
            && (self.full_lyrics
                || self.side_lyrics
                || (!self.profile.is_empty()
                    && matches!(crate::share::parts(&t.uri), Some(("track", _)))))
        {
            self.lyrics_requested = true;
            self.loading = true;
            self.request(Request::Lyrics(
                t.clone(),
                !player.prefs.settings.disable_lrclib && account::track_id(&t.uri).is_some(),
            ));
        }
    }
    fn frame(&mut self, v: Value, p: &mut Player) {
        let changed = v["item"]["uri"]
            .as_str()
            .is_some_and(|uri| !uri.is_empty() && uri != p.track().uri);
        if changed {
            self.record_episode(p);
        }
        if self.devices.remote.is_some() {
            // Inactive Soloist continues to publish idle/position events after handoff.
            if v["type"] == "auth_state" {
                self.status.connected = true;
                self.status.logged_in = v["logged_in"] == true;
            }
            if let Some(name) = v["device_name"].as_str() {
                self.status.name = name.to_owned();
            }
            if v["is_active"] != true || self.devices.confirming {
                return;
            }
            self.devices.remote = None;
            self.devices.poll = None;
            p.device = Device::Soloist;
        }
        if v["type"] == "auth_state" && v["logged_in"] != true {
            self.podcasts.clear();
            self.reset_details();
        }
        let status = &mut self.status;
        if let Some(name) = v["device_name"].as_str() {
            status.name = name.into()
        }
        if let Some(active) = v["is_active"].as_bool() {
            status.active = active;
            if active
                && self.devices.pending.is_none()
                && self
                    .devices
                    .list
                    .iter()
                    .filter(|d| d.name == status.name)
                    .count()
                    == 1
            {
                for d in &mut self.devices.list {
                    d.active = d.name == status.name;
                }
            }
        }
        if v["type"] == "auth_state" {
            status.connected = true;
            status.logged_in = v["logged_in"] == true;
            p.device = if status.logged_in {
                Device::Soloist
            } else {
                Device::Offline
            };
            if !status.logged_in {
                self.requests = Default::default();
                self.pending_liked = None;
                self.dj_pending = None;
                self.dj_narration = false;
                status.context.clear();
                status.quality.clear();
                status.set_buffering(false);
                p.playing = false;
                p.position = 0;
                p.current = 0;
                p.upcoming.clear();
                status.clock = None;
                status.playback_speed = None;
            }
        }
        if let Some(playing) = v["status"].as_str()
            && matches!(
                playing,
                "playing" | "paused" | "idle" | "buffering" | "stopped"
            )
        {
            status.set_buffering(playing == "buffering");
            if (playing == "playing") != p.playing
                && let Some(ms) = status.millis(p.playing)
            {
                let speed = status.rate();
                status.clock = Some((std::time::Instant::now(), ms as f64 / 1000., speed));
                p.position = ((ms / 1000) as u32).min(p.track().seconds)
            }
            p.playing = playing == "playing";
            status.idle = matches!(playing, "idle" | "stopped");
            if status.idle {
                p.position = 0;
                status.clock = None;
                status.playback_speed = None;
            }
        }
        if let Some(vol) = v["volume"].as_f64() {
            p.volume = (vol / 100.).clamp(0., 1.) as f32
        }
        if let Some(shuffle) = v["options"]["shuffle"].as_bool() {
            p.shuffle = shuffle
        }
        if let Some(mode) = v["options"]["repeat"].as_str() {
            p.repeat = match mode {
                "track" => Repeat::One,
                "context" => Repeat::All,
                _ => Repeat::Off,
            }
        }
        // Partial position and track events omit the context. An explicit
        // null context, however, can indicate playback of a standalone track.
        if let Some(context) = v.get("context")
            && (context["uri"].is_string()
                || v["type"] == "playback_state"
                || v["type"] == "playback_changed"
                || v["type"] == "context_changed")
        {
            let uri = context["uri"].as_str().unwrap_or_default();
            if crate::dj::is_dj(&status.context)
                && status.context != uri
                && p.dj_uri(p.source).is_some()
            {
                p.source = Page::Home;
            }
            // The previous context may be repeated while Connect is switching.
            if matches!(self.dj_pending, Some(DjStart::Accepted(_)))
                && status.context != uri
                && !crate::dj::is_dj(uri)
            {
                self.dj_pending = None;
            }
            if status.context != uri && crate::dj::is_dj(uri) {
                self.requests.checked = None;
            }
            status.context = uri.into();
            if crate::dj::is_dj(uri) {
                p.upcoming.clear();
            }
            if let Some(source) = context_page(p, uri, self.metadata_ready) {
                p.source = source;
            }
        }
        if crate::dj::is_dj(&status.context)
            && p.playing
            && (status.active || !matches!(self.requests.state, dj::State::Starting(_)))
        {
            self.dj_pending = None;
        }
        // A track event can precede its DJ context. Only apply the restriction
        // while the context is DJ, even when the item arrived first.
        if let Some(speaking) = crate::dj::narration(&v) {
            self.dj_narration = speaking;
        } else if !crate::dj::is_dj(&status.context) && v.get("context").is_some() {
            self.dj_narration = false;
        }
        if dj::is_dj(&status.context) {
            if status.active
                && p.playing
                && self.devices.pending.is_none()
                && let dj::State::Starting(text) = &mut self.requests.state
            {
                let text = text.take();
                self.send_prompt(text);
            }
        } else if self.dj_pending.is_none()
            && matches!(
                self.requests.state,
                dj::State::Sending(_) | dj::State::Starting(_)
            )
        {
            self.requests.state = dj::State::Error(tr::dj_request_failed());
        }
        if let Some(t) = entity(&v["item"]) {
            let incomplete = p.track().artist.is_empty() || p.track().seconds <= 1;
            let id = self.intern(p, t);
            if id != p.current {
                p.current = id;
                p.position = 0;
                self.status.clock = None;
                self.status.playback_speed = None;
                self.status.quality.clear();
                self.reset_details()
            } else if incomplete
                && !p.track().artist.is_empty()
                && p.track().seconds > 1
                && self.words.is_none()
            {
                self.reset_lyrics()
            }
        }
        if v["type"] == "playback_state"
            || v.get("audio_quality").is_some()
            || v["status"] == "idle"
            || v["status"] == "stopped"
        {
            let audio = &v["audio_quality"];
            self.status.quality = match audio["tier"].as_str() {
                _ if v["status"] == "idle" || v["status"] == "stopped" => String::new(),
                Some("lossless") => match audio["source_bit_depth"].as_u64() {
                    Some(bits) if bits > 0 => format!("Lossless · {bits} bit"),
                    _ => "Lossless".into(),
                },
                Some("low") => tr::quality_low().into(),
                Some("normal") => tr::quality_normal().into(),
                Some("high") => tr::quality_high().into(),
                Some("very_high") => tr::quality_veryhigh().into(),
                _ => String::new(),
            };
        }
        if let Some(speed) = v["options"]["playback_speed"].as_f64()
            && (0.25..=4.).contains(&speed)
        {
            self.status.playback_speed = Some(speed);
            if let Some(ms) = self.status.millis(p.playing) {
                self.status.clock = Some((std::time::Instant::now(), ms as f64 / 1000., speed));
            }
        }
        if v["position"].is_object() {
            self.status.sync(&v["position"]);
            p.position = self
                .status
                .seconds(p.playing)
                .unwrap_or_default()
                .min(p.track().seconds)
        }
        if v["type"] == "queue_changed" {
            p.upcoming.clear();
            if self.dj_active() {
                return;
            }
            for entry in items(&v["upcoming"]) {
                if let Some(t) = entity(&entry["item"]) {
                    let id = self.intern(p, t);
                    p.upcoming.push_back(id)
                }
            }
        }
    }
}
impl Spot {
    pub fn connect_live(&mut self, cx: &mut Context<Self>) -> visualizer::Audio {
        let (link, events, audio) = soloist::start();
        let _ = link.engine.send(Control::Visualize(
            self.player.prefs.settings.visualizer.capture_rate(),
        ));
        let (api, replies) = account::start();
        self.page = Page::Home;
        self.back.clear();
        self.live = Some(Live::new(link, api));
        cx.on_release(|s, _| {
            if let Some(l) = &s.live {
                let (ack, rx) = std::sync::mpsc::channel();
                if l.link.engine.send(Control::Stop(ack)).is_ok() {
                    let _ = rx.recv_timeout(Duration::from_secs(2));
                }
            }
        })
        .detach();
        self.web.stage = Setup::Restoring;
        let saved = cx.read_credentials(auth::KEYRING);
        cx.spawn(async move |weak, cx| {
            let saved = saved.await;
            let _ = weak.update(cx, |s, cx| {
                if s.web.stage != Setup::Restoring {
                    return;
                }
                if let Ok(Some((_, data))) = saved
                    && let Ok(login) = serde_json::from_slice::<auth::Login>(&data)
                    && login.validate().is_ok()
                    && login.refresh.is_some()
                    && let Some(l) = s.live.as_mut()
                {
                    s.web
                        .id
                        .update(cx, |input, cx| input.set(&login.client_id, cx));
                    s.web
                        .redirect
                        .update(cx, |input, cx| input.set(&login.redirect, cx));
                    l.login(login);
                } else {
                    s.web.stage = Setup::Account;
                }
                cx.notify()
            });
        })
        .detach();
        cx.spawn(async move |weak, cx| {
            while let Ok(event) = events.recv_async().await {
                if weak
                    .update(cx, |s, cx| {
                        let l = s.live.as_mut().unwrap();
                        match event {
                            Event::Frame(v) if v["type"] == "error" => {
                                if v["command"] == "seek" {
                                    l.socket(command("get_state"));
                                }
                                s.message(tr::soloist_command_failed())
                            }
                            Event::Frame(v) => {
                                l.frame(v, &mut s.player);
                                if let Some(Popup::Dj(page)) = s.popup {
                                    l.load_dj_menu(&s.player, page);
                                }
                                if l.dj_active() {
                                    s.queue = false;
                                    s.queue_selection = None;
                                }
                                s.podcast_update(cx);
                                s.restore_dj_prompt(cx);
                            }
                            Event::Version(v) => l.status.version = v,
                            Event::Notice(note) => s.message(&note),
                            Event::KeyResult(result) => {
                                s.web.key_pending = false;
                                if s.web.stage == Setup::Connections {
                                    s.web.key_error = result.err();
                                }
                                s.message(result.err().unwrap_or(tr::key_saved()));
                            }
                            Event::Offline => {
                                if !l.status.connected {
                                    return;
                                }
                                l.pending_liked = None;
                                l.podcasts.clear();
                                l.status.connected = false;
                                l.status.quality.clear();
                                l.status.logged_in = false;
                                l.status.set_buffering(false);
                                if l.devices.remote.is_some() {
                                    cx.notify();
                                    return;
                                }
                                l.dj_pending = None;
                                l.requests = Default::default();
                                l.dj_narration = false;
                                l.status.context.clear();
                                l.status.active = false;
                                s.player.playing = false;
                                s.player.device = Device::Offline;
                                s.message(tr::disconnected())
                            }
                        };
                        cx.notify()
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |weak, cx| {
            while let Ok(reply) = replies.recv_async().await {
                if weak
                    .update(cx, |s, cx| {
                        s.reply(reply, cx);
                        s.podcast_update(cx);
                        cx.notify()
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        audio
    }
    fn catalog_reply(
        &mut self,
        target: Target,
        offset: usize,
        result: Result<catalog::Batch, catalog::LoadError>,
        preview: bool,
    ) {
        let l = self.live.as_mut().unwrap();
        let p = &mut self.player;
        // A reply queued during reauthorization can outlive its page.
        if !p.catalog.current(target) {
            return;
        }
        let data = p.catalog.data(target);
        if !data.busy || data.next.unwrap_or_default() != offset {
            return;
        }
        data.busy = false;
        match result {
            Ok(mut batch) => {
                let tracks = std::mem::take(&mut batch.tracks)
                    .into_iter()
                    .map(|t| l.intern(p, t))
                    .collect();
                p.catalog.apply(target, offset, batch, tracks);
                if target == Target::Library
                    && let Some(source) = context_page(p, &l.status.context, l.metadata_ready)
                {
                    p.source = source;
                }
                if preview {
                    // Reserve the first page until the authoritative response.
                    // Don't allow pagination against the previous snapshot.
                    let data = p.catalog.data(target);
                    data.busy = true;
                    data.next = None;
                }
                self.dirty = true;
            }
            Err(message) => {
                data.error = Some(message);
                if target == Target::Library && !data.loaded {
                    self.load_catalog(Target::SavedAlbums);
                    self.load_catalog(Target::FollowedArtists);
                }
            }
        }
    }
    pub(crate) fn restore_dj_prompt(&mut self, cx: &mut Context<Self>) {
        if let Some(l) = &mut self.live
            && matches!(l.requests.state, dj::State::Error(_))
            && let Some(text) = l.requests.restore.take()
            && self.dj_input.read(cx).content.is_empty()
        {
            self.dj_input.update(cx, |f, cx| f.fill(&text, cx));
        }
    }

    fn reply(&mut self, reply: Reply, cx: &mut Context<Self>) {
        let l = self.live.as_mut().unwrap();
        let p = &mut self.player;
        match reply {
            Reply::SearchHistory(entries) => self.find.recent = entries,
            Reply::Contributors(users) => {
                l.contributors_busy.set(false);
                l.contributors_retry = users
                    .is_empty()
                    .then(|| std::time::Instant::now() + Duration::from_secs(60));
                for user in users {
                    l.contributors.insert(user.id.clone(), user);
                }
                if self.sort == Sort::AddedBy {
                    self.selected = None;
                    self.dirty = true;
                }
            }
            Reply::Mix(rows, complete) => {
                l.mix_busy.set(false);
                l.mix_retry =
                    (!complete).then(|| std::time::Instant::now() + Duration::from_secs(30));
                p.catalog.mix.extend(rows);
                if let Some(part) = self.sort.part()
                    && !l.mix_queue.is_empty()
                {
                    while let Some(&id) = l.mix_queue.last() {
                        if p.tracks
                            .get(id)
                            .is_some_and(|t| p.catalog.mix.missing(part, t))
                        {
                            break;
                        }
                        l.mix_queue.pop();
                    }
                    // Apply the new order once, not as each batch comes in.
                    if l.mix_queue.is_empty() || !complete {
                        self.selected = None;
                        self.dirty = true;
                    }
                }
            }
            Reply::Jam(key, result) => l.jam.receive(key, result),
            Reply::Connect(event) => {
                if let Some(message) = l.device_event(event, p) {
                    self.message(message);
                }
            }
            Reply::ArtistHeader(n, uri, photo, stats) => {
                if let Some(entry) = p.catalog.entries.get_mut(n)
                    && entry.data.busy
                    && entry.item.uri == uri
                {
                    if entry.item.image.is_empty() {
                        entry.item.image = photo;
                    }
                    if entry.item.subtitle.is_empty() {
                        entry.item.subtitle = stats;
                    }
                }
            }
            Reply::Tuned(n, uri, result) => {
                let Some(e) = p.catalog.entries.get_mut(n) else {
                    return;
                };
                if !e.details.tuning || e.item.uri != uri {
                    return;
                }
                e.details.tuning = false;
                if let Some(mut batch) = result {
                    if let Some(info) = batch.playlist.as_mut() {
                        info.saves = e.details.playlist.as_ref().and_then(|old| old.saves);
                    }
                    let tracks = std::mem::take(&mut batch.tracks)
                        .into_iter()
                        .map(|t| l.intern(p, t))
                        .collect();
                    p.catalog.apply(Target::Detail(n), 0, batch, tracks);
                    if self.page == Page::Media(n) {
                        self.controls_motion.reset();
                        self.invalidate();
                    }
                } else if self.page == Page::Media(n) {
                    self.message(tr::tune_failed());
                }
            }
            Reply::Preview(target, batch) => self.catalog_reply(target, 0, Ok(batch), true),
            Reply::Discover(target, offset, result) => {
                self.catalog_reply(target, offset, result, false);
                if let Target::Detail(n) = target {
                    self.complete_latest(n);
                }
            }
            Reply::SavedItem(i, uri, state) => {
                let Some(entry) = p.catalog.entries.get_mut(i) else {
                    return;
                };
                if entry.item.uri != uri || !entry.details.saving {
                    return;
                }
                entry.details.saving = false;
                if entry.item.kind == Kind::Artist {
                    if let Some(on) = state {
                        entry.details.follow = Some(on);
                        p.catalog.set_saved(i, on);
                        self.dirty = true;
                    } else {
                        self.message(tr::follow_failed())
                    }
                } else if let Some(on) = state {
                    p.catalog.set_saved(i, on);
                    self.dirty = true;
                    self.message(if on { tr::saved() } else { tr::removed() });
                } else {
                    self.message(tr::library_failed())
                }
            }
            Reply::Save(login) => {
                let Ok(bytes) = serde_json::to_vec(&login) else {
                    return;
                };
                let task = cx.write_credentials(auth::KEYRING, "spotify", &bytes);
                cx.spawn(async move |weak, cx| {
                    if task.await.is_err() {
                        let _ = weak.update(cx, |s, cx| {
                            s.message(tr::temporary_session());
                            cx.notify()
                        });
                    }
                })
                .detach()
            }
            Reply::Connection(issue) => {
                l.retrying = false;
                let previous = l.issue;
                l.issue = issue;
                if issue.is_some() && l.profile.is_empty() {
                    self.web.stage = Setup::Restoring;
                    l.busy = false;
                    l.cancel = None;
                } else if previous.is_some() && issue.is_none() && !l.profile.is_empty() {
                    if self.page == Page::Search && self.find.offline {
                        self.search_changed(self.find.term.clone(), cx);
                    }
                    self.message(tr::reconnected());
                }
            }
            Reply::SessionReady => {
                l.podcasts.clear();
                l.music_videos.clear();
                self.web.error = None;
                l.metadata_ready = true;
                l.jam.reset();
                l.busy = false;
                l.cancel = None;
                l.reset_details();
                for e in &mut p.catalog.entries {
                    if e.item.kind == Kind::Artist {
                        e.data.loaded = false;
                        e.data.next = None;
                    }
                }
                self.load_catalog(Target::Library);
                self.load_catalog(Target::Home(crate::i18n::current()));
                if let Page::Browse(id) = self.page {
                    self.load_catalog(Target::Browse(id, crate::i18n::current()));
                }
                self.message(tr::session_ready());
            }
            Reply::Profile(identity, connected) => {
                l.podcasts.clear();
                l.music_videos.clear();
                l.contributors.clear();
                l.contributors_busy.set(false);
                l.contributors_retry = None;
                l.requests = Default::default();
                self.dj_input.update(cx, |f, _| f.reset());
                l.devices = Default::default();
                l.jam.reset();
                self.audio = Default::default();
                l.smart = Default::default();
                l.issue = None;
                l.retrying = false;
                l.dj_pending = None;
                l.metadata_ready = connected;
                l.mix_busy.set(false);
                l.mix_retry = None;
                if !l.profile.is_empty() {
                    l.full_lyrics = false;
                    l.side_lyrics = false;
                    l.loading_list = None;
                    self.queue = false;
                    self.large = false;
                    self.selected = None;
                    self.navigation = Default::default();
                    let settings = std::mem::take(&mut p.prefs.settings);
                    *p = Player::empty();
                    p.prefs.settings = settings;
                    l.index.clear();

                    self.search_delay.take();
                    self.find = Default::default();
                    self.library_filter = LibraryFilter::All;
                    self.search.update(cx, |field, _| field.reset());
                    self.page = Page::Settings;
                    self.back = vec![Page::Home];
                    self.forward.clear();
                    self.popup = None;
                    self.dirty = true;
                    if l.status.logged_in {
                        p.device = Device::Soloist;
                        l.socket(command("get_state"));
                        if !l.dj_active() {
                            l.socket(command("get_queue"));
                        }
                    }
                }
                l.user_id = identity.id;
                l.adding = false;
                l.profile = identity.name;
                l.avatar = identity.avatar;
                p.catalog.profile_url = identity.url;
                l.loading_recent = true;
                l.recent_before = None;
                l.recent_failed = false;
                l.loading_library = true;
                l.loading_liked = true;
                l.pending_liked = None;
                l.cancel = None;
                self.web.error = None;
                // Older saved logins and account switches can lack a matching
                // librespot grant even after the Web API has authenticated.
                self.web.stage = match self.web.stage {
                    Setup::Restoring | Setup::Player if connected => Setup::Player,
                    _ => Setup::Connections,
                };
                l.busy = false;
                for collection in [Collection::Liked, Collection::Library, Collection::Recent] {
                    l.request(Request::Load(collection, 0))
                }
                l.reset_details();
                let episodes = p.catalog.episode_collection();
                self.dirty = true;
                self.load_catalog(Target::SavedShows);
                self.load_catalog(Target::Detail(episodes));
                if connected {
                    self.load_catalog(Target::Library);
                    self.load_catalog(Target::Home(crate::i18n::current()));
                } else {
                    self.load_catalog(Target::SavedAlbums);
                    self.load_catalog(Target::FollowedArtists);
                }
            }
            Reply::LoginFailed(message) => {
                l.busy = false;
                l.cancel = None;
                self.web.error = Some(message);
                match self.web.stage {
                    Setup::Restoring if l.issue.is_none() => self.web.stage = Setup::Account,
                    Setup::Player => self.message(message),
                    _ => (),
                }
            }
            Reply::LoggedOut => {
                l.podcasts.clear();
                l.music_videos.clear();
                l.contributors.clear();
                l.contributors_busy.set(false);
                l.contributors_retry = None;
                l.requests = Default::default();
                self.dj_input.update(cx, |f, _| f.reset());
                l.devices = Default::default();
                l.jam.reset();
                self.audio = Default::default();
                l.smart = Default::default();
                l.issue = None;
                l.retrying = false;
                self.web.stage = Setup::Account;
                self.web.error = None;
                self.web.key_error = None;
                self.web.clear_secret(cx);
                self.web.soloist.update(cx, |field, _| field.reset());
                l.dj_pending = None;
                l.user_id.clear();
                l.adding = false;
                l.profile.clear();
                l.avatar.clear();
                l.metadata_ready = false;
                l.mix_queue.clear();
                l.loading_library = false;
                l.loading_recent = false;
                l.recent_before = None;
                l.recent_failed = false;
                l.loading_list = None;
                l.loading_liked = false;
                l.pending_liked = None;
                l.busy = false;
                l.cancel = None;
                l.index.clear();
                self.search_delay.take();
                self.find = Default::default();
                self.library_filter = LibraryFilter::All;
                self.search.update(cx, |field, _| field.reset());
                l.reset_details();
                l.full_lyrics = false;
                l.side_lyrics = false;
                let settings = std::mem::take(&mut p.prefs.settings);
                *p = Player::empty();
                p.prefs.settings = settings;
                if l.status.logged_in {
                    p.device = Device::Soloist;
                    l.socket(command("get_state"));
                    if !l.dj_active() {
                        l.socket(command("get_queue"));
                    }
                }
                self.back.clear();
                self.forward.clear();
                self.popup = None;
                self.change(Page::Home, cx);
                let task = cx.delete_credentials(auth::KEYRING);
                cx.spawn(async move |weak, cx| {
                    if task.await.is_err() {
                        let _ = weak.update(cx, |s, cx| {
                            s.message(tr::removal_failed());
                            cx.notify()
                        });
                    }
                })
                .detach()
            }
            Reply::SearchFailed(q, msg) => {
                if self.find.pending.as_ref() == Some(&q) {
                    self.find.pending = None;
                    self.find.error = Some(msg);
                }
            }
            Reply::Failure(msg, collection) => {
                if collection == Some(Collection::Library) {
                    l.loading_library = false;
                }
                if collection == Some(Collection::Recent) {
                    l.loading_recent = false;
                    l.recent_failed = true;
                }
                if collection == Some(Collection::Liked) {
                    l.loading_liked = false;
                    l.pending_liked = None;
                }
                if let Some(Collection::List(id)) = collection
                    && l.loading_list.as_deref() == Some(&id)
                {
                    l.loading_list = None;
                }
                self.message(&msg)
            }
            Reply::Lists(offset, lists) => {
                l.loading_library = false;
                if offset == 0 {
                    if let Some(ui::Preview::Page(Page::List(i))) = self.navigation.preview
                        && p.prefs.playlists.get(i).map(|p| &p.uri) != lists.get(i).map(|p| &p.uri)
                    {
                        self.navigation.preview = None;
                    }
                    // A library refresh may reassign the indices held by an open menu.
                    if matches!(
                        self.popup,
                        Some(
                            Popup::Media(Page::List(_))
                                | Popup::List
                                | Popup::Edit(Some(_))
                                | Popup::Saved(_)
                                | Popup::Track(_)
                                | Popup::New(AddSource::Playlist(Page::List(_)))
                        )
                    ) && !p
                        .prefs
                        .playlists
                        .iter()
                        .map(|pl| &pl.uri)
                        .eq(lists.iter().map(|pl| &pl.uri))
                    {
                        self.popup = None;
                    }
                    p.prefs.playlists.clear()
                }
                for pl in lists.iter().filter(|pl| crate::dj::is_dj(&pl.uri)) {
                    p.catalog.add(Item {
                        kind: Kind::Dj,
                        uri: pl.uri.clone(),
                        name: pl.title.clone(),
                        subtitle: pl.owner.clone(),
                        image: pl.image.clone(),
                        art: 0,
                    });
                }
                p.prefs.playlists.extend(lists);
                self.dirty = true;
                if let Some(source) = context_page(p, &l.status.context, l.metadata_ready) {
                    p.source = source;
                }
            }
            Reply::Recent {
                before,
                tracks,
                next,
            } => {
                if before.is_some() && (!l.loading_recent || before != l.recent_before) {
                    return;
                }
                l.recent_before = next;
                l.recent_failed = false;
                let offset = if before.is_some() { p.recent.len() } else { 0 };
                self.reply(
                    Reply::Tracks(Collection::Recent, offset, tracks, vec![], true),
                    cx,
                );
            }
            Reply::Tracks(collection, offset, tracks, mut credits, done) => {
                if credits.len() != tracks.len() {
                    credits.clear();
                }
                let ids: Vec<_> = tracks
                    .into_iter()
                    .map(|mut t| {
                        // The playlist occurrence already has this date. Don't
                        // overwrite the date the track was saved to Liked Songs.
                        if !credits.is_empty() {
                            t.date.clear();
                        }
                        if collection == Collection::Recent && offset != 0 {
                            l.intern_recent(p, t)
                        } else {
                            l.intern(p, t)
                        }
                    })
                    .collect();
                let (target, view) = match collection {
                    Collection::Liked => (&mut p.prefs.liked, Page::Liked),
                    Collection::Recent => {
                        l.loading_recent = !done;
                        (&mut p.recent, Page::Recent)
                    }
                    Collection::List(id) => {
                        let Some(i) = p
                            .prefs
                            .playlists
                            .iter()
                            .position(|pl| pl.uri.ends_with(&id))
                        else {
                            return;
                        };
                        if done && l.loading_list.as_ref() == Some(&id) {
                            l.loading_list = None
                        }
                        let list = &mut p.prefs.playlists[i];
                        if list.owner_id == "spotify" {
                            // The Web API lacks the Blend attribution data.
                            for entry in &mut credits {
                                entry.people.clear();
                            }
                        }
                        list.credits
                            .append(if offset == 0 { 0 } else { list.tracks.len() }, credits);
                        (&mut list.tracks, Page::List(i))
                    }
                    Collection::Library => return,
                };
                if offset == 0 {
                    target.clear()
                }
                target.extend(ids.iter().copied());
                if view == Page::Liked {
                    if offset == 0 {
                        self.likes.clear();
                        self.likes.extend(p.catalog.saved_episodes());
                    }
                    self.likes.extend(ids.iter().copied());
                    l.loading_liked = !done;
                    if done
                        && let Some(n) = l.pending_liked.take()
                        && (l.status.logged_in || l.devices.remote.is_some())
                    {
                        let uris = p.playable_uris(p.prefs.liked.iter().skip(n));
                        if !uris.is_empty() {
                            l.play_on_device(Page::Liked, json!({"uris":uris}));
                        }
                    }
                }
                if self.page == view
                    && !self.filter_open
                    && self.sort == model::Sort::Custom
                    && !self.desc
                    && l.smart.order(p, view).is_none()
                    && !self.dirty
                {
                    self.credit_positions.clear();
                    if offset == 0 {
                        self.rows.clear();
                        self.total_ms = 0
                    }
                    self.total_ms += ids.iter().map(|i| p.tracks[*i].duration_ms()).sum::<u64>();
                    self.rows.extend(ids)
                } else if self.page == view
                    || self.page == Page::Search
                    || self.page == Page::Home && view == Page::Recent
                    || p.prefs.settings.column_navigation && self.back.last() == Some(&view)
                {
                    self.dirty = true
                }
            }
            Reply::Results(q, batch) => {
                self.find.apply(q, *batch, l, p);
                if self.page == Page::Search
                    || p.prefs.settings.column_navigation && self.back.last() == Some(&Page::Search)
                {
                    self.dirty = true;
                }
            }
            Reply::Liked(uri, on) => {
                if let Some(&id) = l.index.get(&uri) {
                    let saved = if uri.starts_with("spotify:episode:") {
                        let n = p.catalog.episode_collection();
                        &mut p.catalog.entries[n].data.ids
                    } else {
                        &mut p.prefs.liked
                    };
                    saved.retain(|&i| i != id);
                    if on {
                        saved.insert(0, id)
                    }
                    self.dirty = true;
                }
            }
            Reply::AddFailed(msg) => {
                l.adding = false;
                self.message(msg);
            }
            Reply::Added {
                created,
                id,
                added,
                total,
                skipped,
            } => {
                l.adding = false;
                if let Some(mut list) = created {
                    list.owner_id.clone_from(&l.user_id);
                    self.reply(Reply::Edited(list), cx);
                } else {
                    p.catalog.profile = Default::default();
                    p.catalog.profile_info = None;
                    if let Some(i) = p
                        .prefs
                        .playlists
                        .iter()
                        .position(|pl| pl.uri.ends_with(&id))
                        && (self.page == Page::List(i) || !p.prefs.playlists[i].tracks.is_empty())
                    {
                        l.request(Request::Load(Collection::List(id), 0));
                    }
                }
                let mut message = if added < total {
                    tr::partial_update(added, total)
                } else if total == 0 {
                    tr::created_empty().into()
                } else {
                    tr::added_count(added)
                };
                if skipped > 0 {
                    message.push_str(&tr::skipped(skipped));
                }
                self.message(&message);
            }
            Reply::Edited(list) => {
                p.catalog.profile = Default::default();
                p.catalog.profile_info = None;
                self.dirty = true;
                if let Some(pl) = p.prefs.playlists.iter_mut().find(|pl| pl.uri == list.uri) {
                    pl.title = list.title
                } else {
                    let i = p.prefs.playlists.len();
                    p.prefs.playlists.push(list);
                    self.go(Page::List(i), cx)
                }
            }
            Reply::AlreadyAdded(list, uri) => {
                if let Some(pl) = p
                    .prefs
                    .playlists
                    .iter_mut()
                    .find(|pl| pl.uri.ends_with(&list))
                    && let Some(&id) = l.index.get(&uri)
                    && !pl.tracks.contains(&id)
                {
                    pl.tracks.push(id);
                    self.dirty = true;
                }
                self.message(tr::already_added());
            }
            Reply::Changed(list, uri, add) => {
                if let Some(pl) = p
                    .prefs
                    .playlists
                    .iter_mut()
                    .find(|pl| pl.uri.ends_with(&list))
                    && let Some(&id) = l.index.get(&uri)
                {
                    if add {
                        let user = playlist::credits::User::new(&l.user_id, &l.profile, &l.avatar);
                        pl.credits
                            .append(pl.tracks.len(), vec![playlist::credits::added_by(user)]);
                        pl.tracks.push(id)
                    } else {
                        pl.remove(id)
                    }
                    self.dirty = true;
                    self.message(tr::updated())
                }
            }
            Reply::Resolved(uri, track) => {
                if let Some((id, dest)) = self.pending_link
                    && p.tracks.get(id).is_some_and(|t| t.uri == uri)
                {
                    self.pending_link = None;
                    if let Some(mut track) = track {
                        track.uri = uri;
                        l.intern(p, track);
                        self.visit(id, dest, false, cx)
                    } else {
                        self.message(tr::track_failed())
                    }
                } else if uri == p.track().uri
                    && uri.starts_with("spotify:episode:")
                    && let Some(track) = track.filter(|t| t.uri == uri)
                {
                    l.intern(p, track);
                }
            }
            Reply::MusicVideo(uri, available) => {
                if let Some(slot) = l.music_videos.get_mut(&uri) {
                    *slot = available;
                }
            }
            Reply::Artist(uri, card) => {
                if uri == p.track().uri {
                    l.card = Some(card);
                    l.artist_loading = false;
                }
            }
            Reply::Smart(key, tracks) => {
                if let Some(msg) = l.accept_mix(p, key, tracks) {
                    self.message(msg);
                }
                self.selected = None;
                self.dirty = true;
            }
            Reply::Audio(key, result) => {
                if self.audio.pending == Some(key) {
                    self.audio.pending = None;
                    match result {
                        Ok(settings) => {
                            if !self.audio.confirm(settings) {
                                self.audio.error = Some(tr::save_failed());
                            }
                        }
                        Err(error) => self.audio.error = Some(error),
                    }
                }
            }
            Reply::DjIdeas(key, menu) => {
                let r = &mut l.requests;
                if let Some((pending, refresh)) = r.loading
                    && pending == key
                {
                    r.loading = None;
                    if refresh {
                        r.checked = Some(std::time::Instant::now());
                        r.host = menu.host;
                    }
                    r.ideas = if menu.ideas.is_empty() && r.host.as_deref() == Some("DJ X") {
                        dj::default_ideas()
                    } else {
                        menu.ideas
                    };
                }
            }
            Reply::DjSent(key, result) => {
                if !matches!(l.requests.state, dj::State::Sending(active) if active == key) {
                    return;
                }
                l.requests.submitted(result);
                if let Err(error) = result {
                    self.restore_dj_prompt(cx);
                    if !matches!(self.popup, Some(Popup::Dj(_))) {
                        self.message(error.message());
                    }
                } else {
                    l.requests.restore = None;
                }
            }
            Reply::DjJumped(accepted) => {
                l.dj_jumping = false;
                if !accepted && l.dj_active() {
                    self.message(tr::theme_failed())
                }
            }
            Reply::Playing(page) => {
                if p.dj_uri(page).is_some() {
                    // The Connect command acknowledgement can arrive before or
                    // after Soloist actually enters the DJ context.
                    if l.dj_pending.is_some() {
                        l.dj_pending = Some(DjStart::Accepted(
                            std::time::Instant::now() + Duration::from_secs(20),
                        ));
                    }
                    p.upcoming.clear();
                    self.queue = false;
                    self.queue_selection = None;
                } else {
                    p.source = page;
                    l.dj_pending = None;
                    if l.dj_active() {
                        l.status.context.clear();
                    }
                    l.socket(command("get_queue"));
                }
            }
            Reply::PlaybackError(msg) => {
                if matches!(l.requests.state, dj::State::Starting(_)) {
                    l.requests.state = dj::State::Error(msg);
                }
                if l.dj_pending.is_some() && !crate::dj::is_dj(&l.status.context) {
                    l.socket(command("get_queue"));
                }
                l.dj_pending = None;
                self.restore_dj_prompt(cx);
                self.message(msg)
            }
            Reply::EpisodeDetails(serial, data) => self.received_episode(serial, data, cx),
            Reply::Lyrics(uri, words) => {
                if uri == p.track().uri
                    && !(p.prefs.settings.disable_lrclib
                        && matches!(&words,Ok(Some(w)) if w.provider=="LRCLIB"))
                {
                    l.lyric_error = words.as_ref().err().copied();
                    l.words = words.ok().flatten();
                    self.lyric_motion.reset_lines();
                    l.loading = false;
                }
            }
        }
    }
    // Transport commands are also used by MPRIS, without focusing the window
    // or dismissing an open menu as a click on a player button would.
    pub(crate) fn playing_or_buffering(&self) -> bool {
        self.player.playing
            || self
                .live
                .as_ref()
                .is_some_and(|l| l.status.buffering.is_some())
    }

    pub(crate) fn set_playing(&mut self, play: bool) {
        if play {
            self.last_seek.resume();
        }
        let p = &mut self.player;
        let Some(l) = &mut self.live else {
            p.playing = play;
            return;
        };
        l.pending_liked = None;
        if play && l.resume_mix(p, p.source) {
            return;
        }
        if !l.control(if play { Action::Resume } else { Action::Pause }) {
            if !l.status.active {
                l.socket(command("activate"));
            }
            l.socket(command(if play { "play" } else { "pause" }));
        }
    }

    pub(crate) fn skip(&mut self, forward: bool) {
        self.last_seek.resume();
        if let Some(l) = &mut self.live {
            l.pending_liked = None;
            l.podcasts.cancel_pending();
            if forward || self.player.position <= 3 {
                l.podcasts.video = None;
            }
            if !forward && self.player.position > 3 {
                self.seek(0);
            } else if !l.control(if forward {
                Action::Next
            } else {
                Action::Previous
            }) {
                l.socket(command(if forward { "skip_next" } else { "skip_prev" }));
            }
        } else if forward {
            self.player.advance(false);
        } else {
            self.player.back();
        }
    }

    pub(crate) fn set_repeat(&mut self, mode: Repeat) {
        if let Some(l) = &self.live {
            if !l.control(Action::Repeat(mode)) {
                for msg in soloist::repeat(mode) {
                    l.socket(msg);
                }
            }
        } else {
            self.player.repeat = mode;
        }
    }

    pub(crate) fn set_shuffle(&mut self, enabled: bool) {
        if let Some(l) = &mut self.live {
            if !enabled && l.clear_mix(&self.player) {
                self.dirty = true;
                self.selected = None;
                // Rebuilding a playing queue already turns off device shuffle.
                if self.player.playing {
                    return;
                }
            }
            if self.player.shuffle != enabled && !l.control(Action::Shuffle(enabled)) {
                l.socket(with("set_shuffle", "enabled", enabled));
            }
        } else if self.player.shuffle != enabled {
            self.player.toggle_shuffle();
        }
    }

    pub fn seek(&mut self, target: u32) {
        self.seek_ms(u64::from(target) * 1000)
    }
    pub fn seek_ms(&mut self, ms: u64) {
        let ms = ms.min(self.player.track().duration_ms());
        if let Some(l) = &mut self.live {
            if l.devices.pending.is_some() || self.player.track().uri.is_empty() {
                return;
            }
            if !l.control(Action::Seek(ms)) && !l.socket(with("seek", "position_ms", ms)) {
                return;
            }
            if l.status.buffering.is_some() {
                l.status.buffering = Some(std::time::Instant::now());
                l.status.stalled = false;
            }
            let rate = l.status.rate();
            l.status.clock = Some((std::time::Instant::now(), ms as f64 / 1000., rate));
        }
        if let Some(video) = &self.episode_video {
            video.seek(ms, self.player.playing);
        }
        self.last_seek.record();
        self.player.position = (ms / 1000) as u32
    }
    pub fn volume(&mut self, value: f32) {
        if self
            .live
            .as_ref()
            .is_some_and(|l| l.devices.pending.is_some())
        {
            return;
        }
        if let Some(l) = &self.live
            && !l.control(Action::Volume((value * 100.).round() as u8))
            && !l.socket(with("set_volume", "volume", (value * 100.).round() as u32))
        {
            return;
        }
        self.player.volume = value
    }
    pub fn live_command(&mut self, cmd: Command, w: &mut Window, cx: &mut Context<Self>) -> bool {
        use Command::*;
        let l = self.live.as_mut().unwrap();
        let p = &mut self.player;
        if matches!(
            cmd,
            CloseDevices | Artist | Lyrics | SideLyrics | Queue | Large | Fullscreen
        ) {
            l.devices.panel_open = false;
        }
        if l.devices.pending.is_some()
            && matches!(
                cmd,
                Toggle
                    | Next
                    | Prev
                    | Start
                    | Choose(_)
                    | PlayFrom(..)
                    | PlaySingle(_)
                    | Mute
                    | QueueJump(_)
                    | QueueAdd(_)
                    | Shuffle
                    | ListShuffle
                    | Repeat
                    | DjJump
            )
        {
            self.message(tr::switching_device());
            return true;
        }
        if (l.dj_speaking() && matches!(cmd, Toggle | Prev | Next | DjJump))
            || (l.dj_active() && matches!(cmd, Shuffle | ListShuffle))
        {
            return true;
        }
        if matches!(cmd, Transfer(_) | Logout | Reauthorize | QueueJump(_)) {
            l.podcasts.video = None;
            l.podcasts.cancel_pending();
        }
        let engine = |c| {
            let _ = l.link.engine.send(c);
        };
        let uri = |i: Id| p.tracks[i].uri.clone();
        let remote = l.devices.remote.is_some();
        let auth = l.status.logged_in || remote;
        if matches!(
            cmd,
            Toggle
                | Start
                | PlaySingle(_)
                | Choose(_)
                | PlayFrom(..)
                | QueueJump(_)
                | Next
                | Prev
                | Logout
                | Reauthorize
        ) {
            l.pending_liked = None;
            l.podcasts.cancel_pending();
        }
        let shuffle_page = if matches!(cmd, ListShuffle) {
            self.page
        } else {
            p.source
        };
        let send = |name: &str| l.socket(command(name));
        match cmd {
            RetrySession => {
                if l.issue.is_some() && !l.busy && !l.retrying {
                    self.web.error = None;
                    l.retrying = true;
                    l.request(Request::RetrySession);
                }
            }
            CancelLogin => {
                if let Some(cancel) = l.cancel.take() {
                    let _ = cancel.send(());
                } else if self.web.stage == Setup::Restoring {
                    l.request(Request::CancelRestore);
                    l.retrying = false;
                    l.issue = None;
                    self.web.error = None;
                    self.web.stage = Setup::Account;
                }
            }
            FinishSetup => {
                if self.web.stage != Setup::Connections
                    || !l.metadata_ready
                    || l.busy
                    || l.profile.is_empty()
                    || self.web.key_pending
                {
                    return true;
                }
                if !l.status.connected && !self.web.soloist.read(cx).content.trim().is_empty() {
                    self.web.key_error = Some(tr::key_pending());
                    return true;
                }
                self.web.soloist.update(cx, |field, _| field.reset());
                self.web.key_error = None;
                self.web.error = None;
                self.notice = None;
                self.web.stage = Setup::Player;
                self.change(Page::Home, cx);
                // The account worker and Soloist belong to the view. Hand the
                // same view to the player window without reconnecting either.
                let view = cx.entity();
                let focus = self.focus.clone();
                w.defer(cx, move |old, cx| {
                    let options = window_options(cx, old.viewport_size());
                    // The visualizer's audio receiver belongs to PlayerWindow.
                    // Carry the entire root into the new window so closing
                    // setup cannot silently disconnect its PipeWire monitor.
                    let root = old.root::<ui::PlayerWindow>().flatten();
                    if cx
                        .open_window(options, move |new, cx| {
                            view.update(cx, |_, cx| display::follow(new, cx));
                            focus.focus(new);
                            root.unwrap_or_else(|| cx.new(|_| ui::PlayerWindow::new(view, None)))
                        })
                        .is_ok()
                    {
                        old.remove_window();
                    }
                });
            }
            SetupKey if self.web.stage == Setup::Connections => {
                let key = self.web.soloist.read(cx).content.trim().to_owned();
                if self.web.key_pending
                    || std::env::var_os("SPOTVORENY_SOLOIST_ADDR").is_some()
                    || l.status.connected
                {
                    return true;
                }
                if !engine::valid_key(&key) {
                    self.web.key_error = Some(tr::key_error());
                } else if l.link.engine.send(Control::Key(key)).is_err() {
                    self.web.key_error = Some(tr::soloist_unavailable());
                } else {
                    self.web.key_pending = true;
                    self.web.key_error = None;
                    self.web.soloist.update(cx, |field, _| field.reset());
                }
            }
            Reauthorize | LinkSession => {
                self.web.error = None;
                if l.busy {
                    if let Some(cancel) = l.cancel.take() {
                        let _ = cancel.send(());
                    }
                } else {
                    let (tx, rx) = tokio::sync::oneshot::channel();
                    l.busy = true;
                    l.cancel = Some(tx);
                    l.request(if matches!(cmd, LinkSession) {
                        Request::Session(rx)
                    } else {
                        Request::Reauthorize(rx)
                    })
                }
            }
            RetryLyrics => l.reset_lyrics(),
            WebDashboard => cx.open_url("https://developer.spotify.com/dashboard"),
            CopyRedirect => {
                let uri = self.web.redirect.read(cx).content.trim().to_owned();
                self.copy_link(uri, tr::redirect_copied(), cx);
            }
            Authorize if self.web.stage == Setup::Account => {
                if l.busy {
                    return true;
                }
                match auth::Login::new(
                    &self.web.id.read(cx).content,
                    &self.web.secret.read(cx).content,
                    &self.web.redirect.read(cx).content,
                ) {
                    Ok(login) => {
                        self.web.clear_secret(cx);
                        self.web.error = None;
                        l.login(login)
                    }
                    Err(message) => {
                        self.web.error = Some(message);
                    }
                }
            }
            Logout => {
                if let Some(cancel) = l.cancel.take() {
                    let _ = cancel.send(());
                }
                l.busy = true;
                l.request(Request::Logout)
            }
            Dashboard => cx.open_url("https://developer.spotify.com/dashboard/soloist"),
            PasteKey => {
                if let Some(key) = cx.read_from_clipboard().and_then(|i| i.text()) {
                    engine(Control::Key(key));
                    self.message(tr::configuring())
                } else {
                    self.message(tr::copy_key())
                }
            }
            Update => {
                engine(Control::Update);
                self.message(tr::checking())
            }
            Restart => engine(Control::Restart),
            Open(Popup::Device) => self.open_devices(),
            Transfer(index) => l.transfer(index),
            Jam(control) => self.jam_control(control, cx),
            OpenArtist => {
                if let Some(card) = &l.card
                    && account::valid(&card.id)
                    && !catalog::various_artists(&card.id, &card.name)
                {
                    let id = p.current;
                    p.tracks[id].artist_id = card.id.clone();
                    self.visit(id, Destination::Artist(0), true, cx)
                }
            }
            OpenTrack(id) => {
                let uri = uri(id);
                if let Some(id) = account::track_id(&uri) {
                    cx.open_url(&format!("https://open.spotify.com/track/{id}"))
                } else if let Some(id) = uri
                    .strip_prefix("spotify:episode:")
                    .filter(|s| account::valid(s))
                {
                    cx.open_url(&format!("https://open.spotify.com/episode/{id}"))
                }
            }
            Artist | Lyrics | SideLyrics => {
                self.large = false;
                self.queue = false;
                match cmd {
                    Lyrics => l.full_lyrics ^= true,
                    SideLyrics => {
                        l.full_lyrics = false;
                        l.side_lyrics = !l.side_lyrics && !p.prefs.settings.disable_now_playing;
                    }
                    _ => {
                        l.full_lyrics = false;
                        l.side_lyrics = false;
                        self.motion[Pane::Now as usize].reset();
                    }
                }
                self.lyric_motion.reset_lines();
                l.last_line = None;
            }
            Open(Popup::Edit(_) | Popup::Saved(_) | Popup::New(_))
            | ApplySaved
            | Like(_)
            | Remove(_)
            | AddTo(_, _)
            | Submit
                if l.profile.is_empty() =>
            {
                self.go(Page::Settings, cx)
            }
            Like(i) => l.request(Request::Like(
                Box::new(p.tracks[i].clone()),
                !self.likes.contains(&i),
            )),
            Remove(i) => {
                if let Page::List(index) = self.page {
                    l.request(Request::Change(l.list_id(p, index), uri(i), false))
                }
            }
            Toggle | Start | PlaySingle(_) | Choose(_) | PlayFrom(..) | Next | Prev
            | QueueJump(_) | QueueAdd(_) | Mute | Shuffle | ListShuffle | Repeat
                if !auth =>
            {
                self.open_devices()
            }
            DjJump => {
                if l.dj_pending.is_some()
                    || l.dj_jumping
                    || l.requests.busy()
                    || !crate::dj::is_dj(&l.status.context)
                {
                    return true;
                }
                if remote {
                    self.message(tr::dj_theme_device());
                } else if !auth || !l.status.active {
                    self.open_devices()
                } else if !l.metadata_ready {
                    self.message(tr::dj_requires_session())
                } else {
                    l.dj_jumping = true;
                    l.request(Request::JumpDj(l.status.name.clone()));
                }
            }
            Queue | QueueJump(_) | QueueAdd(_) if l.dj_active() => {
                self.queue = false;
                self.queue_selection = None;
                self.message(tr::dj_no_queue())
            }
            Toggle | Start | PlaySingle(_) | Choose(_) | PlayFrom(..) | QueueJump(_) => {
                let (page, index, rows, custom) = match cmd {
                    PlayFrom(page, index) => {
                        let ids = match page {
                            Page::Liked => p.prefs.liked.as_slice(),
                            Page::Recent => p.recent.as_slice(),
                            Page::Media(n) => p.catalog.entries[n].track_ids(),
                            Page::List(i) => p.prefs.playlists[i].tracks.as_slice(),
                            _ => &[],
                        };
                        (page, index, ids, false)
                    }
                    PlaySingle(ref id) => (Page::Search, Some(0), std::slice::from_ref(id), true),
                    QueueJump(index) => (p.source, Some(index), &[][..], true),
                    _ => (
                        self.page,
                        if let Choose(i) = cmd { Some(i) } else { None },
                        self.rows.as_slice(),
                        self.filter_open || self.sort != model::Sort::Custom || self.desc,
                    ),
                };
                let mixed = l.smart.order(p, page);
                let (rows, custom) = if let Some(order) = mixed
                    && !matches!(cmd, QueueJump(_))
                {
                    (
                        if matches!(cmd, PlayFrom(..)) {
                            order
                        } else {
                            rows
                        },
                        true,
                    )
                } else {
                    (rows, custom)
                };
                let filtered;
                let (rows, custom) = if let Page::Media(n) = page
                    && !p.prefs.settings.hidden_tracks.is_empty()
                    && let Some(hidden) = p
                        .prefs
                        .settings
                        .hidden_tracks
                        .get(&format!("{}/{}", l.user_id, p.catalog.entries[n].item.uri))
                    && !hidden.is_empty()
                {
                    filtered = rows
                        .iter()
                        .copied()
                        .filter(|&id| !hidden.contains(&p.tracks[id].uri))
                        .collect::<Vec<_>>();
                    (filtered.as_slice(), true)
                } else {
                    (rows, custom)
                };
                if let PlayFrom(_, _) = cmd
                    && let Some(dj) = p.dj_uri(page).map(str::to_owned)
                {
                    self.queue = false;
                    self.queue_selection = None;
                    if l.dj_pending.is_some() {
                        return true;
                    }
                    if remote {
                        self.message(tr::dj_device());
                    } else if l.status.context == dj && l.status.active {
                        if !p.playing {
                            send("play");
                        }
                    } else if !l.metadata_ready {
                        self.open_settings(crate::ui::SettingsTab::Connections, cx);
                        self.message(tr::dj_requires_session());
                    } else {
                        p.upcoming.clear();
                        l.dj_pending = Some(DjStart::Request);
                        l.request(Request::PlayDj(page, l.status.name.clone(), dj));
                        self.notice = None;
                    }
                    return true;
                }
                if matches!(cmd, Toggle)
                    || (index.is_none()
                        && p.source == page
                        && (rows.contains(&p.current)
                            || matches!(page,Page::List(i) if p.prefs.playlists[i].uri==l.status.context)))
                {
                    self.set_playing(!self.playing_or_buffering());
                    return true;
                }
                // Keep native Spotify contexts (including their unloaded pages).
                // Only set an explicit start offset when the first row is blocked.
                let mut index = index;
                if index.is_none() && rows.first().is_some_and(|&id| p.tracks[id].unavailable()) {
                    index = rows.iter().position(|&id| !p.tracks[id].unavailable());
                    let more = match page {
                        Page::Media(n) => p.catalog.entries[n].data.next.is_some(),
                        Page::List(i) => l.loading_list.as_deref().is_some_and(|id| {
                            p.prefs.playlists[i].uri.strip_prefix("spotify:playlist:") == Some(id)
                        }),
                        Page::Liked => l.loading_liked,
                        _ => false,
                    };
                    if index.is_none() && !more {
                        self.message(tr::track_unavailable());
                        return true;
                    }
                }
                if let Page::Media(i) = page
                    && !custom
                    && index.is_none()
                    && (p.catalog.entries[i].item.kind.context()
                        || matches!(cmd, PlayFrom(..))
                            && p.catalog.entries[i].item.kind == Kind::Artist)
                {
                    if remote {
                        l.play_on_device(
                            page,
                            json!({"context_uri":p.catalog.entries[i].item.uri}),
                        );
                        return true;
                    }
                    if !l.status.active {
                        send("activate");
                    }
                    if l.socket(with("play", "uri", p.catalog.entries[i].item.uri.clone())) {
                        p.source = page
                    }
                } else if let Some(&id) = rows.get(index.unwrap_or_default())
                    && p.tracks[id].uri.starts_with("spotify:episode:")
                    && !matches!(cmd, QueueJump(_))
                {
                    if !l.play_episode(p, page, id) {
                        self.message(tr::soloist_command_failed());
                    }
                } else if let Page::List(i) = page
                    && !custom
                    && index.is_none()
                {
                    if remote {
                        l.play_on_device(page, json!({"context_uri":p.prefs.playlists[i].uri}));
                        return true;
                    }
                    if !l.status.active {
                        send("activate");
                    }
                    if l.socket(with("play", "uri", p.prefs.playlists[i].uri.clone())) {
                        p.source = page
                    }
                } else if l.profile.is_empty() {
                    self.go(Page::Settings, cx)
                } else if page == Page::Liked && !custom && l.loading_liked {
                    // Starting during pagination must not truncate playback to the first 50 songs.
                    l.pending_liked = Some(index.unwrap_or_default());
                    self.message(tr::loading_likes());
                } else {
                    let n = index.unwrap_or_default();
                    let body = if matches!(cmd, QueueJump(_)) {
                        json!({"uris":p.playable_uris(p.upcoming.iter().skip(n))})
                    } else if let Page::Media(i) = page
                        && !custom
                        && p.catalog.entries[i].item.kind.context()
                        && let Some(&id) = rows.get(n)
                    {
                        json!({"context_uri":p.catalog.entries[i].item.uri,"offset":{"uri":uri(id)}})
                    } else if let Page::List(i) = page
                        && !custom
                        && let Some(&id) = rows.get(n)
                    {
                        json!({"context_uri":p.prefs.playlists[i].uri,"offset":{"uri":uri(id)}})
                    } else {
                        json!({"uris":p.playable_uris(rows.iter().skip(n))})
                    };
                    if body["uris"].as_array().is_some_and(Vec::is_empty) {
                        self.message(tr::no_tracks())
                    } else {
                        if mixed.is_some() {
                            l.unshuffle_device(p);
                        }
                        l.play_on_device(page, body)
                    }
                }
            }
            Next | Prev => self.skip(matches!(cmd, Next)),
            ListShuffle | Shuffle if l.owned(p, shuffle_page) => {
                let include = !self
                    .audio
                    .saved
                    .fields
                    .contains(&playback::Setting::SmartShuffle(false));
                if let Some(msg) = l.toggle_mix(p, shuffle_page, include) {
                    self.message(msg);
                }
                self.dirty = true;
                self.selected = None;
            }
            ListShuffle | Shuffle => self.set_shuffle(!self.player.shuffle),
            QueueAdd(i) if remote => {
                l.control(Action::Queue(uri(i)));
            }
            Repeat => {
                use model::Repeat::*;
                let next = match p.repeat {
                    Off => All,
                    All => One,
                    One => Off,
                };
                self.set_repeat(next);
            }
            Mute => {
                let v = if p.volume > 0. {
                    p.last_volume = p.volume;
                    0.
                } else {
                    p.last_volume
                };
                self.volume(v)
            }
            QueueAdd(i) => {
                if !l.socket(with("add_to_queue", "uri", uri(i))) {
                    self.message(tr::add_failed())
                }
            }
            AppendList | QueueRemove(_) | Connect(_) => self.message(tr::unsupported()),
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Live, Page, Pane, Player, Repeat, Reply, Request, Spot, Track, account, command, soloist,
    };
    use gpui::{
        Modifiers, ScrollDelta, ScrollWheelEvent, TestAppContext, VisualTestContext, point, px,
        size,
    };
    use serde_json::Value;
    use serde_json::json;
    mod availability;
    mod jams;
    mod podcasts;
    mod saved_podcasts;

    fn mock() -> (Live, flume::Receiver<Value>, flume::Receiver<Request>) {
        let (engine, _) = flume::unbounded();
        let (socket, commands) = flume::unbounded();
        let (api, jobs) = flume::unbounded();
        (
            Live::new(soloist::Link { engine, socket }, api),
            commands,
            jobs,
        )
    }
    const URI: &str = "spotify:track:6rqhFgbbKwnb9MLmUQDhG6";
    #[gpui::test]
    fn web_playlist_resolves_distinct_contributors_only_after_the_second_arrives(
        cx: &mut TestAppContext,
    ) {
        use crate::playlist::credits::{User, web};
        let (mut l, _, jobs) = mock();
        l.metadata_ready = true;
        l.user_id = "me".into();
        l.profile = "Local".into();
        let key = "1234567890123456789012";
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut p = Player::demo();
            p.prefs.playlists[0].uri = format!("spotify:playlist:{key}");
            p.prefs.playlists[0].tracks.clear();
            p.prefs.playlists[0].owner_id = "me".into();
            let saved = l.intern(
                &mut p,
                Track {
                    uri: URI.into(),
                    title: "Song".into(),
                    date: "2024-06-08".into(),
                    ..Default::default()
                },
            );
            p.prefs.liked = vec![saved];
            let mut s = Spot::new(w, cx, p);
            s.live = Some(l);
            s
        });
        cx.simulate_resize(size(px(1740.), px(860.)));
        cx.run_until_parked();
        let page = |offset, author: &str| {
            let input = json!({"added_by":{"id":author},"added_at":"2025-01-02T00:00:00Z",
                "item":{"name":"Song","uri":URI,"duration_ms":100000}});
            Reply::Tracks(
                account::Collection::List(key.into()),
                offset,
                vec![account::track(&input).unwrap(); 2],
                vec![web(&input); 2],
                offset > 0,
            )
        };
        spot.update(cx, |s, cx| {
            s.reply(page(0, "me"), cx);
            cx.notify()
        });
        cx.run_until_parked();
        assert!(
            jobs.try_iter()
                .all(|job| !matches!(job, Request::Contributors(_)))
        );
        assert!(cx.debug_bounds("column-AddedBy").is_none());
        spot.update(cx, |s, cx| {
            s.reply(page(2, "guest"), cx);
            cx.notify()
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("column-AddedBy").is_some());
        let requests = jobs
            .try_iter()
            .filter_map(|job| match job {
                Request::Contributors(ids) => Some(ids),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(requests, [["guest"]]);
        spot.update(cx, |s, cx| {
            s.reply(
                Reply::Contributors(vec![User::new("guest", "Guest name", "").unwrap()]),
                cx,
            );
            cx.notify()
        });
        cx.run_until_parked();
        spot.read_with(cx, |s, _| {
            let (ids, credits) = s.player.credits(s.page).unwrap();
            assert_eq!(ids.len(), 4);
            assert!(ids.iter().all(|&id| id == ids[0]));
            assert_eq!(s.player.tracks[ids[0]].date, "2024-06-08");
            let guest = &credits.get(2).unwrap().people[0].user;
            assert_eq!(s.contributor(guest).0, "Guest name");
            assert!(s.player.credits(Page::Liked).is_none());
        });
        assert!(
            jobs.try_iter()
                .all(|job| !matches!(job, Request::Contributors(_)))
        );
        spot.update(cx, |s, cx| {
            s.reply(page(0, "me"), cx);
            cx.notify()
        });
        cx.run_until_parked();
        assert!(!spot.read_with(cx, |s, _| s.has_contributors()));
    }

    #[test]
    fn partial_updates_preserve_the_explicit_label_until_a_new_rating_arrives() {
        let (mut live, _, _) = mock();
        let mut player = Player::empty();
        for (rating, expected) in [(Some(true), true), (None, true), (Some(false), false)] {
            let t = account::track(&json!({"uri": URI, "name":"Song", "explicit":rating})).unwrap();
            let id = live.intern(&mut player, t);
            assert_eq!(player.tracks[id].explicit, Some(expected));
        }
    }

    #[gpui::test]
    fn durations_are_summed_before_rounding_across_library_pages(cx: &mut TestAppContext) {
        let (live, _, _) = mock();
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            s.live = Some(live);
            s.page = Page::Liked;
            s
        });
        cx.run_until_parked();
        spot.update(cx, |s, cx| {
            for (offset, ms) in [120_600, 150_700].into_iter().enumerate() {
                let t = Track {
                    uri: format!("spotify:track:{offset:022}"),
                    title: "Song".into(),
                    ..Track::with_duration_ms(ms)
                };
                s.reply(
                    Reply::Tracks(
                        account::Collection::Liked,
                        offset,
                        vec![t],
                        vec![],
                        offset == 1,
                    ),
                    cx,
                );
            }
            assert_eq!(s.total_ms, 271_300);
            s.dirty = true;
            s.refresh(cx);
            assert_eq!(s.total_ms, 271_300);
        });
    }

    fn snapshot() -> Value {
        json!({"type":"playback_state","status":"playing","is_active":true,"volume":65,"options":{"shuffle":true,"repeat":"context"},
            "item":{"uri":URI,"decorations":{"identity":{"name":"Music"},"playback":{"duration_ms":216300},
            "creators":[{"entity":{"uri":"spotify:artist:0TnOYISbd1XYRBk9myaseg","decorations":{"identity":{"name":"Someone"}}}}]}},
            "position":{"position_ms":23000,"speed":1.0}})
    }

    #[gpui::test]
    fn transport_resumes_inactive_soloist_and_routes_remote_controls(cx: &mut TestAppContext) {
        use crate::connect::{Action, Job, Output};

        let (mut l, commands, jobs) = mock();
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            s.page = Page::Home;
            l.frame(
                json!({"type":"auth_state", "logged_in":true}),
                &mut s.player,
            );
            l.frame(snapshot(), &mut s.player);
            l.frame(
                json!({"type":"playback_changed","status":"paused","is_active":false}),
                &mut s.player,
            );
            s.live = Some(l);
            s
        });
        spot.update(cx, |s, _| {
            assert!(!s.playing_or_buffering());
            s.set_playing(true);
            assert_eq!(commands.try_recv().unwrap(), command("activate"));
            assert_eq!(commands.try_recv().unwrap(), command("play"));
            s.seek_ms(216_150);
            assert_eq!(
                commands.try_recv().unwrap(),
                soloist::with("seek", "position_ms", 216_150)
            );
            let l = s.live.as_mut().unwrap();
            l.devices.remote = Some(Output::parse(&json!({"id":"phone","is_active":true})));
            l.status.logged_in = false;
            s.set_playing(true);
            s.set_playing(false);
            s.skip(true);
            s.seek_ms(13_255);
            for expected in ["resume", "pause", "next", "seek"] {
                let Request::Connect(Job::Control(id, action)) = jobs.try_recv().unwrap() else {
                    panic!("expected a device control request");
                };
                assert_eq!(id, "phone");
                assert!(matches!(
                    (expected, action),
                    ("resume", Action::Resume)
                        | ("pause", Action::Pause)
                        | ("next", Action::Next)
                        | ("seek", Action::Seek(13_255))
                ));
            }
            assert!(commands.is_empty() && jobs.is_empty());
        });
    }
    #[gpui::test]
    fn horizontal_shelf_prefetches_once_preserving_offsets(cx: &mut TestAppContext) {
        use crate::{Target, catalog::Batch};
        let (mut live, _, jobs) = mock();
        live.metadata_ready = true;
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut p = Player::demo();
            p.prefs.settings.instant_scroll = true;
            p.prefs.settings.disable_now_playing = true;
            let mut s = Spot::new(w, cx, p);
            s.live = Some(live);
            s.back.push(Page::Liked);
            s.forward.push(Page::Settings);
            s.page = Page::Home;
            s
        });
        cx.simulate_resize(size(px(1120.), px(900.)));
        cx.run_until_parked();
        let id =
            crate::catalog::SectionId::parse("spotify:section:1111111111111111111111").unwrap();
        spot.update(cx, |s, cx| {
            let first = &mut s.player.catalog.sections[0].1;
            first.next = Some(10);
            first.section_id = Some(id);
            cx.notify();
        });
        cx.run_until_parked();
        let pos = cx.debug_bounds("strip-10").unwrap().center();
        let scroll = |cx: &mut VisualTestContext, x: f32, y: f32, shift| {
            cx.simulate_event(ScrollWheelEvent {
                position: pos,
                delta: ScrollDelta::Pixels(point(px(x), px(y))),
                modifiers: Modifiers {
                    shift,
                    ..Default::default()
                },
                ..Default::default()
            });
            cx.run_until_parked();
        };
        let left = cx.debug_bounds("card-10-0").unwrap().left();
        scroll(cx, -120., 1., false);
        assert_eq!(
            cx.debug_bounds("card-10-0").unwrap().left(),
            left - px(120.)
        );
        scroll(cx, 0., 40., true);
        assert_eq!(cx.debug_bounds("card-10-0").unwrap().left(), left - px(80.));
        assert!(jobs.is_empty());
        scroll(cx, -2000., 0., false);
        scroll(cx, -2000., 0., false);
        let target = Target::Section(0, id, crate::i18n::current());
        assert!(matches!(jobs.try_recv(), Ok(Request::Discover(t,10,None)) if t==target));
        assert!(jobs.is_empty());
        let offset = spot.read_with(cx, |s, _| {
            assert_eq!(s.page, Page::Home);
            assert_eq!(s.motion[0].y, 0.);
            let c = &s.player.catalog;
            assert!(
                c.sections[1]
                    .1
                    .strip
                    .get()
                    .is_none_or(|m| m.borrow().y == 0.)
            );
            c.sections[0].1.strip.get().unwrap().borrow().y
        });
        spot.update(cx, |s, cx| {
            let c = &s.player.catalog;
            let items = c.sections[1]
                .1
                .ids
                .iter()
                .map(|&i| c.entries[i].item.clone())
                .collect();
            s.reply(
                Reply::Discover(
                    target,
                    10,
                    Ok(Batch {
                        items,
                        ..Default::default()
                    }),
                ),
                cx,
            );
            cx.notify();
        });
        cx.run_until_parked();
        spot.read_with(cx, |s, _| {
            let c = &s.player.catalog;
            assert_eq!(c.sections[0].1.strip.get().unwrap().borrow().y, offset);
            assert_eq!(c.sections[0].1.ids.len(), c.sections[1].1.ids.len() * 2);
        });
        let arrow = cx.debug_bounds("shelf-right-10").unwrap().center();
        cx.simulate_click(arrow, Modifiers::default());
        cx.run_until_parked();
        assert!(spot.read_with(cx, |s, _| {
            s.player.catalog.sections[0]
                .1
                .strip
                .get()
                .unwrap()
                .borrow()
                .y
                > offset
        }));
        scroll(cx, 0., -88., false);
        assert_eq!(spot.read_with(cx, |s, _| s.motion[0].y), 88.);
        assert!(jobs.is_empty());
    }
    #[gpui::test]
    fn show_all_home_replaces_the_preview_and_follows_the_section(cx: &mut TestAppContext) {
        use crate::{
            Target,
            catalog::{Batch, HomeSection, Item, Kind, SectionId},
        };
        let id = SectionId::parse("spotify:section:1111111111111111111111").unwrap();
        let lang = crate::i18n::current();
        let target = Target::Section(0, id, lang);
        let cards = |range: std::ops::Range<usize>| {
            range
                .map(|i| Item {
                    kind: Kind::Playlist,
                    uri: format!("spotify:playlist:{i:022}"),
                    name: format!("Mix {i}"),
                    subtitle: String::new(),
                    image: String::new(),
                    art: 0,
                })
                .collect::<Vec<_>>()
        };
        let (mut live, _, jobs) = mock();
        live.metadata_ready = true;
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut p = Player::demo();
            p.prefs.settings.disable_now_playing = true;
            p.catalog.apply(
                Target::Home(lang),
                0,
                Batch {
                    home: vec![HomeSection {
                        section_id: Some(id),
                        next: Some(10),
                        title: "Mixes".into(),
                        shortcuts: false,
                        cards: cards(5..15),
                    }],
                    ..Default::default()
                },
                vec![],
            );
            let mut s = Spot::new(w, cx, p);
            s.live = Some(live);
            s.page = Page::Home;
            s
        });
        cx.simulate_resize(size(px(1120.), px(820.)));
        cx.run_until_parked();
        let toggle = |cx: &mut VisualTestContext| {
            let pos = cx.debug_bounds("all-shelf-10").unwrap().center();
            cx.simulate_click(pos, Modifiers::default());
            cx.run_until_parked();
        };
        assert!(jobs.is_empty());
        toggle(cx);
        for (offset, range, next) in [
            (0, 0..20, Some(20)),
            (20, 15..20, Some(25)),
            (25, 20..25, None),
        ] {
            assert!(
                matches!(jobs.try_recv(), Ok(Request::Discover(t, n, None)) if t == target && n == offset)
            );
            assert!(jobs.is_empty());
            if offset == 0 {
                toggle(cx); // Collapse while the first request is in flight.
            }
            spot.update(cx, |s, cx| {
                let batch = Batch {
                    items: cards(range),
                    next,
                    ..Default::default()
                };
                s.reply(Reply::Discover(target, offset, Ok(batch)), cx);
                cx.notify();
            });
            cx.run_until_parked();
            if offset == 0 {
                assert!(jobs.is_empty());
                toggle(cx);
            }
        }
        assert!(jobs.is_empty());
        spot.read_with(cx, |s, _| {
            let c = &s.player.catalog;
            let row = &c.sections[0].1;
            assert_eq!(row.next, None);
            assert_eq!(row.ids.len(), 25);
            for (i, &id) in row.ids.iter().enumerate() {
                assert_eq!(c.entries[id].item.name, format!("Mix {i}"));
            }
        });
    }

    #[gpui::test]
    fn show_all_charts_pages_past_vietnam_to_ukraine(cx: &mut TestAppContext) {
        use crate::{Target, browse, catalog::SectionId};
        let page = browse::Id::parse("spotify:page:0JQ5DAudkNjCgYMM0TZXDw").unwrap();
        let section = SectionId::parse("spotify:section:0JQ5DAzQHECxDlYNI6xD1h").unwrap();
        let lang = crate::i18n::current();
        let charts = |start: usize, end: usize| {
            (start..end)
                .map(|i| {
                    let name = match i {
                        19 => "Vietnam",
                        70 => "Ukraine",
                        73 => "Japan",
                        _ => "Chart",
                    };
                    json!({"content":{"data":{"uri":format!("spotify:playlist:{i:022}"),"name":name}}})
                })
                .collect::<Vec<_>>()
        };
        let initial = json!({"data":{"browse":{"sections":{"items":[{
            "uri":section.uri(), "data":{"title":{"transformedLabel":"Weekly charts"}},
            "sectionItems":{"totalCount":74,"items":charts(0,20)}
        }]}}}});
        let (mut live, _, jobs) = mock();
        live.metadata_ready = true;
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut p = Player::demo();
            p.prefs.settings.disable_now_playing = true;
            p.catalog.apply(
                Target::Browse(Some(page), lang),
                0,
                browse::parse(&initial, 0).unwrap(),
                vec![],
            );
            let mut s = Spot::new(w, cx, p);
            s.live = Some(live);
            s.page = Page::Browse(Some(page));
            s
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        assert!(jobs.is_empty());
        let button = cx.debug_bounds("all-shelf-10").unwrap().center();
        cx.simulate_click(button, Modifiers::default());
        cx.run_until_parked();
        let target = Target::BrowseSection(Some(page), 0, section, lang);
        for offset in [20, 40, 60] {
            assert!(
                matches!(jobs.try_recv(), Ok(Request::Discover(t, n, None)) if t == target && n == offset)
            );
            assert!(jobs.is_empty());
            let end = (offset + 20).min(74);
            let response = json!({"data":{"browseSection":{
                "__typename":"BrowseSection",
                "sectionItems":{"totalCount":74,"items":charts(offset,end),
                    "pagingInfo":{"nextOffset":(end < 74).then_some(end)}}
            }}});
            let batch = browse::parse_section(&response, offset).unwrap();
            spot.update(cx, |s, cx| {
                s.reply(Reply::Discover(target, offset, Ok(batch)), cx);
                cx.notify();
            });
            cx.run_until_parked();
            cx.simulate_keystrokes("end");
            cx.run_until_parked();
        }
        assert!(jobs.is_empty());
        spot.read_with(cx, |s, _| {
            let c = &s.player.catalog;
            let row = &c.browse[&Some(page)].rows[0].media;
            assert_eq!(row.next, None);
            assert_eq!(row.ids.len(), 74);
            assert_eq!(c.entries[row.ids[19]].item.name, "Vietnam");
            assert_eq!(c.entries[row.ids[70]].item.name, "Ukraine");
            assert_eq!(c.entries[row.ids[73]].item.name, "Japan");
        });
        assert!(cx.debug_bounds("card-10-70").is_some());
        assert!(cx.debug_bounds("card-10-73").is_some());
    }

    #[gpui::test]
    fn older_history_loads_on_scroll_and_retries_only_on_request(cx: &mut TestAppContext) {
        let (live, _, jobs) = mock();
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut p = Player::demo();
            p.prefs.settings.disable_now_playing = true;
            p.prefs.settings.instant_scroll = true;
            let mut s = Spot::new(w, cx, p);
            s.live = Some(live);
            s.page = Page::Liked;
            s
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        let response = |before, n, next| Reply::Recent {
            before,
            tracks: vec![
                Track {
                    uri: URI.into(),
                    title: "Test".into(),
                    ..Default::default()
                };
                n
            ],
            next,
        };
        spot.update(cx, |s, cx| {
            s.reply(response(None, 50, Some(100)), cx);
            cx.notify();
        });
        cx.run_until_parked();
        assert!(jobs.is_empty());
        spot.update(cx, |s, cx| {
            s.change(Page::Recent, cx);
            cx.notify();
        });
        cx.run_until_parked();
        assert!(jobs.is_empty());
        cx.simulate_keystrokes("end");
        cx.run_until_parked();
        assert!(matches!(jobs.try_recv(), Ok(Request::OlderRecent(100))));
        assert!(jobs.is_empty());
        spot.update(cx, |s, cx| {
            s.reply(
                Reply::Failure("error".into(), Some(account::Collection::Recent)),
                cx,
            );
            cx.notify();
        });
        cx.run_until_parked();
        assert!(jobs.is_empty());
        let retry = cx.debug_bounds("recent-more").unwrap().center();
        cx.simulate_click(retry, Modifiers::default());
        cx.run_until_parked();
        assert!(matches!(jobs.try_recv(), Ok(Request::OlderRecent(100))));
        spot.update(cx, |s, cx| {
            s.reply(response(Some(100), 5, None), cx);
            s.reply(response(Some(100), 5, None), cx);
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(spot.read_with(cx, |s, _| s.rows.len()), 55);
        assert!(jobs.is_empty());
    }

    #[gpui::test]
    fn restored_search_track_plays_without_repeating_the_query(cx: &mut TestAppContext) {
        use crate::search::Recent;
        cx.update(crate::input::bind);
        let (mut live, _, jobs) = mock();
        live.user_id = "listener".into();
        live.profile = "Listener".into();
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            live.frame(
                json!({"type":"auth_state","logged_in":true,"device_name":"Soloist"}),
                &mut s.player,
            );
            s.live = Some(live);
            s.page = Page::Home;
            s.reply(
                Reply::SearchHistory(vec![
                    Recent::Query("Music".into()),
                    Recent::Track(Track {
                        uri: URI.into(),
                        title: "Music".into(),
                        artist: "Someone".into(),
                        ..Default::default()
                    }),
                ]),
                cx,
            );
            s
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.simulate_keystrokes("ctrl-k enter");
        cx.run_until_parked();
        assert!(jobs.is_empty());
        cx.update(|w, cx| {
            spot.update(cx, |s, cx| {
                s.dispatch(crate::Command::RecentSearch(1, true), w, cx)
            })
        });
        let Request::SaveSearches(user, entries) = jobs.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(user, "listener");
        assert!(matches!(entries.as_slice(), [Recent::Track(t), Recent::Query(_)] if t.uri == URI));
        let Request::Play(Page::Search, _, body) = jobs.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(body, json!({"uris":[URI]}));
        assert!(jobs.is_empty());
    }

    #[gpui::test]
    fn search_debounces_and_pages_one_category(cx: &mut TestAppContext) {
        use crate::search::{Batch, Tab};
        use std::time::Duration;
        cx.update(crate::input::bind);
        let (mut live, _, jobs) = mock();
        live.profile = "test".into();
        live.metadata_ready = true;
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            s.live = Some(live);
            s.page = Page::Home;
            s
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("artist:");
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(220));
        cx.simulate_input("name");
        cx.run_until_parked();
        assert!(cx.debug_bounds("loading-search").is_some());
        cx.executor().advance_clock(Duration::from_millis(150));
        assert!(jobs.is_empty());
        cx.executor().advance_clock(Duration::from_millis(160));
        cx.run_until_parked();
        let Request::Search(query) = jobs.try_recv().unwrap() else {
            panic!()
        };
        assert!(jobs.is_empty());
        assert_eq!(query.term, "artist:name");
        let artist = json!({"name":"Artist","uri":"spotify:artist:0TnOYISbd1XYRBk9myaseg"});
        let album = json!({"name":"Album","uri":"spotify:album:0TnOYISbd1XYRBk9myaseg"});
        let page = json!({
            "best_match":{"items":[artist]},
            "artists":{"items":[artist]},
            "tracks":{"items":[{"name":"artist:name","uri":URI}],"next":"next"},
            "albums":{"items":[null,album],"next":"next"},
            "playlists":{"items":[{"name":"Mix","uri":"spotify:playlist:0TnOYISbd1XYRBk9myaseg"}]},
            "shows":{"items":[{"name":"Show","uri":"spotify:show:0TnOYISbd1XYRBk9myaseg"}]},
            "episodes":{"items":[{"name":"Episode","uri":"spotify:episode:0TnOYISbd1XYRBk9myaseg"}]},
            "audiobooks":{"items":[{"name":"Book","uri":"spotify:audiobook:0TnOYISbd1XYRBk9myaseg"}]},
        });
        spot.update(cx, |s, cx| {
            let batch = Batch::parse(&page, &query).with_profiles(crate::catalog::Batch {
                items: vec![
                    crate::discovery::profile_item("listener", "Listener", String::new()).unwrap(),
                ],
                ..Default::default()
            });
            s.reply(Reply::Results(query.clone(), Box::new(batch)), cx);
            assert_eq!(s.find.best.unwrap().0, Tab::Artists);
            for t in Tab::CATEGORIES {
                assert_eq!(s.find.ids(t).len(), 1, "{t:?}")
            }
            cx.notify();
        });
        cx.run_until_parked();
        let center = cx.debug_bounds("search-Albums").unwrap().center();
        cx.simulate_click(center, Modifiers::default());
        cx.run_until_parked();
        spot.update(cx, |s, cx| {
            assert!(s.find.more());
            assert!(s.find.pending.is_some());
            s.load_search();
            let Request::Search(next) = jobs.try_recv().unwrap() else { panic!() };
            assert_eq!((next.tab, next.offset), (Tab::Albums, 2));
            assert!(jobs.is_empty());
            s.reply(Reply::Results(query, Box::default()), cx);
            assert!(s.find.pending.is_some());
            let data = json!({"albums":{"items":[null,album],"next":"https://api.spotify.com/v1/search?offset=10"}});
            let batch = Box::new(Batch::parse(&data, &next));
            s.reply(Reply::Results(next, batch), cx);
            cx.notify();
        });
        cx.run_until_parked();
        let Request::Search(failed) = jobs.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!((failed.tab, failed.offset), (Tab::Albums, 10));
        spot.update(cx, |s, cx| {
            s.reply(Reply::SearchFailed(failed, "temporary"), cx);
            cx.notify();
        });
        cx.run_until_parked();
        assert!(jobs.is_empty());
        let retry = cx.debug_bounds("search-more").unwrap().center();
        cx.simulate_click(retry, Modifiers::default());
        cx.run_until_parked();
        let Request::Search(next) = jobs.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!((next.tab, next.offset), (Tab::Albums, 10));
        spot.update(cx, |s, cx| {
            let data = json!({"albums":{"items":[album,{"name":"Second","uri":"spotify:album:6rqhFgbbKwnb9MLmUQDhG6"}]}});
            let batch = Box::new(Batch::parse(&data, &next));
            s.reply(Reply::Results(next, batch), cx);
            assert!(!s.find.more());
            assert_eq!(s.find.ids(Tab::Albums).len(), 2);
            assert_eq!(s.find.ids(Tab::Tracks).len(), 1);
            cx.notify();
        });
        cx.run_until_parked();
        assert!(jobs.is_empty());

        let all = cx.debug_bounds("search-All").unwrap().center();
        cx.simulate_click(all, Modifiers::default());
        cx.run_until_parked();
        let tracks = cx.debug_bounds("see-all-Tracks").unwrap().center();
        cx.simulate_click(tracks, Modifiers::default());
        cx.simulate_resize(size(px(960.), px(510.)));
        cx.run_until_parked();
        let Request::Search(next) = jobs.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!((next.tab, next.offset), (Tab::Tracks, 1));
        spot.update(cx, |s, cx| {
            let rows = (1..=10)
                .map(|n| json!({"uri":format!("spotify:track:{n:022}"),"name":"More"}))
                .collect::<Vec<_>>();
            let data = json!({"tracks":{"items":rows,"next":"next"}});
            let batch = Box::new(Batch::parse(&data, &next));
            s.reply(Reply::Results(next, batch), cx);
            cx.notify();
        });
        cx.run_until_parked();
        assert!(jobs.is_empty(), "don't drain offscreen search pages");
        spot.update(cx, |s, cx| {
            s.motion[0].jump_fraction(1.);
            cx.notify();
        });
        cx.run_until_parked();
        let Request::Search(last) = jobs.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!((last.tab, last.offset), (Tab::Tracks, 11));
        assert!(jobs.is_empty());
    }

    #[test]
    fn snapshot_and_queue_share_track_ids() {
        let (mut l, _, _) = mock();
        let mut p = Player::empty();
        l.frame(json!({"type":"auth_state","logged_in":true}), &mut p);
        l.frame(snapshot(), &mut p);
        assert!(p.playing && p.shuffle);
        assert_eq!(p.repeat, Repeat::All);
        assert_eq!(p.position, 23);
        assert_eq!(p.track().artist, "Someone");
        assert_eq!(p.track().seconds, 216);
        l.frame(
            json!({"type":"queue_changed","upcoming":[{"item":{"uri":URI}},{"item":{"uri":URI}}]}),
            &mut p,
        );
        assert_eq!(p.upcoming, [1, 1]);
        assert_eq!(p.tracks.len(), 2);
        assert_eq!(p.track().title, "Music");
        l.frame(json!({"type":"auth_state","logged_in":false}), &mut p);
        assert!(!p.playing);
        assert_eq!(p.current, 0);
        assert!(p.upcoming.is_empty());
    }
    #[gpui::test]
    fn skeletons_follow_requests_and_keep_cached_rows_visible(cx: &mut TestAppContext) {
        use crate::account::Collection;
        let (mut live, _, _) = mock();
        live.profile = "test".into();
        live.metadata_ready = true;
        live.loading_library = true;
        live.loading_liked = true;
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            live.frame(snapshot(), &mut s.player);
            s.player.catalog.home.busy = true;
            s.page = Page::Home;
            s.live = Some(live);
            s
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("loading-home").is_some());
        spot.update(cx, |s, cx| {
            s.change(Page::Liked, cx);
            let live = s.live.as_mut().unwrap();
            live.artist_loading = true;
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("loading-tracks").is_some());
        assert!(cx.debug_bounds("loading-artist").is_some());
        spot.update(cx, |s, cx| {
            let t = s.player.track().clone();
            s.reply(
                Reply::Tracks(Collection::Liked, 0, vec![t], vec![], false),
                cx,
            );
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("track-1").is_some());
        spot.update(cx, |s, cx| {
            let live = s.live.as_mut().unwrap();
            assert!(live.loading_liked);
            live.full_lyrics = true;
            let query = |term: &str| crate::search::Query {
                term: term.into(),
                ..Default::default()
            };
            s.find.pending = Some(query("new"));
            s.reply(Reply::SearchFailed(query("old"), "error"), cx);
            assert!(s.find.pending.is_some());
            s.reply(Reply::SearchFailed(query("new"), "error"), cx);
            s.reply(
                Reply::Failure("error".into(), Some(Collection::Library)),
                cx,
            );
            let live = s.live.as_ref().unwrap();
            assert!(!live.loading_library && s.find.pending.is_none());
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("loading-lyrics").is_some());
    }

    #[gpui::test]
    fn artist_facts_load_in_about_and_respect_language(cx: &mut TestAppContext) {
        use crate::{
            Item, Kind, Target,
            catalog::{ArtistFact, ArtistProfile, Batch},
            i18n::Language,
        };
        let (mut live, _, jobs) = mock();
        live.metadata_ready = true;
        live.profile = "test".into();
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            s.live = Some(live);
            s.player.prefs.settings.language = Language::Uk;
            crate::i18n::set(Language::Uk);
            let n = s.player.catalog.add(Item {
                kind: Kind::Artist,
                name: "Artist".into(),
                uri: "spotify:artist:4kI8Ie27vjvonwaB2ePh8T".into(),
                image: String::new(),
                subtitle: String::new(),
                art: 0,
            });
            let entry = &mut s.player.catalog.entries[n];
            entry.data.loaded = true;
            entry.details.bio = "Біографія".into();
            entry.details.artist_profile = Some(Box::new(ArtistProfile {
                followers: Some(200),
                ..Default::default()
            }));
            s.page = Page::Media(n);
            s
        });
        cx.simulate_resize(size(px(760.), px(650.)));
        cx.run_until_parked();
        assert!(jobs.is_empty());
        let uk = Target::ArtistFacts(0, Language::Uk);
        let en = Target::ArtistFacts(0, Language::En);
        spot.update(cx, |s, cx| {
            s.go(Page::About(0), cx);
            s.load_catalog(uk);
            cx.notify();
        });
        cx.run_until_parked();
        let Ok(Request::Discover(t, 0, Some(item))) = jobs.try_recv() else {
            panic!()
        };
        assert_eq!(t, uk);
        assert!(jobs.is_empty());
        assert_ne!(
            crate::cache::Store::catalog_key(uk, 0, Some(&item)),
            crate::cache::Store::catalog_key(en, 0, Some(&item))
        );
        assert!(cx.debug_bounds("loading-artist-facts").is_some());
        let batch = Batch {
            artist_facts: vec![
                ArtistFact::Verified,
                ArtistFact::Releases("Випускає музику з 2006 року. ".repeat(8)),
            ],
            ..Default::default()
        };
        spot.update(cx, |s, cx| {
            s.reply(Reply::Discover(uk, 0, Ok(batch.clone())), cx);
            cx.notify();
        });
        cx.run_until_parked();
        let facts = cx.debug_bounds("artist-facts").unwrap();
        assert!(facts.top() > cx.debug_bounds("full-bio").unwrap().bottom());
        assert!(facts.size.height > px(150.));
        assert!(facts.right() <= px(760.));
        assert_eq!(
            cx.debug_bounds("artist-info").unwrap().bottom(),
            facts.bottom()
        );
        spot.update(cx, |s, cx| {
            s.go(Page::Settings, cx);
            s.set_language(Language::En, cx);
            s.travel(false, cx);
            s.reply(Reply::Discover(uk, 0, Ok(batch)), cx);
            assert!(s.player.catalog.data(en).busy);
            s.reply(Reply::Discover(en, 0, Ok(Batch::default())), cx);
            assert!(s.player.catalog.data(en).loaded && !s.player.catalog.data(en).busy);
            cx.notify();
        });
        cx.run_until_parked();
        // GPUI retains old debug bounds. Measure the live column instead:
        // neither the skeleton nor an empty heading should take any space.
        assert_eq!(
            cx.debug_bounds("artist-info").unwrap().bottom(),
            cx.debug_bounds("full-bio").unwrap().bottom()
        );
    }

    #[gpui::test]
    fn artist_displays_releases_and_photo_while_tracks_are_pending(cx: &mut TestAppContext) {
        use crate::{Item, Kind, Target, catalog::Batch, release::Group};
        let (mut live, _, jobs) = mock();
        live.profile = "test".into();
        let uri = "spotify:artist:0TnOYISbd1XYRBk9myaseg";
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            s.page = Page::Home;
            live.frame(snapshot(), &mut s.player);
            s.player.prefs.settings.disable_now_playing = true;
            s.live = Some(live);
            s
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        spot.update(cx, |s, cx| {
            s.visit(s.player.current, crate::Destination::Artist(0), false, cx);
            cx.notify();
        });
        cx.run_until_parked();
        let releases = Target::Releases(0, Group::All);
        assert!(matches!(
            jobs.try_recv(),
            Ok(Request::Discover(Target::Detail(0), 0, _))
        ));
        assert!(matches!(jobs.try_recv(), Ok(Request::Discover(t, 0, _)) if t == releases));
        spot.update(cx, |s, cx| {
            s.reply(
                Reply::ArtistHeader(0, uri.into(), "preview".into(), "stats".into()),
                cx,
            );
            let mut batch = Batch::default();
            batch.items.push(Item {
                kind: Kind::Album,
                uri: "spotify:album:1111111111111111111111".into(),
                name: "Album".into(),
                subtitle: String::new(),
                image: String::new(),
                art: 0,
            });
            s.reply(Reply::Discover(releases, 0, Ok(batch)), cx);
            let artist = &s.player.catalog.entries[0];
            assert_eq!(artist.item.image, "preview");
            assert!(artist.data.busy);
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("releases-all").is_some());
        spot.update(cx, |s, cx| {
            s.reply(
                Reply::Preview(
                    Target::Detail(0),
                    Batch {
                        tracks: vec![crate::model::Track {
                            uri: URI.into(),
                            title: "early".into(),
                            ..Default::default()
                        }],
                        next: Some(10),
                        ..Default::default()
                    },
                ),
                cx,
            );
            let preview = &s.player.catalog.entries[0].data;
            assert_eq!(preview.ids.len(), 1);
            assert!(preview.loaded && preview.busy && preview.next.is_none());
            s.reply(
                Reply::Discover(
                    Target::Detail(0),
                    0,
                    Ok(Batch {
                        photo: "final".into(),
                        ..Default::default()
                    }),
                ),
                cx,
            );
            s.reply(
                Reply::ArtistHeader(0, uri.into(), "stale".into(), String::new()),
                cx,
            );
            let data = &s.player.catalog.entries[0].data;
            assert!(data.ids.is_empty() && !data.busy);
            assert_eq!(s.player.catalog.entries[0].item.image, "final");
            assert_eq!(s.player.catalog.data(releases).ids, [1]);
        });
    }

    #[gpui::test]
    fn music_video_label_is_passive_and_follows_the_current_track(cx: &mut TestAppContext) {
        let (mut live, commands, jobs) = mock();
        live.metadata_ready = true;
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            s.page = Page::Home;
            s.player.prefs.settings.disable_canvas = true;
            live.frame(json!({"type":"auth_state","logged_in":true}), &mut s.player);
            live.frame(snapshot(), &mut s.player);
            s.live = Some(live);
            s
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        assert!(matches!(jobs.try_recv(), Ok(Request::MusicVideo(uri)) if uri == URI));
        assert!(cx.debug_bounds("music-video").is_none());
        let title_top = cx.debug_bounds("side-album").unwrap().top();
        spot.update(cx, |s, cx| {
            s.reply(Reply::MusicVideo(URI.into(), true), cx);
            cx.notify();
        });
        cx.run_until_parked();
        assert!(jobs.is_empty() && commands.is_empty() && cx.opened_url().is_none());
        let label = cx.debug_bounds("music-video").unwrap();
        assert!(label.bottom() <= cx.debug_bounds("side-album").unwrap().top());
        assert!(cx.debug_bounds("side-album").unwrap().top() > title_top);
        cx.simulate_click(label.center(), Modifiers::default());
        cx.run_until_parked();
        assert!(jobs.is_empty() && commands.is_empty() && cx.opened_url().is_none());
        spot.update(cx, |s, cx| {
            s.large = true;
            cx.notify();
        });
        cx.run_until_parked();
        let label = cx.debug_bounds("music-video").unwrap();
        assert!(
            cx.debug_bounds("expanded-player")
                .unwrap()
                .contains(&label.center())
        );
        cx.simulate_click(label.center(), Modifiers::default());
        cx.run_until_parked();
        assert!(jobs.is_empty() && commands.is_empty() && cx.opened_url().is_none());
        assert!(spot.read_with(cx, |s, _| s.player.playing));
        spot.update(cx, |s, cx| {
            s.large = false;
            let old = s.player.current;
            s.live.as_mut().unwrap().frame(
                json!({"type":"track_changed","item":{"uri":"spotify:track:3n3Ppam7vgaVa1iaRUc9Lp"}}),
                &mut s.player,
            );
            s.reply(Reply::MusicVideo(URI.into(), true), cx);
            let live = s.live.as_ref().unwrap();
            assert!(!live.has_music_video(&s.player.track().uri));
            assert!(live.has_music_video(&s.player.tracks[old].uri));
            cx.notify();
        });
        cx.run_until_parked();
        // GPUI retains old selector bounds. Check that the title reclaimed the label's space.
        assert_eq!(cx.debug_bounds("side-album").unwrap().top(), title_top);
    }

    #[gpui::test]
    fn canvas_follows_the_visible_playing_track(cx: &mut TestAppContext) {
        let (mut live, _, jobs) = mock();
        live.metadata_ready = true;
        let (root, cx) = cx.add_window_view(move |w, cx| {
            use gpui::AppContext;
            let spot = cx.new(|cx| {
                let mut s = Spot::new(w, cx, Player::empty());
                s.page = Page::Home;
                live.frame(snapshot(), &mut s.player);
                s.live = Some(live);
                s
            });
            crate::ui::PlayerWindow::new(spot, None)
        });
        let spot = root.read_with(cx, |root, _| root.spot.clone());
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        assert!(matches!(jobs.try_recv(), Ok(Request::MusicVideo(uri)) if uri == URI));
        let Request::Canvas(uri, stream) = jobs.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(uri, URI);
        assert!(*stream.playing.borrow());
        let cover = cx.debug_bounds("panel-cover").unwrap();
        let static_title = cx.debug_bounds("side-album").unwrap();
        assert!(static_title.top() >= cover.bottom() + px(16.));
        let frame = || {
            let frame = image::Frame::new(image::RgbaImage::new(9, 16));
            std::sync::Arc::new(gpui::RenderImage::new([frame]))
        };
        let first = frame();
        let first_texture = std::sync::Arc::downgrade(&first);
        stream.frames.try_send(first).unwrap();
        cx.run_until_parked();
        // GPUI records debug selectors during prepaint. A reused layout
        // doesn't register them again on subsequent video-only frames.
        let video = cx.debug_bounds("canvas-video").unwrap();
        let compact = cx.debug_bounds("now-hero").unwrap();
        let title = cx.debug_bounds("side-album").unwrap();
        assert_eq!(video.top(), compact.top());
        assert!(video.bottom() > compact.bottom());
        assert!(compact.contains(&title.center()));
        // A second frame should only draw the video layer. An invalidation
        // of the root playlist would consume the pending refresh here.
        spot.update(cx, |s, _| s.dirty = true);
        let second = frame();
        let second_texture = std::sync::Arc::downgrade(&second);
        stream.frames.try_send(second).unwrap();
        cx.run_until_parked();
        assert!(spot.read_with(cx, |s, _| s.dirty));
        // The GPUI test window draws but doesn't present. Previously shown
        // images must stay alive until a replacement has been presented.
        assert!(first_texture.upgrade().is_some());
        let tick = |cx: &mut VisualTestContext, ms| {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(ms));
            spot.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
            cx.debug_bounds("now-hero").unwrap()
        };
        cx.simulate_click(compact.center(), Modifiers::default());
        let middle = tick(cx, 100);
        let full = tick(cx, 450);
        assert!(compact.bottom() < middle.bottom() && middle.bottom() < full.bottom());
        assert_eq!(video, cx.debug_bounds("canvas-video").unwrap());
        assert!(video.bottom() <= full.bottom());
        assert!(cx.debug_bounds("side-album").unwrap().top() > title.top());
        assert!(!stream.frames.is_closed() && jobs.is_empty());
        cx.simulate_resize(size(px(1360.), px(490.)));
        cx.run_until_parked();
        let short = cx.debug_bounds("canvas-video").unwrap();
        assert!(short.bottom() <= cx.debug_bounds("now-hero").unwrap().bottom());
        assert!((short.size.width * 16. / 9. - short.size.height).abs() <= px(2.));
        cx.simulate_click(short.center(), Modifiers::default());
        tick(cx, 550);
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        assert_eq!(compact, cx.debug_bounds("now-hero").unwrap());
        assert_eq!(title, cx.debug_bounds("side-album").unwrap());
        cx.simulate_mouse_move(compact.center(), None, Modifiers::default());
        let expand = cx.debug_bounds("expand-now").unwrap().center();
        cx.simulate_click(expand, Modifiers::default());
        cx.run_until_parked();
        assert!(spot.read_with(cx, |s, _| s.large));
        assert!(!stream.frames.is_closed());
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(spot.read_with(cx, |s, _| !s.large && s.now_track.is_some()));
        assert!(!stream.frames.is_closed() && jobs.is_empty());
        for playing in [false, true] {
            spot.update(cx, |s, cx| {
                s.player.playing = playing;
                cx.notify();
            });
            cx.run_until_parked();
            assert_eq!(*stream.playing.borrow(), playing);
            assert!(jobs.is_empty());
        }
        spot.update(cx, |s, cx| {
            s.player.tracks[s.player.current].uri = "spotify:track:3n3Ppam7vgaVa1iaRUc9Lp".into();
            cx.notify();
        });
        cx.run_until_parked();
        assert!(stream.frames.is_closed());
        assert!(second_texture.upgrade().is_some());
        assert!(
            matches!(jobs.try_recv(), Ok(Request::MusicVideo(uri)) if uri == "spotify:track:3n3Ppam7vgaVa1iaRUc9Lp")
        );
        let Request::Canvas(_, next) = jobs.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(cx.debug_bounds("side-album").unwrap(), static_title);
        spot.update(cx, |s, cx| {
            s.player.prefs.settings.disable_canvas = true;
            cx.notify();
        });
        cx.run_until_parked();
        assert!(next.frames.is_closed());
        assert!(jobs.is_empty());
    }

    #[gpui::test]
    fn verification_badges_follow_spotify_on_profile_and_side_card(cx: &mut TestAppContext) {
        use crate::{Target, catalog::Batch};
        let (mut live, _, _jobs) = mock();
        live.profile = "test".into();
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            live.frame(snapshot(), &mut s.player);
            live.card = Some(account::Card {
                id: "0TnOYISbd1XYRBk9myaseg".into(),
                name: "A long artist name ".repeat(8),
                ..Default::default()
            });
            s.live = Some(live);
            s.visit(s.player.current, crate::Destination::Artist(0), false, cx);
            s
        });
        cx.simulate_resize(size(px(820.), px(860.)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("side-artist").is_some());
        assert!(cx.debug_bounds("media-kind").is_some());
        assert!(cx.debug_bounds("side-verified").is_none());
        assert!(cx.debug_bounds("profile-verified").is_none());
        spot.update(cx, |s, cx| {
            s.live.as_mut().unwrap().card.as_mut().unwrap().verified = true;
            s.reply(
                Reply::Discover(
                    Target::Detail(0),
                    0,
                    Ok(Batch {
                        verified_artist: Some("spotify:artist:0TnOYISbd1XYRBk9myaseg".into()),
                        ..Default::default()
                    }),
                ),
                cx,
            );
            cx.notify();
        });
        cx.run_until_parked();
        let side = cx.debug_bounds("side-verified").unwrap();
        let card = cx.debug_bounds("now-artist-card").unwrap();
        assert!(side.left() > card.left() && side.right() <= card.right() - px(16.));
        let profile = cx.debug_bounds("profile-verified").unwrap();
        assert!(profile.right() <= cx.debug_bounds("media-kind").unwrap().left());
        assert!(profile.top() >= cx.debug_bounds("page-heading").unwrap().bottom());
    }

    #[gpui::test]
    fn now_playing_panel_controls_and_scroll(cx: &mut TestAppContext) {
        let (mut live, _, jobs) = mock();
        live.profile = "test".into();
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            s.page = Page::Home;
            live.frame(snapshot(), &mut s.player);
            live.card = Some(account::Card {
                name: "Someone".into(),
                bio: "Artist biography. 🎧\nMore text. ".repeat(120),
                photo: "https://i.scdn.co/image/avatar".into(),
                credits: vec![("Someone".into(), "Composer".into()); 4],
                ..Default::default()
            });
            s.player.prefs.settings.instant_scroll = true;
            s.live = Some(live);
            s
        });
        for width in [1440., 820.] {
            cx.simulate_resize(size(px(width), px(860.)));
            cx.run_until_parked();
            let hero = cx.debug_bounds("now-hero").unwrap();
            cx.simulate_mouse_move(point(px(15.), px(15.)), None, Modifiers::default());
            cx.run_until_parked();
            let labels = cx.debug_bounds("side-info-labels").unwrap();
            let resting = cx.debug_bounds("side-album").unwrap();
            assert!(resting.right() <= cx.debug_bounds("save-current").unwrap().left());
            cx.simulate_mouse_move(hero.center(), None, Modifiers::default());
            cx.run_until_parked();
            let title = cx.debug_bounds("side-album").unwrap();
            let share = cx.debug_bounds("share-current").unwrap();
            let hovered = cx.debug_bounds("side-info-labels").unwrap();
            assert_eq!(labels.size.width - hovered.size.width, share.size.width);
            let save = cx.debug_bounds("save-current").unwrap();
            let card = cx.debug_bounds("now-artist-card").unwrap();
            let cover = cx.debug_bounds("panel-cover").unwrap();
            assert_eq!(cover.size.width, cover.size.height);
            assert_eq!(cover.left(), hero.left() + px(16.));
            assert_eq!(cover.right(), hero.right() - px(16.));
            assert_eq!(cover.top(), hero.top() + px(64.));
            assert_eq!(title.top(), cover.bottom() + px(16.));
            assert_eq!(
                cx.debug_bounds("now-avatar").unwrap().size,
                size(px(80.), px(80.))
            );
            assert_eq!(cx.debug_bounds("now-bio").unwrap().size.height, px(63.));
            assert!(hero.contains(&title.center()) && title.right() <= share.left());
            assert!(share.right() <= save.left() && save.right() < hero.right());
            assert!(card.top() >= hero.bottom());
            assert_eq!(card.left(), hero.left() + px(16.));
            cx.simulate_mouse_move(point(px(15.), px(15.)), None, Modifiers::default());
            cx.run_until_parked();
            assert_eq!(cx.debug_bounds("side-album").unwrap(), resting);
            assert_eq!(cx.debug_bounds("side-info-labels").unwrap(), labels);
        }
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            let center = cx.debug_bounds(id).unwrap().center();
            cx.simulate_click(center, Modifiers::default());
            cx.run_until_parked();
        };
        assert!(matches!(jobs.try_recv(), Ok(Request::Lyrics(_, true))));
        click(cx, "save-current");
        assert!(matches!(jobs.try_recv(), Ok(Request::Like(t,true)) if t.uri == URI));
        for saved in [true, false] {
            spot.update(cx, |s, cx| {
                s.reply(Reply::Liked(URI.into(), saved), cx);
                cx.notify();
            });
            cx.run_until_parked();
            assert_eq!(
                spot.read_with(cx, |s, _| s.likes.contains(&s.player.current)),
                saved
            );
            assert_eq!(
                spot.read_with(cx, |s, _| s.player.prefs.liked.contains(&s.player.current)),
                saved
            );
            if saved {
                click(cx, "save-current");
                click(cx, "saved-liked");
                assert!(jobs.is_empty());
                click(cx, "saved-apply");
                assert!(matches!(jobs.try_recv(), Ok(Request::Like(t,false)) if t.uri == URI));
            }
        }
        let hero = cx.debug_bounds("now-hero").unwrap();
        cx.simulate_mouse_move(hero.center(), None, Modifiers::default());
        click(cx, "now-options");
        assert!(spot.read_with(cx, |s, _| matches!(s.popup, Some(super::Popup::Track(_)))));
        cx.simulate_keystrokes("escape");
        let options = cx.debug_bounds("now-options").unwrap();
        let top = cx.debug_bounds("now-artist-card").unwrap().top();
        let position = cx.debug_bounds("now-hero").unwrap().center();
        cx.simulate_event(ScrollWheelEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), px(-240.))),
            ..Default::default()
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("now-artist-card").unwrap().top() < top);
        assert_eq!(cx.debug_bounds("now-options").unwrap(), options);
        assert!(spot.read_with(cx, |s, _| s.now_track.is_some()));
    }

    #[test]
    fn buffering_freezes_the_clock_without_sending_pause() {
        let (mut l, commands, _) = mock();
        let mut p = Player::empty();
        l.status.logged_in = true;
        l.frame(snapshot(), &mut p);
        l.frame(
            json!({"type":"playback_changed","status":"buffering"}),
            &mut p,
        );
        l.frame(
            json!({"type":"position_sync","position":{"position_ms":8850,"speed":0}}),
            &mut p,
        );
        assert!(l.status.buffering.is_some() && !p.playing);
        assert_eq!(l.status.millis(p.playing), Some(8850));
        let since = l.status.buffering.unwrap();
        assert!(
            !l.status
                .check_stall(since + std::time::Duration::from_secs(4))
        );
        assert!(
            l.status
                .check_stall(since + std::time::Duration::from_secs(5))
        );
        assert!(commands.is_empty());
        l.frame(
            json!({"type":"playback_changed","status":"playing"}),
            &mut p,
        );
        assert!(p.playing && l.status.buffering.is_none() && !l.status.stalled);
        l.frame(json!({"type":"playback_changed","status":"paused"}), &mut p);
        assert!(!p.playing && l.status.buffering.is_none());
    }

    #[gpui::test]
    fn stalled_retry_seeks_only_when_clicked(cx: &mut TestAppContext) {
        let (mut live, commands, _) = mock();
        live.status.logged_in = true;
        let (spot, cx) = cx.add_window_view(move |w,cx| {
            let mut s=Spot::new(w,cx,Player::empty());
            s.page=Page::Home;
            live.frame(snapshot(), &mut s.player);
            live.frame(json!({"type":"playback_state","status":"buffering","position":{"position_ms":8850,"speed":0}}), &mut s.player);
            live.status.check_stall(std::time::Instant::now()+std::time::Duration::from_secs(6));
            s.live=Some(live);
            s
        });
        cx.simulate_resize(size(px(760.), px(490.)));
        cx.run_until_parked();
        assert!(commands.is_empty());
        let retry = cx.debug_bounds("retry-buffer").unwrap();
        cx.simulate_click(retry.center(), Modifiers::default());
        cx.run_until_parked();
        assert_eq!(
            commands.try_recv().unwrap(),
            soloist::with("seek", "position_ms", 8850)
        );
        assert!(commands.is_empty());
        assert!(!spot.read_with(cx, |s, _| s.live.as_ref().unwrap().status.stalled));
    }

    #[gpui::test]
    fn wheel_only_changes_volume_over_the_volume_controls(cx: &mut TestAppContext) {
        use crate::connect::{Action, Job, Output};
        let (mut live, commands, jobs) = mock();
        live.status.logged_in = true;
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::demo());
            s.player.volume = 0.5;
            s.player.prefs.settings.disable_now_playing = true;
            s.live = Some(live);
            s
        });
        cx.simulate_resize(size(px(760.), px(490.)));
        let wheel = |cx: &mut VisualTestContext, id: &'static str, delta| {
            let position = cx.debug_bounds(id).unwrap().center();
            cx.simulate_event(ScrollWheelEvent {
                position,
                delta,
                ..Default::default()
            });
            cx.run_until_parked();
        };
        let lines = |n| ScrollDelta::Lines(point(0., n));
        for id in ["seek", "device", "queue", "playlists"] {
            wheel(cx, id, lines(-3.));
        }
        wheel(cx, "volume", ScrollDelta::Lines(point(3., 0.)));
        assert!(commands.is_empty());
        assert_eq!(spot.read_with(cx, |s, _| s.player.volume), 0.5);
        for (id, delta, expected) in [
            ("volume", 3., 55),
            ("mute", -3., 50),
            ("volume", -60., 0),
            ("volume", 90., 100),
        ] {
            wheel(cx, id, lines(delta));
            assert_eq!(
                commands.try_recv().unwrap(),
                soloist::with("set_volume", "volume", expected)
            );
        }
        wheel(cx, "volume", lines(3.));
        assert!(commands.is_empty());
        spot.update(cx, |s, _| {
            s.live.as_mut().unwrap().devices.remote = Some(Output::parse(&json!({"id":"phone"})));
        });
        for _ in 0..3 {
            wheel(cx, "volume", ScrollDelta::Pixels(point(px(0.), px(-8.))));
        }
        assert!(
            matches!(jobs.try_recv(), Ok(Request::Connect(Job::Control(id, Action::Volume(99)))) if id == "phone")
        );
        assert!(commands.is_empty() && jobs.is_empty());
    }

    #[gpui::test]
    fn connect_uses_device_ids_and_keeps_commands_on_the_selected_output(cx: &mut TestAppContext) {
        use crate::connect::{Action, Event, Job, Output};
        let (mut l, commands, jobs) = mock();
        l.profile = "Test".into();
        l.status.logged_in = true;
        l.status.name = "Soloist".into();
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            s.page = Page::Home;
            l.frame(snapshot(), &mut s.player);
            s.player.prefs.settings.disable_now_playing = true;
            s.live = Some(l);
            s
        });
        cx.simulate_resize(size(px(760.), px(490.)));
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            let bounds = cx.debug_bounds(id).unwrap();
            cx.simulate_click(bounds.center(), Modifiers::default());
            cx.run_until_parked()
        };
        let reply = |cx: &mut VisualTestContext, event| {
            spot.update(cx, |s, cx| {
                s.reply(Reply::Connect(event), cx);
                cx.notify()
            });
            cx.run_until_parked()
        };
        click(cx, "device");
        assert!(matches!(jobs.try_recv(), Ok(Request::Connect(Job::List))));
        reply(
            cx,
            Event::List(Ok(vec![
                Output::parse(&json!({"id":"phone","name":"Pixel","type":"smartphone"})),
                Output::parse(&json!({"id":"local","name":"Soloist","is_active":true})),
                Output::parse(&json!({"id":"speaker","name":"Kitchen","type":"speaker"})),
            ])),
        );
        let panel = cx.debug_bounds("connect-panel").unwrap();
        assert!(spot.read_with(cx, |s, _| s.devices_open() && s.popup.is_none()));
        let active = cx.debug_bounds("output-1").unwrap();
        let phone = cx.debug_bounds("output-0").unwrap();
        assert_eq!(panel.right(), px(752.));
        assert!(panel.contains(&phone.center()) && active.bottom() < phone.top());
        assert!(phone.bottom() <= cx.debug_bounds("output-2").unwrap().top());
        click(cx, "output-0");
        assert!(matches!(jobs.try_recv(),Ok(Request::Connect(Job::Transfer(id))) if id=="phone"));
        assert!(spot.read_with(cx, |s, _| s.live.as_ref().unwrap().devices.remote.is_none()));
        reply(cx, Event::Transfer("phone".into(), Err("disconnected")));
        assert!(spot.read_with(cx, |s, _| s.live.as_ref().unwrap().devices.remote.is_none()));
        click(cx, "output-0");
        assert!(matches!(
            jobs.try_recv(),
            Ok(Request::Connect(Job::Transfer(_)))
        ));
        assert!(cx.debug_bounds("connect-status").is_none());
        reply(cx, Event::Transfer("phone".into(), Ok(())));
        let bar = cx.debug_bounds("connect-status").unwrap();
        assert!(bar.top() >= cx.debug_bounds("play").unwrap().bottom() && bar.bottom() <= px(490.));
        spot.update(cx, |s, _| {
            let l = s.live.as_mut().unwrap();
            l.frame(
                json!({"type":"playback_state","is_active":false,"status":"idle"}),
                &mut s.player,
            );
            assert!(s.player.playing);
            l.poll_device(std::time::Instant::now() + std::time::Duration::from_secs(2));
        });
        assert!(matches!(jobs.try_recv(),Ok(Request::Connect(Job::State(id))) if id=="phone"));
        reply(
            cx,
            Event::State(
                "phone".into(),
                Ok(
                    json!({"device":{"name":"Pixel","id":"phone"},"is_playing":true,"progress_ms":10000}),
                ),
            ),
        );
        // Connect is a side panel. Opening it should leave transport
        // shortcuts and volume wheel input available on the selected device.
        let position = cx.debug_bounds("volume").unwrap().center();
        cx.simulate_event(ScrollWheelEvent {
            position,
            delta: ScrollDelta::Lines(point(0., 3.)),
            ..Default::default()
        });
        cx.run_until_parked();
        assert!(
            matches!(jobs.try_recv(), Ok(Request::Connect(Job::Control(id, Action::Volume(_)))) if id == "phone")
        );
        cx.simulate_keystrokes("space");
        cx.run_until_parked();
        assert!(
            matches!(jobs.try_recv(),Ok(Request::Connect(Job::Control(id,Action::Pause))) if id=="phone")
        );
        assert!(spot.read_with(cx, |s, _| s.devices_open()));
        cx.simulate_keystrokes("escape");
        assert!(spot.read_with(cx, |s, _| !s.devices_open() && s.popup.is_none()));
        assert!(commands.is_empty());
        click(cx, "device");
        assert!(matches!(jobs.try_recv(), Ok(Request::Connect(Job::List))));
        reply(
            cx,
            Event::List(Ok(vec![Output::parse(
                &json!({"id":"local","name":"Soloist"}),
            )])),
        );
        click(cx, "output-0");
        assert!(matches!(jobs.try_recv(),Ok(Request::Connect(Job::Transfer(id))) if id=="local"));
        reply(cx, Event::Transfer("local".into(), Ok(())));
        assert_eq!(commands.try_recv().unwrap(), command("get_state"));
        assert!(spot.read_with(cx, |s, _| s.live.as_ref().unwrap().devices.remote.is_none()));
        click(cx, "device");
        assert!(spot.read_with(cx, |s, _| !s.devices_open()));
    }
    #[gpui::test]
    fn window_title_follows_soloist(cx: &mut TestAppContext) {
        let (mut live, _, _) = mock();
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            s.page = Page::Home;
            live.frame(json!({"type":"auth_state","logged_in":true}), &mut s.player);
            s.live = Some(live);
            s
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        assert_eq!(cx.window_title().as_deref(), Some("Spotvoreny"));
        let check = |cx: &mut VisualTestContext, event, expected: &str| {
            spot.update(cx, |s, cx| {
                s.live.as_mut().unwrap().frame(event, &mut s.player);
                cx.notify();
            });
            cx.run_until_parked();
            assert_eq!(cx.window_title().as_deref(), Some(expected));
        };
        check(cx, snapshot(), "Music");
        check(cx, json!({"status":"paused"}), "Music");
        let mut next = snapshot();
        next["item"]["uri"] = json!("spotify:track:0TnOYISbd1XYRBk9myaseg");
        next["item"]["decorations"]["identity"]["name"] = json!("Зорі 🌌");
        check(cx, next, "Зорі 🌌");
        check(cx, json!({"status":"idle"}), "Spotvoreny");
        check(cx, snapshot(), "Music");
        check(
            cx,
            json!({"type":"auth_state","logged_in":false}),
            "Spotvoreny",
        );
    }

    #[gpui::test]
    fn dj_click_starts_without_a_page_or_queue(cx: &mut TestAppContext) {
        let (mut l, commands, jobs) = mock();
        l.profile = "Test".into();
        l.metadata_ready = true;
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            s.page = Page::Home;
            let n = s.player.catalog.add(crate::Item {
                uri: crate::dj::DJ.into(),
                name: "DJ".into(),
                kind: crate::Kind::Dj,
                art: 0,
                subtitle: String::new(),
                image: String::new(),
            });
            s.player.catalog.shortcuts.push(Page::Media(n));
            s.player.catalog.sections.push((
                "Spotify".into(),
                crate::catalog::PageData {
                    ids: vec![n],
                    ..Default::default()
                },
            ));
            s.player.catalog.saved.ids.push(n);
            s.player.catalog.pinned.insert(crate::dj::DJ.into());
            l.frame(
                json!({"type":"auth_state","logged_in":true,"device_name":"Soloist"}),
                &mut s.player,
            );
            s.live = Some(l);
            s.queue = true;
            s
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        let lyrics_x = cx.debug_bounds("lyrics").unwrap().left();
        let card = cx.debug_bounds("card-10-0").unwrap();
        cx.simulate_click(card.center(), Modifiers::default());
        cx.run_until_parked();
        assert!(
            matches!(jobs.try_recv(),Ok(Request::PlayDj(Page::Media(0),device,uri))if device=="Soloist" && uri==crate::dj::DJ)
        );
        assert!(spot.read_with(cx, |s, _| s.page == Page::Home && !s.queue));
        // GPUI retains old debug bounds for removed elements. The adjacent
        // lyrics control moves into the space left by the hidden queue.
        assert!(spot.read_with(cx, |s, _| s.live.as_ref().unwrap().dj_active()));
        assert!(cx.debug_bounds("lyrics").unwrap().left() > lyrics_x);
        assert!(cx.debug_bounds("dj-progress").is_some());
        spot.update(cx, |s, cx| {
            s.reply(Reply::Playing(Page::Media(0)), cx);
            s.live.as_mut().unwrap().frame(
                json!({"type":"queue_changed","context":null,"upcoming":[{"item":{"uri":URI}}]}),
                &mut s.player,
            );
            cx.notify();
        });
        cx.simulate_keystrokes("q");
        cx.run_until_parked();
        assert!(spot.read_with(cx, |s, _| !s.queue
            && s.player.upcoming.is_empty()
            && s.player.tracks.len() == 1));
        assert!(commands.is_empty() && jobs.is_empty());
        spot.update(cx, |s, cx| {
            s.live.as_mut().unwrap().frame(
                json!({"type":"playback_state","context":{"uri":"spotify:album:other"}}),
                &mut s.player,
            );
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(spot.read_with(cx, |s, _| s.player.source), Page::Home);
        assert_eq!(cx.debug_bounds("lyrics").unwrap().left(), lyrics_x);
        cx.simulate_keystrokes("q");
        cx.run_until_parked();
        assert!(spot.read_with(cx, |s, _| s.queue));
        let quick = cx.debug_bounds("shortcut-0").unwrap();
        cx.simulate_click(quick.center(), Modifiers::default());
        cx.run_until_parked();
        assert!(matches!(jobs.try_recv(), Ok(Request::PlayDj(..))));
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::Home);
        spot.update(cx, |s, cx| {
            s.reply(Reply::Playing(Page::Media(0)), cx);
            let live = s.live.as_mut().unwrap();
            live.frame(json!({"type":"track_changed"}), &mut s.player);
            assert!(live.dj_active());
            live.frame(
                json!({"type":"playback_state","context":null}),
                &mut s.player,
            );
            assert!(!live.dj_active());
            assert_eq!(s.player.source, Page::Home);
        });
    }
    #[test]
    fn dj_request_starts_once_then_waits_for_the_active_device() {
        let (mut l, _, jobs) = mock();
        let mut p = Player::empty();
        l.metadata_ready = true;
        l.status.logged_in = true;
        l.status.name = "Soloist".into();
        let page = Page::Media(p.catalog.add(crate::Item {
            kind: crate::Kind::Dj,
            name: "DJ".into(),
            uri: crate::dj::DJ.into(),
            image: String::new(),
            art: 0,
            subtitle: String::new(),
        }));
        l.ask_dj(page, &p, Some("rock".into()));
        assert!(matches!(jobs.try_recv(), Ok(Request::PlayDj(p, _, _)) if p == page));
        l.frame(
            json!({"context":{"uri":crate::dj::DJ},"status":"playing","is_active":false}),
            &mut p,
        );
        assert!(jobs.is_empty());
        l.frame(json!({"is_active":true}), &mut p);
        l.frame(json!({"is_active":true}), &mut p);
        assert!(matches!(jobs.try_recv(), Ok(Request::AskDj(_, _, Some(text))) if text=="rock"));
        assert!(jobs.is_empty());
    }
    #[test]
    fn dj_waits_for_playback_or_reports_timeout() {
        use super::DjStart;
        let (mut l, commands, _) = mock();
        let mut p = Player::empty();
        l.status.logged_in = true;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        l.dj_pending = Some(DjStart::Accepted(deadline));
        l.frame(
            json!({"type":"context_changed","context":{"uri":crate::dj::DJ},"status":"paused"}),
            &mut p,
        );
        assert!(l.dj_progress().is_some());
        l.frame(json!({"type":"playback_state","status":"playing"}), &mut p);
        assert!(l.dj_progress().is_none());
        assert!(!l.dj_timed_out(deadline));
        l.status.context.clear();
        l.dj_pending = Some(DjStart::Accepted(deadline));
        assert!(!l.dj_timed_out(std::time::Instant::now()));
        assert!(l.dj_timed_out(deadline));
        assert!(!l.dj_active());
        assert_eq!(commands.try_recv().unwrap(), command("get_state"));
    }

    #[test]
    fn speech_controls_follow_the_current_context() {
        let (mut l, _, _) = mock();
        let mut p = Player::empty();
        l.frame(
            json!({"type":"track_changed","item":{"entity_type":"unknown"}}),
            &mut p,
        );
        assert!(!l.dj_speaking());
        l.frame(
            json!({"type":"context_changed","context":{"uri":crate::dj::DJ}}),
            &mut p,
        );
        assert!(l.dj_speaking());
        l.frame(json!({"type":"context_changed","context":null}), &mut p);
        assert!(!l.dj_speaking());
        l.frame(
            json!({"type":"context_changed","context":{"uri":crate::dj::DJ}}),
            &mut p,
        );
        assert!(!l.dj_speaking());
    }
    #[gpui::test]
    fn dj_jump_and_speech_controls(cx: &mut TestAppContext) {
        let (mut l, commands, jobs) = mock();
        l.profile = "Test".into();
        l.metadata_ready = true;
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            s.page = Page::Home;
            l.frame(
                json!({"type":"auth_state","logged_in":true,"device_name":"Soloist"}),
                &mut s.player,
            );
            let mut music = snapshot();
            music["context"] = json!({"uri":crate::dj::DJ});
            l.frame(music, &mut s.player);
            s.player.prefs.settings.disable_now_playing = true;
            s.live = Some(l);
            s
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            let center = cx.debug_bounds(id).unwrap().center();
            cx.simulate_click(center, Modifiers::default());
            cx.run_until_parked();
        };
        let play = cx.debug_bounds("play").unwrap().center();
        assert!(cx.debug_bounds("shuffle").is_none());
        assert!(cx.debug_bounds("dj-ask").is_none());
        click(cx, "dj-jump");
        let check_anchor = |cx: &mut VisualTestContext| {
            let button = cx.debug_bounds("dj-jump").unwrap();
            let panel = cx.debug_bounds("dj-panel").unwrap();
            assert!((panel.center().x - button.center().x).abs() <= px(1.));
            assert!(
                panel.bottom() <= button.top() && panel.top() > px(0.),
                "panel {panel:?}, trigger {button:?}"
            );
            assert!(panel.size.width < px(400.));
        };
        check_anchor(cx);
        let Ok(Request::DjIdeas(key, track, Some(context))) = jobs.try_recv() else {
            panic!("missing DJ menu")
        };
        assert_eq!(track, URI);
        assert_eq!(context, crate::dj::DJ);
        spot.update(cx, |s, cx| {
            s.reply(
                Reply::DjIdeas(
                    key,
                    crate::dj::Menu {
                        host: Some("DJ Ben".into()),
                        ideas: vec!["Stadium rock".into()],
                    },
                ),
                cx,
            );
            assert_eq!(
                s.live.as_ref().unwrap().requests.host.as_deref(),
                Some("DJ Ben")
            );
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_resize(size(px(760.), px(490.)));
        cx.run_until_parked();
        check_anchor(cx);
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        click(cx, "dj-jump");
        assert!(spot.read_with(cx, |s, _| s.popup.is_none()));
        click(cx, "dj-jump");
        click(cx, "next");
        assert_eq!(commands.try_recv().unwrap(), command("skip_next"));
        assert!(spot.read_with(cx, |s, _| s.popup.is_none()));
        click(cx, "dj-jump");
        click(cx, "dj-idea-0");
        assert!(spot.read_with(cx, |s, cx| s.dj_input.read(cx).content == "Stadium rock"));
        assert!(jobs.is_empty());
        cx.simulate_keystrokes("enter enter");
        cx.run_until_parked();
        let Ok(Request::AskDj(first, device, Some(text))) = jobs.try_recv() else {
            panic!("missing prompt")
        };
        assert_eq!(device, "Soloist");
        assert_eq!(text, "Stadium rock");
        assert!(jobs.is_empty());
        spot.update(cx, |s, cx| {
            assert!(s.dj_input.read(cx).content.is_empty());
            s.reply(Reply::DjSent(first, Err("offline".into())), cx);
            assert_eq!(s.dj_input.read(cx).content, "Stadium rock");
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "dj-send");
        let Ok(Request::AskDj(second, _, Some(text))) = jobs.try_recv() else {
            panic!("missing retry")
        };
        assert_eq!(text, "Stadium rock");
        spot.update(cx, |s, cx| {
            s.reply(Reply::DjSent(first, Ok(())), cx);
            assert!(s.live.as_ref().unwrap().requests.busy());
            s.reply(Reply::DjSent(second, Ok(())), cx);
            assert!(!s.live.as_ref().unwrap().requests.busy());
            assert!(s.dj_input.read(cx).content.is_empty());
            cx.notify();
        });
        cx.run_until_parked();
        // Soloist doesn't include idj_request_id. A second request must
        // work immediately without a queue event.
        click(cx, "dj-pick");
        let Ok(Request::AskDj(third, _, None)) = jobs.try_recv() else {
            panic!("missing DJ pick")
        };
        spot.update(cx, |s, cx| {
            s.reply(Reply::DjSent(third, Ok(())), cx);
            assert!(matches!(
                s.live.as_ref().unwrap().requests.state,
                crate::dj::State::Sent
            ));
            cx.notify();
        });
        click(cx, "dj-idea-0");
        cx.simulate_keystrokes("enter n e x t");
        cx.run_until_parked();
        let Ok(Request::AskDj(last, _, Some(_))) = jobs.try_recv() else {
            panic!("missing prompt")
        };
        spot.update(cx, |s, cx| {
            s.reply(
                Reply::DjSent(last, Err(crate::dj::Failure::RateLimited(Some(10)))),
                cx,
            );
            assert_eq!(s.dj_input.read(cx).content, "next");
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        assert!(jobs.is_empty());
        spot.update(cx, |s, cx| {
            let r = &mut s.live.as_mut().unwrap().requests;
            assert!(r.tick(r.retry_at.unwrap()));
            cx.notify();
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(commands.is_empty());
        click(cx, "dj-jump");
        assert!(spot.read_with(cx, |s, cx| s.dj_input.read(cx).content == "next"));
        click(cx, "dj-change");
        click(cx, "dj-jump");
        assert!(matches!(jobs.try_recv(), Ok(Request::JumpDj(name)) if name=="Soloist"));
        assert!(commands.is_empty() && jobs.is_empty());
        spot.update(cx, |s, cx| {
            s.reply(Reply::DjJumped(true), cx);
            let l = s.live.as_mut().unwrap();
            let speech = json!({"entity_type":"unknown","uri":"spotify:narration:abc"});
            l.frame(json!({"type":"track_changed","item":speech}), &mut s.player);
            let position = json!({"position_ms":5500});
            l.frame(
                json!({"type":"position_sync","position":position}),
                &mut s.player,
            );
            assert!(l.dj_speaking());
            cx.notify();
        });
        cx.run_until_parked();
        for id in ["prev", "play", "next", "dj-jump"] {
            click(cx, id);
        }
        cx.simulate_keystrokes("ctrl-left space ctrl-right q");
        cx.run_until_parked();
        assert!(commands.is_empty() && jobs.is_empty());
        assert!(spot.read_with(cx, |s, _| s.page == Page::Home && !s.queue));
        spot.update(cx, |s, cx| {
            let l = s.live.as_mut().unwrap();
            let song = json!({"uri":URI,"metadata":{"narration.intro.ssml":"intro"}});
            l.frame(json!({"type":"track_changed","item":song}), &mut s.player);
            assert!(!l.dj_speaking());
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "next");
        cx.simulate_keystrokes("space ctrl-left");
        cx.run_until_parked();
        for name in ["skip_next", "pause", "skip_prev"] {
            assert_eq!(commands.try_recv().unwrap(), command(name));
        }
        click(cx, "dj-jump");
        click(cx, "dj-change");
        assert!(matches!(jobs.try_recv(), Ok(Request::JumpDj(_))));
        spot.update(cx, |s, cx| {
            let l = s.live.as_mut().unwrap();
            l.frame(
                json!({"type":"context_changed","context":{"uri":"spotify:album:other"}}),
                &mut s.player,
            );
            let notice = s.notice.clone();
            s.reply(Reply::DjJumped(false), cx);
            assert!(!s.live.as_ref().unwrap().dj_active());
            assert_eq!(s.notice, notice);
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("play").unwrap().center(), play);
        click(cx, "shuffle");
        assert_eq!(
            commands.try_recv().unwrap(),
            crate::soloist::with("set_shuffle", "enabled", false)
        );
        cx.simulate_keystrokes("q");
        cx.run_until_parked();
        assert!(spot.read_with(cx, |s, _| s.queue));
    }
    #[gpui::test]
    fn track_menu_copies_the_clicked_song_without_playback(cx: &mut TestAppContext) {
        let (l, commands, jobs) = mock();
        let (_, cx) = cx.add_window_view(move |w, cx| {
            let mut p = Player::demo();
            let id = p.prefs.playlists[0].tracks[2];
            p.tracks[id].uri = URI.into();
            let mut s = Spot::new(w, cx, p);
            s.live = Some(l);
            s
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        let position = cx.debug_bounds("track-2").unwrap().center();
        cx.simulate_event(gpui::MouseDownEvent {
            button: gpui::MouseButton::Right,
            position,
            ..Default::default()
        });
        cx.simulate_event(gpui::MouseUpEvent {
            button: gpui::MouseButton::Right,
            position,
            ..Default::default()
        });
        cx.run_until_parked();
        let pos = cx.debug_bounds("copy-link").unwrap().center();
        cx.simulate_click(pos, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(
            cx.update(|_, cx| cx.read_from_clipboard().and_then(|i| i.text()))
                .as_deref(),
            Some("https://open.spotify.com/track/6rqhFgbbKwnb9MLmUQDhG6")
        );
        assert!(jobs.is_empty() && commands.is_empty());
    }
    #[gpui::test]
    fn profile_results_open_the_selected_users_public_playlists(cx: &mut TestAppContext) {
        use crate::{
            Kind, Target, catalog,
            discovery::profile_item,
            search::{Batch, Recent, Tab},
        };
        cx.update(crate::input::bind);
        let (mut live, commands, jobs) = mock();
        live.profile = "Me".into();
        live.metadata_ready = true;
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            s.live = Some(live);
            s.player.catalog.profile_url = account::profile_url("me");
            s.page = Page::Home;
            s
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("Alex");
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(310));
        let Request::Search(query) = jobs.try_recv().unwrap() else {
            panic!()
        };
        let results = Batch::default().with_profiles(catalog::Batch {
            items: vec![
                profile_item("first", "Alex", String::new()).unwrap(),
                profile_item("second.user", "Alex", String::new()).unwrap(),
            ],
            ..Default::default()
        });
        spot.update(cx, |s, cx| {
            s.reply(Reply::Results(query, Box::new(results)), cx);
            assert_eq!(s.find.best, Some((Tab::Profiles, 0)));
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("best-play").is_none());
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            let center = cx.debug_bounds(id).unwrap().center();
            cx.simulate_click(center, Modifiers::default());
            cx.run_until_parked();
        };
        click(cx, "search-Profiles");
        click(cx, "card-16-1");
        let Request::Discover(Target::Detail(n), 0, Some(user)) = jobs.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(user.uri, "spotify:user:second.user");
        let batch = catalog::Batch {
            profile: Some(catalog::PublicProfile {
                name: "Alex".into(),
                total: 1,
                ..Default::default()
            }),
            items: vec![catalog::Item {
                kind: Kind::Playlist,
                name: "Published".into(),
                uri: "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M".into(),
                subtitle: "Alex".into(),
                image: String::new(),
                art: 0,
            }],
            ..Default::default()
        };
        spot.update(cx, |s, cx| {
            assert_eq!(s.page, Page::Media(n));
            assert!(matches!(s.find.recent.first(), Some(Recent::Media(item)) if item.uri == user.uri && s.find.recent[0].valid()));
            s.reply(Reply::Discover(Target::Detail(n), 0, Ok(batch)), cx);
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("profile-preferences").is_none());
        assert!(cx.debug_bounds("tile-pin-2").is_some());
        click(cx, "share-profile");
        assert_eq!(
            cx.update(|_, cx| cx.read_from_clipboard().and_then(|i| i.text()))
                .as_deref(),
            Some("https://open.spotify.com/user/second.user")
        );
        spot.read_with(cx, |s, _| {
            assert!(s.player.catalog.profile.ids.is_empty());
            assert!(s.player.catalog.profile_info.is_none());
            assert!(s.rows.is_empty());
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(
            spot.read_with(cx, |s, _| (s.page, s.find.tab)),
            (Page::Search, Tab::Profiles)
        );
        assert!(jobs.is_empty() && commands.is_empty());
    }

    #[gpui::test]
    fn public_profile_is_lazy_and_separate_from_library(cx: &mut TestAppContext) {
        use crate::catalog::{Batch, Item, Kind, Target};
        let (mut l, commands, jobs) = mock();
        l.profile = "Test".into();
        l.metadata_ready = true;
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            s.live = Some(l);
            s.player.catalog.profile_url = account::profile_url("test");
            s.page = Page::Home;
            s
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            let center = cx.debug_bounds(id).unwrap().center();
            cx.simulate_click(center, Modifiers::default());
            cx.run_until_parked();
        };
        click(cx, "profile");
        assert!(jobs.is_empty());
        click(cx, "option-0");
        assert!(matches!(
            jobs.try_recv(),
            Ok(Request::Discover(Target::Profile, 0, None))
        ));
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::Profile);
        spot.update(cx, |s, cx| {
            let item = Item {
                kind: Kind::Playlist,
                name: "Published".into(),
                uri: "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M".into(),
                subtitle: "Test".into(),
                image: String::new(),
                art: 0,
            };
            let batch = Batch {
                items: vec![item],
                ..Default::default()
            };
            s.reply(Reply::Discover(Target::Profile, 0, Ok(batch)), cx);
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("tile-pin-0").is_some());
        assert!(cx.debug_bounds("liked-tile").is_none());
        assert!(spot.read_with(cx, |s, _| s.library_order == [(Page::Liked, false)]));
        click(cx, "share-profile");
        assert_eq!(
            cx.update(|_, cx| cx.read_from_clipboard().and_then(|i| i.text()))
                .as_deref(),
            Some("https://open.spotify.com/user/test")
        );
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::Home);
        click(cx, "profile");
        click(cx, "option-0");
        assert!(jobs.is_empty() && commands.is_empty());
    }
    #[gpui::test]
    fn saved_picker_only_writes_confirmed_changes_to_writable_lists(cx: &mut TestAppContext) {
        let (mut l, commands, jobs) = mock();
        l.profile = "Test".into();
        l.user_id = "me".into();
        let mut p = Player::empty();
        let track = l.intern(
            &mut p,
            Track {
                uri: URI.into(),
                title: "test".into(),
                ..Default::default()
            },
        );
        p.prefs.liked.push(track);
        for (c, owner, collaborative) in [
            ("a", "me", false),
            ("b", "other", true),
            ("c", "spotify", false),
        ] {
            let mut list=account::playlist(&json!({"id":c.repeat(22),"name":c,"owner":{"id":owner},"collaborative":collaborative})).unwrap();
            if c == "b" {
                list.tracks.push(track);
            }
            p.prefs.playlists.push(list);
        }
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, p);
            s.live = Some(l);
            s.page = Page::Home;
            s
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            let position = cx
                .debug_bounds(id)
                .unwrap_or_else(|| panic!("missing {id}"))
                .center();
            cx.simulate_click(position, Modifiers::default());
            cx.run_until_parked();
        };
        for cancel in [true, false] {
            spot.update(cx, |s, cx| {
                s.playlist_menu.reset(cx);
                s.popup = Some(super::Popup::Saved(track));
                cx.notify();
            });
            cx.run_until_parked();
            assert!(cx.debug_bounds("saved-list-2").is_none());
            click(cx, "saved-liked");
            click(cx, "saved-liked");
            click(cx, "saved-list-0");
            click(cx, "saved-list-1");
            assert!(jobs.is_empty());
            click(
                cx,
                if cancel {
                    "saved-cancel"
                } else {
                    "saved-apply"
                },
            );
            if cancel {
                assert!(jobs.is_empty());
            }
        }
        assert!(
            matches!(jobs.try_recv(),Ok(Request::Change(id,uri,true)) if id=="a".repeat(22) && uri==URI)
        );
        assert!(
            matches!(jobs.try_recv(),Ok(Request::Change(id,uri,false)) if id=="b".repeat(22) && uri==URI)
        );
        assert!(jobs.is_empty() && commands.is_empty());
    }
    #[gpui::test]
    fn playlist_menu_adds_full_source_to_new_or_writable_destination(cx: &mut TestAppContext) {
        use account::{AddItems, AddTo};
        let (mut l, _, jobs) = mock();
        l.profile = "Test".into();
        l.user_id = "me".into();
        let from = "a".repeat(22);
        let to = "b".repeat(22);
        let playlist = |id: &str, owner: &str, collaborative| {
            account::playlist(
                &json!({"id":id,"name":"Mix","owner":{"id":owner},"collaborative":collaborative}),
            )
            .unwrap()
        };
        let mut player = Player::empty();
        player.prefs.playlists = vec![
            playlist(&from, "me", false),
            playlist(&to, "me", false),
            playlist(&"c".repeat(22), "spotify", false),
            playlist(&"d".repeat(22), "other", true),
        ];
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, player);
            s.live = Some(l);
            s.page = Page::Home;
            s
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        let click = |cx: &mut VisualTestContext, name: &'static str| {
            let center = cx.debug_bounds(name).unwrap().center();
            cx.simulate_click(center, Modifiers::default());
            cx.run_until_parked();
        };
        let open = |cx: &mut VisualTestContext| {
            let position = cx.debug_bounds("side-0").unwrap().center();
            cx.simulate_event(gpui::MouseDownEvent {
                button: gpui::MouseButton::Right,
                position,
                ..Default::default()
            });
            cx.simulate_event(gpui::MouseUpEvent {
                button: gpui::MouseButton::Right,
                position,
                ..Default::default()
            });
            cx.run_until_parked();
            click(cx, "option-0");
        };
        open(cx);
        assert!(
            cx.debug_bounds("new-playlist").unwrap().bottom()
                <= cx.debug_bounds("add-to-1").unwrap().top()
        );
        assert!(cx.debug_bounds("add-to-0").is_none());
        assert!(cx.debug_bounds("add-to-2").is_none());
        assert!(cx.debug_bounds("add-to-3").is_some());
        click(cx, "add-to-1");
        assert!(
            matches!(jobs.try_recv(), Ok(Request::Add(AddItems::Playlist(id), AddTo::Existing(target))) if id == from && target == to)
        );
        spot.update(cx, |s, cx| s.reply(Reply::AddFailed("Test"), cx));
        open(cx);
        click(cx, "new-playlist");
        assert!(jobs.is_empty());
        assert_eq!(
            spot.read_with(cx, |s, cx| s.editor.read(cx).content.to_string()),
            "Копія · Mix"
        );
        click(cx, "submit");
        assert!(
            matches!(jobs.try_recv(), Ok(Request::Add(AddItems::Playlist(id), AddTo::New(title))) if id == from && title == "Копія · Mix")
        );
        let id = "e".repeat(22);
        spot.update(cx, |s, cx| {
            s.reply(
                Reply::Added {
                    created: Some(playlist(&id, "me", false)),
                    id: id.clone(),
                    added: 100,
                    total: 110,
                    skipped: 0,
                },
                cx,
            )
        });
        assert!(spot.read_with(cx, |s, _| s.page == Page::List(4)
            && s.notice.as_ref().unwrap().0.contains("100 з 110")));
        assert!(
            matches!(jobs.try_recv(), Ok(Request::Load(account::Collection::List(list), 0)) if list == id)
        );
    }

    #[gpui::test]
    fn playlist_banner_controls_preview_and_local_hiding(cx: &mut TestAppContext) {
        use crate::{
            Item, Kind, Target,
            catalog::Batch,
            playlist::{Control, Info},
        };
        let (mut l, _, jobs) = mock();
        l.profile = "Listener".into();
        l.user_id = "user".into();
        l.metadata_ready = true;
        let uri = "spotify:playlist:1111111111111111111111";
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut p = Player::demo();
            p.prefs.settings.instant_scroll = true;
            for (id, t) in p.tracks.iter_mut().enumerate() {
                t.uri = format!("spotify:track:{id:022}");
            }
            let n = p.catalog.add(Item {
                kind: Kind::Playlist,
                uri: uri.into(),
                name: "Recommendations".into(),
                subtitle: "Spotify".into(),
                image: String::new(),
                art: 0,
            });
            p.prefs.playlists.truncate(1);
            p.prefs.playlists[0].owner_id = "spotify".into();
            p.prefs.playlists[0].uri = uri.into();
            p.catalog.saved.loaded = true;
            p.catalog.set_saved(n, true);
            assert_eq!(super::context_page(&p, uri, false), Some(Page::List(0)));
            l.frame(
                json!({"type":"context_changed","context":{"uri":uri}}),
                &mut p,
            );
            assert_eq!(p.source, Page::Media(n));
            assert!(
                p.catalog
                    .library(&p.prefs.playlists)
                    .contains(&(p.source, false))
            );
            p.catalog.set_saved(n, false);
            assert_eq!(
                p.catalog.library(&p.prefs.playlists),
                [(Page::Liked, false)]
            );
            let info = Info {
                spotify: true,
                personalized: true,
                total: 50,
                reset: Some("reset".into()),
                controls: (0..10)
                    .map(|i| Control {
                        label: format!("More recommendations {i}"),
                        signal: i.to_string(),
                    })
                    .collect(),
                ..Default::default()
            };
            p.catalog.apply(
                Target::Detail(n),
                0,
                Batch {
                    banner: "https://i.scdn.co/mock".into(),
                    description: "Playlist description".into(),
                    playlist: Some(Box::new(info)),
                    ..Default::default()
                },
                (0..50).map(|i| i % 20).collect(),
            );
            let mut s = Spot::new(w, cx, p);
            s.live = Some(l);
            s.page = Page::Media(n);
            s
        });
        cx.simulate_resize(size(px(1410.), px(860.)));
        cx.run_until_parked();
        let click = |cx: &mut VisualTestContext, name: &'static str| {
            let pos = cx
                .debug_bounds(name)
                .unwrap_or_else(|| panic!("{name}"))
                .center();
            cx.simulate_mouse_move(pos, None, Modifiers::default());
            cx.simulate_click(pos, Modifiers::default());
            cx.run_until_parked();
        };
        let banner = cx.debug_bounds("playlist-banner").unwrap();
        assert!(banner.size.height > px(280.));
        assert!(cx.debug_bounds("playlist-square").is_none());
        click(cx, "playlist-preview");
        click(cx, "preview-right");
        assert!(spot.read_with(cx, |s, _| s.popup == Some(crate::Popup::PlaylistPreview(1))));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        click(cx, "mix-next");
        assert!(spot.read_with(cx, |s, _| s.controls_motion.y > 0.));
        click(cx, "mix-prev");
        let _ = jobs.drain().count();
        click(cx, "mix-control-0");
        let Request::Tune(n, _, signal) = jobs.try_recv().expect("control sent") else {
            panic!("expected recommendation request")
        };
        assert_eq!(signal, "0");
        spot.update(cx, |s, cx| {
            s.reply(Reply::Tuned(n, uri.to_string(), None), cx);
            assert!(!s.player.catalog.entries[n].details.tuning);
            assert_eq!(s.rows.len(), 50);
            cx.notify()
        });
        cx.run_until_parked();
        click(cx, "hide-track-0");
        assert!(spot.read_with(cx, |s, _| !s.rows.contains(&0)));
        click(cx, "list-options");
        click(cx, "option-0");
        assert!(spot.read_with(cx, |s, _| s.rows.contains(&0)
            && s.hidden_tracks(n).is_none()));
        cx.simulate_event(ScrollWheelEvent {
            delta: ScrollDelta::Pixels(point(px(0.), px(-600.))),
            position: banner.center(),
            ..Default::default()
        });
        cx.run_until_parked();
        let pinned = cx.debug_bounds("playlist-pinned").unwrap();
        assert!(cx.debug_bounds("column-cell-Title").unwrap().top() >= pinned.bottom());
    }

    #[gpui::test]
    fn save_and_share_spotify_playlist(cx: &mut TestAppContext) {
        let (mut l, commands, jobs) = mock();
        l.profile = "Test".into();
        l.metadata_ready = true;
        const MIX: &str = "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M";
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            s.live = Some(l);
            s.page = Page::Home;
            let c = &mut s.player.catalog;
            let n = c.add(crate::Item {
                uri: MIX.into(),
                kind: crate::Kind::Playlist,
                name: "Mix".into(),
                subtitle: "Spotify".into(),
                image: String::new(),
                art: 0,
            });
            c.saved.loaded = true;
            c.sections.push((
                "Spotify".into(),
                crate::catalog::PageData {
                    ids: vec![n],
                    ..Default::default()
                },
            ));
            c.entries[n].data.loaded = true;
            s
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            let center = cx.debug_bounds(id).unwrap().center();
            cx.simulate_click(center, Modifiers::default());
            cx.run_until_parked();
        };
        assert!(cx.debug_bounds("save-card-0").is_none());
        click(cx, "card-10-0");
        click(cx, "save-playlist");
        assert!(matches!(jobs.try_recv(),Ok(Request::SaveItem(0,item,true)) if item.uri==MIX));
        assert!(spot.read_with(cx, |s, _| s.page == Page::Media(0)
            && s.library_order.len() == 1));
        click(cx, "save-playlist");
        assert!(jobs.is_empty());
        let reply = |cx: &mut VisualTestContext, state| {
            spot.update(cx, |s, cx| {
                s.reply(Reply::SavedItem(0, MIX.into(), state), cx);
                cx.notify();
            });
            cx.run_until_parked();
        };
        reply(cx, Some(true));
        assert!(spot.read_with(cx, |s, _| s.library_order
            == [(Page::Liked, false), (Page::Media(0), false)]));
        click(cx, "pin-0");
        click(cx, "list-options");
        click(cx, "copy-link");
        assert_eq!(
            cx.update(|_, cx| cx.read_from_clipboard().and_then(|i| i.text()))
                .as_deref(),
            Some("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M")
        );
        assert!(jobs.is_empty() && commands.is_empty());
        click(cx, "save-playlist");
        assert!(matches!(
            jobs.try_recv(),
            Ok(Request::SaveItem(0, _, false))
        ));
        reply(cx, None);
        assert!(spot.read_with(cx, |s, _| s.library_order.len() == 2
            && !s.player.catalog.entries[0].details.saving));
        click(cx, "save-playlist");
        assert!(matches!(
            jobs.try_recv(),
            Ok(Request::SaveItem(0, _, false))
        ));
        reply(cx, Some(false));
        assert!(spot.read_with(cx, |s, _| s.page == Page::Media(0)
            && s.library_order.len() == 1));
    }
    #[gpui::test]
    fn album_lookup_and_explicit_radio_queue(cx: &mut TestAppContext) {
        let (mut l, commands, jobs) = mock();
        l.profile = "Test".into();
        l.metadata_ready = true;
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            s.page = Page::Home;
            l.frame(json!({"type":"auth_state","logged_in":true}), &mut s.player);
            l.frame(snapshot(), &mut s.player);
            s.player.prefs.settings.disable_now_playing = true;
            s.live = Some(l);
            s
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            let center = cx.debug_bounds(id).unwrap().center();
            cx.simulate_click(center, Modifiers::default());
            cx.run_until_parked();
        };
        click(cx, "now-album");
        assert!(matches!(jobs.try_recv(),Ok(Request::Resolve(uri)) if uri==URI));
        let album = "spotify:album:0TnOYISbd1XYRBk9myaseg";
        spot.update(cx, |s, cx| {
            let track = Track {
                album: "Album".into(),
                album_uri: album.into(),
                ..s.player.track().clone()
            };
            s.reply(Reply::Resolved(URI.into(), Some(track)), cx);
        });
        assert!(matches!(jobs.try_recv(),Ok(Request::Discover(_,0,Some(m))) if m.uri==album));
        spot.update(cx, |s, cx| {
            s.visit(s.player.current, super::Destination::Radio, true, cx);
            cx.notify();
        });
        let Request::Discover(target, 0, Some(item)) = jobs.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(item.uri, "spotify:station:track:6rqhFgbbKwnb9MLmUQDhG6");
        let other = "spotify:track:0U0ldCRmgCqhVvD6ksG63j";
        spot.update(cx, |s, cx| {
            let tracks = vec![
                s.player.track().clone(),
                Track {
                    uri: other.into(),
                    title: "Second".into(),
                    ..Default::default()
                },
            ];
            s.reply(
                Reply::Discover(
                    target,
                    0,
                    Ok(crate::catalog::Batch {
                        tracks,
                        ..Default::default()
                    }),
                ),
                cx,
            );
            cx.notify();
        });
        cx.run_until_parked();
        assert!(commands.is_empty() && jobs.is_empty());
        click(cx, "start");
        let Request::Play(Page::Media(_), _, body) = jobs.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(body, json!({"uris":[URI,other]}));
        assert!(commands.is_empty());
    }
    #[gpui::test]
    fn preview_tracks_seeks_and_shares_lyrics_with_both_views(cx: &mut TestAppContext) {
        let (mut live, _, jobs) = mock();
        live.profile = "test".into();
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            s.page = Page::Home;
            live.frame(snapshot(), &mut s.player);
            s.player.playing = false;
            s.live = Some(live);
            s
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        assert!(matches!(jobs.try_recv(), Ok(Request::Artist(..))));
        assert!(matches!(jobs.try_recv(), Ok(Request::Lyrics(..))));
        let card = cx.debug_bounds("preview-card").unwrap();
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            let pos = cx
                .debug_bounds(id)
                .unwrap_or_else(|| panic!("missing {id}"))
                .center();
            cx.simulate_click(pos, Modifiers::default());
            cx.run_until_parked();
        };
        spot.update(cx, |s, cx| {
            s.reply(
                Reply::Lyrics(
                    URI.into(),
                    Ok(Some(account::Words {
                        colors: None,
                        lines: (0..12)
                            .map(|i| {
                                let text = if i >= 7 {
                                    "Long preview text that wraps to another line".to_string()
                                } else {
                                    i.to_string()
                                };
                                (i * 1000, text)
                            })
                            .collect(),
                        synced: true,
                        provider: "test".into(),
                    })),
                ),
                cx,
            );
            s.live.as_mut().unwrap().status.clock = Some((std::time::Instant::now(), 4.25, 1.));
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(
            spot.read_with(cx, |s, _| s.live.as_ref().unwrap().last_line),
            Some(4)
        );
        for id in ["preview-line-3", "preview-line-4", "preview-line-5"] {
            assert!(cx.debug_bounds(id).is_some());
        }
        assert!(cx.debug_bounds("preview-line-6").is_none());
        assert_eq!(cx.debug_bounds("preview-card").unwrap(), card);
        let short = cx.debug_bounds("preview-line-4").unwrap();
        spot.update(cx, |s, cx| {
            s.live.as_mut().unwrap().status.clock = Some((std::time::Instant::now(), 8.2, 1.));
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("preview-card").unwrap(), card);
        let wrapped = cx.debug_bounds("preview-line-8").unwrap();
        assert!(wrapped.size.height > short.size.height);
        assert_eq!(wrapped.center().y, short.center().y);
        click(cx, "expand-preview");
        assert!(
            cx.debug_bounds("lyrics-panel").is_some() && cx.debug_bounds("home-feed").is_some()
        );
        click(cx, "full-lyrics");
        assert!(
            cx.debug_bounds("lyrics-full").unwrap().size.width
                > cx.debug_bounds("lyrics-panel").unwrap().size.width
        );
        assert!(spot.read_with(cx, |s, _| s.now_track.is_none()
            && s.live.as_ref().unwrap().full_lyrics));
        click(cx, "close-lyrics");
        assert!(spot.read_with(cx, |s, _| s.now_track.is_some()
            && s.live.as_ref().unwrap().side_lyrics));
        click(cx, "close-lyrics");
        click(cx, "preview-text");
        assert!(spot.read_with(cx, |s, _| s.now_track.is_none()
            && s.live.as_ref().unwrap().full_lyrics));
        click(cx, "close-lyrics");
        assert!(cx.debug_bounds("preview-line-8").is_some());
        assert!(jobs.is_empty());
    }
    #[gpui::test]
    fn live_controls_and_stale_details(cx: &mut TestAppContext) {
        let (mut l, commands, jobs) = mock();
        l.profile = "Test".into();
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            s.page = Page::Home;
            l.frame(json!({"type":"auth_state","logged_in":true}), &mut s.player);
            l.frame(snapshot(), &mut s.player);
            s.live = Some(l);
            s
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            let center = cx.debug_bounds(id).unwrap().center();
            cx.simulate_click(center, Modifiers::default());
            cx.run_until_parked()
        };
        click(cx, "play");
        assert_eq!(commands.try_recv().unwrap(), command("pause"));
        assert!(spot.read_with(cx, |s, _| s.player.playing));
        let seek = cx.debug_bounds("seek").unwrap();
        cx.simulate_event(gpui::MouseDownEvent {
            button: gpui::MouseButton::Left,
            position: seek.center(),
            ..Default::default()
        });
        for step in 1..5 {
            cx.simulate_event(gpui::MouseMoveEvent {
                pressed_button: Some(gpui::MouseButton::Left),
                position: point(
                    seek.left() + seek.size.width * step as f32 / 5.,
                    seek.top() - px(50.),
                ),
                ..Default::default()
            });
        }
        assert!(commands.is_empty());
        cx.simulate_event(gpui::MouseUpEvent {
            button: gpui::MouseButton::Left,
            position: seek.center(),
            ..Default::default()
        });
        cx.run_until_parked();
        assert_eq!(commands.try_recv().unwrap()["position_ms"], 108000);
        assert!(commands.is_empty());
        click(cx, "now-cover");
        assert!(matches!(jobs.try_recv(),Ok(Request::Artist(uri,_)) if uri==URI));
        spot.update(cx, |s, cx| {
            s.reply(Reply::Artist(URI.into(), account::Card::default()), cx);
            cx.notify()
        });
        cx.run_until_parked();
        click(cx, "lyrics");
        assert!(matches!(jobs.try_recv(),Ok(Request::Lyrics(t,true)) if t.uri==URI));
        spot.update(cx, |s, cx| {
            s.reply(
                Reply::Lyrics(
                    URI.into(),
                    Ok(Some(account::Words {
                        colors: None,
                        lines: vec![(0, "Intro".into()), (10525, "Verse".into())],
                        synced: true,
                        provider: "test".into(),
                    })),
                ),
                cx,
            );
            cx.notify()
        });
        cx.run_until_parked();
        let line = cx.debug_bounds("lyric-1").unwrap();
        cx.simulate_event(ScrollWheelEvent {
            position: line.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-20.))),
            ..Default::default()
        });
        cx.run_until_parked();
        assert!(spot.read_with(cx, |s, _| s.lyric_motion.paused));
        click(cx, "resume-lyrics");
        assert!(spot.read_with(cx, |s, _| !s.lyric_motion.paused));
        click(cx, "lyric-1");
        assert_eq!(commands.try_recv().unwrap()["position_ms"], 10525);
        spot.update(cx,|s,cx|{
            assert_eq!(s.live.as_ref().unwrap().last_line,Some(1));
            s.live.as_mut().unwrap().frame(json!({"type":"track_changed","item":{"uri":"spotify:track:2JRo0gjbX4GrCqBYdRohoo"}}),&mut s.player);
            s.reply(Reply::Artist(URI.into(),account::Card::default()),cx);
            assert!(s.live.as_ref().unwrap().card.is_none());assert!(s.live.as_ref().unwrap().words.is_none());
        });
    }
    #[gpui::test]
    fn virtualized_desktop(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            p.tracks.resize(
                100000,
                Track {
                    seconds: 245,
                    ..Default::default()
                },
            );
            p.prefs.playlists[0].tracks = (0..100000).collect();
            p.upcoming = (0..100000).collect();
            let mut s = Spot::new(w, cx, p);
            s.queue = true;
            s
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("track-0").is_some());
        assert!(cx.debug_bounds("track-99999").is_none());
        assert!(cx.debug_bounds("queued-99999").is_none());
        let pos = cx.debug_bounds("track-0").unwrap().center();
        cx.simulate_event(ScrollWheelEvent {
            delta: ScrollDelta::Pixels(point(px(0.), px(-6000000.))),
            position: pos,
            ..Default::default()
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("track-99999").is_some());
        // GPUI retains old selector bounds. Check a row that was never visible.
        assert!(cx.debug_bounds("track-50000").is_none());
        let last = cx.debug_bounds("track-99999").unwrap();
        assert!(
            last.top() > px(100.) && last.bottom() < px(780.),
            "{last:?}"
        );
        spot.update(cx, |s, cx| {
            s.motion[Pane::Queue as usize].jump(f32::MAX);
            cx.notify()
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("queued-99999").is_some());
        assert!(cx.debug_bounds("queued-50000").is_none());
    }
    #[test]
    fn stream_quality_follows_the_current_recording() {
        let (mut live, _, _) = mock();
        let mut player = Player::demo();
        let mut v = snapshot();
        v["audio_quality"] = json!({"tier":"lossless","source_bit_depth":24});
        live.frame(v, &mut player);
        assert_eq!(live.status.quality, "Lossless · 24 bit");
        live.frame(json!({"type":"position_changed"}), &mut player);
        assert_eq!(live.status.quality, "Lossless · 24 bit");
        live.frame(snapshot(), &mut player);
        assert!(live.status.quality.is_empty());
    }
    #[gpui::test]
    fn playback_edits_wait_for_save_and_device_confirmation(cx: &mut TestAppContext) {
        use crate::playback::{Setting::*, Settings};
        let (mut live, _, jobs) = mock();
        live.status.name = "Spotvoreny".into();
        live.status.logged_in = true;
        live.metadata_ready = true;
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::demo());
            s.live = Some(live);
            s.page = Page::Settings;
            s
        });
        cx.simulate_resize(size(px(1360.), px(1080.)));
        cx.run_until_parked();
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            let pos = cx
                .debug_bounds(id)
                .unwrap_or_else(|| panic!("missing {id}"))
                .center();
            cx.simulate_click(pos, Modifiers::default());
            cx.run_until_parked();
        };
        click(cx, "settings-playback");
        let Ok(Request::Audio(key, name, id, changes)) = jobs.try_recv() else {
            panic!("no read")
        };
        assert_eq!(name, "Spotvoreny");
        assert!(id.is_empty() && changes.is_empty());
        let mut settings = Settings::demo();
        settings.device = "local".into();
        spot.update(cx, |s, cx| {
            s.reply(Reply::Audio(key, Ok(settings)), cx);
            cx.notify()
        });
        cx.run_until_parked();
        let layout = |cx: &mut VisualTestContext| {
            [
                "settings-body",
                "audio-footer",
                "quality-6",
                "audio-eq",
                "audio-crossfade",
                "audio-save",
            ]
            .map(|id| cx.debug_bounds(id).unwrap())
        };
        let before = layout(cx);
        click(cx, "audio-crossfade");
        assert_eq!(before, layout(cx));
        click(cx, "quality-6");
        click(cx, "audio-normalize");
        click(cx, "audio-cancel");
        assert!(spot.read_with(cx, |s, _| s.audio.changes().is_empty()));
        click(cx, "quality-6");
        click(cx, "audio-eq");
        assert_eq!(before, layout(cx));
        let band = cx.debug_bounds("eq-60").unwrap();
        cx.simulate_click(
            point(band.center().x, band.top() + px(24.)),
            Modifiers::default(),
        );
        cx.run_until_parked();
        assert!(jobs.is_empty());
        click(cx, "audio-save");
        assert_eq!(before, layout(cx));
        let Ok(Request::Audio(key, _, device, changes)) = jobs.try_recv() else {
            panic!("no save")
        };
        assert_eq!(device, "local");
        assert_eq!(changes, [Quality(6), Equalizer(true), Gain(0, 6.)]);
        spot.update(cx, |s, cx| {
            s.reply(Reply::Audio(key.wrapping_add(1), Ok(Settings::demo())), cx);
            assert_eq!(s.audio.pending, Some(key));
            s.reply(Reply::Audio(key, Err("failed")), cx);
            assert_eq!(s.audio.error, Some("failed"));
            assert!(s.audio.saved.fields.contains(&Quality(4)));
            assert_eq!(s.audio.changes(), changes);
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(before, layout(cx));
    }
    #[gpui::test]
    fn settings_connections_and_compact_layout(cx: &mut TestAppContext) {
        use crate::{Command, ui::SettingsTab};
        let (mut live, _, _) = mock();
        live.profile = "A long Spotify profile name ".repeat(4);
        live.user_id = "listener".into();
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::demo());
            s.live = Some(live);
            s.page = Page::Home;
            s.dispatch(Command::SettingsTab(SettingsTab::Connections), w, cx);
            s
        });
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            let pos = cx.debug_bounds(id).unwrap().center();
            cx.simulate_click(pos, Modifiers::default());
            cx.run_until_parked();
        };
        for width in [760., 940., 1080., 1360.] {
            cx.simulate_resize(size(px(width), px(860.)));
            cx.run_until_parked();
            let page = cx.debug_bounds("settings-page").unwrap();
            let mut end = page.left();
            for id in [
                "settings-general",
                "settings-playback",
                "settings-visualizer",
                "settings-connections",
                "settings-keyboard",
            ] {
                let b = cx.debug_bounds(id).unwrap();
                assert!(
                    b.left() >= end && b.right() < page.right(),
                    "{width}: {id}: {b:?} in {page:?}"
                );
                end = b.right();
            }
            for id in [
                "renew",
                "logout-page",
                "link-session",
                "settings-device",
                "settings-key-open",
                "settings-key-paste",
                "settings-update",
            ] {
                if id.starts_with("settings-")
                    && id != "settings-device"
                    && std::env::var_os("SPOTVORENY_SOLOIST_ADDR").is_some()
                {
                    continue;
                }
                let b = cx.debug_bounds(id).unwrap();
                assert!(
                    b.left() >= page.left() && b.right() < page.right(),
                    "{width}: {id}: {b:?} in {page:?}"
                );
            }
            assert!(
                cx.debug_bounds("renew").unwrap().right()
                    < cx.debug_bounds("logout-page").unwrap().left()
            );
        }
        click(cx, "settings-general");
        let dense = spot.read_with(cx, |s, _| s.player.prefs.settings.dense);
        click(cx, "dense-setting");
        assert_ne!(
            dense,
            spot.read_with(cx, |s, _| s.player.prefs.settings.dense)
        );
        click(cx, "settings-connections");
        click(cx, "settings-close");
        assert_eq!(spot.read_with(cx, |s, _| s.page), Page::Home);
    }
    #[gpui::test]
    fn language_switch_updates_login_and_refetches_only_home(cx: &mut TestAppContext) {
        use crate::{Target, i18n::Language::*};
        let (live, _, jobs) = mock();
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            s.live = Some(live);
            s.page = Page::Home;
            s.web.stage = super::Setup::Account;
            s
        });
        cx.simulate_resize(size(px(760.), px(490.)));
        cx.run_until_parked();
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            let pos = cx.debug_bounds(id).unwrap().center();
            cx.simulate_click(pos, Modifiers::default());
            cx.run_until_parked()
        };
        click(cx, "language-picker");
        cx.simulate_keystrokes("e n");
        click(cx, "language-en");
        assert_eq!(
            spot.read_with(cx, |s, _| s.page_title(Page::Home).to_owned()),
            "Home"
        );
        assert!(jobs.is_empty());
        cx.simulate_resize(size(px(1360.), px(910.)));
        spot.update(cx, |s, cx| {
            let l = s.live.as_mut().unwrap();
            l.metadata_ready = true;
            l.profile = "Test".into();
            s.web.stage = super::Setup::Player;
            s.change(Page::Settings, cx);
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "language-picker");
        cx.simulate_keystrokes("u k");
        click(cx, "language-uk");
        assert!(matches!(
            jobs.try_recv(),
            Ok(Request::Discover(Target::Home(Uk), 0, None))
        ));
        assert!(jobs.is_empty());
        spot.read_with(cx, |s, _| {
            assert_eq!(s.page_title(Page::Home), "Головна");
            assert!(!s.player.catalog.current(Target::Home(En)));
            assert_eq!(s.player.prefs.settings.language, Uk);
        });
    }
    #[gpui::test]
    fn standalone_login(cx: &mut TestAppContext) {
        cx.update(crate::input::bind);
        let (l, _commands, jobs) = mock();
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            s.live = Some(l);
            s.page = Page::Home;
            s.web.stage = super::Setup::Account;
            s
        });
        cx.simulate_resize(size(px(760.), px(490.)));
        cx.run_until_parked();
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            let pos = cx.debug_bounds(id).unwrap().center();
            cx.simulate_click(pos, Modifiers::default());
            cx.run_until_parked()
        };
        assert!(cx.debug_bounds("profile").is_none());
        assert!(cx.debug_bounds("playlists").is_none());
        assert!(jobs.is_empty());
        assert!(cx.debug_bounds("authorize").unwrap().bottom() <= px(490.));
        assert!(cx.debug_bounds("web-id").unwrap().top() > px(0.));
        click(cx, "copy-redirect");
        assert_eq!(
            cx.update(|_, cx| cx.read_from_clipboard().and_then(|i| i.text()))
                .as_deref(),
            Some(crate::auth::DEFAULT_URI)
        );
        click(cx, "authorize");
        assert!(jobs.is_empty());
        click(cx, "web-id");
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("0123456789abcdef0123456789abcdef");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("mock-secret");
        cx.simulate_keystrokes("tab ctrl-a");
        cx.simulate_input("http://127.0.0.1:9812/custom/path");
        click(cx, "authorize");
        let Ok(Request::Login(settings, mut cancel)) = jobs.try_recv() else {
            panic!("missing login request")
        };
        assert_eq!(settings.redirect, "http://127.0.0.1:9812/custom/path");
        assert!(spot.read_with(cx, |s, cx| s.web.secret.read(cx).content.is_empty()));
        cx.simulate_keystrokes("escape");
        assert!(cancel.try_recv().is_ok());
    }
    fn identity() -> account::Identity {
        account::Identity {
            id: "test".into(),
            name: "Test".into(),
            avatar: String::new(),
            url: None,
        }
    }

    #[gpui::test]
    fn setup_hands_the_existing_session_to_one_player_window(cx: &mut TestAppContext) {
        use super::Setup;
        let (mut l, commands, jobs) = mock();
        l.frame(
            json!({"type":"auth_state", "logged_in":true}),
            &mut Player::empty(),
        );
        let (audio_tx, audio) = tokio::sync::watch::channel(None);
        let (root, cx) = cx.add_window_view(move |w, cx| {
            use gpui::AppContext;
            let spot = cx.new(|cx| {
                let mut s = Spot::new(w, cx, Player::empty());
                s.live = Some(l);
                s.page = Page::Home;
                s.web.stage = Setup::Account;
                s.reply(Reply::Profile(identity(), false), cx);
                s
            });
            crate::ui::PlayerWindow::new(spot, Some(audio))
        });
        let spot = root.read_with(cx, |root, _| root.spot.clone());
        drop(root);
        cx.simulate_resize(size(px(760.), px(490.)));
        cx.run_until_parked();
        assert_eq!(
            cx.window_title().as_deref(),
            Some("Налаштування · Spotvoreny")
        );
        let initial = cx.windows()[0];
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            let pos = cx.debug_bounds(id).unwrap().center();
            cx.simulate_click(pos, Modifiers::default());
            cx.run_until_parked()
        };
        assert_eq!(spot.read_with(cx, |s, _| s.web.stage), Setup::Connections);
        assert!(cx.debug_bounds("soloist-key").is_none());
        assert!(cx.debug_bounds("playlists").is_none());
        assert!(cx.debug_bounds("finish-setup").is_none());
        assert!(cx.debug_bounds("link-session").unwrap().bottom() <= px(490.));
        cx.simulate_keystrokes("space ctrl-k");
        assert!(commands.is_empty());
        jobs.drain().for_each(drop);
        click(cx, "link-session");
        let Request::Session(mut cancel) = jobs.try_recv().unwrap() else {
            panic!("no session request")
        };
        cx.simulate_keystrokes("escape");
        assert!(cancel.try_recv().is_ok());
        spot.update(cx, |s, cx| {
            s.reply(Reply::LoginFailed("Cancelled"), cx);
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("finish-setup").is_none());
        click(cx, "link-session");
        assert!(matches!(jobs.try_recv(), Ok(Request::Session(_))));
        spot.update(cx, |s, cx| {
            s.reply(Reply::SessionReady, cx);
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("finish-setup").unwrap().bottom() <= px(490.));
        click(cx, "finish-setup");
        assert_eq!(cx.windows().len(), 1);
        assert!(!audio_tx.is_closed());
        assert!(initial != cx.windows()[0]);
        assert!(spot.read_with(&cx.cx, |s, _| {
            s.web.stage == Setup::Player
                && s.page == Page::Home
                && s.live
                    .as_ref()
                    .is_some_and(|l| l.metadata_ready && l.status.logged_in)
        }));
        assert!(commands.is_empty());
    }

    #[gpui::test]
    fn setup_submits_soloist_key_only_once(cx: &mut TestAppContext) {
        use super::Setup;
        if std::env::var_os("SPOTVORENY_SOLOIST_ADDR").is_some() {
            return;
        }
        cx.update(crate::input::bind);
        let (mut l, commands, _) = mock();
        let (engine, rx) = flume::unbounded();
        l.link.engine = engine;
        l.profile = "Test".into();
        l.metadata_ready = true;
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            s.live = Some(l);
            s.web.stage = Setup::Connections;
            s
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            let pos = cx.debug_bounds(id).unwrap().center();
            cx.simulate_click(pos, Modifiers::default());
            cx.run_until_parked()
        };
        click(cx, "soloist-key");
        cx.simulate_input("bad key");
        click(cx, "apply-key");
        assert!(rx.is_empty());
        click(cx, "soloist-key");
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("mock-soloist-key");
        click(cx, "finish-setup");
        assert!(spot.read_with(cx, |s, _| s.web.stage == Setup::Connections
            && s.web.key_error.is_some()));
        click(cx, "apply-key");
        assert!(matches!(rx.try_recv(),Ok(soloist::Control::Key(key)) if key=="mock-soloist-key"));
        assert!(spot.read_with(cx, |s, cx| s.web.key_pending
            && s.web.soloist.read(cx).content.is_empty()));
        assert!(rx.is_empty() && commands.is_empty());
    }

    #[gpui::test]
    fn offline_restore_offers_retry_and_browser_without_resetting_setup(cx: &mut TestAppContext) {
        use super::Setup;
        let (l, _, jobs) = mock();
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            s.live = Some(l);
            s.web.stage = Setup::Restoring;
            s.page = Page::Home;
            s.reply(
                Reply::Connection(Some(crate::auth::SessionIssue::Offline)),
                cx,
            );
            s
        });
        cx.simulate_resize(size(px(760.), px(490.)));
        cx.run_until_parked();
        assert_eq!(spot.read_with(cx, |s, _| s.web.stage), Setup::Restoring);
        assert!(cx.debug_bounds("restore-login").unwrap().bottom() <= px(490.));
        let pos = cx.debug_bounds("retry-session").unwrap().center();
        cx.simulate_click(pos, Modifiers::default());
        cx.run_until_parked();
        assert!(matches!(jobs.try_recv(), Ok(Request::RetrySession)));
        cx.simulate_click(pos, Modifiers::default());
        cx.run_until_parked();
        assert!(jobs.is_empty());
        assert!(spot.read_with(cx, |s, _| s.live.as_ref().unwrap().retrying));
        spot.update(cx, |s, cx| s.reply(Reply::Profile(identity(), true), cx));
        assert_eq!(spot.read_with(cx, |s, _| s.web.stage), Setup::Player);
        assert!(spot.read_with(cx, |s, _| s.live.as_ref().unwrap().issue.is_none()));
    }

    #[gpui::test]
    fn restored_web_login_cannot_skip_librespot(cx: &mut TestAppContext) {
        use super::{Command, Setup};
        let (l, _, jobs) = mock();
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            s.live = Some(l);
            s.web.stage = Setup::Restoring;
            s.reply(Reply::Profile(identity(), false), cx);
            s
        });
        cx.simulate_resize(size(px(760.), px(490.)));
        cx.run_until_parked();
        assert_eq!(spot.read_with(cx, |s, _| s.web.stage), Setup::Connections);
        assert!(cx.debug_bounds("finish-setup").is_none());
        cx.update(|w, cx| {
            spot.update(cx, |s, cx| s.dispatch(Command::FinishSetup, w, cx));
        });
        assert_eq!(spot.read_with(cx, |s, _| s.web.stage), Setup::Connections);
        jobs.drain().for_each(drop);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(matches!(jobs.try_recv(), Ok(Request::Session(_))));
        assert_eq!(spot.read_with(cx, |s, _| s.web.stage), Setup::Connections);
    }

    #[gpui::test]
    fn restored_account_with_librespot_skips_setup(cx: &mut TestAppContext) {
        use super::Setup;
        let (l, _, _) = mock();
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            s.live = Some(l);
            s.web.stage = Setup::Restoring;
            s.page = Page::Home;
            s.reply(Reply::Profile(identity(), true), cx);
            s
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        assert_eq!(spot.read_with(cx, |s, _| s.web.stage), Setup::Player);
        assert!(cx.debug_bounds("setup-window").is_none());
        assert!(cx.debug_bounds("profile").is_some());
    }

    #[gpui::test]
    fn mix_loads_only_visible_tracks_and_shares_bpm_and_key(cx: &mut TestAppContext) {
        use crate::mix::{Attributes, Column, Data, Part};
        let (mut live, _, jobs) = mock();
        live.metadata_ready = true;
        live.profile = "test".into();
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut p = Player::demo();
            p.prefs.settings.disable_now_playing = true;
            for (i, t) in p.tracks.iter_mut().enumerate() {
                t.uri = format!("spotify:track:{i:022}")
            }
            p.prefs.playlists[0].tracks = (0..100).map(|i| (i / 2) % p.tracks.len()).collect();
            let mut s = Spot::new(w, cx, p);
            s.live = Some(live);
            s
        });
        cx.simulate_resize(size(px(1920.), px(860.)));
        cx.run_until_parked();
        assert!(jobs.is_empty());
        spot.update(cx, |s, cx| {
            s.player.prefs.settings.columns.toggle(Column::Key);
            s.player.prefs.settings.columns.toggle(Column::Bpm);
            cx.notify()
        });
        cx.run_until_parked();
        let Request::Mix(request) = jobs.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(request.part, Part::Attributes);
        assert!((1..10).contains(&request.uris.len()));
        let mut ids = request.uris.clone();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), request.uris.len());
        spot.update(cx, |s, cx| {
            s.reply(
                Reply::Mix(
                    ids.into_iter()
                        .map(|u| (u, Data::Attributes(Attributes::default())))
                        .collect(),
                    true,
                ),
                cx,
            );
            cx.notify()
        });
        cx.run_until_parked();
        assert!(jobs.is_empty());
        spot.update(cx, |s, cx| {
            s.player.prefs.settings.columns.toggle(Column::Waveform);
            cx.notify()
        });
        cx.run_until_parked();
        let Request::Mix(request) = jobs.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(request.part, Part::Waveform);
        spot.update(cx, |s, cx| {
            s.reply(
                Reply::Mix(
                    request
                        .uris
                        .into_iter()
                        .map(|u| (u, Data::Waveform(vec![[225, 136, 51]; 180])))
                        .collect(),
                    true,
                ),
                cx,
            );
            cx.notify()
        });
        cx.run_until_parked();
        assert!(jobs.is_empty());
    }

    #[gpui::test]
    fn bpm_sort_waits_for_all_batches_without_loading_other_columns(cx: &mut TestAppContext) {
        use crate::mix::{Attributes, Column, Data, Part};
        let (mut live, _, jobs) = mock();
        live.metadata_ready = true;
        live.profile = "test".into();
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut p = Player::demo();
            p.prefs.settings.disable_now_playing = true;
            p.prefs.settings.columns.toggle(Column::Bpm);
            p.tracks = (0..60)
                .map(|id| Track {
                    uri: format!("spotify:track:{id:022}"),
                    title: id.to_string(),
                    ..Default::default()
                })
                .collect();
            p.prefs.playlists[0].tracks = (0..60).collect();
            let mut s = Spot::new(w, cx, p);
            s.live = Some(live);
            s
        });
        cx.simulate_resize(size(px(1640.), px(860.)));
        cx.run_until_parked();
        let header = cx.debug_bounds("column-Bpm").unwrap();
        cx.simulate_click(header.center(), Modifiers::default());
        cx.run_until_parked();
        let mut seen = std::collections::HashSet::new();
        while let Ok(job) = jobs.try_recv() {
            let Request::Mix(job) = job else { panic!() };
            assert_eq!(job.part, Part::Attributes);
            assert!((1..=crate::mix::BATCH_SIZE).contains(&job.uris.len()));
            let rows = job
                .uris
                .into_iter()
                .map(|uri| {
                    assert!(seen.insert(uri.clone()));
                    let id = account::track_id(&uri).unwrap().parse::<u16>().unwrap();
                    (
                        uri,
                        Data::Attributes(Attributes {
                            bpm: Some(150 - id),
                            key: None,
                        }),
                    )
                })
                .collect();
            spot.update(cx, |s, cx| {
                s.reply(Reply::Mix(rows, true), cx);
                cx.notify()
            });
            cx.run_until_parked();
            if seen.len() < 60 {
                assert_eq!(spot.read_with(cx, |s, _| s.rows[0]), 0)
            }
        }
        assert_eq!(seen.len(), 60);
        spot.read_with(cx, |s, _| {
            assert_eq!(s.rows, (0..60).rev().collect::<Vec<_>>())
        });
    }

    #[gpui::test]
    fn headers_scroll_across_the_cell_but_sort_only_on_the_label(cx: &mut TestAppContext) {
        use crate::model::Sort;
        let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, Player::demo()));
        cx.simulate_resize(size(px(1840.), px(860.)));
        cx.run_until_parked();
        for (cell, column, sort) in [
            ("column-cell-Title", "column-Title", Sort::Title),
            ("column-cell-Album", "column-Album", Sort::Album),
            ("column-cell-Date", "column-Date", Sort::Date),
            ("column-cell-Duration", "column-Duration", Sort::Duration),
        ] {
            let bounds = cx.debug_bounds(cell).unwrap();
            assert!(bounds.size.height >= px(43.));
            let pos = point(bounds.right() - px(4.), bounds.top() + px(4.));
            cx.simulate_event(ScrollWheelEvent {
                delta: ScrollDelta::Pixels(point(px(0.), px(-460.))),
                position: pos,
                ..Default::default()
            });
            cx.run_until_parked();
            let pinned = cx.debug_bounds(cell).unwrap();
            assert!(pinned.top() < bounds.top());
            let corner = point(pinned.right() - px(4.), pinned.bottom() - px(4.));
            cx.simulate_event(ScrollWheelEvent {
                delta: ScrollDelta::Pixels(point(px(0.), px(-65.))),
                position: corner,
                ..Default::default()
            });
            cx.run_until_parked();
            spot.read_with(cx, |s, _| assert_eq!(s.motion[0].y, 525.));
            let previous = spot.read_with(cx, |s, _| s.sort);
            cx.simulate_click(corner, Modifiers::default());
            cx.run_until_parked();
            spot.read_with(cx, |s, _| {
                assert_eq!(s.sort, previous);
                assert_eq!(s.motion[0].y, 525.);
            });
            let label = cx.debug_bounds(column).unwrap();
            assert!(label.size.height < px(22.) && label.size.width < pinned.size.width);
            cx.simulate_mouse_move(label.center(), None, Modifiers::default());
            cx.run_until_parked();
            assert_eq!(cx.debug_bounds(column).unwrap(), label);
            if sort != Sort::Duration {
                assert!(
                    cx.debug_bounds("highlighted-sort")
                        .unwrap()
                        .contains(&label.center())
                );
            }
            cx.simulate_click(label.center(), Modifiers::default());
            cx.run_until_parked();
            spot.read_with(cx, |s, _| {
                assert_eq!(s.sort, sort);
                assert!(s.selected.is_none());
            });
        }
    }

    #[gpui::test]
    fn large_scroll_jump_only_mounts_the_visible_tracks(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            p.prefs.playlists[0].tracks = (0..100_000).map(|i| i % p.tracks.len()).collect();
            Spot::new(w, cx, p)
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        let row = cx.debug_bounds("track-0").unwrap();
        let stride = row.size.height;
        // Place row 50,000 below the app bar, pinned playlist and column labels.
        let first = 50_000;
        let delta = row.top() - px(64. + 64. + 45.) + stride * first as f32;
        cx.simulate_event(ScrollWheelEvent {
            delta: ScrollDelta::Pixels(point(px(0.), -delta)),
            position: row.center(),
            ..Default::default()
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("row-play-49999").is_none());
        assert!(cx.debug_bounds("row-play-50012").is_none());
        let pos = cx.debug_bounds("row-play-50000").unwrap().center();
        cx.simulate_click(pos, Modifiers::default());
        cx.run_until_parked();
        spot.read_with(cx, |s, _| assert_eq!(s.player.current, s.rows[first]));
    }

    #[gpui::test]
    #[ignore = "local page timing, run with --ignored --nocapture"]
    fn page_timing(cx: &mut TestAppContext) {
        let (spot, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            p.prefs.playlists[0].tracks = (0..500).map(|i| i % p.tracks.len()).collect();
            Spot::new(w, cx, p)
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        let mut times = Vec::new();
        for page in [Page::Home, Page::List(0), Page::Liked, Page::Settings]
            .into_iter()
            .cycle()
            .take(80)
        {
            let start = std::time::Instant::now();
            spot.update(cx, |s, cx| {
                s.go(page, cx);
                cx.notify();
            });
            cx.run_until_parked();
            times.push(start.elapsed());
        }
        times.sort();
        eprintln!(
            "GPUI page change median {:?}, p95 {:?}",
            times[40], times[76]
        );
    }

    #[gpui::test]
    #[ignore = "local timing, run with --ignored --nocapture"]
    fn scroll_timing(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|w, cx| {
            let mut p = Player::demo();
            p.prefs.playlists[0].tracks = (0..100_000).map(|i| i % p.tracks.len()).collect();
            Spot::new(w, cx, p)
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        let pos = cx.debug_bounds("track-0").unwrap().center();
        let mut times = Vec::new();
        for _ in 0..120 {
            let now = std::time::Instant::now();
            cx.simulate_event(ScrollWheelEvent {
                delta: ScrollDelta::Pixels(point(px(0.), px(-20.))),
                position: pos,
                ..Default::default()
            });
            cx.run_until_parked();
            times.push(now.elapsed());
        }
        times.sort();
        eprintln!(
            "GPUI scroll update median {:?}, p95 {:?}",
            times[60], times[114]
        );
    }
    #[test]
    fn paused_smart_shuffle_waits_for_resume_and_preserves_a_recommendation() {
        let (mut l, commands, jobs) = mock();
        l.user_id = "me".into();
        l.metadata_ready = true;
        l.status.logged_in = true;
        let mut p = Player::demo();
        p.current = 1;
        p.playing = false;
        p.position = 17;
        p.shuffle = false;
        p.source = Page::List(0);
        let page = p.source;
        for (i, t) in p.tracks.iter_mut().enumerate() {
            t.uri = format!("spotify:track:{i:022}");
        }
        let list = &mut p.prefs.playlists[0];
        list.uri = "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M".into();
        list.tracks = vec![1, 2, 3];
        list.owner_id = "another".into();
        assert!(!l.owned(&p, page));
        p.prefs.playlists[0].owner_id = l.user_id.clone();
        assert!(l.owned(&p, page));
        p.tracks[2].playable = Some(false);
        l.toggle_mix(&p, page, false);
        assert!(l.smart.order(&p, page).is_some());
        assert!(commands.is_empty() && jobs.is_empty());
        assert!(l.resume_mix(&p, page));
        let Ok(Request::Play(_, _, body)) = jobs.try_recv() else {
            panic!("no resume")
        };
        assert_eq!(body["position_ms"], 17000);
        assert_eq!(body["uris"][0], p.track().uri);
        assert_eq!(body["uris"][1], p.tracks[3].uri);
        assert_eq!(body["uris"].as_array().unwrap().len(), 2);
        assert!(!l.resume_mix(&p, page));
        p.current = 4;
        p.playing = true;
        l.toggle_mix(&p, page, false);
        let Ok(Request::Play(_, _, linear)) = jobs.try_recv() else {
            panic!("no new queue")
        };
        assert_eq!(linear["uris"][0], p.track().uri);
        assert_eq!(linear["uris"][1], p.tracks[1].uri);
        assert_eq!(linear["uris"][2], p.tracks[3].uri);
        assert_eq!(linear["position_ms"], 17000);
        assert!(l.smart.order(&p, page).is_none());
    }
    #[gpui::test]
    fn smart_shuffle_uses_temporary_rows_and_preserves_playback(cx: &mut TestAppContext) {
        let (mut l, commands, jobs) = mock();
        l.profile = "Test".into();
        l.user_id = "me".into();
        l.metadata_ready = true;
        let (spot,cx)=cx.add_window_view(move|w,cx|{
            let mut p=Player::demo();
            for (i,t) in p.tracks.iter_mut().enumerate(){t.uri=format!("spotify:track:{i:022}");l.index.insert(t.uri.clone(),i);}
            let list=&mut p.prefs.playlists[0];
            list.uri="spotify:playlist:37i9dQZF1DXcBWIGoYBM5M".into();
            list.owner_id="me".into();
            list.tracks=vec![1,2,2,3,4,5];
            p.source=Page::Home;
            p.prefs.settings.disable_now_playing=true;
            p.shuffle=false;
            l.frame(json!({"type":"auth_state","logged_in":true,"device_name":"Spotvoreny","is_active":true}),&mut p);
            let mut s=Spot::new(w,cx,p);
            s.live=Some(l);s
        });
        cx.simulate_resize(size(px(1360.), px(1080.)));
        cx.run_until_parked();
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            let pos = cx
                .debug_bounds(id)
                .unwrap_or_else(|| panic!("missing {id}"))
                .center();
            cx.simulate_click(pos, Modifiers::default());
            cx.run_until_parked();
        };
        click(cx, "mix");
        let Ok(Request::Smart(stale, _)) = jobs.try_recv() else {
            panic!("no recommendation request")
        };
        click(cx, "mix");
        click(cx, "mix");
        let Ok(Request::Smart(key, _)) = jobs.try_recv() else {
            panic!("no second request")
        };
        spot.update(cx, |s, cx| {
            s.reply(Reply::Smart(stale, vec![]), cx);
            assert!(s.live.as_ref().unwrap().smart.loading(&s.player, s.page));
            let suggestions = [1, 6, 6, 7].map(|i| s.player.tracks[i].clone()).to_vec();
            s.reply(Reply::Smart(key, suggestions), cx);
            cx.notify();
        });
        cx.run_until_parked();
        assert!(jobs.is_empty() && commands.is_empty());
        assert!(cx.debug_bounds("smart-track-3").is_some());
        spot.read_with(cx, |s, _| {
            assert_eq!(s.rows.len(), 8);
            assert_eq!((s.rows[3], s.rows[7]), (6, 7));
            assert_eq!(s.rows.iter().filter(|&&id| id == 2).count(), 2);
            assert_eq!(s.player.prefs.playlists[0].tracks, [1, 2, 2, 3, 4, 5]);
        });
        click(cx, "row-play-3");
        let Ok(Request::Play(Page::List(0), _, body)) = jobs.try_recv() else {
            panic!("missing mixed playback")
        };
        assert_eq!(body["uris"][0], format!("spotify:track:{:022}", 6));
        assert_eq!(body["uris"].as_array().unwrap().len(), 5);
        spot.update(cx, |s, cx| {
            s.player.current = 2;
            s.player.position = 42;
            s.player.playing = true;
            s.player.source = Page::List(0);
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "shuffle");
        let Ok(Request::Play(Page::List(0), _, normal)) = jobs.try_recv() else {
            panic!("missing ordinary shuffle")
        };
        assert_eq!(normal["position_ms"], 42000);
        assert_eq!(normal["uris"].as_array().unwrap().len(), 6);
        click(cx, "mix");
        let Ok(Request::Play(Page::List(0), _, original)) = jobs.try_recv() else {
            panic!("missing original context")
        };
        assert!(original["context_uri"].is_string());
        assert_eq!(original["offset"]["position"], 1);
        spot.read_with(cx, |s, _| assert_eq!(s.rows, [1, 2, 2, 3, 4, 5]));
    }
    #[gpui::test]
    fn list_playback_preserves_context_and_order(cx: &mut TestAppContext) {
        let (mut l, commands, jobs) = mock();
        l.profile = "Test".into();
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut p = Player::demo();
            for (i, t) in p.tracks.iter_mut().enumerate() {
                t.uri = format!("spotify:track:{i:022}");
            }
            p.prefs.playlists[0].uri = "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M".into();
            p.prefs.liked = vec![7, 3, 1, 6];
            p.source = Page::Home;
            let auth = json!({"type":"auth_state","logged_in":true,
                "device_name":"Spotvoreny","is_active":true});
            l.frame(auth, &mut p);
            let mut s = Spot::new(w, cx, p);
            s.player.prefs.settings.disable_now_playing = true;
            s.live = Some(l);
            s
        });
        cx.simulate_resize(size(px(1360.), px(860.)));
        cx.run_until_parked();
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            let center = cx.debug_bounds(id).unwrap().center();
            cx.simulate_click(center, Modifiers::default());
            cx.run_until_parked()
        };
        cx.simulate_keystrokes("ctrl-r");
        assert!(
            matches!(jobs.try_recv(),Ok(Request::Refresh(account::Collection::List(id))) if id=="37i9dQZF1DXcBWIGoYBM5M")
        );
        click(cx, "track-2");
        assert!(jobs.is_empty() && commands.is_empty());
        click(cx, "row-play-2");
        let Request::Play(Page::List(0), device, body) = jobs.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(device, "Spotvoreny");
        assert_eq!(
            body,
            json!({"context_uri":"spotify:playlist:37i9dQZF1DXcBWIGoYBM5M","offset":{"uri":"spotify:track:0000000000000000000002"}})
        );
        click(cx, "start");
        assert_eq!(
            commands.try_recv().unwrap(),
            json!({"type":"command","command":"play","uri":"spotify:playlist:37i9dQZF1DXcBWIGoYBM5M"})
        );
        click(cx, "liked");
        cx.simulate_keystrokes("ctrl-r");
        assert!(matches!(
            jobs.try_recv(),
            Ok(Request::Refresh(account::Collection::Liked))
        ));
        click(cx, "start");
        let Request::Play(Page::Liked, _, body) = jobs.try_recv().unwrap() else {
            panic!()
        };
        let uris = spot.read_with(cx, |s, _| {
            s.player
                .prefs
                .liked
                .iter()
                .map(|&id| s.player.tracks[id].uri.clone())
                .collect::<Vec<_>>()
        });
        assert_eq!(body, json!({"uris":uris}));
        click(cx, "row-play-1");
        let Request::Play(Page::Liked, _, body) = jobs.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(body, json!({"uris":&uris[1..]}));
        assert!(commands.is_empty());
        spot.update(cx, |s, _| s.live.as_mut().unwrap().loading_liked = true);
        click(cx, "start");
        assert!(jobs.is_empty());
        spot.update(cx, |s, cx| {
            let last = Track {
                uri: URI.into(),
                title: "Last".into(),
                seconds: 120,
                ..Default::default()
            };
            s.reply(
                Reply::Tracks(account::Collection::Liked, 4, vec![last], vec![], true),
                cx,
            );
        });
        let Request::Play(Page::Liked, _, body) = jobs.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(body["uris"][4], URI);
    }
}
