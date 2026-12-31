//! Spotify Social Connect. The authenticated request stays in the librespot
//! worker. Soloist remains the Connect player and owns playback and the queue.
use crate::i18n as tr;
use librespot_core::Session;
use reqwest::{Client, RequestBuilder, header};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

#[derive(Clone, Copy, Debug)]
pub enum Control {
    Start,
    Copy,
    AskEnd,
    Cancel,
    End,
    Refresh,
}

#[derive(Serialize, Deserialize)]
pub enum Action {
    Current,
    Start(String), // active Connect device
    End(String),   // observed session ID, never a join token
}

#[derive(Serialize, Deserialize, PartialEq, Debug)]
pub enum Failure {
    Offline,
    SignIn,
    Denied,
    Limited(u64),
    Invalid,
    Changed,
    Unconfirmed,
}
impl Failure {
    pub fn message(&self) -> &'static str {
        match self {
            Self::Offline => tr::connect_offline(),
            Self::SignIn => tr::rejected_session(),
            Self::Denied => tr::jam_denied(),
            Self::Limited(_) => tr::rate_limited(),
            Self::Invalid => tr::bad_response(),
            Self::Changed => tr::device_changed(),
            Self::Unconfirmed => tr::jam_unconfirmed(),
        }
    }
}

#[derive(Serialize, Deserialize)]
pub struct Member {
    pub name: String,
    pub host: bool,
}

// No Debug or persistence. An invitation grants access to the Jam.
#[derive(Serialize, Deserialize)]
pub struct Jam {
    pub id: String,
    pub owner: bool,
    pub invite: Option<String>,
    pub members: Vec<Member>,
    pub device: Option<String>,
}
pub type Outcome = Result<Option<Jam>, Failure>;

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}

fn field<'a>(v: &'a Value, snake: &str, camel: &str) -> &'a Value {
    v.get(snake).unwrap_or(&v[camel])
}

const LINK: &str = "https://open.spotify.com/socialsession/";

fn invitation(s: &Value) -> Option<String> {
    let token = field(s, "join_session_token", "joinSessionToken").as_str();
    let uri = field(s, "join_session_uri", "joinSessionUri")
        .as_str()
        .and_then(|u| u.strip_prefix("spotify:socialsession:"));
    let url = field(s, "join_session_url", "joinSessionUrl")
        .as_str()
        .and_then(|u| {
            u.strip_prefix(LINK)
                .or_else(|| u.strip_prefix("https://open.spotify.com/sessions/join/"))
                .or_else(|| u.strip_prefix("hm://social-connect/v2/sessions/join/"))
        })
        .map(|path| path.split('?').next().unwrap_or_default());
    // Use only the opaque join key supplied by Spotify. In particular,
    // a session_id, device ID or arbitrary URL can never be shared.
    let mut keys = [token, uri, url]
        .into_iter()
        .flatten()
        .filter(|k| !k.is_empty());
    let key = keys.next()?;
    (valid_id(key) && keys.all(|other| other == key)).then(|| format!("{LINK}{key}"))
}

fn session_id(s: &Value) -> Result<&str, Failure> {
    field(s, "session_id", "sessionId")
        .as_str()
        .filter(|id| valid_id(id))
        .ok_or(Failure::Invalid)
}

fn parse(s: &Value) -> Outcome {
    if s["active"] == false {
        return Ok(None);
    }
    let id = session_id(s)?;
    let owner = field(s, "is_session_owner", "isSessionOwner")
        .as_bool()
        .unwrap_or(false);
    let host = field(s, "session_owner_id", "sessionOwnerId")
        .as_str()
        .unwrap_or_default();
    let mut members = vec![];
    if let Some(list) = field(s, "session_members", "sessionMembers").as_array() {
        for entry in list {
            let uid = entry["id"].as_str().unwrap_or_default();
            let user = entry["username"].as_str().unwrap_or_default();
            let Some(name) = [
                field(entry, "display_name", "displayName")
                    .as_str()
                    .unwrap_or_default(),
                user,
                uid,
            ]
            .into_iter()
            .find(|name| !name.trim().is_empty()) else {
                continue;
            };
            members.push(Member {
                name: name.to_owned(),
                host: !host.is_empty() && (host == uid || host == user),
            });
        }
    }
    // Spotify may pre-allocate a dormant, one-person session for a speaker.
    // Older replies omit active. Only accept positive evidence in that case.
    let kind = field(s, "initial_session_type", "initialSessionType");
    let remote = matches!(kind.as_str(), Some("REMOTE" | "REMOTE_V2"))
        || matches!(kind.as_u64(), Some(4 | 5));
    let discoverable = field(s, "is_discoverable", "isDiscoverable") == true;
    match s.get("active") {
        Some(Value::Bool(true)) => (),
        Some(_) => return Err(Failure::Invalid),
        None if remote || discoverable || members.len() > 1 => (),
        None if owner && (kind == "IN_PERSON" || kind == 3) => return Ok(None),
        None => return Err(Failure::Unconfirmed),
    }
    Ok(Some(Jam {
        id: id.into(),
        owner,
        members,
        invite: if owner { invitation(s) } else { None },
        device: field(s, "host_active_device_id", "hostActiveDeviceId")
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
    }))
}

impl Action {
    fn request(&self, http: &Client, base: &str) -> Result<RequestBuilder, Failure> {
        let v2 = format!("{base}/social-connect/v2/sessions");
        Ok(match self {
            Self::Current => http.get(format!("{v2}/current")),
            Self::Start(device) if valid_id(device) => {
                http.get(format!("{v2}/current_or_new")).query(&[
                    ("activate", "true"),
                    ("local_device_id", device.as_str()),
                    ("type", "REMOTE"),
                ])
            }
            Self::End(id) if valid_id(id) => {
                http.delete(format!("{base}/social-connect/v3/sessions/{id}"))
            }
            _ => return Err(Failure::Invalid),
        })
    }

    async fn exchange(&self, request: RequestBuilder) -> Result<Option<Value>, Failure> {
        let response = request
            .header(header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(|_| Failure::Offline)?;
        match response.status().as_u16() {
            401 => Err(Failure::SignIn),
            403 => Err(Failure::Denied),
            429 => {
                let seconds = response
                    .headers()
                    .get(header::RETRY_AFTER)
                    .and_then(|v| v.to_str().ok()?.trim().parse::<u64>().ok())
                    .unwrap_or(60);
                Err(Failure::Limited(seconds.clamp(1, 86400)))
            }
            404 | 204 if !matches!(self, Self::Start(_)) => Ok(None),
            200..=299 if matches!(self, Self::End(_)) => Ok(None),
            200 => {
                let mut value: Value = response.json().await.map_err(|_| Failure::Invalid)?;
                if let Some(session) = value.get_mut("session") {
                    value = session.take();
                }
                Ok(Some(value))
            }
            _ => Err(Failure::Unconfirmed),
        }
    }
}

// Read back mutations. A 2xx alone is not proof of activation or termination.
// Never repeat a mutation on error, even though Spotify uses GET for activation.
async fn perform(
    action: Action,
    request: impl Fn(&Action) -> Result<RequestBuilder, Failure>,
) -> Outcome {
    let reply = action.exchange(request(&action)?).await?;
    if matches!(action, Action::Current) {
        return reply.as_ref().map_or(Ok(None), parse);
    }
    let current = Action::Current.exchange(request(&Action::Current)?).await?;
    let now = current.as_ref().map_or(Ok(None), parse)?;
    match action {
        Action::Start(device) => {
            let started = reply.as_ref().ok_or(Failure::Unconfirmed)?;
            let mut jam = now.ok_or(Failure::Unconfirmed)?;
            if !jam.owner
                || session_id(started)? != jam.id
                || started["active"] == false
                || field(started, "is_session_owner", "isSessionOwner") == false
            {
                return Err(Failure::Unconfirmed);
            }
            if jam.device.as_ref().is_some_and(|id| id != &device) {
                return Err(Failure::Changed);
            }
            if jam.invite.is_none() {
                jam.invite = invitation(started);
            }
            Ok(Some(jam))
        }
        Action::End(id) if now.as_ref().is_some_and(|jam| jam.id == id) => {
            Err(Failure::Unconfirmed)
        }
        _ => Ok(now),
    }
}

pub async fn send(session: &Session, action: Action) -> Outcome {
    static HTTP: tokio::sync::OnceCell<Client> = tokio::sync::OnceCell::const_new();
    let http = HTTP
        .get_or_try_init(|| async {
            Client::builder()
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never())
                .timeout(Duration::from_secs(7))
                .build()
        })
        .await
        .map_err(|_| Failure::Offline)?;
    let base = session
        .spclient()
        .base_url()
        .await
        .map_err(|_| Failure::Offline)?;
    let token = session
        .login5()
        .auth_token()
        .await
        .map_err(|_| Failure::SignIn)?;
    let client = session.spclient().client_token().await.ok();
    let connection = session.connection_id();
    perform(action, |job| {
        let mut req = job.request(http, &base)?.bearer_auth(&token.access_token);
        if let Some(client) = &client {
            req = req.header("client-token", client);
        }
        if !connection.is_empty() {
            req = req.header("spotify-connection-id", &connection);
        }
        Ok(req)
    })
    .await
}

#[cfg(test)]
mod tests;
