use super::*;
use crate::{
    Command, Item, Kind, Target,
    catalog::Batch,
    podcast::{self, Action, Latest, video},
};

const EPISODE: &str = "spotify:episode:0000000000000000000001";
const SHOW: &str = "spotify:show:0000000000000000000002";

fn show() -> Item {
    Item {
        uri: SHOW.into(),
        kind: Kind::Show,
        name: "A show".into(),
        subtitle: "Publisher".into(),
        image: String::new(),
        art: 0,
    }
}

fn episode() -> Track {
    podcast::episode(
        &json!({
            "uri":EPISODE, "name":"A conversation", "duration_ms":7_200_000,
            "release_date":"2026-03-21", "description":"Summary",
            "resume_point":{"resume_position_ms":25345, "fully_played":false}
        }),
        Some(&show()),
    )
    .unwrap()
}

fn playing() -> Value {
    json!({"type":"playback_state","status":"playing","is_active":true,
        "item":{"uri":EPISODE,"decorations":{"identity":{"name":"A conversation"},
            "playback":{"duration_ms":7200000},"parent":{"entity":{"uri":SHOW,
            "decorations":{"identity":{"name":"A show"}}}}}},
        "position":{"position_ms":0,"speed":1.0}})
}

fn ready(l: &mut Live) {
    l.status.logged_in = true;
    l.status.active = true;
    l.profile = "Test".into();
    l.metadata_ready = true;
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let point = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"))
        .center();
    cx.simulate_click(point, Modifiers::default());
    cx.run_until_parked();
}

#[test]
fn the_episode_clock_remembers_speed_across_pause_and_resume() {
    let (mut l, _, _) = mock();
    let mut p = Player::empty();
    ready(&mut l);
    let mut frame = playing();
    frame["position"]["speed"] = json!(1.5);
    l.frame(frame, &mut p);
    l.frame(
        json!({"type":"playback_changed","status":"paused",
                  "position":{"position_ms":156080,"speed":0.0}}),
        &mut p,
    );
    assert!(!p.playing);
    assert_eq!(l.status.millis(false), Some(156080));
    assert_eq!(l.status.rate(), 1.5);
    l.frame(
        json!({"type":"playback_changed","status":"playing"}),
        &mut p,
    );
    assert!(p.playing);
    assert_eq!(l.status.clock.unwrap().2, 1.5);
    l.frame(
        json!({"type":"options_changed","options":{"playback_speed":0.75}}),
        &mut p,
    );
    assert_eq!(l.status.clock.unwrap().2, 0.75);
    assert!(l.status.millis(true).unwrap() >= 156080);
}

#[gpui::test]
fn show_and_episode_menus_play_queue_save_share_and_resume(cx: &mut TestAppContext) {
    let (mut l, commands, jobs) = mock();
    ready(&mut l);
    let (spot, cx) = cx.add_window_view(move |w, cx| {
        let mut p = Player::empty();
        let n = p.catalog.add(show());
        p.catalog.shows.loaded = true;
        let id = l.intern(&mut p, episode());
        p.catalog
            .apply(Target::Detail(n), 0, Batch::default(), vec![id]);
        let mut s = Spot::new(w, cx, p);
        s.live = Some(l);
        s.go(Page::Media(n), cx);
        s
    });
    cx.simulate_resize(size(px(1360.), px(860.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("episode-progress").is_some());
    click(cx, "media-options");
    click(cx, "option-1");
    assert_eq!(
        commands.try_recv().unwrap(),
        soloist::with("add_to_queue", "uri", EPISODE)
    );
    click(cx, "media-options");
    click(cx, "copy-link");
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|i| i.text()))
            .as_deref(),
        Some("https://open.spotify.com/show/0000000000000000000002")
    );
    click(cx, "track-menu-0");
    click(cx, "copy-link");
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|i| i.text()))
            .as_deref(),
        Some("https://open.spotify.com/episode/0000000000000000000001")
    );
    assert!(commands.is_empty());
    click(cx, "track-menu-0");
    click(cx, "option-5");
    assert_eq!(
        commands.try_recv().unwrap(),
        soloist::with("add_to_queue", "uri", EPISODE)
    );
    click(cx, "track-menu-0");
    click(cx, "option-3");
    assert!(
        jobs.try_iter()
            .any(|r| matches!(r, Request::Like(t, true) if t.uri == EPISODE))
    );
    click(cx, "track-menu-0");
    click(cx, "option-0");
    assert_eq!(
        commands.try_recv().unwrap(),
        soloist::with("play", "uri", EPISODE)
    );
    spot.update(cx, |s, cx| {
        s.live.as_mut().unwrap().frame(playing(), &mut s.player);
        s.podcast_update(cx);
        assert_eq!(s.player.position, 25);
        assert_eq!(s.player.track().album_uri, SHOW);
        cx.notify();
    });
    assert_eq!(
        commands.try_recv().unwrap(),
        soloist::with("seek", "position_ms", 25345_u64)
    );
    cx.run_until_parked();
    click(cx, "skip-back");
    let seek = commands.try_recv().unwrap();
    assert_eq!(seek["command"], "seek");
    assert!((10_345..12_345).contains(&seek["position_ms"].as_u64().unwrap()));
}

#[gpui::test]
fn show_filters_and_episode_tabs_leave_playback_alone_until_a_chapter_is_chosen(
    cx: &mut TestAppContext,
) {
    let (mut l, commands, jobs) = mock();
    ready(&mut l);
    let (spot, cx) = cx.add_window_view(move |w, cx| {
        let mut p = Player::empty();
        let n = p.catalog.add(show());
        p.catalog.shows.loaded = true;
        let first = l.intern(&mut p, episode());
        let mut t = episode();
        t.uri = "spotify:episode:0000000000000000000003".into();
        t.release_date = "2026-03-19".into();
        t.episode.as_mut().unwrap().resume_ms = None;
        let second = l.intern(&mut p, t);
        p.catalog
            .apply(Target::Detail(n), 0, Batch::default(), vec![first, second]);
        let mut s = Spot::new(w, cx, p);
        s.live = Some(l);
        s.go(Page::Media(n), cx);
        s
    });
    cx.simulate_resize(size(px(1420.), px(900.)));
    cx.run_until_parked();
    let (first, second) = spot.read_with(cx, |s, _| (s.rows[0], s.rows[1]));
    click(cx, "episode-order");
    click(cx, "option-1");
    spot.read_with(cx, |s, _| assert_eq!(s.rows, [second, first]));
    click(cx, "episode-filter");
    click(cx, "option-1");
    spot.read_with(cx, |s, _| assert_eq!(s.rows, [second]));
    click(cx, "episode-filter");
    click(cx, "option-2");
    spot.read_with(cx, |s, _| assert_eq!(s.rows, [first]));
    click(cx, "episode-card-0");
    spot.read_with(cx, |s, _| assert_eq!(s.page, Page::Episode(first)));
    let serial = jobs
        .try_iter()
        .find_map(|r| match r {
            Request::EpisodeDetails(serial, uri) if uri == EPISODE => Some(serial),
            _ => None,
        })
        .unwrap();
    spot.update(cx, |s, cx| {
        let info = podcast::Details {
            chapters: (0..13)
                .map(|i| podcast::Chapter {
                    start: i * 156_080,
                    end: (i + 1) * 156_080,
                    title: format!("Topic {i}"),
                    image: String::new(),
                })
                .collect(),
            ..Default::default()
        };
        s.reply(Reply::EpisodeDetails(serial, Some(Box::new(info))), cx);
        cx.notify();
    });
    cx.run_until_parked();
    click(cx, "episode-transcript");
    click(cx, "episode-description");
    click(cx, "episode-chapters");
    assert!(commands.is_empty(), "browsing should not activate Soloist");
    click(cx, "episode-chapter-1");
    assert_eq!(
        commands.try_recv().unwrap(),
        soloist::with("play", "uri", EPISODE)
    );
    spot.update(cx, |s, cx| {
        s.live.as_mut().unwrap().frame(playing(), &mut s.player);
        s.podcast_update(cx);
        assert_eq!(s.live.as_ref().unwrap().active_chapter(&s.player), Some(1));
        cx.notify();
    });
    assert_eq!(
        commands.try_recv().unwrap(),
        soloist::with("seek", "position_ms", 156_080_u64)
    );
    assert!(
        commands.is_empty(),
        "the saved position must not override a chapter"
    );
    cx.run_until_parked();
    click(cx, "sleep-timer");
    click(cx, "option-0");
    spot.update(cx, |s, _| {
        let deadline = s.sleep_timer.unwrap().1.unwrap();
        assert!(!s.check_sleep_timer(deadline - std::time::Duration::from_secs(1)));
        assert!(s.check_sleep_timer(deadline));
        assert!(!s.check_sleep_timer(deadline));
    });
    assert_eq!(commands.try_recv().unwrap(), command("pause"));
    assert!(commands.is_empty());
}

#[gpui::test]
fn lazy_show_action_is_bound_to_requested_page_and_cancelled_by_new_playback(
    cx: &mut TestAppContext,
) {
    let (mut l, commands, jobs) = mock();
    ready(&mut l);
    let (spot, cx) = cx.add_window_view(move |w, cx| {
        let mut s = Spot::new(w, cx, Player::empty());
        s.live = Some(l);
        s.page = Page::Home;
        s
    });
    spot.update(cx, |s, cx| {
        let n = s.player.catalog.add(show());
        s.latest_episode(n, Latest::Play);
        assert!(
            matches!(jobs.try_recv(), Ok(Request::Discover(Target::Detail(i), 0, _)) if i == n)
        );
        assert!(commands.is_empty());
        s.reply(
            Reply::Discover(
                Target::Detail(n),
                0,
                Ok(Batch {
                    tracks: vec![episode()],
                    ..Default::default()
                }),
            ),
            cx,
        );
        assert_eq!(
            commands.try_recv().unwrap(),
            soloist::with("play", "uri", EPISODE)
        );
        let other = s.player.catalog.add(Item {
            uri: "spotify:show:0000000000000000000003".into(),
            ..show()
        });
        s.latest_episode(other, Latest::Queue);
        s.skip(true);
        assert_eq!(commands.try_recv().unwrap(), command("skip_next"));
        s.reply(
            Reply::Discover(
                Target::Detail(other),
                0,
                Ok(Batch {
                    tracks: vec![episode()],
                    ..Default::default()
                }),
            ),
            cx,
        );
        assert!(commands.is_empty());
    });
}

#[gpui::test]
fn transcript_tracks_large_seeks_and_never_uses_song_lyrics(cx: &mut TestAppContext) {
    let (mut l, commands, jobs) = mock();
    ready(&mut l);
    let (spot, cx) = cx.add_window_view(move |w, cx| {
        let mut s = Spot::new(w, cx, Player::empty());
        l.frame(playing(), &mut s.player);
        s.player.playing = false;
        s.live = Some(l);
        s.page = Page::Home;
        s.episode_action(s.player.current, Action::Transcript, cx);
        s
    });
    let serial = jobs
        .try_iter()
        .find_map(|job| match job {
            Request::EpisodeDetails(serial, uri) if uri == EPISODE => Some(serial),
            Request::Lyrics(..) => panic!("episodes have their own transcript request"),
            _ => None,
        })
        .unwrap();
    cx.simulate_resize(size(px(1240.), px(820.)));
    spot.update(cx, |s, cx| {
        let words = account::Words {
            lines: (0..2000)
                .map(|i| (i * 3_000, format!("Sentence number {i}")))
                .collect(),
            synced: true,
            colors: None,
            provider: "Spotify".into(),
        };
        s.reply(
            Reply::EpisodeDetails(
                serial,
                Some(Box::new(podcast::Details {
                    words: Some(words),
                    ..Default::default()
                })),
            ),
            cx,
        );
        s.seek_ms(3_001_025);
        assert_eq!(s.live.as_ref().unwrap().current_line(&s.player), Some(1000));
        cx.notify();
    });
    assert_eq!(
        commands.try_recv().unwrap(),
        soloist::with("seek", "position_ms", 3_001_025)
    );
    cx.run_until_parked();
    assert!(cx.debug_bounds("transcript-lines").is_some());
    assert!(cx.debug_bounds("transcript-500").is_none());
    click(cx, "transcript-1001");
    assert_eq!(
        commands.try_recv().unwrap(),
        soloist::with("seek", "position_ms", 3_003_000)
    );
    spot.update(cx, |s, _| {
        assert_eq!(s.live.as_ref().unwrap().current_line(&s.player), Some(1001));
    });
    cx.simulate_resize(size(px(810.), px(550.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("transcript-1001").is_some());
}

#[gpui::test]
fn native_video_follows_one_audio_timeline_and_releases_the_frame_stream(cx: &mut TestAppContext) {
    let (mut l, commands, jobs) = mock();
    ready(&mut l);
    let (root, cx) = cx.add_window_view(move |w, cx| {
        use gpui::AppContext;
        let spot = cx.new(|cx| {
            let mut s = Spot::new(w, cx, Player::empty());
            s.page = Page::Home;
            l.intern(&mut s.player, episode());
            l.frame(playing(), &mut s.player);
            s.player.playing = false;
            s.live = Some(l);
            s.dispatch(Command::Episode(s.player.current, Action::Watch), w, cx);
            s
        });
        crate::ui::PlayerWindow::new(spot, None)
    });
    let spot = root.read_with(cx, |root, _| root.spot.clone());
    let Request::EpisodeDetails(serial, track) = jobs.try_recv().unwrap() else {
        panic!("expected episode lookup")
    };
    assert_eq!(track, EPISODE);
    cx.simulate_resize(size(px(1360.), px(860.)));
    spot.update(cx, |s, cx| {
        let source = video::Source::Native(video::fixture());
        s.reply(
            Reply::EpisodeDetails(
                serial,
                Some(Box::new(podcast::Details {
                    video: source,
                    ..Default::default()
                })),
            ),
            cx,
        );
        assert!(s.live.as_ref().unwrap().watching(s.player.current));
        assert!(
            !s.large,
            "switching to video should keep the visible side panel"
        );
        cx.notify();
    });
    cx.run_until_parked();
    let (frames, mut timeline) = jobs
        .try_iter()
        .find_map(|r| match r {
            Request::PlayVideo(url, frames, timeline) => {
                assert_eq!(url.step_ms, 4000);
                Some((frames, timeline))
            }
            _ => None,
        })
        .expect("GPUI must open a single silent video stream");
    assert!(!timeline.borrow_and_update().playing);
    let side_height = cx.update(|window, _| {
        if window.scale_factor() > 1.5 {
            480
        } else {
            320
        }
    });
    assert_eq!(timeline.borrow().height, side_height);
    assert!(commands.is_empty());
    let picture = || {
        std::sync::Arc::new(gpui::RenderImage::new([image::Frame::new(
            image::RgbaImage::new(16, 9),
        )]))
    };
    frames.try_send(picture()).unwrap();
    cx.run_until_parked();
    assert!(cx.debug_bounds("episode-frame").is_some());
    let poster = spot.read_with(cx, |s, _| {
        let (key, poster) = s.episode_poster.as_ref().unwrap();
        assert_eq!(*key, s.player.current);
        std::sync::Arc::downgrade(poster)
    });
    click(cx, "episode-expand");
    assert!(spot.read_with(cx, |s, _| s.large));
    assert_eq!(timeline.borrow_and_update().height, 720);
    spot.update(cx, |s, _| s.dirty = true);
    frames.try_send(picture()).unwrap();
    cx.run_until_parked();
    assert!(spot.read_with(cx, |s, _| s.dirty));
    spot.update(cx, |s, cx| {
        s.seek_ms(41234);
        s.set_playing(true);
        cx.notify();
    });
    assert_eq!(
        commands.try_recv().unwrap(),
        soloist::with("seek", "position_ms", 41234)
    );
    assert_eq!(commands.try_recv().unwrap(), command("play"));
    assert_eq!(timeline.borrow_and_update().position_ms, 41234);
    spot.update(cx, |s, cx| {
        s.live.as_mut().unwrap().frame(
            json!({"type":"playback_state","status":"playing","position":{"position_ms":41234}}),
            &mut s.player,
        );
        cx.notify();
    });
    cx.run_until_parked();
    assert!(timeline.borrow_and_update().playing);
    spot.update(cx, |s, cx| {
        s.episode_action(s.player.current, Action::Transcript, cx);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("episode-video").is_some());
    assert!(!frames.is_closed());
    // Keep reading with the sidebar closed. The episode page's video button
    // must reopen a visible player on the first click, without restarting audio.
    spot.update(cx, |s, cx| {
        s.now_collapsed = true;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(timeline.has_changed().is_err());
    assert!(frames.is_closed());
    assert!(spot.read_with(cx, |s, _| {
        s.episode_video.is_none() && !s.live.as_ref().unwrap().watching(s.player.current)
    }));
    click(cx, "watch-episode");
    assert!(spot.read_with(cx, |s, _| s.large && s.episode_video.is_some()));
    let (frames, mut timeline) = jobs
        .try_iter()
        .find_map(|r| match r {
            Request::PlayVideo(_, frames, timeline) => Some((frames, timeline)),
            _ => None,
        })
        .expect("one click reopens the timeline");
    assert_eq!(timeline.borrow_and_update().height, 720);
    frames.try_send(picture()).unwrap();
    cx.run_until_parked();
    spot.update(cx, |s, cx| {
        s.episode_action(s.player.current, Action::Watch, cx);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(timeline.has_changed().is_err());
    assert!(commands.is_empty());
    assert!(poster.upgrade().is_some(), "audio mode keeps the still");
    spot.update(cx, |s, cx| {
        s.live.as_mut().unwrap().frame(snapshot(), &mut s.player);
        cx.notify();
    });
    cx.run_until_parked();
    spot.read_with(cx, |s, _| assert!(s.episode_poster.is_none()));
}

#[gpui::test]
fn video_metadata_does_not_open_a_browser_or_switch_episodes_automatically(
    cx: &mut TestAppContext,
) {
    let (mut l, commands, jobs) = mock();
    ready(&mut l);
    let (spot, cx) = cx.add_window_view(move |w, cx| {
        let mut s = Spot::new(w, cx, Player::empty());
        s.page = Page::Home;
        let id = l.intern(&mut s.player, episode());
        s.live = Some(l);
        s.episode_action(id, Action::Watch, cx);
        s
    });
    let Request::EpisodeDetails(serial, _) = jobs.try_recv().unwrap() else {
        panic!()
    };
    spot.update(cx, |s, cx| {
        s.reply(
            Reply::EpisodeDetails(
                serial,
                Some(Box::new(podcast::Details {
                    video: video::Source::Spotify,
                    ..Default::default()
                })),
            ),
            cx,
        );
        assert!(!s.large);
        assert_eq!(s.player.current, 0);
        assert!(matches!(
            s.live.as_ref().unwrap().video_source(1),
            Some(video::Source::Spotify)
        ));
    });
    assert!(cx.opened_url().is_none());
    assert!(commands.is_empty());
    spot.update(cx, |s, cx| {
        s.episode_action(1, Action::Watch, cx);
    });
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://open.spotify.com/embed/episode/0000000000000000000001/video?t=25")
    );
    assert!(commands.is_empty());
    spot.update(cx, |s, cx| {
        s.reply(Reply::LoggedOut, cx);
        assert_eq!(commands.try_recv().unwrap(), command("get_state"));
        assert_eq!(commands.try_recv().unwrap(), command("get_queue"));
        s.reply(
            Reply::EpisodeDetails(
                serial,
                Some(Box::new(podcast::Details {
                    video: video::Source::Spotify,
                    ..Default::default()
                })),
            ),
            cx,
        );
        assert!(s.live.as_ref().unwrap().video_source(1).is_none());
    });
    assert!(commands.is_empty());
}
