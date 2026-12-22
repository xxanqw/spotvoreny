//! Keep librespot metadata optional. librespot-core 0.8 can call process::exit
//! on an unsupported account. Its lifetime must not control the Web API session.
use crate::account::{Card, Words, track_id, valid};
use anyhow::{Context, Result, ensure};
use librespot_core::{
    Session, SpotifyId, SpotifyUri, authentication::Credentials, config::SessionConfig,
};
use librespot_metadata::{Artist, Lyrics, Metadata};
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
    Lyrics(String),
}
pub struct Worker {
    child: Child,
    tx: ChildStdin,
    rx: Lines<BufReader<ChildStdout>>,
}
impl Worker {
    pub async fn start(client_id: &str, token: &str) -> Result<Self> {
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
        let ready: bool = worker.exchange(&(client_id, token)).await?;
        ensure!(ready, "metadata session unavailable");
        Ok(worker)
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
    pub async fn lyrics(&mut self, uri: &str) -> Result<Option<Words>> {
        self.exchange(&Query::Lyrics(uri.into())).await
    }
}

// Only the public client ID and short-lived access token cross the private pipe.
// No Client Secret, refresh token, login prompt or stored librespot credentials.
pub fn run() -> Result<()> {
    let mut input = std::io::stdin().lock().lines();
    let mut output = std::io::stdout().lock();
    let (client_id, access): (String, String) =
        serde_json::from_str(&input.next().context("missing request")??)?;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let session = rt.block_on(async {
        let session = Session::new(
            SessionConfig {
                client_id,
                ..Default::default()
            },
            None,
        );
        timeout(
            Duration::from_secs(12),
            session.connect(Credentials::with_access_token(access), false),
        )
        .await??;
        Ok::<_, anyhow::Error>(session)
    })?;
    writeln!(output, "true")?;
    output.flush()?;
    for line in input {
        if session.is_invalid() {
            break;
        }
        match serde_json::from_str::<Query>(&line?)? {
            Query::Artist(uri, id) => {
                serde_json::to_writer(&mut output, &rt.block_on(artist(&session, &uri, &id)))?
            }
            Query::Lyrics(uri) => {
                serde_json::to_writer(&mut output, &rt.block_on(lyrics(&session, &uri)))?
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
async fn lyrics(session: &Session, uri: &str) -> Option<Words> {
    let id = SpotifyId::from_base62(track_id(uri)?).ok()?;
    let data = timeout(Duration::from_secs(10), Lyrics::get(session, &id))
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
