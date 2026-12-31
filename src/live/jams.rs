use super::*;
use crate::jam::{Action, Control, Failure, Jam, Outcome};
use qrcodegen::{QrCode, QrCodeEcc};
use std::{rc::Rc, time::Instant};

#[derive(Default)]
pub struct State {
    serial: u64,
    pub busy: bool,
    pub session: Option<Jam>,
    pub qr: Option<Rc<QrCode>>,
    pub error: Option<Failure>,
    pub confirming: bool,
    next_poll: Option<Instant>,
}

impl State {
    pub(super) fn reset(&mut self) {
        // A reply from an old login must never publish an invite in a new one.
        *self = Self {
            serial: self.serial,
            ..Default::default()
        };
    }

    pub(super) fn receive(&mut self, serial: u64, result: Outcome) {
        if serial != self.serial || !self.busy {
            return;
        }
        self.busy = false;
        let now = Instant::now();
        match result {
            Ok(session) => {
                self.error = None;
                if self.session.as_ref().map(|j| (&j.id, j.owner))
                    != session.as_ref().map(|j| (&j.id, j.owner))
                {
                    self.confirming = false;
                }
                let invite = session.as_ref().and_then(|j| j.invite.as_ref());
                if invite != self.session.as_ref().and_then(|j| j.invite.as_ref()) {
                    self.qr = invite
                        .and_then(|url| QrCode::encode_text(url, QrCodeEcc::Medium).ok())
                        .map(Rc::new);
                }
                self.next_poll = session.as_ref().map(|_| now + Duration::from_secs(8));
                self.session = session;
            }
            Err(error) => {
                self.reset();
                self.next_poll = match error {
                    Failure::Limited(seconds) => Some(now + Duration::from_secs(seconds)),
                    Failure::Offline => Some(now + Duration::from_secs(30)),
                    _ => None,
                };
                self.error = Some(error);
            }
        }
    }

    pub fn limited(&self) -> bool {
        matches!(self.error, Some(Failure::Limited(_)))
            && self.next_poll.is_some_and(|t| t > Instant::now())
    }
}

impl Live {
    pub fn jam_device(&self) -> Option<&connect::Output> {
        if self.devices.loading || self.devices.pending.is_some() {
            return None;
        }
        let mut active = self.devices.list.iter().filter(|d| d.active);
        let device = active.next()?;
        (!device.restricted && active.next().is_none()).then_some(device)
    }

    fn send_jam(&mut self, action: Action) {
        if self.jam.busy || !self.metadata_ready || self.jam.limited() {
            return;
        }
        self.jam.serial += 1;
        self.jam.busy = true;
        self.jam.next_poll = None;
        let key = self.jam.serial;
        if self.issue.is_some() || self.api.send(Request::Jam(key, action)).is_err() {
            self.jam.receive(key, Err(Failure::Offline));
        }
    }

    pub(super) fn refresh_jam(&mut self, reopening: bool) {
        if reopening && !self.jam.busy && !self.jam.limited() {
            self.jam.reset();
        }
        self.jam.confirming = false;
        self.send_jam(Action::Current);
    }

    pub(crate) fn poll_jam(&mut self, now: Instant) -> bool {
        if self.devices.panel_open
            && !self.jam.busy
            && self.metadata_ready
            && self.issue.is_none()
            && self.jam.next_poll.is_some_and(|t| t <= now)
        {
            self.send_jam(Action::Current);
            return true;
        }
        false
    }
}

impl Spot {
    pub(super) fn jam_control(&mut self, control: Control, cx: &mut Context<Self>) {
        let Some(l) = self
            .live
            .as_mut()
            .filter(|l| l.devices.panel_open && l.metadata_ready)
        else {
            return;
        };
        let host = l.jam.session.as_ref().filter(|j| j.owner);
        match control {
            Control::Refresh => l.refresh_jam(false),
            Control::Start if l.jam.session.is_none() && l.jam.error.is_none() => {
                if let Some(device) = l.jam_device() {
                    l.send_jam(Action::Start(device.id.clone()));
                }
            }
            Control::Copy => {
                if let Some(link) = host.and_then(|j| j.invite.clone()) {
                    self.copy_link(link, tr::copied(), cx);
                }
            }
            Control::AskEnd if host.is_some() => l.jam.confirming = true,
            Control::Cancel => l.jam.confirming = false,
            Control::End if l.jam.confirming && !l.jam.busy => {
                if let Some(j) = host {
                    let id = j.id.clone();
                    l.jam.confirming = false;
                    l.jam.session = None;
                    l.jam.qr = None;
                    l.send_jam(Action::End(id));
                }
            }
            _ => (),
        }
    }
}
