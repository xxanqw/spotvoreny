use crate::{
    playback::{Panel, Setting},
    tr,
};
use serde::{Deserialize, Serialize};

pub type Gains = [f32; 6];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Preset {
    pub name: String,
    pub gains: Gains,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Dialog {
    Picker,
    Save,
    Replace(usize),
    Delete(usize),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Choice {
    BuiltIn(usize),
    Saved(usize),
}

// Gain in dB at 60, 150, 400, 1000, 2400 and 15000 Hz.
pub fn builtins() -> [(&'static str, Gains); 22] {
    [
        (tr::eq_flat(), [0, 0, 0, 0, 0, 0]),
        (tr::eq_acoustic(), [3, 2, 0, 2, 3, 2]),
        (tr::eq_bass_booster(), [6, 4, 2, 0, 0, 0]),
        (tr::eq_bass_reducer(), [-6, -4, -2, 0, 0, 0]),
        (tr::eq_classical(), [3, 2, 0, -1, 1, 4]),
        (tr::eq_dance(), [5, 4, 0, -2, 2, 3]),
        (tr::eq_deep(), [6, 3, 1, -1, -2, -3]),
        (tr::eq_electronic(), [4, 3, -1, 0, 2, 5]),
        (tr::eq_hiphop(), [5, 4, 0, 1, 2, 1]),
        (tr::eq_jazz(), [3, 1, -1, 1, 2, 3]),
        (tr::eq_latin(), [4, 2, 0, 0, 2, 4]),
        (tr::eq_loudness(), [6, 3, 0, -1, 1, 5]),
        (tr::eq_lounge(), [0, 2, 3, 2, 0, -2]),
        (tr::eq_piano(), [1, 2, 1, 0, 3, 2]),
        (tr::eq_pop(), [-1, 1, 3, 4, 2, 0]),
        (tr::eq_rnb(), [4, 3, 1, 2, 1, 2]),
        (tr::eq_rock(), [4, 2, -2, 0, 3, 4]),
        (tr::eq_small_speakers(), [-4, 4, 3, 0, 1, 2]),
        (tr::eq_spoken_word(), [-5, -2, 1, 3, 4, -2]),
        (tr::eq_treble_booster(), [0, 0, 0, 1, 3, 6]),
        (tr::eq_treble_reducer(), [0, 0, 0, -1, -3, -6]),
        (tr::eq_vocal_booster(), [-2, -1, 1, 3, 4, 1]),
    ]
    .map(|(name, gains): (_, [i8; 6])| (name, gains.map(f32::from)))
}

fn valid(gains: Gains) -> bool {
    gains.iter().all(|v| (-12.0..=12.0).contains(v))
}

impl Panel {
    pub fn gains(&self) -> Option<Gains> {
        let mut gains = [f32::NAN; 6];
        for &setting in &self.draft {
            if let Setting::Gain(i, gain) = setting {
                *gains.get_mut(i)? = gain;
            }
        }
        valid(gains).then_some(gains)
    }

    pub fn apply_preset(&mut self, gains: Gains) -> bool {
        if self.pending.is_some()
            || !valid(gains)
            || self.gains().is_none()
            || !self
                .draft
                .iter()
                .any(|s| matches!(s, Setting::Equalizer(_)))
        {
            return false;
        }
        self.error = None;
        self.edit(Setting::Equalizer(true));
        for (i, gain) in gains.into_iter().enumerate() {
            self.edit(Setting::Gain(i, gain));
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::Settings, playback};

    #[test]
    fn presets_change_only_the_eq_draft() {
        let mut panel = Panel::default();
        panel.load(playback::Settings::demo());
        panel.edit(Setting::Quality(5));
        let curves = builtins();
        for (i, &(name, gains)) in curves.iter().enumerate() {
            assert!(!name.is_empty());
            assert!(curves[..i].iter().all(|(_, other)| *other != gains));
            assert!(panel.apply_preset(gains));
            assert_eq!(panel.gains(), Some(gains));
            assert!(panel.draft.contains(&Setting::Equalizer(true)));
            assert!(panel.draft.contains(&Setting::Quality(5)));
            assert_eq!(panel.saved.fields, playback::Settings::demo().fields);
        }
        let previous = panel.draft.clone();
        assert!(!panel.apply_preset([13.; 6]));
        panel.pending = Some(42);
        assert!(!panel.apply_preset([0.; 6]));
        assert_eq!(panel.draft, previous);
        panel.pending = None;
        panel.draft.pop();
        assert_eq!(panel.gains(), None);
        assert!(!panel.apply_preset([0.; 6]));
    }

    #[test]
    fn saved_presets_roundtrip_in_local_settings() {
        let mut settings: Settings = serde_json::from_str(r#"{"dense":true}"#).unwrap();
        assert!(settings.eq_presets.is_empty());
        settings.eq_presets.push(Preset {
            name: "Мій звук 🎧".into(),
            gains: [-12., -3.5, 0., 1., 0.25, 12.],
        });
        let saved = serde_json::to_vec_pretty(&settings).unwrap();
        let loaded: Settings = serde_json::from_slice(&saved).unwrap();
        assert!(loaded.dense);
        assert_eq!(loaded.eq_presets, settings.eq_presets);
    }
}
