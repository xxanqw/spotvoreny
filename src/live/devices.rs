use super::*;
use crate::connect::{Action, Event, Job, Output};
use crate::i18n as tr;
use std::time::Instant;

impl Spot {
    pub(crate) fn devices_open(&self) -> bool {
        self.live.as_ref().is_some_and(|l| l.devices.panel_open)
    }

    pub(super) fn open_devices(&mut self) {
        let Some(l) = &mut self.live else { return };
        self.large = false;
        self.queue = false;
        l.devices.panel_open = true;
        if l.devices.loading || l.devices.pending.is_some() {
            return;
        }
        l.devices.error = None;
        l.devices.loading = true;
        l.request(Request::Connect(Job::List));
    }
}

impl Live {
    pub(super) fn transfer(&mut self, index: usize) {
        let Some(device) = self.devices.list.get(index) else {
            return;
        };
        if self.devices.loading || self.devices.pending.is_some() || device.restricted {
            return;
        }
        let id = device.id.clone();
        self.devices.error = None;
        self.devices.pending = Some(id.clone());
        self.request(Request::Connect(Job::Transfer(id)));
    }

    pub(crate) fn poll_device(&mut self, now: Instant) {
        if self.devices.pending.is_none()
            && self.issue.is_none()
            && let Some(remote) = &self.devices.remote
            && self.devices.poll.is_some_and(|at| now >= at)
        {
            self.devices.poll = None;
            self.request(Request::Connect(Job::State(remote.id.clone())));
        }
    }

    pub(super) fn control(&self, action: Action) -> bool {
        if let Some(remote) = &self.devices.remote {
            self.request(Request::Connect(Job::Control(remote.id.clone(), action)));
            true
        } else {
            false
        }
    }

    pub(super) fn play_on_device(&self, page: Page, body: Value) {
        if self.devices.remote.is_some() {
            self.control(Action::Play(page, body));
        } else {
            self.request(Request::Play(page, self.status.name.clone(), body));
        }
    }

    fn local_output(&self, output: &Output) -> bool {
        self.status.logged_in
            && self.status.name == output.name
            && self
                .devices
                .list
                .iter()
                .filter(|d| d.name == output.name)
                .count()
                == 1
    }

    fn use_local(&mut self, p: &mut Player) {
        self.devices.remote = None;
        self.devices.poll = None;
        self.devices.confirming = false;
        self.status.clock = None;
        self.status.context.clear();
        p.playing = false;
        p.upcoming.clear();
        p.device = if self.status.logged_in {
            Device::Soloist
        } else {
            Device::Offline
        };
        self.socket(command("get_state"));
        self.socket(command("get_queue"));
    }

    pub(super) fn device_event(&mut self, event: Event, p: &mut Player) -> Option<&'static str> {
        match event {
            Event::List(result) => {
                self.devices.loading = false;
                match result {
                    Ok(list) => {
                        self.devices.list = list;
                        self.devices.error = None;
                    }
                    Err(message) => {
                        self.devices.list.clear();
                        self.devices.error = Some(message);
                    }
                }
            }
            Event::Transfer(id, result) => {
                if self.devices.pending.as_ref() != Some(&id) {
                    return None;
                }
                self.devices.pending = None;
                if let Err(message) = result {
                    self.devices.error = Some(message);
                    return Some(message);
                }
                for d in &mut self.devices.list {
                    d.active = d.id == id;
                }
                let target = self.devices.list.iter().find(|d| d.active)?.clone();
                self.status.set_buffering(false);
                if self.local_output(&target) {
                    self.use_local(p);
                } else {
                    p.upcoming.clear();
                    self.status.active = false;
                    self.devices.remote = Some(target);
                    self.devices.confirming = true;
                    self.devices.poll = Some(Instant::now() + Duration::from_millis(650));
                }
            }
            Event::Control(id, result) => {
                if self.devices.remote.as_ref()?.id != id {
                    return None;
                }
                self.devices.poll = Some(Instant::now() + Duration::from_millis(500));
                match result {
                    Ok(Some(page)) => p.source = page,
                    Ok(None) => (),
                    Err(message) => return Some(message),
                }
            }
            Event::State(id, result) => {
                if self.devices.remote.as_ref()?.id != id {
                    return None;
                }
                self.devices.poll = Some(Instant::now() + Duration::from_secs(30));
                let confirming = std::mem::take(&mut self.devices.confirming);
                let state = match result {
                    Ok(state) => state,
                    Err(msg) => return Some(msg),
                };
                if state.is_null() || state["device"]["id"] != id {
                    // Connect can briefly return the previous player after a successful transfer.
                    if confirming {
                        self.devices.poll = Some(Instant::now() + Duration::from_secs(2));
                        return None;
                    }
                    for d in &mut self.devices.list {
                        d.active = !d.id.is_empty() && state["device"]["id"] == d.id;
                    }
                    self.use_local(p);
                    return Some(tr::device_changed());
                }
                let output = Output::parse(&state["device"]);
                if let Some(v) = output.volume {
                    p.volume = f32::from(v) / 100.;
                }
                if let Some(device) = self.devices.list.iter_mut().find(|d| d.id == id) {
                    *device = output.clone();
                }
                self.devices.remote = Some(output);
                p.playing = state["is_playing"] == true;
                p.shuffle = state["shuffle_state"] == true;
                p.repeat = match state["repeat_state"].as_str() {
                    Some("track") => Repeat::One,
                    Some("context") => Repeat::All,
                    _ => Repeat::Off,
                };
                self.status.idle = false;
                self.status.context = string(&state["context"]["uri"]);
                let item = &state["item"];
                let track = account::track(item).or_else(|| {
                    let uri = item["uri"].as_str()?.strip_prefix("spotify:episode:")?;
                    Some(Track {
                        uri: format!("spotify:episode:{uri}"),
                        title: string(&item["name"]),
                        explicit: item["explicit"].as_bool(),
                        artist: string(&item["show"]["name"]),
                        image: account::art(&item["images"]),
                        ..Track::with_duration_ms(item["duration_ms"].as_u64().unwrap_or_default())
                    })
                });
                if let Some(track) = track {
                    let index = self.intern(p, track);
                    if index != p.current {
                        p.current = index;
                        self.reset_details();
                    }
                }
                let ms = state["progress_ms"].as_u64().unwrap_or_default();
                p.position = (ms / 1000) as u32;
                self.status.clock = Some((Instant::now(), ms as f64 / 1000., 1.));
                if p.playing {
                    let remaining = p.track().seconds.saturating_sub(p.position);
                    self.devices.poll = Some(
                        Instant::now() + Duration::from_secs(u64::from(remaining.clamp(2, 12))),
                    );
                }
            }
        }
        None
    }
}
