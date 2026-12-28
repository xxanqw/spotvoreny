//! Spotify supplies artwork and recommendation controls per playlist. Keep the
//! original signals: display names are localized and are not stable identifiers.
pub mod credits;
use crate::{account::valid, catalog::Batch, metadata::plain_text};
use anyhow::{Result, ensure};
use librespot_core::{Session, SpotifyUri};
use librespot_metadata::{Metadata, Playlist};
use librespot_protocol::playlist4_external::{ListSignals, SelectedListContent};
use protobuf::Message;
use serde::{Deserialize, Serialize};

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Info {
    #[serde(skip)]
    pub credits: credits::Credits,
    pub spotify: bool,
    pub personalized: bool,
    pub total: usize,
    pub saves: Option<u64>,
    pub controls: Vec<Control>,
    pub reset: Option<String>,
    pub active: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Control {
    pub label: String,
    pub signal: String,
}

fn presentation(raw: &SelectedListContent) -> (Info, String) {
    let a = &raw.attributes;
    let attr = |name: &str| {
        a.format_attributes
            .iter()
            .find(|kv| kv.key() == name)
            .map(|kv| kv.value())
    };
    let mut info = Info {
        total: raw.length().max(0) as usize,
        spotify: raw.owner_username() == "spotify",
        ..Default::default()
    };
    if !info.spotify {
        return (info, String::new());
    }
    info.personalized = matches!(attr("madeFor.displayed"), Some("1" | "true"));
    let banner = ["header_image_url_desktop", "image_url"]
        .into_iter()
        .filter_map(attr)
        .find(|u| reqwest::Url::parse(u).is_ok_and(|url| crate::assets::spotify_art(&url)))
        .unwrap_or_default()
        .to_owned();
    for signal in &raw.contents.available_signals {
        let id = &signal.identifier;
        if id == "session-control-reset" {
            info.reset = Some(id.clone());
            continue;
        }
        let Some((source, key)) = id
            .strip_prefix("session_control_display$")
            .and_then(|v| v.split_once('$'))
        else {
            continue;
        };
        if valid(source)
            && let Some(label) = attr(&format!("session_control_display.displayName.{key}"))
            && !label.trim().is_empty()
        {
            info.controls.push(Control {
                label: label.to_owned(),
                signal: id.clone(),
            });
        }
    }
    (info, banner)
}

async fn read(session: &Session, key: &SpotifyUri) -> Result<SelectedListContent> {
    let SpotifyUri::Playlist { id, .. } = key else {
        anyhow::bail!("not a playlist")
    };
    let bytes = session.spclient().get_playlist(id).await?;
    Ok(SelectedListContent::parse_from_bytes(&bytes)?)
}

pub async fn load(
    session: &Session,
    key: &SpotifyUri,
    offset: usize,
    signal: Option<&str>,
) -> Result<Batch> {
    let mut raw = read(session, key).await?;
    if let Some(selected) = signal {
        let (info, _) = presentation(&raw);
        ensure!(
            offset == 0
                && (info.reset.as_deref() == Some(selected)
                    || info.controls.iter().any(|c| c.signal == selected))
        );
        let SpotifyUri::Playlist { id, .. } = key else {
            anyhow::bail!("not a playlist")
        };
        let signal = raw
            .contents
            .available_signals
            .iter()
            .find(|s| s.identifier == selected)
            .unwrap();
        let body = ListSignals {
            base_revision: raw.revision.clone(),
            emitted_signals: vec![signal.clone()],
            ..Default::default()
        };
        let path = format!("/playlist/v2/playlist/{}/signals", id.to_base62()?);
        let response = session
            .spclient()
            .request_with_protobuf(&reqwest::Method::POST, &path, None, &body)
            .await?;
        let updated = match SelectedListContent::parse_from_bytes(&response) {
            Ok(p) if p.attributes.is_some() && !p.contents.items.is_empty() => p,
            _ => read(session, key).await?,
        };
        // A successful HTTP status alone does not confirm that the mix changed.
        ensure!(updated.revision != raw.revision || updated.contents.items != raw.contents.items);
        raw = updated;
    }
    let list = Playlist::parse(&raw, key)?;
    let mut batch = Batch::default();
    if offset == 0 {
        let (mut info, banner) = presentation(&raw);
        if !info.spotify {
            batch.contributors = credits::authors(&raw);
        }
        info.active = signal
            .filter(|s| *s != "session-control-reset")
            .map(str::to_owned);
        batch.playlist = Some(Box::new(info));
        batch.banner = banner;
        batch.description = plain_text(&list.attributes.description);
    }
    // A mix typically has 30–50 songs. Resolve all of them from one snapshot,
    // with the same bounded parallel metadata requests used for albums.
    let limit = if list.length <= 100 { 100 } else { 30 };
    let ids: Vec<_> = list.tracks().skip(offset).take(limit).cloned().collect();
    let end = offset + ids.len();
    batch.next = (end < list.tracks().len()).then_some(end);
    batch.tracks = crate::discovery::map_tracks(session, ids, |i, track| {
        if raw.owner_username() != "spotify" || raw.attributes.format() == "blend" {
            batch.credits.push(credits::item(&raw, offset + i));
        }
        track
    })
    .await;
    ensure!(end == offset || !batch.tracks.is_empty());
    Ok(batch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use librespot_protocol::{playlist4_external::FormatListAttribute, signal_model::Signal};
    #[test]
    fn only_spotify_controls_with_matching_titles_are_rendered_in_signal_order() {
        let mut raw = SelectedListContent::default();
        raw.set_owner_username("spotify".into());
        raw.set_length(50);
        for (k, v) in [
            ("header_image_url_desktop", "http://localhost/untrusted"),
            ("image_url", "https://pickasso.spotifycdn.com/header"),
            ("madeFor.displayed", "1"),
            ("session_control_display.displayName.pop", "Pop"),
            ("session_control_display.displayName.new", "New releases"),
        ] {
            let mut kv = FormatListAttribute::default();
            kv.set_key(k.into());
            kv.set_value(v.into());
            raw.attributes
                .mut_or_insert_default()
                .format_attributes
                .push(kv);
        }
        for k in ["new", "missing", "pop"] {
            raw.contents
                .mut_or_insert_default()
                .available_signals
                .push(Signal {
                    identifier: format!("session_control_display$1111111111111111111111${k}"),
                    ..Default::default()
                });
        }
        let (info, banner) = presentation(&raw);
        assert_eq!(banner, "https://pickasso.spotifycdn.com/header");
        assert!(info.personalized);
        assert_eq!(info.total, 50);
        assert_eq!(
            info.controls
                .iter()
                .map(|c| c.label.as_str())
                .collect::<Vec<_>>(),
            ["New releases", "Pop"]
        );
        raw.set_owner_username("listener".into());
        let (info, banner) = presentation(&raw);
        assert!(!info.personalized && banner.is_empty() && info.controls.is_empty());
    }
}
