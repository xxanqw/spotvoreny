//! Spotify release metadata, shared by discography cards and album pages.
use crate::account::{items, string};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Group {
    #[default]
    All,
    Albums,
    Singles,
}

impl Group {
    pub fn query(self) -> &'static str {
        match self {
            Self::All => "album,single,compilation",
            Self::Albums => "album",
            Self::Singles => "single",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Format {
    #[default]
    Album,
    Single,
    Ep,
    Compilation,
}

impl Format {
    pub fn title(self) -> &'static str {
        match self {
            Self::Album => "Альбом",
            Self::Single => "Сингл",
            Self::Ep => "EP",
            Self::Compilation => "Збірка",
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Release {
    pub format: Format,
    pub date: String,
    pub artists: Vec<(String, String)>,
    pub total: usize,
    pub label: String,
    pub rights: Vec<String>,
}

impl Release {
    pub fn from_web(v: &Value) -> Self {
        let total = v["total_tracks"]
            .as_u64()
            .or_else(|| v["tracks"]["total"].as_u64())
            .or_else(|| v["tracks"]["totalCount"].as_u64())
            .unwrap_or_default() as usize;
        let kind = v["album_type"]
            .as_str()
            .or_else(|| v["albumType"].as_str())
            .or_else(|| v["type"].as_str())
            .unwrap_or_default();
        let format = match kind.to_ascii_lowercase().as_str() {
            "ep" => Format::Ep,
            // Spotify's Web API groups EPs with singles.
            "single" if (4..=6).contains(&total) => Format::Ep,
            "single" => Format::Single,
            "compilation" => Format::Compilation,
            _ => Format::Album,
        };
        let date = v["release_date"]
            .as_str()
            .or_else(|| v["date"]["isoString"].as_str())
            .unwrap_or_default();
        let precision = match v["release_date_precision"].as_str() {
            Some("year") => 4,
            Some("month") => 7,
            _ => 10,
        };
        let artists = items(&v["artists"])
            .chain(items(&v["artists"]["items"]))
            .filter_map(|a| {
                let id = a["id"]
                    .as_str()
                    .or_else(|| a["uri"].as_str()?.strip_prefix("spotify:artist:"));
                let name = a["name"]
                    .as_str()
                    .or_else(|| a["profile"]["name"].as_str())?;
                Some((id.unwrap_or_default().into(), name.into()))
            })
            .collect();
        let mut release = Self {
            total,
            format,
            artists,
            date: date.chars().take(precision).collect(),
            label: string(&v["label"]),
            rights: vec![],
        };
        for line in items(&v["copyrights"]) {
            release.add_right(&string(&line["type"]), &string(&line["text"]));
        }
        release
    }

    pub fn add_right(&mut self, kind: &str, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let line = match kind {
            "P" | "p" => format!(
                "℗ {}",
                text.trim_start_matches('℗')
                    .trim_start_matches("(P)")
                    .trim_start_matches("(p)")
                    .trim_start()
            ),
            "C" | "c" => format!(
                "© {}",
                text.trim_start_matches('©')
                    .trim_start_matches("(C)")
                    .trim_start_matches("(c)")
                    .trim_start()
            ),
            _ => text.to_owned(),
        };
        if !self.rights.contains(&line) {
            self.rights.push(line)
        }
    }

    pub fn needs_metadata(&self) -> bool {
        matches!(self.format, Format::Single | Format::Ep)
            || ['℗', '©']
                .iter()
                .any(|&symbol| !self.rights.iter().any(|line| line.starts_with(symbol)))
    }

    pub fn supplement(&mut self, metadata: Self) {
        if matches!(metadata.format, Format::Ep | Format::Single) {
            self.format = metadata.format;
        }
        if self.label.is_empty() {
            self.label = metadata.label;
        }
        for symbol in ['℗', '©'] {
            if !self.rights.iter().any(|line| line.starts_with(symbol)) {
                self.rights.extend(
                    metadata
                        .rights
                        .iter()
                        .filter(|line| line.starts_with(symbol))
                        .cloned(),
                );
            }
        }
    }

    pub fn caption(&self) -> String {
        let year = self.date.split('-').next().unwrap_or_default();
        [year, self.format.title()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" • ")
    }

    pub fn date_text(&self) -> String {
        const MONTHS: [(&str, &str); 12] = [
            ("січень", "січня"),
            ("лютий", "лютого"),
            ("березень", "березня"),
            ("квітень", "квітня"),
            ("травень", "травня"),
            ("червень", "червня"),
            ("липень", "липня"),
            ("серпень", "серпня"),
            ("вересень", "вересня"),
            ("жовтень", "жовтня"),
            ("листопад", "листопада"),
            ("грудень", "грудня"),
        ];
        let mut parts = self.date.split('-');
        let year = parts.next().unwrap_or_default();
        let Some(month) = parts
            .next()
            .and_then(|v| v.parse::<usize>().ok())
            .and_then(|v| v.checked_sub(1))
            .and_then(|i| MONTHS.get(i))
        else {
            return year.to_owned();
        };
        if let Some(day @ 1..=31) = parts.next().and_then(|v| v.parse::<u8>().ok()) {
            format!("{day} {} {year} р.", month.1)
        } else {
            format!("{} {year} р.", month.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn librespot_fills_missing_rights_and_identifies_short_eps() {
        let mut r = Release::from_web(&json!({"album_type":"single","total_tracks":3,
            "copyrights":[{"type":"C","text":"(c) 2025 Artist"}]}));
        assert!(r.needs_metadata());
        r.supplement(Release {
            format: Format::Ep,
            label: "Label".into(),
            rights: vec!["© Other".into(), "℗ 2025 Label".into()],
            ..Default::default()
        });
        assert_eq!(r.format, Format::Ep);
        assert_eq!(r.label, "Label");
        assert_eq!(r.rights, ["© 2025 Artist", "℗ 2025 Label"]);
    }

    #[test]
    fn release_types_dates_and_rights() {
        let r = Release::from_web(&json!({"album_type":"single","total_tracks":5,
            "release_date":"2025-11-06","copyrights":[{"type":"P","text":"(P) 2025 Label"},
            {"type":"C","text":"© 2025 Artist"},{"type":"C","text":"2025 Artist"}]}));
        assert_eq!(r.caption(), "2025 • EP");
        assert_eq!(r.date_text(), "6 листопада 2025 р.");
        assert_eq!(r.rights, ["℗ 2025 Label", "© 2025 Artist"]);
        for (kind, tracks, expected) in [
            ("single", 2, Format::Single),
            ("EP", 3, Format::Ep),
            ("album", 5, Format::Album),
            ("compilation", 12, Format::Compilation),
        ] {
            assert_eq!(
                Release::from_web(&json!({"album_type":kind,"total_tracks":tracks})).format,
                expected
            );
        }
        for (precision, expected) in [
            ("year", "2020"),
            ("month", "лютий 2020 р."),
            ("day", "29 лютого 2020 р."),
        ] {
            assert_eq!(
                Release::from_web(
                    &json!({"release_date":"2020-02-29","release_date_precision":precision})
                )
                .date_text(),
                expected
            );
        }
    }
}
