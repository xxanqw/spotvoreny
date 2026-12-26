//! Spotify Connect playback preferences. Only explicit changes are sent.
//! Soloist owns the audio stream. Never modify its on-disk settings cache.
use crate::wire::playback as pb;
use anyhow::{Context, Result, ensure};
use librespot_core::Session;
use protobuf::Message;
use serde::{Deserialize, Serialize};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const QUALITY: i32 = 1;
const DISABLE_SMART_SHUFFLE: i32 = 6;
const GAPLESS: i32 = 9;
const CROSSFADE: i32 = 10;
const DURATION: i32 = 11;
const NORMALIZE: i32 = 12;
const EQUALIZER: i32 = 14;
const FIRST_GAIN: i32 = 15;
const LAST_GAIN: i32 = 20;
const MAX_QUALITY: i32 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Setting {
    Quality(i32),
    Normalize(bool),
    Equalizer(bool),
    Gain(usize, f32),
    Gapless(bool),
    Crossfade(bool),
    DurationMs(i32),
    SmartShuffle(bool),
}

impl Setting {
    fn id(self) -> i32 {
        match self {
            Self::Quality(_) => QUALITY,
            Self::Normalize(_) => NORMALIZE,
            Self::Equalizer(_) => EQUALIZER,
            Self::Gain(band, _) => FIRST_GAIN + band as i32,
            Self::Gapless(_) => GAPLESS,
            Self::Crossfade(_) => CROSSFADE,
            Self::DurationMs(_) => DURATION,
            Self::SmartShuffle(_) => DISABLE_SMART_SHUFFLE,
        }
    }
    fn account(self) -> bool {
        matches!(
            self,
            Self::SmartShuffle(_) | Self::Gapless(_) | Self::Crossfade(_) | Self::DurationMs(_)
        )
    }
    fn valid(self) -> bool {
        match self {
            Self::Quality(q) => (0..=MAX_QUALITY).contains(&q),
            Self::Gain(i, g) => i < 6 && (-12.0..=12.0).contains(&g),
            Self::DurationMs(ms) => (0..=12000).contains(&ms),
            _ => true,
        }
    }
    fn decode(f: &pb::Field) -> Option<Self> {
        if f.cleared() {
            return None;
        }
        let v = f.value.as_ref()?;
        let setting = match f.id() {
            QUALITY if v.has_integer() => Self::Quality(v.integer()),
            NORMALIZE if v.has_flag() => Self::Normalize(v.flag()),
            EQUALIZER if v.has_flag() => Self::Equalizer(v.flag()),
            FIRST_GAIN..=LAST_GAIN if v.has_gain() => {
                Self::Gain((f.id() - FIRST_GAIN) as usize, v.gain())
            }
            GAPLESS if v.has_flag() => Self::Gapless(v.flag()),
            CROSSFADE if v.has_flag() => Self::Crossfade(v.flag()),
            DURATION if v.has_integer() => Self::DurationMs(v.integer()),
            DISABLE_SMART_SHUFFLE if v.has_flag() => Self::SmartShuffle(!v.flag()),
            _ => return None,
        };
        setting.valid().then_some(setting)
    }
    fn encode(self, now: i64) -> pb::Field {
        let mut v = pb::Value::new();
        match self {
            Self::Quality(q) | Self::DurationMs(q) => v.set_integer(q),
            Self::Gain(_, g) => v.set_gain(g),
            Self::SmartShuffle(on) => v.set_flag(!on),
            Self::Gapless(on) | Self::Crossfade(on) | Self::Normalize(on) | Self::Equalizer(on) => {
                v.set_flag(on)
            }
        }
        let mut f = pb::Field::new();
        f.set_id(self.id());
        f.set_changed_at_ms(now);
        f.value = Some(v).into();
        f
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub device: String,
    pub fields: Vec<Setting>,
}
impl Settings {
    fn decode(id: String, response: pb::Settings) -> Result<Self> {
        let target = response
            .device_settings
            .iter()
            .find(|s| s.device.descriptor.device_id() == id)
            .context("device missing")?;
        let mut fields = Vec::new();
        for (account, list) in [(false, &target.fields), (true, &response.user_settings)] {
            fields.extend(
                list.iter()
                    .filter_map(Setting::decode)
                    .filter(|s| s.account() == account),
            );
        }
        ensure!(!fields.is_empty(), "no supported preferences");
        fields.sort_by_key(|s| s.id());
        Ok(Self { device: id, fields })
    }

    pub fn demo() -> Self {
        use Setting::*;
        let mut fields = vec![
            Quality(4),
            SmartShuffle(true),
            Gapless(true),
            Crossfade(false),
            DurationMs(5000),
            Normalize(true),
            Equalizer(false),
        ];
        fields.extend((0..6).map(|i| Gain(i, 0.)));
        Self {
            device: String::new(),
            fields,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Action {
    Reload,
    Edit(Setting),
    ResetEq,
    Cancel,
    Save,
}
#[derive(Default)]
pub struct Panel {
    pub saved: Settings,
    pub draft: Vec<Setting>,
    pub pending: Option<u64>,
    pub error: Option<&'static str>,
}
impl Panel {
    pub fn load(&mut self, settings: Settings) {
        self.draft = settings.fields.clone();
        self.saved = settings;
        self.error = None;
    }
    // Account and device updates are separate RPCs. Keep only rejected
    // values in the draft, so a retry never overwrites confirmed fields.
    pub fn confirm(&mut self, settings: Settings) -> bool {
        let changes = self.changes();
        self.load(settings);
        let mut confirmed = true;
        for value in changes {
            if !self.saved.fields.contains(&value) {
                self.edit(value);
                confirmed = false;
            }
        }
        confirmed
    }
    pub fn edit(&mut self, setting: Setting) {
        if setting.valid()
            && let Some(s) = self.draft.iter_mut().find(|s| s.id() == setting.id())
        {
            *s = setting;
        }
    }
    pub fn changes(&self) -> Vec<Setting> {
        self.draft
            .iter()
            .copied()
            .filter(|v| !self.saved.fields.contains(v))
            .collect()
    }
}

fn read_request(descriptor: &pb::Descriptor) -> pb::Read {
    let mut caps = pb::Capabilities::new();
    caps.set_supported_audio_quality(MAX_QUALITY);
    let mut device = pb::Device::new();
    device.descriptor = Some(descriptor.clone()).into();
    device.capabilities = Some(caps).into();
    let mut read = pb::Read::new();
    read.devices.push(device);
    read.requested_setting_fields = vec![
        QUALITY,
        DISABLE_SMART_SHUFFLE,
        GAPLESS,
        CROSSFADE,
        DURATION,
        NORMALIZE,
        EQUALIZER,
    ];
    read.requested_setting_fields.extend(FIRST_GAIN..=LAST_GAIN);
    read
}

fn writes(
    descriptor: &pb::Descriptor,
    changes: &[Setting],
    now: i64,
) -> Result<Vec<(&'static str, Vec<u8>)>> {
    let mut local = pb::WriteDevice::new();
    local.descriptor = Some(descriptor.clone()).into();
    let mut account = pb::WriteUser::new();
    for &setting in changes {
        ensure!(setting.valid(), "invalid setting");
        let fields = if setting.account() {
            &mut account.fields
        } else {
            &mut local.fields
        };
        fields.push(setting.encode(now));
    }
    let mut requests = vec![];
    if !local.fields.is_empty() {
        requests.push(("WriteDeviceValue", local.write_to_bytes()?));
    }
    if !account.fields.is_empty() {
        requests.push(("WriteUserSettingValue", account.write_to_bytes()?));
    }
    Ok(requests)
}

pub async fn exchange(
    session: &Session,
    id: String,
    name: String,
    changes: Vec<Setting>,
) -> Result<Settings> {
    ensure!(!id.is_empty() && !name.is_empty());
    let mut descriptor = pb::Descriptor::new();
    descriptor.set_device_id(id.clone());
    descriptor.set_device_name(name);
    let token = session.login5().auth_token().await?;
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(5))
        .build()?;
    let post = |method: &str, bytes: Vec<u8>| {
        http.post(format!("https://spclient.wg.spotify.com/playback-settings/spotify.playbacksettings.PlaybackSettingsService/{method}"))
          .bearer_auth(&token.access_token)
          .header("content-type","application/x-protobuf")
          .header("accept","application/x-protobuf")
          .body(bytes).send()
    };
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64;
    let mut accepted = true;
    for (method, bytes) in writes(&descriptor, &changes, now)? {
        // Even a timeout can follow an accepted write. Read back once and
        // let the panel compare the confirmed values with the pending edits.
        if !post(method, bytes)
            .await
            .is_ok_and(|r| r.status().is_success())
        {
            accepted = false;
            break;
        }
    }
    // A successful POST alone doesn't mean the requested tier is available.
    let read = read_request(&descriptor).write_to_bytes()?;
    let read_back = || async {
        let response = post("GetSettings", read.clone())
            .await?
            .error_for_status()?;
        Settings::decode(
            id.clone(),
            pb::Settings::parse_from_bytes(&response.bytes().await?)?,
        )
    };
    let mut actual = read_back().await?;
    // The device and account services can converge at different times.
    // Retry only reads, and keep the last valid snapshot on a timeout.
    if accepted && !changes.is_empty() {
        for delay in [250, 750] {
            if changes.iter().all(|s| actual.fields.contains(s)) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(delay)).await;
            let Ok(Ok(newer)) = tokio::time::timeout(Duration::from_secs(1), read_back()).await
            else {
                break;
            };
            actual = newer;
        }
    }
    Ok(actual)
}

#[cfg(test)]
mod tests {
    use super::{
        Panel,
        Setting::{self, *},
        Settings, pb, writes,
    };
    use protobuf::Message;

    #[test]
    fn only_send_deltas_to_the_correct_scope() {
        let mut p = Panel::default();
        p.load(Settings::demo());
        let mut target = pb::Descriptor::new();
        target.set_device_id("local".into());
        assert!(writes(&target, &p.changes(), 10).unwrap().is_empty());
        p.edit(Quality(6));
        p.edit(Gain(1, -2.));
        p.edit(Gain(1, 3.));
        p.edit(Gapless(false));
        p.edit(Gapless(true));
        p.edit(SmartShuffle(false));
        p.edit(DurationMs(4100));
        let out = writes(&target, &p.changes(), 20).unwrap();
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].0, "WriteDeviceValue");
        let device = pb::WriteDevice::parse_from_bytes(&out[0].1).unwrap();
        assert_eq!(device.descriptor.device_id(), "local");
        assert_eq!(
            device
                .fields
                .iter()
                .filter_map(Setting::decode)
                .collect::<Vec<_>>(),
            [Quality(6), Gain(1, 3.)]
        );
        assert_eq!(out[1].0, "WriteUserSettingValue");
        let user = pb::WriteUser::parse_from_bytes(&out[1].1).unwrap();
        assert_eq!(user.fields.len(), 2);
        assert_eq!(user.fields[0].id(), 6);
        assert!(user.fields[0].value.flag());
        assert_eq!(user.fields[1].value.integer(), 4100);
        assert_eq!(user.fields[1].changed_at_ms(), 20);
    }

    #[test]
    fn partial_save_keeps_only_the_unconfirmed_change() {
        let mut p = Panel::default();
        p.load(Settings::demo());
        p.edit(Quality(6));
        p.edit(Crossfade(true));
        let mut response = Settings::demo();
        response.fields[0] = Quality(6);
        assert!(!p.confirm(response));
        assert_eq!(p.changes(), [Crossfade(true)]);
        assert!(p.saved.fields.contains(&Quality(6)));
        let response = Settings {
            device: String::new(),
            fields: p.draft.clone(),
        };
        assert!(p.confirm(response));
        assert!(p.changes().is_empty());
    }
    #[test]
    fn ignore_missing_invalid_and_wrong_device_values() {
        let mut settings = pb::Settings::new();
        let mut target = pb::DeviceSettings::new();
        let mut descriptor = pb::Descriptor::new();
        descriptor.set_device_id("local".into());
        let mut device = pb::Device::new();
        device.descriptor = Some(descriptor).into();
        target.device = Some(device).into();
        let mut cleared = Normalize(true).encode(20);
        cleared.set_cleared(true);
        target.fields = vec![
            Quality(6).encode(20),
            Gapless(true).encode(20),
            Gain(0, 20.).encode(20),
            cleared,
        ];
        settings.device_settings.push(target);
        settings.user_settings = vec![Quality(3).encode(20), DurationMs(4184).encode(20)];
        assert!(Settings::decode("other".into(), settings.clone()).is_err());
        assert_eq!(
            Settings::decode("local".into(), settings).unwrap().fields,
            [Quality(6), DurationMs(4184)]
        );
        for wrong in [
            Gain(6, 1.),
            Gain(1, f32::NAN),
            Quality(7),
            DurationMs(-1),
            DurationMs(12001),
        ] {
            assert!(writes(&pb::Descriptor::new(), &[wrong], 10).is_err());
        }
    }
}
