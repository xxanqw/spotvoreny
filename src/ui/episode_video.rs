//! One silent video track follows the Spotify audio playhead.
use super::*;
use crate::{podcast::video::Source, video::Timeline};
use tokio::sync::{mpsc, watch};

pub(crate) struct EpisodeVideo {
    uri: String,
    timeline: watch::Sender<Timeline>,
    pub(super) frames: Entity<VideoLayer>,
}

impl EpisodeVideo {
    fn new(
        uri: String,
        manifest: Box<podcast::video::Manifest>,
        live: &live::Live,
        time: Timeline,
        cx: &mut Cx,
    ) -> Self {
        let (timeline, updates) = watch::channel(time);
        let (output, input) = mpsc::channel(1);
        live.request(account::Request::PlayVideo(manifest, output, updates));
        Self {
            uri,
            timeline,
            frames: VideoLayer::new(input, true, cx),
        }
    }

    pub(crate) fn seek(&self, ms: u64, playing: bool) {
        self.timeline.send_modify(|old| {
            *old = Timeline::new(ms, playing, old.rate, old.height);
        });
    }

    fn update_time(&self, time: Timeline) {
        self.timeline.send_if_modified(|previous| {
            if time.playing != previous.playing
                || previous.rate != time.rate
                || previous.height != time.height
                || previous.position_ms / 1000 != time.position_ms / 1000
                || (!time.playing && previous.position_ms != time.position_ms)
            {
                *previous = time;
                true
            } else {
                false
            }
        });
    }

    pub(super) fn element(&self, cx: &App) -> Div {
        let frames = self.frames.read(cx);
        let area = div()
            .relative()
            .overflow_hidden()
            .debug_selector(|| "episode-video".into());
        if frames.ready() {
            area.child(div().absolute().inset_0().child(frames.slot()))
        } else {
            area.bg(rgb(0))
                .flex()
                .items_center()
                .justify_center()
                .child(label(tr::connecting(), 14., SUB))
        }
    }
}

impl Spot {
    pub(super) fn sync_episode_video(&mut self, window: &Window, cx: &mut Cx) {
        let id = self.player.current;
        let uri = &self.player.track().uri;
        if self
            .episode_poster
            .as_ref()
            .is_some_and(|(key, _)| *key != id)
            && let Some((_, image)) = self.episode_poster.take()
        {
            assets::retire(window, [image]);
        }
        let visible = self.web.stage == Setup::Player && !self.devices_open();
        if let Some(l) = &mut self.live {
            l.set_video_visible(
                visible && (self.large || l.full_lyrics || self.now_track.is_some()),
            );
        }
        let active = self.live.as_ref().filter(|l| l.watching(id));
        if let Some(video) = &self.episode_video
            && (video.uri != *uri || active.is_none() || video.frames.read(cx).closed)
        {
            let closed = active.is_some() && video.uri == *uri && video.frames.read(cx).closed;
            // The last video frame can precede the end-of-episode audio event.
            let finished = video.frames.read(cx).has_image()
                && self.player.position.saturating_add(4) >= self.player.track().seconds;
            video
                .frames
                .update(cx, |frames, _| frames.reset(false, window));
            self.episode_video = None;
            if closed {
                self.live.as_mut().unwrap().end_episode_video(id);
                if !finished {
                    self.message(tr::no_video());
                }
                return;
            }
        }
        let Some(l) = active else { return };
        let playing = self.player.playing;
        let position_ms = l
            .status
            .millis(playing)
            .unwrap_or(u64::from(self.player.position) * 1_000);
        let rate = l.status.rate();
        let height = if self.large || l.full_lyrics {
            720
        } else if window.scale_factor() > 1.5 {
            480
        } else {
            320
        };
        let time = Timeline::new(position_ms, playing, rate, height);
        if let Some(video) = &self.episode_video {
            if self.episode_poster.is_none()
                && let Some(image) = video.frames.read(cx).poster()
            {
                self.episode_poster = Some((id, image));
            }
            video
                .frames
                .update(cx, |frames, _| frames.reset(true, window));
            video.update_time(time);
        } else if let Some(Source::Native(manifest)) = l.video_source(id) {
            self.episode_video = Some(EpisodeVideo::new(
                uri.clone(),
                manifest.clone(),
                l,
                time,
                cx,
            ));
        }
    }
}
