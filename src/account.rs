//! OAuth, library mutations and metadata. No audio backend or Connect player here.
use crate::i18n as tr;
mod playlists;
use crate::auth::{Login, SessionIssue};
use crate::cache::{self, Cache, Store};
use crate::catalog::{Batch, Item, LoadError, Target};
use crate::model::{Page, Playlist, Track};
use anyhow::{Context, Result, ensure};
use oauth2::TokenResponse;
pub use playlists::{AddItems, AddTo};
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
    Smart(u64, String),
    Tune(usize, Item, String),
    Mix(crate::mix::Request),
    Contributors(Vec<String>),
    Connect(crate::connect::Job),
    Jam(u64, crate::jam::Action),
    Discover(Target, usize, Option<Item>),
    SaveItem(usize, Item, bool),
    Login(Login, tokio::sync::oneshot::Receiver<()>),
    RetrySession,
    CancelRestore,
    Logout,
    Load(Collection, usize),
    OlderRecent(i64),
    Refresh(Collection),
    Search(crate::search::Query),
    SaveSearches(String, Vec<crate::search::Recent>),
    Resolve(String),
    Like(Box<Track>, bool),
    Edit(Option<String>, String),
    Add(AddItems, AddTo),
    Change(String, String, bool),
    Artist(String, String),
    MusicVideo(String),
    Canvas(String, crate::canvas_video::Stream),
    PlayVideo(
        Box<crate::podcast::video::Manifest>,
        tokio::sync::mpsc::Sender<crate::canvas_video::Picture>,
        tokio::sync::watch::Receiver<crate::video::Timeline>,
    ),
    EpisodeDetails(u64, String),
    Lyrics(Track, bool),
    Play(Page, String, Value),
    PlayDj(Page, String, String),
    Audio(u64, String, String, Vec<crate::playback::Setting>),
    JumpDj(String),
    AskDj(u64, String, Option<String>),
    DjIdeas(u64, String, Option<String>),
    Session(tokio::sync::oneshot::Receiver<()>),
    Reauthorize(tokio::sync::oneshot::Receiver<()>),
}
#[derive(Default, Serialize, Deserialize)]
pub struct Card {
    pub id: String,
    #[serde(default)]
    pub verified: bool,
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
#[derive(Clone, Serialize, Deserialize)]
pub struct Words {
    pub colors: Option<LyricColors>,
    pub lines: Vec<(u64, String)>,
    pub synced: bool,
    pub provider: String,
}
pub struct Identity {
    pub id: String,
    pub name: String,
    pub avatar: String,
    pub url: Option<reqwest::Url>,
}

impl Identity {
    fn parse(me: &Value) -> Option<Self> {
        Some(Self {
            id: string(&me["id"]),
            name: profile_name(me)?,
            avatar: profile_image(&me["images"]),
            url: me["id"].as_str().and_then(profile_url),
        })
    }
}

pub fn profile_image(images: &Value) -> String {
    items(images)
        .filter_map(|image| {
            let url = image["url"].as_str()?;
            crate::assets::spotify_art(&reqwest::Url::parse(url).ok()?)
                .then_some((image["width"].as_u64().unwrap_or_default(), url))
        })
        .max_by_key(|(width, _)| *width)
        .map(|(_, url)| url.to_owned())
        .unwrap_or_default()
}

pub fn valid_user(id: &str) -> bool {
    !matches!(id.trim(), "" | "." | "..")
        && id.len() <= 256
        && !id.contains([':', '/', '\\', '?', '#'])
        && !id.chars().any(char::is_control)
}

pub fn profile_url(id: &str) -> Option<reqwest::Url> {
    if !valid_user(id) {
        return None;
    }
    let mut url = reqwest::Url::parse("https://open.spotify.com/user/").ok()?;
    url.path_segments_mut().ok()?.pop_if_empty().push(id);
    Some(url)
}

pub enum Reply {
    Smart(u64, Vec<Track>),
    Tuned(usize, String, Option<Batch>),
    Mix(crate::mix::Rows, bool),
    Contributors(Vec<crate::playlist::credits::User>),
    Connect(crate::connect::Event),
    Jam(u64, crate::jam::Outcome),
    Preview(Target, Batch),
    Discover(Target, usize, Result<Batch, LoadError>),
    SavedItem(usize, String, Option<bool>),
    Save(Login),
    Profile(Identity, bool),
    SessionReady,
    Connection(Option<SessionIssue>),
    LoggedOut,
    Failure(String, Option<Collection>),
    LoginFailed(&'static str),
    Lists(usize, Vec<Playlist>),
    Tracks(
        Collection,
        usize,
        Vec<Track>,
        Vec<crate::playlist::credits::Attribution>,
        bool,
    ),
    Recent {
        before: Option<i64>,
        tracks: Vec<Track>,
        next: Option<i64>,
    },
    Resolved(String, Option<Track>),
    Results(crate::search::Query, Box<crate::search::Batch>),
    SearchHistory(Vec<crate::search::Recent>),
    SearchFailed(crate::search::Query, &'static str),
    Liked(String, bool),
    Edited(Playlist),
    Added {
        created: Option<Playlist>,
        id: String,
        added: usize,
        total: usize,
        skipped: usize,
    },
    AddFailed(&'static str),
    Changed(String, String, bool),
    AlreadyAdded(String, String),
    Artist(String, Card),
    MusicVideo(String, bool),
    ArtistHeader(usize, String, String, String),
    EpisodeDetails(u64, Option<Box<crate::podcast::Details>>),
    Lyrics(String, Result<Option<Words>, &'static str>),
    Playing(Page),
    Audio(u64, Result<crate::playback::Settings, &'static str>),
    DjJumped(bool),
    DjSent(u64, Result<(), crate::dj::Failure>),
    DjIdeas(u64, crate::dj::Menu),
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
fn playlist_item_uri(uri: &str) -> bool {
    matches!(crate::share::parts(uri), Some(("track" | "episode", _)))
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
fn playability(obj: &Value) -> Option<bool> {
    // A relinked recording can be playable even when the original is restricted.
    obj["is_playable"].as_bool().or_else(|| {
        let restricted = obj["restrictions"]["reason"]
            .as_str()
            .is_some_and(|reason| !reason.trim().is_empty());
        (restricted
            || obj["available_markets"]
                .as_array()
                .is_some_and(Vec::is_empty))
        .then_some(false)
    })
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
        explicit: obj["explicit"].as_bool(),
        playable: playability(obj),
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
        release_date: string(&obj["album"]["release_date"]),
        art: 0,
        ..Track::with_duration_ms(obj["duration_ms"].as_u64().unwrap_or_default())
    })
}
pub(crate) fn playlist(v: &Value) -> Option<Playlist> {
    let id = v["id"].as_str().filter(|s| valid(s))?;
    Some(Playlist {
        credits: Default::default(),
        title: string(&v["name"]),
        uri: format!("spotify:playlist:{id}"),
        owner: string(&v["owner"]["display_name"]),
        owner_id: string(&v["owner"]["id"]),
        collaborative: v["collaborative"].as_bool().unwrap_or_default(),
        public: v["public"].as_bool(),
        saves: v["followers"]["total"].as_u64(),
        description: crate::metadata::plain_text(v["description"].as_str().unwrap_or_default()),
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
    issue: Option<SessionIssue>,
    retry_at: Option<tokio::time::Instant>,
    attempts: u32,
    dj_worker: SharedWorker,
    jam_worker: SharedWorker,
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
    Audio,
    Shows,
    Episodes,
    Collection(Collection),
    Save(String),
}
impl Request {
    fn lane(&self) -> Option<Lane> {
        use Request::*;
        Some(match self {
            Play(..) | PlayDj(..) | JumpDj(..) | AskDj(..) | Connect(_) => Lane::Player,
            Audio(..) => Lane::Audio,
            Load(c, _) | Refresh(c) => Lane::Collection(c.clone()),
            OlderRecent(_) => Lane::Collection(Collection::Recent),
            Discover(Target::SavedShows, ..) => Lane::Shows,
            SaveItem(_, item, _) if item.kind == crate::Kind::Show => Lane::Shows,
            Discover(Target::Detail(_), _, Some(item))
                if item.uri == crate::catalog::EPISODES_URI =>
            {
                Lane::Episodes
            }
            Like(track, _) if track.uri.starts_with("spotify:episode:") => Lane::Episodes,
            Like(..) => Lane::Collection(Collection::Liked),
            Edit(..) | Add(_, AddTo::New(_)) => Lane::Collection(Collection::Library),
            Add(_, AddTo::Existing(id)) => Lane::Collection(Collection::List(id.clone())),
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
    deferred_reads: VecDeque<Request>,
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
        return Err(tr::select_soloist());
    };
    if candidates.next().is_some() {
        return Err(tr::duplicate_devices());
    }
    target["id"]
        .as_str()
        .filter(|s| !s.is_empty() && (!active_only || target["is_active"] == true))
        .ok_or(tr::select_soloist())
}
impl Account {
    fn new(http: Client, events: flume::Sender<Reply>) -> Self {
        Self {
            cache: Default::default(),
            http,
            dj_worker: Default::default(),
            jam_worker: Default::default(),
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
            issue: None,
            retry_at: None,
            attempts: 0,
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
        self.jam_worker = Default::default();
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
        self.issue = None;
        self.retry_at = None;
        self.attempts = 0;
        self.access.clear();
        self.user.clear();
        self.cache = Default::default();
        self.expires = Instant::now()
    }
    fn connection(&mut self, issue: Option<SessionIssue>) {
        self.retry_at = if issue == Some(SessionIssue::Offline) {
            let delay = (2u64 << self.attempts.min(5)).min(60);
            self.attempts = self.attempts.saturating_add(1);
            Some(tokio::time::Instant::now() + Duration::from_secs(delay))
        } else {
            self.attempts = 0;
            None
        };
        if issue != Some(SessionIssue::Offline) {
            self.queue.waiting.append(&mut self.queue.deferred_reads);
        }
        if self.issue != issue {
            self.issue = issue;
            let _ = self.events.send(Reply::Connection(issue));
        }
    }

    async fn recover(&mut self) {
        let Some(login) = self.login.clone().filter(|l| l.refresh.is_some()) else {
            self.retry_at = None;
            return;
        };
        let result = self.authenticate(login, self.user.is_empty()).await;
        let issue = result.err();
        if self.issue == issue {
            // Complete a manual retry even if the failure hasn't changed.
            let _ = self.events.send(Reply::Connection(issue));
        }
        self.connection(issue);
    }

    async fn authenticate(&mut self, mut login: Login, initial: bool) -> Result<(), SessionIssue> {
        let token = login.token(&self.http).await?;
        let access = token.access_token().secret();
        // A refresh token may be rotated. Persist it before a second network
        // request can fail. Don't replace a different signed-in account until
        // we have verified the identity chosen in the browser.
        let restoring = login.refresh.is_some();
        if let Some(refresh) = token.refresh_token() {
            login.refresh = Some(refresh.secret().clone());
        }
        let save_early = (restoring || self.user.is_empty()) && token.refresh_token().is_some();
        if save_early {
            self.login = Some(login.clone());
            let _ = self.events.send(Reply::Save(login.clone()));
        }
        let mut save = !save_early && !restoring;
        let identity = if initial {
            let res = self
                .http
                .get(format!("{API}/me"))
                .bearer_auth(access)
                .send()
                .await
                .map_err(|_| SessionIssue::Offline)?;
            match res.status().as_u16() {
                401 => {
                    return Err(SessionIssue::SignIn(tr::rejected_session()));
                }
                403 => {
                    return Err(SessionIssue::SignIn(tr::check_dashboard()));
                }
                200 => (),
                _ => return Err(SessionIssue::Offline),
            }
            let me = res
                .json::<Value>()
                .await
                .map_err(|_| SessionIssue::Offline)?;
            let mut identity = Identity::parse(&me).ok_or(SessionIssue::Offline)?;
            let user = me["id"]
                .as_str()
                .or(me["account_id"].as_str())
                .filter(|id| !id.is_empty())
                .ok_or(SessionIssue::Offline)?;
            if login
                .playback
                .as_ref()
                .is_some_and(|c| c.username.as_deref() != Some(user))
            {
                login.playback = None;
                save = true;
            }
            // A saved grant can expire. Verify it once at sign-in and keep
            // that worker for catalog requests. Token refreshes skip this step.
            let worker = match &login.playback {
                Some(credentials) => crate::metadata::Worker::start(credentials).await.ok(),
                None => None,
            };
            if !self.user.is_empty() {
                self.clear_workers();
            }
            let connected = worker.is_some();
            if let Some(worker) = worker {
                self.catalog_worker = crate::metadata::CatalogClient::connected(worker);
            }
            self.user = user.to_owned();
            identity.id.clone_from(&self.user);
            self.cache = Arc::new(Mutex::new(Cache::open(&self.user)));
            Some((identity, connected))
        } else {
            None
        };
        self.access = access.clone();
        self.expires = Instant::now()
            + token
                .expires_in()
                .unwrap_or(Duration::from_secs(3600))
                .saturating_sub(Duration::from_secs(90));
        if save && login.refresh.is_some() {
            let _ = self.events.send(Reply::Save(login.clone()));
        }
        let saved_grant = login.playback.is_some();
        self.login = Some(login);
        if let Some((identity, connected)) = identity {
            let _ = self.events.send(Reply::Profile(identity, connected));
            if saved_grant && !connected {
                // Keep the grant for the next launch in case the failure was transient.
                let _ = self.events.send(Reply::LoginFailed(tr::session_failed()));
            }
            let searches = self.cache.lock().expect("library cache").store.searches();
            let _ = self.events.send(Reply::SearchHistory(searches));
        }
        Ok(())
    }
    async fn authorize_session(&mut self) -> Result<(), &'static str> {
        let token = crate::auth::authorize_session(&self.http).await?;
        let (worker, credentials) = crate::metadata::Worker::connect(
            &librespot_core::authentication::Credentials::with_access_token(token),
        )
        .await
        .map_err(|_| tr::session_failed())?;
        if self.user.is_empty() || credentials.username.as_deref() != Some(self.user.as_str()) {
            return Err(tr::library_account());
        }
        let login = self.login.as_mut().ok_or(tr::sign_in_first())?;
        login.playback = Some(credentials);
        let _ = self.events.send(Reply::Save(login.clone()));
        // Keep ongoing Web API collection reads alive when adding librespot.
        self.artist_worker = Default::default();
        self.lyric_worker = Default::default();
        self.dj_worker = Default::default();
        self.jam_worker = Default::default();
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
                _ if external && track_id(&track.uri).is_some() => {
                    crate::lyrics::lookup(&http, &track)
                        .await
                        .map_err(|_| tr::lrclib_failed())
                }
                Ok(None) => Ok(None),
                Err(_) if session.is_none() => Err(tr::connect_librespot()),
                Err(_) if track.uri.starts_with("spotify:episode:") => Err(tr::spotify_offline()),
                Err(_) => Err(tr::lyrics_offline()),
            };
            let _ = events.send(Reply::Lyrics(track.uri, result));
        }));
    }
    async fn refresh(&mut self) -> Result<()> {
        if Instant::now() >= self.expires {
            let login = self.login.clone().context("login")?;
            ensure!(login.refresh.is_some(), "missing refresh token");
            if self.issue.is_none()
                && let Err(issue) = self.authenticate(login, false).await
            {
                self.connection(Some(issue));
            }
            if let Some(issue) = self.issue {
                anyhow::bail!(issue.message());
            }
        }
        Ok(())
    }

    async fn dispatch(&mut self, job: Request) {
        let lane = job.lane();
        let worker = match &job {
            Request::PlayDj(..) | Request::JumpDj(..) | Request::AskDj(..) | Request::Audio(..) => {
                &self.dj_worker
            }
            Request::Jam(..) => &self.jam_worker,
            _ => &self.artist_worker,
        }
        .clone();
        let auth = self.refresh().await;
        // Resume interrupted pagination after token recovery. Never replay a
        // write or a playback command when the user has since moved on.
        if self.issue == Some(SessionIssue::Offline)
            && matches!(
                job,
                Request::Load(..)
                    | Request::OlderRecent(_)
                    | Request::Refresh(_)
                    | Request::Discover(..)
            )
        {
            self.queue.deferred_reads.push_back(job);
            return;
        }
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
        if let Request::Jam(key, action) = job {
            let result = if auth.is_ok() {
                self.jam(action).await
            } else {
                Err(crate::jam::Failure::Offline)
            };
            let _ = self.events.send(Reply::Jam(key, result));
            return None;
        }
        if let Request::Connect(request) = job {
            let event = request.run(&self.http, &self.access, auth.is_ok()).await;
            let _ = self.events.send(Reply::Connect(event));
            return None;
        }
        let failed = match &job {
            Request::Smart(key, _) => Some(Reply::Smart(*key, vec![])),
            Request::Tune(n, item, _) => Some(Reply::Tuned(*n, item.uri.clone(), None)),
            Request::Mix(_) => Some(Reply::Mix(vec![], false)),
            Request::Contributors(_) => Some(Reply::Contributors(vec![])),
            Request::Discover(target, offset, _) => {
                Some(Reply::Discover(*target, *offset, Err(LoadError::Access)))
            }
            Request::EpisodeDetails(serial, _) => Some(Reply::EpisodeDetails(*serial, None)),
            Request::Resolve(uri) => Some(Reply::Resolved(uri.clone(), None)),
            Request::SaveItem(n, item, _) => Some(Reply::SavedItem(*n, item.uri.clone(), None)),
            Request::Audio(key, ..) => Some(Reply::Audio(*key, Err(tr::request_failed()))),
            Request::JumpDj(_) => Some(Reply::DjJumped(false)),
            Request::AskDj(key, ..) => {
                Some(Reply::DjSent(*key, Err(tr::dj_request_failed().into())))
            }
            Request::DjIdeas(key, ..) => Some(Reply::DjIdeas(*key, Default::default())),
            Request::Artist(uri, _) => Some(Reply::Artist(uri.clone(), Card::default())),
            Request::MusicVideo(uri) => Some(Reply::MusicVideo(uri.clone(), false)),
            _ => None,
        };
        let search = match &job {
            Request::Search(q) => Some(q.clone()),
            _ => None,
        };
        let adding = matches!(job, Request::Add(..));
        let playback = matches!(job, Request::Play(..) | Request::PlayDj(..));
        let collection = match &job {
            Request::Load(c, _) | Request::Refresh(c) => Some(c.clone()),
            Request::OlderRecent(_) => Some(Collection::Recent),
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
                    Some(403) => tr::restricted(),
                    Some(429) => tr::rate_limited(),
                    Some(401) => tr::sign_in_again(),
                    _ => tr::request_failed(),
                };
                let reply = if let Some(q) = search {
                    Reply::SearchFailed(q, msg)
                } else if adding {
                    Reply::AddFailed(msg)
                } else if playback {
                    Reply::PlaybackError(if status.is_some_and(|s| s == 403) {
                        tr::control_denied()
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
    async fn search(&self, q: &crate::search::Query) -> Result<crate::search::Batch> {
        use crate::search::{Batch, Tab};
        if let Some(path) = q.direct() {
            return Ok(Batch::parse(&self.get(&path, &[]).await?, q));
        }
        if let Some(id) = q.profile_id() {
            let credentials = self.credentials.as_ref().context("missing session")?;
            let uri = format!("spotify:user:{id}");
            let page = self
                .catalog
                .load(credentials, tr::current(), &uri, 0)
                .await?;
            return Batch::profile(&id, page).context("missing profile");
        }
        let profiles = async {
            let credentials = self.credentials.as_ref().context("missing session")?;
            let uri = format!("{}{}", crate::discovery::PROFILE_SEARCH, q.term);
            self.catalog
                .load(credentials, tr::current(), &uri, q.offset)
                .await
        };
        if q.tab == Tab::Profiles {
            return Ok(Batch::default().with_profiles(profiles.await?));
        }
        let offset = q.offset.to_string();
        let params = [
            ("type", q.tab.types()),
            ("q", q.term.as_str()),
            ("limit", "10"),
            ("offset", offset.as_str()),
            (
                "best_match",
                if q.tab == Tab::All { "true" } else { "false" },
            ),
        ];
        let media = self.get("/search", &params);
        if q.tab != Tab::All || self.credentials.is_none() {
            return Ok(Batch::parse(&media.await?, q));
        }
        // A missing or slow metadata session must not break music search.
        let (media, profiles) = tokio::join!(
            media,
            tokio::time::timeout(Duration::from_secs(2), profiles)
        );
        let page = profiles.ok().and_then(Result::ok).unwrap_or_else(|| {
            // Retry independently when the user selects Profiles.
            crate::catalog::Batch {
                next: Some(0),
                ..Default::default()
            }
        });
        let batch = match media {
            Ok(value) => Batch::parse(&value, q),
            Err(_) if !page.items.is_empty() => Batch::default(),
            Err(err) => return Err(err),
        };
        Ok(batch.with_profiles(page))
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
    async fn audio(
        &self,
        name: String,
        expected: String,
        changes: Vec<crate::playback::Setting>,
    ) -> Result<crate::playback::Settings, &'static str> {
        let credentials = self.credentials.as_ref().ok_or(tr::connect_librespot())?;
        let id = if let Some(local) = crate::soloist::device_id() {
            local
        } else {
            let devices = self
                .get("/me/player/devices", &[])
                .await
                .map_err(|_| tr::devices_failed())?;
            soloist_id(&devices, &name, false)?.to_owned()
        };
        if !changes.is_empty() && expected != id {
            return Err(tr::device_changed());
        }
        let mut slot = self.worker.lock().await;
        let mut worker = take_worker(&mut slot, credentials)
            .await
            .map_err(|_| tr::session_failed())?;
        let error = if changes.is_empty() {
            tr::load_failed()
        } else {
            tr::save_failed()
        };
        let result = worker.audio(id, name, changes).await.map_err(|_| error)?;
        *slot = Some(worker);
        result.ok_or(error)
    }
    async fn jam(&self, action: crate::jam::Action) -> crate::jam::Outcome {
        use crate::jam::Failure;
        let credentials = self.credentials.as_ref().ok_or(Failure::SignIn)?;
        let mut slot = self.worker.lock().await;
        let mut worker = take_worker(&mut slot, credentials)
            .await
            .map_err(|_| Failure::Offline)?;
        let result = worker.jam(action).await.map_err(|_| Failure::Unconfirmed)?;
        if !matches!(result, Err(Failure::SignIn | Failure::Offline)) {
            *slot = Some(worker);
        }
        result
    }
    async fn send_dj(
        &self,
        device: &str,
        action: crate::dj::Action,
    ) -> Result<(), crate::dj::Failure> {
        use crate::dj::{Action, Failure, Outcome};
        let credentials = self.credentials.as_ref().ok_or(tr::dj_requires_session())?;
        let starting = matches!(action, Action::Start(_));
        // For an active managed Soloist the local UUID is already known.
        // Discovery is still required for custom endpoints and activation.
        let target = async {
            if !starting && let Some(id) = crate::soloist::device_id() {
                return Ok(id);
            }
            let devices = self.get("/me/player/devices", &[]).await.map_err(|e| {
                if e.downcast_ref::<reqwest::Error>().and_then(|e| e.status())
                    == Some(reqwest::StatusCode::TOO_MANY_REQUESTS)
                {
                    Failure::RateLimited(None)
                } else {
                    Failure::Message(tr::devices_failed())
                }
            })?;
            Ok::<_, Failure>(soloist_id(&devices, device, !starting)?.to_owned())
        };
        let mut slot = self.worker.lock().await;
        let (id, worker) = tokio::join!(target, take_worker(&mut slot, credentials));
        *slot = Some(worker.map_err(|_| tr::dj_failed())?);
        let id = id?;
        let mut worker = slot.take().expect("connected DJ worker");
        let outcome = worker.dj(id, action).await.map_err(|_| tr::dj_timeout())?;
        *slot = Some(worker);
        match outcome {
            Outcome::Accepted => Ok(()),
            Outcome::RateLimited(seconds) => Err(Failure::RateLimited(seconds)),
            Outcome::Rejected if starting => Err(tr::dj_start_failed().into()),
            Outcome::Rejected => Err(tr::dj_request_failed().into()),
        }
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
            Smart(key, uri) => Reply::Smart(
                key,
                self.catalog
                    .smart(self.credentials.as_ref().context("missing session")?, uri)
                    .await?,
            ),
            Tune(n, item, signal) => {
                let credentials = self
                    .credentials
                    .as_ref()
                    .context("missing streaming grant")?;
                let data = self
                    .catalog
                    .tune(credentials, item.uri.clone(), signal)
                    .await?;
                if let Some((key, _)) = Store::catalog_key(Target::Detail(n), 0, Some(&item)) {
                    self.cache().store.save_home(&key, &data);
                }
                Reply::Tuned(n, item.uri, Some(data))
            }
            Contributors(ids) => Reply::Contributors(
                self.catalog
                    .contributors(self.credentials.as_ref().context("missing session")?, ids)
                    .await?,
            ),
            Mix(mut job) => {
                let store = self.cache().store.clone();
                let mut rows = Vec::new();
                let total = job.uris.len();
                let part = job.part;
                job.uris.retain(|uri| {
                    if let Some(data) = store.mix(part, uri) {
                        rows.push((uri.clone(), data));
                        false
                    } else {
                        true
                    }
                });
                if !job.uris.is_empty()
                    && let Some(auth) = &self.credentials
                    && let Ok(fresh) = self.catalog.mix(auth, job).await
                {
                    for (uri, data) in &fresh {
                        store.save_mix(part, uri, data);
                    }
                    rows.extend(fresh);
                }
                let complete = rows.len() == total;
                let _ = self.events.send(Reply::Mix(rows, complete));
                return Ok(None);
            }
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
                let prefix = match item.kind {
                    crate::Kind::Playlist | crate::Kind::Dj => "spotify:playlist:",
                    crate::Kind::Artist => "spotify:artist:",
                    crate::Kind::Album => "spotify:album:",
                    crate::Kind::Show => "spotify:show:",
                    _ => anyhow::bail!("unsupported library item"),
                };
                ensure!(uri.strip_prefix(prefix).is_some_and(valid));
                let ok = library_request(&self.http, &self.access, uri, on)
                    .send()
                    .await
                    .is_ok_and(|r| r.status().is_success());
                if ok {
                    self.cache().store.saved_item(&item, on);
                }
                Reply::SavedItem(n, item.uri, ok.then_some(on))
            }
            OlderRecent(before) => {
                let page = self
                    .get(
                        "/me/player/recently-played",
                        &[("limit", "50"), ("before", &before.to_string())],
                    )
                    .await?;
                let (tracks, next) = cache::recent_page(&page, Some(before))?;
                Reply::Recent {
                    before: Some(before),
                    tracks,
                    next,
                }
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
                if matches!(collection, Collection::List(_)) {
                    params.push(("additional_types", "track,episode"));
                }
                let page = self.get(&path, &params).await?;
                return Ok(self
                    .cache()
                    .page(&collection, offset, &page, cache::now(), &self.events)?
                    .map(|n| Load(collection, n)));
            }
            EpisodeDetails(serial, uri) => {
                let credentials = self.credentials.as_ref().context("missing session")?;
                let mut slot = self.worker.lock().await;
                let mut worker = take_worker(&mut slot, credentials).await?;
                let info = worker.episode(&uri).await?;
                *slot = Some(worker);
                Reply::EpisodeDetails(serial, Some(info))
            }
            Resolve(uri) => {
                let t = match crate::share::parts(&uri) {
                    Some(("episode", id)) => crate::podcast::episode(
                        &self.get(&format!("/episodes/{id}"), &[]).await?,
                        None,
                    ),
                    Some(("track", id)) => track(&self.get(&format!("/tracks/{id}"), &[]).await?),
                    _ => anyhow::bail!("invalid media URI"),
                };
                Reply::Resolved(uri, t)
            }
            Search(q) => {
                let batch = self.search(&q).await?;
                Reply::Results(q, Box::new(batch))
            }
            Like(track, on) => {
                let uri = track.uri.clone();
                let episode = matches!(crate::share::parts(&uri), Some(("episode", _)));
                ensure!(episode || track_id(&uri).is_some());
                library_request(&self.http, &self.access, &uri, on)
                    .send()
                    .await?
                    .error_for_status()?;
                if episode {
                    self.cache().store.saved_episode(*track, on);
                } else {
                    self.cache().like(*track, on);
                    if self.cache().cancel(&Collection::Liked) {
                        next = Some(Load(Collection::Liked, 0));
                    }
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
                let list = self.create_playlist(&name).await?;
                self.cache().change_list(None);
                if self.cache().cancel(&Collection::Library) {
                    next = Some(Load(Collection::Library, 0));
                }
                Reply::Edited(list)
            }
            Add(source, destination) => {
                let reply = self.add_items(source, destination).await?;
                if let Reply::Added { id, created, .. } = &reply {
                    self.cache().change_list(Some(id));
                    let collection = if created.is_some() {
                        Collection::Library
                    } else {
                        Collection::List(id.clone())
                    };
                    if self.cache().cancel(&collection) {
                        next = Some(Load(collection, 0));
                    }
                }
                reply
            }
            Change(id, uri, add) => {
                ensure!(valid(&id) && playlist_item_uri(&uri));
                // Check only the chosen destination, inside its serialized write lane.
                // Never fetch the user's entire library when opening the picker.
                if add {
                    let cached = self.cache().contains_track(&id, &uri, cache::now());
                    let present = match cached {
                        Some(present) => present,
                        None => self
                            .source_items(AddItems::Playlist(id.clone()))
                            .await?
                            .contains(&uri),
                    };
                    if present {
                        let _ = self.events.send(Reply::AlreadyAdded(id, uri));
                        return Ok(None);
                    }
                }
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
            MusicVideo(uri) => {
                let credentials = self.credentials.as_ref().context("missing session")?;
                let available = self.catalog.has_music_video(credentials, &uri).await?;
                Reply::MusicVideo(uri, available)
            }
            Artist(uri, id) => {
                let store = self.cache().store.clone();
                let card = if let Some(card) =
                    store.card(&uri).filter(|card| !valid(&id) || card.id == id)
                {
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
                match self.send_dj(&device, crate::dj::Action::Start(uri)).await {
                    Ok(()) => Reply::Playing(page),
                    Err(error) => Reply::PlaybackError(error.message()),
                }
            }
            Audio(key, name, id, changes) => Reply::Audio(key, self.audio(name, id, changes).await),
            JumpDj(device) => {
                Reply::DjJumped(self.send_dj(&device, crate::dj::Action::Jump).await.is_ok())
            }
            AskDj(key, device, text) => Reply::DjSent(
                key,
                self.send_dj(&device, crate::dj::Action::Prompt(text)).await,
            ),
            // Read-only menu lookups must never hold the DJ command worker.
            DjIdeas(key, track, context) => {
                let credentials = self
                    .credentials
                    .as_ref()
                    .context("missing streaming grant")?;
                let menu = self.catalog.dj_menu(credentials, track, context).await?;
                Reply::DjIdeas(key, menu)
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
                let deadline = a.retry_at;
                // Let new interactive requests overtake background pagination.
                let incoming = if let Ok(job) = rx.try_recv() {
                    Some(job)
                } else if let Some(job) = a.queue.ready() {
                    a.dispatch(job).await;
                    continue;
                } else {
                    tokio::select! {
                        job = rx.recv_async() => job.ok(),
                        _ = async { if let Some(t) = deadline { tokio::time::sleep_until(t).await } }, if deadline.is_some() => Some(Request::RetrySession),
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
                    // Serialize local writes in input order, including while offline.
                    Request::SaveSearches(user, entries) => {
                        if !user.is_empty() && user == a.user
                            && a.cache.lock().expect("library cache").store.save_searches(&entries).is_err()
                        {
                            let _ = a.events.send(Reply::Failure(tr::save_failed().into(), None));
                        }
                    }
                    Request::RetrySession => {
                        if a.issue.is_some() { a.recover().await; }
                    }
                    Request::CancelRestore => {
                        if a.user.is_empty() { a.clear(); }
                    }
                    Request::Login(settings, cancel) => {
                        a.clear();
                        if settings.refresh.is_some() {
                            a.login = Some(settings.clone());
                        }
                        let result = tokio::select! {
                            _=cancel=> {a.clear(); let _ = a.events.send(Reply::LoginFailed(tr::cancelled())); continue;},
                            res=a.authenticate(settings,true)=>res,
                        };
                        if let Err(issue) = result {
                            if a.login.is_some() {
                                a.connection(Some(issue));
                            } else {
                                let _ = a.events.send(Reply::LoginFailed(issue.message()));
                            }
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
                    Request::PlayVideo(manifest, frames, timeline) => {
                        a.tasks.spawn(async move {
                            let _ = crate::video::episode(manifest, frames, timeline).await;
                            None
                        });
                    }
                    Request::Lyrics(track, external) => a.lyrics(track, external),
                    Request::Session(cancel) => {
                        let result = tokio::select! {
                            _=cancel=>Err(tr::cancelled()),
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
                                _=cancel=>Err(SessionIssue::SignIn(tr::cancelled())),
                                res=a.authenticate(settings,true)=>res,
                            };
                            if let Err(issue) = result {
                                let _ = a.events.send(Reply::LoginFailed(issue.message()));
                            } else {
                                a.connection(None);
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
    fn podcast_writes_follow_their_own_library_reads() {
        let mut catalog = crate::catalog::Catalog::default();
        let n = catalog.episode_collection();
        let mut item = catalog.entries[n].item.clone();
        let episodes = Request::Discover(Target::Detail(n), 0, Some(item.clone())).lane();
        let shows = Request::Discover(Target::SavedShows, 0, None).lane();
        item.uri = "spotify:show:1234567890123456789012".into();
        let episode = Track {
            uri: "spotify:episode:1234567890123456789012".into(),
            ..Default::default()
        };
        assert!(episodes.is_some() && shows.is_some() && episodes != shows);
        assert!(episodes == Request::Like(Box::new(episode), true).lane());
        assert!(shows == Request::SaveItem(0, item, false).lane());
        assert!(episodes != Request::Load(Collection::Liked, 0).lane());
        assert!(shows != Request::Load(Collection::Library, 0).lane());
    }
    #[tokio::test]
    async fn network_loss_keeps_both_grants_and_schedules_recovery() {
        // Drop the proxy connection before OAuth can reach the network.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy =
            reqwest::Proxy::all(format!("http://{}", listener.local_addr().unwrap())).unwrap();
        tokio::spawn(async move {
            let _ = listener.accept().await;
        });
        let http = Client::builder()
            .proxy(proxy)
            .timeout(Duration::from_secs(2))
            .build()
            .unwrap();
        let (events, rx) = flume::unbounded();
        let mut a = Account::new(http, events);
        let mut login = Login::new(&"a".repeat(32), "fixture", crate::auth::DEFAULT_URI).unwrap();
        login.refresh = Some("refresh".into());
        login.playback =
            Some(librespot_core::authentication::Credentials::with_access_token("fixture"));
        let original = serde_json::to_vec(&login).unwrap();
        a.login = Some(login);
        a.recover().await;
        assert!(matches!(
            rx.try_recv(),
            Ok(Reply::Connection(Some(SessionIssue::Offline)))
        ));
        assert_eq!(
            serde_json::to_vec(a.login.as_ref().unwrap()).unwrap(),
            original
        );
        assert!(a.retry_at.is_some());
        assert_eq!(a.attempts, 1);
        a.dispatch(Request::Load(Collection::Liked, 50)).await;
        assert!(a.queue.ready().is_none());
        for _ in 0..10 {
            a.connection(Some(SessionIssue::Offline));
        }
        let delay = a.retry_at.unwrap() - tokio::time::Instant::now();
        assert!((59..=60).contains(&delay.as_secs()));
        assert!(rx.is_empty());
        a.connection(Some(SessionIssue::SignIn("revoked")));
        assert!(a.retry_at.is_none());
        assert!(a.login.is_some());
        a.connection(None);
        assert_eq!(a.attempts, 0);
        assert!(matches!(
            a.queue.ready(),
            Some(Request::Load(Collection::Liked, 50))
        ));
    }

    #[test]
    fn library_writes_send_uri_and_explicit_empty_body() {
        let http = Client::new();
        for kind in ["track", "playlist", "artist", "album"] {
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
        q.waiting.push_back(Search(crate::search::Query {
            term: "music".into(),
            ..Default::default()
        }));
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
    fn playlist_visibility_and_saves_require_metadata() {
        let mut v = json!({"id":"6rqhFgbbKwnb9MLmUQDhG6","name":"Mood"});
        let pl = playlist(&v).unwrap();
        assert_eq!((pl.public, pl.saves), (None, None));
        v["public"] = json!(true);
        v["followers"] = json!({"total":2});
        let pl = playlist(&v).unwrap();
        assert_eq!((pl.public, pl.saves), (Some(true), Some(2)));
    }

    #[test]
    fn availability_distinguishes_restrictions_relinking_and_missing_metadata() {
        let uri = "spotify:track:2L83xcI0jiClBPjQuUacd0";
        for (fields, expected) in [
            (json!({"is_playable":false}), Some(false)),
            (json!({"restrictions":{"reason":"market"}}), Some(false)),
            (json!({"available_markets":[]}), Some(false)),
            (json!({"available_markets":["GB"]}), None),
            (json!({"is_playable":null,"restrictions":{}}), None),
            (
                json!({"is_playable":true,"linked_from":{"uri":"spotify:track:1111111111111111111111"}}),
                Some(true),
            ),
        ] {
            let mut item = fields;
            item["uri"] = json!(uri);
            for row in [json!({"item": item}), json!({"track":item}), item] {
                let parsed = track(&row).unwrap();
                assert_eq!(parsed.playable, expected);
                assert_eq!(parsed.uri, uri);
            }
        }
    }

    #[test]
    fn handles_both_playlist_formats() {
        let t = json!({"name":"Song","uri":"spotify:track:6rqhFgbbKwnb9MLmUQDhG6","duration_ms":3333,"artists":[{"name":"Someone"}],"explicit":true});
        for key in ["track", "item"] {
            let parsed = track(&json!({(key):t})).unwrap();
            assert_eq!(parsed.seconds, 3);
            assert_eq!(parsed.duration_ms(), 3333);
            assert_eq!(parsed.explicit, Some(true));
            assert_eq!(parsed.artist, "Someone")
        }
        assert!(track(&Value::Null).is_none());
    }
}
