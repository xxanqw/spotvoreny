//! Spotify Canvas clips are silent. Only the visible Now Playing view owns a
//! receiver. Dropping it cancels lookup, download or decoding at any stage.
use crate::{account::SharedWorker, assets::spotify_art, metadata::Worker};
use anyhow::{Context, Result, ensure};
use futures_util::StreamExt;
use gstreamer as gst;
use gstreamer_video as video;
use librespot_core::authentication::Credentials;
use std::{collections::VecDeque, sync::Arc, time::Duration};
use tokio::{
    sync::{Mutex, mpsc, watch},
    time::{Instant, timeout},
};

const MAX_BYTES: usize = 12 * 1024 * 1024;
const WIDTH: u32 = 324;
const HEIGHT: u32 = 576;
const FPS: u32 = 24;
// A normal eight-second clip fits in 52 MiB at 324x576 in planar I420.
// Only the currently visible clip owns this cache.
const MAX_LOOP_BYTES: usize = 56 * 1024 * 1024;
pub type Picture = Arc<gpui::RenderImage>;

pub struct Stream {
    pub frames: mpsc::Sender<Picture>,
    pub playing: watch::Receiver<bool>,
}

// Keep a short session history for back/forward. Only compressed bytes
// and misses are retained, never decoded frames or running pipelines.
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
            // Spotify token or give the decoder access to a network URL.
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
        stream: Stream,
    ) {
        let media = tokio::select! {
            biased;
            _ = stream.frames.closed() => return,
            result = self.load(&uri, worker, credentials, http) => result,
        };
        if let Ok(Some(media)) = media {
            // Setting up and tearing down a pipeline can block. Keep it off
            // both GPUI and the account runtime's async worker threads.
            let _ = tokio::task::spawn_blocking(move || {
                tokio::runtime::Handle::current().block_on(decode(media, stream))
            })
            .await;
        }
    }
}

/// The MP4 demuxer may need the index at the end of the clip. Serve byte
/// ranges directly from memory, without a file, network URI, or subprocess.
fn decoder(bytes: Arc<Vec<u8>>) -> Result<crate::video::Decoder> {
    ensure!(!bytes.is_empty() && bytes.len() <= MAX_BYTES);
    gst::init()?;
    let size = bytes.len();
    struct Bytes(Arc<Vec<u8>>);
    impl AsRef<[u8]> for Bytes {
        fn as_ref(&self) -> &[u8] {
            &self.0
        }
    }
    let input = gst::Buffer::from_slice(Bytes(bytes));
    crate::video::Decoder::ranges(
        size,
        &format!(
            "videorate ! video/x-raw,framerate={FPS}/1 ! \
            aspectratiocrop aspect-ratio=9/16 ! videoconvertscale ! \
            video/x-raw,format=I420,width={WIDTH},height={HEIGHT},pixel-aspect-ratio=1/1"
        ),
        move |range| Ok(input.copy_region(gst::BufferCopyFlags::MEMORY, range)?),
    )
}

struct Loop {
    src: video::VideoInfo,
    dst: video::VideoInfo,
    converter: video::VideoConverter,
    buffers: Vec<gst::Buffer>,
    bytes: usize,
}

impl Loop {
    fn new(sample: &gst::Sample) -> Result<Self> {
        let src = video::VideoInfo::from_caps(sample.caps().context("Missing Canvas format")?)?;
        ensure!(
            src.format() == video::VideoFormat::I420
                && src.width() == WIDTH
                && src.height() == HEIGHT
        );
        let dst = video::VideoInfo::builder(video::VideoFormat::Bgra, WIDTH, HEIGHT)
            .fps(src.fps())
            .build()?;
        let converter = video::VideoConverter::new(&src, &dst, None)?;
        Ok(Self {
            src,
            dst,
            converter,
            buffers: Vec::new(),
            bytes: 0,
        })
    }

    fn push(&mut self, sample: &gst::Sample) -> Result<()> {
        let buffer = sample.buffer().context("Missing Canvas buffer")?;
        ensure!(buffer.size() >= self.src.size() && buffer.size() <= MAX_LOOP_BYTES - self.bytes);
        // Return the decoder's buffer pool immediately. Never keep a reference
        // to an incoming hardware surface, sample or its pipeline.
        self.buffers.push(buffer.copy_deep()?);
        self.bytes += buffer.size();
        Ok(())
    }

    fn picture(&self, index: usize) -> Result<Picture> {
        let input = video::VideoFrame::from_buffer_readable(self.buffers[index].clone(), &self.src)
            .map_err(|_| anyhow::anyhow!("Unreadable Canvas frame"))?;
        let output = gst::Buffer::from_mut_slice(vec![0u8; self.dst.size()]);
        let mut frame = video::VideoFrame::from_buffer_writable(output, &self.dst)
            .map_err(|_| anyhow::anyhow!("Invalid Canvas output"))?;
        self.converter.frame(&input, &mut frame);
        let bytes = frame
            .into_buffer()
            .try_into_inner::<Vec<u8>>()
            .map_err(|_| anyhow::anyhow!("Invalid Canvas buffer ownership"))?;
        crate::video::picture(WIDTH, HEIGHT, bytes)
    }
}

async fn decode(media: Arc<Vec<u8>>, mut stream: Stream) -> Result<()> {
    let Stream { frames, playing } = &mut stream;
    let mut clock = tokio::time::interval(Duration::from_secs_f64(1. / f64::from(FPS)));
    clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    tokio::select! {
        biased;
        _ = frames.closed() => Ok(()),
        result = async {
            let decoder = decoder(media)?;
            let mut samples = decoder.sink.stream();
            let mut errors = decoder.bus.stream_filtered(&[gst::MessageType::Error]);
            decoder.play(true)?;
            let mut clip: Option<Loop> = None;
            loop {
                let sample = tokio::select! {
                    biased;
                    _ = errors.next() => anyhow::bail!("Could not decode Canvas video"),
                    sample = timeout(Duration::from_secs(8), samples.next()) => {
                        let Some(sample) = sample? else { break };
                        sample
                    }
                };
                if clip.is_none() {
                    clip = Some(Loop::new(&sample)?);
                }
                let clip = clip.as_mut().unwrap();
                clip.push(&sample)?;
                present(clip, clip.buffers.len() - 1, &mut clock, frames, playing).await?;
            }
            drop(errors);
            drop(samples);
            drop(decoder);
            // Once the first pass has completed the whole media pipeline is
            // gone. Only a bounded, scaled YUV loop remains until the view closes.
            let clip = clip.context("Empty Canvas")?;
            if clip.buffers.len() == 1 {
                frames.closed().await;
                return Ok(());
            }
            loop {
                for index in 0..clip.buffers.len() {
                    present(&clip, index, &mut clock, frames, playing).await?;
                }
            }
        } => result,
    }
}

async fn present(
    clip: &Loop,
    index: usize,
    clock: &mut tokio::time::Interval,
    frames: &mpsc::Sender<Picture>,
    playing: &mut watch::Receiver<bool>,
) -> Result<()> {
    let slot = frames.reserve().await?;
    clock.tick().await;
    playing.wait_for(|active| *active).await?;
    slot.send(clip.picture(index)?);
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests;
