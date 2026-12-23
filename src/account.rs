//! OAuth, library mutations and metadata. No audio backend or Connect player here.
use crate::auth::Login;
use crate::cache::{self, Cache, Store};
use crate::catalog::{Batch, Item, LoadError, Target};
use crate::model::{Page, Playlist, Track};
use anyhow::{Context, Result, ensure};
use oauth2::TokenResponse;
use reqwest::{Client, Method};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
pub(crate) const API: &str = "https://api.spotify.com/v1";

#[derive(Clone, Eq, PartialEq, Hash, Debug)]
pub enum Collection {
    Library,
    Liked,
    Recent,
    List(String),
}
pub enum Request {
    Discover(Target, usize, Option<Item>),
    SaveItem(usize, Item, bool),
    Login(Login, tokio::sync::oneshot::Receiver<()>),
    Logout,
    Load(Collection, usize),
    Refresh(Collection),
    Search(String),
    Resolve(String),
    Like(Box<Track>, bool),
    Edit(Option<String>, String),
    Change(String, String, bool),
    Artist(String, String),
    Lyrics(Track, bool),
    Play(Page, String, Value),
    PlayDj(Page, String, String),
    JumpDj(String),
    Session(tokio::sync::oneshot::Receiver<()>),
    Reauthorize(tokio::sync::oneshot::Receiver<()>),
}
#[derive(Default, Serialize, Deserialize)]
pub struct Card {
    pub id: String,
    pub name: String,
    pub photo: String,
    pub bio: String,
    pub credits: Vec<(String, String)>,
}
#[derive(Serialize, Deserialize)]
pub struct Words {
    pub lines: Vec<(u64, String)>,
    pub synced: bool,
    pub provider: String,
}
pub struct Identity {
    pub name: String,
    pub avatar: String,
    pub url: Option<reqwest::Url>,
}

impl Identity {
    fn parse(me: &Value) -> Option<Self> {
        Some(Self {
            name: profile_name(me)?,
            avatar: items(&me["images"])
                .filter_map(|image| {
                    let url = image["url"].as_str()?;
                    crate::assets::spotify_art(&reqwest::Url::parse(url).ok()?)
                        .then_some((image["width"].as_u64().unwrap_or_default(), url))
                })
                .max_by_key(|(width, _)| *width)
                .map(|(_, url)| url.to_owned())
                .unwrap_or_default(),
            url: me["id"].as_str().and_then(profile_url),
        })
    }
}

pub fn profile_url(id: &str) -> Option<reqwest::Url> {
    if matches!(id, "" | "." | "..") {
        return None;
    }
    let mut url = reqwest::Url::parse("https://open.spotify.com/user/").ok()?;
    url.path_segments_mut().ok()?.pop_if_empty().push(id);
    Some(url)
}

pub enum Reply {
    Discover(Target, usize, Result<Batch, LoadError>),
    SavedItem(usize, String, Option<bool>),
    Save(Login),
    Profile(Identity, bool),
    SessionReady,
    LoggedOut,
    Failure(String, bool),
    LoginFailed(&'static str),
    Lists(usize, Vec<Playlist>),
    Tracks(Collection, usize, Vec<Track>, bool),
    Resolved(String, Option<Track>),
    Results(String, Vec<Track>),
    Liked(String, bool),
    Edited(Playlist),
    Changed(String, String, bool),
    Artist(String, Card),
    Lyrics(String, Result<Option<Words>, &'static str>),
    Playing(Page),
    DjJumped(bool),
    PlaybackError(&'static str),
}
pub fn string(v: &Value) -> String {
    v.as_str().unwrap_or_default().into()
}
pub fn items(v: &Value) -> impl DoubleEndedIterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}
pub fn valid(id: &str) -> bool {
    id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric())
}
pub fn track_id(uri: &str) -> Option<&str> {
    uri.strip_prefix("spotify:track:").filter(|id| valid(id))
}
pub(crate) fn art(images: &Value) -> String {
    items(images)
        .find_map(|i| i["url"].as_str().filter(|url| !url.is_empty()))
        .unwrap_or_default()
        .into()
}
pub(crate) fn track(v: &Value) -> Option<Track> {
    let obj = if v["item"].is_object() {
        &v["item"]
    } else if v["track"].is_object() {
        &v["track"]
    } else {
        v
    };
    let uri = string(&obj["uri"]);
    track_id(&uri)?;
    Some(Track {
        uri,
        title: string(&obj["name"]),
        artist: items(&obj["artists"])
            .filter_map(|a| a["name"].as_str())
            .collect::<Vec<_>>()
            .join(", "),
        artists: items(&obj["artists"])
            .filter_map(|a| {
                let id = a["id"].as_str().filter(|s| valid(s))?;
                Some((id.into(), a["name"].as_str()?.into()))
            })
            .collect(),
        artist_id: string(&obj["artists"][0]["id"]),
        album: string(&obj["album"]["name"]),
        album_uri: obj["album"]["id"]
            .as_str()
            .filter(|s| valid(s))
            .map(|id| format!("spotify:album:{id}"))
            .unwrap_or_else(|| string(&obj["album"]["uri"])),
        image: art(&obj["album"]["images"]),
        thumbnail: items(&obj["album"]["images"])
            .rev()
            .find(|i| i["width"].as_u64().unwrap_or_default() >= 64)
            .map(|i| string(&i["url"]))
            .unwrap_or_default(),
        date: v["added_at"]
            .as_str()
            .or(v["played_at"].as_str())
            .unwrap_or_default()
            .chars()
            .take(10)
            .collect(),
        seconds: (obj["duration_ms"].as_u64().unwrap_or_default() / 1000).max(1) as u32,
        art: 0,
    })
}
pub(crate) fn playlist(v: &Value) -> Option<Playlist> {
    let id = v["id"].as_str().filter(|s| valid(s))?;
    Some(Playlist {
        title: string(&v["name"]),
        uri: format!("spotify:playlist:{id}"),
        owner: string(&v["owner"]["display_name"]),
        image: art(&v["images"]),
        art: 0,
        tracks: vec![],
    })
}
pub(crate) type SharedWorker = std::sync::Arc<tokio::sync::Mutex<Option<crate::metadata::Worker>>>;
struct Account {
    cache: Cache,
    http: Client,
    access: String,
    user: String,
    login: Option<Login>,
    expires: Instant,
    session: Option<crate::metadata::Worker>,
    lyric_worker: SharedWorker,
    catalog_worker: SharedWorker,
    tasks: tokio::task::JoinSet<()>,
    lyrics_task: Option<tokio::task::JoinHandle<()>>,
    retry_after: Instant,
    events: flume::Sender<Reply>,
}
fn profile_name(me: &Value) -> Option<String> {
    me["display_name"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .or(me["id"].as_str())
        .or(me["account_id"].as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}
// Starting playback can activate a paired device. A DJ jump must only
// affect the device already playing the session.
fn soloist_id<'a>(
    devices: &'a Value,
    device: &str,
    active_only: bool,
) -> Result<&'a str, &'static str> {
    let mut candidates = items(&devices["devices"])
        .filter(|d| !device.is_empty() && d["name"] == device && d["is_restricted"] != true);
    let Some(target) = candidates.next() else {
        return Err("Вибери Soloist у Spotify Connect і спробуй знову");
    };
    if candidates.next().is_some() {
        return Err("Кілька пристроїв мають однакову назву Soloist");
    }
    target["id"]
        .as_str()
        .filter(|s| !s.is_empty() && (!active_only || target["is_active"] == true))
        .ok_or("Вибери Soloist у Spotify Connect і спробуй знову")
}
impl Account {
    fn clear_workers(&mut self) {
        self.tasks.abort_all();
        self.catalog_worker = Default::default();
        self.session = None;
        if let Some(task) = self.lyrics_task.take() {
            task.abort()
        }
        self.lyric_worker = Default::default();
    }
    fn clear(&mut self) {
        self.clear_workers();
        self.login = None;
        self.access.clear();
        self.user.clear();
        self.cache = Cache::default();
        self.session = None;
        self.retry_after = Instant::now();
        self.expires = Instant::now()
    }
    async fn authenticate(
        &mut self,
        mut login: Login,
        initial: bool,
    ) -> std::result::Result<(), &'static str> {
        let token = login.token(&self.http).await?;
        let access = token.access_token().secret();
        let identity = if initial {
            let res = self
                .http
                .get(format!("{API}/me"))
                .bearer_auth(access)
                .send()
                .await
                .map_err(|_| "Spotify Web API недоступний.")?;
            if res.status() == 403 {
                return Err("Перевір доступ акаунта до застосунку в Dashboard.");
            }
            let me = res
                .error_for_status()
                .map_err(|_| "Spotify відхилив запит профілю.")?
                .json::<Value>()
                .await
                .map_err(|_| "Не вдалося прочитати профіль Spotify.")?;
            self.user = me["id"]
                .as_str()
                .or(me["account_id"].as_str())
                .unwrap_or_default()
                .into();
            self.cache = Cache::open(&self.user);
            if login
                .playback
                .as_ref()
                .is_some_and(|c| c.username.as_deref() != Some(self.user.as_str()))
            {
                login.playback = None;
            }
            Some(Identity::parse(&me).ok_or("Spotify не повернув профіль.")?)
        } else {
            None
        };
        self.access = access.clone();
        self.expires = Instant::now()
            + token
                .expires_in()
                .unwrap_or(Duration::from_secs(3600))
                .saturating_sub(Duration::from_secs(90));
        if let Some(refresh) = token.refresh_token() {
            login.refresh = Some(refresh.secret().clone())
        }
        if login.refresh.is_some() && (initial || token.refresh_token().is_some()) {
            let _ = self.events.send(Reply::Save(login.clone()));
        }
        let connected = login.playback.is_some();
        self.login = Some(login);
        if let Some(identity) = identity {
            let _ = self.events.send(Reply::Profile(identity, connected));
        }
        Ok(())
    }
    async fn get(&self, path: &str, params: &[(&str, &str)]) -> Result<Value> {
        Ok(self
            .http
            .get(format!("{API}{path}"))
            .query(params)
            .bearer_auth(&self.access)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }
    async fn authorize_session(&mut self) -> Result<(), &'static str> {
        let token = crate::auth::authorize_session(&self.http).await?;
        let (worker, credentials) = crate::metadata::Worker::connect(
            &librespot_core::authentication::Credentials::with_access_token(token),
        )
        .await
        .map_err(|_| "Spotify не підключив librespot. Спробуй ще раз.")?;
        if self.user.is_empty() || credentials.username.as_deref() != Some(self.user.as_str()) {
            return Err("Вибери той самий акаунт Spotify, що й для медіатеки.");
        }
        let login = self.login.as_mut().ok_or("Спершу увійди в Spotify")?;
        login.playback = Some(credentials);
        let _ = self.events.send(Reply::Save(login.clone()));
        self.catalog_worker = std::sync::Arc::new(tokio::sync::Mutex::new(Some(worker)));
        self.lyric_worker = Default::default();
        self.session = None;
        self.retry_after = Instant::now();
        Ok(())
    }
    async fn metadata(&mut self) -> Option<&mut crate::metadata::Worker> {
        if self.session.is_none() && Instant::now() >= self.retry_after {
            let login = self.login.as_ref()?;
            self.session = crate::metadata::Worker::start(login.playback.as_ref()?)
                .await
                .ok();
            self.retry_after = Instant::now() + Duration::from_secs(60);
        }
        self.session.as_mut()
    }
    async fn artist(&mut self, uri: &str, artist: &str) -> Card {
        let mut card = Card {
            id: artist.to_owned(),
            ..Default::default()
        };
        if let Some(worker) = self.metadata().await {
            match worker.artist(uri, artist).await {
                Ok(data) => card = data,
                Err(_) => self.session = None,
            }
        }
        if !valid(&card.id)
            && let Some(id) = track_id(uri)
            && let Ok(v) = self.get(&format!("/tracks/{id}"), &[]).await
        {
            card.id = string(&v["artists"][0]["id"])
        }
        if valid(&card.id)
            && let Ok(v) = self.get(&format!("/artists/{}", card.id), &[]).await
        {
            card.name = string(&v["name"]);
            card.photo = art(&v["images"]);
        }
        card
    }
    fn lyrics(&mut self, track: Track, external: bool) {
        if let Some(task) = self.lyrics_task.take() {
            task.abort()
        }
        let events = self.events.clone();
        let http = self.http.clone();
        let session = self.login.as_ref().and_then(|login| login.playback.clone());
        let worker = self.lyric_worker.clone();
        self.lyrics_task = Some(tokio::spawn(async move {
            let spotify = async {
                let credentials = session.as_ref().context("missing session")?;
                let mut worker = worker.lock().await;
                // Take ownership during the exchange. Cancellation drops an
                // unfinished worker so the next song cannot read its reply.
                let mut active = match worker.take() {
                    Some(w) => w,
                    None => crate::metadata::Worker::start(credentials).await?,
                };
                let result = active.lyrics(&track).await?;
                *worker = Some(active);
                Ok::<_, anyhow::Error>(result)
            }
            .await;
            let result = match spotify {
                Ok(Some(words)) => Ok(Some(words)),
                _ if external => crate::lyrics::lookup(&http, &track)
                    .await
                    .map_err(|_| "Не вдалося підключитися до LRCLIB"),
                Ok(None) => Ok(None),
                Err(_) if session.is_none() => Err("Підключи librespot у налаштуваннях"),
                Err(_) => Err("Немає з’єднання зі Spotify для текстів пісень"),
            };
            let _ = events.send(Reply::Lyrics(track.uri, result));
        }));
    }
    async fn send_dj(&mut self, id: &str, action: crate::dj::Action) -> bool {
        let Some(worker) = self.metadata().await else {
            return false;
        };
        match worker.dj(id.to_owned(), action).await {
            Ok(accepted) => accepted,
            Err(_) => {
                self.session = None;
                false
            }
        }
    }
    async fn process(&mut self, job: Request) -> Result<Option<Request>> {
        use Request::*;
        if Instant::now() >= self.expires {
            let login = self.login.clone().context("login")?;
            ensure!(login.refresh.is_some(), "missing refresh token");
            self.authenticate(login, false)
                .await
                .map_err(anyhow::Error::msg)?
        }
        let force = matches!(job, Refresh(_));
        let job = match job {
            Refresh(c) => Load(c, 0),
            other => other,
        };
        let mut next = None;
        let reply = match job {
            Discover(target, offset, item) => {
                let store = self.cache.store.clone();
                let key = Store::catalog_key(target, offset, item.as_ref());
                if let Some((key, ttl)) = &key
                    && let Some(data) = store.home(key, *ttl)
                {
                    let _ = self.events.send(Reply::Discover(target, offset, Ok(data)));
                    return Ok(None);
                }
                let client = crate::discovery::Spotify {
                    http: self.http.clone(),
                    token: self.access.clone(),
                    credentials: self.login.as_ref().and_then(|l| l.playback.clone()),
                    worker: self.catalog_worker.clone(),
                };
                let events = self.events.clone();
                while self.tasks.try_join_next().is_some() {}
                self.tasks.spawn(async move {
                    let result = client
                        .load(target, offset, item.as_ref())
                        .await
                        .map_err(|e| {
                            match e
                                .downcast_ref::<reqwest::Error>()
                                .and_then(|e| e.status())
                                .map(|s| s.as_u16())
                            {
                                Some(401 | 403) => LoadError::Access,
                                Some(429) => LoadError::RateLimit,
                                _ => LoadError::Unavailable,
                            }
                        });
                    if let (Some((key, _)), Ok(data)) = (key, &result) {
                        store.save_home(&key, data);
                    }
                    let _ = events.send(Reply::Discover(target, offset, result));
                });
                return Ok(None);
            }
            SaveItem(n, item, on) => {
                let uri = &item.uri;
                let playlist = uri.strip_prefix("spotify:playlist:").is_some_and(valid);
                ensure!(playlist || uri.strip_prefix("spotify:artist:").is_some_and(valid));
                let ok = self
                    .http
                    .request(
                        if on { Method::PUT } else { Method::DELETE },
                        format!("{API}/me/library"),
                    )
                    .query(&[("uris", &uri)])
                    .bearer_auth(&self.access)
                    .send()
                    .await
                    .is_ok_and(|r| r.status().is_success());
                if ok && playlist {
                    self.cache.store.saved_playlist(&item, on);
                }
                Reply::SavedItem(n, item.uri, ok.then_some(on))
            }
            Load(collection, offset) => {
                let path = match &collection {
                    Collection::Library => "/me/playlists".into(),
                    Collection::Liked => "/me/tracks".into(),
                    Collection::Recent => "/me/player/recently-played".into(),
                    Collection::List(id) => {
                        ensure!(valid(id));
                        format!("/playlists/{id}/items")
                    }
                };
                if offset == 0 {
                    match self
                        .cache
                        .begin(&collection, cache::now(), &self.events, force)
                    {
                        cache::Plan::Ready => return Ok(None),
                        cache::Plan::CheckRevision => {
                            let meta = self
                                .get(
                                    path.trim_end_matches("/items"),
                                    &[("fields", "snapshot_id")],
                                )
                                .await?;
                            if let Some(version) = meta["snapshot_id"].as_str()
                                && self
                                    .cache
                                    .check_revision(&collection, version, cache::now())
                            {
                                return Ok(None);
                            }
                        }
                        cache::Plan::Fetch => (),
                    }
                }
                let n = offset.to_string();
                let mut params = vec![("limit", "50")];
                if collection != Collection::Recent {
                    params.push(("offset", &n))
                }
                let page = self.get(&path, &params).await?;
                return Ok(self
                    .cache
                    .page(&collection, offset, &page, cache::now(), &self.events)?
                    .map(|n| Load(collection, n)));
            }
            Resolve(uri) => {
                let id = track_id(&uri).context("invalid track")?;
                let t = track(&self.get(&format!("/tracks/{id}"), &[]).await?);
                Reply::Resolved(uri, t)
            }
            Search(q) => {
                let key = q.trim().split('?').next().unwrap_or_default();
                let tracks = if let Some(id) = track_id(key).or_else(|| {
                    key.strip_prefix("https://open.spotify.com/track/")
                        .filter(|s| valid(s))
                }) {
                    track(&self.get(&format!("/tracks/{id}"), &[]).await?)
                        .into_iter()
                        .collect()
                } else {
                    items(
                        &self
                            .get(
                                "/search",
                                &[("type", "track"), ("limit", "10"), ("q", q.trim())],
                            )
                            .await?["tracks"]["items"],
                    )
                    .filter_map(track)
                    .collect()
                };
                Reply::Results(q, tracks)
            }
            Like(track, on) => {
                let uri = track.uri.clone();
                ensure!(track_id(&uri).is_some());
                self.http
                    .request(
                        if on { Method::PUT } else { Method::DELETE },
                        format!("{API}/me/library"),
                    )
                    .query(&[("uris", &uri)])
                    .bearer_auth(&self.access)
                    .send()
                    .await?
                    .error_for_status()?;
                self.cache.like(*track, on);
                if self.cache.cancel(&Collection::Liked) {
                    next = Some(Load(Collection::Liked, 0));
                }
                Reply::Liked(uri, on)
            }
            Edit(Some(id), name) => {
                ensure!(valid(&id));
                self.http
                    .put(format!("{API}/playlists/{id}"))
                    .json(&json!({"name":name}))
                    .bearer_auth(&self.access)
                    .send()
                    .await?
                    .error_for_status()?;
                self.cache.change_list(None);
                if self.cache.cancel(&Collection::Library) {
                    next = Some(Load(Collection::Library, 0));
                }
                Reply::Edited(playlist(&json!({"id":id,"name":name})).context("playlist")?)
            }
            Edit(None, name) => {
                let v = self
                    .http
                    .post(format!("{API}/me/playlists"))
                    .json(&json!({"name":name,"public":false}))
                    .bearer_auth(&self.access)
                    .send()
                    .await?
                    .error_for_status()?
                    .json()
                    .await?;
                self.cache.change_list(None);
                if self.cache.cancel(&Collection::Library) {
                    next = Some(Load(Collection::Library, 0));
                }
                Reply::Edited(playlist(&v).context("playlist")?)
            }
            Change(id, uri, add) => {
                ensure!(valid(&id) && track_id(&uri).is_some());
                let (method, body) = if add {
                    (Method::POST, json!({"uris":[uri]}))
                } else {
                    (Method::DELETE, json!({"items":[{"uri":uri}]}))
                };
                self.http
                    .request(method, format!("{API}/playlists/{id}/items"))
                    .json(&body)
                    .bearer_auth(&self.access)
                    .send()
                    .await?
                    .error_for_status()?;
                self.cache.change_list(Some(&id));
                let list = Collection::List(id.clone());
                if self.cache.cancel(&list) {
                    next = Some(Load(list, 0));
                }
                Reply::Changed(id, uri, add)
            }
            Artist(uri, id) => Reply::Artist(uri.clone(), self.artist(&uri, &id).await),
            Play(page, device, body) => {
                let devices = self.get("/me/player/devices", &[]).await?;
                match soloist_id(&devices, &device, false) {
                    Ok(id) => {
                        self.http
                            .put(format!("{API}/me/player/play"))
                            .query(&[("device_id", id)])
                            .bearer_auth(&self.access)
                            .json(&body)
                            .send()
                            .await?
                            .error_for_status()?;
                        Reply::Playing(page)
                    }
                    Err(msg) => Reply::PlaybackError(msg),
                }
            }
            PlayDj(page, device, uri) => {
                let devices = self.get("/me/player/devices", &[]).await?;
                match soloist_id(&devices, &device, false) {
                    Ok(id) if self.send_dj(id, crate::dj::Action::Start(uri)).await => {
                        Reply::Playing(page)
                    }
                    Ok(_) => Reply::PlaybackError("Не вдалося запустити DJ на цьому пристрої"),
                    Err(msg) => Reply::PlaybackError(msg),
                }
            }
            JumpDj(device) => {
                let devices = self.get("/me/player/devices", &[]).await?;
                let accepted = match soloist_id(&devices, &device, true) {
                    Ok(id) => self.send_dj(id, crate::dj::Action::Jump).await,
                    Err(_) => false,
                };
                Reply::DjJumped(accepted)
            }
            _ => unreachable!(),
        };
        let _ = self.events.send(reply);
        Ok(next)
    }
}
pub fn start() -> (flume::Sender<Request>, flume::Receiver<Reply>) {
    let (tx, rx) = flume::unbounded();
    let (events, replies) = flume::unbounded();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("account runtime");
        rt.block_on(async move {
            let http = Client::builder()
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(15))
                .build()
                .expect("account HTTP");
            let mut a = Account {
                cache: Cache::default(),
                http,
                session: None,
                lyric_worker: Default::default(),
                catalog_worker: Default::default(),
                tasks: Default::default(),
                lyrics_task: None,
                access: String::new(),
                user: String::new(),
                login: None,
                retry_after: Instant::now(),
                expires: Instant::now(),
                events,
            };
            // Fetch another library page only when no interactive command is waiting.
            let mut pages = std::collections::VecDeque::new();
            loop {
                let job = if let Ok(job) = rx.try_recv() {
                    job
                } else if let Some(job) = pages.pop_front() {
                    job
                } else if let Ok(job) = rx.recv_async().await {
                    job
                } else {
                    break;
                };
                match job {
                    Request::Login(settings, cancel) => {
                        a.clear();
                        pages.clear();
                        let result = tokio::select! {
                            _=cancel=>Err("Вхід скасовано."),
                            res=a.authenticate(settings,true)=>res,
                        };
                        if let Err(message) = result {
                            a.clear();
                            let _ = a.events.send(Reply::LoginFailed(message));
                        }
                    }
                    Request::Lyrics(track, external) => a.lyrics(track, external),
                    Request::Session(cancel) => {
                        let result = tokio::select! {
                            _=cancel=>Err("Вхід скасовано."),
                            res=a.authorize_session()=>res,
                        };
                        let _ = a.events.send(match result {
                            Ok(()) => Reply::SessionReady,
                            Err(msg) => Reply::LoginFailed(msg),
                        });
                    }
                    Request::Reauthorize(cancel) => {
                        if let Some(mut settings) = a.login.clone() {
                            settings.refresh = None;
                            let result = tokio::select! {
                                _=cancel=>Err("Вхід скасовано."),
                                res=a.authenticate(settings,true)=>res,
                            };
                            if let Err(message) = result {
                                let _ = a.events.send(Reply::LoginFailed(message));
                            } else {
                                pages.clear();
                                a.clear_workers();
                            }
                        }
                    }
                    Request::Logout => {
                        a.cache.store.clear();
                        a.clear();
                        pages.clear();
                        let _ = a.events.send(Reply::LoggedOut);
                    }
                    job => {
                        let failed = match &job {
                            Request::Discover(target, offset, _) => {
                                Some(Reply::Discover(*target, *offset, Err(LoadError::Access)))
                            }
                            Request::Resolve(uri) => Some(Reply::Resolved(uri.clone(), None)),
                            Request::SaveItem(n, item, _) => {
                                Some(Reply::SavedItem(*n, item.uri.clone(), None))
                            }
                            Request::JumpDj(_) => Some(Reply::DjJumped(false)),
                            _ => None,
                        };
                        let playback = matches!(job, Request::Play(..) | Request::PlayDj(..));
                        let collection = match &job {
                            Request::Load(c, _) | Request::Refresh(c) => Some(c.clone()),
                            _ => None,
                        };
                        let liked = collection == Some(Collection::Liked);
                        match a.process(job).await {
                            Ok(Some(next)) => {
                                if let Request::Load(ref list, 0) = next {
                                    pages.retain(
                                        |pending| !matches!(pending,Request::Load(c,_) if c==list),
                                    )
                                }
                                pages.push_back(next)
                            }
                            Ok(None) => (),
                            Err(e) => {
                                if let Some(c) = collection {
                                    a.cache.cancel(&c);
                                }
                                if let Some(reply) = failed {
                                    let _ = a.events.send(reply);
                                    continue;
                                }
                                let status =
                                    e.downcast_ref::<reqwest::Error>().and_then(|e| e.status());
                                let msg = match status.map(|s| s.as_u16()) {
                                    Some(403) => "Spotify обмежив доступ до цих даних",
                                    Some(429) => "Ліміт запитів Spotify. Повтори пізніше",
                                    Some(401) => "Увійди в Spotify знову",
                                    _ => "Не вдалося виконати запит Spotify",
                                };
                                let reply = if playback {
                                    Reply::PlaybackError(if status.is_some_and(|s| s == 403) {
                                        "Немає доступу до керування. Онови доступ у налаштуваннях"
                                    } else {
                                        msg
                                    })
                                } else {
                                    Reply::Failure(msg.into(), liked)
                                };
                                let _ = a.events.send(reply);
                            }
                        }
                    }
                }
            }
        })
    });
    (tx, replies)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dj_jump_requires_active_unambiguous_soloist() {
        let mut v = json!({"devices":[{"name":"Soloist","id":"abc","is_active":false}]});
        assert_eq!(soloist_id(&v, "Soloist", false), Ok("abc"));
        assert!(soloist_id(&v, "Soloist", true).is_err());
        v["devices"][0]["is_active"] = json!(true);
        assert_eq!(soloist_id(&v, "Soloist", true), Ok("abc"));
        v["devices"][0]["is_restricted"] = json!(true);
        assert!(soloist_id(&v, "Soloist", true).is_err());
        v["devices"][0]["is_restricted"] = json!(false);
        v["devices"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name":"Soloist","id":"other"}));
        assert!(soloist_id(&v, "Soloist", true).is_err());
    }
    #[test]
    fn profile_uses_public_id_and_largest_spotify_avatar() {
        let identity = Identity::parse(
            &json!({"id":"public user","account_id":"internal","images":[
                {"url":"https://i.scdn.co/small","width":32},
                {"url":"https://i.scdn.co/big","width":300},
                {"url":"https://other.invalid/image","width":1000}
            ]}),
        )
        .unwrap();
        assert_eq!(identity.avatar, "https://i.scdn.co/big");
        assert_eq!(
            identity.url.unwrap().as_str(),
            "https://open.spotify.com/user/public%20user"
        );
        let blank = Identity::parse(&json!({"account_id":"internal"})).unwrap();
        assert!(blank.url.is_none() && blank.avatar.is_empty());
        assert!(profile_url("..").is_none());
    }
    #[test]
    fn profile_uses_web_api_identity_without_subscription_fields() {
        assert_eq!(
            profile_name(&json!({"display_name":"Ivan"})).as_deref(),
            Some("Ivan")
        );
        assert_eq!(
            profile_name(&json!({"display_name":null,"id":"user"})).as_deref(),
            Some("user")
        );
        assert_eq!(
            profile_name(&json!({"display_name":"","account_id":"user"})).as_deref(),
            Some("user")
        );
        assert_eq!(profile_name(&json!({})), None);
    }
    #[test]
    fn handles_both_playlist_formats() {
        let t = json!({"name":"Song","uri":"spotify:track:6rqhFgbbKwnb9MLmUQDhG6","duration_ms":3333,"artists":[{"name":"Someone"}]});
        for key in ["track", "item"] {
            let parsed = track(&json!({(key):t})).unwrap();
            assert_eq!(parsed.seconds, 3);
            assert_eq!(parsed.artist, "Someone")
        }
        assert!(track(&Value::Null).is_none());
    }
}
