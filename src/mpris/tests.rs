use super::*;
use futures_util::StreamExt;
use gpui::TestAppContext;
use std::{process::Stdio, time::Duration};
use tokio::io::{AsyncBufReadExt, BufReader};

#[gpui::test]
fn transport_checks_current_track_and_device_at_dispatch(cx: &mut TestAppContext) {
    let (spot, cx) = cx.add_window_view(|w, cx| Spot::new(w, cx, crate::Player::demo()));
    spot.update(cx, |s, cx| {
        let start = State::read(s, None);
        let id = s.player.current;
        s.media_command(Action::Pause, cx);
        s.media_command(Action::Pause, cx);
        let paused = State::read(s, Some(&start));
        assert_eq!(paused.status, "Paused");
        assert!(paused.can_play && paused.can_seek);
        assert_eq!(paused.changes(&start).len(), 1);
        assert!(paused.changes(&start).contains_key("PlaybackStatus"));
        s.media_command(Action::PlayPause, cx);
        s.media_command(Action::Play, cx);
        assert!(s.player.playing);

        s.media_command(Action::SetPosition(track_path(id + 1), 2_000_000), cx);
        s.media_command(Action::SetPosition(track_path(id), -1), cx);
        s.media_command(Action::SetPosition(track_path(id), i64::MAX), cx);
        assert_eq!(s.player.position, start.seconds);
        s.media_command(Action::SetPosition(track_path(id), 2_000_000), cx);
        assert_eq!(s.player.position, 2);
        let seek = State::read(s, Some(&start));
        s.media_command(Action::Seek(1_000_000), cx);
        let after = State::read(s, Some(&seek));
        assert_eq!(s.player.position, 3);
        assert!(after.seeked(&seek, Instant::now()));
        s.player.tick();
        let tick = State::read(s, Some(&after));
        assert!(!tick.seeked(&after, Instant::now()));
        assert!(tick.changes(&after).is_empty());

        s.media_command(Action::Seek(i64::MIN), cx);
        assert_eq!(s.player.position, 0);
        s.media_command(Action::Seek(i64::MAX), cx);
        assert_ne!(s.player.current, id);
        s.media_command(Action::Stop, cx);
        let stopped = State::read(s, Some(&tick));
        assert_eq!(stopped.status, "Stopped");
        assert!(stopped.can_play);
        s.media_command(Action::Play, cx);
        s.media_command(Action::Pause, cx);
        assert_eq!(State::read(s, Some(&stopped)).status, "Paused");
        s.media_command(Action::Volume(1.5), cx);
        s.media_command(Action::Volume(f64::NAN), cx);
        assert_eq!(s.player.volume, 1.);
        s.player.connect(Device::Offline);
        s.media_command(Action::PlayPause, cx);
        let offline = State::read(s, Some(&stopped));
        assert!(!s.player.playing && !offline.can_play && !offline.can_seek);
        assert!(offline.metadata().is_empty());
    });
}

fn example() -> State {
    State {
        track: Some((
            7,
            Arc::new(Track {
                uri: "spotify:episode:1234567890123456789012".into(),
                title: "Test\0 episode".into(),
                artist: "A show".into(),
                album: "2026-01-01".into(),
                image: "file:///private/cover".into(),
                ..Track::with_duration_ms(45_200)
            }),
        )),
        status: "Playing",
        can_play: true,
        can_seek: true,
        shuffle: false,
        repeat: Repeat::Off,
        volume: 0.6,
        rate: 1.,
        clock: Some((Instant::now(), 3.25, 1.)),
        seconds: 0,
        seek_serial: 0,
    }
}

#[test]
fn position_is_in_microseconds_and_episode_progress_is_not_metadata() {
    let state = example();
    let now = state.clock.unwrap().0;
    assert_eq!(state.position(now + Duration::from_secs(2)), 5_250_000);
    assert_eq!(state.position(now + Duration::from_secs(60)), 45_200_000);
    let meta = state.metadata();
    assert_eq!(meta["xesam:title"], Value::from("Test episode"));
    assert_eq!(meta["xesam:album"], Value::from("A show"));
    assert_eq!(meta["mpris:length"], Value::from(45_200_000_i64));
    assert!(!meta.contains_key("mpris:artUrl"));
    let track = &state.track.as_ref().unwrap().1;
    let mut next = Track::clone(track);
    next.episode = Some(Default::default());
    next.episode.as_mut().unwrap().resume_ms = Some(2_000);
    assert!(same_metadata(track, &next));
    next.title.push('!');
    assert!(!same_metadata(track, &next));
}

#[tokio::test]
async fn session_bus_owner_survives_pause_and_disconnect() {
    // Never advertise a test player on the developer's desktop bus.
    let mut daemon = match tokio::process::Command::new("dbus-daemon")
        .args(["--session", "--nofork", "--print-address=1"])
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
    {
        Ok(child) => child,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => panic!("Could not start test bus: {e}"),
    };
    tokio::time::timeout(Duration::from_secs(10), async {
        let mut lines = BufReader::new(daemon.stdout.take().unwrap()).lines();
        let address = lines.next_line().await.unwrap().unwrap();
        let connection = Builder::address(address.as_str())?.build().await?;
        let bus = fdo::DBusProxy::new(&connection).await?;
        let mut owners = bus
            .receive_name_owner_changed_with_args(&[(0, NAME)])
            .await?;
        let (updates, state) = watch::channel(example());
        let (tx, rx) = flume::bounded(1);
        let server = tokio::spawn(async move {
            serve(Builder::address(address.as_str()), state, Commands(tx)).await
        });
        owners.next().await.unwrap();
        let owner = bus.get_name_owner(NAME.try_into()?).await?;
        let player = zbus::proxy::Builder::<zbus::Proxy>::new(&connection)
            .destination(NAME)?
            .path(PATH)?
            .interface(Player::name())?
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await?;
        let mut seeks = player.receive_signal("Seeked").await?;
        let props = fdo::PropertiesProxy::builder(&connection)
            .destination(NAME)?
            .path(PATH)?
            .build()
            .await?;
        let mut changed = props.receive_properties_changed().await?;
        assert_eq!(
            player.get_property::<String>("PlaybackStatus").await?,
            "Playing"
        );
        updates.send_modify(|s| {
            s.status = "Paused";
            s.clock.as_mut().unwrap().2 = 0.;
            s.rate = 1.5;
        });
        let event = changed.next().await.unwrap();
        let args = event.args()?;
        assert_eq!(
            args.changed_properties()["PlaybackStatus"],
            Value::from("Paused")
        );
        assert!(!args.changed_properties().contains_key("Position"));
        assert_eq!(args.changed_properties()["Rate"], Value::from(1.5));
        assert_eq!(player.get_property::<f64>("Rate").await?, 1.5);
        assert_eq!(player.get_property::<f64>("MaximumRate").await?, 1.5);
        assert!(player.get_property::<bool>("CanPlay").await?);
        assert_eq!(player.get_property::<i64>("Position").await?, 3_250_000);
        let (result, ()) = tokio::join!(player.call::<_, _, ()>("PlayPause", &()), async {
            let (action, ack) = rx.recv_async().await.unwrap();
            assert_eq!(action, Action::PlayPause);
            ack.send(()).unwrap();
        });
        result?;
        updates.send_modify(|s| {
            s.clock.as_mut().unwrap().1 = 3.5;
            s.seek_serial += 1;
        });
        let seek = seeks.next().await.unwrap();
        assert_eq!(seek.body().deserialize::<i64>()?, 3_500_000);
        updates.send_modify(|s| {
            s.status = "Stopped";
            s.can_play = false;
            s.can_seek = false;
            s.track = None;
        });
        changed.next().await.unwrap();
        assert!(!player.get_property::<bool>("CanPlay").await?);
        assert_eq!(owner, bus.get_name_owner(NAME.try_into()?).await?);
        updates.send_replace(example());
        changed.next().await.unwrap();
        assert_eq!(owner, bus.get_name_owner(NAME.try_into()?).await?);
        drop(updates);
        server.await.unwrap()?;
        owners.next().await.unwrap();
        assert!(!bus.name_has_owner(NAME.try_into()?).await?);
        Ok::<(), zbus::Error>(())
    })
    .await
    .expect("test bus timed out")
    .unwrap();
    daemon.kill().await.unwrap();
}
