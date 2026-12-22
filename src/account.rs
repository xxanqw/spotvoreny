//! OAuth, library mutations and metadata. No audio backend or Connect player here.
use crate::model::{Playlist, Track};
use anyhow::{Context, Result, ensure};
use librespot_core::{
    Session, SpotifyId, SpotifyUri, authentication::Credentials, config::SessionConfig,
};
use librespot_metadata::{Artist, Lyrics, Metadata};
use oauth2::{
    AuthUrl, AuthorizationCode, ClientId, CsrfToken, PkceCodeChallenge, RedirectUrl, RefreshToken,
    Scope, TokenResponse, TokenUrl, basic::BasicClient,
};
use reqwest::{Client, Method, Url};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    time::timeout,
};

const REDIRECT: &str = "http://127.0.0.1:8898/login";
const API: &str = "https://api.spotify.com/v1";
pub fn client_id() -> String {
    std::env::var("SPOTVORENY_CLIENT_ID").unwrap_or_else(|_| SessionConfig::default().client_id)
}
pub fn keyring() -> String {
    format!("https://accounts.spotify.com/spotvoreny/{}", client_id())
}

#[derive(Clone, PartialEq, Debug)]
pub enum Collection {
    Library,
    Liked,
    Recent,
    List(String),
}
pub enum Request {
    Login(Option<String>),
    Logout,
    Load(Collection, usize),
    Search(String),
    Like(String, bool),
    Edit(Option<String>, String),
    Change(String, String, bool),
    Artist(String, String),
    Lyrics(String),
}
#[derive(Default)]
pub struct Card {
    pub id: String,
    pub name: String,
    pub photo: String,
    pub bio: String,
    pub credits: Vec<(String, String)>,
}
pub struct Words {
    pub lines: Vec<(u64, String)>,
    pub synced: bool,
    pub provider: String,
}
pub enum Reply {
    Token(String),
    Profile(String, bool),
    LoggedOut,
    Failure(String),
    LoginFailed,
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
fn callback(line: &str, state: &str) -> Option<String> {
    let path = line.strip_prefix("GET ")?.split_whitespace().next()?;
    if !path.starts_with("/login?") {
        return None;
    }
    let url = Url::parse(&format!("http://127.0.0.1:8898{path}")).ok()?;
    let value = |k: &str| {
        url.query_pairs()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.into_owned())
    };
    (value("state")? == state).then(|| value("code").unwrap_or_default())
}
async fn login_code(url: Url, state: CsrfToken) -> Result<AuthorizationCode> {
    let listener = TcpListener::bind("127.0.0.1:8898").await?;
    tokio::task::spawn_blocking(move || open::that(url.as_str())).await??;
    loop {
        let (mut stream, _) = listener.accept().await?;
        let mut line = String::new();
        if let Ok(Ok(_)) = timeout(
            Duration::from_secs(3),
            BufReader::new((&mut stream).take(8192)).read_line(&mut line),
        )
        .await
            && let Some(code) = callback(&line, state.secret())
        {
            let _=stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nCache-Control: no-store\r\nConnection: close\r\n\r\nReturn to Spotvoreny.").await;
            ensure!(!code.is_empty(), "denied");
            return Ok(AuthorizationCode::new(code));
        }
        let _ = stream
            .write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n")
            .await;
    }
}
struct Account {
    http: Client,
    access: String,
    refresh: Option<String>,
    expires: Instant,
    session: Option<Session>,
    events: flume::Sender<Reply>,
}
impl Account {
    async fn authenticate(&mut self, refresh: Option<String>) -> Result<()> {
        let client = BasicClient::new(ClientId::new(client_id()))
            .set_auth_uri(AuthUrl::new(
                "https://accounts.spotify.com/authorize".into(),
            )?)
            .set_token_uri(TokenUrl::new(
                "https://accounts.spotify.com/api/token".into(),
            )?)
            .set_redirect_uri(RedirectUrl::new(REDIRECT.into())?);
        let token = if let Some(value) = refresh.as_ref() {
            client
                .exchange_refresh_token(&RefreshToken::new(value.clone()))
                .request_async(&self.http)
                .await?
        } else {
            let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
            let (url,state)=client.authorize_url(CsrfToken::new_random)
                .add_scopes("streaming user-read-private playlist-read-private playlist-read-collaborative user-library-read user-library-modify playlist-modify-public playlist-modify-private user-read-recently-played".split_whitespace().map(|s|Scope::new(s.into())))
                .set_pkce_challenge(challenge).url();
            let code = timeout(Duration::from_secs(180), login_code(url, state)).await??;
            client
                .exchange_code(code)
                .set_pkce_verifier(verifier)
                .request_async(&self.http)
                .await?
        };
        self.access = token.access_token().secret().clone();
        self.expires = Instant::now()
            + token
                .expires_in()
                .unwrap_or(Duration::from_secs(3600))
                .saturating_sub(Duration::from_secs(90));
        self.refresh = token
            .refresh_token()
            .map(|t| t.secret().clone())
            .or(refresh);
        if let Some(t) = &self.refresh {
            let _ = self.events.send(Reply::Token(t.clone()));
        }
        Ok(())
    }
    async fn profile(&mut self) -> Result<()> {
        let session = Session::new(
            SessionConfig {
                client_id: client_id(),
                ..Default::default()
            },
            None,
        );
        let mut name = String::new();
        if let Ok(Ok(())) = timeout(
            Duration::from_secs(12),
            session.connect(Credentials::with_access_token(self.access.clone()), false),
        )
        .await
        {
            name = session.username();
            if let Ok(Ok(data)) = timeout(
                Duration::from_secs(6),
                session.spclient().get_user_profile(&name, Some(0), Some(0)),
            )
            .await
                && let Ok(v) = serde_json::from_slice::<Value>(&data)
                && let Some(display) = v["name"].as_str()
            {
                name = display.into()
            }
            self.session = Some(session);
        }
        if let Ok(me) = self.get("/me", &[]).await {
            name = me["display_name"]
                .as_str()
                .or(me["id"].as_str())
                .unwrap_or(&name)
                .to_owned()
        }
        ensure!(!name.is_empty(), "profile");
        let _ = self
            .events
            .send(Reply::Profile(name, self.session.is_some()));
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
    async fn artist(&self, uri: &str, artist: &str) -> Card {
        let mut card = Card {
            id: artist.to_owned(),
            ..Default::default()
        };
        if let Some(session) = &self.session
            && let Ok(key) = SpotifyUri::from_uri(uri)
            && let Ok(Ok(meta)) = timeout(
                Duration::from_secs(6),
                librespot_metadata::Track::get(session, &key),
            )
            .await
        {
            if let Some(first) = meta.artists.first() {
                card.name = first.name.clone();
                if card.id.is_empty() {
                    card.id = first.id.to_id().unwrap_or_default()
                }
            }
            for a in meta.artists_with_role.iter() {
                let role = match a.role as i32 {
                    1 => "Виконавець",
                    2 => "За участі",
                    3 => "Ремікс",
                    4 => "Актор",
                    5 => "Композитор",
                    6 => "Диригент",
                    7 => "Оркестр",
                    _ => "Учасник",
                };
                card.credits.push((a.name.clone(), role.into()))
            }
        }
        if !valid(&card.id)
            && let Some(id) = track_id(uri)
            && let Ok(v) = self.get(&format!("/tracks/{id}"), &[]).await
        {
            card.id = string(&v["artists"][0]["id"])
        }
        if valid(&card.id) {
            if let Ok(v) = self.get(&format!("/artists/{}", card.id), &[]).await {
                card.name = string(&v["name"]);
                card.photo = art(&v["images"]);
            }
            if let Some(session) = &self.session
                && let Ok(key) = SpotifyUri::from_uri(&format!("spotify:artist:{}", card.id))
                && let Ok(Ok(meta)) =
                    timeout(Duration::from_secs(6), Artist::get(session, &key)).await
            {
                if card.name.is_empty() {
                    card.name = meta.name
                }
                if let Some(b) = meta.biographies.first() {
                    card.bio = plain_text(&b.text)
                }
            }
        }
        card
    }
    async fn lyrics(&self, uri: &str) -> Option<Words> {
        let id = SpotifyId::from_base62(track_id(uri)?).ok()?;
        let data = timeout(
            Duration::from_secs(10),
            Lyrics::get(self.session.as_ref()?, &id),
        )
        .await
        .ok()?
        .ok()?
        .lyrics;
        let lines: Vec<_> = data
            .lines
            .into_iter()
            .map(|l| (l.start_time_ms.parse().unwrap_or_default(), l.words))
            .collect();
        let synced = data.sync_type == librespot_metadata::lyrics::SyncType::LineSynced
            && lines.windows(2).all(|p| p[0].0 <= p[1].0);
        (!lines.is_empty()).then_some(Words {
            lines,
            synced,
            provider: data.provider_display_name,
        })
    }
    async fn process(&mut self, job: Request) -> Result<Option<Request>> {
        use Request::*;
        if Instant::now() >= self.expires {
            self.authenticate(Some(self.refresh.clone().context("login")?))
                .await?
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
fn plain_text(source: &str) -> String {
    let mut tag = false;
    source
        .chars()
        .filter(|c| match c {
            '<' => {
                tag = true;
                false
            }
            '>' => {
                tag = false;
                false
            }
            _ => !tag,
        })
        .collect::<String>()
        .replace("&amp;", "&")
        .replace("&#39;", "'")
        .replace("&quot;", "\"")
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
                refresh: None,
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
                    Request::Login(token) => {
                        if a.authenticate(token).await.is_err() || a.profile().await.is_err() {
                            let _ = a.events.send(Reply::LoginFailed);
                        }
                    }
                    Request::Logout => {
                        if let Some(s) = a.session.take() {
                            s.shutdown()
                        }
                        a.access.clear();
                        a.refresh = None;
                        a.expires = Instant::now();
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
    fn state_and_path() {
        assert_eq!(
            callback("GET /login?state=ok&code=a%2Bb HTTP/1.1", "ok").as_deref(),
            Some("a+b")
        );
        assert!(callback("GET /login?state=wrong&code=a HTTP/1.1", "ok").is_none());
        assert!(callback("GET /?state=ok&code=a HTTP/1.1", "ok").is_none());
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
