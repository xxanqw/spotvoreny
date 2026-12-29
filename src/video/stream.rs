//! Feed only the requested episode's video fragments. Soloist owns the
//! playback clock, audio device, pause, Connect handoff and seeking.
use super::{Decoder, EPISODE_FILTERS, Picture, Timeline, episode_frame};
use crate::podcast::video::Manifest;
use anyhow::{Context, Result, ensure};
use futures_util::StreamExt;
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as app;
use reqwest::{Client, Url};
use std::time::Duration;
use tokio::{
    sync::{mpsc, watch},
    time::{sleep, timeout},
};

async fn fragment(http: &Client, url: Url) -> Result<gst::Buffer> {
    const LIMIT: usize = 12 * 1024 * 1024;
    let mut res = http
        .get(url)
        .send()
        .await
        .map_err(reqwest::Error::without_url)?;
    ensure!(res.status().is_success(), "Video unavailable");
    let len = res.content_length().unwrap_or(0);
    ensure!(len <= LIMIT as u64);
    let mut data = Vec::with_capacity(len as usize);
    while let Some(bytes) = res.chunk().await.map_err(reqwest::Error::without_url)? {
        ensure!(bytes.len() <= LIMIT - data.len());
        data.extend_from_slice(&bytes);
    }
    ensure!(!data.is_empty());
    Ok(gst::Buffer::from_mut_slice(data))
}

async fn fetch(
    http: &Client,
    manifest: &Manifest,
    height: u32,
    ms: Option<u64>,
) -> Result<gst::Buffer> {
    for mirror in 0..3 {
        let Some(url) = manifest.url(mirror, height, ms) else {
            break;
        };
        if let Ok(data) = fragment(http, url).await {
            return Ok(data);
        }
    }
    anyhow::bail!("Video fragment unavailable")
}

// A single request for data can be outstanding. GStreamer applies backpressure
// all the way to the HTTP reader, including while paused or minimized.
fn input(decoder: &Decoder) -> Result<(app::AppSrc, mpsc::Receiver<()>)> {
    let source = decoder
        .input()?
        .downcast::<app::AppSrc>()
        .map_err(|_| anyhow::anyhow!("Missing input"))?;
    let (wake, requests) = mpsc::channel(1);
    source.set_callbacks(
        app::AppSrcCallbacks::builder()
            .need_data(move |_, _| {
                let _ = wake.try_send(());
            })
            .build(),
    );
    Ok((source, requests))
}

async fn feed(
    input: (app::AppSrc, mpsc::Receiver<()>),
    http: &Client,
    manifest: &Manifest,
    init: gst::Buffer,
    start: u64,
    height: u32,
) -> Result<()> {
    let (source, mut requests) = input;
    let mut first = Some(init);
    let mut at = start;
    while requests.recv().await.is_some() {
        let buffer = if let Some(header) = first.take() {
            header
        } else if at < manifest.duration_ms {
            let buffer = fetch(http, manifest, height, Some(at)).await?;
            at += manifest.step_ms;
            buffer
        } else {
            source.end_of_stream()?;
            break;
        };
        source.push_buffer(buffer)?;
    }
    // The sink still has the last decoded pictures to display.
    std::future::pending().await
}

#[derive(PartialEq, Debug)]
enum End {
    Reposition,
    Finished,
}

// Keep the last frame and the native rendition when the video stream drains
// just before Soloist advances. A backward seek or repeat starts a fresh
// demuxer. No video decoder is kept alive while waiting for the audio.
async fn wait_for_replay(timeline: &mut watch::Receiver<Timeline>, duration: u64) -> Result<()> {
    let end = timeline.borrow_and_update().now().min(duration);
    ensure!(end.saturating_add(4_000) >= duration, "Incomplete video");
    loop {
        timeline.changed().await?;
        if timeline.borrow_and_update().now().saturating_add(90) < end {
            return Ok(());
        }
    }
}

async fn follow(
    decoder: &Decoder,
    start: u64,
    height: u32,
    frames: &mpsc::Sender<Picture>,
    timeline: &mut watch::Receiver<Timeline>,
) -> Result<End> {
    let mut samples = decoder.sink.stream();
    let mut errors = decoder.bus.stream_filtered(&[gst::MessageType::Error]);
    decoder.play(true)?;
    let mut first_pts = None;
    let mut last = None;
    let mut skipped = None;
    let mut previous_clock = *timeline.borrow_and_update();
    loop {
        let current = *timeline.borrow_and_update();
        let wanted = current.now();
        // Keep the pipeline on ordinary clock jitter and paused seeks within a
        // frame. On a jump, start with the keyframe of the destination fragment.
        if current.height != height
            || wanted.saturating_add(90) < start
            || last
                .is_some_and(|prev: u64| wanted.saturating_add(90) < prev || wanted > prev + 1_500)
            || previous_clock.now().abs_diff(wanted) > 750
        {
            return Ok(End::Reposition);
        }
        previous_clock = current;
        if !current.playing && last.is_some_and(|prev| wanted.abs_diff(prev) < 45) {
            timeline.changed().await?;
            continue;
        }
        let sample = tokio::select! {
            biased;
            _ = errors.next() => anyhow::bail!("Video decoder failed"),
            _ = timeline.changed() => continue,
            next = timeout(Duration::from_secs(22),samples.next()) => {
                let Some(sample)=next? else {
                    if let Some(sample) = skipped.take() {
                        frames.send(episode_frame(&sample)?).await?;
                    }
                    return Ok(End::Finished);
                };
                sample
            }
        };
        let pts = sample
            .buffer()
            .and_then(|b| b.pts())
            .context("Missing presentation timestamp")?
            .mseconds();
        // A fragmented file can report either stream-relative or absolute
        // timestamps. The first random-access frame anchors both to Soloist.
        let at = start + pts.saturating_sub(*first_pts.get_or_insert(pts));
        loop {
            let clock = *timeline.borrow_and_update();
            let now = clock.now();
            if clock.height != height
                || now.saturating_add(100) < at
                || previous_clock.now().abs_diff(now) > 750
            {
                return Ok(End::Reposition);
            }
            previous_clock = clock;
            if now > at + if clock.playing { 70 } else { 20 } {
                skipped = Some(sample);
                break;
            }
            if clock.playing && now + 2 < at {
                tokio::select! {
                    _=timeline.changed()=>continue,
                    _=sleep(Duration::from_secs_f64((at-now) as f64/1000./clock.rate))=>{}
                }
                continue;
            }
            let slot = tokio::select! {
                biased;
                _=timeline.changed()=>continue,
                slot=frames.reserve()=>slot?,
            };
            // A minimized window may have stopped painting for minutes.
            if clock.playing && clock.now() > at + 1_500 {
                return Ok(End::Reposition);
            }
            slot.send(episode_frame(&sample)?);
            skipped = None;
            last = Some(at);
            break;
        }
    }
}

pub async fn episode(
    manifest: Box<Manifest>,
    frames: mpsc::Sender<Picture>,
    mut timeline: watch::Receiver<Timeline>,
) -> Result<()> {
    let http = Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(7))
        .connect_timeout(Duration::from_secs(4))
        .build()?;
    tokio::select! {
        biased;
        _=frames.closed()=>Ok(()),
        result=async {
            let mut init: Option<(u32,gst::Buffer)>=None;
            loop {
                let time=*timeline.borrow_and_update();
                let start=manifest.start(time.now());
                let height=time.height;
                let decoder=Decoder::new("appsrc format=bytes max-bytes=1", EPISODE_FILTERS, height<=480)?;
                let input=input(&decoder)?;
                let header=match &init {
                    Some((h,header)) if *h==height=>header.clone(),
                    _=>{
                        let buf=fetch(&http,&manifest,height,None).await?;
                        init=Some((height,buf.clone()));
                        buf
                    }
                };
                let end=tokio::select! {
                    result=feed(input,&http,&manifest,header,start,height)=>return result,
                    result=follow(&decoder,start,height,&frames,&mut timeline)=>result?,
                };
                if end==End::Finished {
                    drop(decoder);
                    wait_for_replay(&mut timeline, manifest.duration_ms).await?;
                }
            }
        }=>result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn fragmented_mp4_prerolls_once_on_pause_then_follows_seeks_and_resume() {
        let Some(clip) = crate::canvas_video::tests::synthetic_clip() else {
            return;
        };
        let decoder =
            Decoder::new("appsrc format=bytes max-bytes=1", EPISODE_FILTERS, true).unwrap();
        let (source, mut requests) = input(&decoder).unwrap();
        let (frames, mut rx) = mpsc::channel::<Picture>(1);
        let (clock, mut timeline) = watch::channel(Timeline::new(167, false, 1., 320));
        let read = async {
            requests.recv().await.unwrap();
            source
                .push_buffer(gst::Buffer::from_mut_slice(clip))
                .unwrap();
            source.end_of_stream().unwrap();
        };
        let drive = async {
            let first = rx.recv().await.unwrap();
            assert_eq!(first.as_bytes(0).unwrap().len(), 72 * 128 * 4);
            assert!(timeout(Duration::from_millis(80), rx.recv()).await.is_err());
            clock.send_replace(Timeline::new(291, false, 1., 320));
            let later = rx.recv().await.unwrap();
            assert_ne!(first.as_bytes(0), later.as_bytes(0));
            clock.send_replace(Timeline::new(291, true, 1., 320));
            assert!(rx.recv().await.is_some());
            clock.send_replace(Timeline::new(0, false, 1., 320));
        };
        let (_, _, outcome) = timeout(Duration::from_secs(8), async {
            tokio::join!(
                read,
                drive,
                follow(&decoder, 0, 320, &frames, &mut timeline)
            )
        })
        .await
        .unwrap();
        assert_eq!(outcome.unwrap(), End::Reposition);
    }

    #[tokio::test]
    async fn completed_video_waits_for_a_rewind_without_changing_source() {
        let (clock, mut timeline) = watch::channel(Timeline::new(12_945, false, 1., 320));
        assert!(wait_for_replay(&mut timeline, 60_000).await.is_err());
        let wait = wait_for_replay(&mut timeline, 13_000);
        tokio::pin!(wait);
        assert!(futures_util::poll!(&mut wait).is_pending());
        clock.send_replace(Timeline::new(13_000, false, 1., 320));
        assert!(futures_util::poll!(&mut wait).is_pending());
        clock.send_replace(Timeline::new(0, true, 1., 320));
        timeout(Duration::from_secs(1), wait)
            .await
            .unwrap()
            .unwrap();
    }
}
