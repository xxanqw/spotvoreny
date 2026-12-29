use super::*;
use crate::{Command, Item, Kind, LibraryFilter, Target, catalog::Batch};

const SHOW: &str = "spotify:show:1234567890123456789012";
const EPISODE: &str = "spotify:episode:1234567890123456789012";

#[gpui::test]
fn saved_podcasts_survive_song_refresh_and_stay_scoped_to_the_account(cx: &mut TestAppContext) {
    let (live, _commands, jobs) = mock();
    let (spot, cx) = cx.add_window_view(move |w, cx| {
        let mut s = Spot::new(w, cx, Player::empty());
        s.live = Some(live);
        s.page = Page::Library;
        s.reply(Reply::Profile(identity(), true), cx);
        s
    });
    let requests: Vec<_> = jobs.try_iter().collect();
    assert!(
        requests
            .iter()
            .any(|r| matches!(r, Request::Discover(Target::SavedShows, 0, None)))
    );
    let episodes = spot.read_with(cx, |s, _| s.player.catalog.episodes.unwrap());
    assert!(requests.iter().any(|r| matches!(r,
        Request::Discover(Target::Detail(n), 0, Some(item))
        if *n == episodes && item.uri == crate::catalog::EPISODES_URI)));
    let (show, episode, song) = spot.update(cx, |s, cx| {
        let mut shows = Batch::default();
        shows.items.push(Item {
            kind: Kind::Show,
            uri: SHOW.into(),
            name: "News".into(),
            image: String::new(),
            subtitle: "Publisher".into(),
            art: 0,
        });
        shows.library_added.insert(SHOW.into(), 1234);
        s.reply(Reply::Discover(Target::SavedShows, 0, Ok(shows)), cx);
        let show = s.player.catalog.shows.ids[0];
        let saved = Batch {
            tracks: vec![Track {
                uri: EPISODE.into(),
                title: "Interview".into(),
                episode: Some(Default::default()),
                ..Track::with_duration_ms(50_000)
            }],
            ..Default::default()
        };
        s.reply(Reply::Discover(Target::Detail(episodes), 0, Ok(saved)), cx);
        // libraryV3 can arrive last. It must not replace the independently loaded shows.
        s.reply(
            Reply::Discover(Target::Library, 0, Ok(Batch::default())),
            cx,
        );
        let track = Track {
            uri: URI.into(),
            title: "Song".into(),
            ..Track::with_duration_ms(60_000)
        };
        s.reply(
            Reply::Tracks(account::Collection::Liked, 0, vec![track], vec![], false),
            cx,
        );
        s.refresh(cx);
        let c = &s.player.catalog;
        let episode = c.saved_episodes()[0];
        let song = s.player.prefs.liked[0];
        assert_ne!(episode, song);
        assert!(s.likes.contains(&episode) && s.likes.contains(&song));
        assert_eq!(s.player.playlist_saved(episodes), None);
        assert_eq!(s.player.playlist_saved(show), Some(true));
        assert_eq!(c.library_added[SHOW], 1234);
        let podcasts: Vec<_> = c
            .library(&[])
            .into_iter()
            .filter(|(p, _)| LibraryFilter::Podcasts.matches(*p, c))
            .collect();
        assert_eq!(
            podcasts,
            [(Page::Media(episodes), false), (Page::Media(show), false)]
        );
        (show, episode, song)
    });

    cx.update(|w, cx| {
        spot.update(cx, |s, cx| {
            s.dispatch(Command::Like(episode), w, cx);
            s.dispatch(Command::SaveItem(show), w, cx);
        });
    });
    let requests: Vec<_> = jobs.try_iter().collect();
    assert!(
        requests
            .iter()
            .any(|r| matches!(r, Request::Like(t, false) if t.uri == EPISODE))
    );
    assert!(
        requests.iter().any(
            |r| matches!(r, Request::SaveItem(n, item, false) if *n == show && item.uri == SHOW)
        )
    );
    spot.update(cx, |s, cx| {
        s.reply(Reply::Liked(EPISODE.into(), false), cx);
        s.reply(Reply::SavedItem(show, SHOW.into(), Some(false)), cx);
        s.refresh(cx);
        assert_eq!(s.player.playlist_saved(show), Some(false));
        assert!(s.player.catalog.saved_episodes().is_empty());
        assert_eq!(s.player.prefs.liked, [song]);
        assert!(!s.likes.contains(&episode) && s.likes.contains(&song));
        s.reply(Reply::Liked(EPISODE.into(), true), cx);
        s.reply(Reply::Liked(EPISODE.into(), true), cx);
        s.refresh(cx);
        assert_eq!(s.player.catalog.saved_episodes(), [episode]);
        let mut other = identity();
        other.id = "other".into();
        s.reply(Reply::Profile(other, false), cx);
        s.refresh(cx);
        assert!(s.player.catalog.saved_episodes().is_empty());
        assert!(s.player.catalog.shows.ids.is_empty());
        assert!(s.likes.is_empty());
    });
}
