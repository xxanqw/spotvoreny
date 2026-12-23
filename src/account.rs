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
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::task::{AbortHandle, JoinSet};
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
    Canvas(String, crate::canvas_video::Stream),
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
    pub banner: String,
    pub stats: String,
    pub bio: String,
    pub credits: Vec<(String, String)>,
}
#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct LyricColors {
    pub background: u32,
    pub text: Option<u32>,
    pub highlight: Option<u32>,
}
#[derive(Serialize, Deserialize)]
pub struct Words {
    pub colors: Option<LyricColors>,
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
    Preview(Target, Batch),
    Discover(Target, usize, Result<Batch, LoadError>),
    SavedItem(usize, String, Option<bool>),
    Save(Login),
    Profile(Identity, bool),
    SessionReady,
    LoggedOut,
    Failure(String, Option<Collection>),
    LoginFailed(&'static str),
    Lists(usize, Vec<Playlist>),
    Tracks(Collection, usize, Vec<Track>, bool),
    Resolved(String, Option<Track>),
    Results(String, Vec<Track>),
    Liked(String, bool),
    Edited(Playlist),
    Changed(String, String, bool),
    Artist(String, Card),
    ArtistHeader(usize, String, String, String),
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
fn library_request(http: &Client, access: &str, uri: &str, on: bool) -> reqwest::RequestBuilder {
    http.request(
        if on { Method::PUT } else { Method::DELETE },
        format!("{API}/me/library"),
    )
    .query(&[("uris", uri)])
    // The URI goes in the query. Without an explicit length Spotify's
    // HTTP/1.1 endpoint rejects an empty PUT with 411 before authentication.
    .header(reqwest::header::CONTENT_LENGTH, "0")
    .bearer_auth(access)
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
    cache: Arc<Mutex<Cache>>,
    http: Client,
    access: String,
    user: String,
    login: Option<Login>,
    expires: Instant,
    dj_worker: SharedWorker,
    artist_worker: SharedWorker,
    canvas: crate::canvas_video::Cache,
    lyric_worker: SharedWorker,
    catalog_worker: crate::metadata::CatalogClient,
    tasks: JoinSet<Option<Request>>,
    queue: Queue,
    artist_task: Option<AbortHandle>,
    search_task: Option<AbortHandle>,
    lyrics_task: Option<tokio::task::JoinHandle<()>>,
    events: flume::Sender<Reply>,
}
// A page must follow its preceding page. Writes to that same collection
// and player commands also have observable order. All other reads are independent.
#[derive(PartialEq, Eq, Hash, Clone)]
enum Lane {
    Player,
    Collection(Collection),
    Save(String),
}
impl Request {
    fn lane(&self) -> Option<Lane> {
        use Request::*;
        Some(match self {
            Play(..) | PlayDj(..) | JumpDj(..) => Lane::Player,
            Load(c, _) | Refresh(c) => Lane::Collection(c.clone()),
            Like(..) => Lane::Collection(Collection::Liked),
            Edit(..) => Lane::Collection(Collection::Library),
            Change(id, ..) => Lane::Collection(Collection::List(id.clone())),
            SaveItem(_, item, _) => Lane::Save(item.uri.clone()),
            _ => return None,
        })
    }
}
#[derive(Default)]
struct Queue {
    active: HashMap<tokio::task::Id, Lane>,
    waiting: VecDeque<Request>,
}
impl Queue {
    fn ready(&mut self) -> Option<Request> {
        let index = self.waiting.iter().position(|job| {
            job.lane()
                .is_none_or(|key| !self.active.values().any(|k| k == &key))
        })?;
        self.waiting.remove(index)
    }
    fn finish(&mut self, id: tokio::task::Id, next: Option<Request>) {
        self.active.remove(&id);
        if let Some(job) = next {
            if let Request::Load(list, 0) = &job {
                // A write invalidated a partially downloaded collection.
                self.waiting
                    .retain(|pending| !matches!(pending,Request::Load(c,_) if c==list));
            }
            self.waiting.push_back(job);
        }
    }
}

struct Api {
    http: Client,
    access: String,
    credentials: Option<librespot_core::authentication::Credentials>,
    worker: SharedWorker,
    catalog: crate::metadata::CatalogClient,
    cache: Arc<Mutex<Cache>>,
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
    fn new(http: Client, events: flume::Sender<Reply>) -> Self {
        Self {
            cache: Default::default(),
            http,
            dj_worker: Default::default(),
            artist_worker: Default::default(),
            artist_task: None,
            search_task: None,
            queue: Queue::default(),
            canvas: Default::default(),
            lyric_worker: Default::default(),
            catalog_worker: Default::default(),
            tasks: Default::default(),
            lyrics_task: None,
            access: String::new(),
            user: String::new(),
            login: None,
            expires: Instant::now(),
            events,
        }
    }
    fn clear_workers(&mut self) {
        self.tasks = JoinSet::new();
        self.queue = Queue::default();
        self.artist_task = None;
        self.search_task = None;
        self.catalog_worker = Default::default();
        self.dj_worker = Default::default();
        self.artist_worker = Default::default();
        if let Some(task) = self.lyrics_task.take() {
            task.abort()
        }
        self.lyric_worker = Default::default();
        self.canvas = Default::default();
    }
    fn clear(&mut self) {
        self.clear_workers();
        self.login = None;
        self.access.clear();
        self.user.clear();
        self.cache = Default::default();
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
            self.cache = Arc::new(Mutex::new(Cache::open(&self.user)));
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
        // Keep ongoing Web API collection reads alive when adding librespot.
        self.artist_worker = Default::default();
        self.lyric_worker = Default::default();
        self.dj_worker = Default::default();
        self.canvas = Default::default();
        self.catalog_worker = crate::metadata::CatalogClient::connected(worker);

        Ok(())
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
    async fn refresh(&mut self) -> Result<()> {
        if Instant::now() >= self.expires {
            let login = self.login.clone().context("login")?;
            ensure!(login.refresh.is_some(), "missing refresh token");
            self.authenticate(login, false)
                .await
                .map_err(anyhow::Error::msg)?
        }
        Ok(())
    }

    async fn dispatch(&mut self, job: Request) {
        let lane = job.lane();
        let worker = match &job {
            Request::PlayDj(..) | Request::JumpDj(..) => &self.dj_worker,
            _ => &self.artist_worker,
        }
        .clone();
        let auth = self.refresh().await;
        let latest = match &job {
            Request::Artist(..) => Some(&mut self.artist_task),
            Request::Search(..) => Some(&mut self.search_task),
            _ => None,
        };
        let api = Api {
            http: self.http.clone(),
            access: self.access.clone(),
            credentials: self.login.as_ref().and_then(|l| l.playback.clone()),
            worker,
            catalog: self.catalog_worker.clone(),
            cache: self.cache.clone(),
            events: self.events.clone(),
        };
        let handle = self
            .tasks
            .spawn(async move { api.execute(job, auth).await });
        if let Some(key) = lane {
            self.queue.active.insert(handle.id(), key);
        } else if let Some(slot) = latest
            && let Some(old) = slot.replace(handle)
        {
            old.abort();
        }
    }
}

async fn take_worker(
    slot: &mut Option<crate::metadata::Worker>,
    credentials: &librespot_core::authentication::Credentials,
) -> Result<crate::metadata::Worker> {
    match slot.take() {
        Some(worker) => Ok(worker),
        None => crate::metadata::Worker::start(credentials).await,
    }
}

impl Api {
    async fn execute(&self, job: Request, auth: Result<()>) -> Option<Request> {
        let failed = match &job {
            Request::Discover(target, offset, _) => {
                Some(Reply::Discover(*target, *offset, Err(LoadError::Access)))
            }
            Request::Resolve(uri) => Some(Reply::Resolved(uri.clone(), None)),
            Request::SaveItem(n, item, _) => Some(Reply::SavedItem(*n, item.uri.clone(), None)),
            Request::JumpDj(_) => Some(Reply::DjJumped(false)),
            Request::Artist(uri, _) => Some(Reply::Artist(uri.clone(), Card::default())),
            _ => None,
        };
        let playback = matches!(job, Request::Play(..) | Request::PlayDj(..));
        let collection = match &job {
            Request::Load(c, _) | Request::Refresh(c) => Some(c.clone()),
            _ => None,
        };
        let result = match auth {
            Ok(()) => self.process(job).await,
            Err(e) => Err(e),
        };
        match result {
            Ok(next) => return next,
            Err(e) => {
                if let Some(c) = &collection {
                    self.cache().cancel(c);
                }
                if let Some(reply) = failed {
                    let _ = self.events.send(reply);
                    return None;
                }
                let status = e.downcast_ref::<reqwest::Error>().and_then(|e| e.status());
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
                    Reply::Failure(msg.into(), collection)
                };
                let _ = self.events.send(reply);
            }
        }
        None
    }

    fn cache(&self) -> std::sync::MutexGuard<'_, Cache> {
        self.cache.lock().expect("library cache")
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
    async fn artist(&self, uri: &str, artist: &str) -> Card {
        let mut card = Card {
            id: artist.to_owned(),
            ..Default::default()
        };
        if let Some(credentials) = &self.credentials {
            let mut slot = self.worker.lock().await;
            // Taking ownership ensures cancellation also drops the unfinished pipe.
            if let Ok(mut worker) = take_worker(&mut slot, credentials).await
                && let Ok(data) = worker.artist(uri, artist).await
            {
                card = data;
                *slot = Some(worker);
            }
        }
        if !valid(&card.id)
            && let Some(id) = track_id(uri)
            && let Ok(v) = self.get(&format!("/tracks/{id}"), &[]).await
        {
            card.id = string(&v["artists"][0]["id"])
        }
        if valid(&card.id)
            && (card.name.is_empty() || (card.photo.is_empty() && card.banner.is_empty()))
            && let Ok(v) = self.get(&format!("/artists/{}", card.id), &[]).await
        {
            if card.name.is_empty() {
                card.name = string(&v["name"]);
            }
            if card.photo.is_empty() {
                card.photo = art(&v["images"]);
            }
        }
        card
    }
    async fn send_dj(&self, id: &str, action: crate::dj::Action) -> bool {
        let Some(credentials) = &self.credentials else {
            return false;
        };
        let mut slot = self.worker.lock().await;
        if let Ok(mut worker) = take_worker(&mut slot, credentials).await
            && let Ok(accepted) = worker.dj(id.to_owned(), action).await
        {
            *slot = Some(worker);
            return accepted;
        }
        false
    }

    async fn process(&self, job: Request) -> Result<Option<Request>> {
        use Request::*;
        let force = matches!(job, Refresh(_));
        let job = match job {
            Refresh(c) => Load(c, 0),
            other => other,
        };
        let mut next = None;
        let reply = match job {
            Discover(target, offset, item) => {
                let store = self.cache().store.clone();
                let key = Store::catalog_key(target, offset, item.as_ref());
                if let Some((key, ttl)) = &key
                    && let Some(data) = store.page(key, *ttl, |old| {
                        if offset == 0 && !matches!(target, Target::Releases(..)) {
                            let _ = self.events.send(Reply::Preview(target, old));
                        }
                    })
                {
                    let _ = self.events.send(Reply::Discover(target, offset, Ok(data)));
                    return Ok(None);
                }
                let client = crate::discovery::Spotify {
                    http: self.http.clone(),
                    token: self.access.clone(),
                    credentials: self.credentials.clone(),
                    worker: self.catalog.clone(),
                    store: store.clone(),
                    events: self.events.clone(),
                };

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
                let _ = self.events.send(Reply::Discover(target, offset, result));
                return Ok(None);
            }
            SaveItem(n, item, on) => {
                let uri = &item.uri;
                let playlist = uri.strip_prefix("spotify:playlist:").is_some_and(valid);
                ensure!(playlist || uri.strip_prefix("spotify:artist:").is_some_and(valid));
                let ok = library_request(&self.http, &self.access, uri, on)
                    .send()
                    .await
                    .is_ok_and(|r| r.status().is_success());
                if ok && playlist {
                    self.cache().store.saved_playlist(&item, on);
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
                    let plan = self
                        .cache()
                        .begin(&collection, cache::now(), &self.events, force);
                    match plan {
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
                                    .cache()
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
                    .cache()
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
                library_request(&self.http, &self.access, &uri, on)
                    .send()
                    .await?
                    .error_for_status()?;
                self.cache().like(*track, on);
                if self.cache().cancel(&Collection::Liked) {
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
                self.cache().change_list(None);
                if self.cache().cancel(&Collection::Library) {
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
                self.cache().change_list(None);
                if self.cache().cancel(&Collection::Library) {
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
                self.cache().change_list(Some(&id));
                let list = Collection::List(id.clone());
                if self.cache().cancel(&list) {
                    next = Some(Load(list, 0));
                }
                Reply::Changed(id, uri, add)
            }
            Artist(uri, id) => {
                let store = self.cache().store.clone();
                let card = if let Some(card) = store.card(&uri) {
                    card
                } else {
                    let card = self.artist(&uri, &id).await;
                    store.save_card(&uri, &card);
                    card
                };
                Reply::Artist(uri, card)
            }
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
            let mut a = Account::new(http, events);
            loop {
                // Let new interactive requests overtake background pagination.
                let incoming = if let Ok(job) = rx.try_recv() {
                    Some(job)
                } else if let Some(job) = a.queue.ready() {
                    a.dispatch(job).await;
                    continue;
                } else {
                    tokio::select! {
                        job = rx.recv_async() => job.ok(),
                        Some(done) = a.tasks.join_next_with_id(), if !a.tasks.is_empty() => {
                            match done {
                                Ok((id, next)) => a.queue.finish(id, next),
                                Err(err) => a.queue.finish(err.id(), None),
                            }
                            continue;
                        }
                    }
                };
                let Some(job) = incoming else { break };
                match job {
                    Request::Login(settings, cancel) => {
                        a.clear();

                        let result = tokio::select! {
                            _=cancel=>Err("Вхід скасовано."),
                            res=a.authenticate(settings,true)=>res,
                        };
                        if let Err(message) = result {
                            a.clear();
                            let _ = a.events.send(Reply::LoginFailed(message));
                        }
                    }
                    Request::Canvas(uri, stream) => {
                        if let Some(credentials) = a.login.as_ref().and_then(|l| l.playback.clone())
                        {
                            let cache = a.canvas.clone();
                            let worker = a.lyric_worker.clone();
                            let http = a.http.clone();

                            a.tasks.spawn(async move {
                                cache.play(uri, worker, credentials, http, stream).await;
                                None
                            });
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
                                a.clear_workers();
                            }
                        }
                    }
                    Request::Logout => {
                        a.cache.lock().expect("library cache").store.clear();
                        a.clear();

                        let _ = a.events.send(Reply::LoggedOut);
                    }
                    job => {
                        a.queue.waiting.push_back(job);
                        if let Some(job) = a.queue.ready() {
                            a.dispatch(job).await;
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
    fn library_writes_send_uri_and_explicit_empty_body() {
        let http = Client::new();
        for kind in ["track", "playlist", "artist"] {
            let uri = format!("spotify:{kind}:0123456789abcdefghijkL");
            for (on, method) in [(true, Method::PUT), (false, Method::DELETE)] {
                let request = library_request(&http, "test", &uri, on).build().unwrap();
                assert_eq!(request.method(), method);
                assert_eq!(request.url().path(), "/v1/me/library");
                assert_eq!(
                    request.url().query_pairs().collect::<Vec<_>>(),
                    [("uris".into(), uri.as_str().into())]
                );
                assert_eq!(request.headers()[reqwest::header::CONTENT_LENGTH], "0");
                assert!(request.body().is_none());
            }
        }
    }

    #[tokio::test]
    async fn slow_artist_does_not_block_independent_reads_and_is_cancelled_on_skip() {
        let (events, rx) = flume::unbounded();
        let mut a = Account::new(Client::new(), events);
        a.expires = Instant::now() + Duration::from_secs(60);
        let mut login =
            Login::new(&"a".repeat(32), "fixture", "http://127.0.0.1:8888/callback").unwrap();
        login.playback =
            Some(librespot_core::authentication::Credentials::with_access_token("test"));
        a.login = Some(login);
        // Keep the worker busy without any network or real account.
        let _busy = a.artist_worker.clone().lock_owned().await;
        a.dispatch(Request::Artist("old".into(), String::new()))
            .await;
        tokio::task::yield_now().await;
        let old = a.artist_task.clone().unwrap();
        assert!(!old.is_finished());
        a.dispatch(Request::Resolve("invalid".into())).await;
        let reply = tokio::time::timeout(Duration::from_secs(1), rx.recv_async())
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(reply, Reply::Resolved(_, None)));
        assert!(!old.is_finished());
        a.dispatch(Request::Artist("new".into(), String::new()))
            .await;
        tokio::task::yield_now().await;
        assert!(old.is_finished());
        let next = a.artist_task.clone().unwrap();
        assert!(!next.is_finished());
        a.clear();
        tokio::task::yield_now().await;
        assert!(next.is_finished());
        assert!(rx.is_empty());
    }
    #[tokio::test]
    async fn scheduler_orders_writes_and_discards_invalidated_pages() {
        use Request::*;
        let mut q = Queue::default();
        let first = tokio::spawn(async {}).id();
        q.active.insert(first, Lane::Collection(Collection::Liked));
        q.waiting.push_back(Like(Box::default(), true));
        q.waiting.push_back(Load(Collection::Recent, 0));
        assert!(matches!(q.ready(), Some(Load(Collection::Recent, 0))));
        assert!(q.ready().is_none());
        q.finish(first, Some(Load(Collection::Liked, 50)));
        assert!(matches!(q.ready(), Some(Like(_, true))));
        q.finish(first, Some(Load(Collection::Liked, 0)));
        assert!(matches!(q.ready(), Some(Load(Collection::Liked, 0))));
        assert!(q.ready().is_none());
        q.active.insert(first, Lane::Player);
        q.waiting.push_back(JumpDj("device".into()));
        q.waiting.push_back(Search("music".into()));
        assert!(matches!(q.ready(), Some(Search(_))));
        assert!(q.ready().is_none());
        q.finish(first, None);
        assert!(matches!(q.ready(), Some(JumpDj(_))));
    }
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
