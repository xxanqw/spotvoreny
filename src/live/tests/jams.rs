use super::*;
use crate::{
    connect::{Event, Job, Output},
    jam::{Action, Failure, Jam, Member},
};
use std::time::{Duration, Instant};

fn session(owner: bool, guests: usize) -> Jam {
    Jam {
        id: "s1".into(),
        owner,
        invite: owner.then(|| "https://open.spotify.com/socialsession/FixtureOnly".into()),
        device: Some("local".into()),
        members: (0..=guests)
            .map(|i| Member {
                name: format!("Listener {i}"),
                host: i == 0,
            })
            .collect(),
    }
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let pos = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"))
        .center();
    cx.simulate_click(pos, Modifiers::default());
    cx.run_until_parked();
}

#[gpui::test]
fn connect_starts_copies_polls_and_ends_without_playback_commands(cx: &mut TestAppContext) {
    let (mut live, commands, jobs) = mock();
    live.profile = "Local".into();
    live.metadata_ready = true;
    live.status.logged_in = true;
    live.status.name = "Soloist".into();
    let (spot, cx) = cx.add_window_view(move |w, cx| {
        let mut s = Spot::new(w, cx, Player::empty());
        s.page = Page::Home;
        live.status.active = true;
        s.player.prefs.settings.disable_now_playing = true;
        s.live = Some(live);
        s
    });
    cx.simulate_resize(size(px(1150.), px(860.)));
    let reply = |cx: &mut VisualTestContext, r| {
        spot.update(cx, |s, cx| {
            s.reply(r, cx);
            cx.notify();
        });
        cx.run_until_parked();
    };
    click(cx, "device");
    let Request::Jam(check, Action::Current) = jobs.try_recv().unwrap() else {
        panic!()
    };
    assert!(matches!(jobs.try_recv(), Ok(Request::Connect(Job::List))));
    reply(
        cx,
        Reply::Connect(Event::List(Ok(vec![
            Output::parse(&json!({"id":"local","name":"Soloist","is_active":true})),
            Output::parse(&json!({"id":"phone","name":"Phone"})),
        ]))),
    );
    assert!(cx.debug_bounds("jam-start").is_none());
    reply(cx, Reply::Jam(check, Ok(None)));
    click(cx, "jam-start");
    let Request::Jam(start, Action::Start(device)) = jobs.try_recv().unwrap() else {
        panic!()
    };
    assert_eq!(device, "local");
    assert!(spot.read_with(cx, |s, _| s.live.as_ref().unwrap().jam.busy));
    assert!(cx.debug_bounds("jam-copy").is_none());
    reply(cx, Reply::Jam(check, Ok(Some(session(true, 1)))));
    assert!(cx.debug_bounds("jam-copy").is_none());
    reply(cx, Reply::Jam(start, Ok(Some(session(true, 0)))));
    assert!(cx.debug_bounds("jam-member-1").is_none());
    click(cx, "jam-copy");
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|i| i.text()))
            .as_deref(),
        Some("https://open.spotify.com/socialsession/FixtureOnly")
    );
    let later = Instant::now() + Duration::from_secs(10);
    spot.update(cx, |s, _| {
        let l = s.live.as_mut().unwrap();
        assert!(l.jam.qr.is_some());
        assert!(l.poll_jam(later));
        assert!(!l.poll_jam(later));
    });
    let Request::Jam(poll, Action::Current) = jobs.try_recv().unwrap() else {
        panic!()
    };
    reply(cx, Reply::Jam(poll, Ok(Some(session(true, 1)))));
    assert!(cx.debug_bounds("jam-member-1").is_some());
    click(cx, "jam-end");
    click(cx, "jam-cancel");
    assert!(jobs.is_empty());
    click(cx, "jam-end");
    click(cx, "jam-confirm");
    let Request::Jam(end, Action::End(id)) = jobs.try_recv().unwrap() else {
        panic!()
    };
    assert_eq!(id, "s1");
    assert!(spot.read_with(cx, |s, _| {
        let state = &s.live.as_ref().unwrap().jam;
        state.session.is_none() && state.qr.is_none() && state.busy
    }));
    reply(cx, Reply::Jam(end, Ok(None)));
    assert!(cx.debug_bounds("jam-start").is_some());
    assert!(jobs.is_empty() && commands.is_empty());
}

#[test]
fn background_and_stale_replies_cannot_restore_an_invite() {
    let (mut l, _, jobs) = mock();
    l.metadata_ready = true;
    l.refresh_jam(true);
    let Request::Jam(key, Action::Current) = jobs.try_recv().unwrap() else {
        panic!()
    };
    l.jam.receive(key, Ok(Some(session(true, 1))));
    assert!(!l.poll_jam(Instant::now() + Duration::from_secs(60)));
    l.devices.panel_open = true;
    l.refresh_jam(true);
    let Request::Jam(key, Action::Current) = jobs.try_recv().unwrap() else {
        panic!()
    };
    assert!(l.jam.session.is_none() && l.jam.qr.is_none());
    l.jam.reset();
    l.refresh_jam(true);
    let Request::Jam(next, Action::Current) = jobs.try_recv().unwrap() else {
        panic!()
    };
    l.jam.receive(key, Ok(Some(session(true, 1))));
    assert!(l.jam.busy && l.jam.session.is_none());
    l.jam.receive(next, Err(Failure::Limited(60)));
    l.refresh_jam(true);
    assert!(l.jam.limited() && jobs.is_empty());
}

#[test]
fn no_start_target_if_restricted_switching_or_ambiguous() {
    let (mut l, _, _) = mock();
    let output = Output::parse(&json!({"id":"local","is_active":true}));
    l.devices.list = vec![output.clone(), output];
    assert!(l.jam_device().is_none());
    l.devices.list.pop();
    l.devices.pending = Some("remote".into());
    assert!(l.jam_device().is_none());
    l.devices.pending = None;
    l.devices.list[0].restricted = true;
    assert!(l.jam_device().is_none());
}

#[gpui::test]
fn retry_after_denial_only_reads_and_a_guest_has_no_host_controls(cx: &mut TestAppContext) {
    let (mut live, commands, jobs) = mock();
    live.profile = "Local".into();
    live.metadata_ready = true;
    let (spot, cx) = cx.add_window_view(move |w, cx| {
        let mut s = Spot::new(w, cx, Player::empty());
        s.page = Page::Home;
        s.live = Some(live);
        s
    });
    cx.simulate_resize(size(px(760.), px(490.)));
    click(cx, "device");
    let Request::Jam(check, Action::Current) = jobs.try_recv().unwrap() else {
        panic!()
    };
    assert!(matches!(jobs.try_recv(), Ok(Request::Connect(Job::List))));
    spot.update(cx, |s, cx| {
        s.reply(Reply::Connect(Event::List(Ok(vec![]))), cx);
        s.reply(Reply::Jam(check, Err(Failure::Denied)), cx);
        cx.notify();
    });
    cx.run_until_parked();
    click(cx, "jam-retry");
    let Request::Jam(retry, Action::Current) = jobs.try_recv().unwrap() else {
        panic!()
    };
    spot.update(cx, |s, cx| {
        s.reply(Reply::Jam(retry, Ok(Some(session(false, 1)))), cx);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("jam-member-1").is_some());
    for id in ["jam-start", "jam-copy", "jam-end", "jam-confirm"] {
        assert!(cx.debug_bounds(id).is_none());
    }
    assert!(commands.is_empty() && jobs.is_empty());
}
