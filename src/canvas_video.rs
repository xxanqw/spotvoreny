//! Spotify Canvas clips are silent. Only the visible Now Playing view owns a
//! receiver. Dropping it cancels lookup, download or decoding at any stage.
use crate::{account::SharedWorker, assets::spotify_art, metadata::Worker};
use anyhow::{Context, Result, ensure};
use librespot_core::authentication::Credentials;
use std::{
    collections::VecDeque,
    io::{Seek, Write},
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::AsyncReadExt,
    process::Command,
    sync::{Mutex, mpsc, watch},
    time::{Instant, timeout},
};

const MAX_BYTES: usize = 12 * 1024 * 1024;
const WIDTH: u32 = 324;
const HEIGHT: u32 = 576;
const FRAME_BYTES: usize = WIDTH as usize * HEIGHT as usize * 4;
pub type Picture = Arc<gpui::RenderImage>;

pub struct Stream {
    pub frames: mpsc::Sender<Picture>,
    pub playing: watch::Receiver<bool>,
}

// Keep a short session history for back/forward. Only compressed bytes
// and misses are retained, never decoded frames or decoder processes.
#[derive(Clone, Default)]
pub struct Cache(Arc<Mutex<VecDeque<Clip>>>);
struct Clip {
    uri: String,
    media: Option<Arc<Vec<u8>>>,
    at: Instant,
}

impl Cache {
    async fn load(
        &self,
        uri: &str,
        worker: SharedWorker,
        credentials: Credentials,
        http: reqwest::Client,
    ) -> Result<Option<Arc<Vec<u8>>>> {
        let mut clips = self.0.lock().await;
        clips.retain(|clip| clip.at.elapsed() < Duration::from_secs(300));
        if let Some(clip) = clips.iter().find(|clip| clip.uri == uri) {
            return Ok(clip.media.clone());
        }
        let url = {
            let mut slot = worker.lock().await;
            let mut active = match slot.take() {
                Some(active) => active,
                None => Worker::start(&credentials).await?,
            };
            let url = active.canvas(uri).await?;
            *slot = Some(active);
            url
        };
        let media = if let Some(url) = url {
            let url = reqwest::Url::parse(&url)?;
            ensure!(spotify_art(&url));
            // Account's HTTPS client disallows redirects. Never forward a
            // Spotify token or give ffmpeg access to a network URL.
            let mut response = http.get(url).send().await?.error_for_status()?;
            ensure!(
                response
                    .content_length()
                    .is_none_or(|n| n <= MAX_BYTES as u64)
            );
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await? {
                ensure!(bytes.len() + chunk.len() <= MAX_BYTES);
                bytes.extend_from_slice(&chunk);
            }
            Some(Arc::new(bytes))
        } else {
            None
        };
        clips.push_front(Clip {
            uri: uri.into(),
            media: media.clone(),
            at: Instant::now(),
        });
        let mut size = 0;
        clips.truncate(8);
        clips.retain(|clip| {
            size += clip.media.as_ref().map_or(0, |m| m.len());
            size <= 2 * MAX_BYTES
        });
        Ok(media)
    }

    pub async fn play(
        &self,
        uri: String,
        worker: SharedWorker,
        credentials: Credentials,
        http: reqwest::Client,
        mut stream: Stream,
    ) {
        let media = tokio::select! {
            biased;
            _ = stream.frames.closed() => return,
            result = self.load(&uri, worker, credentials, http) => result,
        };
        if let Ok(Some(media)) = media {
            let _ = decode(media, &stream.frames, &mut stream.playing).await;
        }
    }
}

async fn decode(
    media: Arc<Vec<u8>>,
    frames: &mpsc::Sender<Picture>,
    playing: &mut watch::Receiver<bool>,
) -> Result<()> {
    // Loop a seekable anonymous file. Bound memory to the compressed clip,
    // a single queued BGRA frame and the currently displayed texture.
    let input = tokio::task::spawn_blocking(move || -> std::io::Result<_> {
        let mut file = tempfile::tempfile()?;
        file.write_all(&media)?;
        file.rewind()?;
        Ok(file)
    })
    .await??;
    let scale = format!(
        "fps=24,scale={WIDTH}:{HEIGHT}:force_original_aspect_ratio=increase,crop={WIDTH}:{HEIGHT}"
    );
    let mut child = Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-loglevel",
            "error",
            "-protocol_whitelist",
            "fd",
        ])
        .args([
            "-threads",
            "2",
            "-stream_loop",
            "-1",
            "-f",
            "mov",
            "-i",
            "fd:",
        ])
        .args(["-an", "-sn", "-dn", "-filter_threads", "1", "-vf", &scale])
        .args(["-pix_fmt", "bgra", "-f", "rawvideo", "pipe:1"])
        .stdin(input)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let output = child.stdout.take().context("missing Canvas frames")?;
    let result = tokio::select! {
        _ = frames.closed() => Ok(()),
        result = pump(output, frames, playing) => result,
    };
    // Reap the decoder immediately, including when paused or blocked on stdout.
    let _ = child.kill().await;
    result
}

async fn pump(
    mut output: impl tokio::io::AsyncRead + Unpin,
    frames: &mpsc::Sender<Picture>,
    playing: &mut watch::Receiver<bool>,
) -> Result<()> {
    let mut clock = tokio::time::interval(Duration::from_secs_f64(1. / 24.));
    clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        let slot = frames.reserve().await?;
        let mut bytes = vec![0; FRAME_BYTES];
        timeout(Duration::from_secs(5), output.read_exact(&mut bytes)).await??;
        clock.tick().await;
        playing.wait_for(|active| *active).await?;
        let pixels = image::RgbaImage::from_raw(WIDTH, HEIGHT, bytes)
            .context("invalid Canvas dimensions")?;
        slot.send(Arc::new(gpui::RenderImage::new([image::Frame::new(
            pixels,
        )])));
    }
}

#[tokio::test]
async fn paused_clip_waits_and_truncated_frames_are_discarded() {
    let (active, mut playing) = watch::channel(false);
    let (frames, mut rx) = mpsc::channel(1);
    let media = vec![37; FRAME_BYTES + 1];
    let mut pump = std::pin::pin!(pump(media.as_slice(), &frames, &mut playing));
    assert!(timeout(Duration::from_millis(60), &mut pump).await.is_err());
    assert!(rx.try_recv().is_err());
    active.send_replace(true);
    let read = async {
        let image = rx.recv().await.unwrap();
        assert_eq!(image.as_bytes(0).unwrap(), &media[..FRAME_BYTES]);
    };
    let (end, ()) = tokio::join!(pump, read);
    assert!(end.is_err());
    assert!(rx.try_recv().is_err());
}
