//! OAuth, library mutations and metadata. No audio backend or Connect player here.
use crate::auth::Login;
use crate::model::{Playlist, Track};
use anyhow::{Context, Result, ensure};
use oauth2::TokenResponse;
use reqwest::{Client, Method};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
const API: &str = "https://api.spotify.com/v1";

#[derive(Clone, PartialEq, Debug)]
pub enum Collection {
    Library,
    Liked,
    Recent,
    List(String),
}
pub enum Request {
    Login(Login, tokio::sync::oneshot::Receiver<()>),
    Logout,
    Load(Collection, usize),
    Search(String),
    Like(String, bool),
    Edit(Option<String>, String),
    Change(String, String, bool),
    Artist(String, String),
    Lyrics(String),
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
pub enum Reply {
    Save(Login),
    Profile(String),
    LoggedOut,
    Failure(String),
    LoginFailed(&'static str),
    Lists(usize, Vec<Playlist>),
    Tracks(Collection, usize, Vec<Track>, bool),
    Results(String, Vec<Track>),
    Liked(String, bool),
    Edited(Playlist),
    Changed(String, String, bool),
    Artist(String, Card),
    Lyrics(String, Option<Words>),
}
pub fn string(v: &Value) -> String {
    v.as_str().unwrap_or_default().into()
}
pub fn items(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}
pub fn valid(id: &str) -> bool {
    id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric())
}
pub fn track_id(uri: &str) -> Option<&str> {
    uri.strip_prefix("spotify:track:").filter(|id| valid(id))
}
fn art(images: &Value) -> String {
    string(&images[0]["url"])
}
fn track(v: &Value) -> Option<Track> {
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
        artist_id: string(&obj["artists"][0]["id"]),
        album: string(&obj["album"]["name"]),
        image: art(&obj["album"]["images"]),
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
fn playlist(v: &Value) -> Option<Playlist> {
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
struct Account {
    http: Client,
    access: String,
    login: Option<Login>,
    expires: Instant,
    session: Option<crate::metadata::Worker>,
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
impl Account {
    fn clear(&mut self) {
        self.login = None;
        self.access.clear();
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
        let name = if initial {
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
            Some(profile_name(&me).ok_or("Spotify не повернув профіль.")?)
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
        self.login = Some(login);
        if let Some(name) = name {
            let _ = self.events.send(Reply::Profile(name));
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
    async fn metadata(&mut self) -> Option<&mut crate::metadata::Worker> {
        if self.session.is_none() && Instant::now() >= self.retry_after {
            let login = self.login.as_ref()?;
            self.session = crate::metadata::Worker::start(&login.client_id, &self.access)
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
    async fn lyrics(&mut self, uri: &str) -> Option<Words> {
        match self.metadata().await?.lyrics(uri).await {
            Ok(data) => data,
            Err(_) => {
                self.session = None;
                None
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
        let mut next = None;
        let reply = match job {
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
                let n = offset.to_string();
                let mut params = vec![("limit", "50")];
                if collection != Collection::Recent {
                    params.push(("offset", &n))
                }
                let page = self.get(&path, &params).await?;
                let rows = page["items"].as_array().context("items")?;
                if !rows.is_empty() && page["next"].is_string() && collection != Collection::Recent
                {
                    next = Some(Load(collection.clone(), offset + rows.len()))
                }
                if collection == Collection::Library {
                    Reply::Lists(offset, rows.iter().filter_map(playlist).collect())
                } else {
                    Reply::Tracks(
                        collection,
                        offset,
                        rows.iter().filter_map(track).collect(),
                        next.is_none(),
                    )
                }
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
            Like(uri, on) => {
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
                Reply::Changed(id, uri, add)
            }
            Artist(uri, id) => Reply::Artist(uri.clone(), self.artist(&uri, &id).await),
            Lyrics(uri) => Reply::Lyrics(uri.clone(), self.lyrics(&uri).await),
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
                http,
                session: None,
                access: String::new(),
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
                if let Request::Load(ref list, 0) = job {
                    pages.retain(|pending| !matches!(pending,Request::Load(c,_) if c==list))
                }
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
                    Request::Logout => {
                        a.clear();
                        pages.clear();
                        let _ = a.events.send(Reply::LoggedOut);
                    }
                    job => match a.process(job).await {
                        Ok(Some(next)) => pages.push_back(next),
                        Ok(None) => (),
                        Err(e) => {
                            let status =
                                e.downcast_ref::<reqwest::Error>().and_then(|e| e.status());
                            let msg = match status.map(|s| s.as_u16()) {
                                Some(403) => "Spotify обмежив доступ до цих даних",
                                Some(429) => "Ліміт запитів Spotify. Повтори пізніше",
                                Some(401) => "Увійди в Spotify знову",
                                _ => "Не вдалося виконати запит Spotify",
                            };
                            let _ = a.events.send(Reply::Failure(msg.into()));
                        }
                    },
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
