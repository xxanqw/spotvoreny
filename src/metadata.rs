//! Isolate librespot metadata. librespot-core 0.8 can call process::exit
//! on an unsupported account. Its lifetime must not control the Web API session.
use crate::account::{Card, Words, track_id, valid};
use crate::catalog::Batch;
use crate::i18n as tr;
use anyhow::{Context, Result, ensure};
use librespot_core::{Session, SpotifyUri, authentication::Credentials, config::SessionConfig};
use librespot_metadata::{Artist, Metadata};
use librespot_protocol::authentication::AuthenticationType;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::HashMap,
    io::{BufRead, Write},
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::{Mutex, mpsc, oneshot},
    time::timeout,
};

#[derive(Serialize, Deserialize)]
enum Query {
    Artist(String, String, tr::Language),
    Canvas(String),
    Episode(String),
    Lyrics(String, Option<String>),
    Dj(String, crate::dj::Action),
    Jam(crate::jam::Action),
    Audio(String, String, Vec<crate::playback::Setting>),
    Catalog(u64, LookupKind),
}
#[derive(Serialize, Deserialize)]
enum LookupKind {
    MusicVideo(String),
    DjMenu(String, Option<String>),
    Smart(String),
    Tune(String, String),
    Page(tr::Language, String, usize),
    Mix(crate::mix::Request),
    Contributors(Vec<String>),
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
        self.exchange(&Query::Artist(uri.into(), id.into(), tr::current()))
            .await
    }
    pub async fn canvas(&mut self, uri: &str) -> Result<Option<String>> {
        self.exchange(&Query::Canvas(uri.into())).await
    }
    pub async fn episode(&mut self, uri: &str) -> Result<Box<crate::podcast::Details>> {
        self.exchange(&Query::Episode(uri.into())).await
    }
    pub async fn jam(&mut self, action: crate::jam::Action) -> Result<crate::jam::Outcome> {
        self.exchange(&Query::Jam(action)).await
    }
    pub async fn dj(
        &mut self,
        device: String,
        action: crate::dj::Action,
    ) -> Result<crate::dj::Outcome> {
        self.exchange(&Query::Dj(device, action)).await
    }
    pub async fn audio(
        &mut self,
        id: String,
        name: String,
        changes: Vec<crate::playback::Setting>,
    ) -> Result<Option<crate::playback::Settings>> {
        self.exchange(&Query::Audio(id, name, changes)).await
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

// Keep one authenticated session for shelves and open pages. The pipe
// carries request IDs because a later page may finish before an earlier one.
type CatalogReply = oneshot::Sender<Option<Batch>>;
struct Lookup {
    kind: LookupKind,
    reply: CatalogReply,
}

#[derive(Clone, Default)]
pub struct CatalogClient(Arc<Mutex<Option<mpsc::Sender<Lookup>>>>);

impl CatalogClient {
    pub fn connected(worker: Worker) -> Self {
        Self(Arc::new(Mutex::new(Some(Self::spawn(worker)))))
    }

    fn spawn(mut worker: Worker) -> mpsc::Sender<Lookup> {
        let (tx, rx) = mpsc::channel(16);
        tokio::spawn(async move {
            let _ = route_catalog(rx, &mut worker.tx, &mut worker.rx).await;
            let _ = worker.child.kill().await;
        });
        tx
    }

    pub async fn load(
        &self,
        credentials: &Credentials,
        language: crate::i18n::Language,
        uri: &str,
        offset: usize,
    ) -> Result<Batch> {
        self.lookup(credentials, LookupKind::Page(language, uri.into(), offset))
            .await
    }
    pub async fn dj_menu(
        &self,
        credentials: &Credentials,
        track: String,
        context: Option<String>,
    ) -> Result<crate::dj::Menu> {
        self.lookup(credentials, LookupKind::DjMenu(track, context))
            .await?
            .dj_menu
            .context("missing DJ menu")
    }
    pub async fn has_music_video(&self, credentials: &Credentials, uri: &str) -> Result<bool> {
        Ok(self
            .lookup(credentials, LookupKind::MusicVideo(uri.into()))
            .await?
            .has_music_video)
    }
    pub async fn smart(
        &self,
        credentials: &Credentials,
        uri: String,
    ) -> Result<Vec<crate::model::Track>> {
        Ok(self
            .lookup(credentials, LookupKind::Smart(uri))
            .await?
            .tracks)
    }
    pub async fn tune(
        &self,
        credentials: &Credentials,
        uri: String,
        signal: String,
    ) -> Result<Batch> {
        self.lookup(credentials, LookupKind::Tune(uri, signal))
            .await
    }
    pub async fn mix(
        &self,
        credentials: &Credentials,
        job: crate::mix::Request,
    ) -> Result<crate::mix::Rows> {
        Ok(self.lookup(credentials, LookupKind::Mix(job)).await?.mix)
    }
    pub async fn contributors(
        &self,
        credentials: &Credentials,
        ids: Vec<String>,
    ) -> Result<Vec<crate::playlist::credits::User>> {
        Ok(self
            .lookup(credentials, LookupKind::Contributors(ids))
            .await?
            .contributors)
    }
    async fn lookup(&self, credentials: &Credentials, kind: LookupKind) -> Result<Batch> {
        let tx = {
            let mut slot = self.0.lock().await;
            if let Some(tx) = slot.as_ref().filter(|tx| !tx.is_closed()) {
                tx.clone()
            } else {
                let tx = Self::spawn(Worker::start(credentials).await?);
                *slot = Some(tx.clone());
                tx
            }
        };
        let (reply, result) = oneshot::channel();
        tx.send(Lookup { kind, reply })
            .await
            .map_err(|_| anyhow::anyhow!("catalog disconnected"))?;
        result.await?.context("Spotify metadata unavailable")
    }
}

async fn route_catalog(
    mut jobs: mpsc::Receiver<Lookup>,
    writer: &mut (impl tokio::io::AsyncWrite + Unpin),
    reader: &mut Lines<impl tokio::io::AsyncBufRead + Unpin>,
) -> Result<()> {
    let mut pending = HashMap::<u64, CatalogReply>::new();
    let mut id = 0u64;
    loop {
        tokio::select! {
            job = jobs.recv(), if pending.len() < 4 => {
                let Some(job) = job else { return Ok(()) };
                if job.reply.is_closed() { continue; }
                id += 1;
                let query = Query::Catalog(id, job.kind);
                let mut bytes = serde_json::to_vec(&query)?;
                bytes.push(b'\n');
                timeout(Duration::from_secs(3), writer.write_all(&bytes)).await??;
                pending.insert(id, job.reply);
            }
            line = reader.next_line() => {
                let line = line?.context("catalog disconnected")?;
                let (id, data): (u64, Option<Batch>) = serde_json::from_str(&line)?;
                let reply = pending.remove(&id).context("unknown catalog reply")?;
                let _ = reply.send(data);
            }
            _ = tokio::time::sleep(Duration::from_secs(18)), if !pending.is_empty() => {
                anyhow::bail!("catalog worker stalled")
            }
        }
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
    drop(output);
    for line in input {
        if session.is_invalid() {
            break;
        }
        let mut output = std::io::stdout().lock();
        match serde_json::from_str::<Query>(&line?)? {
            Query::Episode(uri) => {
                let info = rt.block_on(crate::podcast::fetch(&session, &uri));
                serde_json::to_writer(&mut output, &info)?
            }
            Query::Canvas(uri) => {
                let clip = rt.block_on(canvas(&session, &uri)).unwrap_or_default();
                serde_json::to_writer(&mut output, &clip)?
            }
            Query::Artist(uri, id, language) => serde_json::to_writer(
                &mut output,
                &rt.block_on(tr::REQUEST_LANGUAGE.scope(language, artist(&session, &uri, &id))),
            )?,
            Query::Catalog(id, kind) => {
                let session = session.clone();
                rt.spawn(async move {
                    let result = timeout(Duration::from_secs(16), async {
                        match kind {
                            LookupKind::MusicVideo(uri) => Ok(Batch {
                                has_music_video: crate::music_video::lookup(&session, &uri).await?,
                                ..Default::default()
                            }),
                            LookupKind::Page(language, uri, offset) => {
                                tr::REQUEST_LANGUAGE
                                    .scope(
                                        language,
                                        crate::discovery::metadata(&session, &uri, offset),
                                    )
                                    .await
                            }
                            LookupKind::DjMenu(track, context) => Ok(Batch {
                                dj_menu: Some(
                                    crate::dj::menu(&session, &track, context.as_deref()).await,
                                ),
                                ..Default::default()
                            }),
                            LookupKind::Smart(uri) => {
                                crate::discovery::playlist_recommendations(&session, &uri).await
                            }
                            LookupKind::Tune(uri, signal) => {
                                crate::playlist::load(
                                    &session,
                                    &SpotifyUri::from_uri(&uri)?,
                                    0,
                                    Some(&signal),
                                )
                                .await
                            }
                            LookupKind::Mix(job) => crate::mix::fetch(&session, job).await,
                            LookupKind::Contributors(ids) => Ok(Batch {
                                contributors: crate::playlist::credits::profiles(&session, ids)
                                    .await,
                                ..Default::default()
                            }),
                        }
                    })
                    .await
                    .ok()
                    .and_then(Result::ok);
                    if let Ok(mut line) = serde_json::to_vec(&(id, result)) {
                        line.push(b'\n');
                        let _ = std::io::stdout().lock().write_all(&line);
                    }
                });
                continue;
            }
            Query::Audio(id, name, changes) => {
                let settings = rt
                    .block_on(crate::playback::exchange(&session, id, name, changes))
                    .ok();
                serde_json::to_writer(&mut output, &settings)?
            }
            Query::Jam(action) => {
                let result = rt.block_on(crate::jam::send(&session, action));
                serde_json::to_writer(&mut output, &result)?
            }
            Query::Dj(device, action) => {
                let played = rt
                    .block_on(crate::dj::send(&session, &device, action))
                    .unwrap_or(crate::dj::Outcome::Rejected);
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

// librespot 0.8 has the Canvaz record but omits the request and the
// repeated field on its response envelope.
fn canvas_request(uri: &str) -> Result<Vec<u8>> {
    track_id(uri).context("invalid track")?;
    fn wrap(data: &[u8]) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        let mut out = protobuf::CodedOutputStream::vec(&mut bytes);
        out.write_bytes(1, data)?;
        out.flush()?;
        drop(out);
        Ok(bytes)
    }
    wrap(&wrap(uri.as_bytes())?)
}

fn canvas_response(uri: &str, data: &[u8]) -> Result<Option<String>> {
    use librespot_protocol::canvaz::{EntityCanvazResponse, Type, entity_canvaz_response::Canvaz};
    use protobuf::{Message, UnknownValueRef};
    let response = EntityCanvazResponse::parse_from_bytes(data)?;
    for (field, value) in response.unknown_fields().iter() {
        if let (1, UnknownValueRef::LengthDelimited(bytes)) = (field, value) {
            let clip = Canvaz::parse_from_bytes(bytes)?;
            if (clip.entity_uri == uri || clip.entity_uri.is_empty())
                && matches!(
                    clip.type_.enum_value(),
                    Ok(Type::VIDEO | Type::VIDEO_LOOPING | Type::VIDEO_LOOPING_RANDOM)
                )
                && reqwest::Url::parse(&clip.url).is_ok_and(|url| crate::assets::spotify_art(&url))
            {
                return Ok(Some(clip.url));
            }
        }
    }
    Ok(None)
}

#[test]
fn canvas_matches_the_requested_recording_and_trusted_video_hosts() {
    use librespot_protocol::canvaz::{EntityCanvazResponse, Type, entity_canvaz_response::Canvaz};
    use protobuf::Message;
    let uri = "spotify:track:3n3Ppam7vgaVa1iaRUc9Lp";
    let url = "https://canvaz.scdn.co/path/test.cnvs.mp4";
    let request = canvas_request(uri).unwrap();
    assert_eq!(&request[..4], &[10, 38, 10, 36]);
    assert_eq!(&request[4..], uri.as_bytes());
    assert!(canvas_request("spotify:episode:3n3Ppam7vgaVa1iaRUc9Lp").is_err());
    let mut envelope = EntityCanvazResponse::default();
    envelope.mut_unknown_fields().add_varint(2, 60);
    for (track, src, kind) in [
        (uri, "https://canvaz.scdn.co.invalid/test", Type::VIDEO),
        ("spotify:track:0VjIjW4GlUZAMYd2vXMi3b", url, Type::VIDEO),
        (uri, url, Type::IMAGE),
        (uri, url, Type::VIDEO_LOOPING),
    ] {
        assert!(
            canvas_response(uri, &envelope.write_to_bytes().unwrap())
                .unwrap()
                .is_none()
        );
        let clip = Canvaz {
            entity_uri: track.into(),
            url: src.into(),
            type_: kind.into(),
            ..Default::default()
        };
        envelope
            .mut_unknown_fields()
            .add_length_delimited(1, clip.write_to_bytes().unwrap());
    }
    assert_eq!(
        canvas_response(uri, &envelope.write_to_bytes().unwrap())
            .unwrap()
            .as_deref(),
        Some(url)
    );
}

async fn canvas(session: &Session, uri: &str) -> Result<Option<String>> {
    use reqwest::header::{ACCEPT, CONTENT_TYPE, HeaderMap, HeaderValue};
    let mut headers = HeaderMap::new();
    for field in [ACCEPT, CONTENT_TYPE] {
        headers.insert(field, HeaderValue::from_static("application/x-protobuf"));
    }
    let data = timeout(
        Duration::from_secs(6),
        session.spclient().request(
            &reqwest::Method::POST,
            "/canvaz-cache/v0/canvases",
            Some(headers),
            Some(&canvas_request(uri)?),
        ),
    )
    .await??;
    canvas_response(uri, &data)
}

async fn artist(session: &Session, uri: &str, artist: &str) -> Card {
    // Soloist normally supplies the artist ID, so the profile and
    // recording credits can start together on the same connection.
    if valid(artist) {
        let (mut profile, track) = tokio::join!(
            artist_profile(
                session,
                Card {
                    id: artist.into(),
                    ..Default::default()
                }
            ),
            track_credits(session, uri),
        );
        if profile.name.is_empty() {
            profile.name = track.name;
        }
        profile.credits = track.credits;
        profile
    } else {
        artist_profile(session, track_credits(session, uri).await).await
    }
}
async fn track_credits(session: &Session, uri: &str) -> Card {
    let mut card = Card::default();
    if let Ok(key) = SpotifyUri::from_uri(uri)
        && let Ok(Ok(meta)) = timeout(
            Duration::from_secs(6),
            librespot_metadata::Track::get(session, &key),
        )
        .await
    {
        if let Some(first) = meta.artists.first() {
            card.name = first.name.clone();
            card.id = first.id.to_id().unwrap_or_default();
        }
        for a in meta.artists_with_role.iter() {
            let role = match a.role as i32 {
                1 => tr::artist(),
                2 => tr::featuring(),
                3 => tr::remix(),
                4 => tr::actor(),
                5 => tr::composer(),
                6 => tr::conductor(),
                7 => tr::orchestra(),
                _ => tr::contributor(),
            };
            card.credits.push((a.name.clone(), role.into()))
        }
    }
    card
}
async fn artist_profile(session: &Session, mut card: Card) -> Card {
    if !valid(&card.id) {
        return card;
    }
    let _ = timeout(
        Duration::from_secs(3),
        crate::discovery::panel_artist(session, &mut card),
    )
    .await;
    if (card.bio.is_empty() || (card.banner.is_empty() && card.photo.is_empty()))
        && let Ok(key) = SpotifyUri::from_uri(&format!("spotify:artist:{}", card.id))
        && let Ok(Ok(meta)) = timeout(Duration::from_secs(5), Artist::get(session, &key)).await
    {
        if card.name.is_empty() {
            card.name = meta.name
        }
        if card.photo.is_empty()
            && let Some(image) = meta
                .portraits
                .iter()
                .chain(meta.portrait_group.iter())
                .max_by_key(|i| i.width)
        {
            card.photo = format!("https://i.scdn.co/image/{}", image.id);
        }
        if card.bio.is_empty()
            && let Some(b) = meta.biographies.first()
        {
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
    // Spotify encodes colors as signed ARGB integers. Keep the opaque RGB
    // channels, accepting unsigned representations from the same endpoint.
    let color = |key: &str| {
        let raw = data["colors"][key].as_i64()?;
        (i64::from(i32::MIN)..=i64::from(u32::MAX))
            .contains(&raw)
            .then_some(raw as u32 & 0x00ff_ffff)
    };
    let colors = color("background").map(|background| crate::account::LyricColors {
        background,
        text: color("text"),
        highlight: color("highlightText"),
    });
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
            colors,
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
    assert!(words.colors.is_none());
    data["colors"] =
        serde_json::json!({"background":-261097, "text":0xff123456u32, "highlightText":-1});
    let colors = parse_lyrics(&data).unwrap().colors.unwrap();
    assert_eq!(colors.background, 0xfc0417);
    assert_eq!(colors.text, Some(0x123456));
    assert_eq!(colors.highlight, Some(0xffffff));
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

#[tokio::test]
async fn catalog_routes_out_of_order_replies_and_skips_cancelled_pages() {
    let (parent, child) = tokio::io::duplex(8192);
    let (read, mut write) = tokio::io::split(parent);
    let (input, mut output) = tokio::io::split(child);
    let mut requests = BufReader::new(input).lines();
    let (tx, rx) = mpsc::channel(8);
    let route = tokio::spawn(async move {
        route_catalog(rx, &mut write, &mut BufReader::new(read).lines()).await
    });
    let mut results = Vec::new();
    for offset in 0..5 {
        let (reply, result) = oneshot::channel();
        results.push(Some(result));
        assert!(
            tx.send(Lookup {
                kind: LookupKind::Page(Default::default(), "test".into(), offset),
                reply,
            })
            .await
            .is_ok()
        );
    }
    timeout(Duration::from_secs(2), async {
        let mut ids = Vec::new();
        for index in [3, 4, 1, 2, 0] {
            while ids.len() <= index {
                let line = requests.next_line().await.unwrap().unwrap();
                let Query::Catalog(id, LookupKind::Page(_, _, offset)) =
                    serde_json::from_str(&line).unwrap()
                else {
                    panic!()
                };
                assert_eq!(offset, ids.len());
                ids.push(id);
            }
            if index == 3 {
                drop(results[1].take());
                assert!(
                    timeout(Duration::from_millis(10), requests.next_line())
                        .await
                        .is_err()
                );
            }
            let batch = Batch {
                stats: index.to_string(),
                ..Default::default()
            };
            let line = serde_json::to_string(&(ids[index], batch)).unwrap() + "\n";
            output.write_all(line.as_bytes()).await.unwrap();
            if let Some(result) = results[index].take() {
                assert_eq!(result.await.unwrap().unwrap().stats, index.to_string());
            }
        }
        drop(tx);
        route.await.unwrap().unwrap();
    })
    .await
    .unwrap();
}
