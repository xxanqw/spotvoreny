//! Keep librespot metadata optional. librespot-core 0.8 can call process::exit
//! on an unsupported account. Its lifetime must not control the Web API session.
use crate::account::{Card, Words, track_id, valid};
use anyhow::{Context, Result, ensure};
use librespot_core::{Session, SpotifyUri, authentication::Credentials, config::SessionConfig};
use librespot_metadata::{Artist, Metadata};
use librespot_protocol::authentication::AuthenticationType;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    io::{BufRead, Write},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdin, ChildStdout, Command},
    time::timeout,
};

#[derive(Serialize, Deserialize)]
enum Query {
    Artist(String, String),
    Lyrics(String, Option<String>),
    Dj(String, crate::dj::Action),
    Catalog(Option<usize>, String, usize, String),
}
pub struct Worker {
    child: Child,
    tx: ChildStdin,
    rx: Lines<BufReader<ChildStdout>>,
}
impl Worker {
    pub async fn start(credentials: &Credentials) -> Result<Self> {
        Ok(Self::connect(credentials).await?.0)
    }
    pub async fn connect(credentials: &Credentials) -> Result<(Self, Credentials)> {
        let mut child = Command::new(std::env::current_exe()?)
            .arg("--metadata-worker")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let tx = child.stdin.take().context("metadata stdin")?;
        let rx = BufReader::new(child.stdout.take().context("metadata stdout")?).lines();
        let mut worker = Self { child, tx, rx };
        let saved: Credentials = worker.exchange(credentials).await?;
        ensure!(
            credentials.username.is_none() || credentials.username == saved.username,
            "account mismatch"
        );
        Ok((worker, saved))
    }
    async fn exchange<T: DeserializeOwned>(&mut self, query: &impl Serialize) -> Result<T> {
        let mut data = serde_json::to_vec(query)?;
        data.push(b'\n');
        let result = timeout(Duration::from_secs(17), async {
            self.tx.write_all(&data).await?;
            let reply = self
                .rx
                .next_line()
                .await?
                .context("metadata disconnected")?;
            Ok::<_, anyhow::Error>(serde_json::from_str(&reply)?)
        })
        .await;
        if !matches!(result, Ok(Ok(_))) {
            let _ = self.child.start_kill();
        }
        result?
    }
    pub async fn artist(&mut self, uri: &str, id: &str) -> Result<Card> {
        self.exchange(&Query::Artist(uri.into(), id.into())).await
    }
    pub async fn catalog(
        &mut self,
        section: Option<usize>,
        uri: &str,
        offset: usize,
        access: &str,
    ) -> Result<Option<crate::catalog::Batch>> {
        self.exchange(&Query::Catalog(section, uri.into(), offset, access.into()))
            .await
    }
    pub async fn dj(&mut self, device: String, action: crate::dj::Action) -> Result<bool> {
        self.exchange(&Query::Dj(device, action)).await
    }
    pub async fn lyrics(&mut self, track: &crate::model::Track) -> Result<Option<Words>> {
        let cover = track
            .image
            .strip_prefix("https://i.scdn.co/image/")
            .filter(|s| s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .map(str::to_owned);
        let reply: Result<Option<Words>, ()> = self
            .exchange(&Query::Lyrics(track.uri.clone(), cover))
            .await?;
        reply.map_err(|_| anyhow::anyhow!("Spotify lyrics unavailable"))
    }
}

// Credentials and responses cross private pipes only. No command-line
// arguments, on-disk librespot cache, Web API secrets or OAuth refresh tokens.
pub fn run() -> Result<()> {
    let mut input = std::io::stdin().lock().lines();
    let mut output = std::io::stdout().lock();
    let credentials: Credentials =
        serde_json::from_str(&input.next().context("missing request")??)?;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let session = rt.block_on(async {
        let session = Session::new(SessionConfig::default(), None);
        timeout(Duration::from_secs(14), async {
            session.connect(credentials, false).await?;
            session.login5().auth_token().await?;
            Ok::<_, anyhow::Error>(session)
        })
        .await?
    })?;
    let saved = Credentials {
        username: Some(session.username()),
        auth_data: session.auth_data(),
        auth_type: AuthenticationType::AUTHENTICATION_STORED_SPOTIFY_CREDENTIALS,
    };
    serde_json::to_writer(&mut output, &saved)?;
    writeln!(output)?;
    output.flush()?;
    for line in input {
        if session.is_invalid() {
            break;
        }
        match serde_json::from_str::<Query>(&line?)? {
            Query::Artist(uri, id) => {
                serde_json::to_writer(&mut output, &rt.block_on(artist(&session, &uri, &id)))?
            }
            Query::Catalog(section, uri, offset, access) => {
                let batch = rt.block_on(async {
                    match section {
                        Some(n) => crate::discovery::shelf(&session, n, offset, &access).await,
                        None => crate::discovery::metadata(&session, &uri, offset).await,
                    }
                });
                serde_json::to_writer(&mut output, &batch.ok())?
            }
            Query::Dj(device, action) => {
                let played = rt
                    .block_on(crate::dj::send(&session, &device, action))
                    .is_ok();
                serde_json::to_writer(&mut output, &played)?
            }
            Query::Lyrics(uri, cover) => {
                let result = rt.block_on(lyrics(&session, &uri, cover)).map_err(|_| ());
                serde_json::to_writer(&mut output, &result)?
            }
        }
        writeln!(output)?;
        output.flush()?;
    }
    session.shutdown();
    Ok(())
}

async fn artist(session: &Session, uri: &str, artist: &str) -> Card {
    let mut card = Card {
        id: artist.to_owned(),
        ..Default::default()
    };
    if let Ok(key) = SpotifyUri::from_uri(uri)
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
    if valid(&card.id)
        && let Ok(key) = SpotifyUri::from_uri(&format!("spotify:artist:{}", card.id))
        && let Ok(Ok(meta)) = timeout(Duration::from_secs(6), Artist::get(session, &key)).await
    {
        if card.name.is_empty() {
            card.name = meta.name
        }
        if let Some(b) = meta.biographies.first() {
            card.bio = plain_text(&b.text)
        }
    }
    card
}
async fn lyrics(session: &Session, uri: &str, fallback: Option<String>) -> Result<Option<Words>> {
    let Some(id) = track_id(uri) else {
        return Ok(None);
    };
    let key = SpotifyUri::from_uri(uri)?;
    let cover = timeout(
        Duration::from_secs(5),
        librespot_metadata::Track::get(session, &key),
    )
    .await
    .ok()
    .and_then(Result::ok)
    .and_then(|track| track.album.covers.first().map(|image| image.id.to_string()))
    .or(fallback);
    let endpoint = lyrics_path(id, cover.as_deref());
    let data = timeout(
        Duration::from_secs(9),
        session
            .spclient()
            .request_as_json(&reqwest::Method::GET, &endpoint, None, None),
    )
    .await?;
    match data {
        Ok(bytes) => Ok(parse_lyrics(&serde_json::from_slice(&bytes)?)),
        Err(error) if error.kind == librespot_core::error::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

// Spotify keys the transcription by recording and album art. The short form
// often returns 404 even when the recording has a synchronized transcription.
fn lyrics_path(id: &str, cover: Option<&str>) -> String {
    let image = cover
        .map(|key| format!("/image/spotify:image:{key}"))
        .unwrap_or_default();
    format!("/color-lyrics/v2/track/{id}{image}?format=json&vocalRemoval=false&market=from_token")
}

#[test]
fn lyrics_include_the_album_image() {
    assert_eq!(
        lyrics_path("recording", Some("cover")),
        "/color-lyrics/v2/track/recording/image/spotify:image:cover?format=json&vocalRemoval=false&market=from_token"
    );
    assert!(!lyrics_path("recording", None).contains("/image/"));
}

// Some responses omit unrelated fields such as colors or vocal removal.
// Only require the text. Missing or broken timing still gives a readable song.
fn parse_lyrics(data: &serde_json::Value) -> Option<Words> {
    let data = &data["lyrics"];
    let mut synced = data["syncType"] == "LINE_SYNCED";
    let lines: Vec<_> = data["lines"]
        .as_array()?
        .iter()
        .filter_map(|line| {
            let text = line["words"].as_str()?.trim();
            if matches!(text, "" | "♪") {
                return None;
            }
            let start = &line["startTimeMs"];
            let ms = start.as_u64().or_else(|| start.as_str()?.parse().ok());
            synced &= ms.is_some();
            Some((ms.unwrap_or_default(), text.to_owned()))
        })
        .collect();
    synced &= lines.windows(2).all(|p| p[0].0 <= p[1].0);
    lines
        .iter()
        .any(|(_, text)| !text.trim().is_empty())
        .then(|| Words {
            lines,
            synced,
            provider: data["providerDisplayName"]
                .as_str()
                .unwrap_or("Spotify")
                .into(),
        })
}

#[test]
fn accepts_partial_lyrics_metadata() {
    let mut data = serde_json::json!({"lyrics":{"syncType":"LINE_SYNCED","lines":[
        {"startTimeMs":"100","words":"First"},{"startTimeMs":3200,"words":"Second"}]}});
    let words = parse_lyrics(&data).unwrap();
    assert!(words.synced);
    assert_eq!(words.lines[1].0, 3200);
    data["lyrics"]["lines"][1]["startTimeMs"] = serde_json::Value::Null;
    let words = parse_lyrics(&data).unwrap();
    assert!(!words.synced);
    assert_eq!(words.lines.len(), 2);
}
pub(crate) fn plain_text(source: &str) -> String {
    let mut text = String::with_capacity(source.len());
    let mut rest = source;
    while let Some((before, after)) = rest.split_once('<') {
        text.push_str(before);
        if after.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/')
            && let Some((tag, tail)) = after.split_once('>')
        {
            if matches!(tag.trim_end_matches('/').trim(), "br" | "/p" | "BR") {
                text.push('\n');
            }
            rest = tail;
        } else {
            text.push('<');
            rest = after;
        }
    }
    text.push_str(rest);
    html_escape::decode_html_entities(&text).replace('\u{a0}', " ")
}

#[test]
fn biography_preserves_emoji_and_literal_hearts() {
    assert_eq!(
        plain_text("<p>Дякую <3 🎵<br/>A &amp; B &#x1F3A4; &#128640;</p>"),
        "Дякую <3 🎵\nA & B 🎤 🚀\n"
    );
}
