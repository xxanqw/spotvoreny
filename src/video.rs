//! Video is decoded off the UI thread and painted into the GPUI scene.
//! There is no second window, audio device, or external media player.
mod stream;
use crate::canvas_video::Picture;
use anyhow::{Context, Result, ensure};
use gpui::Window;
use gstreamer::{self as gst, prelude::*};
use gstreamer_app as app;
use gstreamer_video as video;
use std::sync::Arc;
pub use stream::episode;

/// The only image retained by a visible video surface. Superseded frames
/// that never made it to the screen have no GPU resources to retire.
#[derive(Default)]
pub struct Surface {
    displayed: Option<Picture>,
}

impl Surface {
    pub fn present(&mut self, picture: Option<&Picture>, window: &Window) {
        if self.displayed.as_ref() == picture {
            return;
        }
        let old = std::mem::replace(&mut self.displayed, picture.cloned());
        if let Some(old) = old {
            crate::assets::retire(window, [old]);
        }
    }

    pub fn has_image(&self) -> bool {
        self.displayed.is_some()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Timeline {
    pub position_ms: u64,
    pub playing: bool,
    pub rate: f64,
    pub height: u32,
    observed: std::time::Instant,
}

impl Timeline {
    pub fn new(position_ms: u64, playing: bool, rate: f64, height: u32) -> Self {
        Self {
            position_ms,
            playing,
            height,
            rate: if (0.25..=4.0).contains(&rate) {
                rate
            } else {
                1.
            },
            observed: std::time::Instant::now(),
        }
    }

    fn now(self) -> u64 {
        if self.playing {
            self.position_ms
                .saturating_add((self.observed.elapsed().as_secs_f64() * 1000. * self.rate) as u64)
        } else {
            self.position_ms
        }
    }
}

/// Only the first MP4 video stream is linked. Neither audio nor a platform
/// video sink can be selected by the media. Sources are set as properties,
/// never interpolated into the pipeline description.
pub(crate) struct Decoder {
    pipeline: gst::Pipeline,
    pub sink: app::AppSink,
    pub bus: gst::Bus,
}

impl Decoder {
    fn new(source: &str, filters: &str, software: bool) -> Result<Self> {
        gst::init()?;
        // A hardware context costs more than decoding a short portrait clip
        // once. Leave hardware acceleration available for long episodes.
        let description = format!(
            "{source} name=input ! qtdemux name=demux demux.video_0 ! \
             queue max-size-buffers=4 ! decodebin force-sw-decoders={software} ! {filters} ! \
             appsink name=frames max-buffers=1 enable-last-sample=false \
             wait-on-eos=false sync=false"
        );
        let pipeline = gst::parse::launch(&description)?
            .downcast::<gst::Pipeline>()
            .map_err(|_| anyhow::anyhow!("Missing video pipeline"))?;
        let bus = pipeline.bus().context("Missing video bus")?;
        let sink = pipeline
            .by_name("frames")
            .and_then(|e| e.downcast::<app::AppSink>().ok())
            .context("Missing video output")?;
        Ok(Self {
            pipeline,
            sink,
            bus,
        })
    }

    /// MP4 indexes and keyframes can live at either end of the file. Let
    /// qtdemux pull exact ranges, including when seeking in fragmented MP4s.
    pub fn ranges(
        size: usize,
        filters: &str,
        mut read: impl FnMut(std::ops::Range<usize>) -> Result<gst::Buffer> + Send + 'static,
    ) -> Result<Self> {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let decoder = Self::new(
            "appsrc stream-type=random-access format=bytes",
            filters,
            true,
        )?;
        let source = decoder
            .input()?
            .downcast::<app::AppSrc>()
            .map_err(|_| anyhow::anyhow!("Missing video input"))?;
        source.set_size(i64::try_from(size)?);
        let offset = Arc::new(AtomicUsize::new(0));
        let seek = offset.clone();
        let callbacks = app::AppSrcCallbacks::builder()
            .seek_data(move |_, at| {
                if at > size as u64 {
                    return false;
                }
                seek.store(at as usize, Ordering::Release);
                true
            })
            .need_data(move |src, length| {
                let at = offset.load(Ordering::Acquire);
                let end = at.saturating_add(length as usize).min(size);
                if at >= end {
                    let _ = src.end_of_stream();
                    return;
                }
                match read(at..end) {
                    Ok(bytes) if bytes.size() == end - at => {
                        offset.store(end, Ordering::Release);
                        let _ = src.push_buffer(bytes);
                    }
                    _ => {
                        gst::element_error!(src, gst::ResourceError::Read, ("Video read failed"));
                        let _ = src.end_of_stream();
                    }
                }
            })
            .build();
        source.set_callbacks(callbacks);
        Ok(decoder)
    }

    fn input(&self) -> Result<gst::Element> {
        self.pipeline
            .by_name("input")
            .context("Missing video source")
    }

    pub fn play(&self, playing: bool) -> Result<()> {
        self.pipeline.set_state(if playing {
            gst::State::Playing
        } else {
            gst::State::Paused
        })?;
        Ok(())
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

pub fn picture(width: u32, height: u32, bytes: Vec<u8>) -> Result<Picture> {
    let pixels =
        image::RgbaImage::from_raw(width, height, bytes).context("Invalid video dimensions")?;
    Ok(Arc::new(gpui::RenderImage::new([image::Frame::new(
        pixels,
    )])))
}

fn episode_frame(sample: &gst::Sample) -> Result<Picture> {
    use video::prelude::*;
    let info = video::VideoInfo::from_caps(sample.caps().context("Missing video format")?)?;
    ensure!(
        info.format() == video::VideoFormat::Bgra && info.width() <= 1280 && info.height() <= 720
    );
    let frame = video::VideoFrameRef::from_buffer_ref_readable(
        sample.buffer().context("Missing video frame")?,
        &info,
    )?;
    let row = info.width() as usize * 4;
    let stride = usize::try_from(frame.plane_stride()[0])?;
    let data = frame.plane_data(0)?;
    ensure!(stride >= row && data.len() >= stride * info.height() as usize);
    let bytes = if stride == row {
        data[..row * info.height() as usize].to_vec()
    } else {
        let mut bytes = Vec::with_capacity(row * info.height() as usize);
        for line in data.chunks_exact(stride).take(info.height() as usize) {
            bytes.extend_from_slice(&line[..row]);
        }
        bytes
    };
    picture(info.width(), info.height(), bytes)
}

const EPISODE_FILTERS: &str = "videorate drop-only=true max-rate=30 ! videoconvertscale ! \
    video/x-raw,format=BGRA,pixel-aspect-ratio=1/1,width=[1,1280],height=[1,720]";
