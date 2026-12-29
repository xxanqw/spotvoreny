//! One session-bus player for the lifetime of the Spot view. The window,
//! audio stream and Soloist connection may all be replaced independently.
use crate::{Device, Id, Repeat, Spot, Track, assets, share};
use gpui::{App, Entity};
use std::{collections::HashMap, sync::Arc, time::Instant};
use tokio::sync::{oneshot, watch};
use zbus::{
    connection::Builder,
    fdo,
    object_server::{Interface, SignalEmitter},
    zvariant::{ObjectPath, Value},
};

const NAME: &str = "org.mpris.MediaPlayer2.spotvoreny";
const PATH: &str = "/org/mpris/MediaPlayer2";
type Properties = HashMap<&'static str, Value<'static>>;

// A small explicit seek and a normal clock tick may have the same delta.
#[derive(Default)]
pub(crate) struct LastSeek {
    serial: u64,
    stopped: Option<Id>,
}

impl LastSeek {
    pub(crate) fn record(&mut self) {
        self.serial = self.serial.wrapping_add(1);
        self.resume();
    }

    pub(crate) fn resume(&mut self) {
        self.stopped = None;
    }
}

pub fn start(spot: &Entity<Spot>, cx: &mut App) {
    let (updates, state) = watch::channel(State::read(spot.read(cx), None));
    // Observe the model even when the compositor isn't drawing our window.
    let observer = cx.observe(spot, move |spot, cx| {
        updates.send_if_modified(|old| {
            let new = State::read(spot.read(cx), Some(old));
            if *old == new {
                return false;
            }
            *old = new;
            true
        });
    });
    let (tx, rx) = flume::bounded(64);
    let server = cx.background_executor().spawn(async move {
        if let Err(err) = serve(Builder::session(), state, Commands(tx)).await {
            eprintln!("Spotvoreny: MPRIS unavailable ({err})");
        }
    });
    let weak = spot.downgrade();
    let controls = cx.spawn(async move |cx| {
        let _observer = observer;
        while let Ok((action, done)) = rx.recv_async().await {
            if weak
                .update(cx, |s, cx| {
                    s.media_command(action, cx);
                    cx.notify();
                })
                .is_err()
            {
                break;
            }
            let _ = done.send(());
        }
    });
    cx.observe_release(spot, move |_, _| drop((server, controls)))
        .detach();
}

#[derive(Clone, PartialEq)]
struct State {
    track: Option<(Id, Arc<Track>)>,
    status: &'static str,
    can_play: bool,
    can_seek: bool,
    volume: f64,
    rate: f64,
    shuffle: bool,
    repeat: Repeat,
    // Use Soloist's monotonic clock. Position is read on demand, never
    // broadcast once per second as a PropertiesChanged event.
    clock: Option<(Instant, f64, f64)>,
    seconds: u32,
    seek_serial: u64,
}

fn track_path(id: Id) -> String {
    format!("/spotvoreny/track/{id}")
}

fn available(s: &Spot) -> bool {
    match &s.live {
        Some(l) => l.status.logged_in || l.devices.remote.is_some(),
        None => s.player.device != Device::Offline,
    }
}

fn playable(s: &Spot) -> bool {
    available(s)
        && s.live
            .as_ref()
            .is_none_or(|l| l.devices.pending.is_none() && !l.dj_speaking())
}

fn has_track(s: &Spot) -> bool {
    available(s)
        && s.live
            .as_ref()
            .is_none_or(|l| !l.status.idle && !s.player.track().uri.is_empty())
}

// Exclude local fields such as the continuously updated episode resume point.
fn same_metadata(a: &Track, b: &Track) -> bool {
    a.uri == b.uri
        && a.duration_ms() == b.duration_ms()
        && a.title == b.title
        && a.album == b.album
        && a.artist == b.artist
        && a.artists == b.artists
        && a.image == b.image
        && a.thumbnail == b.thumbnail
}

impl State {
    fn read(s: &Spot, previous: Option<&Self>) -> Self {
        let p = &s.player;
        let live = s.live.as_ref();
        let show = has_track(s);
        // Unrelated notifications (e.g. scrolling) must not rebuild metadata.
        let track = show.then(|| {
            let data = previous
                .and_then(|old| old.track.as_ref())
                .filter(|(id, t)| *id == p.current && same_metadata(t, p.track()))
                .map(|(_, t)| t.clone())
                .unwrap_or_else(|| Arc::new(p.track().clone()));
            (p.current, data)
        });
        let can_play = playable(s);
        let stopped = s.last_seek.stopped == Some(p.current)
            && p.position == 0
            && previous
                .is_none_or(|old| old.seek_serial != s.last_seek.serial || old.status == "Stopped");
        let status = if available(s) && s.playing_or_buffering() {
            "Playing"
        } else if show && !stopped {
            "Paused"
        } else {
            "Stopped"
        };
        let clock = live
            .and_then(|l| l.status.clock)
            .map(|(at, offset, rate)| (at, offset, if p.playing { rate } else { 0. }));
        Self {
            track,
            status,
            can_play,
            can_seek: can_play && show,
            volume: f64::from(p.volume),
            rate: live.filter(|_| show).map_or(1., |l| l.status.rate()),
            shuffle: p.shuffle || live.is_some_and(|l| l.smart.order(p, p.source).is_some()),
            repeat: p.repeat,
            clock,
            seconds: if clock.is_none() { p.position } else { 0 },
            seek_serial: s.last_seek.serial,
        }
    }

    fn position(&self, now: Instant) -> i64 {
        let Some((_, track)) = &self.track else {
            return 0;
        };
        let seconds = self
            .clock
            .map_or(f64::from(self.seconds), |(at, offset, rate)| {
                offset + now.saturating_duration_since(at).as_secs_f64() * rate
            });
        ((seconds * 1_000_000.) as i64).clamp(0, track.duration_ms() as i64 * 1000)
    }

    fn loop_status(&self) -> &'static str {
        match self.repeat {
            Repeat::Off => "None",
            Repeat::All => "Playlist",
            Repeat::One => "Track",
        }
    }

    fn seeked(&self, old: &Self, now: Instant) -> bool {
        self.can_seek
            && self.track.as_ref().map(|t| t.0) == old.track.as_ref().map(|t| t.0)
            && (self.seek_serial != old.seek_serial
                || self.position(now).abs_diff(old.position(now)) > 1_000_000)
    }

    fn metadata(&self) -> Properties {
        let Some((id, track)) = &self.track else {
            return Properties::new();
        };
        let path = ObjectPath::try_from(track_path(*id)).expect("numeric track id");
        let text = |s: &str| s.replace('\0', "");
        let mut data = Properties::from([
            ("mpris:trackid", path.into()),
            ("mpris:length", (track.duration_ms() as i64 * 1000).into()),
            ("xesam:title", text(&track.title).into()),
        ]);
        if track.uri.starts_with("spotify:episode:") && !track.artist.is_empty() {
            data.insert("xesam:album", text(&track.artist).into());
        } else if !track.album.is_empty() {
            data.insert("xesam:album", text(&track.album).into());
        }
        let mut artists: Vec<_> = track.artists.iter().map(|(_, name)| text(name)).collect();
        if artists.is_empty() && !track.artist.is_empty() {
            artists.push(text(&track.artist));
        }
        if !artists.is_empty() {
            data.insert("xesam:artist", artists.into());
        }
        if let Some((kind, key)) = share::parts(&track.uri) {
            data.insert(
                "xesam:url",
                format!("https://open.spotify.com/{kind}/{key}").into(),
            );
        }
        if let Some(url) = [&track.image, &track.thumbnail]
            .into_iter()
            .filter_map(|s| reqwest::Url::parse(s).ok())
            .find(assets::spotify_art)
        {
            data.insert("mpris:artUrl", url.to_string().into());
        }
        data
    }

    fn changes(&self, old: &Self) -> Properties {
        let mut changed = Properties::new();
        if self.status != old.status {
            changed.insert("PlaybackStatus", self.status.into());
        }
        if self.track != old.track {
            changed.insert("Metadata", self.metadata().into());
        }
        if self.can_play != old.can_play {
            for name in ["CanPlay", "CanPause", "CanGoNext", "CanGoPrevious"] {
                changed.insert(name, self.can_play.into());
            }
        }
        if self.can_seek != old.can_seek {
            changed.insert("CanSeek", self.can_seek.into());
        }
        if self.volume != old.volume {
            changed.insert("Volume", self.volume.into());
        }
        if self.rate != old.rate {
            changed.insert("Rate", self.rate.into());
            if self.rate.min(1.) != old.rate.min(1.) {
                changed.insert("MinimumRate", self.rate.min(1.).into());
            }
            if self.rate.max(1.) != old.rate.max(1.) {
                changed.insert("MaximumRate", self.rate.max(1.).into());
            }
        }
        if self.shuffle != old.shuffle {
            changed.insert("Shuffle", self.shuffle.into());
        }
        if self.repeat != old.repeat {
            changed.insert("LoopStatus", self.loop_status().into());
        }
        changed
    }
}

#[derive(Debug, PartialEq)]
enum Action {
    Raise,
    PlayPause,
    Play,
    Pause,
    Stop,
    Next,
    Previous,
    Seek(i64),
    SetPosition(String, i64),
    Volume(f64),
    Shuffle(bool),
    Repeat(Repeat),
}

impl Spot {
    fn media_command(&mut self, action: Action, cx: &mut App) {
        use Action::*;
        if action == Raise {
            cx.activate(true);
            if let Some(handle) = cx.windows().first() {
                let _ = handle.update(cx, |_, window, _| window.activate_window());
            }
            return;
        }
        // Check the current device again on the GPUI thread. A transfer or a
        // new track can land between the caller reading Metadata and acting.
        if !available(self)
            || self
                .live
                .as_ref()
                .is_some_and(|l| l.devices.pending.is_some())
        {
            return;
        }
        match action {
            Volume(value) if value.is_finite() => self.volume(value.clamp(0., 1.) as f32),
            Shuffle(on) if !self.live.as_ref().is_some_and(|l| l.dj_active()) => {
                self.set_shuffle(on)
            }
            Repeat(mode) if !self.live.as_ref().is_some_and(|l| l.dj_active()) => {
                self.set_repeat(mode)
            }
            _ if !playable(self) => {}
            PlayPause => self.set_playing(!self.playing_or_buffering()),
            Play if !self.playing_or_buffering() => self.set_playing(true),
            Pause if self.playing_or_buffering() => self.set_playing(false),
            Stop if has_track(self) || self.playing_or_buffering() => {
                // Both Soloist and Spotify Connect implement stop by pausing
                // and rewinding. Preserve the selected item for a later Play.
                if self.playing_or_buffering() {
                    self.set_playing(false);
                }
                let before = self.last_seek.serial;
                self.seek(0);
                if self.last_seek.serial != before {
                    self.last_seek.stopped = Some(self.player.current);
                    self.player.playing = false;
                    if let Some(l) = &mut self.live {
                        l.status.set_buffering(false);
                    }
                }
            }
            Next | Previous => {
                let playing = self.player.playing;
                self.skip(action == Next);
                if self.live.is_none() {
                    self.player.playing = playing;
                }
            }
            Seek(_) | SetPosition(..) => {
                if !has_track(self) {
                    return;
                }
                let length = self.player.track().duration_ms() as i64 * 1000;
                let position = match action {
                    Seek(offset) => {
                        let millis = self
                            .live
                            .as_ref()
                            .and_then(|l| l.status.millis(self.player.playing))
                            .unwrap_or(u64::from(self.player.position) * 1000)
                            .min(self.player.track().duration_ms());
                        let target = (millis as i64 * 1000).saturating_add(offset);
                        if target > length {
                            self.media_command(Next, cx);
                            return;
                        }
                        target.max(0)
                    }
                    SetPosition(path, us)
                        if path == track_path(self.player.current)
                            && (0..=length).contains(&us) =>
                    {
                        us
                    }
                    _ => return,
                };
                self.seek_ms(position as u64 / 1000);
            }
            _ => {}
        }
    }
}

#[derive(Clone)]
struct Commands(flume::Sender<(Action, oneshot::Sender<()>)>);

impl Commands {
    async fn send(&self, action: Action) -> fdo::Result<()> {
        let (done, ack) = oneshot::channel();
        self.0
            .try_send((action, done))
            .map_err(|e| fdo::Error::Failed(e.to_string()))?;
        ack.await
            .map_err(|_| fdo::Error::Failed("Player closed".into()))
    }
}

#[zbus::interface(name = "org.mpris.MediaPlayer2")]
impl Commands {
    async fn raise(&self) -> fdo::Result<()> {
        self.send(Action::Raise).await
    }
    fn quit(&self) {}
    #[zbus(property)]
    fn can_quit(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn can_raise(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn identity(&self) -> &str {
        "Spotvoreny"
    }
    #[zbus(property)]
    fn desktop_entry(&self) -> &str {
        "spotvoreny"
    }
    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> {
        vec![]
    }
    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> {
        vec![]
    }
}

struct Player {
    commands: Commands,
    state: watch::Receiver<State>,
}

#[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    async fn play_pause(&self) -> fdo::Result<()> {
        if !self.state.borrow().can_play {
            return Err(fdo::Error::NotSupported("No playable output".into()));
        }
        self.commands.send(Action::PlayPause).await
    }
    async fn play(&self) -> fdo::Result<()> {
        self.commands.send(Action::Play).await
    }
    async fn pause(&self) -> fdo::Result<()> {
        self.commands.send(Action::Pause).await
    }
    async fn stop(&self) -> fdo::Result<()> {
        self.commands.send(Action::Stop).await
    }
    async fn next(&self) -> fdo::Result<()> {
        self.commands.send(Action::Next).await
    }
    async fn previous(&self) -> fdo::Result<()> {
        self.commands.send(Action::Previous).await
    }
    async fn seek(&self, offset: i64) -> fdo::Result<()> {
        self.commands.send(Action::Seek(offset)).await
    }
    async fn set_position(&self, track_id: ObjectPath<'_>, position: i64) -> fdo::Result<()> {
        self.commands
            .send(Action::SetPosition(track_id.to_string(), position))
            .await
    }
    #[zbus(signal)]
    async fn seeked(emitter: &SignalEmitter<'_>, position: i64) -> zbus::Result<()>;

    #[zbus(property)]
    fn metadata(&self) -> Properties {
        self.state.borrow().metadata()
    }
    #[zbus(property)]
    fn playback_status(&self) -> &str {
        self.state.borrow().status
    }
    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        self.state.borrow().position(Instant::now())
    }
    #[zbus(property)]
    fn volume(&self) -> f64 {
        self.state.borrow().volume
    }
    #[zbus(property)]
    async fn set_volume(&self, value: f64) -> zbus::Result<()> {
        self.commands.send(Action::Volume(value)).await?;
        Ok(())
    }
    #[zbus(property)]
    fn shuffle(&self) -> bool {
        self.state.borrow().shuffle
    }
    #[zbus(property)]
    async fn set_shuffle(&self, value: bool) -> zbus::Result<()> {
        self.commands.send(Action::Shuffle(value)).await?;
        Ok(())
    }
    #[zbus(property)]
    fn loop_status(&self) -> &str {
        self.state.borrow().loop_status()
    }
    #[zbus(property)]
    async fn set_loop_status(&self, value: &str) -> zbus::Result<()> {
        let mode = match value {
            "None" => Repeat::Off,
            "Track" => Repeat::One,
            "Playlist" => Repeat::All,
            _ => return Err(fdo::Error::InvalidArgs("Invalid loop mode".into()).into()),
        };
        self.commands.send(Action::Repeat(mode)).await?;
        Ok(())
    }
    #[zbus(property)]
    fn rate(&self) -> f64 {
        self.state.borrow().rate
    }
    #[zbus(property)]
    async fn set_rate(&self, value: f64) -> zbus::Result<()> {
        if value == 0. {
            self.commands.send(Action::Pause).await?;
        }
        Ok(())
    }
    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        self.rate().min(1.)
    }
    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        self.rate().max(1.)
    }
    #[zbus(property(emits_changed_signal = "false"))]
    fn can_control(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_play(&self) -> bool {
        self.state.borrow().can_play
    }
    #[zbus(property)]
    fn can_pause(&self) -> bool {
        self.can_play()
    }
    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        self.can_play()
    }
    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        self.can_play()
    }
    #[zbus(property)]
    fn can_seek(&self) -> bool {
        self.state.borrow().can_seek
    }
}

async fn serve(
    builder: zbus::Result<Builder<'_>>,
    mut state: watch::Receiver<State>,
    commands: Commands,
) -> zbus::Result<()> {
    let conn = builder?
        .serve_at(PATH, commands.clone())?
        .serve_at(
            PATH,
            Player {
                commands,
                state: state.clone(),
            },
        )?
        .build()
        .await?;
    // A second app instance must not take the first one's media keys.
    let flags = fdo::RequestNameFlags::DoNotQueue.into();
    match conn.request_name_with_flags(NAME, flags).await {
        Err(zbus::Error::NameTaken) => {
            conn.request_name_with_flags(format!("{NAME}.instance{}", std::process::id()), flags)
                .await?;
        }
        result => {
            result?;
        }
    }
    let emitter = SignalEmitter::new(&conn, PATH)?;
    let mut last = state.borrow_and_update().clone();
    while state.changed().await.is_ok() {
        let current = state.borrow_and_update().clone();
        let changes = current.changes(&last);
        if !changes.is_empty() {
            fdo::Properties::properties_changed(
                &emitter,
                Player::name(),
                changes,
                Default::default(),
            )
            .await?;
        }
        let now = Instant::now();
        if current.seeked(&last, now) {
            Player::seeked(&emitter, current.position(now)).await?;
        }
        last = current;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
