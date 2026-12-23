//! Read Spotify's own personalized shelves. Pathfinder is a private contract,
//! so keep its query identifiers and decoders separate from the public API.
//! Protocol reference: github.com/crmne/spotifast, made_for_you.rs and new_releases.rs.
use crate::{
    account::{API, SharedWorker, art, items, string, track, valid},
    catalog::{Batch, Item, Kind, PERIODS, Target},
    metadata::{Worker, plain_text},
    model::Track,
};
use anyhow::{Context, Result, ensure};
use futures_util::{StreamExt, stream};
use librespot_core::{Session, SpotifyUri};
use librespot_metadata::{Artist, Metadata, Playlist};
use reqwest::Client;
use serde_json::{Value, json};
use std::time::Duration;

const SECTIONS: [&str; 2] = [
    "spotify:section:0JQ5DAUnp4wcj0bCb3wh3S",
    "spotify:section:0JQ5DAnM3wGh0gz1MXnu89",
];
fn timezone() -> String {
    std::env::var("TZ")
        .ok()
        .filter(|s| s.contains('/') && !s.starts_with('/'))
        .or_else(|| {
            std::fs::read_link("/etc/localtime")
                .ok()?
                .to_str()?
                .split_once("zoneinfo/")
                .map(|(_, z)| z.into())
        })
        .unwrap_or_else(|| "UTC".into())
}
fn query(n: usize, country: &str, token: &str, offset: usize) -> Value {
    let (name, hash, variables) = if n == 2 {
        (
            "queryWhatsNewFeed",
            "d889c8c936ab192af8ced595427f5ba2acdf63478fdc0a181c8d477f8322630e",
            json!({"offset":offset,"limit":50,"onlyUnPlayedItems":false,"includedContentTypes":["ALBUM"],"includeEpisodeContentRatingsV2":false}),
        )
    } else {
        (
            "homeSection",
            "eb3fba2d388cf4fc4d696b1757a58584e9538a3b515ea742e9cc9465807340be",
            json!({"uri":SECTIONS[n],"country":country,"timeZone":timezone(),"sp_t":token,"sectionItemsLimit":20,"sectionItemsOffset":offset}),
        )
    };
    json!({"operationName":name,"variables":variables,"extensions":{"persistedQuery":{"version":1,"sha256Hash":hash}}})
}

fn item(data: &Value, kind: Kind, subtitle: String, image: String) -> Option<Item> {
    let uri = string(&data["uri"]);
    let prefix = match kind {
        Kind::Radio => "spotify:station:track:",
        Kind::Playlist | Kind::Dj => "spotify:playlist:",
        Kind::Album => "spotify:album:",
        Kind::Artist => "spotify:artist:",
        Kind::Show => "spotify:show:",
    };
    if !valid(uri.strip_prefix(prefix)?) {
        return None;
    }
    let kind = if crate::dj::is_dj(&uri) {
        Kind::Dj
    } else {
        kind
    };
    let name = string(&data["name"]);
    (!name.is_empty()).then_some(Item {
        uri,
        kind,
        name,
        subtitle,
        image,
        art: 0,
    })
}
fn page_next(page: &Value, offset: usize, count: usize) -> Option<usize> {
    let end = offset + count;
    (count > 0
        && (page["next"].is_string()
            || page["totalCount"].as_u64().is_some_and(|t| t > end as u64)))
    .then_some(end)
}
fn parse_shelf(data: &Value, releases: bool, offset: usize) -> Result<Batch> {
    ensure!(data["errors"].is_null() || data["errors"] == json!([]));
    let pages: Vec<_> = if releases {
        vec![&data["data"]["whatsNewFeedItems"]]
    } else {
        items(&data["data"]["homeSections"]["sections"])
            .map(|s| &s["sectionItems"])
            .collect()
    };
    ensure!(!pages.is_empty());
    let mut batch = Batch::default();
    for page in pages {
        let rows = page["items"].as_array().context("missing section items")?;
        batch.next = page_next(page, offset, rows.len());
        let mut rows: Vec<_> = rows.iter().map(|r| &r["content"]["data"]).collect();
        if releases {
            rows.sort_by_key(|r| std::cmp::Reverse(string(&r["date"]["isoString"])));
        }
        for row in rows {
            let card = if releases && row["__typename"] == "Album" {
                let artists = items(&row["artists"]["items"])
                    .filter_map(|a| a["profile"]["name"].as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                item(row, Kind::Album, artists, art(&row["coverArt"]["sources"]))
            } else if !releases && row["__typename"] == "Playlist" {
                let desc = plain_text(row["description"].as_str().unwrap_or_default());
                let by = if desc.is_empty() {
                    string(&row["ownerV2"]["data"]["name"])
                } else {
                    desc
                };
                let image = items(&row["images"]["items"])
                    .map(|i| art(&i["sources"]))
                    .find(|u| !u.is_empty())
                    .unwrap_or_default();
                item(row, Kind::Playlist, by, image)
            } else {
                None
            };
            if let Some(card) = card
                && !batch.items.iter().any(|i| i.uri == card.uri)
            {
                batch.items.push(card)
            }
        }
    }
    Ok(batch)
}
const PROFILE: &str = "spotify:collection:public-profile";
const LIBRARY: &str = "spotify:collection:your-library";
fn parse_library(data: &Value, b: &mut Batch, offset: usize) -> Result<Option<usize>> {
    ensure!(data["errors"].is_null() || data["errors"] == json!([]));
    let library = &data["data"]["me"]["libraryV3"];
    let rows = library["items"].as_array().context("missing library")?;
    for row in rows {
        let wrapper = &row["item"];
        let obj = &wrapper["data"];
        let uri = obj["uri"]
            .as_str()
            .or_else(|| wrapper["_uri"].as_str())
            .unwrap_or_default();
        let card = if wrapper["__typename"] == "LibraryPseudoPlaylistResponseWrapper"
            && (uri == crate::catalog::LIKED_URI
                || uri.ends_with(":collection")
                || uri.ends_with(":collection:tracks"))
        {
            Item {
                uri: crate::catalog::LIKED_URI.into(),
                kind: Kind::Playlist,
                name: "Вподобані треки".into(),
                image: String::new(),
                subtitle: String::new(),
                art: 0,
            }
        } else if wrapper["__typename"] == "PlaylistResponseWrapper"
            && uri.strip_prefix("spotify:playlist:").is_some_and(valid)
        {
            let image = items(&obj["images"]["items"])
                .map(|i| art(&i["sources"]))
                .find(|u| !u.is_empty())
                .unwrap_or_default();
            Item {
                uri: uri.into(),
                kind: if crate::dj::is_dj(uri) {
                    Kind::Dj
                } else {
                    Kind::Playlist
                },
                name: string(&obj["name"]),
                subtitle: string(&obj["ownerV2"]["data"]["name"]),
                image,
                art: 0,
            }
        } else {
            continue;
        };
        if row["pinned"] == true {
            b.pinned.push(card.uri.clone());
        }
        b.items.push(card);
    }
    Ok(page_next(library, offset, rows.len()))
}
// Persisted libraryV3 query from Spotify Web Player (web-player.1d7a6ef7.js).
fn library_query(offset: usize) -> Value {
    json!({"operationName":"libraryV3","variables":{"filters":[],"order":null,"textFilter":null,"features":["LIKED_SONGS","YOUR_EPISODES_V2"],"limit":100,"offset":offset,"flatten":true,"expandedFolders":[],"folderUri":null,"includeFoldersWhenFlattening":true},"extensions":{"persistedQuery":{"version":1,"sha256Hash":"83c39c86ce0bd2f045ba068154ef1bf7a75483951fa1c7f1bf28a77b9540f38c"}}})
}
pub async fn shelf(session: &Session, n: usize, offset: usize, access: &str) -> Result<Batch> {
    ensure!(n <= 2);
    let data = partner(session, &query(n, &session.country(), access, offset)).await?;
    let mut batch = parse_shelf(&data, n == 2, offset)?;
    // Keep DJ reachable on the first screen even on a narrow window.
    if n == 0
        && offset == 0
        && let Some(i) = batch.items.iter().position(|m| m.kind == Kind::Dj)
    {
        batch.items[..=i].rotate_right(1);
    }
    Ok(batch)
}
async fn partner(session: &Session, body: &Value) -> Result<Value> {
    let http = Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()?;
    let token = session.login5().auth_token().await?;
    let client = session.spclient().client_token().await?;
    let data = http
        .post("https://api-partner.spotify.com/pathfinder/v2/query")
        .bearer_auth(&token.access_token)
        .header("client-token", client)
        .json(body)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(data)
}
async fn tracks(session: &Session, uris: Vec<SpotifyUri>) -> Vec<Track> {
    stream::iter(uris)
        .map(|key| async move {
            let t = librespot_metadata::Track::get(session, &key).await.ok()?;
            Some(Track {
                uri: t.id.to_uri().ok()?,
                title: t.name,
                artist: t
                    .artists
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                artists: t
                    .artists
                    .iter()
                    .filter_map(|a| Some((a.id.to_id().ok()?, a.name.clone())))
                    .collect(),
                artist_id: t
                    .artists
                    .first()
                    .and_then(|a| a.id.to_id().ok())
                    .unwrap_or_default(),
                image: t
                    .album
                    .covers
                    .first()
                    .map(|c| format!("https://i.scdn.co/image/{}", c.id))
                    .unwrap_or_default(),
                album_uri: t.album.id.to_uri().unwrap_or_default(),
                album: t.album.name,
                seconds: (t.duration / 1000).max(1) as u32,
                ..Default::default()
            })
        })
        .buffered(6)
        .filter_map(std::future::ready)
        .collect()
        .await
}
fn artist_query(uri: &str, related: bool) -> Value {
    let (name, hash, variables) = if related {
        (
            "queryArtistRelated",
            "3d031d6cb22a2aa7c8d203d49b49df731f58b1e2799cc38d9876d58771aa66f3",
            json!({"uri":uri}),
        )
    } else {
        (
            "queryArtistOverview",
            "4bc52527bb77a5f8bbb9afe491e9aa725698d29ab73bff58d49169ee29800167",
            json!({"uri":uri,"locale":"","includePrerelease":true}),
        )
    };
    json!({"operationName":name,"variables":variables,"extensions":{"persistedQuery":{"version":1,"sha256Hash":hash}}})
}
fn number(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}
fn audience(n: u64) -> String {
    let mut digits = n.to_string();
    for i in (1..digits.len()).rev().skip(2).step_by(3) {
        digits.insert(i, ' ');
    }
    digits
}
fn gallery(visuals: &Value) -> Vec<String> {
    let mut images = Vec::new();
    for item in items(&visuals["gallery"]["items"]) {
        let best = items(&item["sources"])
            .filter_map(|src| {
                let url = src["url"].as_str()?;
                if !crate::assets::spotify_art(&reqwest::Url::parse(url).ok()?) {
                    return None;
                }
                Some((number(&src["width"]).unwrap_or(0), url))
            })
            .max_by_key(|(w, _)| *w);
        if let Some((_, url)) = best
            && !images.iter().any(|u| u == url)
        {
            images.push(url.to_owned());
        }
    }
    images
}
fn artist_info(overview: &Value, related: &Value) -> Batch {
    let a = &overview["data"]["artistUnion"];
    let mut b = Batch {
        world_rank: number(&a["stats"]["worldRank"])
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n > 0),
        gallery: gallery(&a["visuals"]),
        photo: art(&a["visuals"]["avatarImage"]["sources"]),
        banner: art(&a["visuals"]["headerImage"]["sources"]),
        bio: plain_text(
            a["profile"]["biography"]["text"]
                .as_str()
                .unwrap_or_default(),
        ),
        ..Default::default()
    };
    if let Some(n) = number(&a["stats"]["monthlyListeners"]) {
        b.stats = format!("Слухачі за місяць • {}", audience(n));
    }
    for a in items(&related["data"]["artistUnion"]["relatedContent"]["relatedArtists"]["items"]) {
        let uri = string(&a["uri"]);
        let name = string(&a["profile"]["name"]);
        if uri.strip_prefix("spotify:artist:").is_some_and(valid) && !name.is_empty() {
            b.related.push(Item {
                kind: Kind::Artist,
                uri,
                name,
                subtitle: "Виконавець".into(),
                image: art(&a["visuals"]["avatarImage"]["sources"]),
                art: 0,
            });
        }
    }
    b
}
fn station_tracks(
    seed: &str,
    context: &librespot_protocol::context::Context,
) -> Result<Vec<SpotifyUri>> {
    let first = SpotifyUri::from_uri(&format!("spotify:track:{seed}"))?;
    let mut keys = vec![first];
    let mut seen = std::collections::HashSet::from([keys[0].to_uri()?]);
    for row in context.pages.iter().flat_map(|page| &page.tracks) {
        let key = match row.uri.as_deref().filter(|s| !s.is_empty()) {
            Some(s) => SpotifyUri::from_uri(s).ok(),
            None => row
                .gid
                .as_deref()
                .and_then(|bytes| librespot_core::SpotifyId::from_raw(bytes).ok())
                .map(|id| SpotifyUri::Track { id }),
        };
        if let Some(key @ SpotifyUri::Track { .. }) = key
            && seen.insert(key.to_uri()?)
        {
            keys.push(key);
        }
    }
    ensure!(keys.len() > 1, "empty radio");
    Ok(keys)
}

fn public_profile(data: &Value, offset: usize) -> Result<Batch> {
    // The user's saved library can include private playlists. Only display
    // the entries published by Spotify on the public profile.
    ensure!(
        data["public_playlists"].is_array()
            || number(&data["total_public_playlists_count"]) == Some(0)
    );
    let playlists: Vec<_> = items(&data["public_playlists"])
        .filter_map(|p| {
            item(
                p,
                Kind::Playlist,
                string(&p["owner_name"]),
                string(&p["image_url"]),
            )
        })
        .collect();
    let received = items(&data["public_playlists"]).count();
    let end = offset + received;
    let total = number(&data["total_public_playlists_count"]).unwrap_or(end as u64);
    let show = data["show_follows"] != false;
    Ok(Batch {
        next: (received > 0 && (end as u64) < total).then_some(end),
        profile: (offset == 0).then(|| crate::catalog::PublicProfile {
            name: string(&data["name"]),
            photo: string(&data["image_url"]),
            followers: number(&data["followers_count"]).filter(|_| show),
            following: number(&data["following_count"]).filter(|_| show),
            total,
        }),
        items: playlists,
        ..Default::default()
    })
}

pub async fn metadata(session: &Session, uri: &str, offset: usize) -> Result<Batch> {
    if uri == PROFILE {
        let url = crate::account::profile_url(&session.username()).context("profile ID")?;
        let id = url.path().strip_prefix("/user/").context("profile path")?;
        let base = format!("/user-profile-view/v3/profile/{id}");
        let path = if offset == 0 {
            format!("{base}?playlist_limit=50&artist_limit=0&episode_limit=0")
        } else {
            format!("{base}/playlists?offset={offset}&limit=50")
        };
        let body = session
            .spclient()
            .request(&reqwest::Method::GET, &path, None, None)
            .await?;
        return public_profile(&serde_json::from_slice(&body)?, offset);
    }
    if uri == LIBRARY {
        let mut batch = Batch::default();
        let mut next = Some(0);
        while let Some(offset) = next {
            let data = partner(session, &library_query(offset)).await?;
            next = parse_library(&data, &mut batch, offset)?;
        }
        return Ok(batch);
    }
    if let Some(seed) = uri.strip_prefix("spotify:station:track:") {
        ensure!(valid(seed));
        let context = session.spclient().get_context(uri).await?;
        let keys = station_tracks(seed, &context)?;
        let tracks = tracks(session, keys).await;
        ensure!(
            tracks
                .iter()
                .any(|t| crate::account::track_id(&t.uri) != Some(seed))
        );
        let photo = tracks
            .iter()
            .find(|t| crate::account::track_id(&t.uri) == Some(seed))
            .map(|t| t.image.clone())
            .unwrap_or_default();
        return Ok(Batch {
            photo,
            tracks,
            ..Default::default()
        });
    }
    let key = SpotifyUri::from_uri(uri)?;
    let mut b = Batch::default();
    if uri.starts_with("spotify:playlist:") {
        let list = Playlist::get(session, &key).await?;
        let ids: Vec<_> = list.tracks().skip(offset).take(30).cloned().collect();
        let end = offset + ids.len();
        b.next = (end < list.tracks().len()).then_some(end);
        b.tracks = tracks(session, ids).await;
        ensure!(end == offset || !b.tracks.is_empty());
    } else {
        let overview_query = artist_query(uri, false);
        let related_query = artist_query(uri, true);
        let (meta, overview, related) = tokio::join!(
            Artist::get(session, &key),
            partner(session, &overview_query),
            partner(session, &related_query)
        );
        let overview = overview.unwrap_or_default();
        b = artist_info(&overview, &related.unwrap_or_default());
        let keys: Vec<_> =
            items(&overview["data"]["artistUnion"]["discography"]["topTracks"]["items"])
                .filter_map(|row| SpotifyUri::from_uri(row["track"]["uri"].as_str()?).ok())
                .take(10)
                .collect();
        let country = session.country();
        let ranking = meta.as_ref().ok().and_then(|a| {
            a.top_tracks
                .iter()
                .find(|t| t.country == country)
                .or_else(|| a.top_tracks.iter().find(|t| t.country == "ZZ"))
        });
        let keys = if !keys.is_empty() {
            keys
        } else if let Some(top) = ranking {
            top.tracks.iter().take(10).cloned().collect()
        } else {
            vec![]
        };
        b.tracks = tracks(session, keys).await;
        if let Ok(a) = meta {
            for group in a.biographies.iter().flat_map(|bio| &bio.portrait_group) {
                if let Some(image) = group.iter().max_by_key(|image| image.width) {
                    // Different sizes of the same portrait share the last 24 hex digits.
                    let id = image.id.to_string();
                    let suffix = id.get(16..).filter(|s| s.len() == 24).unwrap_or(&id);
                    if !b.gallery.iter().any(|url| url.ends_with(suffix)) {
                        b.gallery.push(format!("https://i.scdn.co/image/{id}"))
                    }
                }
            }
            if b.bio.is_empty()
                && let Some(bio) = a.biographies.first()
            {
                b.bio = plain_text(&bio.text)
            }
            if b.related.is_empty() {
                b.related = a
                    .related
                    .iter()
                    .filter(|a| !a.name.is_empty())
                    .filter_map(|artist| {
                        Some(Item {
                            uri: artist.id.to_uri().ok()?,
                            kind: Kind::Artist,
                            name: artist.name.clone(),
                            subtitle: "Виконавець".into(),
                            image: artist
                                .portraits
                                .first()
                                .map(|p| format!("https://i.scdn.co/image/{}", p.id))
                                .unwrap_or_default(),
                            art: 0,
                        })
                    })
                    .collect();
            }
        }
    }
    Ok(b)
}

pub struct Spotify {
    pub http: Client,
    pub credentials: Option<librespot_core::authentication::Credentials>,
    pub token: String,
    pub worker: SharedWorker,
}
impl Spotify {
    async fn private(&self, section: Option<usize>, uri: &str, offset: usize) -> Result<Batch> {
        let mut slot = self.worker.lock().await;
        let mut w = match slot.take() {
            Some(w) => w,
            None => {
                Worker::start(
                    self.credentials
                        .as_ref()
                        .context("missing streaming grant")?,
                )
                .await?
            }
        };
        let b = w.catalog(section, uri, offset, &self.token).await?;
        *slot = Some(w);
        b.context("Spotify metadata unavailable")
    }
    async fn get(&self, path: &str) -> Result<Value> {
        Ok(self
            .http
            .get(format!("{API}/{path}"))
            .bearer_auth(&self.token)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }
    async fn artist(&self, id: &str, offset: usize) -> Result<Batch> {
        let uri = format!("spotify:artist:{id}");
        // Personal applications accept at most ten releases per artist page.
        let albums = format!(
            "artists/{id}/albums?include_groups=album,single,compilation&limit=10&offset={offset}"
        );
        let mut b = Batch::default();
        let albums = if offset == 0 {
            let profile = format!("artists/{id}");
            let saved = format!("me/library/contains?uris={uri}");
            let (meta, info, follow, albums) = tokio::join!(
                self.private(None, &uri, 0),
                self.get(&profile),
                self.get(&saved),
                self.get(&albums)
            );
            if let Ok(meta) = meta {
                b = meta
            }
            if let Ok(info) = info {
                if b.photo.is_empty() {
                    b.photo = art(&info["images"]);
                }
                if b.stats.is_empty()
                    && let Some(n) = info["followers"]["total"].as_u64()
                {
                    b.stats = format!("Підписники • {}", audience(n))
                }
            }
            if b.tracks.is_empty()
                && let Ok(popular) = self.get(&format!("artists/{id}/top-tracks")).await
            {
                b.tracks = items(&popular["tracks"])
                    .filter_map(track)
                    .take(10)
                    .collect();
            }
            b.follow = follow.ok().and_then(|v| v[0].as_bool());
            albums
        } else {
            self.get(&albums).await
        };
        if let Ok(page) = albums {
            let rows = page["items"].as_array().context("albums")?;
            b.next = page_next(&page, offset, rows.len());
            b.items = rows
                .iter()
                .filter_map(|a| {
                    let kind = match a["album_type"].as_str() {
                        Some("single") => "Сингл",
                        Some("compilation") => "Збірка",
                        _ => "Альбом",
                    };
                    let year = string(&a["release_date"])
                        .chars()
                        .take(4)
                        .collect::<String>();
                    item(
                        a,
                        Kind::Album,
                        format!("{year} • {kind}"),
                        art(&a["images"]),
                    )
                })
                .collect();
        } else if offset > 0 || (b.tracks.is_empty() && b.bio.is_empty()) {
            return Err(albums.unwrap_err());
        }
        Ok(b)
    }
    pub async fn load(&self, target: Target, offset: usize, media: Option<&Item>) -> Result<Batch> {
        let path = match target {
            Target::Profile => return self.private(None, PROFILE, offset).await,
            Target::Library => return self.private(None, LIBRARY, 0).await,
            Target::Shelf(n @ 0..=2) => return self.private(Some(n), "", offset).await,
            Target::Shelf(4) => format!("me/shows?limit=50&offset={offset}"),
            Target::Shelf(5) => {
                format!("me/top/artists?time_range=medium_term&limit=10&offset={offset}")
            }
            Target::Top(n) => format!(
                "me/top/tracks?time_range={}&limit=10&offset={offset}",
                PERIODS[n]
            ),
            Target::Detail(_) => {
                let m = media.context("missing media")?;
                let id = m
                    .uri
                    .rsplit(':')
                    .next()
                    .filter(|s| valid(s))
                    .context("invalid id")?;
                match m.kind {
                    Kind::Artist => return self.artist(id, offset).await,
                    Kind::Dj => anyhow::bail!("DJ is playback only"),
                    Kind::Radio | Kind::Playlist => {
                        return self.private(None, &m.uri, offset).await;
                    }
                    Kind::Album => format!("albums/{id}/tracks?limit=50&offset={offset}"),
                    Kind::Show => format!("shows/{id}/episodes?limit=50&offset={offset}"),
                }
            }
            _ => anyhow::bail!("unknown shelf"),
        };
        let page = self.get(&path).await?;
        let rows = page["items"].as_array().context("items")?;
        let mut b = Batch {
            next: page_next(&page, offset, rows.len()),
            ..Default::default()
        };
        for row in rows {
            match target {
                Target::Shelf(4) => {
                    let show = &row["show"];
                    if let Some(v) = item(
                        show,
                        Kind::Show,
                        string(&show["publisher"]),
                        art(&show["images"]),
                    ) {
                        b.items.push(v)
                    }
                }
                Target::Shelf(5) => {
                    if let Some(v) =
                        item(row, Kind::Artist, "Виконавець".into(), art(&row["images"]))
                    {
                        b.items.push(v)
                    }
                }
                _ => {
                    if let Some(t) = media
                        && t.kind == Kind::Show
                    {
                        let uri = string(&row["uri"]);
                        if uri.strip_prefix("spotify:episode:").is_some_and(valid) {
                            b.tracks.push(Track {
                                uri,
                                title: string(&row["name"]),
                                artist: t.name.clone(),
                                album: string(&row["release_date"]),
                                image: art(&row["images"]),
                                seconds: (row["duration_ms"].as_u64().unwrap_or_default() / 1000)
                                    .max(1) as u32,
                                ..Default::default()
                            });
                        }
                    } else if let Some(mut t) = track(row) {
                        if let Some(m) = media {
                            t.album = m.name.clone();
                            t.album_uri = m.uri.clone();
                            t.image = m.image.clone();
                        }
                        b.tracks.push(t)
                    }
                }
            }
        }
        Ok(b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn profile_only_includes_published_playlists_and_visible_counts() {
        let mut d = json!({
            "name":"Test","followers_count":"0","following_count":12,
            "public_playlists":[{"uri":"spotify:playlist:1111111111111111111111","name":"Published"}],
            "playlists":[{"uri":"spotify:playlist:2222222222222222222222","name":"Private"}]
        });
        let result = public_profile(&d, 0).unwrap();
        assert_eq!(result.items.len(), 1);
        assert_eq!(result.items[0].name, "Published");
        let info = result.profile.unwrap();
        assert_eq!(
            (info.followers, info.following, info.total),
            (Some(0), Some(12), 1)
        );
        d["total_public_playlists_count"] = json!(2);
        let mut catalog = crate::catalog::Catalog::default();
        catalog.apply(Target::Profile, 0, public_profile(&d, 0).unwrap(), vec![]);
        assert_eq!(catalog.profile.next, Some(1));
        d["public_playlists"][0]["uri"] = json!("spotify:playlist:3333333333333333333333");
        catalog.apply(Target::Profile, 1, public_profile(&d, 1).unwrap(), vec![]);
        assert_eq!(catalog.profile.ids.len(), 2);
        assert!(catalog.profile.next.is_none());
        assert_eq!(catalog.profile_info.unwrap().name, "Test");
        d["total_public_playlists_count"] = json!(0);
        d["show_follows"] = json!(false);
        d["public_playlists"] = json!([]);
        let info = public_profile(&d, 0).unwrap().profile.unwrap();
        assert_eq!(
            (info.followers, info.following, info.total),
            (None, None, 0)
        );
        assert!(public_profile(&json!({}), 0).is_err());
    }
    #[test]
    fn radio_uses_context_order_and_only_one_seed() {
        use librespot_protocol::{
            context::Context, context_page::ContextPage, context_track::ContextTrack,
        };
        let seed = "6rqhFgbbKwnb9MLmUQDhG6";
        let other = "spotify:track:0U0ldCRmgCqhVvD6ksG63j";
        let row = |uri: &str| ContextTrack {
            uri: Some(uri.into()),
            ..Default::default()
        };
        let mut context = Context::default();
        assert!(station_tracks(seed, &context).is_err());
        context.pages.push(ContextPage {
            tracks: vec![
                row("invalid"),
                row("spotify:artist:0TnOYISbd1XYRBk9myaseg"),
                row(other),
            ],
            ..Default::default()
        });
        context.pages.push(ContextPage {
            tracks: vec![
                row(&format!("spotify:track:{seed}")),
                row(other),
                ContextTrack {
                    gid: Some(vec![0; 16]),
                    ..Default::default()
                },
            ],
            ..Default::default()
        });
        let keys = station_tracks(seed, &context).unwrap();
        assert_eq!(keys.len(), 3);
        assert_eq!(keys[0].to_uri().unwrap(), format!("spotify:track:{seed}"));
        assert_eq!(keys[1].to_uri().unwrap(), other);
        assert_eq!(
            keys[2].to_uri().unwrap(),
            "spotify:track:0000000000000000000000"
        );
    }
    #[test]
    fn spotify_sections_preserve_order_and_skip_unsupported_items() {
        let a = json!({"content":{"data":{"__typename":"Playlist","uri":"spotify:playlist:1111111111111111111111","name":"First","description":"With <a>Artists</a>","images":{"items":[{"sources":[{"url":"https://i.scdn.co/image/cover"}]}]}}}});
        let b = json!({"content":{"data":{"__typename":"Playlist","uri":"spotify:playlist:2222222222222222222222","name":"Second"}}});
        let dj = json!({"content":{"data":{"__typename":"Playlist","uri":"spotify:playlist:37i9dQZF1EYkqdzj48dyYq","name":"DJ"}}});
        let data = json!({"data":{"homeSections":{"sections":[{"sectionItems":{"totalCount":25,"items":[a,dj,{},b,a]}}]}}});
        let result = parse_shelf(&data, false, 0).unwrap();
        assert_eq!(result.next, Some(5));
        assert_eq!(result.items.len(), 3);
        assert_eq!(result.items[1].kind, Kind::Dj);
        assert_eq!(result.items[0].subtitle, "With Artists");
        assert_eq!(result.items[0].image, "https://i.scdn.co/image/cover");
        assert_eq!(result.items[2].name, "Second");
        assert_ne!(
            query(0, "UA", "test", 0)["variables"]["uri"],
            query(1, "UA", "test", 0)["variables"]["uri"]
        );
        assert_eq!(
            query(1, "UA", "test", 20)["variables"]["sectionItemsOffset"],
            20
        );
        assert!(parse_shelf(&json!({"errors":[{}]}), false, 0).is_err());
    }
    #[test]
    fn account_pins_are_ordered_and_do_not_renumber_playlist_pages() {
        use crate::{
            catalog::{Catalog, LIKED_URI},
            model::{Page, Player},
        };
        let mut lists = Player::demo().prefs.playlists;
        lists.truncate(3);
        for (i, p) in lists.iter_mut().enumerate() {
            p.uri = format!("spotify:playlist:{i:022}");
        }
        let song_list = |i: usize, pinned: bool| json!({"pinned":pinned,"item":{"__typename":"PlaylistResponseWrapper","data":{"name":"Set","uri":lists[i].uri}}});
        let data = json!({"data":{"me":{"libraryV3":{"items":[song_list(2,true),{"pinned":true,"item":{"__typename":"LibraryPseudoPlaylistResponseWrapper","data":{"uri":LIKED_URI}}},song_list(0,false),song_list(2,true),song_list(1,true),{"pinned":true,"item":{"__typename":"AlbumResponseWrapper"}}]}}}});
        let mut c = Catalog::default();
        let mut batch = Batch::default();
        parse_library(&data, &mut batch, 0).unwrap();
        c.apply(Target::Library, 0, batch, vec![]);
        assert_eq!(
            c.library(&lists),
            [
                (Page::List(2), true),
                (Page::Liked, true),
                (Page::List(1), true),
                (Page::List(0), false)
            ]
        );
        assert!(matches!(c.library(&lists[..1])[0], (Page::Media(_), true)));
        c.apply(Target::Library, 0, Batch::default(), vec![]);
        assert_eq!(c.library(&lists)[0], (Page::Liked, false));
        assert!(parse_library(&json!({"errors":[]}), &mut Batch::default(), 0).is_err());
    }
    #[test]
    fn artist_rank_and_gallery_choose_one_source_per_photo() {
        let mut data = json!({"data":{"artistUnion":{"stats":{"monthlyListeners":120480176,"worldRank":"4"},"visuals":{"gallery":{"items":[
            {"sources":[{"url":"https://i.scdn.co/image/small","width":160},{"url":"https://i.scdn.co/image/large","width":640}]},
            {"sources":[{"url":"https://i.scdn.co/image/large"}]},
            {"sources":[{"url":"https://example.com/image"}]},
            {"sources":[{"url":"https://i.scdn.co/image/two"}]}]}}}}});
        let batch = artist_info(&data, &Value::Null);
        assert_eq!(batch.world_rank, Some(4));
        assert!(batch.stats.ends_with("120 480 176"));
        assert_eq!(
            batch.gallery,
            [
                "https://i.scdn.co/image/large",
                "https://i.scdn.co/image/two"
            ]
        );
        for v in [Value::Null, json!(0), json!(-1), json!("invalid")] {
            data["data"]["artistUnion"]["stats"]["worldRank"] = v;
            assert_eq!(artist_info(&data, &Value::Null).world_rank, None);
        }
    }

    #[test]
    fn whats_new_and_artist_overview() {
        let album = json!({"content":{"data":{"__typename":"Album","uri":"spotify:album:1111111111111111111111","name":"First","date":{"isoString":"2025-02-01"},"artists":{"items":[{"profile":{"name":"A"}}]}}}});
        let mut latest = album.clone();
        let data = &mut latest["content"]["data"];
        data["uri"] = json!("spotify:album:2222222222222222222222");
        data["date"]["isoString"] = json!("2026-01-01");
        let body = json!({"data":{"whatsNewFeedItems":{"items":[album,latest,latest]}}});
        let result = parse_shelf(&body, true, 0).unwrap();
        assert_eq!(result.items.len(), 2);
        assert!(result.items[0].uri.ends_with("2222"));
        assert_eq!(result.items[1].subtitle, "A");
        let overview = json!({"data":{"artistUnion":{"stats":{"monthlyListeners":"852"},"profile":{"biography":{"text":"A &amp; B"}}}}});
        let related = json!({"data":{"artistUnion":{"relatedContent":{"relatedArtists":{"items":[{"uri":"spotify:artist:3333333333333333333333","profile":{"name":"B"}}]}}}}});
        let info = artist_info(&overview, &related);
        assert_eq!(info.bio, "A & B");
        assert!(info.stats.ends_with("852"));
        assert_eq!(info.related[0].name, "B");
    }
}

#[test]
fn personal_mixes_are_merged_across_library_pages() {
    use crate::{catalog::Catalog, model::Page};
    let mut b = Batch::default();
    let mix = json!({"item":{"__typename":"PlaylistResponseWrapper","data":{
        "uri":"spotify:playlist:37i9dQZF1DXcBWIGoYBM5M","name":"Mix",
        "ownerV2":{"data":{"name":"Spotify"}}}}});
    let page = |rows: Value| json!({"data":{"me":{"libraryV3":{"totalCount":3,"items":rows}}}});
    let offset = parse_library(
        &page(json!([{"item":{"__typename":"AlbumResponseWrapper"}}])),
        &mut b,
        0,
    )
    .unwrap()
    .unwrap();
    assert_eq!(library_query(offset)["variables"]["offset"], 1);
    assert_eq!(
        parse_library(&page(json!([mix, mix])), &mut b, offset).unwrap(),
        None
    );
    let mut c = Catalog::default();
    c.apply(Target::Library, 0, b, vec![]);
    assert_eq!(
        c.library(&[]),
        [(Page::Liked, false), (Page::Media(0), false)]
    );
    assert_eq!(c.entries[0].item.subtitle, "Spotify");
}
