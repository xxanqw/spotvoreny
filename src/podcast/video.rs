//! Only a clear, video-only rendition belonging to this exact Spotify episode
//! can be sent to the decoder. Signed CDN URLs never go into the library cache.
use crate::share;
use librespot_core::Session;
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Default, Serialize, Deserialize)]
pub enum Source {
    Native(Box<Manifest>),
    Spotify,
    #[default]
    Missing,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Manifest {
    bases: Vec<String>,
    init: String,
    media: String,
    pub step_ms: u64,
    pub duration_ms: u64,
    profiles: Vec<Profile>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
struct Profile {
    id: u32,
    height: u32,
}

fn trusted(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port_or_known_default() == Some(443)
        && matches!(
            url.domain(),
            Some("video-fa.scdn.co" | "video-cf.spotifycdn.com" | "video-ak.spotifycdn.com")
        )
}

impl Manifest {
    fn parse(value: &Value, duration_ms: u64) -> Option<Self> {
        let [content] = value["contents"].as_array()?.as_slice() else {
            return None;
        };
        // Unsupported or protected editions stay with the official player.
        if !content["encryption_infos"].as_array()?.is_empty()
            || content["start_time_millis"].as_u64()? != 0
            || value["end_time_millis"].as_u64()?.abs_diff(duration_ms) > 3_000
        {
            return None;
        }
        let duration_ms = content["end_time_millis"].as_u64()?;
        let step = content["segment_length"].as_u64()?;
        if !(1..=30).contains(&step) || !(1..=86_400_000).contains(&duration_ms) {
            return None;
        }
        let bases: Vec<_> = value["base_urls"]
            .as_array()?
            .iter()
            .filter_map(|base| Url::parse(base.as_str()?).ok())
            .filter(|url| trusted(url) && url.path().ends_with('/'))
            .take(3)
            .map(Into::into)
            .collect();
        let profiles: Vec<_> = content["profiles"]
            .as_array()?
            .iter()
            .filter_map(|p| {
                let width = p["video_width"].as_u64()?;
                let height = p["video_height"].as_u64()?;
                if p["mime_type"] != "video/mp4"
                    || p["file_type"] != "mp4"
                    || !p["video_codec"].as_str()?.starts_with("avc1.")
                    || !p["encryption_info"].is_null()
                    || p["encrypted"] == true
                    || !(1..=1280).contains(&width)
                    || !(1..=720).contains(&height)
                {
                    return None;
                }
                Some(Profile {
                    id: p["id"].as_u64()?.try_into().ok()?,
                    height: height as u32,
                })
            })
            .collect();
        let init = value["initialization_template"].as_str()?;
        let media = value["segment_template"].as_str()?;
        if bases.is_empty()
            || profiles.is_empty()
            || !media.contains("{{segment_timestamp}}")
            || [init, media]
                .iter()
                .any(|t| t.len() > 16_384 || !t.contains("{{profile_id}}") || t.starts_with('/'))
        {
            return None;
        }
        let manifest = Self {
            bases,
            init: init.into(),
            media: media.into(),
            step_ms: step * 1000,
            duration_ms,
            profiles,
        };
        manifest.url(0, 360, None)?;
        manifest.url(0, 360, Some(0))?;
        Some(manifest)
    }

    pub fn url(&self, mirror: usize, height: u32, at: Option<u64>) -> Option<Url> {
        let base = Url::parse(self.bases.get(mirror)?).ok()?;
        let profile = self
            .profiles
            .iter()
            .min_by_key(|p| (p.height.abs_diff(height), p.height))?;
        let path = match at {
            Some(ms) if ms < self.duration_ms && ms.is_multiple_of(self.step_ms) => self
                .media
                .replace("{{segment_timestamp}}", &(ms / 1000).to_string()),
            Some(_) => return None,
            None => self.init.clone(),
        }
        .replace("{{profile_id}}", &profile.id.to_string())
        .replace("{{file_type}}", "mp4");
        let url = base.join(&path).ok()?;
        (trusted(&url)
            && url.origin() == base.origin()
            && url.path().starts_with(base.path())
            && !path.contains("{{"))
        .then_some(url)
    }

    pub fn start(&self, ms: u64) -> u64 {
        ms.min(self.duration_ms - 1) / self.step_ms * self.step_ms
    }
}

pub(super) async fn source(
    session: &Session,
    info: &librespot_protocol::metadata::Episode,
) -> Source {
    let Some(video) = info.video.first() else {
        return Source::Missing;
    };
    let id = video.file_id();
    if id.len() == 16 && info.duration() > 0 {
        let id = id.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let path = format!("/manifests/v6/json/sources/{id}");
        if let Ok(bytes) = session
            .spclient()
            .request_as_json(&reqwest::Method::GET, &path, None, None)
            .await
            && let Ok(data) = serde_json::from_slice::<Value>(&bytes)
            && let Some(manifest) = Manifest::parse(&data, info.duration() as u64)
        {
            return Source::Native(Box::new(manifest));
        }
    }
    Source::Spotify
}

pub fn browser_url(uri: &str, ms: u64) -> Option<String> {
    let ("episode", id) = share::parts(uri)? else {
        return None;
    };
    Some(format!(
        "https://open.spotify.com/embed/episode/{id}/video?t={}",
        ms / 1_000
    ))
}

#[cfg(test)]
fn example() -> Value {
    serde_json::json!({
        "base_urls":["https://video-fa.scdn.co/public/","https://unrelated.example/"],
        "initialization_template":"v1/{{profile_id}}/inits/{{file_type}}",
        "segment_template":"v1/{{profile_id}}/{{segment_timestamp}}.{{file_type}}",
        "end_time_millis":17800,
        "contents":[{"encryption_infos":[],"segment_length":4,"start_time_millis":0,"end_time_millis":17800,
            "profiles":[
                {"id":5,"mime_type":"audio/mp4","file_type":"mp4","audio_codec":"aac"},
                {"id":4,"mime_type":"video/mp4","file_type":"mp4","video_codec":"avc1.4d401e","video_width":568,"video_height":320},
                {"id":2,"mime_type":"video/mp4","file_type":"mp4","video_codec":"avc1.4d401f","video_width":1280,"video_height":720},
                {"id":1,"mime_type":"video/mp4","file_type":"mp4","video_codec":"avc1.4d402a","video_width":1920,"video_height":1080}
            ]
        }]
    })
}

#[cfg(test)]
pub(crate) fn fixture() -> Box<Manifest> {
    Box::new(Manifest::parse(&example(), 17800).unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn exact_boundaries_and_last_segment_use_seconds_and_an_appropriate_video_only_rendition() {
        let v = fixture();
        assert_eq!(v.start(7_999), 4000);
        assert_eq!(v.start(8_000), 8000);
        assert_eq!(v.start(u64::MAX), 16000);
        assert_eq!(
            v.url(0, 320, None).unwrap().path(),
            "/public/v1/4/inits/mp4"
        );
        assert_eq!(
            v.url(0, 720, Some(8000)).unwrap().path(),
            "/public/v1/2/8.mp4"
        );
        assert!(v.url(0, 720, Some(8500)).is_none());
        assert!(v.url(1, 720, None).is_none());
        assert!(browser_url("spotify:episode:invalid", 0).is_none());
    }
    #[test]
    fn protected_editions_mismatched_clocks_and_untrusted_redirects_are_not_native_streams() {
        for (field, val) in [
            ("encryption_infos", json!([{}])),
            ("segment_length", json!(0)),
            ("start_time_millis", json!(1500)),
            ("profiles", json!([])),
        ] {
            let mut v = example();
            v["contents"][0][field] = val;
            assert!(Manifest::parse(&v, 17800).is_none());
        }
        for path in [
            "https://example.com/{{profile_id}}",
            "//localhost/{{profile_id}}",
            "../x/{{profile_id}}",
            "http://video-fa.scdn.co/public/{{profile_id}}",
        ] {
            let mut v = example();
            v["initialization_template"] = json!(path);
            assert!(Manifest::parse(&v, 17800).is_none());
        }
        assert!(Manifest::parse(&example(), 65_000).is_none());
    }
}
