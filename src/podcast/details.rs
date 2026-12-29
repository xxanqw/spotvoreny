//! Per-episode reading and playback data. This never goes to the disk cache.
use super::{transcript, video};
use crate::{account::Words, share, wire::podcast::DisplaySegments};
use librespot_core::{Session, SpotifyUri};
use librespot_protocol::{extension_kind::ExtensionKind, metadata::Episode};
use protobuf::Message;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;
use tokio::time::timeout;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Chapter {
    pub start: u64,
    pub end: u64,
    pub title: String,
    pub image: String,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Details {
    pub chapters: Vec<Chapter>,
    pub words: Option<Words>,
    pub headings: Vec<(u64, String)>,
    pub video: video::Source,
}

fn chapter_list(data: DisplaySegments, uri: &str) -> Vec<Chapter> {
    if data.episode_uri != uri || data.podcast_chapters.is_none() || data.duration_ms <= 0 {
        return Vec::new();
    }
    let mut list = Vec::new();
    for segment in data.segments {
        if segment.seek_start_ms < 0
            || segment.seek_start_ms >= data.duration_ms
            || segment.seek_stop_ms <= segment.seek_start_ms
            || segment.title.trim().is_empty()
            || list
                .last()
                .is_some_and(|c: &Chapter| c.start >= segment.seek_start_ms as u64)
        {
            continue;
        }
        let image = if segment.image_url.starts_with("https://i.scdn.co/image/") {
            segment.image_url
        } else {
            String::new()
        };
        list.push(Chapter {
            start: segment.seek_start_ms as u64,
            end: segment.seek_stop_ms.min(data.duration_ms) as u64,
            title: segment.title,
            image,
        });
    }
    list
}

fn headings(data: &Value) -> Vec<(u64, String)> {
    let data = data.get("transcript").unwrap_or(data);
    let Some(rows) = data
        .get("section")
        .or_else(|| data.get("sections"))
        .and_then(Value::as_array)
    else {
        return vec![];
    };
    rows.iter()
        .filter_map(|row| {
            let text = row["title"]["title"].as_str()?.trim();
            if text.is_empty() {
                return None;
            }
            let ms = row["startMs"]
                .as_u64()
                .or_else(|| row["startMs"].as_str()?.parse().ok())
                .unwrap_or_default();
            Some((ms, text.to_owned()))
        })
        .collect()
}

async fn segments(session: &Session, key: &SpotifyUri, uri: &str) -> Option<Vec<Chapter>> {
    let data = session
        .spclient()
        .get_metadata(ExtensionKind::DISPLAY_SEGMENTS, key)
        .await
        .ok()?;
    Some(chapter_list(
        DisplaySegments::parse_from_bytes(&data).ok()?,
        uri,
    ))
}

async fn media(session: &Session, key: &SpotifyUri) -> Option<video::Source> {
    let bytes = session.spclient().get_episode_metadata(key).await.ok()?;
    let info = Episode::parse_from_bytes(&bytes).ok()?;
    Some(video::source(session, &info).await)
}

async fn text(session: &Session, id: &str) -> Option<Value> {
    let path = format!("/transcript-read-along/v2/episode/{id}?format=json");
    let bytes = session
        .spclient()
        .request_as_json(&reqwest::Method::GET, &path, None, None)
        .await
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}

// Isolate each lookup. An episode can have video without a transcript and
// losing a chapter response must not suppress the other controls.
pub async fn fetch(session: &Session, uri: &str) -> Details {
    let (Some(("episode", id)), Ok(key)) = (share::parts(uri), SpotifyUri::from_uri(uri)) else {
        return Details::default();
    };
    let limit = Duration::from_secs(12);
    let (chapters, video, speech) = tokio::join!(
        timeout(limit, segments(session, &key, uri)),
        timeout(limit, media(session, &key)),
        timeout(limit, text(session, id))
    );
    let speech = speech.ok().flatten();
    Details {
        chapters: chapters.ok().flatten().unwrap_or_default(),
        words: speech.as_ref().and_then(transcript),
        headings: speech.as_ref().map(headings).unwrap_or_default(),
        video: video.ok().flatten().unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::podcast::Segment;
    #[test]
    fn only_valid_chapters_for_the_requested_episode_are_clickable() {
        let chapter = |start, end| Segment {
            seek_start_ms: start,
            seek_stop_ms: end,
            title: format!("Chapter {start}"),
            ..Default::default()
        };
        let mut data = DisplaySegments {
            episode_uri: "one".into(),
            duration_ms: 28_000,
            podcast_chapters: Some(vec![]),
            segments: vec![
                chapter(-1, 15),
                chapter(0, 2000),
                chapter(0, 2),
                chapter(3000, 2000),
                chapter(2000, 25000),
                chapter(25000, 30000),
            ],
            ..Default::default()
        };
        assert!(chapter_list(data.clone(), "other").is_empty());
        let chapters = chapter_list(data.clone(), "one");
        assert_eq!(chapters.len(), 3);
        assert_eq!(chapters[2].end, 28000);
        data.podcast_chapters = None;
        assert!(chapter_list(data, "one").is_empty());
    }
    #[test]
    fn transcript_headings_have_their_own_timestamps() {
        let data = serde_json::json!({"section":[
            {"startMs":"0","title":{"title":"Introduction"}},
            {"startMs":10,"text":{"sentence":{"text":"Hello"}}},
            {"startMs":7120,"title":{"title":"Speaker 2"}}
        ]});
        assert_eq!(
            headings(&data),
            vec![(0, "Introduction".into()), (7120, "Speaker 2".into())]
        );
        assert_eq!(transcript(&data).unwrap().lines.len(), 1);
    }
}
