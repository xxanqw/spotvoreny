//! Optional Spotify playlist columns. The worker reduces full-resolution
//! three-band envelopes before sending them across the metadata pipe.
use crate::{
    account::track_id,
    i18n as tr,
    model::{Sort, Track},
};
use anyhow::{Result, ensure};
use librespot_core::Session;
use librespot_protocol::{
    extended_metadata::{BatchedEntityRequest, EntityRequest, ExtensionQuery},
    extension_kind::ExtensionKind,
    metadata,
};
use protobuf::{EnumOrUnknown, Message};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::wire::mix::{AudioAttributes, ThreeBandWaveforms};

#[derive(Debug, Copy, Clone, Serialize, Deserialize, Eq, PartialEq)]
pub enum Column {
    Album,
    AddedBy,
    Added,
    Bpm,
    Key,
    Waveform,
    Released,
    Plays,
    Duration,
}
impl Column {
    pub const ALL: [Self; 9] = [
        Self::Album,
        Self::AddedBy,
        Self::Added,
        Self::Bpm,
        Self::Key,
        Self::Waveform,
        Self::Released,
        Self::Plays,
        Self::Duration,
    ];
    pub fn sort(self) -> Option<Sort> {
        Some(match self {
            Self::Album => Sort::Album,
            Self::Added => Sort::Date,
            Self::AddedBy => Sort::AddedBy,
            Self::Bpm => Sort::Bpm,
            Self::Key => Sort::Key,
            Self::Released => Sort::Released,
            Self::Plays => Sort::Plays,
            Self::Duration => Sort::Duration,
            Self::Waveform => return None,
        })
    }
    pub fn name(self) -> &'static str {
        self.sort().map(Sort::name).unwrap_or_else(tr::waveform)
    }
    pub fn part(self) -> Option<Part> {
        match self {
            Self::Bpm | Self::Key => Some(Part::Attributes),
            Self::Waveform => Some(Part::Waveform),
            Self::Released => Some(Part::Release),
            _ => None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Columns(pub Vec<Column>);
impl Default for Columns {
    fn default() -> Self {
        Self(vec![Column::Album, Column::Added, Column::Duration])
    }
}
impl Columns {
    pub fn toggle(&mut self, c: Column) {
        if self.0.contains(&c) {
            self.0.retain(|v| *v != c)
        } else {
            self.0.push(c)
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Part {
    Attributes,
    Waveform,
    Release,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Request {
    pub part: Part,
    pub uris: Vec<String>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Attributes {
    pub bpm: Option<u16>,
    pub key: Option<(String, u32)>,
}
#[derive(Clone, Serialize, Deserialize)]
pub enum Data {
    Attributes(Attributes),
    Waveform(Vec<[u8; 3]>),
    Release(String),
}
pub type Rows = Vec<(String, Data)>;
#[derive(Default)]
pub struct Library {
    pub attrs: HashMap<String, Attributes>,
    pub waves: HashMap<String, Vec<[u8; 3]>>,
    dates: HashMap<String, String>,
}
impl Library {
    pub fn extend(&mut self, rows: Rows) {
        for (uri, data) in rows {
            match data {
                Data::Attributes(a) => {
                    self.attrs.insert(uri, a);
                }
                Data::Waveform(w) => {
                    self.waves.insert(uri, w);
                }
                Data::Release(d) => {
                    self.dates.insert(uri, d);
                }
            }
        }
    }
    pub fn release<'a>(&'a self, t: &'a Track) -> &'a str {
        if t.release_date.is_empty() {
            self.dates.get(&t.uri).map_or("", String::as_str)
        } else {
            &t.release_date
        }
    }
    pub fn missing(&self, part: Part, t: &Track) -> bool {
        match part {
            Part::Attributes => !self.attrs.contains_key(&t.uri),
            Part::Waveform => !self.waves.contains_key(&t.uri),
            Part::Release => t.release_date.is_empty() && !self.dates.contains_key(&t.uri),
        }
    }
}

impl Part {
    fn kind(self) -> EnumOrUnknown<ExtensionKind> {
        match self {
            Self::Attributes => EnumOrUnknown::from_i32(222), // AUDIO_ATTRIBUTES_V2
            Self::Waveform => EnumOrUnknown::from_i32(237),   // THREEBAND_WAVEFORMS
            Self::Release => ExtensionKind::TRACK_V4.into(),
        }
    }
    fn decode(self, bytes: &[u8]) -> Result<Data> {
        match self {
            Self::Attributes => {
                let a = AudioAttributes::parse_from_bytes(bytes)?;
                let k = &a.key.camelot;
                let key = k
                    .value
                    .strip_suffix(['A', 'B'])
                    .and_then(|n| n.parse::<u8>().ok())
                    .filter(|n| (1..=12).contains(n))
                    .map(|_| {
                        (
                            k.value.clone(),
                            k.color
                                .strip_prefix('#')
                                .filter(|v| v.len() == 6)
                                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                                .unwrap_or(0xdddddd),
                        )
                    });
                let bpm = (1.0..=999.0).contains(&a.bpm).then(|| a.bpm.round() as u16);
                Ok(Data::Attributes(Attributes { bpm, key }))
            }
            Self::Waveform => {
                let w = ThreeBandWaveforms::parse_from_bytes(bytes)?;
                Ok(Data::Waveform(preview([&w.lows, &w.mids, &w.highs])))
            }
            Self::Release => {
                let t = metadata::Track::parse_from_bytes(bytes)?;
                let date = &t.album.date;
                let mut s = String::new();
                if let Some(y) = date.year.filter(|v| (1..=9999).contains(v)) {
                    s = format!("{y:04}");
                    if let Some(m) = date.month.filter(|v| (1..=12).contains(v)) {
                        s.push_str(&format!("-{m:02}"));
                        if let Some(d) = date.day.filter(|v| (1..=31).contains(v)) {
                            s.push_str(&format!("-{d:02}"))
                        }
                    }
                }
                Ok(Data::Release(s))
            }
        }
    }
}

// One common scale preserves relative strength across the three bands.
fn preview(bands: [&[i32]; 3]) -> Vec<[u8; 3]> {
    let n = bands.iter().map(|b| b.len()).min().unwrap_or(0);
    let count = n.min(180);
    let peaks: Vec<_> = (0..count)
        .map(|i| {
            bands.map(|b| {
                b[i * n / count..(i + 1) * n / count]
                    .iter()
                    .copied()
                    .max()
                    .unwrap_or(0)
                    .max(0)
            })
        })
        .collect();
    let scale = peaks.iter().flatten().copied().max().unwrap_or(1).max(1) as f32;
    peaks
        .into_iter()
        .map(|p| p.map(|v| (v as f32 * 255. / scale).round() as u8))
        .collect()
}

pub const BATCH_SIZE: usize = 24;
pub async fn fetch(session: &Session, request: Request) -> Result<crate::catalog::Batch> {
    ensure!(
        (1..=BATCH_SIZE).contains(&request.uris.len())
            && request.uris.iter().all(|u| track_id(u).is_some())
    );
    let kind = request.part.kind();
    let query = BatchedEntityRequest {
        entity_request: request
            .uris
            .iter()
            .map(|uri| EntityRequest {
                entity_uri: uri.clone(),
                query: vec![ExtensionQuery {
                    extension_kind: kind,
                    ..Default::default()
                }],
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    let reply = session.spclient().get_extended_metadata(query).await?;
    let mut batch = crate::catalog::Batch::default();
    for group in reply.extended_metadata {
        if group.extension_kind != kind {
            continue;
        }
        for row in group.extension_data {
            if !request.uris.contains(&row.entity_uri) {
                continue;
            }
            // Negative results are explicit. Do not retry an unavailable track every frame.
            let bytes = match row.header.status_code {
                200 => row.extension_data.value.as_slice(),
                404 | 204 => &[],
                _ => continue,
            };
            batch
                .mix
                .push((row.entity_uri, request.part.decode(bytes)?));
        }
    }
    Ok(batch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Player;
    #[test]
    fn properties_are_independent_and_sort_with_missing_last() {
        let mut player = Player::demo();
        for (i, key, bpm, release) in [(0, "10A", 95, "2025"), (1, "2B", 123, "2024-06-01")] {
            let uri = format!("spotify:track:{i:022}");
            player.tracks[i].uri = uri.clone();
            let mut a = AudioAttributes {
                bpm: bpm as f64,
                ..Default::default()
            };
            a.key
                .mut_or_insert_default()
                .camelot
                .mut_or_insert_default()
                .value = key.into();
            player.catalog.mix.extend(vec![
                (
                    uri.clone(),
                    Part::Attributes
                        .decode(&a.write_to_bytes().unwrap())
                        .unwrap(),
                ),
                (uri, Data::Release(release.into())),
            ]);
        }
        let sorted = |sort, desc| player.filter_ids(vec![2, 0, 1], "", sort, desc);
        assert_eq!(sorted(Sort::Bpm, false), [0, 1, 2]);
        assert_eq!(sorted(Sort::Bpm, true), [1, 0, 2]);
        assert_eq!(sorted(Sort::Key, false), [1, 0, 2]);
        assert_eq!(sorted(Sort::Released, false), [0, 1, 2]);
        assert_eq!(sorted(Sort::Released, true), [1, 0, 2]);
    }
    #[test]
    fn envelope_preserves_transients_and_ignores_missing_bands() {
        let mut lows = vec![0; 1000];
        lows[999] = 100;
        let mids = vec![50; 1000];
        let highs = vec![0; 1000];
        let samples = preview([&lows, &mids, &highs]);
        assert_eq!(samples.len(), 180);
        assert_eq!(samples[179], [255, 128, 0]);
        assert_eq!(samples[0], [0, 128, 0]);
        assert!(preview([&lows, &mids, &[]]).is_empty());
    }
}
