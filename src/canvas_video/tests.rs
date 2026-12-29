use super::*;
use gst::prelude::*;
use gstreamer_app as app;

pub(crate) fn synthetic_clip() -> Option<Vec<u8>> {
    gst::init().unwrap();
    // The test encoder is optional. Playback only needs an MP4 demuxer and
    // decoder. No network, external process or Spotify credentials are used.
    if ["videotestsrc", "vp9enc", "vp9parse", "mp4mux"]
        .iter()
        .any(|name| gst::ElementFactory::find(name).is_none())
    {
        return None;
    }
    let pipeline = gst::parse::launch(
        "videotestsrc num-buffers=12 pattern=ball ! \
         video/x-raw,format=I420,width=72,height=128,framerate=24/1 ! \
         vp9enc deadline=1 lag-in-frames=0 threads=1 ! vp9parse ! \
         mp4mux fragment-duration=200 ! appsink name=out sync=false",
    )
    .unwrap()
    .downcast::<gst::Pipeline>()
    .unwrap();
    let sink = pipeline
        .by_name("out")
        .unwrap()
        .downcast::<app::AppSink>()
        .unwrap();
    pipeline.set_state(gst::State::Playing).unwrap();
    let mut bytes = vec![];
    while let Some(sample) = sink.try_pull_sample(gst::ClockTime::from_seconds(3)) {
        bytes.extend_from_slice(&sample.buffer().unwrap().map_readable().unwrap());
    }
    let done = sink.is_eos();
    pipeline.set_state(gst::State::Null).unwrap();
    assert!(done && !bytes.is_empty());
    Some(bytes)
}

#[tokio::test]
async fn paused_clip_waits_replays_without_a_decoder_and_releases_all_frames() {
    let Some(clip) = synthetic_clip() else { return };
    let media = Arc::new(clip);
    let compressed = Arc::downgrade(&media);
    let (active, playing) = watch::channel(false);
    let (frames, mut rx) = mpsc::channel(1);
    let worker = tokio::spawn(decode(media, Stream { frames, playing }));
    assert!(
        timeout(Duration::from_millis(100), rx.recv())
            .await
            .is_err()
    );
    active.send_replace(true);
    let first = timeout(Duration::from_secs(8), rx.recv())
        .await
        .unwrap()
        .unwrap();
    let first_frame = Arc::downgrade(&first);
    assert_eq!(
        first.as_bytes(0).unwrap().len(),
        (WIDTH * HEIGHT * 4) as usize
    );
    let mut different = false;
    let mut repeated = false;
    for _ in 0..15 {
        let next = timeout(Duration::from_secs(2), rx.recv())
            .await
            .unwrap()
            .unwrap();
        different |= first.as_bytes(0) != next.as_bytes(0);
        if different && first.as_bytes(0) == next.as_bytes(0) {
            repeated = true;
            break;
        }
    }
    assert!(repeated);
    assert!(
        compressed.upgrade().is_none(),
        "the MP4 pipeline should already be gone"
    );
    active.send_replace(false);
    drop(first);
    drop(rx);
    timeout(Duration::from_secs(2), worker)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(first_frame.upgrade().is_none());
}

#[tokio::test]
async fn malformed_and_oversized_clips_never_publish_pixels() {
    let (_active, playing) = watch::channel(true);
    let (frames, mut rx) = mpsc::channel(1);
    assert!(decoder(Arc::new(vec![])).is_err());
    assert!(decoder(Arc::new(vec![0; MAX_BYTES + 1])).is_err());
    let bad = Arc::new(vec![0; 128]);
    assert!(
        timeout(
            Duration::from_secs(10),
            decode(bad, Stream { frames, playing })
        )
        .await
        .unwrap()
        .is_err()
    );
    assert!(rx.try_recv().is_err());
}
