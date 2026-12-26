//! Spotify DJ is a generated Connect context. Its normal playlist is only
//! a pointer to a session containing track, narration and transition data.
use crate::account::{items, track_id};
use crate::wire::dj::{PromptSignalPayload, SuggestionRequest, SuggestionResponse};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use librespot_core::Session;
use protobuf::Message;
use reqwest::Method;
use serde_json::{Value, json};

pub const DJ: &str = "spotify:playlist:37i9dQZF1EYkqdzj48dyYq";

pub fn is_dj(uri: &str) -> bool {
    matches!(
        uri,
        DJ | "spotify:playlist:37i9dQZF1EYkqdzj8OSOas"
            | "spotify:playlist:37i9dQZF1EYkqdzjdvy3mw"
            | "spotify:playlist:37i9dQZF1EYkqdzjicdiyA"
            | "spotify:playlist:37i9dQZF1EYkqdzjmSSxKE"
            | "spotify:playlist:37i9dQZF1EYkqdzjrzxMWI"
            | "spotify:playlist:37i9dQZF1EYkqdzjwgd28M"
            | "spotify:playlist:37i9dQZF1EYkqdzjAWShkQ"
            | "spotify:playlist:37i9dQZF1EYkqdzjFDxwwU"
            | "spotify:playlist:37i9dQZF1EYkqdzjKkcLIY"
            | "spotify:playlist:37i9dQZF1EYkqdzjP0S0V2"
            | "spotify:playlist:37i9dQZF1EYkqdzjTHxg76"
            | "spotify:lexicon:your-dj"
    )
}

pub const LIMIT: usize = 500;
pub fn valid_prompt(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty() && text.encode_utf16().count() <= LIMIT
}

// Wire format documented by Shinsha1337/djx-spicetify (src/01-core.js).
// A missing prompt asks DJ to choose. Empty user input must never do that.
fn prompt_command(text: Option<&str>) -> Result<Value> {
    let mut payload = PromptSignalPayload::new();
    payload.set_input_type(2);
    if let Some(text) = text {
        ensure!(valid_prompt(text));
        payload.set_user_prompt(text.trim().to_owned());
    }
    let parameters = STANDARD.encode(payload.write_to_bytes()?);
    Ok(json!({"command":{"endpoint":"signal","signal_id":"prompt","parameters":parameters}}))
}

pub async fn suggestions(session: &Session, track: &str) -> Result<Vec<String>> {
    ensure!(track_id(track).is_some());
    let mut request = SuggestionRequest::new();
    request.set_track_uri(track.to_owned());
    request.set_model(0);
    // This RPC is served by the web gateway. The regional spclient endpoint
    // used for playback can return Unavailable even for eligible accounts.
    let token = session.login5().auth_token().await?;
    let data = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()?
        .post("https://spclient.wg.spotify.com/dj-interaction-manager/spotify.dj.interactionmanager.v0.DJInteractionManagerService/GetSuggestedPrompts")
        .bearer_auth(token.access_token)
        .header("content-type", "application/x-protobuf")
        .body(request.write_to_bytes()?)
        .send().await?
        .error_for_status()?.bytes().await?;
    let mut ideas = vec![];
    for idea in SuggestionResponse::parse_from_bytes(&data)?.prompts {
        let text = idea.trim();
        if valid_prompt(text) && !ideas.iter().any(|s| s == text) {
            ideas.push(text.to_owned());
            if ideas.len() == 3 {
                break;
            }
        }
    }
    Ok(ideas)
}
// Soloist can represent DJ speech as an unknown entity. Some snapshots
// expose only the transport restrictions. Intro metadata on a music track
// describes the preceding speech and must not lock the entire song.
pub fn narration(frame: &Value) -> Option<bool> {
    if frame["status"] == "idle" || frame["status"] == "paused" {
        return Some(false);
    }
    let item = &frame["item"];
    let speaking = &item["metadata"]["is_narration"];
    if speaking == true
        || speaking == "true"
        || item["entity_type"] == "narration"
        || item["provider"]
            .as_str()
            .is_some_and(|s| s.starts_with("narration"))
        || item["uri"]
            .as_str()
            .is_some_and(|s| s.starts_with("spotify:narration:"))
    {
        return Some(true);
    }
    if let Some(actions) = frame["available_actions"].as_object()
        && !["pause", "play", "skip_next", "skip_prev"]
            .iter()
            .any(|key| actions.contains_key(*key))
        && frame["status"] == "playing"
    {
        return Some(true);
    }
    if item.is_object() {
        let music = item["entity_type"] == "track"
            || item["uri"]
                .as_str()
                .is_some_and(|s| s.starts_with("spotify:track:"));
        return Some(
            !music
                && (item["entity_type"] == "unknown"
                    || item["uri"].as_str().is_none_or(str::is_empty)),
        );
    }
    // A snapshot can restore controls before the next decorated item arrives.
    frame["available_actions"].as_object().and_then(|actions| {
        (actions.contains_key("pause") || actions.contains_key("play")).then_some(false)
    })
}
fn route(url: &str) -> Option<&str> {
    let path = url.strip_prefix("hm://")?;
    (path.starts_with("lexicon-session-provider/context-resolve/v2/session?")
        && !path.contains('#'))
    .then_some(path)
}
async fn resolve(session: &Session, uri: &str) -> Result<Value> {
    ensure!(is_dj(uri));
    let entry = session.spclient().get_context(uri).await?;
    let path = entry
        .metadata
        .get("lexicon_context_url")
        .and_then(|url| route(url))
        .context("missing DJ session")?;
    let data = session
        .spclient()
        .request(&Method::GET, &format!("/{path}"), None, None)
        .await?;
    let ctx: Value = serde_json::from_slice(&data)?;
    ensure!(
        items(&ctx["pages"])
            .flat_map(|p| items(&p["tracks"]))
            .any(|t| t["uri"].as_str().and_then(track_id).is_some()),
        "empty DJ session"
    );
    Ok(ctx)
}
fn command(context: Value) -> Value {
    json!({"command":{"endpoint":"play","context":context,
        "play_origin":{"feature_identifier":"spotvoreny"},
        "options":{"license":"on-demand","skip_to":{},"player_options_override":{"shuffling_context":false}}
    }})
}
#[derive(serde::Serialize, serde::Deserialize)]
pub enum Action {
    Start(String),
    Jump,
    Prompt(Option<String>),
}

// Spotify Web Player's DJ button uses the Connect "jump" signal. Spotify
// chooses the next segment and its commentary within the running session.
fn jump_command() -> Value {
    json!({"command":{"endpoint":"signal","signal_id":"jump"}})
}

pub async fn send(session: &Session, device: &str, action: Action) -> Result<()> {
    ensure!(
        !device.is_empty()
            && device
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    );
    // The full session and its spoken transitions stay inside this worker.
    let body = serde_json::to_vec(&match action {
        Action::Start(uri) => command(resolve(session, &uri).await?),
        Action::Jump => jump_command(),
        Action::Prompt(text) => prompt_command(text.as_deref())?,
    })?;
    let path = format!(
        "/connect-state/v1/player/command/from/{}/to/{device}",
        session.device_id()
    );
    let reply = session
        .spclient()
        .request(&Method::POST, &path, None, Some(&body))
        .await?;
    if let Ok(result) = serde_json::from_slice::<Value>(&reply) {
        ensure!(result["error"].is_null() && result["success"] != false);
    }
    Ok(())
}

#[test]
fn connect_body_keeps_session_and_rejects_foreign_routes() {
    assert_eq!(
        jump_command(),
        json!({"command":{"endpoint":"signal","signal_id":"jump"}})
    );
    let ctx = json!({"uri":DJ,"metadata":{"lexicon_set_type":"your_dj"},"pages":[{"next_page_url":"hm://next","tracks":[{"metadata":{"narration.intro.voice":"voice"}}]}]});
    let body = command(ctx.clone());
    assert_eq!(body["command"]["endpoint"], "play");
    assert_eq!(body["command"]["context"], ctx);
    assert!(
        route("hm://lexicon-session-provider/context-resolve/v2/session?contextUri=abc").is_some()
    );
    assert!(route("hm://another/service").is_none());
    assert!(route("https://example.com").is_none());
}

#[test]
fn speaking_is_transient_and_separate_from_song_intro_metadata() {
    assert_eq!(
        narration(&json!({"item":{"metadata":{"is_narration":"true"}}})),
        Some(true)
    );
    assert_eq!(
        narration(&json!({"item":{"provider":"narration_intro"}})),
        Some(true)
    );
    assert_eq!(
        narration(
            &json!({"status":"playing","available_actions":{},"item":{"entity_type":"track"}})
        ),
        Some(true)
    );
    assert_eq!(
        narration(
            &json!({"status":"playing","available_actions":{"pause":{}},"item":{"entity_type":"track","metadata":{"dj.jump_target":"true","narration.intro.ssml":"intro"}}})
        ),
        Some(false)
    );
    assert_eq!(
        narration(&json!({"status":"paused","item":{"entity_type":"unknown"}})),
        Some(false)
    );
    assert_eq!(
        narration(&json!({"available_actions":{"pause":{}}})),
        Some(false)
    );
    assert_eq!(
        narration(&json!({"type":"volume_changed","volume":25})),
        None
    );
}

#[derive(Default)]
pub struct Requests {
    pub track: String,
    pub ideas: Vec<String>,
    pub loading: bool,
    pub state: State,
    seen: std::collections::HashSet<String>,
}

#[derive(Default)]
pub enum State {
    #[default]
    Idle,
    Starting(Option<String>),
    Sending,
    Sent(std::time::Instant),
    Applied,
    Error(&'static str),
}

impl Requests {
    pub fn busy(&self) -> bool {
        matches!(
            self.state,
            State::Starting(_) | State::Sending | State::Sent(_)
        )
    }

    pub fn observe(&mut self, frame: &Value) {
        // Soloist may deliver the updated queue before the Connect response.
        for item in
            std::iter::once(&frame["item"]).chain(items(&frame["upcoming"]).map(|v| &v["item"]))
        {
            if let Some(id) = item["metadata"]["idj_request_id"]
                .as_str()
                .filter(|v| !v.is_empty())
                && self.seen.insert(id.to_owned())
                && matches!(self.state, State::Sending | State::Sent(_))
            {
                self.state = State::Applied;
            }
        }
    }

    pub fn submitted(&mut self, result: Result<(), &'static str>) {
        if matches!(self.state, State::Sending) {
            self.state = match result {
                Ok(()) => {
                    State::Sent(std::time::Instant::now() + std::time::Duration::from_secs(30))
                }
                Err(msg) => State::Error(msg),
            };
        }
    }
}

#[test]
fn prompt_signal_is_utf8_protobuf_and_pick_omits_text() {
    assert_eq!(
        prompt_command(None).unwrap()["command"]["parameters"],
        "EAI="
    );
    assert_eq!(
        prompt_command(Some("  rock  ")).unwrap(),
        json!({"command":{"endpoint":"signal","signal_id":"prompt","parameters":"CgRyb2NrEAI="}})
    );
    assert!(prompt_command(Some("   ")).is_err());
    let text = "🎸".repeat(250);
    let params = prompt_command(Some(&text)).unwrap();
    let data = STANDARD
        .decode(params["command"]["parameters"].as_str().unwrap())
        .unwrap();
    let wire = PromptSignalPayload::parse_from_bytes(&data).unwrap();
    assert_eq!(wire.user_prompt(), text);
    assert_eq!(wire.input_type(), 2);
    assert!(!valid_prompt(&(text + "a")));
}

#[test]
fn only_new_interactions_confirm_a_request_even_before_http_returns() {
    let mut panel = Requests::default();
    let frame = json!({"item":{"metadata":{"idj_request_id":"old"}}});
    panel.observe(&frame);
    panel.state = State::Sending;
    panel.observe(&frame);
    assert!(panel.busy());
    panel.observe(&json!({"upcoming":[{"item":{"metadata":{"idj_request_id":"new"}}}]}));
    panel.submitted(Ok(()));
    assert!(matches!(panel.state, State::Applied));
}

// English examples match the request language of DJ X. A selected example
// remains editable and is never sent until the user submits it.
pub fn default_ideas() -> Vec<String> {
    [
        "Chillwave for a slow afternoon",
        "Heavy riffs and new rock discoveries",
        "Take me back to my 2010s favorites",
    ]
    .map(str::to_owned)
    .into()
}
