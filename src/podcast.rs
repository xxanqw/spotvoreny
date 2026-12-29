//! Podcast data shared by show pages, search, the library and Spotify Connect.
mod details;
pub use details::{Chapter, Details, fetch};
pub mod video;

use crate::{
    account::{Words, art, string},
    catalog::Item,
    model::Track,
    share,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Latest {
    Play,
    Queue,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    Watch,
    Transcript,
    Chapters,
    Jump(u64),
    Tab(Tab),
    ExpandDescription,
    Retry,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Tab {
    #[default]
    Description,
    Transcript,
    Chapters,
}

#[derive(Default)]
pub struct View {
    pub tab: Tab,
    pub expanded: bool,
    pub follow: bool,
    pub active_line: Option<usize>,
    pub transcript: Option<gpui::ListState>,
    pub filter: Filter,
    pub oldest_first: bool,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Filter {
    #[default]
    All,
    Unplayed,
    InProgress,
}
impl Filter {
    pub fn label(self) -> &'static str {
        use crate::i18n as tr;
        match self {
            Self::All => tr::episodes(),
            Self::Unplayed => tr::unplayed(),
            Self::InProgress => tr::in_progress(),
        }
    }

    pub fn includes(self, track: &Track) -> bool {
        let detail = track.episode.as_deref();
        let finished = detail.is_some_and(|e| e.finished);
        let progress = detail.and_then(|e| e.resume_ms).unwrap_or(0);
        match self {
            Self::All => true,
            Self::Unplayed => !finished && progress == 0,
            Self::InProgress => !finished && progress > 0 && progress < track.duration_ms(),
        }
    }
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Episode {
    pub description: String,
    pub resume_ms: Option<u64>,
    pub finished: bool,
}

pub fn episode(v: &Value, parent: Option<&Item>) -> Option<Track> {
    let v = v.get("episode").filter(|e| e.is_object()).unwrap_or(v);
    let uri = v["uri"].as_str()?;
    let ("episode", _) = share::parts(uri)? else {
        return None;
    };
    let show = &v["show"];
    let show_uri = parent
        .map(|s| s.uri.as_str())
        .or_else(|| show["uri"].as_str())
        .filter(|s| matches!(share::parts(s), Some(("show", _))))
        .unwrap_or_default();
    let mut image = art(&v["images"]);
    if image.is_empty() {
        image = parent
            .map(|s| s.image.clone())
            .unwrap_or_else(|| art(&show["images"]));
    }
    let duration = v["duration_ms"].as_u64().unwrap_or_default();
    let point = &v["resume_point"];
    let release_date = string(&v["release_date"]);
    Some(Track {
        uri: uri.into(),
        title: string(&v["name"]),
        explicit: v["explicit"].as_bool(),
        artist: parent
            .map(|s| s.name.clone())
            .unwrap_or_else(|| string(&show["name"])),
        album_uri: show_uri.into(),
        album: release_date.clone(),
        release_date,
        image,
        episode: Some(Box::new(Episode {
            description: v["html_description"]
                .as_str()
                .filter(|text| !text.trim().is_empty())
                .map(crate::metadata::plain_text)
                .unwrap_or_else(|| string(&v["description"])),
            resume_ms: point["resume_position_ms"]
                .as_u64()
                .map(|ms| ms.min(duration)),
            finished: point["fully_played"] == true,
        })),
        ..Track::with_duration_ms(duration)
    })
}

// Soloist calls a show's name "album". The episode table uses that column
// for the release date and renders the show under the episode title.
pub fn merge_episode(t: &mut Track, previous: &mut Track) {
    if t.episode.is_none() {
        if !previous.artist.is_empty() {
            t.artist = std::mem::take(&mut previous.artist);
        } else if t.artist.is_empty() {
            t.artist = std::mem::take(&mut t.album);
        }
        t.album = previous.release_date.clone();
        t.episode = previous.episode.take();
    } else if let (Some(next), Some(old)) = (&mut t.episode, &mut previous.episode) {
        if next.description.is_empty() {
            next.description = std::mem::take(&mut old.description);
        }
        if next.resume_ms.is_none() && !next.finished {
            next.resume_ms = old.resume_ms;
            next.finished = old.finished;
        }
    }
}

pub fn transcript(data: &Value) -> Option<Words> {
    let data = data.get("transcript").unwrap_or(data);
    let sections = data
        .get("section")
        .or_else(|| data.get("sections"))?
        .as_array()?;
    let mut lines: Vec<(u64, String)> = Vec::new();
    let mut synced = true;
    for section in sections {
        let text = &section["text"];
        let Some(sentence) = text["sentence"]["text"]
            .as_str()
            .or_else(|| text["sentence"].as_str())
            .or_else(|| section["sentence"]["text"].as_str())
            .or_else(|| text.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            // Chapter markers and non-speech sections have no sentence.
            continue;
        };
        let start = text["sentence"]
            .get("startMs")
            .or_else(|| section["sentence"].get("startMs"))
            .or_else(|| section.get("startMs"))
            .or_else(|| section.get("startTimeMs"))
            .and_then(|ms| ms.as_u64().or_else(|| ms.as_str()?.parse().ok()));
        // Protobuf JSON can omit the first, zero-valued timestamp. If later
        // text has no reliable position, still let the reader scroll through it.
        synced &= start.is_some() || lines.is_empty();
        let ms = start.unwrap_or_default();
        if let Some((last, line)) = lines.last_mut() {
            synced &= ms >= *last;
            if synced && ms == *last {
                line.push(' ');
                line.push_str(sentence);
                continue;
            }
        }
        lines.push((ms, sentence.into()));
    }
    (!lines.is_empty()).then_some(Words {
        colors: None,
        synced,
        lines,
        provider: "Spotify".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn catalog_and_connect_preserve_show_metadata_and_resume_position() {
        let row = json!({
            "uri": "spotify:episode:0000000000000000000001", "name": "Interview",
            "duration_ms": 32502, "release_date": "2026-03-04", "description": "A discussion",
            "resume_point": {"resume_position_ms": 14992, "fully_played": false},
            "show": {"uri": "spotify:show:0000000000000000000002", "name": "Stories", "images": [{"url":"cover"}]}
        });
        let mut saved = episode(&json!({"episode": row}), None).unwrap();
        assert_eq!(saved.album_uri, row["show"]["uri"]);
        assert_eq!(saved.image, "cover");
        assert_eq!(saved.duration_ms(), 32502);
        let mut update = Track {
            album: "Stories".into(),
            ..Default::default()
        };
        merge_episode(&mut update, &mut saved);
        let details = update.episode.unwrap();
        assert_eq!(update.artist, "Stories");
        assert_eq!(update.album, "2026-03-04");
        assert_eq!(details.description, "A discussion");
        assert_eq!(details.resume_ms, Some(14992));
        assert!(episode(&json!({"uri":"spotify:track:0000000000000000000001"}), None).is_none());
    }

    #[test]
    fn transcript_skips_chapters_and_preserves_millisecond_timing() {
        let words = transcript(&json!({"section":[
            {"startMs":0, "title":{"title":"Introduction"}},
            {"text":{"sentence":{"text":" First "}}},
            {"startMs":"2000", "text":{"sentence":{"startMs":"2356", "text":"Second"}}},
            {"startMs":2356, "text":{"sentence":{"text":"sentence."}}}
        ]}))
        .unwrap();
        assert!(words.synced);
        assert_eq!(
            words.lines,
            [(0, "First".into()), (2356, "Second sentence.".into())]
        );
    }

    #[test]
    fn transcript_never_seeks_with_invalid_timestamps() {
        for start in [json!(-1), Value::Null, json!("bad"), json!(500)] {
            let words = transcript(&json!({"section":[
                {"startMs":1000, "text":"First"}, {"startMs":start,"text":"Second"}
            ]}))
            .unwrap();
            assert!(!words.synced);
            assert_eq!(words.lines.len(), 2);
        }
        assert!(transcript(&json!({"section":[{"title":"Intro"}]})).is_none());
    }
}
