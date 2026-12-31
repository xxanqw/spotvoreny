use super::*;
use crate::{Command, Item, Kind, Sort, tr};

#[test]
fn partial_updates_keep_availability_until_spotify_changes_it() {
    let (mut live, _, _) = mock();
    let mut p = Player::empty();
    for (flag, blocked) in [(Some(false), true), (None, true), (Some(true), false)] {
        let t = account::track(&json!({"uri":URI,"name":"Song","is_playable":flag})).unwrap();
        let id = live.intern(&mut p, t);
        assert_eq!(p.tracks[id].unavailable(), blocked);
    }
}

#[gpui::test]
fn unavailable_rows_keep_their_position_but_cannot_play_or_queue(cx: &mut TestAppContext) {
    let (mut live, commands, jobs) = mock();
    live.profile = "Test".into();
    live.status.logged_in = true;
    live.status.active = true;
    let (spot, cx) = cx.add_window_view(move |w, cx| {
        let mut p = Player::empty();
        let n = p.catalog.add(Item {
            kind: Kind::Album,
            uri: "spotify:album:2KSCZ4B1q3YqOKMBKsjA0a".into(),
            name: "Album".into(),
            subtitle: String::new(),
            image: String::new(),
            art: 0,
        });
        for (i, title) in ["Toolbox", "Dental Floss", "Arson"].into_iter().enumerate() {
            let t = account::track(&json!({
                "uri":format!("spotify:track:{i:022}"), "name":title, "is_playable":i != 1
            }))
            .unwrap();
            let id = live.intern(&mut p, t);
            p.catalog.entries[n].data.ids.push(id);
        }
        p.catalog.entries[n].data.loaded = true;
        p.prefs.settings.disable_now_playing = true;
        let mut s = Spot::new(w, cx, p);
        s.page = Page::Media(n);
        s.live = Some(live);
        s
    });
    cx.simulate_resize(size(px(1400.), px(900.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("unavailable-2").is_some());
    assert!(cx.debug_bounds("track-number-1").is_some());
    assert!(cx.debug_bounds("row-play-1").is_none());
    let row = cx.debug_bounds("track-2").unwrap();
    cx.simulate_click(row.center(), Modifiers::default());
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    spot.read_with(cx, |s, _| {
        assert_eq!(s.rows, [1, 2, 3]);
        assert_eq!(s.notice.as_ref().unwrap().0, tr::track_unavailable());
    });
    let run = |cmd, cx: &mut VisualTestContext| {
        cx.update(|w, cx| spot.update(cx, |s, cx| s.dispatch(cmd, w, cx)));
        cx.run_until_parked();
    };
    run(Command::QueueAdd(2), cx);
    run(Command::PlaySingle(2), cx);
    spot.update(cx, |s, _| s.player.upcoming = [1, 2, 3].into());
    run(Command::QueueJump(1), cx);
    assert!(commands.is_empty() && jobs.is_empty());
    run(Command::Choose(2), cx);
    let Request::Play(_, _, body) = jobs.try_recv().unwrap() else {
        panic!()
    };
    assert_eq!(body["offset"]["uri"], format!("spotify:track:{:022}", 2));
    run(Command::Sort(Sort::Title), cx);
    run(Command::Start, cx);
    let Request::Play(_, _, body) = jobs.try_recv().unwrap() else {
        panic!()
    };
    assert_eq!(
        body["uris"],
        json!([
            format!("spotify:track:{:022}", 2),
            format!("spotify:track:{:022}", 0)
        ])
    );
    spot.update(cx, |s, _| s.player.tracks[1].playable = Some(false));
    run(Command::PlayFrom(Page::Media(0), None), cx);
    let Request::Play(_, _, body) = jobs.try_recv().unwrap() else {
        panic!()
    };
    assert_eq!(body["offset"]["uri"], format!("spotify:track:{:022}", 2));
    spot.update(cx, |s, _| s.player.tracks[3].playable = Some(false));
    run(Command::PlayFrom(Page::Media(0), None), cx);
    assert!(commands.is_empty() && jobs.is_empty());
}
