use super::*;
use account::{Collection, Reply, Request, items, string};
use serde_json::Value;
use soloist::{Control, Event, command, with};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq)]
pub enum Panel {
    Artist,
    Lyrics,
}
pub struct Live {
    pub link: soloist::Link,
    pub status: soloist::Status,
    api: flume::Sender<Request>,
    index: HashMap<String, Id>,
    pub profile: String,
    pub busy: bool,
    cancel: Option<tokio::sync::oneshot::Sender<()>>,
    pub results: Option<(String, Vec<Id>)>,
    pub panel: Option<Panel>,
    pub card: Option<account::Card>,
    pub words: Option<account::Words>,
    pub loading: bool,
    pub last_line: Option<usize>,
    pub loading_list: Option<String>,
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
        artist_id: creators[0]["entity"]["uri"]
            .as_str()
            .and_then(|s| s.strip_prefix("spotify:artist:"))
            .unwrap_or_default()
            .into(),
        album: string(&d["parent"]["entity"]["decorations"]["identity"]["name"]),
        seconds: (d["playback"]["duration_ms"].as_u64().unwrap_or_default() / 1000).max(1) as u32,
        image,
        ..Default::default()
    })
}
impl Live {
    fn new(link: soloist::Link, api: flume::Sender<Request>) -> Self {
        Self {
            link,
            api,
            index: HashMap::new(),
            profile: String::new(),
            cancel: None,
            busy: false,
            status: Default::default(),
            results: None,
            panel: None,
            words: None,
            card: None,
            loading: false,
            last_line: None,
            loading_list: None,
        }
    }

    fn login(&mut self, login: auth::Login) {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.cancel = Some(tx);
        self.busy = true;
        self.request(Request::Login(login, rx));
    }
    pub fn request(&self, job: Request) {
        let _ = self.api.send(job);
    }
    pub fn list_id(&self, p: &Player, i: usize) -> String {
        p.prefs.playlists[i]
            .uri
            .trim_start_matches("spotify:playlist:")
            .into()
    }
    fn intern(&mut self, p: &mut Player, mut t: Track) -> Id {
        if let Some(&id) = self.index.get(&t.uri) {
            let existing = &mut p.tracks[id];
            if t.title.is_empty() {
                return id;
            }
            if t.date.is_empty() {
                t.date = existing.date.clone()
            }
            if t.image.is_empty() {
                t.image = existing.image.clone()
            }
            if t.artist.is_empty() {
                t.artist = existing.artist.clone()
            }
            if t.artist_id.is_empty() {
                t.artist_id = existing.artist_id.clone()
            }
            if t.album.is_empty() {
                t.album = existing.album.clone()
            }
            if t.seconds == 1 {
                t.seconds = existing.seconds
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
    fn socket(&self, msg: Value) -> bool {
        self.status.logged_in && self.link.socket.try_send(msg).is_ok()
    }
    fn details(&mut self, t: &Track) {
        self.last_line = None;
        self.loading = false;
        if t.uri.is_empty() || self.profile.is_empty() {
            return;
        }
        let request = match self.panel {
            Some(Panel::Artist) => Request::Artist(t.uri.clone(), t.artist_id.clone()),
            Some(Panel::Lyrics) => Request::Lyrics(t.uri.clone()),
            None => return,
        };
        self.loading = true;
        self.request(request)
    }
    fn frame(&mut self, v: Value, p: &mut Player) {
        let status = &mut self.status;
        if let Some(active) = v["is_active"].as_bool() {
            status.active = active
        }
        if let Some(name) = v["device_name"].as_str() {
            status.name = name.into()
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
                p.playing = false;
                p.position = 0;
                p.current = 0;
                p.upcoming.clear();
                status.clock = None;
                self.words = None;
                self.card = None
            }
        }
        if let Some(playing) = v["status"].as_str() {
            if (playing == "playing") != p.playing
                && let Some(ms) = status.millis(p.playing)
            {
                status.clock = Some((std::time::Instant::now(), ms as f64 / 1000., 1.));
                p.position = ((ms / 1000) as u32).min(p.track().seconds)
            }
            p.playing = playing == "playing";
            if playing == "idle" {
                p.position = 0;
                status.clock = None
            }
        }
        if let Some(vol) = v["volume"].as_f64() {
            p.volume = (vol / 100.).clamp(0., 1.) as f32
        }
        if let Some(q) = v["audio_quality"]["tier"].as_str() {
            status.quality = q.into()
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
        if let Some(uri) = v["context"]["uri"].as_str() {
            status.context = uri.into();
            if let Some(i) = p.prefs.playlists.iter().position(|pl| pl.uri == uri) {
                p.source = Page::List(i)
            }
        }
        if let Some(t) = entity(&v["item"]) {
            let id = self.intern(p, t);
            if id != p.current {
                p.current = id;
                p.position = 0;
                self.status.clock = None;
                self.words = None;
                self.card = None;
                self.details(p.track())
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
    pub fn connect_live(&mut self, cx: &mut Context<Self>) {
        let (link, events) = soloist::start();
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
        let saved = cx.read_credentials(auth::KEYRING);
        cx.spawn(async move |weak, cx| {
            if let Ok(Some((_, data))) = saved.await
                && let Ok(login) = serde_json::from_slice::<auth::Login>(&data)
                && login.validate().is_ok()
                && login.refresh.is_some()
            {
                let _ = weak.update(cx, |s, cx| {
                    if let Some(l) = s.live.as_mut()
                        && l.profile.is_empty()
                        && !l.busy
                        && !s.web.opened
                    {
                        s.web
                            .id
                            .update(cx, |input, cx| input.set(&login.client_id, cx));
                        s.web
                            .redirect
                            .update(cx, |input, cx| input.set(&login.redirect, cx));
                        l.login(login);
                        cx.notify()
                    }
                });
            }
        })
        .detach();
        cx.spawn(async move |weak, cx| {
            while let Ok(event) = events.recv_async().await {
                if weak
                    .update(cx, |s, cx| {
                        let l = s.live.as_mut().unwrap();
                        match event {
                            Event::Frame(v) if v["type"] == "error" => {
                                s.message("Soloist не виконав команду")
                            }
                            Event::Frame(v) => l.frame(v, &mut s.player),
                            Event::Version(v) => l.status.version = v,
                            Event::Notice(note) => s.message(&note),
                            Event::Offline => {
                                if !l.status.connected {
                                    return;
                                }
                                l.status.connected = false;
                                l.status.logged_in = false;
                                l.status.active = false;
                                s.player.playing = false;
                                s.player.device = Device::Offline;
                                s.message("Зв’язок із Soloist втрачено")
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
                        cx.notify()
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach()
    }
    fn reply(&mut self, reply: Reply, cx: &mut Context<Self>) {
        let l = self.live.as_mut().unwrap();
        let p = &mut self.player;
        match reply {
            Reply::Save(login) => {
                let Ok(bytes) = serde_json::to_vec(&login) else {
                    return;
                };
                let task = cx.write_credentials(auth::KEYRING, "spotify", &bytes);
                cx.spawn(async move |weak, cx| {
                    if task.await.is_err() {
                        let _ = weak.update(cx, |s, cx| {
                            s.message("Сеанс діятиме до виходу з програми");
                            cx.notify()
                        });
                    }
                })
                .detach()
            }
            Reply::Profile(name) => {
                l.profile = name;
                l.cancel = None;
                self.web.error = None;
                if self.popup == Some(Popup::WebApi) {
                    self.popup = None
                }
                l.busy = false;
                for collection in [Collection::Library, Collection::Recent, Collection::Liked] {
                    l.request(Request::Load(collection, 0))
                }
                l.details(p.track());
            }
            Reply::LoginFailed(message) => {
                l.busy = false;
                l.cancel = None;
                self.web.error = Some(message);
                if self.popup != Some(Popup::WebApi) {
                    self.message(message)
                }
            }
            Reply::LoggedOut => {
                l.profile.clear();
                l.busy = false;
                l.cancel = None;
                l.index.clear();
                l.results = None;
                l.card = None;
                l.words = None;
                l.panel = None;
                *p = Player::empty();
                if l.status.logged_in {
                    p.device = Device::Soloist;
                    l.socket(command("get_state"));
                    l.socket(command("get_queue"));
                }
                self.back.clear();
                self.forward.clear();
                self.popup = None;
                self.change(Page::Home, cx);
                let task = cx.delete_credentials(auth::KEYRING);
                cx.spawn(async move |weak, cx| {
                    if task.await.is_err() {
                        let _ = weak.update(cx, |s, cx| {
                            s.message("Не вдалося видалити дані входу із системного сховища");
                            cx.notify()
                        });
                    }
                })
                .detach()
            }
            Reply::Failure(msg) => {
                l.loading = false;
                l.loading_list = None;
                self.message(&msg)
            }
            Reply::Lists(offset, lists) => {
                if offset == 0 {
                    p.prefs.playlists.clear()
                }
                p.prefs.playlists.extend(lists)
            }
            Reply::Tracks(collection, offset, tracks, done) => {
                let ids: Vec<_> = tracks.into_iter().map(|t| l.intern(p, t)).collect();
                let (target, view) = match collection {
                    Collection::Liked => (&mut p.prefs.liked, Page::Liked),
                    Collection::Recent => (&mut p.recent, Page::Recent),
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
                        (&mut p.prefs.playlists[i].tracks, Page::List(i))
                    }
                    Collection::Library => return,
                };
                if offset == 0 {
                    target.clear()
                }
                target.extend(ids.iter().copied());
                if view == Page::Liked {
                    if offset == 0 {
                        self.likes.clear()
                    }
                    self.likes.extend(ids.iter().copied())
                }
                if self.page == view
                    && !self.filter_open
                    && self.sort == model::Sort::Custom
                    && !self.desc
                    && !self.dirty
                {
                    if offset == 0 {
                        self.rows.clear();
                        self.total = 0
                    }
                    self.total += ids
                        .iter()
                        .map(|i| u64::from(p.tracks[*i].seconds))
                        .sum::<u64>();
                    self.rows.extend(ids)
                } else if self.page == view
                    || self.page == Page::Search
                    || self.page == Page::Home && view == Page::Recent
                {
                    self.dirty = true
                }
            }
            Reply::Results(q, tracks) => {
                if self.search.read(cx).content.as_ref() != q {
                    return;
                }
                let ids = tracks.into_iter().map(|t| l.intern(p, t)).collect();
                l.results = Some((q, ids));
                self.invalidate();
                self.notice = None
            }
            Reply::Liked(uri, on) => {
                if let Some(id) = l.index.get(&uri) {
                    p.prefs.liked.retain(|i| i != id);
                    if on {
                        p.prefs.liked.insert(0, *id)
                    }
                    self.dirty = true;
                }
            }
            Reply::Edited(list) => {
                if let Some(pl) = p.prefs.playlists.iter_mut().find(|pl| pl.uri == list.uri) {
                    pl.title = list.title
                } else {
                    let i = p.prefs.playlists.len();
                    p.prefs.playlists.push(list);
                    self.go(Page::List(i), cx)
                }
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
                        pl.tracks.push(id)
                    } else {
                        pl.tracks.retain(|i| *i != id)
                    }
                    self.dirty = true;
                    self.message("Плейліст оновлено")
                }
            }
            Reply::Artist(uri, card) => {
                if uri == p.track().uri {
                    l.card = Some(card);
                    if l.panel == Some(Panel::Artist) {
                        l.loading = false
                    }
                }
            }
            Reply::Lyrics(uri, words) => {
                if uri == p.track().uri {
                    l.words = words;
                    if l.panel == Some(Panel::Lyrics) {
                        l.loading = false
                    }
                }
            }
        }
    }
    pub fn seek(&mut self, target: u32) {
        self.seek_ms(u64::from(target) * 1000)
    }
    pub fn seek_ms(&mut self, ms: u64) {
        if let Some(l) = &self.live
            && !l.socket(with("seek", "position_ms", ms))
        {
            return;
        }
        self.player.position = (ms / 1000) as u32
    }
    pub fn volume(&mut self, value: f32) {
        if let Some(l) = &self.live
            && !l.socket(with("set_volume", "volume", (value * 100.).round() as u32))
        {
            return;
        }
        self.player.volume = value
    }
    pub fn live_command(
        &mut self,
        cmd: Command,
        popup: Option<Popup>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use Command::*;
        let l = self.live.as_mut().unwrap();
        let p = &mut self.player;
        let engine = |c| {
            let _ = l.link.engine.send(c);
        };
        let uri = |i: Id| p.tracks[i].uri.clone();
        let send = |name: &str| l.socket(command(name));
        let auth = l.status.logged_in;
        match cmd {
            Login => {
                if l.profile.is_empty() {
                    self.web.opened = true;
                    self.popup = Some(Popup::WebApi);
                    if !l.busy {
                        self.web.id.focus_handle(cx).focus(w)
                    }
                }
            }
            WebDashboard => {
                self.popup = Some(Popup::WebApi);
                cx.open_url("https://developer.spotify.com/dashboard")
            }
            CopyRedirect => {
                self.popup = Some(Popup::WebApi);
                cx.write_to_clipboard(ClipboardItem::new_string(
                    self.web.redirect.read(cx).content.trim().into(),
                ));
            }
            Authorize if popup == Some(Popup::WebApi) => {
                self.popup = popup;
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
            Close if popup == Some(Popup::WebApi) => {
                self.web.clear_secret(cx);
                self.web.error = None;
                if let Some(cancel) = l.cancel.take() {
                    let _ = cancel.send(());
                }
            }
            Logout => {
                l.busy = true;
                l.request(Request::Logout)
            }
            Dashboard => cx.open_url("https://developer.spotify.com/dashboard/soloist"),
            PasteKey => {
                if let Some(key) = cx.read_from_clipboard().and_then(|i| i.text()) {
                    engine(Control::Key(key));
                    self.message("Налаштування Soloist…")
                } else {
                    self.message("Скопіюй свій ключ Soloist")
                }
            }
            Update => {
                engine(Control::Update);
                self.message("Перевірка оновлень Soloist…")
            }
            Restart => engine(Control::Restart),
            Activate => {
                send("activate");
            }
            OpenArtist => {
                if let Some(card) = &l.card
                    && account::valid(&card.id)
                {
                    cx.open_url(&format!("https://open.spotify.com/artist/{}", card.id))
                }
            }
            OpenTrack(id) => {
                if let Some(id) = account::track_id(&uri(id)) {
                    cx.open_url(&format!("https://open.spotify.com/track/{id}"))
                }
            }
            Artist | Lyrics => {
                let panel = if matches!(cmd, Artist) {
                    Panel::Artist
                } else {
                    Panel::Lyrics
                };
                if l.panel == Some(panel) {
                    l.panel = None;
                    return true;
                }
                self.large = false;
                self.queue = false;
                l.panel = Some(panel);
                self.motion[Pane::Lyrics as usize].reset();
                if (panel == Panel::Artist && l.card.is_none())
                    || (panel == Panel::Lyrics && l.words.is_none())
                {
                    l.details(p.track())
                } else {
                    l.loading = false
                }
            }
            Open(Popup::Edit(_) | Popup::Add(_)) | Like(_) | Remove(_) | AddTo(_, _) | Submit
                if l.profile.is_empty() =>
            {
                self.popup = Some(Popup::Settings)
            }
            Like(i) => l.request(Request::Like(uri(i), !self.likes.contains(&i))),
            AddTo(i, list) => l.request(Request::Change(l.list_id(p, list), uri(i), true)),
            Remove(i) => {
                if let Page::List(index) = self.page {
                    l.request(Request::Change(l.list_id(p, index), uri(i), false))
                }
            }
            Submit => {
                if let Some(Popup::Edit(index)) = popup {
                    let title: String = self
                        .editor
                        .read(cx)
                        .content
                        .trim()
                        .chars()
                        .take(100)
                        .collect();
                    if title.is_empty() {
                        self.popup = popup;
                        self.editor.focus_handle(cx).focus(w);
                        return true;
                    }
                    l.request(Request::Edit(index.map(|i| l.list_id(p, i)), title))
                }
            }
            Toggle | Start | Choose(_) | Next | Prev | QueueJump(_) | QueueAdd(_) | Mute
            | Shuffle | Repeat
                if !auth =>
            {
                self.popup = Some(Popup::Device)
            }
            Toggle | Start | Choose(_) | QueueJump(_) => {
                if !l.status.active {
                    send("activate");
                }
                let target = match cmd {
                    Choose(i) => Some(uri(i)),
                    QueueJump(i) => p.upcoming.get(i).copied().map(uri),
                    Start if !(p.source == self.page && self.rows.contains(&p.current)) => {
                        match self.page {
                            Page::List(i)
                                if !self.filter_open && self.sort == model::Sort::Custom =>
                            {
                                Some(p.prefs.playlists[i].uri.clone())
                            }
                            _ => self.rows.first().copied().map(uri),
                        }
                    }
                    _ => None,
                };
                if let Some(target) = target {
                    if l.socket(with("play", "uri", target)) {
                        p.source = self.page
                    }
                } else if matches!(cmd, Start) && self.rows.is_empty() {
                    self.message("У списку немає треків")
                } else {
                    send(if p.playing { "pause" } else { "play" });
                }
            }
            Next => {
                send("skip_next");
            }
            Prev => {
                send("skip_prev");
            }
            Shuffle => {
                l.socket(with("set_shuffle", "enabled", !p.shuffle));
            }
            Repeat => {
                use model::Repeat::*;
                for msg in soloist::repeat(match p.repeat {
                    Off => All,
                    All => One,
                    One => Off,
                }) {
                    l.socket(msg);
                }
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
                    self.message("Не вдалося додати трек")
                }
            }
            AppendList | QueueRemove(_) | Connect(_) => self.message("Soloist не підтримує цю дію"),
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
    fn snapshot() -> Value {
        json!({"type":"playback_state","status":"playing","is_active":true,"volume":65,"options":{"shuffle":true,"repeat":"context"},
            "item":{"uri":URI,"decorations":{"identity":{"name":"Music"},"playback":{"duration_ms":216300},
            "creators":[{"entity":{"uri":"spotify:artist:0TnOYISbd1XYRBk9myaseg","decorations":{"identity":{"name":"Someone"}}}}]}},
            "position":{"position_ms":23000,"speed":1.0}})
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
        click(cx, "now");
        assert!(matches!(jobs.try_recv(),Ok(Request::Artist(uri,_)) if uri==URI));
        spot.update(cx, |s, cx| {
            s.reply(Reply::Artist(URI.into(), account::Card::default()), cx);
            cx.notify()
        });
        cx.run_until_parked();
        click(cx, "lyrics");
        assert!(matches!(jobs.try_recv(),Ok(Request::Lyrics(uri)) if uri==URI));
        spot.update(cx, |s, cx| {
            s.reply(
                Reply::Lyrics(
                    URI.into(),
                    Some(account::Words {
                        lines: vec![(0, "Intro".into()), (10525, "Verse".into())],
                        synced: true,
                        provider: "test".into(),
                    }),
                ),
                cx,
            );
            cx.notify()
        });
        cx.run_until_parked();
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
    #[gpui::test]
    fn web_api_login_dialog(cx: &mut TestAppContext) {
        cx.update(crate::input::bind);
        let (l, _commands, jobs) = mock();
        let (spot, cx) = cx.add_window_view(move |w, cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            s.live = Some(l);
            s.page = Page::Home;
            s
        });
        cx.simulate_resize(size(px(760.), px(490.)));
        cx.run_until_parked();
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            let pos = cx.debug_bounds(id).unwrap().center();
            cx.simulate_click(pos, Modifiers::default());
            cx.run_until_parked()
        };
        click(cx, "signin");
        assert!(jobs.is_empty());
        assert!(cx.debug_bounds("authorize").unwrap().bottom() <= px(490.));
        assert!(cx.debug_bounds("web-id").unwrap().top() > px(0.));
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
}
