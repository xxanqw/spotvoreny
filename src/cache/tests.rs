use super::*;
use serde_json::json;
use std::os::unix::fs::PermissionsExt;

const ID: &str = "0123456789abcdefghijkL";
const T: u64 = 10_000_000;

#[test]
fn recent_searches_restore_per_account_and_clear_independently() {
    use crate::search::Recent;
    let dir = tempfile::tempdir().unwrap();
    let entries = [
        Recent::Query("Музика".into()),
        Recent::Track(Track {
            uri: format!("spotify:track:{ID}"),
            title: "Song".into(),
            ..Default::default()
        }),
        Recent::Media(Item {
            uri: format!("spotify:artist:{ID}"),
            kind: Kind::Artist,
            name: "Artist".into(),
            image: String::new(),
            subtitle: String::new(),
            art: 0,
        }),
        Recent::Track(Track::default()),
    ];
    open(&dir, "one").store.save_searches(&entries).unwrap();
    assert!(open(&dir, "two").store.searches().is_empty());
    let store = open(&dir, "one").store;
    assert!(matches!(store.searches().as_slice(),
        [Recent::Query(q), Recent::Track(t), Recent::Media(m)] if q == "Музика" && t.title == "Song" && m.name == "Artist"));
    store.save_searches(&[]).unwrap();
    assert!(open(&dir, "one").store.searches().is_empty());
}
fn open(dir: &tempfile::TempDir, user: &str) -> Cache {
    Cache {
        store: Store::at(Some(dir.path().into()), user),
        ..Default::default()
    }
}
fn song(i: usize) -> Value {
    json!({"track":{"uri":format!("spotify:track:{i:022}"),"name":format!("Song {i}")}})
}

#[test]
fn podcast_library_cache_keeps_shows_and_episodes_separate_per_account() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir, "one").store;
    let mut catalog = crate::catalog::Catalog::default();
    let n = catalog.episode_collection();
    let saved = &catalog.entries[n].item;
    let show = Item {
        uri: format!("spotify:show:{ID}"),
        name: "Publisher's show".into(),
        ..saved.clone()
    };
    let episode = Track {
        uri: format!("spotify:episode:{ID}"),
        title: "Test episode".into(),
        episode: Some(Box::new(crate::podcast::Episode {
            resume_ms: Some(23_300),
            ..Default::default()
        })),
        ..Track::with_duration_ms(95_000)
    };
    let key = |target, item| Store::catalog_key(target, 0, item).unwrap().0;
    assert_eq!(key(Target::Detail(n), Some(saved)), SAVED_EPISODES);
    assert_eq!(key(Target::SavedShows, None), SAVED_SHOWS);
    assert_ne!(key(Target::Detail(n), Some(&show)), SAVED_EPISODES);
    for k in [SAVED_SHOWS, SAVED_EPISODES, SAVED_LIBRARY] {
        store.save_home(k, &Batch::default());
    }
    for _ in 0..2 {
        store.saved_episode(episode.clone(), true);
        store.saved_item(&show, true);
    }
    let read = |key| {
        open(&dir, "one")
            .store
            .page(key, LIBRARY_TTL, |_| {})
            .unwrap()
    };
    let shows = read(SAVED_SHOWS);
    assert_eq!(shows.items.len(), 1);
    assert_eq!(shows.items[0].uri, show.uri);
    assert!(shows.library_added.contains_key(&show.uri));
    let episodes = read(SAVED_EPISODES);
    assert_eq!(episodes.tracks.len(), 1);
    assert_eq!(
        episodes.tracks[0].episode.as_ref().unwrap().resume_ms,
        Some(23_300)
    );
    assert!(read(SAVED_LIBRARY).items.is_empty());
    assert!(
        open(&dir, "two")
            .store
            .page(SAVED_EPISODES, LIBRARY_TTL, |_| {})
            .is_none()
    );
    store.saved_episode(episode, false);
    store.saved_item(&show, false);
    assert!(read(SAVED_EPISODES).tracks.is_empty());
    assert!(read(SAVED_SHOWS).items.is_empty());
    assert!(read(SAVED_SHOWS).library_added.is_empty());
}

#[test]
fn recent_cache_only_loads_the_first_page_and_restores_its_cursor() {
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = flume::unbounded();
    let mut db = open(&dir, "me");
    let c = Collection::Recent;
    assert_eq!(db.begin(&c, T, &tx, false), Plan::Fetch);
    let page = json!({
        "items": (0..50).map(song).collect::<Vec<_>>(),
        "cursors": {"before": "1735689600000", "after": "1735689700000"},
        "next": "https://api.spotify.com/v1/me/player/recently-played?before=1735689600000"
    });
    assert_eq!(db.page(&c, 0, &page, T, &tx).unwrap(), None);
    let mut reopened = open(&dir, "me");
    assert_eq!(reopened.begin(&c, T + 1, &tx, false), Plan::Ready);
    for _ in 0..2 {
        assert!(matches!(rx.try_recv(), Ok(Reply::Recent {
            before: None, next: Some(1735689600000), tracks
        }) if tracks.len() == 50));
    }
    assert_eq!(reopened.begin(&c, T + 121, &tx, false), Plan::Fetch);
    assert!(matches!(
        rx.try_recv(),
        Ok(Reply::Recent { next: None, .. })
    ));
    assert!(rx.is_empty());
}

#[test]
fn recent_history_preserves_replays_and_stops_at_repeated_or_empty_pages() {
    let before = 1_735_689_600_000;
    let mut plays = [song(1), song(1), song(1)];
    plays[0]["played_at"] = json!("2025-01-01T00:00:00.000Z");
    plays[1]["played_at"] = json!("2024-12-31T23:59:59.000Z");
    plays[2]["played_at"] = json!("2024-12-31T23:59:58.000Z");
    let mut data = json!({
        "items": plays,
        "next": "https://api.spotify.com/v1/me/player/recently-played?before=1735689598000"
    });
    let (tracks, next) = recent_page(&data, Some(before)).unwrap();
    assert_eq!(next, Some(before - 2000));
    assert_eq!(tracks.len(), 2);
    assert_eq!(tracks[0].uri, tracks[1].uri);
    let (tracks, next) = recent_page(&data, next).unwrap();
    assert!(tracks.is_empty() && next.is_none());
    data["items"] = json!([]);
    assert!(recent_page(&data, Some(before)).unwrap().1.is_none());
}

fn page(total: usize, offset: usize, added: usize) -> Value {
    let end = total.min(offset + 50);
    let rows = (offset..end)
        .map(|i| song(if i < added { 10000 + i } else { i - added }))
        .collect::<Vec<_>>();
    json!({"items":rows,"total":total,"next":(end<total).then_some("next")})
}
fn load(
    cache: &mut Cache,
    time: u64,
    c: Collection,
    total: usize,
    added: usize,
) -> (usize, Vec<Track>) {
    let (tx, rx) = flume::unbounded();
    let mut calls = 0;
    let mut tracks = vec![];
    if cache.begin(&c, time, &tx, false) == Plan::Fetch {
        let mut next = Some(0);
        while let Some(offset) = next {
            calls += 1;
            next = cache
                .page(&c, offset, &page(total, offset, added), time, &tx)
                .unwrap();
        }
    }
    let mut complete = false;
    for msg in rx.try_iter() {
        let Reply::Tracks(_, offset, rows, _, done) = msg else {
            panic!()
        };
        if offset == 0 {
            tracks.clear()
        }
        tracks.extend(rows);
        complete = done;
    }
    assert!(complete);
    (calls, tracks)
}
#[test]
fn liked_restart_incremental_sync_and_reconciliation() {
    let dir = tempfile::tempdir().unwrap();
    let run = |age, added| {
        load(
            &mut open(&dir, "me"),
            T + age,
            Collection::Liked,
            452 + added,
            added,
        )
    };
    assert_eq!(run(0, 0).0, 10);
    let (calls, songs) = run(60, 0);
    assert_eq!((calls, songs.len()), (0, 452));
    assert_eq!(run(LIBRARY_TTL, 0).0, 1);
    let (calls, songs) = run(2 * LIBRARY_TTL, 2);
    assert_eq!((calls, songs.len()), (1, 454));
    assert_eq!(songs[1].title, "Song 10001");
    assert_eq!(songs[2].title, "Song 0");
    assert_eq!(songs[453].title, "Song 451");
    assert_eq!(run(FULL_SYNC, 2).0, 10);
    assert_eq!(run(FULL_SYNC + LIBRARY_TTL, 0).0, 10);
}

#[test]
fn interrupted_and_inconsistent_loads_never_replace_a_complete_cache() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = open(&dir, "me");
    let (tx, _rx) = flume::unbounded();
    let c = Collection::Liked;
    assert_eq!(db.begin(&c, T, &tx, false), Plan::Fetch);
    db.page(&c, 0, &page(100, 0, 0), T, &tx).unwrap();
    assert_eq!(db.begin(&c, T, &tx, false), Plan::Ready);
    assert!(db.store.read::<Saved>(&c.key()).is_none());
    db.cancel(&c);
    assert_eq!(load(&mut db, T, c.clone(), 100, 0).0, 2);
    assert_eq!(db.begin(&c, T + LIBRARY_TTL, &tx, false), Plan::Fetch);
    let mut changed = page(100, 0, 0);
    changed["items"][3] = song(900);
    assert_eq!(
        db.page(&c, 0, &changed, T + LIBRARY_TTL, &tx).unwrap(),
        Some(50)
    );
    assert!(
        db.page(&c, 50, &page(99, 50, 0), T + LIBRARY_TTL, &tx)
            .is_err()
    );
    let saved = db.store.read::<Saved>(&c.key()).unwrap();
    assert_eq!(saved.tracks.len(), 100);
    assert_eq!(saved.tracks[3].title, "Song 3");
}
#[test]
fn playlists_reuse_snapshots_across_restarts_and_refresh_on_change() {
    let dir = tempfile::tempdir().unwrap();
    let (tx, _rx) = flume::unbounded();
    let list = Collection::List(ID.into());
    let library = |time, revision| {
        let mut db = open(&dir, "me");
        assert_eq!(
            db.begin(&Collection::Library, time, &tx, false),
            Plan::Fetch
        );
        db.page(
            &Collection::Library,
            0,
            &json!({"items":[{"id":ID,"name":"Music","snapshot_id":revision}]}),
            time,
            &tx,
        )
        .unwrap();
        db
    };
    let mut db = library(T, "a");
    assert_eq!(load(&mut db, T, list.clone(), 75, 0).0, 2);
    let uri = format!("spotify:track:{:022}", 73);
    assert_eq!(db.contains_track(ID, &uri, T), Some(true));
    assert_eq!(db.contains_track(ID, "missing", T), Some(false));
    assert_eq!(db.contains_track(ID, &uri, T + LIBRARY_TTL), None);
    let mut db = open(&dir, "me");
    assert_eq!(
        db.begin(&Collection::Library, T + 1, &tx, false),
        Plan::Ready
    );
    assert_eq!(load(&mut db, T + 1, list.clone(), 75, 0).0, 0);
    let mut db = library(T + 86400, "a");
    assert_eq!(load(&mut db, T + 86400, list.clone(), 75, 0).0, 0);
    assert_eq!(
        db.begin(&list, T + 86400 + LIBRARY_TTL, &tx, false),
        Plan::CheckRevision
    );
    assert!(db.check_revision(&list, "a", T + 86400 + LIBRARY_TTL));
    let mut expired = library(T + FULL_SYNC, "a");
    assert_eq!(expired.begin(&list, T + FULL_SYNC, &tx, false), Plan::Fetch);
    let mut db = library(T + 2 * 86400, "b");
    assert_eq!(db.contains_track(ID, &uri, T + 2 * 86400), None);
    assert_eq!(load(&mut db, T + 2 * 86400, list.clone(), 74, 0).0, 2);
    db.change_list(Some(ID));
    assert_eq!(db.begin(&list, T + 2 * 86400, &tx, false), Plan::Fetch);
}
#[test]
fn cache_is_private_scoped_and_recovers_from_corruption() {
    let dir = tempfile::tempdir().unwrap();
    let db = open(&dir, "../me");
    db.store.save_home("pins", &Batch::default());
    assert!(db.store.page("pins", 60, |_| {}).is_some());
    let other = open(&dir, "other");
    assert!(other.store.page("pins", 60, |_| {}).is_none());
    let path = db.store.0.as_ref().unwrap();
    assert!(path.starts_with(dir.path()));
    assert_eq!(
        fs::metadata(path).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        fs::metadata(path.join("pins"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    fs::write(path.join("pins"), b"{").unwrap();
    assert!(db.store.page("pins", 60, |_| {}).is_none());
    other.store.save_home("pins", &Batch::default());
    db.store.clear();
    assert!(!path.exists());
    assert!(other.store.page("pins", 60, |_| {}).is_some());
}

#[test]
fn confirmed_likes_patch_the_saved_list_without_pagination() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = open(&dir, "me");
    let c = Collection::Liked;
    load(&mut db, T, c.clone(), 110, 0);
    db.like(track(&song(99)).unwrap(), false);
    db.like(track(&song(800)).unwrap(), true);
    let (calls, songs) = load(&mut open(&dir, "me"), T + 1, c, 110, 0);
    assert_eq!((calls, songs.len()), (0, 110));
    assert_eq!(songs[0].title, "Song 800");
    assert!(!songs.iter().any(|t| t.title == "Song 99"));
}

#[test]
fn manual_reload_keeps_the_old_list_until_all_pages_arrive() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = open(&dir, "me");
    let c = Collection::Liked;
    load(&mut db, T, c.clone(), 100, 0);
    let (tx, rx) = flume::unbounded();
    assert_eq!(db.begin(&c, T + 1, &tx, true), Plan::Fetch);
    db.page(&c, 0, &page(100, 0, 0), T + 1, &tx).unwrap();
    assert!(rx.is_empty());
    let mut tail = page(100, 50, 0);
    tail["items"][40] = song(500);
    db.page(&c, 50, &tail, T + 1, &tx).unwrap();
    let Reply::Tracks(_, 0, items, _, true) = rx.try_recv().unwrap() else {
        panic!()
    };
    assert_eq!(items.len(), 100);
    assert_eq!(items[90].title, "Song 500");
}

#[test]
fn saved_mix_is_persisted_without_changing_other_pins_or_cache_age() {
    let dir = tempfile::tempdir().unwrap();
    let db = open(&dir, "me");
    let mix = crate::Item {
        uri: format!("spotify:playlist:{ID}"),
        kind: crate::Kind::Playlist,
        name: "Mix".into(),
        image: String::new(),
        subtitle: "Spotify".into(),
        art: 0,
    };
    let batch = Batch {
        pinned: vec![crate::catalog::LIKED_URI.into(), mix.uri.clone()],
        items: vec![mix.clone()],
        ..Default::default()
    };
    db.store.write(SAVED_LIBRARY, &(T, batch)).unwrap();
    db.store.saved_item(&mix, false);
    let (at, b): (u64, Batch) = db.store.read(SAVED_LIBRARY).unwrap();
    assert_eq!(at, T);
    assert_eq!(b.pinned, [crate::catalog::LIKED_URI]);
    assert!(b.items.is_empty());
    db.store.saved_item(&mix, true);
    db.store.saved_item(&mix, true);
    let (_, b): (u64, Batch) = open(&dir, "me").store.read(SAVED_LIBRARY).unwrap();
    assert_eq!(b.items.len(), 1);
    assert_eq!(b.items[0].uri, mix.uri);
}

#[test]
fn saving_an_ep_updates_both_album_sources_and_preserves_format() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir, "me").store;
    let album = Item {
        uri: format!("spotify:album:{ID}"),
        kind: Kind::Album,
        name: "One".into(),
        subtitle: "Artist".into(),
        image: String::new(),
        art: 0,
    };
    let (key, _) = Store::catalog_key(Target::Detail(7), 0, Some(&album)).unwrap();
    let mut detail = Batch::default();
    detail.releases.insert(
        album.uri.clone(),
        crate::release::Release {
            format: crate::release::Format::Ep,
            ..Default::default()
        },
    );
    store.save_home(&key, &detail);
    for key in [SAVED_LIBRARY, SAVED_ALBUMS] {
        store.write(key, &(T, Batch::default())).unwrap();
    }
    for on in [true, true, false] {
        store.saved_item(&album, on);
        for key in [SAVED_LIBRARY, SAVED_ALBUMS] {
            let (at, batch): (u64, Batch) = store.read(key).unwrap();
            assert_eq!(at, T);
            assert_eq!(batch.items.len(), usize::from(on));
            assert_eq!(batch.releases.contains_key(&album.uri), on);
            if on {
                assert_eq!(batch.items[0].subtitle, "Artist");
                assert_eq!(
                    batch.releases[&album.uri].format,
                    crate::release::Format::Ep
                );
            }
        }
    }
}

#[test]
fn artist_follows_update_both_caches() {
    let dir = tempfile::tempdir().unwrap();
    let db = open(&dir, "me");
    let artist = Item {
        uri: format!("spotify:artist:{ID}"),
        kind: Kind::Artist,
        name: "Artist".into(),
        subtitle: "".into(),
        image: "".into(),
        art: 0,
    };
    for key in [SAVED_LIBRARY, FOLLOWED_ARTISTS] {
        db.store.write(key, &(T, Batch::default())).unwrap();
    }
    for on in [true, true, false] {
        db.store.saved_item(&artist, on);
        for key in [SAVED_LIBRARY, FOLLOWED_ARTISTS] {
            let (time, b): (u64, Batch) = db.store.read(key).unwrap();
            assert_eq!(time, T);
            assert_eq!(b.items.len(), usize::from(on));
        }
    }
}

#[test]
fn card_cache_is_scoped_to_account_and_recording_and_expires() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir, "me").store;
    let uri = format!("spotify:track:{ID}");
    let card = Card {
        id: ID.into(),
        name: "Artist".into(),
        verified: true,
        bio: "Details".into(),
        credits: vec![("Singer".into(), "Vocal".into())],
        ..Default::default()
    };
    store.save_card(&uri, &Card::default());
    assert!(store.card(&uri).is_none());
    store.save_card(&uri, &card);
    let cached = store.card(&uri).unwrap();
    assert!(cached.verified);
    assert_eq!(cached.credits, card.credits);
    assert!(store.card("spotify:track:1111111111111111111111").is_none());
    assert!(open(&dir, "someone else").store.card(&uri).is_none());
    store
        .write(&format!("card-v2-{ID}"), &(now() - 31 * MINUTE, card))
        .unwrap();
    assert!(store.card(&uri).is_none());
}

#[test]
fn preview_expired_first_page_only_while_recent() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir, "me").store;
    let batch = Batch {
        stats: "cached".into(),
        ..Default::default()
    };
    for (age, hit, preview) in [(0, true, false), (3600, false, true), (86400, false, false)] {
        store.write("page", &(now() - age, &batch)).unwrap();
        let mut shown = None;
        let result = store.page("page", 1800, |b| shown = Some(b.stats));
        assert_eq!(result.is_some(), hit);
        assert_eq!(shown.as_deref(), preview.then_some("cached"));
    }
}

#[test]
fn playlist_details_are_scoped_by_account_and_extension() {
    use crate::mix::{Data, Part};
    let temp = tempfile::tempdir().unwrap();
    let first = open(&temp, "one").store;
    let uri = format!("spotify:track:{ID}");
    first.save_mix(Part::Waveform, &uri, &Data::Waveform(vec![[5, 9, 10]]));
    assert!(
        matches!(open(&temp,"one").store.mix(Part::Waveform,&uri),Some(Data::Waveform(v)) if v==[[5,9,10]])
    );
    assert!(first.mix(Part::Attributes, &uri).is_none());
    assert!(open(&temp, "two").store.mix(Part::Waveform, &uri).is_none());
}

#[test]
fn playlist_author_cache_preserves_duplicates_and_skips_unavailable_items() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = open(&dir, "me");
    let (tx, rx) = flume::unbounded();
    let list = Collection::List(ID.into());
    let mut first = song(1);
    first["added_by"] = json!({"id":"first"});
    first["added_at"] = json!("2025-01-03T22:00:00Z");
    let mut last =
        json!({"item":first["track"],"added_by":{"id":"last"},"added_at":"2025-01-05T16:00:00Z"});
    last["added_by"]["display_name"] = json!("Last");
    let page =
        json!({"items":[first,{"track":null,"added_by":{"id":"missing"}}],"total":3,"next":"next"});
    assert_eq!(db.begin(&list, T, &tx, false), Plan::Fetch);
    assert_eq!(db.page(&list, 0, &page, T, &tx).unwrap(), Some(2));
    let Reply::Tracks(_, 0, items, credits, false) = rx.try_recv().unwrap() else {
        panic!()
    };
    assert_eq!(items.len(), 1);
    assert_eq!(credits.len(), 1);
    assert_eq!(credits[0].people[0].user.id, "first");
    db.page(&list, 2, &json!({"items":[last],"total":3}), T, &tx)
        .unwrap();
    let Reply::Tracks(_, 2, items, credits, true) = rx.try_recv().unwrap() else {
        panic!()
    };
    assert_eq!(items.len(), 1);
    assert_eq!(credits.len(), 1);
    assert_eq!(credits[0].people[0].user.name, "Last");
    let mut warm = open(&dir, "me");
    assert_eq!(warm.begin(&list, T + 1, &tx, false), Plan::Ready);
    let Reply::Tracks(_, 0, items, credits, true) = rx.try_recv().unwrap() else {
        panic!()
    };
    assert_eq!(items[0].uri, items[1].uri);
    assert_eq!(credits[0].date, "2025-01-03");
    assert_eq!(credits[1].date, "2025-01-05");
    assert_eq!(credits[0].people[0].user.id, "first");
    assert_eq!(credits[1].people[0].user.id, "last");
    // Upgrading from a matching pre-attribution snapshot still fetches authors.
    let mut saved: Saved = warm.store.read(&list.key()).unwrap();
    saved.credits.clear();
    saved.revision = Some("same".into());
    warm.versions.insert(ID.into(), "same".into());
    warm.versions_at = T;
    warm.store.write(&list.key(), &saved).unwrap();
    assert_eq!(warm.begin(&list, T + 2, &tx, false), Plan::Fetch);
    assert!(matches!(rx.try_recv(),Ok(Reply::Tracks(_,0,tracks,_,true)) if tracks.len()==2));
}
