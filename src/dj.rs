//! Spotify DJ is a generated Connect context. Its normal playlist is only
//! a pointer to a session containing track, narration and transition data.
use crate::account::{items, track_id};
use anyhow::{Context, Result, ensure};
use librespot_core::Session;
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
    )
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
