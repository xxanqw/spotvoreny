//! Analyse a passive link to Soloist's playback ports. Never attach the
//! recorder to a default source, microphone, or system-wide output monitor.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{process::Stdio, time::Duration};
use tokio::{
    io::AsyncReadExt,
    process::Command,
    time::{sleep, timeout},
};

pub const BANDS: usize = 75;
pub const MIN_BARS: u16 = 24;
pub const MAX_BARS: u16 = 240;
pub const POINTS: usize = 192;
pub const STOPS: usize = 8;
const SAMPLES: usize = 1024;
const RATE: usize = 44_100;
const HOP: usize = 128;
const FFT: usize = 512;
const BINS: usize = FFT / 2;
pub const MIN_FPS: u16 = 15;
pub const MAX_FPS: u16 = 240;
type Samples = [f32; SAMPLES];
pub type Audio = tokio::sync::watch::Receiver<Option<Signal>>;
pub type Publisher = tokio::sync::watch::Sender<Option<Signal>>;

#[derive(Clone, Copy)]
pub struct Signal {
    pub samples: Samples,
    pub pulse: f32,
}

// Two cascaded unity-peak bandpasses per range keep midrange transients
// out of the glow. Compute the coefficients only when starting the monitor.
struct BassBand {
    gain: f32,
    feedback: [f32; 2],
    stages: [[f32; 2]; 2],
    power: f32,
    baseline: f32,
}

impl BassBand {
    fn new(center: f32, q: f32) -> Self {
        let angle = std::f32::consts::TAU * center / RATE as f32;
        let alpha = angle.sin() / (2. * q);
        let norm = 1. / (1. + alpha);
        Self {
            gain: alpha * norm,
            feedback: [2. * angle.cos() * norm, (alpha - 1.) * norm],
            stages: [[0.; 2]; 2],
            power: 0.,
            baseline: 0.,
        }
    }

    fn attack(&mut self, block: &[f32], dt: f32) -> f32 {
        let mut energy = 0.;
        for &sample in block {
            let mut value = sample;
            for state in &mut self.stages {
                let input = self.gain * value;
                value = input + state[0];
                state[0] = state[1] + self.feedback[0] * value;
                state[1] = self.feedback[1] * value - input;
            }
            energy += value * value;
        }
        self.power += (energy / block.len() as f32 - self.power) * (1. - (-dt / 0.012).exp());
        let rms = self.power.sqrt();
        let attack = ((rms - 1.25 * self.baseline - 0.065) / 0.15).clamp(0., 1.);
        self.baseline += (rms - self.baseline) * (1. - (-dt / 0.16).exp());
        attack
    }
}

struct BassPulse {
    low: BassBand,
    upper: BassBand,
    glow: f32,
}

impl Default for BassPulse {
    fn default() -> Self {
        Self {
            low: BassBand::new(62., 0.70),
            upper: BassBand::new(175., 1.0),
            glow: 0.,
        }
    }
}

impl BassPulse {
    fn advance(&mut self, block: &[f32]) -> f32 {
        // Independent baselines let a kick cut through a sustained bass note.
        // Hold the stronger attack across display frames, even at 15 FPS.
        let dt = block.len() as f32 / RATE as f32;
        let attack = self.low.attack(block, dt).max(self.upper.attack(block, dt));
        self.glow = attack.max(self.glow * (-dt / 0.13).exp());
        self.glow
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum Mode {
    Off,
    #[default]
    Spectrum,
    Wave,
    Mirror,
    Contour,
    Glow,
}

impl Mode {
    pub fn uses_bars(self) -> bool {
        matches!(self, Self::Spectrum | Self::Mirror)
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    pub mode: Mode,
    pub cover: bool,
    pub colors: [u32; STOPS],
    pub count: usize,
    pub strength: u8,
    pub fps: u16,
    pub bars: u16,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            mode: Mode::Spectrum,
            cover: true,
            colors: [0x1ed760, 0x12d5ce, 0, 0, 0, 0, 0, 0],
            count: 2,
            strength: 2,
            fps: 60,
            bars: BANDS as u16,
        }
    }
}

impl Style {
    pub fn bar_count(&self) -> u16 {
        self.bars.clamp(MIN_BARS, MAX_BARS)
    }
    pub fn bars_from_fraction(value: f32) -> u16 {
        MIN_BARS + (value.clamp(0., 1.) * f32::from(MAX_BARS - MIN_BARS)).round() as u16
    }
    pub fn frame_rate(&self) -> u16 {
        self.fps.clamp(MIN_FPS, MAX_FPS)
    }
    pub fn capture_rate(&self) -> Option<u16> {
        (self.mode != Mode::Off).then(|| self.frame_rate())
    }
    pub fn from_fraction(value: f32) -> u16 {
        MIN_FPS + (value.clamp(0., 1.) * f32::from(MAX_FPS - MIN_FPS)).round() as u16
    }
    pub fn stops(&self) -> &[u32] {
        &self.colors[..self.count.clamp(1, STOPS)]
    }
    pub fn set(&mut self, colors: &[u32]) {
        self.count = colors.len().min(STOPS);
        self.colors[..self.count].copy_from_slice(&colors[..self.count]);
        self.cover = false;
    }
}

#[derive(Clone)]
pub struct Frame {
    pub pulse: f32,
    pub levels: [f32; BANDS],
    pub peaks: [f32; BANDS],
    pub wave: [f32; POINTS],
}

impl Default for Frame {
    fn default() -> Self {
        Self {
            pulse: 0.,
            levels: [0.; BANDS],
            peaks: [0.; BANDS],
            wave: [0.; POINTS],
        }
    }
}

impl Frame {
    // Only calculate what the selected renderer consumes. Silence and a
    // settled glow need no repaint, even when PipeWire keeps sending samples.
    pub fn update(&mut self, mode: Mode, input: &Signal, elapsed: Duration) -> bool {
        let pulse = if input.pulse > 0.01 { input.pulse } else { 0. };
        let changed = self.pulse != pulse;
        self.pulse = pulse;
        match mode {
            Mode::Off => false,
            Mode::Glow => changed,
            Mode::Wave => {
                let old = self.wave;
                self.waveform(&input.samples);
                changed || old != self.wave
            }
            Mode::Spectrum | Mode::Mirror | Mode::Contour => {
                let levels = self.levels;
                let peaks = self.peaks;
                self.spectrum(&input.samples, elapsed);
                changed || levels != self.levels || (mode.uses_bars() && peaks != self.peaks)
            }
        }
    }

    #[cfg(test)]
    fn analyse(&mut self, input: &Samples, elapsed: Duration) {
        self.waveform(input);
        self.spectrum(input, elapsed);
    }

    fn waveform(&mut self, input: &Samples) {
        // Align the scope to a rising zero crossing to keep sustained notes steady.
        let start = (1..SAMPLES - POINTS * 3)
            .rev()
            .find(|&i| input[i - 1] <= 0. && input[i] > 0.)
            .unwrap_or(SAMPLES - POINTS * 3);
        // A fixed scale lets a fade-out get quiet instead of continually
        // stretching the loudest sample in each window to full height.
        for (i, y) in self.wave.iter_mut().enumerate() {
            *y = (input[start + i * 3] * 2.).clamp(-1., 1.);
        }
    }

    fn spectrum(&mut self, input: &Samples, elapsed: Duration) {
        static HANN: std::sync::LazyLock<[f32; FFT]> = std::sync::LazyLock::new(|| {
            std::array::from_fn(|i| {
                let phase = std::f32::consts::TAU * i as f32 / FFT as f32;
                0.5 - 0.5 * phase.cos()
            })
        });
        let tail = &input[SAMPLES - FFT..];
        let magnitudes: [f32; BINS] = if tail.iter().all(|&sample| sample == 0.) {
            [0.; BINS]
        } else {
            let hann = &*HANN;
            let mut window = std::array::from_fn(|i| tail[i] * hann[i]);
            let spectrum = microfft::real::rfft_512(&mut window);
            std::array::from_fn(|i| spectrum[i].norm_sqr().sqrt())
        };

        // The integral of each semitone band is a fixed weighted sum of
        // adjacent FFT bins. Compute fractional bin overlaps only once.
        // Skip bin zero, which microfft also uses to store Nyquist.
        type Weights = (usize, Box<[f32]>);
        static FILTERS: std::sync::LazyLock<[Weights; BANDS]> = std::sync::LazyLock::new(|| {
            let scale = (BINS - 1) as f32 / (BANDS as f32 / 12.).exp2();
            let edge = |i: usize| 1. + ((i as f32 / 12.).exp2() - 1.) * scale;
            std::array::from_fn(|i| {
                let mut left = edge(i);
                let end = edge(i + 1);
                let start = left as usize;
                let mut weights = vec![0.; end.ceil() as usize + 1 - start];
                while left < end {
                    let k = left as usize;
                    let right = end.min((k + 1) as f32);
                    let fraction = (left + right) * 0.5 - k as f32;
                    weights[k - start] += (right - left) * (1. - fraction);
                    weights[k + 1 - start] += (right - left) * fraction;
                    left = right;
                }
                (start, weights.into_boxed_slice())
            })
        });
        let dt = elapsed.as_secs_f32();
        for (i, (start, weights)) in FILTERS.iter().enumerate() {
            let sum: f32 = magnitudes[*start..]
                .iter()
                .zip(weights.iter())
                .map(|(value, weight)| value * weight)
                .sum();
            // Fifteen rows at full height. Ignore sub-pixel noise.
            let level = (sum / 15.).min(1.).max(self.levels[i] - 3. * dt);
            self.levels[i] = if level < 0.01 { 0. } else { level };
            let peak = self.levels[i].max(self.peaks[i] - 1.4 * dt);
            self.peaks[i] = if peak < 0.01 { 0. } else { peak };
        }
    }
}

fn number(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

fn output_ports(graph: &[Value], pid: Option<u32>) -> Option<Vec<u64>> {
    // PulseAudio bridges put the application's identity directly on the node.
    // Native PipeWire often puts it on the owning Client, which may advertise
    // the same media.class as its Node but never owns the audio ports.
    let mut sources = graph.iter().filter(|row| {
        let p = &row["info"]["props"];
        if row["type"] != "PipeWire:Interface:Node" || p["media.class"] != "Stream/Output/Audio" {
            return false;
        }
        let client = || {
            let id = number(&p["client.id"])?;
            graph
                .iter()
                .find(|c| c["type"] == "PipeWire:Interface:Client" && c["id"] == id)
                .map(|c| &c["info"]["props"])
        };
        if let Some(pid) = pid {
            number(&p["application.process.id"]).or_else(|| {
                let c = client()?;
                number(&c["pipewire.sec.pid"]).or_else(|| number(&c["application.process.id"]))
            }) == Some(u64::from(pid))
        } else {
            p["application.process.binary"]
                .as_str()
                .or_else(|| client()?["application.process.binary"].as_str())
                == Some("soloist")
        }
    });
    let id = sources.next()?["id"].as_u64()?;
    if sources.next().is_some() {
        return None;
    }
    let ports: Vec<_> = graph
        .iter()
        .filter_map(|row| {
            let p = &row["info"]["props"];
            (row["type"] == "PipeWire:Interface:Port"
                && number(&p["node.id"]) == Some(id)
                && p["port.direction"] == "out"
                && p["port.monitor"] != true)
                .then(|| row["id"].as_u64())
                .flatten()
        })
        .take(2)
        .collect();
    (!ports.is_empty()).then_some(ports)
}

// Native Soloist sets PipeWire channelVolumes to the cube of the slider
// fraction (crmne/spotifast src/soloist/audio.rs). Undo it only on our copy.
pub fn meter_gain(percent: u8) -> f32 {
    if percent == 0 {
        return 0.;
    }
    (100. / f32::from(percent.min(100))).powi(3)
}

const BLOCK_BYTES: usize = HOP * 2 * size_of::<f32>();
const MAX_HOPS: usize = SAMPLES / HOP;

// Read several analysis blocks at once at normal frame rates, but preserve
// the original 128-sample resolution for bass attacks and high-refresh modes.
fn capture_hops(fps: u16) -> usize {
    (RATE / (HOP * usize::from(fps.max(1)))).clamp(1, MAX_HOPS)
}

fn push_block(input: &mut Samples, bytes: &[u8; BLOCK_BYTES], gain: f32) {
    if gain == 0. {
        input.fill(0.);
        return;
    }
    // Apply each volume change to new samples only. Rescaling the whole
    // overlapping FFT window would boost older, louder audio on a volume drop.
    input.copy_within(HOP.., 0);
    let channels = bytes.as_chunks::<4>().0;
    for (sample, [left, right]) in input[SAMPLES - HOP..]
        .iter_mut()
        .zip(channels.as_chunks::<2>().0)
    {
        let mono = (f32::from_ne_bytes(*left) + f32::from_ne_bytes(*right)) * 0.5;
        *sample = (mono * gain).clamp(-1., 1.);
    }
}

async fn capture(
    pid: Option<u32>,
    tx: &Publisher,
    gain: &tokio::sync::watch::Receiver<f32>,
    hops: usize,
) -> Result<()> {
    let name = format!("spotvoreny-vis-{}", std::process::id());
    let props = format!(
        "{{ node.name = \"{name}\" node.autoconnect = false node.dont-fallback = true node.dont-reconnect = true }}"
    );
    // Request the same cadence from PipeWire. Batching read_exact alone
    // would still wake the runtime for every 128-sample write to the pipe.
    let latency = (hops * HOP).to_string();
    let mut child = Command::new("stdbuf")
        .args([
            "-o0",
            "pw-cat",
            "-r",
            "--raw",
            "--target",
            "0",
            "--latency",
            &latency,
            "--rate",
            &RATE.to_string(),
            "--format",
            // Avoid adding 16-bit quantization noise before compensating for low volume.
            "f32",
            "--channels",
            "2",
            "-P",
            &props,
            "-",
        ])
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut stream = child.stdout.take().context("missing PipeWire stream")?;
    sleep(Duration::from_millis(140)).await;
    let dump = timeout(
        Duration::from_secs(2),
        Command::new("pw-dump").kill_on_drop(true).output(),
    )
    .await??;
    let ports = output_ports(&serde_json::from_slice::<Vec<Value>>(&dump.stdout)?, pid)
        .context("no Soloist playback ports")?;
    for (port, side) in ports.into_iter().zip(["FL", "FR"]) {
        let linked = timeout(
            Duration::from_secs(2),
            Command::new("pw-link")
                .args([
                    "-P",
                    "-w",
                    &port.to_string(),
                    &format!("{name}:input_{side}"),
                ])
                .kill_on_drop(true)
                .output(),
        )
        .await??;
        ensure!(linked.status.success());
    }
    let mut input = [0f32; SAMPLES];
    let mut bass = BassPulse::default();
    let mut bytes = [0u8; BLOCK_BYTES * MAX_HOPS];
    let batch = &mut bytes[..BLOCK_BYTES * hops];
    let mut silent = 0;
    loop {
        // A suspended stream can stop delivering blocks instead of sending
        // zeros. Clear the last image promptly, keeping the pending read
        // intact so a partial stereo sample stays aligned when audio resumes.
        let mut read = std::pin::pin!(stream.read_exact(batch));
        if let Ok(result) = timeout(Duration::from_millis(100), &mut read).await {
            result?;
        } else {
            tx.send_replace(None);
            input.fill(0.);
            bass = BassPulse::default();
            timeout(Duration::from_millis(1900), read).await??;
        }
        let gain = *gain.borrow();
        let mut pulse = 0.;
        for block in batch.as_chunks::<BLOCK_BYTES>().0 {
            push_block(&mut input, block, gain);
            let samples = &input[SAMPLES - HOP..];
            if samples.iter().all(|value| *value == 0.) {
                // All decay envelopes have settled after one second. Avoid
                // denormal filter state and repeated publication of zeros.
                if silent >= RATE {
                    continue;
                }
                silent += HOP;
                if silent >= RATE {
                    bass = BassPulse::default();
                    tx.send_replace(None);
                    continue;
                }
            } else {
                silent = 0;
            }
            pulse = bass.advance(samples);
        }
        if silent >= RATE {
            continue;
        }
        // Keep only the newest overlapping window. The display samples it at
        // its own cadence, so a hidden window never builds a backlog of FFTs.
        tx.send_replace(Some(Signal {
            samples: input,
            pulse,
        }));
    }
}

pub async fn monitor(
    pid: Option<u32>,
    tx: Publisher,
    gain: tokio::sync::watch::Receiver<f32>,
    mut rate: tokio::sync::watch::Receiver<Option<u16>>,
) {
    while !tx.is_closed() {
        let Some(hops) = rate.borrow_and_update().map(capture_hops) else {
            break;
        };
        let result = tokio::select! {
            _ = tx.closed() => return,
            change = rate.wait_for(|fps| fps.map(capture_hops) != Some(hops)) => {
                if change.is_err() { return }
                continue;
            }
            result = capture(pid, &tx, &gain, hops) => result,
        };
        tx.send_replace(None);
        if result
            .err()
            .and_then(|e| e.downcast::<std::io::Error>().ok())
            .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            break;
        }
        sleep(Duration::from_secs(3)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn capture_is_batched_without_undersampling_the_display() {
        for fps in MIN_FPS..=MAX_FPS {
            let hops = capture_hops(fps);
            assert!((1..=MAX_HOPS).contains(&hops));
            assert!(RATE >= HOP * hops * usize::from(fps));
        }
        assert_eq!(capture_hops(60), 5);
        assert_eq!(capture_hops(240), 1);
        assert_eq!(
            Style {
                mode: Mode::Off,
                ..Style::default()
            }
            .capture_rate(),
            None
        );
    }

    #[test]
    fn analysis_skips_hidden_modes_and_does_not_redraw_silence() {
        let input = Signal {
            samples: std::array::from_fn(|i| (i as f32 * 0.1).sin()),
            pulse: 0.8,
        };
        let silence = Signal {
            samples: [0.; SAMPLES],
            pulse: 0.,
        };
        let mut frame = Frame::default();
        let dt = Duration::from_secs(1);
        assert!(frame.update(Mode::Glow, &input, dt));
        assert_eq!(frame.levels, [0.; BANDS]);
        assert_eq!(frame.wave, [0.; POINTS]);
        assert!(!frame.update(Mode::Glow, &input, dt));
        assert!(frame.update(Mode::Wave, &input, dt));
        assert_eq!(frame.levels, [0.; BANDS]);
        assert!(frame.update(Mode::Spectrum, &input, dt));
        assert!(frame.update(Mode::Spectrum, &silence, dt));
        assert!(!frame.update(Mode::Spectrum, &silence, dt));
    }

    fn object(id: u64, kind: &str, props: Value) -> Value {
        json!({"id":id,"type":format!("PipeWire:Interface:{kind}"),"info":{"props":props}})
    }

    fn output(id: u64, node: u64) -> Value {
        object(id, "Port", json!({"node.id":node,"port.direction":"out"}))
    }

    #[test]
    fn only_soloist_playback_can_feed_the_meter() {
        let graph = [
            object(
                1,
                "Node",
                json!({"media.class":"Audio/Source","application.process.id":42}),
            ),
            object(
                2,
                "Node",
                json!({"media.class":"Stream/Output/Audio","application.process.id":"42","application.process.binary":"soloist","client.id":4}),
            ),
            object(
                3,
                "Node",
                json!({"media.class":"Stream/Output/Audio","application.process.id":43,"client.id":4}),
            ),
            object(
                4,
                "Client",
                json!({"pipewire.sec.pid":44,"application.process.binary":"pipewire-pulse"}),
            ),
            output(5, 1),
            output(6, 2),
            output(7, 2),
            output(8, 3),
        ];
        assert_eq!(output_ports(&graph, Some(42)), Some(vec![6, 7]));
        assert_eq!(output_ports(&graph, None), Some(vec![6, 7]));
        assert_eq!(output_ports(&graph, Some(44)), None);
        assert_eq!(output_ports(&graph, Some(1234)), None);
    }

    #[test]
    fn native_soloist_ports_belong_to_the_node_not_its_client() {
        let mut graph = vec![
            object(
                113,
                "Client",
                json!({"application.process.id":42,"application.process.binary":"soloist","media.class":"Stream/Output/Audio","pipewire.sec.pid":42}),
            ),
            object(
                112,
                "Node",
                json!({"client.id":113,"media.class":"Stream/Output/Audio","node.name":"spotify"}),
            ),
            object(
                100,
                "Node",
                json!({"client.id":113,"media.class":"Stream/Input/Audio"}),
            ),
            object(
                101,
                "Node",
                json!({"client.id":95,"media.class":"Stream/Output/Audio"}),
            ),
            output(123, 100),
            output(122, 101),
            output(125, 112),
            output(124, 112),
        ];
        for pid in [Some(42), None] {
            assert_eq!(output_ports(&graph, pid), Some(vec![125, 124]));
        }
        assert_eq!(output_ports(&graph, Some(41)), None);
        graph[0]["info"]["props"]["pipewire.sec.pid"] = Value::Null;
        graph[1]["info"]["props"]["client.id"] = json!("113");
        assert_eq!(output_ports(&graph, Some(42)), Some(vec![125, 124]));
        graph[1]["info"]["props"]["application.process.id"] = json!(42);
        assert_eq!(output_ports(&graph, Some(42)), Some(vec![125, 124]));
        graph.push(object(
            107,
            "Node",
            json!({"client.id":113,"media.class":"Stream/Output/Audio"}),
        ));
        assert_eq!(output_ports(&graph, Some(42)), None);
    }

    #[test]
    fn quiet_playback_feeds_the_same_wave_and_spectrum_as_full_volume() {
        let tone: Samples = std::array::from_fn(|i| {
            let t = i as f32 * std::f32::consts::TAU / RATE as f32;
            0.05 * (110. * t).sin() + 0.01 * (1440. * t).cos()
        });
        let mut reference = Frame::default();
        reference.analyse(&tone, Duration::ZERO);
        // Native PipeWire channelVolumes at representative slider positions.
        for (percent, attenuation) in [
            (100, 1.),
            (50, 0.125),
            (40, 0.064),
            (10, 0.001),
            (5, 0.000125),
            (1, 0.000001),
        ] {
            let mut input = [0.; SAMPLES];
            for hop in tone.as_chunks::<HOP>().0 {
                let bytes =
                    std::array::from_fn(|i| (hop[i / 8] * attenuation).to_ne_bytes()[i % 4]);
                push_block(&mut input, &bytes, meter_gain(percent));
            }
            let mut frame = Frame::default();
            frame.analyse(&input, Duration::ZERO);
            assert!(
                frame
                    .wave
                    .iter()
                    .zip(reference.wave)
                    .all(|(a, b)| (a - b).abs() < 1e-5),
                "{percent}%"
            );
            assert!(
                frame
                    .levels
                    .iter()
                    .zip(reference.levels)
                    .all(|(a, b)| (a - b).abs() < 1e-4),
                "{percent}%"
            );
        }
    }

    #[test]
    fn volume_changes_preserve_earlier_samples_and_mute_clears_the_window() {
        let mut samples = [0.25; SAMPLES];
        let bytes = std::array::from_fn(|i| 0.0008f32.to_ne_bytes()[i % 4]);
        push_block(&mut samples, &bytes, meter_gain(20));
        assert_eq!(samples[..SAMPLES - HOP], [0.25; SAMPLES - HOP]);
        assert!(
            samples[SAMPLES - HOP..]
                .iter()
                .all(|v| (v - 0.1).abs() < 1e-6)
        );
        push_block(&mut samples, &bytes, meter_gain(0));
        assert_eq!(samples, [0.; SAMPLES]);
    }

    #[test]
    fn bass_glow_tracks_attacks_and_settles_on_a_sustained_note() {
        let mut detector = BassPulse::default();
        let mut feed = |hz: f32, volume: f32, blocks: usize| {
            let mut max = 0_f32;
            let mut last = 0.;
            for block in 0..blocks {
                let samples: [f32; HOP] = std::array::from_fn(|i| {
                    let t = (block * HOP + i) as f32 / RATE as f32;
                    volume * (std::f32::consts::TAU * hz * t).sin()
                });
                last = detector.advance(&samples);
                max = max.max(last);
            }
            (max, last)
        };
        assert_eq!(feed(1800., 0.9, 100).0, 0.);
        assert_eq!(feed(65., 0.05, 100).0, 0.);
        let (hit, tail) = feed(65., 0.65, 330);
        assert!(hit > 0.9 && tail < 0.01);
        feed(0., 0., 130);
        let (_, second) = feed(65., 0.65, 12);
        assert!(second > 0.85);
        // A 15 FPS display must still catch the pulse after a short kick.
        let (_, after_frame) = feed(0., 0., 23);
        assert!(after_frame > 0.4 && after_frame < second);
        assert!(feed(0., 0., 220).1 < 0.01);
        for hz in [110., 175., 220., 250.] {
            feed(0., 0., 250);
            let (hit, tail) = feed(hz, 0.65, 330);
            assert!(hit > 0.8 && tail < 0.01, "{hz} Hz: {hit}, {tail}");
        }
    }

    #[test]
    fn upper_bass_hits_stand_out_over_a_constant_low_note() {
        let mut detector = BassPulse::default();
        let mut glow = 0.;
        for block in 0..360 {
            let samples: [f32; HOP] = std::array::from_fn(|i| {
                let t = (block * HOP + i) as f32 * std::f32::consts::TAU / RATE as f32;
                let hit = if block >= 340 {
                    0.55 * (195. * t).sin()
                } else {
                    0.
                };
                0.44 * (55. * t).sin() + hit
            });
            glow = detector.advance(&samples);
            if block == 339 {
                assert!(glow < 0.01);
            }
        }
        assert!(glow > 0.8, "{glow}");
    }

    #[test]
    fn quiet_noise_does_not_hold_up_the_bars_after_a_loud_passage() {
        let mut seed = 41_u32;
        let noise: Samples = std::array::from_fn(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed as i32 as f32 / i32::MAX as f32) * 0.0009
        });
        for fps in [MIN_FPS, 60, MAX_FPS] {
            let mut frame = Frame::default();
            frame.levels.fill(1.);
            frame.peaks.fill(1.);
            for _ in 0..fps {
                frame.analyse(&noise, Duration::from_secs_f32(1. / f32::from(fps)));
            }
            assert_eq!(frame.levels, [0.; BANDS]);
            assert_eq!(frame.peaks, [0.; BANDS]);
        }
    }

    #[test]
    fn a_fade_in_the_music_reduces_the_bars_and_wave_proportionally() {
        let response = |amp: f32| {
            let tone = std::array::from_fn(|i| {
                amp * (std::f32::consts::TAU * 500. * i as f32 / RATE as f32).sin()
            });
            let mut frame = Frame::default();
            frame.analyse(&tone, Duration::ZERO);
            (
                frame.levels.into_iter().fold(0., f32::max),
                frame.wave.into_iter().map(f32::abs).fold(0., f32::max),
            )
        };
        let (bars, wave) = response(0.1);
        let (quiet_bars, quiet_wave) = response(0.01);
        assert!(bars > 0.2 && bars < 1.);
        assert!((quiet_bars / bars - 0.1).abs() < 1e-4);
        assert!((quiet_wave / wave - 0.1).abs() < 1e-4);
    }

    #[test]
    fn spectrum_tracks_frequency_and_decays_in_silence() {
        let tone = |hz: f32| {
            std::array::from_fn(|i| {
                (std::f32::consts::TAU * hz * i as f32 / RATE as f32).sin() * 0.7
            })
        };
        let strongest = |f: &Frame| {
            f.levels
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .unwrap()
                .0
        };
        let mut bass = Frame::default();
        bass.analyse(&tone(90.), Duration::ZERO);
        let mut treble = Frame::default();
        treble.analyse(&tone(5000.), Duration::ZERO);
        assert!(strongest(&bass) < 6 && strongest(&treble) > 40);
        assert!(treble.wave.iter().any(|v| *v > 0.8));
        for _ in 0..60 {
            treble.analyse(&[0.; SAMPLES], Duration::from_secs_f32(1. / 60.));
        }
        assert_eq!(treble.levels, [0.; BANDS]);
        assert_eq!(treble.peaks, [0.; BANDS]);
        assert_eq!(treble.wave, [0.; POINTS]);
    }
}
