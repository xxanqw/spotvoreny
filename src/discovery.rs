//! Read Spotify's own personalized shelves. Pathfinder is a private contract,
//! so keep its query identifiers and decoders separate from the public API.
//! Protocol reference: github.com/crmne/spotifast, made_for_you.rs and new_releases.rs.
use crate::i18n as tr;
use crate::{
    account::{API, art, items, string, track, valid},
    catalog::{ArtistProfile, Batch, Item, Kind, ListenerCity, Target},
    metadata::{CatalogClient, plain_text},
    model::Track,
    release::{Format, Group, Release},
};
use anyhow::{Context, Result, ensure};
use futures_util::{StreamExt, stream};
use librespot_core::{Session, SpotifyUri};
use librespot_metadata::{Artist, Metadata, Playlist};
use librespot_protocol::{
    extended_metadata::{
        BatchedEntityRequest, BatchedExtensionResponse, EntityRequest, ExtensionQuery,
    },
    extension_kind::ExtensionKind,
};
use reqwest::Client;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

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
fn section_query(id: crate::catalog::SectionId, offset: usize) -> Value {
    // homeSection can return its first page again for a non-zero offset.
    // browseSection accepts the same URI and honors the continuation.
    if offset > 0 {
        return crate::browse::section_query(id, offset);
    }
    json!({
        "operationName":"homeSection",
        "variables":{
            "uri":id.uri(), "homeEndUserIntegration":"INTEGRATION_DESKTOP",
            "timeZone":timezone(), "sp_t":"", "sectionItemsLimit":20, "sectionItemsOffset":0,
            "includeHomeChapterVideoCards":false, "includeEpisodeContentRatingsV2":false
        },
        "extensions":{"persistedQuery":{"version":1,
            "sha256Hash":"5fb7da7a03ee2776c0670856609cb85a189a3cecc36cc160b91cde79063b9cf1"}}
    })
}

pub(crate) fn item(data: &Value, kind: Kind, subtitle: String, image: String) -> Option<Item> {
    item_with_uri(data, data["uri"].as_str()?, kind, subtitle, image)
}
fn item_with_uri(
    data: &Value,
    uri: &str,
    kind: Kind,
    subtitle: String,
    image: String,
) -> Option<Item> {
    let prefix = match kind {
        Kind::Radio => "spotify:station:track:",
        Kind::Playlist | Kind::Dj => "spotify:playlist:",
        Kind::Album => "spotify:album:",
        Kind::Artist => "spotify:artist:",
        Kind::Show => "spotify:show:",
        Kind::Audiobook => "spotify:audiobook:",
        Kind::Profile => return None, // User IDs are not 22-character media IDs.
    };
    if !valid(uri.strip_prefix(prefix)?) {
        return None;
    }
    let kind = if crate::dj::is_dj(uri) {
        Kind::Dj
    } else {
        kind
    };
    let name = string(&data["name"]);
    (!name.is_empty()).then_some(Item {
        uri: uri.into(),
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
#[derive(Clone, Copy)]
enum PodcastLibrary {
    Shows,
    Episodes,
}

fn saved_podcast_page(
    page: &Value,
    offset: usize,
    collection: PodcastLibrary,
    batch: &mut Batch,
) -> Result<Option<usize>> {
    let rows = page["items"].as_array().context("podcast library")?;
    for row in rows {
        match collection {
            PodcastLibrary::Shows => {
                let show = &row["show"];
                if let Some(card) = item(
                    show,
                    Kind::Show,
                    string(&show["publisher"]),
                    art(&show["images"]),
                ) {
                    library_added(row, &card.uri, batch);
                    batch.items.push(card);
                }
            }
            PodcastLibrary::Episodes => {
                batch.tracks.extend(crate::podcast::episode(row, None));
            }
        }
    }
    Ok(page_next(page, offset, rows.len()))
}
fn playlist_card(obj: &Value, uri: &str) -> Option<Item> {
    let image = items(&obj["images"]["items"])
        .map(|v| art(&v["sources"]))
        .find(|v| !v.is_empty())
        .unwrap_or_default();
    let description = plain_text(obj["description"].as_str().unwrap_or_default());
    let by = if description.is_empty() {
        string(&obj["ownerV2"]["data"]["name"])
    } else {
        description
    };
    item_with_uri(obj, uri, Kind::Playlist, by, image)
}
fn parse_shelf(data: &Value, offset: usize) -> Result<Batch> {
    if offset > 0 {
        return crate::browse::parse_section(data, offset);
    }
    ensure!(data["errors"].is_null() || data["errors"] == json!([]));
    let page = &data["data"]["homeSections"]["sections"][0]["sectionItems"];
    crate::browse::section_items(page, offset)
}
pub const PLAYLIST_ITEMS: &str = "playlist-items:";
// The first page of a Home section uses a different operation from Browse.
const BROWSE_SECTION: &str = "browse-section:";
const ALBUM_COUNTS: &str = "album-counts:";
const ARTIST_FACTS: &str = "artist-facts:";
const HOME: &str = "spotify:collection:home-feed";
const PROFILE: &str = "spotify:collection:public-profile";
pub const PROFILE_SEARCH: &str = "profile-search:";
const LIBRARY: &str = "spotify:collection:your-library";
fn saved_release(obj: &Value, uri: &str, b: &mut Batch) -> Option<Item> {
    let name = string(&obj["name"]);
    if name.is_empty() || !valid(uri.strip_prefix("spotify:album:")?) {
        return None;
    }
    let release = Release::from_web(obj);
    let subtitle = release
        .artists
        .iter()
        .map(|(_, name)| name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let mut image = art(&obj["coverArt"]["sources"]);
    if image.is_empty() {
        image = art(&obj["images"]);
    }
    if ["album_type", "albumType", "type"]
        .iter()
        .any(|key| obj[*key].is_string())
    {
        b.releases.insert(uri.into(), release);
    }
    Some(Item {
        uri: uri.into(),
        kind: Kind::Album,
        name,
        subtitle,
        image,
        art: 0,
    })
}

fn followed_artist(obj: &Value, uri: &str) -> Option<Item> {
    let name = obj["profile"]["name"]
        .as_str()
        .or_else(|| obj["name"].as_str())?;
    if name.is_empty() || !valid(uri.strip_prefix("spotify:artist:")?) {
        return None;
    }
    let mut image = art(&obj["visuals"]["avatarImage"]["sources"]);
    if image.is_empty() {
        image = art(&obj["images"]);
    }
    Some(Item {
        uri: uri.into(),
        kind: Kind::Artist,
        name: name.into(),
        subtitle: Kind::Artist.title().into(),
        image,
        art: 0,
    })
}

fn library_added(row: &Value, uri: &str, batch: &mut Batch) {
    let added = &row["addedAt"];
    let timestamp = added["isoString"]
        .as_str()
        .or_else(|| added.as_str())
        .or_else(|| row["added_at"].as_str())
        .and_then(|s| librespot_core::date::Date::from_iso8601(s).ok())
        .map(|date| date.as_timestamp_ms())
        .or_else(|| added["timestamp"].as_i64());
    if let Some(ms) = timestamp.filter(|&ms| ms > 0) {
        batch.library_added.insert(uri.to_owned(), ms);
    }
}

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
                name: tr::liked_songs().into(),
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
        } else if let Some(album) = saved_release(obj, uri, b) {
            album
        } else if let Some(artist) = followed_artist(obj, uri) {
            artist
        } else {
            continue;
        };
        if row["pinned"] == true {
            b.pinned.push(card.uri.clone());
        }
        library_added(row, &card.uri, b);
        b.items.push(card);
    }
    Ok(page_next(library, offset, rows.len()))
}
// Persisted libraryV3 query from Spotify Web Player (web-player.1d7a6ef7.js).
fn library_query(offset: usize) -> Value {
    json!({"operationName":"libraryV3","variables":{"filters":[],"order":null,"textFilter":null,"features":["LIKED_SONGS","YOUR_EPISODES_V2"],"limit":100,"offset":offset,"flatten":true,"expandedFolders":[],"folderUri":null,"includeFoldersWhenFlattening":true},"extensions":{"persistedQuery":{"version":1,"sha256Hash":"83c39c86ce0bd2f045ba068154ef1bf7a75483951fa1c7f1bf28a77b9540f38c"}}})
}
async fn partner(session: &Session, body: &Value) -> Result<Value> {
    static HTTP: tokio::sync::OnceCell<Client> = tokio::sync::OnceCell::const_new();
    let http = HTTP
        .get_or_try_init(|| async {
            Client::builder()
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(10))
                .build()
        })
        .await?;
    let token = session.login5().auth_token().await?;
    let client = session.spclient().client_token().await?;
    let data = http
        .post("https://api-partner.spotify.com/pathfinder/v2/query")
        .bearer_auth(&token.access_token)
        .header("client-token", client)
        .header(
            reqwest::header::ACCEPT_LANGUAGE,
            crate::i18n::current().locale(),
        )
        .json(body)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(data)
}
fn track_row(t: librespot_metadata::Track) -> Option<Track> {
    // Missing files alone are inconclusive. An empty country allowlist
    // with no alternate recording is how TRACK_V4 reports a withdrawn song.
    let restricted = t.files.is_empty()
        && t.alternatives.is_empty()
        && t.restrictions
            .iter()
            .any(|r| r.countries_allowed.as_ref().is_some_and(Vec::is_empty));
    Some(Track {
        uri: t.id.to_uri().ok()?,
        title: t.name,
        explicit: Some(t.is_explicit),
        playable: restricted.then_some(false),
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
        thumbnail: t
            .album
            .covers
            .iter()
            .filter(|c| c.width >= 64)
            .min_by_key(|c| c.width)
            .map(|c| format!("https://i.scdn.co/image/{}", c.id))
            .unwrap_or_default(),
        album_uri: t.album.id.to_uri().unwrap_or_default(),
        album: t.album.name,
        ..Track::with_duration_ms(t.duration.max(0) as u64)
    })
}

fn track_request(keys: &[String]) -> BatchedEntityRequest {
    BatchedEntityRequest {
        entity_request: keys
            .iter()
            .map(|uri| EntityRequest {
                entity_uri: uri.clone(),
                query: vec![ExtensionQuery {
                    extension_kind: ExtensionKind::TRACK_V4.into(),
                    ..Default::default()
                }],
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

fn unpack_tracks(response: BatchedExtensionResponse) -> HashMap<String, Track> {
    use protobuf::Message;
    response
        .extended_metadata
        .into_iter()
        .flat_map(|group| group.extension_data)
        .filter_map(|row| {
            let bytes = row.extension_data.into_option()?.value;
            let msg = librespot_protocol::metadata::Track::parse_from_bytes(&bytes).ok()?;
            let track = track_row(librespot_metadata::Track::try_from(&msg).ok()?)?;
            let uri = if row.entity_uri.is_empty() {
                track.uri.clone()
            } else {
                row.entity_uri
            };
            Some((uri, track))
        })
        .collect()
}

// The response may be reordered or partial. Deduplicate only the network
// requests, keeping every occurrence in the original playlist.
async fn load_tracks<F, Fut, T>(
    uris: Vec<SpotifyUri>,
    mut map: impl FnMut(usize, Track) -> T,
    fetch: F,
) -> Vec<T>
where
    F: Fn(Vec<String>) -> Fut,
    Fut: Future<Output = HashMap<String, Track>>,
{
    let order: Vec<_> = uris
        .into_iter()
        .enumerate()
        .filter_map(|(i, uri)| Some((i, uri.to_uri().ok()?)))
        .filter(|(_, uri)| crate::account::track_id(uri).is_some())
        .collect();
    let mut seen = HashSet::new();
    let unique: Vec<_> = order
        .iter()
        .map(|(_, uri)| uri)
        .filter(|uri| seen.insert(*uri))
        .cloned()
        .collect();
    let mut by_uri = HashMap::new();
    let jobs: Vec<_> = unique.chunks(30).map(|keys| fetch(keys.to_vec())).collect();
    let mut chunks = stream::iter(jobs).buffer_unordered(3);
    while let Some(rows) = chunks.next().await {
        by_uri.extend(rows);
    }
    order
        .iter()
        .filter_map(|(i, uri)| Some(map(*i, by_uri.get(uri)?.clone())))
        .collect()
}

pub(crate) async fn tracks(session: &Session, uris: Vec<SpotifyUri>) -> Vec<Track> {
    map_tracks(session, uris, |_, track| track).await
}

pub(crate) async fn map_tracks<T>(
    session: &Session,
    uris: Vec<SpotifyUri>,
    map: impl FnMut(usize, Track) -> T,
) -> Vec<T> {
    load_tracks(uris, map, |keys| async move {
        let response = session
            .spclient()
            .get_extended_metadata(track_request(&keys))
            .await;
        let mut rows = match response {
            Ok(data) => {
                let limited = data.extended_metadata.iter().any(|group| {
                    group.header.provider_error_status == 429
                        || group
                            .extension_data
                            .iter()
                            .any(|row| row.header.status_code == 429)
                });
                let rows = unpack_tracks(data);
                if limited {
                    return rows;
                }
                rows
            }
            Err(err) if err.kind == librespot_core::error::ErrorKind::InvalidArgument => {
                HashMap::new()
            }
            // In particular, never turn rate limiting into a burst of retries.
            Err(_) => return HashMap::new(),
        };
        let missing: Vec<_> = keys
            .into_iter()
            .filter(|uri| !rows.contains_key(uri))
            .collect();
        let fallback = stream::iter(missing)
            .map(|uri| async move {
                let key = SpotifyUri::from_uri(&uri).ok()?;
                let t = librespot_metadata::Track::get(session, &key).await.ok()?;
                Some((uri, track_row(t)?))
            })
            .buffer_unordered(4)
            .filter_map(std::future::ready)
            .collect::<Vec<_>>()
            .await;
        rows.extend(fallback);
        rows
    })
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
            json!({"uri":uri,"locale":tr::current().locale(),"includePrerelease":true}),
        )
    };
    json!({"operationName":name,"variables":variables,"extensions":{"persistedQuery":{"version":1,"sha256Hash":hash}}})
}
fn number(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}
// Spotify Web Player getAlbum returns counts for a whole page at once.
fn album_query(uri: &str, offset: usize) -> Value {
    json!({"operationName":"getAlbum",
        "variables":{"uri":uri,"locale":tr::current().locale(),"offset":offset,"limit":50},
        "extensions":{"persistedQuery":{"version":1,"sha256Hash":"0b6ce3511e1b02e4a40fa95440f992acbe85080eb308af9194322d708fc1914f"}}
    })
}

fn play_counts(rows: &Value) -> HashMap<String, u64> {
    items(rows)
        .filter_map(|row| {
            let t = &row["track"];
            let uri = t["uri"].as_str()?;
            crate::account::track_id(uri)?;
            Some((uri.to_owned(), number(&t["playcount"])?))
        })
        .collect()
}

fn playability(rows: &Value) -> HashMap<String, bool> {
    items(rows)
        .filter_map(|row| {
            let t = &row["track"];
            let uri = t["uri"].as_str()?;
            crate::account::track_id(uri)?;
            Some((uri.to_owned(), t["playability"]["playable"].as_bool()?))
        })
        .collect()
}

fn apply_playability(tracks: &mut [Track], flags: &HashMap<String, bool>) {
    // Page order can differ, especially when Spotify relinks a recording.
    for t in tracks {
        if let Some(&playable) = flags.get(&t.uri) {
            t.playable = Some(playable && !t.unavailable());
        }
    }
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
pub async fn panel_artist(session: &Session, card: &mut crate::account::Card) -> Result<()> {
    let uri = format!("spotify:artist:{}", card.id);
    let overview = partner(session, &artist_query(&uri, false)).await?;
    let artist = &overview["data"]["artistUnion"];
    let profile = &artist["profile"];
    let details = artist_summary(artist);
    card.verified = details.verified_artist.as_deref() == Some(uri.as_str());
    if let Some(name) = profile["name"].as_str() {
        card.name = name.to_owned();
    }
    card.stats = details.stats;
    card.bio = details.bio;
    card.banner = details.banner;
    card.photo = details.photo;
    Ok(())
}

fn artist_link(link: &Value) -> Option<(String, String)> {
    let url = reqwest::Url::parse(link["url"].as_str()?).ok()?;
    if url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let host = url.host_str()?;
    let title = match host.strip_prefix("www.").unwrap_or(host) {
        "instagram.com" => "Instagram",
        "facebook.com" => "Facebook",
        "twitter.com" | "x.com" => "X",
        "youtube.com" => "YouTube",
        "tiktok.com" => "TikTok",
        "wikipedia.org" => "Wikipedia",
        h if h.ends_with(".wikipedia.org") => "Wikipedia",
        _ => return None,
    };
    Some((title.into(), url.into()))
}

fn artist_profile(a: &Value) -> Option<Box<ArtistProfile>> {
    let stats = &a["stats"];
    let mut profile = ArtistProfile {
        followers: number(&stats["followers"]),
        listeners: number(&stats["monthlyListeners"]),
        links: items(&a["profile"]["externalLinks"]["items"])
            .filter_map(artist_link)
            .collect(),
        ..Default::default()
    };
    for row in items(&stats["topCities"]["items"]) {
        let city = row["city"].as_str().unwrap_or_default().trim();
        let country = row["country"].as_str().unwrap_or_default().trim();
        if city.is_empty() {
            continue;
        }
        let Some(listeners) = number(&row["numberOfListeners"]) else {
            continue;
        };
        let name = if country.is_empty() {
            city.to_owned()
        } else {
            format!("{city}, {country}")
        };
        if !profile.cities.iter().any(|c| c.name == name) {
            profile.cities.push(ListenerCity { name, listeners });
        }
        if profile.cities.len() == 5 {
            break;
        }
    }
    if profile.listeners.is_none()
        && profile.followers.is_none()
        && profile.cities.is_empty()
        && profile.links.is_empty()
    {
        return None;
    }
    Some(Box::new(profile))
}

fn artist_summary(a: &Value) -> Batch {
    let mut b = Batch {
        // Keep the flag bound to the identity Spotify actually returned.
        verified_artist: a["uri"]
            .as_str()
            .filter(|uri| {
                uri.strip_prefix("spotify:artist:").is_some_and(valid)
                    && a["profile"]["verified"].as_bool() == Some(true)
            })
            .map(str::to_owned),
        world_rank: number(&a["stats"]["worldRank"])
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n > 0),
        artist_profile: artist_profile(a),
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
    if let Some(n) = b.artist_profile.as_ref().and_then(|p| p.listeners) {
        b.stats = tr::listeners(tr::grouped(n));
    }
    b
}

fn artist_info(overview: &Value, related: &Value) -> Batch {
    let a = &overview["data"]["artistUnion"];
    let mut b = artist_summary(a);
    b.plays = play_counts(&a["discography"]["topTracks"]["items"]);
    let content = &a["relatedContent"];
    let mut seen = HashSet::new();
    for row in items(&content["appearsOn"]["items"]) {
        for release in items(&row["releases"]["items"]) {
            if let Some(uri) = release["uri"].as_str()
                && !seen.contains(uri)
                && let Some(card) = saved_release(release, uri, &mut b)
            {
                seen.insert(uri);
                b.appears_on.push(card);
            }
        }
    }
    let full = &related["data"]["artistUnion"]["relatedContent"];
    for artist in
        items(&full["relatedArtists"]["items"]).chain(items(&content["relatedArtists"]["items"]))
    {
        if let Some(uri) = artist["uri"].as_str()
            && let Some(card) = followed_artist(artist, uri)
            && seen.insert(uri)
        {
            b.related.push(card);
        }
    }
    for row in items(&content["discoveredOnV2"]["items"]) {
        let playlist = &row["data"];
        if let Some(uri) = playlist["uri"].as_str()
            && let Some(card) = playlist_card(playlist, uri)
            && seen.insert(uri)
        {
            b.discovered_on.push(card);
        }
    }
    b
}
// Spotify's SMART_SHUFFLE metadata extension carries eligibility only.
// Resolve the playlist's personalized station for actual track candidates.
pub(crate) async fn playlist_recommendations(session: &Session, uri: &str) -> Result<Batch> {
    let id = uri
        .strip_prefix("spotify:playlist:")
        .filter(|id| valid(id))
        .context("invalid playlist")?;
    let ctx = session
        .spclient()
        .get_context(&format!("spotify:station:playlist:{id}"))
        .await?;
    let keys = station_keys(&ctx).take(50).collect();
    Ok(Batch {
        tracks: tracks(session, keys).await,
        ..Default::default()
    })
}

fn station_keys(
    context: &librespot_protocol::context::Context,
) -> impl Iterator<Item = SpotifyUri> + '_ {
    context
        .pages
        .iter()
        .flat_map(|page| &page.tracks)
        .filter_map(|row| match row.uri.as_deref().filter(|s| !s.is_empty()) {
            Some(s) => SpotifyUri::from_uri(s).ok(),
            None => row
                .gid
                .as_deref()
                .and_then(|bytes| librespot_core::SpotifyId::from_raw(bytes).ok())
                .map(|id| SpotifyUri::Track { id }),
        })
        .filter(|key| matches!(key, SpotifyUri::Track { .. }))
}

fn station_tracks(
    seed: &str,
    context: &librespot_protocol::context::Context,
) -> Result<Vec<SpotifyUri>> {
    let first = SpotifyUri::from_uri(&format!("spotify:track:{seed}"))?;
    let mut keys = vec![first];
    let mut seen = std::collections::HashSet::from([keys[0].to_uri()?]);
    for key in station_keys(context) {
        if seen.insert(key.to_uri()?) {
            keys.push(key);
        }
    }
    ensure!(keys.len() > 1, "empty radio");
    Ok(keys)
}

fn profile_query(term: &str, offset: usize) -> Value {
    // Spotify Web Player, xpui-routes-search.57c7d794.js
    json!({
        "operationName": "searchUsers",
        "variables": {
            "searchTerm": term, "limit": 10, "offset": offset,
            "includeAudiobooks": true, "includeAuthors": true, "includePreReleases": true,
            "includeAlbumPreReleases": true, "includeEpisodeContentRatingsV2": false
        },
        "extensions": {"persistedQuery": {"version": 1,
            "sha256Hash": "8f358dd82e62f61dd4ceaa9f8cd0889e644c9b707f1b724fbfb356a757cb7e5a"
        }}
    })
}

pub fn profile_item(id: &str, name: &str, image: String) -> Option<Item> {
    if !crate::account::valid_user(id) {
        return None;
    }
    let name = name.trim();
    Some(Item {
        kind: Kind::Profile,
        uri: format!("spotify:user:{id}"),
        name: if name.is_empty() { id } else { name }.into(),
        image,
        subtitle: String::new(),
        art: 0,
    })
}

fn profile_results(data: &Value, offset: usize) -> Result<Batch> {
    let page = &data["data"]["searchV2"]["users"];
    let rows = page["items"]
        .as_array()
        .context("missing profile results")?;
    let items = rows
        .iter()
        .filter_map(|row| {
            let user = &row["data"];
            let id = match user["uri"].as_str().or_else(|| row["_uri"].as_str()) {
                Some(uri) => uri.strip_prefix("spotify:user:")?,
                None => user["username"].as_str().or_else(|| user["id"].as_str())?,
            };
            let image = crate::account::profile_image(&user["avatar"]["sources"]);
            let name = ["displayName", "name", "username"]
                .into_iter()
                .find_map(|key| user[key].as_str().filter(|s| !s.trim().is_empty()))?;
            profile_item(id, name, image)
        })
        .collect();
    Ok(Batch {
        items,
        next: crate::browse::section_next(page, offset),
        ..Default::default()
    })
}

fn public_profile(data: &Value, offset: usize) -> Result<Batch> {
    // The user's saved library can include private playlists. Only display
    // the entries published by Spotify on the public profile.
    // Empty profiles can omit both the repeated field and the zero count.
    let empty_profile = offset == 0
        && data["public_playlists"].is_null()
        && data["total_public_playlists_count"].is_null()
        && data["uri"]
            .as_str()
            .and_then(crate::share::parts)
            .is_some_and(|(kind, _)| kind == "user");
    ensure!(
        data["public_playlists"].is_array()
            || number(&data["total_public_playlists_count"]) == Some(0)
            || empty_profile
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

pub(crate) fn home_item(row: &Value, batch: &mut Batch) -> Option<Item> {
    let wrapper = &row["content"];
    let obj = &wrapper["data"];
    let uri = obj["uri"].as_str().or_else(|| wrapper["_uri"].as_str())?;
    if uri.starts_with("spotify:playlist:") {
        playlist_card(obj, uri)
    } else if uri.starts_with("spotify:artist:") {
        followed_artist(obj, uri)
    } else if uri.starts_with("spotify:album:") {
        saved_release(obj, uri, batch)
    } else if uri.starts_with("spotify:show:") || uri.starts_with("spotify:audiobook:") {
        let book = uri.starts_with("spotify:audiobook:");
        item_with_uri(
            obj,
            uri,
            if book { Kind::Audiobook } else { Kind::Show },
            string(&obj["publisher"]["name"]),
            art(&obj["coverArt"]["sources"]),
        )
    } else {
        None
    }
}

// Treat unknown section and card types as optional, including promotions.
fn parse_home(body: &Value) -> Result<Batch> {
    let sections = body["data"]["home"]["sectionContainer"]["sections"]["items"]
        .as_array()
        .context("missing home sections")?;
    let mut batch = Batch::default();
    for section in sections {
        let data = &section["data"];
        let typ = data["__typename"].as_str().unwrap_or_default();
        let shortcuts = typ.contains("Shorts") || typ.contains("Shortcut");
        let text = &data["title"];
        let title = ["transformedLabel", "translatedBaseText", "text"]
            .iter()
            .find_map(|k| text[*k].as_str().filter(|v| !v.is_empty()))
            .or_else(|| text.as_str())
            .map(plain_text)
            .unwrap_or_default();
        if !shortcuts && title.is_empty() {
            continue;
        }
        let mut cards = vec![];
        let page = &section["sectionItems"];
        let section_id = [&section["uri"], &section["_uri"], &data["uri"]]
            .into_iter()
            .filter_map(Value::as_str)
            .find_map(crate::catalog::SectionId::parse);
        // Home previews can omit cards even when pagingInfo.nextOffset is
        // null. Fetch the full first page before trusting its cursor.
        let next = section_id.and_then(|_| {
            page_next(page, 0, items(&page["items"]).count())
                .or_else(|| crate::browse::section_next(page, 0))
        });
        for row in items(&page["items"]) {
            let card = home_item(row, &mut batch);
            if let Some(card) = card {
                cards.push(card);
            }
        }
        if !cards.is_empty() {
            batch.home.push(crate::catalog::HomeSection {
                title,
                shortcuts,
                cards,
                section_id,
                next,
            });
        }
    }
    ensure!(!batch.home.is_empty(), "empty home");
    Ok(batch)
}

// CREATOR_ARTIST_FACTS is newer than librespot-protocol 0.8.
const CREATOR_ARTIST_FACTS: i32 = 255;

async fn artist_facts(session: &Session, id: &str) -> Result<Batch> {
    use protobuf::Message;
    ensure!(valid(id));
    let request = BatchedEntityRequest {
        entity_request: vec![EntityRequest {
            entity_uri: format!("spotify:artist:{id}"),
            query: vec![ExtensionQuery {
                extension_kind: protobuf::EnumOrUnknown::from_i32(CREATOR_ARTIST_FACTS),
                ..Default::default()
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        reqwest::header::ACCEPT_LANGUAGE,
        tr::current().locale().parse()?,
    );
    let bytes = session
        .spclient()
        .request_with_protobuf(
            &reqwest::Method::POST,
            "/extended-metadata/v0/extended-metadata",
            Some(headers),
            &request,
        )
        .await?;
    unpack_artist_facts(id, BatchedExtensionResponse::parse_from_bytes(&bytes)?)
}

fn unpack_artist_facts(id: &str, response: BatchedExtensionResponse) -> Result<Batch> {
    use crate::catalog::ArtistFact;
    use crate::wire::artist_facts::{GetArtistFactsResponse, fact::Kind};
    use protobuf::Message;

    let uri = format!("spotify:artist:{id}");
    let row = response
        .extended_metadata
        .into_iter()
        .filter(|g| g.extension_kind.value() == CREATOR_ARTIST_FACTS)
        .flat_map(|g| g.extension_data)
        .find(|r| r.entity_uri == uri)
        .context("missing artist facts")?;
    if matches!(row.header.status_code, 204 | 404) {
        return Ok(Batch::default());
    }
    ensure!(row.header.status_code == 200);
    let data = GetArtistFactsResponse::parse_from_bytes(&row.extension_data.value)?;
    ensure!(data.artist_id == id);
    let artist_facts = data
        .facts
        .into_iter()
        .filter_map(|fact| {
            let text = fact.localized_fact.trim();
            Some(match fact.kind? {
                Kind::Verified(true) => ArtistFact::Verified,
                _ if text.is_empty() => return None,
                Kind::Releases(_) => ArtistFact::Releases(text.into()),
                Kind::EditorialPlaylists(_) => ArtistFact::EditorialPlaylists(text.into()),
                Kind::Tours(_) => ArtistFact::Tours(text.into()),
                Kind::Registered(true) => ArtistFact::Registered(text.into()),
                Kind::FreshFinds(_) => ArtistFact::FreshFinds(text.into()),
                _ => return None,
            })
        })
        .collect();
    Ok(Batch {
        artist_facts,
        ..Default::default()
    })
}

pub async fn metadata(session: &Session, uri: &str, offset: usize) -> Result<Batch> {
    if let Some(section) = uri.strip_prefix(BROWSE_SECTION) {
        let id = crate::catalog::SectionId::parse(section).context("invalid browse section")?;
        let query = crate::browse::section_query(id, offset);
        return crate::browse::parse_section(&partner(session, &query).await?, offset);
    }
    if let Some(id) = uri.strip_prefix(ARTIST_FACTS) {
        return artist_facts(session, id).await;
    }
    if let Some(id) = crate::catalog::SectionId::parse(uri) {
        let body = section_query(id, offset);
        return parse_shelf(&partner(session, &body).await?, offset);
    }
    if let Some(query) = crate::browse::query(uri, offset) {
        return crate::browse::parse(&partner(session, &query).await?, offset);
    }
    if uri == HOME {
        let query = json!({
            "operationName":"home",
            "variables":{"homeEndUserIntegration":"INTEGRATION_WEB_PLAYER", "timeZone":timezone(),
                "sp_t":"", "facet":"", "sectionItemsLimit":20, "includeEpisodeContentRatingsV2":false},
            "extensions":{"persistedQuery":{"version":1,"sha256Hash":"23e37f2e58d82d567f27080101d36609009d8c3676457b1086cb0acc55b72a5d"}}
        });
        return parse_home(&partner(session, &query).await?);
    }
    if let Some(id) = uri.strip_prefix(PLAYLIST_ITEMS) {
        ensure!(valid(id));
        let key = SpotifyUri::from_uri(&format!("spotify:playlist:{id}"))?;
        let list = Playlist::get(session, &key).await?;
        // Never copy a truncated snapshot. No per-track metadata is needed here.
        ensure!(list.tracks().len() == list.length as usize);
        return Ok(Batch {
            playlist_uris: list
                .tracks()
                .map(|t| t.to_uri().unwrap_or_default())
                .collect(),
            ..Default::default()
        });
    }
    if let Some(term) = uri.strip_prefix(PROFILE_SEARCH) {
        let data = partner(session, &profile_query(term, offset)).await?;
        return profile_results(&data, offset);
    }
    if uri == PROFILE || uri.starts_with("spotify:user:") {
        let username = uri
            .strip_prefix("spotify:user:")
            .map(str::to_owned)
            .unwrap_or_else(|| session.username());
        let url = crate::account::profile_url(&username).context("profile ID")?;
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
        let data: Value = serde_json::from_slice(&body)?;
        if uri != PROFILE && offset == 0 {
            ensure!(data["uri"] == uri, "profile mismatch");
        }
        return public_profile(&data, offset);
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
    let counts_only = uri.starts_with(ALBUM_COUNTS);
    let uri = uri.strip_prefix(ALBUM_COUNTS).unwrap_or(uri);
    let key = SpotifyUri::from_uri(uri)?;
    let mut b = Batch::default();
    if uri.starts_with("spotify:album:") {
        use librespot_metadata::{Album, album::AlbumType, copyright::CopyrightType};
        let query = album_query(uri, offset);
        let (response, album) = tokio::join!(partner(session, &query), async {
            if counts_only || offset > 0 {
                None
            } else {
                Album::get(session, &key).await.ok()
            }
        });
        if let Ok(data) = response {
            let rows = &data["data"]["albumUnion"]["tracksV2"]["items"];
            b.plays = play_counts(rows);
            b.playability = playability(rows);
        }
        let Some(album) = album else {
            return Ok(b);
        };
        let mut release = Release {
            format: match album.album_type {
                AlbumType::EP => Format::Ep,
                AlbumType::SINGLE => Format::Single,
                AlbumType::COMPILATION => Format::Compilation,
                _ => Format::Album,
            },
            label: album.label,
            ..Default::default()
        };
        for line in album.copyrights.iter() {
            release.add_right(
                if line.copyright_type == CopyrightType::P {
                    "P"
                } else {
                    "C"
                },
                &line.text,
            );
        }
        b.releases.insert(uri.to_owned(), release);
    } else if uri.starts_with("spotify:playlist:") {
        return crate::playlist::load(session, &key, offset, None).await;
    } else {
        let overview_query = artist_query(uri, false);
        let related_query = artist_query(uri, true);
        let overview_tracks = async {
            let overview = partner(session, &overview_query).await.unwrap_or_default();
            let rows = &overview["data"]["artistUnion"]["discography"]["topTracks"]["items"];
            let keys = items(rows)
                .filter_map(|row| SpotifyUri::from_uri(row["track"]["uri"].as_str()?).ok())
                .take(10)
                .collect();
            let mut popular = tracks(session, keys).await;
            apply_playability(&mut popular, &playability(rows));
            (overview, popular)
        };
        let (meta, (overview, popular), related) = tokio::join!(
            Artist::get(session, &key),
            overview_tracks,
            partner(session, &related_query)
        );
        b = artist_info(&overview, &related.unwrap_or_default());
        b.tracks = popular;
        if b.tracks.is_empty()
            && let Ok(a) = &meta
        {
            let country = session.country();
            if let Some(top) = a
                .top_tracks
                .iter()
                .find(|t| t.country == country)
                .or_else(|| a.top_tracks.iter().find(|t| t.country == "ZZ"))
            {
                b.tracks = tracks(session, top.tracks.iter().take(10).cloned().collect()).await;
            }
        }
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
                            subtitle: tr::artist().into(),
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

fn album_tracks(page: &Value, item: &Item, album: &Value, offset: usize) -> Result<Batch> {
    let rows = page["items"].as_array().context("album tracks")?;
    let photo = art(&album["images"]);
    let mut b = Batch {
        next: page_next(page, offset, rows.len()),
        photo,
        ..Default::default()
    };
    for row in rows {
        if let Some(mut t) = track(row) {
            t.album = item.name.clone();
            t.album_uri = item.uri.clone();
            t.image = if b.photo.is_empty() {
                item.image.clone()
            } else {
                b.photo.clone()
            };
            b.tracks.push(t);
        }
    }
    Ok(b)
}

pub struct Spotify {
    pub http: Client,
    pub credentials: Option<librespot_core::authentication::Credentials>,
    pub token: String,
    pub worker: CatalogClient,
    pub store: crate::cache::Store,
    pub events: flume::Sender<crate::account::Reply>,
}
impl Spotify {
    async fn private(
        &self,
        language: crate::i18n::Language,
        uri: &str,
        offset: usize,
    ) -> Result<Batch> {
        let credentials = self
            .credentials
            .as_ref()
            .context("missing streaming grant")?;
        self.worker.load(credentials, language, uri, offset).await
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
    // Without a streaming grant the Web API exposes the two collections
    // separately, with an offset for albums and an artist ID cursor for follows.
    async fn saved_albums(&self) -> Result<Batch> {
        let mut b = Batch::default();
        let mut offset = 0;
        loop {
            let page = self
                .get(&format!("me/albums?limit=50&offset={offset}"))
                .await?;
            let rows = page["items"].as_array().context("saved albums")?;
            for row in rows {
                let album = &row["album"];
                if let Some(card) =
                    saved_release(album, album["uri"].as_str().unwrap_or_default(), &mut b)
                {
                    library_added(row, &card.uri, &mut b);
                    b.items.push(card);
                }
            }
            let Some(next) = page_next(&page, offset, rows.len()) else {
                break;
            };
            offset = next;
        }
        Ok(b)
    }
    async fn saved_podcasts(&self, collection: PodcastLibrary) -> Result<Batch> {
        let endpoint = match collection {
            PodcastLibrary::Shows => "shows",
            PodcastLibrary::Episodes => "episodes",
        };
        let mut batch = Batch::default();
        let mut offset = 0;
        loop {
            let page = self
                .get(&format!("me/{endpoint}?limit=50&offset={offset}"))
                .await?;
            let Some(next) = saved_podcast_page(&page, offset, collection, &mut batch)? else {
                return Ok(batch);
            };
            offset = next;
        }
    }
    async fn followed_artists(&self) -> Result<Batch> {
        let mut b = Batch::default();
        let mut cursors = HashSet::new();
        let mut path = "me/following?type=artist&limit=50".to_string();
        loop {
            let result = self.get(&path).await?;
            let page = &result["artists"];
            let rows = page["items"].as_array().context("followed artists")?;
            for row in rows {
                b.items.extend(followed_artist(
                    row,
                    row["uri"].as_str().unwrap_or_default(),
                ));
            }
            if !page["next"].is_string() || rows.is_empty() {
                break;
            }
            let after = page["cursors"]["after"]
                .as_str()
                .filter(|id| valid(id))
                .context("artist cursor")?;
            ensure!(cursors.insert(after.to_owned()), "repeated artist cursor");
            path = format!("me/following?type=artist&limit=50&after={after}");
        }
        Ok(b)
    }

    async fn discography(&self, id: &str, group: Group, offset: usize) -> Result<Batch> {
        let path = format!(
            "artists/{id}/albums?include_groups={}&limit=10&offset={offset}",
            group.query()
        );
        let page = self.get(&path).await?;
        let rows = page["items"].as_array().context("albums")?;
        let mut b = Batch {
            next: page_next(&page, offset, rows.len()),
            ..Default::default()
        };
        for row in rows {
            let release = Release::from_web(row);
            if let Some(card) = item(row, Kind::Album, release.caption(), art(&row["images"])) {
                b.releases.insert(card.uri.clone(), release);
                b.items.push(card);
            }
        }
        Ok(b)
    }
    async fn artist(&self, n: usize, id: &str) -> Result<Batch> {
        let uri = format!("spotify:artist:{id}");
        let saved = format!("me/library/contains?uris={uri}");
        // Follow state is account data and must always be checked separately.
        let key = format!("artist-v4-{id}");
        let details = async {
            if let Some(data) = self.store.page(&key, 30 * 60, |old| {
                let _ = self
                    .events
                    .send(crate::account::Reply::Preview(Target::Detail(n), old));
            }) {
                return Ok(data);
            }
            let profile = async {
                let info = self.get(&format!("artists/{id}")).await?;
                let photo = art(&info["images"]);
                let followers = info["followers"]["total"].as_u64();
                let stats = followers
                    .map(|n| tr::followers(tr::grouped(n)))
                    .unwrap_or_default();
                let _ = self.events.send(crate::account::Reply::ArtistHeader(
                    n,
                    uri.clone(),
                    photo.clone(),
                    stats.clone(),
                ));
                Ok::<_, anyhow::Error>((photo, stats, followers))
            };
            let (meta, info) = tokio::join!(self.private(crate::i18n::current(), &uri, 0), profile);
            let mut b = meta.unwrap_or_default();
            if let Ok((photo, stats, followers)) = info {
                if let Some(count) = followers {
                    b.artist_profile
                        .get_or_insert_with(Default::default)
                        .followers
                        .get_or_insert(count);
                }
                if b.photo.is_empty() {
                    b.photo = photo;
                }
                if b.stats.is_empty() {
                    b.stats = stats;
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
            if !b.tracks.is_empty() && (!b.bio.is_empty() || !b.banner.is_empty()) {
                self.store.save_home(&key, &b);
            }
            ensure!(
                !b.tracks.is_empty()
                    || !b.bio.is_empty()
                    || !b.photo.is_empty()
                    || !b.stats.is_empty()
                    || b.artist_profile.is_some()
                    || !b.banner.is_empty(),
                "artist unavailable"
            );
            Ok::<_, anyhow::Error>(b)
        };
        let follow = self.get(&saved);
        tokio::pin!(details, follow);
        let (mut b, follow) = tokio::select! {
            biased;
            status = &mut follow => (details.await?, status),
            result = &mut details => {
                let b = result?;
                let _ = self.events.send(crate::account::Reply::Preview(Target::Detail(n), b.clone()));
                (b, follow.await)
            }
        };
        b.follow = follow.ok().and_then(|v| v[0].as_bool());
        Ok(b)
    }
    pub async fn load(&self, target: Target, offset: usize, media: Option<&Item>) -> Result<Batch> {
        let path = match target {
            Target::ArtistFacts(_, language) => {
                let artist = media.context("missing artist")?;
                ensure!(artist.kind == Kind::Artist);
                let id = artist
                    .uri
                    .strip_prefix("spotify:artist:")
                    .filter(|id| valid(id))
                    .context("invalid artist")?;
                return self
                    .private(language, &format!("{ARTIST_FACTS}{id}"), 0)
                    .await;
            }
            Target::Browse(id, language) => {
                let uri = id
                    .map(|id| id.uri())
                    .unwrap_or_else(|| crate::browse::ROOT.into());
                return self.private(language, &uri, offset).await;
            }
            Target::BrowseSection(_, _, id, language) => {
                return self
                    .private(language, &format!("{BROWSE_SECTION}{}", id.uri()), offset)
                    .await;
            }
            Target::Home(language) => return self.private(language, HOME, 0).await,
            Target::Section(_, id, language) => {
                return self.private(language, &id.uri(), offset).await;
            }
            Target::Profile => return self.private(crate::i18n::current(), PROFILE, offset).await,
            Target::Library => {
                let mut b = self.private(crate::i18n::current(), LIBRARY, 0).await?;
                // Some library responses omit the format. Fill those gaps in
                // bulk, keeping the original library order and pinned URIs.
                if b.items
                    .iter()
                    .any(|i| i.kind == Kind::Album && !b.releases.contains_key(&i.uri))
                    && let Ok(web) = self.saved_albums().await
                {
                    for (uri, release) in web.releases {
                        b.releases.entry(uri).or_insert(release);
                    }
                }
                return Ok(b);
            }
            Target::SavedAlbums => return self.saved_albums().await,
            Target::SavedShows => return self.saved_podcasts(PodcastLibrary::Shows).await,
            Target::FollowedArtists => return self.followed_artists().await,
            Target::Detail(n) | Target::Releases(n, _) => {
                let m = media.context("missing media")?;
                if m.kind == Kind::Profile {
                    ensure!(matches!(crate::share::parts(&m.uri), Some(("user", _))));
                    return self.private(tr::current(), &m.uri, offset).await;
                }
                if m.uri == crate::catalog::EPISODES_URI {
                    return self.saved_podcasts(PodcastLibrary::Episodes).await;
                }
                let id = m
                    .uri
                    .rsplit(':')
                    .next()
                    .filter(|s| valid(s))
                    .context("invalid id")?;
                if let Target::Releases(_, group) = target {
                    ensure!(m.kind == Kind::Artist);
                    return self.discography(id, group, offset).await;
                }
                match m.kind {
                    Kind::Profile => unreachable!(),
                    Kind::Artist => return self.artist(n, id).await,
                    Kind::Audiobook => anyhow::bail!("open in Spotify"),
                    Kind::Dj => anyhow::bail!("DJ is playback only"),
                    Kind::Playlist if offset == 0 => {
                        let query = format!("playlists/{id}?fields=followers(total)");
                        let stats = tokio::time::timeout(Duration::from_secs(2), self.get(&query));
                        let details = self.private(tr::current(), &m.uri, 0);
                        tokio::pin!(details, stats);
                        let (mut batch, stats) = tokio::select! {
                            biased;
                            status = &mut stats => (details.await?, status),
                            result = &mut details => {
                                let batch = result?;
                                let _ = self.events.send(crate::account::Reply::Preview(target, batch.clone()));
                                (batch, stats.await)
                            }
                        };
                        if let (Ok(Ok(data)), Some(info)) = (stats, batch.playlist.as_mut()) {
                            info.saves = data["followers"]["total"].as_u64();
                        }
                        return Ok(batch);
                    }
                    Kind::Radio | Kind::Playlist => {
                        return self.private(crate::i18n::current(), &m.uri, offset).await;
                    }
                    Kind::Album => {
                        let album = if offset == 0 {
                            self.get(&format!("albums/{id}")).await?
                        } else {
                            Value::Null
                        };
                        let page = if album["tracks"]["items"].is_array() {
                            &album["tracks"]
                        } else {
                            &self
                                .get(&format!("albums/{id}/tracks?limit=50&offset={offset}"))
                                .await?
                        };
                        let mut b = album_tracks(page, m, &album, offset)?;
                        let mut query = format!("{ALBUM_COUNTS}{}", m.uri);
                        if offset == 0 {
                            let mut release = Release::from_web(&album);
                            if release.total == 0 {
                                release.total =
                                    page["total"].as_u64().map(|n| n as usize).unwrap_or_else(
                                        || if b.next.is_none() { b.tracks.len() } else { 0 },
                                    );
                            }
                            if release.needs_metadata() {
                                query.clone_from(&m.uri);
                            }
                            b.releases.insert(m.uri.clone(), release);
                            if self.credentials.is_some() {
                                // Keep playback available while optional metadata loads.
                                let _ = self
                                    .events
                                    .send(crate::account::Reply::Preview(target, b.clone()));
                            }
                        }
                        if self.credentials.is_some()
                            && let Ok(Ok(mut extra)) = tokio::time::timeout(
                                Duration::from_secs(4),
                                self.private(tr::current(), &query, offset),
                            )
                            .await
                        {
                            b.plays = extra.plays;
                            apply_playability(&mut b.tracks, &extra.playability);
                            if let Some(meta) = extra.releases.remove(&m.uri)
                                && let Some(release) = b.releases.get_mut(&m.uri)
                            {
                                release.supplement(meta);
                            }
                        }
                        return Ok(b);
                    }
                    Kind::Show => format!("shows/{id}/episodes?limit=50&offset={offset}"),
                }
            }
        };
        let page = self.get(&path).await?;
        let rows = page["items"].as_array().context("items")?;
        let mut b = Batch {
            next: page_next(&page, offset, rows.len()),
            ..Default::default()
        };
        if offset == 0
            && let Some(show) = media.filter(|item| item.kind == Kind::Show)
            && let Some(("show", id)) = crate::share::parts(&show.uri)
            && let Ok(info) = self.get(&format!("shows/{id}")).await
        {
            b.bio = plain_text(info["description"].as_str().unwrap_or_default());
            b.photo = art(&info["images"]);
            b.stats = string(&info["publisher"]);
        }
        for row in rows {
            if let Some(t) = media
                && t.kind == Kind::Show
            {
                b.tracks.extend(crate::podcast::episode(row, Some(t)));
            }
        }
        Ok(b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_podcast_paging_counts_missing_entries_without_inventing_content() {
        let show = json!({
            "uri": "spotify:show:1234567890123456789012",
            "name": "Show", "publisher": "Publisher"
        });
        let mut batch = Batch::default();
        let shows = json!({"next":"more", "items":[
            {"show":show, "added_at":"2025-03-01T10:00:00Z"},
            {"show":null},
            {"show":{"uri":"spotify:track:1234567890123456789012","name":"wrong"}}
        ]});
        assert_eq!(
            saved_podcast_page(&shows, 50, PodcastLibrary::Shows, &mut batch).unwrap(),
            Some(53)
        );
        assert_eq!(batch.items.len(), 1);
        assert_eq!(batch.items[0].subtitle, "Publisher");
        assert!(batch.library_added.contains_key(&batch.items[0].uri));
        assert!(batch.tracks.is_empty());
        let episodes = json!({"next":null,"items":[
            {"episode":null},
            {"episode":{"uri":"spotify:episode:1234567890123456789012", "name":"Name",
                "show":show,"duration_ms":3640123,"resume_point":{"resume_position_ms":3500}}}
        ]});
        assert_eq!(
            saved_podcast_page(&episodes, 0, PodcastLibrary::Episodes, &mut batch).unwrap(),
            None
        );
        assert_eq!(batch.tracks.len(), 1);
        let t = &batch.tracks[0];
        assert_eq!(t.artist, "Show");
        assert_eq!(t.duration_ms(), 3_640_123);
        assert_eq!(t.episode.as_ref().unwrap().resume_ms, Some(3500));
        assert!(saved_podcast_page(&Value::Null, 0, PodcastLibrary::Shows, &mut batch).is_err());
    }

    #[test]
    fn artist_facts_require_matching_ids_and_keep_only_supported_facts() {
        use crate::catalog::ArtistFact;
        use librespot_protocol::{
            entity_extension_data::EntityExtensionData, extended_metadata::EntityExtensionDataArray,
        };
        // Wire fixture independent of the generated types. The verified flag
        // has no localized text. Registration alone does not imply verification.
        let id = "4kI8Ie27vjvonwaB2ePh8T";
        let mut bytes = vec![10, 22];
        bytes.extend(id.as_bytes());
        bytes.extend_from_slice(b"\x12\x02\x28\x01\x12\x06\x1a\x00\x32\x02UK");
        bytes.extend_from_slice(b"\x12\x06\x10\x01\x32\x02OK\x12\x06\x28\x00\x32\x02NO");
        bytes.extend_from_slice(b"\x12\x06\x3a\x00\x32\x02AI\x12\x02\x22\x00");
        let mut row = EntityExtensionData::new();
        row.entity_uri = format!("spotify:artist:{id}");
        row.header.mut_or_insert_default().status_code = 200;
        row.extension_data.mut_or_insert_default().value = bytes;
        let mut group = EntityExtensionDataArray::new();
        group.extension_kind = protobuf::EnumOrUnknown::from_i32(255);
        group.extension_data.push(row);
        let mut reply = BatchedExtensionResponse::new();
        reply.extended_metadata.push(group);
        let batch = unpack_artist_facts(id, reply.clone()).unwrap();
        assert_eq!(
            batch.artist_facts,
            [
                ArtistFact::Verified,
                ArtistFact::Releases("UK".into()),
                ArtistFact::Registered("OK".into()),
            ]
        );
        let other = "0TnOYISbd1XYRBk9myaseg";
        assert!(unpack_artist_facts(other, reply.clone()).is_err());
        reply.extended_metadata[0].extension_data[0].entity_uri = format!("spotify:artist:{other}");
        assert!(unpack_artist_facts(other, reply.clone()).is_err());
        reply.extended_metadata[0].extension_data[0]
            .header
            .mut_or_insert_default()
            .status_code = 404;
        assert!(
            unpack_artist_facts(other, reply)
                .unwrap()
                .artist_facts
                .is_empty()
        );
    }

    #[test]
    fn decodes_track_metadata_and_uses_the_small_cover_for_rows() {
        use librespot_protocol::{
            entity_extension_data::EntityExtensionData,
            extended_metadata::EntityExtensionDataArray, metadata,
        };
        use protobuf::Message;

        let mut track = metadata::Track::new();
        track.set_gid(vec![1; 16]);
        track.set_name("First".into());
        let album = track.album.mut_or_insert_default();
        album.set_gid(vec![2; 16]);
        album.date.mut_or_insert_default().set_year(2026);
        for (size, byte) in [(640, 3), (64, 4), (300, 5)] {
            let mut image = metadata::Image::new();
            image.set_file_id(vec![byte; 20]);
            image.set_width(size);
            image.set_height(size);
            album.cover_group.mut_or_insert_default().image.push(image);
        }
        let mut row = EntityExtensionData::new();
        row.entity_uri = "request-key".into();
        row.extension_data.mut_or_insert_default().value = track.write_to_bytes().unwrap();
        let mut group = EntityExtensionDataArray::new();
        group.extension_data = vec![EntityExtensionData::new(), row];
        let mut batch = BatchedExtensionResponse::new();
        batch.extended_metadata.push(group);
        let rows = unpack_tracks(batch);
        assert_eq!(rows.len(), 1);
        let song = &rows["request-key"];
        assert_eq!(song.title, "First");
        assert!(!song.unavailable());
        assert!(song.image.ends_with(&"03".repeat(20)));
        assert!(song.thumbnail.ends_with(&"04".repeat(20)));
    }

    #[tokio::test]
    async fn one_batch_for_thirty_tracks_preserves_duplicates_and_order() {
        let mut uris = (1..=30)
            .map(|id| SpotifyUri::from_uri(&format!("spotify:track:{id:022}")).unwrap())
            .collect::<Vec<_>>();
        uris.push(uris[0].clone());
        let expected = uris.iter().map(|u| u.to_uri().unwrap()).collect::<Vec<_>>();
        let calls = std::cell::Cell::new(0);
        let rows = load_tracks(
            uris,
            |_, row| row,
            |keys| {
                calls.set(calls.get() + 1);
                let request = track_request(&keys);
                assert_eq!(request.entity_request.len(), 30);
                async move {
                    keys.into_iter()
                        .rev()
                        .map(|uri| {
                            (
                                uri.clone(),
                                Track {
                                    uri,
                                    ..Default::default()
                                },
                            )
                        })
                        .collect()
                }
            },
        )
        .await;
        assert_eq!(calls.get(), 1);
        assert_eq!(
            rows.into_iter().map(|r| r.uri).collect::<Vec<_>>(),
            expected
        );
    }

    #[tokio::test]
    async fn playlist_metadata_keeps_source_positions_through_relinking_and_missing_songs() {
        let track = |id| SpotifyUri::from_uri(&format!("spotify:track:{id:022}")).unwrap();
        let episode = SpotifyUri::from_uri("spotify:episode:0000000000000000000001").unwrap();
        let uris = vec![track(1), episode, track(2), track(1), track(3)];
        let positions = load_tracks(
            uris,
            |index, _| index,
            |keys| async move {
                assert_eq!(keys.len(), 3);
                [keys[0].clone(), keys[2].clone()]
                    .into_iter()
                    .map(|key| {
                        (
                            key,
                            Track {
                                uri: "relinked".into(),
                                ..Default::default()
                            },
                        )
                    })
                    .collect()
            },
        )
        .await;
        assert_eq!(positions, [0, 3, 4]);
    }

    #[test]
    fn restricted_metadata_allows_alternate_recordings() {
        use librespot_protocol::metadata;
        let mut track = metadata::Track::new();
        track.set_gid(vec![1; 16]);
        let album = track.album.mut_or_insert_default();
        album.set_gid(vec![2; 16]);
        album.date.mut_or_insert_default().set_year(2026);
        let mut restriction = metadata::Restriction::new();
        restriction.set_countries_allowed(String::new());
        track.restriction.push(restriction);
        let parse = |t: &metadata::Track| {
            track_row(librespot_metadata::Track::try_from(t).unwrap()).unwrap()
        };
        assert!(parse(&track).unavailable());
        let mut alternate = metadata::Track::new();
        alternate.set_gid(vec![3; 16]);
        track.alternative.push(alternate);
        assert!(!parse(&track).unavailable());
    }

    #[test]
    fn album_playability_matches_by_uri_without_hiding_tracks_or_using_play_counts() {
        let album = json!({"name":"Album","uri":"spotify:album:2KSCZ4B1q3YqOKMBKsjA0a"});
        let card = item(&album, Kind::Album, String::new(), String::new()).unwrap();
        let dental = "spotify:track:2L83xcI0jiClBPjQuUacd0";
        let arson = "spotify:track:528Jal73xVTyEEyuFarhOc";
        let toolbox = "spotify:track:5o5uX4biCzljhgghl2uQ28";
        let page = json!({"items":[
            {"uri":toolbox,"name":"Toolbox"},
            {"uri":dental,"name":"Dental Floss","duration_ms":177000},
            {"uri":arson,"name":"Arson","is_playable":true}
        ]});
        let mut batch = album_tracks(&page, &card, &album, 0).unwrap();
        let rows = json!([
            {"track":{"uri":arson,"playcount":"0"}},
            {"track":{"uri":toolbox,"playability":{"playable":true}}},
            {"track":{"uri":dental,"playability":{"playable":false}}}
        ]);
        apply_playability(&mut batch.tracks, &playability(&rows));
        let cached: Batch = serde_json::from_value(serde_json::to_value(batch).unwrap()).unwrap();
        assert_eq!(cached.tracks.len(), 3);
        assert_eq!(cached.tracks[0].playable, Some(true));
        assert_eq!(cached.tracks[1].title, "Dental Floss");
        assert_eq!(cached.tracks[1].seconds, 177);
        assert!(cached.tracks[1].unavailable());
        assert!(!cached.tracks[2].unavailable());
    }

    #[test]
    fn album_tracks_retain_parent_and_art_across_pages() {
        let album = json!({"name":"A","uri":"spotify:album:1111111111111111111111",
            "images":[{"url":"cover"}]});
        let mut card = item(&album, Kind::Album, String::new(), String::new()).unwrap();
        let mut page = json!({"items":[{"name":"Song","uri":"spotify:track:2222222222222222222222"}],"next":"next-page"});
        let first = album_tracks(&page, &card, &album, 0).unwrap();
        assert_eq!(first.next, Some(1));
        assert_eq!(first.tracks[0].image, "cover");
        card.image = first.photo;
        page["next"] = Value::Null;
        let last = album_tracks(&page, &card, &Value::Null, 1).unwrap();
        assert_eq!(last.next, None);
        assert_eq!(last.tracks[0].image, "cover");
        assert_eq!(last.tracks[0].album, "A");
        assert_eq!(last.tracks[0].album_uri, card.uri);
    }

    #[test]
    fn discography_combines_singles_and_eps_without_changing_popular_tracks() {
        let mut c = crate::catalog::Catalog::default();
        let artist = c.add(
            item(
                &json!({"name":"Artist","uri":"spotify:artist:1111111111111111111111"}),
                Kind::Artist,
                String::new(),
                String::new(),
            )
            .unwrap(),
        );
        let mut b = Batch::default();
        for (i, kind) in ["single", "album", "EP", "compilation"]
            .into_iter()
            .enumerate()
        {
            let row = json!({"album_type":kind,"name":kind,"uri":format!("spotify:album:{i:022}")});
            let release = Release::from_web(&row);
            let card = item(&row, Kind::Album, release.caption(), String::new()).unwrap();
            b.releases.insert(card.uri.clone(), release);
            b.items.push(card);
        }
        let album = b.items[1].clone();
        let all = Target::Releases(artist, Group::All);
        c.apply(all, 0, b, vec![]);
        c.apply(Target::Detail(artist), 0, Batch::default(), vec![42]);
        let albums = Target::Releases(artist, Group::Albums);
        let singles = Target::Releases(artist, Group::Singles);
        assert!(c.data(singles).loaded);
        assert_eq!(c.data(singles).ids, [1, 3]);
        assert_eq!(c.data(albums).ids, [2]);
        assert_eq!(c.data(all).ids, [1, 2, 3, 4]);
        let next = Batch {
            items: vec![album],
            next: Some(5),
            ..Default::default()
        };
        c.apply(all, 4, next, vec![]);
        assert_eq!(c.data(all).ids, [1, 2, 3, 4]);
        assert_eq!(c.data(all).next, Some(5));
        assert!(c.data(all).stalled());
        assert_eq!(c.data(singles).next, None);
        assert_eq!(c.entries[artist].data.ids, [42]);
    }

    #[test]
    fn profile_search_handles_missing_avatars_and_uses_spotifys_cursor() {
        let query = profile_query("J. Лі", 10);
        assert_eq!(query["variables"]["searchTerm"], "J. Лі");
        assert_eq!(query["variables"]["offset"], 10);
        let mut data = json!({"data":{"searchV2":{"users":{
            "items":[
                {"data":{"displayName":"J. Лі","username":"person_one","uri":"spotify:user:person_one","avatar":{"sources":[
                    {"width":40, "url":"https://i.scdn.co/small"},
                    {"width":300, "url":"https://i.scdn.co/large"},
                    {"width":400, "url":"https://example.com/other"}
                ]}}},
                null,
                {"data":{"name":"Alex","id":"alex.2","avatar":null}},
                {"data":{"name":"Other","uri":"spotify:artist:invalid"}},
                {"data":{"id":"..","name":"Invalid"}}
            ],"pagingInfo":{"nextOffset":20},"totalCount":100
        }}}});
        let page = profile_results(&data, 10).unwrap();
        assert_eq!(page.next, Some(20));
        assert_eq!(page.items.len(), 2);
        assert_eq!(page.items[0].kind, Kind::Profile);
        assert_eq!(page.items[0].name, "J. Лі");
        assert_eq!(page.items[0].image, "https://i.scdn.co/large");
        assert_eq!(page.items[1].uri, "spotify:user:alex.2");
        assert!(page.items[1].image.is_empty());
        data["data"]["searchV2"]["users"]["pagingInfo"]["nextOffset"] = Value::Null;
        assert_eq!(profile_results(&data, 20).unwrap().next, None);
        assert!(profile_results(&json!({"errors":[{}]}), 0).is_err());
    }

    #[test]
    fn profile_only_includes_published_playlists_and_visible_counts() {
        let empty = public_profile(&json!({"uri":"spotify:user:alex","name":"Alex"}), 0).unwrap();
        assert_eq!(empty.profile.unwrap().total, 0);
        assert!(empty.items.is_empty() && empty.next.is_none());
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
    fn home_preserves_sections_and_skips_unknown_cards() {
        let card = json!({"content":{"_uri":"spotify:playlist:1111111111111111111111","data":{"name":"Mix"}}});
        let album = json!({"content":{"data":{"uri":"spotify:album:2222222222222222222222","name":"Album"}}});
        let data = json!({"data":{"home":{"sectionContainer":{"sections":{"items":[
            {"data":{"__typename":"HomeShortsSectionData"},"sectionItems":{"items":[card]}},
            {"uri":"spotify:section:3333333333333333333333","data":{"title":{"transformedLabel":"More"}},"sectionItems":{"totalCount":6,"pagingInfo":{"nextOffset":null},"items":[{},album,card,album]}},
            {"data":{"title":{"text":"Other"}},"sectionItems":{"items":[card]}},
            {"data":{"title":{"text":"Other"}},"sectionItems":{"items":[album]}},
            {"data":{"title":{"text":"Duplicate"}},"sectionItems":{"items":[card]}}
        ]}}}}});
        let batch = parse_home(&data).unwrap();
        let mut c = crate::catalog::Catalog::default();
        c.apply(Target::Home(crate::i18n::current()), 0, batch, vec![]);
        assert_eq!(c.shortcuts, [crate::model::Page::Media(0)]);
        assert_eq!(c.sections.len(), 1);
        assert_eq!(c.sections[0].0, "More");
        assert_eq!(c.sections[0].1.ids, [1, 0]);
        assert_eq!(c.features, [("Other".into(), 0), ("Other".into(), 1)]);
        let id = c.sections[0].1.section_id.unwrap();
        let target = Target::Section(0, id, crate::i18n::current());
        assert!(c.current(target));
        assert_eq!(c.data(target).next, Some(0));
        let first = json!({"data":{"homeSections":{"sections":[{"sectionItems":{
            "totalCount":6, "pagingInfo":{"nextOffset":5}, "items":[album,card,{},album]
        }}]}}});
        c.apply(target, 0, parse_shelf(&first, 0).unwrap(), vec![]);
        assert_eq!(c.data(target).next, Some(5));
        let next = json!({"data":{"browseSection":{"__typename":"BrowseSection","sectionItems":{
            "totalCount":6,"pagingInfo":{"nextOffset":null},
            "items":[{"content":{"data":{"uri":"spotify:artist:4444444444444444444444","profile":{"name":"A"}}}}]
        }}}});
        c.apply(target, 5, parse_shelf(&next, 5).unwrap(), vec![]);
        assert_eq!(c.data(target).ids, [1, 0, 2]);
        assert_eq!(c.data(target).next, None);
        c.apply(
            Target::Home(crate::i18n::current()),
            0,
            Batch::default(),
            vec![],
        );
        assert!(!c.current(target));
        assert!(c.features.is_empty() && c.sections.is_empty() && c.shortcuts.is_empty());
        assert!(parse_home(&json!({"errors":[{}]})).is_err());
    }
    #[test]
    fn spotify_sections_preserve_order_and_skip_unsupported_items() {
        let a = json!({"content":{"data":{"__typename":"Playlist","uri":"spotify:playlist:1111111111111111111111","name":"First","description":"With <a>Artists</a>","images":{"items":[{"sources":[{"url":"https://i.scdn.co/image/cover"}]}]}}}});
        let b = json!({"content":{"data":{"__typename":"Playlist","uri":"spotify:playlist:2222222222222222222222","name":"Second"}}});
        let dj = json!({"content":{"data":{"__typename":"Playlist","uri":"spotify:playlist:37i9dQZF1EYkqdzj48dyYq","name":"DJ"}}});
        let data = json!({"data":{"homeSections":{"sections":[{"sectionItems":{"totalCount":25,"items":[a,dj,{},b,a]}}]}}});
        let result = parse_shelf(&data, 0).unwrap();
        assert_eq!(result.next, Some(5));
        assert_eq!(result.items.len(), 3);
        assert_eq!(result.items[1].kind, Kind::Dj);
        assert_eq!(result.items[0].subtitle, "With Artists");
        assert_eq!(result.items[0].image, "https://i.scdn.co/image/cover");
        assert_eq!(result.items[2].name, "Second");
        let id =
            crate::catalog::SectionId::parse("spotify:section:1111111111111111111111").unwrap();
        let first = section_query(id, 0);
        assert_eq!(first["operationName"], "homeSection");
        assert_eq!(first["variables"]["sectionItemsOffset"], 0);
        let next = section_query(id, 20);
        assert_eq!(next["operationName"], "browseSection");
        assert_eq!(next["variables"]["uri"], id.uri());
        assert_eq!(next["variables"]["pagination"]["offset"], 20);
        assert!(parse_shelf(&json!({"errors":[{}]}), 0).is_err());
    }
    #[test]
    fn library_mixes_releases_and_followed_artists_without_losing_pins() {
        use crate::{
            catalog::{Catalog, LibraryFilter},
            model::Page,
        };
        let album = "spotify:album:1111111111111111111111";
        let artist = "spotify:artist:2222222222222222222222";
        let single = "spotify:album:3333333333333333333333";
        let data = json!({"data":{"me":{"libraryV3":{"items":[
            {"addedAt":{"isoString":"2024-01-01T00:00:00Z"},"item":{"__typename":"AlbumResponseWrapper","data":{"uri":album,"name":"Record","type":"ALBUM",
                "artists":{"items":[{"uri":artist,"profile":{"name":"Artist"}}]},"coverArt":{"sources":[{"url":"album-art"}]}}}},
            {"pinned":true,"item":{"__typename":"ArtistResponseWrapper","_uri":artist,"data":{
                "profile":{"name":"Artist"},"visuals":{"avatarImage":{"sources":[{"url":"portrait"}]}}}}},
            {"item":{"__typename":"AlbumResponseWrapper","data":{"uri":single,"name":"Song","type":"SINGLE"}}},
            {"item":{"__typename":"ArtistResponseWrapper","data":{"uri":artist,"profile":{"name":"Artist"}}}},
            {"item":{"__typename":"AlbumResponseWrapper","data":{"uri":"spotify:album:invalid","name":"Bad"}}}
        ]}}}});
        let mut batch = Batch::default();
        parse_library(&data, &mut batch, 0).unwrap();
        let mut c = Catalog::default();
        c.apply(Target::Library, 0, batch, vec![]);
        assert_eq!(
            c.library(&[]),
            [
                (Page::Media(1), true),
                (Page::Liked, false),
                (Page::Media(0), false),
                (Page::Media(2), false)
            ]
        );
        assert_eq!(c.entries[0].item.image, "album-art");
        assert_eq!(c.library_added.get(album), Some(&1704067200000));
        assert!(!c.library_added.contains_key(artist));
        assert_eq!(c.entries[1].item.image, "portrait");
        assert_eq!(c.entries[0].item.subtitle, "Artist");
        assert!(LibraryFilter::Artists.matches(Page::Media(1), &c));
        assert!(LibraryFilter::Albums.matches(Page::Media(0), &c));
        assert!(LibraryFilter::Singles.matches(Page::Media(2), &c));
        assert!(!LibraryFilter::Albums.matches(Page::Media(2), &c));
        c.set_saved(1, false);
        assert!(!c.library(&[]).contains(&(Page::Media(1), true)));
    }

    #[test]
    fn web_library_preserves_ep_and_reuses_entries_after_connecting() {
        use crate::catalog::Catalog;
        let uri = "spotify:album:1111111111111111111111";
        let mut b = Batch::default();
        let card = saved_release(
            &json!({"name":"Record","album_type":"single","total_tracks":5,
            "artists":[{"name":"Guest"}],"images":[{"url":"cover"}]}),
            uri,
            &mut b,
        )
        .unwrap();
        assert_eq!(b.releases[uri].format, Format::Ep);
        assert_eq!(card.subtitle, "Guest");
        assert_eq!(card.image, "cover");
        b.items.push(card);
        let mut c = Catalog::default();
        c.apply(Target::SavedAlbums, 0, b.clone(), vec![]);
        let artist = followed_artist(
            &json!({"name":"Artist","images":[{"url":"photo"}]}),
            "spotify:artist:2222222222222222222222",
        )
        .unwrap();
        assert_eq!(artist.image, "photo");
        c.apply(
            Target::FollowedArtists,
            0,
            Batch {
                items: vec![artist.clone()],
                ..Default::default()
            },
            vec![],
        );
        let before = c.library(&[]);
        assert_eq!(before.len(), 3);
        b.items.push(artist);
        c.apply(Target::Library, 0, b, vec![]);
        assert_eq!(c.library(&[]), before);
        assert_eq!(c.entries.len(), 2);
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
    fn verification_requires_an_explicit_flag_for_the_same_artist() {
        let uri = "spotify:artist:1111111111111111111111";
        let mut artist = json!({"uri":uri,"profile":{"name":"Artist"},"stats":{"worldRank":1}});
        let mut catalog = crate::catalog::Catalog::default();
        let n = catalog.add(followed_artist(&artist, uri).unwrap());
        assert!(artist_summary(&artist).verified_artist.is_none());
        for value in [
            json!(true),
            json!(false),
            json!("true"),
            json!(1),
            Value::Null,
        ] {
            artist["profile"]["verified"] = value.clone();
            let batch = artist_summary(&artist);
            let restored = serde_json::from_slice(&serde_json::to_vec(&batch).unwrap()).unwrap();
            catalog.apply(Target::Detail(n), 0, restored, vec![]);
            assert_eq!(catalog.entries[n].details.verified, value == true);
        }
        artist["profile"]["verified"] = json!(true);
        artist["uri"] = json!("spotify:artist:2222222222222222222222");
        catalog.apply(Target::Detail(n), 0, artist_summary(&artist), vec![]);
        assert!(!catalog.entries[n].details.verified);
    }

    #[test]
    fn audience_and_links_survive_worker_transport_and_refresh() {
        let uri = "spotify:artist:1111111111111111111111";
        let artist = json!({"uri":uri,"profile":{"name":"Artist","externalLinks":{"items":[
            {"url":"https://www.instagram.com/example/"},
            {"url":"https://en.wikipedia.org/wiki/Example"},
            {"url":"https://instagram.com.evil.example/"},
            {"url":"https://bad.example@facebook.com/"},
            {"url":"file:///tmp/x"}
        ]}},"stats":{"followers":"1520","monthlyListeners":3000,"topCities":{"items":[
            {"city":"Kyiv","country":"UA","numberOfListeners":"106"},
            {"city":"Kyiv","country":"UA","numberOfListeners":106},
            {"city":null,"numberOfListeners":106},
            {"city":"Berlin","country":"DE","numberOfListeners":97},
            {"city":"Test","numberOfListeners":-1},
            {"city":"Vienna","numberOfListeners":56},
            {"city":"Paris","numberOfListeners":26},
            {"city":"Tokyo","numberOfListeners":25},
            {"city":"London","numberOfListeners":21}
        ]}}});
        let mut catalog = crate::catalog::Catalog::default();
        let n = catalog.add(followed_artist(&artist, uri).unwrap());
        let serialized = serde_json::to_vec(&artist_summary(&artist)).unwrap();
        catalog.apply(
            Target::Detail(n),
            0,
            serde_json::from_slice(&serialized).unwrap(),
            vec![],
        );
        let p = catalog.entries[n].details.artist_profile.as_ref().unwrap();
        assert_eq!((p.followers, p.listeners), (Some(1520), Some(3000)));
        assert_eq!(p.cities.len(), 5);
        assert_eq!(p.cities[0].name, "Kyiv, UA");
        assert_eq!(p.cities[1].listeners, 97);
        assert_eq!(p.cities[4].name, "Tokyo");
        assert_eq!(p.links.len(), 2);
        catalog.apply(Target::Detail(n), 0, artist_summary(&Value::Null), vec![]);
        assert!(catalog.entries[n].details.artist_profile.is_none());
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
    fn artist_shelves_and_counts_survive_a_cache_roundtrip() {
        use crate::catalog::{ArtistTab, Catalog};
        let album = json!({"uri":"spotify:album:1111111111111111111111","name":"A","type":"ALBUM"});
        let artist = json!({"uri":"spotify:artist:2222222222222222222222","profile":{"name":"B"}});
        let playlist = json!({"uri":"spotify:playlist:3333333333333333333333","name":"C"});
        let song = "spotify:track:4444444444444444444444";
        let overview = json!({"data":{"artistUnion":{
            "discography":{"topTracks":{"items":[{"track":{"uri":song,"playcount":"5289123456"}}]}},
            "relatedContent":{
                "appearsOn":{"items":[{"releases":{"items":[album,album]}}]},
                "relatedArtists":{"items":[artist]},
                "discoveredOnV2":{"items":[{"data":{"__typename":"GenericError"}},{"data":playlist}]}
            }
        }}});
        let batch = artist_info(&overview, &overview);
        let mut c = Catalog::default();
        let n = c.add(followed_artist(&artist, artist["uri"].as_str().unwrap()).unwrap());
        c.apply(
            Target::Detail(n),
            0,
            serde_json::from_value(serde_json::to_value(batch).unwrap()).unwrap(),
            vec![123],
        );
        assert_eq!(c.plays[song], 5_289_123_456);
        assert_eq!(c.entries[n].data.ids, [123]);
        for (tab, kind) in [
            (ArtistTab::AppearsOn, Kind::Album),
            (ArtistTab::Related, Kind::Artist),
            (ArtistTab::DiscoveredOn, Kind::Playlist),
        ] {
            let cards = &c.entries[n].details.artist_pages[tab as usize].ids;
            assert_eq!(cards.len(), 1);
            assert_eq!(c.entries[cards[0]].item.kind, kind);
        }
    }

    #[test]
    fn album_counts_preserve_zero_and_skip_missing_data() {
        let first = "spotify:track:1111111111111111111111";
        let second = "spotify:track:2222222222222222222222";
        let rows = json!([
            {"track":{"uri":second,"playcount":1000}},
            {"track":{"uri":"spotify:track:3333333333333333333333","playcount":null}},
            {"track":{"uri":first,"playcount":"0"}},
            {"track":{"uri":"invalid","playcount":1}}
        ]);
        assert_eq!(
            play_counts(&rows),
            HashMap::from([(first.into(), 0), (second.into(), 1000)])
        );
        assert_eq!(
            album_query("spotify:album:1111111111111111111111", 50)["variables"]["offset"],
            50
        );
    }

    #[test]
    fn artist_overview() {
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
