//! Optional LRCLIB lookup. Only song metadata goes to this service.
use crate::{account::Words, model::Track};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Match {
    track_name: String,
    artist_name: String,
    duration: Option<f64>,
    synced_lyrics: Option<String>,
    plain_lyrics: Option<String>,
}

fn timestamp(tag: &str) -> Option<u64> {
    let (minutes, rest) = tag.split_once(':')?;
    let (seconds, fraction) = rest.split_once('.').unwrap_or((rest, ""));
    let mins = minutes.parse::<u32>().ok()?;
    let secs = seconds.parse::<u32>().ok()?;
    if secs >= 60 || !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let ms = fraction
        .bytes()
        .take(3)
        .zip([100, 10, 1])
        .map(|(digit, scale)| u64::from(digit - b'0') * scale)
        .sum::<u64>();
    Some(u64::from(mins) * 60000 + u64::from(secs) * 1000 + ms)
}

fn parse_lrc(text: &str) -> Vec<(u64, String)> {
    let mut lines = vec![];
    for line in text.lines() {
        let mut rest = line.trim();
        let mut stamps = vec![];
        while let Some((tag, tail)) = rest.strip_prefix('[').and_then(|s| s.split_once(']'))
            && let Some(ms) = timestamp(tag)
        {
            stamps.push(ms);
            rest = tail.trim_start();
        }
        lines.extend(stamps.into_iter().map(|ms| (ms, rest.to_owned())));
    }
    lines.sort_by_key(|line| line.0);
    lines
}

impl Match {
    fn words(self) -> Option<Words> {
        let mut lines = parse_lrc(self.synced_lyrics.as_deref().unwrap_or_default());
        let synced = lines.iter().any(|(_, text)| !text.is_empty());
        if !synced {
            lines = self
                .plain_lyrics?
                .trim()
                .lines()
                .map(|s| (0, s.to_owned()))
                .collect();
        }
        (!lines.is_empty()).then(|| Words {
            colors: None,
            lines,
            synced,
            provider: "LRCLIB".into(),
        })
    }
}

fn best(matches: Vec<Match>, t: &Track, artist: &str) -> Option<Words> {
    let title = t.title.trim().to_lowercase();
    let artist = artist.trim().to_lowercase();
    matches
        .into_iter()
        .filter_map(|m| {
            let difference = (m.duration? - f64::from(t.seconds)).abs();
            if difference > 4.
                || m.track_name.trim().to_lowercase() != title
                || !m.artist_name.to_lowercase().contains(&artist)
            {
                return None;
            }
            let words = m.words()?;
            Some(((!words.synced, (difference * 1000.) as u32), words))
        })
        .min_by_key(|(score, _)| *score)
        .map(|(_, words)| words)
}

pub async fn lookup(http: &reqwest::Client, t: &Track) -> anyhow::Result<Option<Words>> {
    let artist = t
        .artists
        .first()
        .map(|(_, name)| name.as_str())
        .or_else(|| t.artist.split(", ").next())
        .unwrap_or_default()
        .trim();
    if t.title.is_empty() || artist.is_empty() {
        return Ok(None);
    }
    let duration = t.seconds.to_string();
    let mut params = vec![
        ("track_name", t.title.as_str()),
        ("artist_name", artist),
        ("duration", &duration),
    ];
    if !t.album.is_empty() {
        params.push(("album_name", &t.album));
    }
    let mut plain = None;
    if let Ok(response) = http
        .get("https://lrclib.net/api/get")
        .header(
            "User-Agent",
            concat!("Spotvoreny/", env!("CARGO_PKG_VERSION")),
        )
        .query(&params)
        .timeout(std::time::Duration::from_secs(5))
        .send()
        .await
    {
        if response.status() == 429 {
            response.error_for_status_ref()?;
        }
        if response.status().is_success()
            && let Ok(record) = response.json::<Match>().await
            && let Some(words) = record.words()
        {
            if words.synced && words.lines.len() > 1 {
                return Ok(Some(words));
            }
            plain = Some(words);
        }
    }
    let result = async {
        http.get("https://lrclib.net/api/search")
            .header(
                "User-Agent",
                concat!("Spotvoreny/", env!("CARGO_PKG_VERSION")),
            )
            .query(&[("track_name", t.title.as_str()), ("artist_name", artist)])
            .timeout(std::time::Duration::from_secs(8))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await
    }
    .await;
    match result {
        Ok(matches) => Ok(best(matches, t, artist).or(plain)),
        Err(_) if plain.is_some() => Ok(plain),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timestamps_and_plain_fallback() {
        assert_eq!(
            parse_lrc("[ar:test]\n[00:13.12][00:01.345] A\n[00:03.5] B\n[00:70]bad"),
            [(1345, "A".into()), (3500, "B".into()), (13120, "A".into())]
        );
        let m: Match = serde_json::from_str(r#"{"artistName":"A","trackName":"B","duration":180.5,"syncedLyrics":"[ar:A]","plainLyrics":"First\nSecond"}"#).unwrap();
        assert_eq!(m.words().unwrap().lines.len(), 2);
    }
    #[tokio::test]
    #[ignore = "requires LRCLIB"]
    async fn lookup_public_track() {
        let t = Track {
            title: "Nightcall".into(),
            artist: "Kavinsky".into(),
            seconds: 258,
            ..Default::default()
        };
        let w = lookup(&reqwest::Client::new(), &t).await.unwrap().unwrap();
        assert!(w.synced && w.lines.len() > 5);
    }
}
