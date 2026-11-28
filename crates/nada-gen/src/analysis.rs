use crate::{Audio, SAMPLE_RATE};
use ebur128::{EbuR128, Mode as LoudnessMode};
use rustfft::{FftPlanner, num_complex::Complex32};
use serde::{Deserialize, Serialize};
use std::{f32::consts::TAU, fmt, ops::Range, str::FromStr};

const ONSET_HOP: usize = SAMPLE_RATE as usize / 200;
const PITCH_CLASSES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    tonic: u8,
    mode: Mode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Major,
    Minor,
    Dorian,
    Phrygian,
    Lydian,
    Mixolydian,
    Locrian,
}

impl Key {
    /// The tonic as a MIDI pitch class, with C numbered zero.
    pub fn tonic(self) -> u8 {
        self.tonic
    }

    pub fn is_minor(self) -> bool {
        matches!(
            self.mode,
            Mode::Minor | Mode::Dorian | Mode::Phrygian | Mode::Locrian
        )
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {}",
            PITCH_CLASSES[usize::from(self.tonic)],
            match self.mode {
                Mode::Major => "major",
                Mode::Minor => "minor",
                Mode::Dorian => "Dorian",
                Mode::Phrygian => "Phrygian",
                Mode::Lydian => "Lydian",
                Mode::Mixolydian => "Mixolydian",
                Mode::Locrian => "Locrian",
            }
        )
    }
}

impl Serialize for Key {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Key {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

impl FromStr for Key {
    type Err = &'static str;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        let error = "Expected a musical key such as C major, F# minor or Bb minor";
        let text = s
            .trim()
            .replace('♭', "b")
            .replace('♯', "#")
            .to_ascii_lowercase();
        let mut chars = text.chars();
        let note = match chars.next() {
            Some('c') => 0,
            Some('d') => 2,
            Some('e') => 4,
            Some('f') => 5,
            Some('g') => 7,
            Some('a') => 9,
            Some('b') => 11,
            _ => return Err(error),
        };
        let (tonic, mode) = match chars.as_str().as_bytes().first() {
            Some(b'#') => ((note + 1) % 12, &chars.as_str()[1..]),
            Some(b'b') => ((note + 11) % 12, &chars.as_str()[1..]),
            _ => (note, chars.as_str()),
        };
        let mode = match mode.trim() {
            "" | "maj" | "major" | "ionian" => Mode::Major,
            "m" | "min" | "minor" | "aeolian" => Mode::Minor,
            "dorian" => Mode::Dorian,
            "phrygian" => Mode::Phrygian,
            "lydian" => Mode::Lydian,
            "mixolydian" => Mode::Mixolydian,
            "locrian" => Mode::Locrian,
            _ => return Err(error),
        };
        Ok(Self { tonic, mode })
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
pub struct AnalysisHints {
    pub bpm: Option<f64>,
    pub key: Option<Key>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundKind {
    OneShot,
    SustainedTone,
    RhythmicLoop,
}

#[derive(Debug, Serialize)]
pub struct TempoCandidate {
    pub bpm: f64,
    /// Relative support from detected onsets, on a scale from 0 to 1.
    pub score: f64,
}

#[derive(Debug, Serialize)]
pub struct KeyCandidate {
    pub key: Key,
    /// Correlation of the chroma with this key's profile.
    pub score: f32,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct RootNote {
    pub midi: u8,
    pub hz: f64,
    pub cents_from_midi: f64,
}

#[derive(Debug, Serialize)]
pub struct Analysis {
    pub seconds: f64,
    pub peak: f32,
    pub rms_dbfs: Option<f64>,
    pub loudness_lufs: Option<f64>,
    pub leading_silence_seconds: f64,
    pub trailing_silence_seconds: f64,
    pub kind: SoundKind,
    pub tempo: Vec<TempoCandidate>,
    pub keys: Vec<KeyCandidate>,
    pub root_note: Option<RootNote>,
}

pub fn analyse(audio: &Audio, hints: AnalysisHints) -> Analysis {
    let frames = audio.frames();
    let peak = peak(frames);
    let active = active_range(frames, peak);
    let trailing = if active.is_empty() {
        0
    } else {
        frames.len() - active.end
    };
    let active_frames = &frames[active.clone()];
    let envelope = onsets(active_frames);
    let tempo = estimate_tempo(&envelope, hints.bpm);
    let (keys, root_note) = estimate_tonality(active_frames, peak, hints.key);
    let tail_start = active_frames.len() * 3 / 4;
    let tail = rms(&active_frames[tail_start..]);
    let sustained = active_frames.len() >= SAMPLE_RATE as usize * 3 / 4
        && (tail > f64::from(peak) * 0.08
            || (root_note.is_some() && tail > rms(active_frames) * 0.25));
    let kind = if sustained && (root_note.is_some() || tempo.is_empty()) {
        SoundKind::SustainedTone
    } else if !tempo.is_empty() {
        SoundKind::RhythmicLoop
    } else {
        SoundKind::OneShot
    };
    Analysis {
        seconds: audio.seconds(),
        peak,
        rms_dbfs: (peak > 0.0).then(|| 20.0 * rms(frames).log10()),
        loudness_lufs: loudness(frames),
        leading_silence_seconds: active.start as f64 / f64::from(SAMPLE_RATE),
        trailing_silence_seconds: trailing as f64 / f64::from(SAMPLE_RATE),
        kind,
        tempo,
        keys,
        root_note: (kind != SoundKind::RhythmicLoop)
            .then_some(root_note)
            .flatten(),
    }
}

pub(crate) fn peak(frames: &[[f32; 2]]) -> f32 {
    frames
        .iter()
        .flatten()
        .map(|value| value.abs())
        .fold(0.0, f32::max)
}

pub(crate) fn rms(frames: &[[f32; 2]]) -> f64 {
    if frames.is_empty() {
        return 0.0;
    }
    let energy: f64 = frames.iter().flatten().map(|&x| f64::from(x).powi(2)).sum();
    (energy / (2 * frames.len()) as f64).sqrt()
}

pub(crate) fn active_range(frames: &[[f32; 2]], peak: f32) -> Range<usize> {
    let threshold = (peak * 0.002).max(0.00001).min(peak * 0.1);
    let audible = |&[left, right]: &[f32; 2]| left.abs().max(right.abs()) > threshold;
    let start = frames.iter().position(audible).unwrap_or(frames.len());
    let end = frames.iter().rposition(audible).map_or(start, |i| i + 1);
    start..end
}

fn loudness(frames: &[[f32; 2]]) -> Option<f64> {
    let mut meter = EbuR128::new(2, SAMPLE_RATE, LoudnessMode::I).ok()?;
    meter.add_frames_f32(frames.as_flattened()).ok()?;
    meter
        .loudness_global()
        .ok()
        .filter(|level| level.is_finite())
}

fn onsets(frames: &[[f32; 2]]) -> Vec<f64> {
    let mut envelope = Vec::with_capacity(frames.len().div_ceil(ONSET_HOP));
    let mut baseline = 0.0;
    for block in frames.chunks(ONSET_HOP) {
        // Log compression keeps a quiet hit visible beside an accented one.
        let level = (1.0 + 80.0 * rms(block)).ln();
        envelope.push((level - baseline).max(0.0));
        baseline = (0.75 * baseline + 0.25 * level).max(0.65 * level);
    }
    let threshold = (envelope.iter().copied().fold(0.0, f64::max) * 0.18).max(0.03);
    let mut events = vec![0.0; envelope.len()];
    let mut next = 0;
    for (i, &value) in envelope.iter().enumerate() {
        if i >= next
            && value >= threshold
            && value >= envelope.get(i.wrapping_sub(1)).copied().unwrap_or(0.0)
            && value >= envelope.get(i + 1).copied().unwrap_or(0.0)
        {
            events[i] = value;
            next = i + 13;
        }
    }
    events
}

fn estimate_tempo(events: &[f64], hint: Option<f64>) -> Vec<TempoCandidate> {
    let hits: Vec<_> = events
        .iter()
        .copied()
        .enumerate()
        .filter(|&(_, strength)| strength > 0.0)
        .collect();
    if hits.len() < 4 {
        return vec![];
    }
    const BPM_HOP: f64 = 60.0 * SAMPLE_RATE as f64 / ONSET_HOP as f64;
    let score = |lag: usize| {
        let mut matched = 0.0;
        let mut eligible = 0.0;
        let mut matches = 0;
        for &(start, strength) in &hits {
            let at = start + lag;
            if at >= events.len() {
                break;
            }
            eligible += strength;
            let best = (at.saturating_sub(3)..=(at + 3).min(events.len() - 1))
                .map(|index| strength.min(events[index]) * (1.0 - 0.12 * at.abs_diff(index) as f64))
                .fold(0.0, f64::max);
            matched += best;
            matches += usize::from(best > 0.0);
        }
        if matches < 2 { 0.0 } else { matched / eligible }
    };
    let scores: Vec<_> = (39..=335).map(score).collect();
    let mut candidates = Vec::new();
    for (i, &value) in scores.iter().enumerate().skip(1).take(scores.len() - 2) {
        let (left, right) = (scores[i - 1], scores[i + 1]);
        if value >= 0.26 && value > left && value >= right {
            let fraction = (0.5 * (left - right) / (left - 2.0 * value + right)).clamp(-0.5, 0.5);
            let bpm = BPM_HOP / (39.0 + i as f64 + fraction);
            candidates.push(TempoCandidate { bpm, score: value });
        }
    }
    let rank =
        |candidate: &TempoCandidate| candidate.score - 0.09 * (candidate.bpm / 120.0).log2().abs();
    candidates.sort_by(|a, b| rank(b).total_cmp(&rank(a)));
    let Some(primary) = candidates.first() else {
        return candidates;
    };
    let (bpm, best_score) = (primary.bpm, primary.score);
    // An otherwise empty beat subdivision is still a plausible metrical reading.
    for alternative in [bpm * 0.5, bpm * 2.0] {
        if (35.0..=320.0).contains(&alternative)
            && !candidates
                .iter()
                .any(|c| (c.bpm / alternative - 1.0).abs() < 0.045)
        {
            candidates.push(TempoCandidate {
                bpm: alternative,
                score: best_score * 0.88,
            });
        }
    }
    candidates.sort_by(|a, b| rank(b).total_cmp(&rank(a)));
    if let Some(hint) = hint.filter(|bpm| bpm.is_finite() && *bpm > 0.0) {
        let best_rank = rank(&candidates[0]);
        if let Some(index) = candidates
            .iter()
            .position(|c| (c.bpm / hint - 1.0).abs() <= 0.045 && rank(c) >= best_rank - 0.23)
        {
            candidates[..=index].rotate_right(1);
        }
    }
    // Keep both metrical relatives near the top when there are many longer-period peaks.
    let bpm = candidates[0].bpm;
    for (slot, relative) in [(1, bpm * 0.5), (2, bpm * 2.0)] {
        if candidates.len() > slot
            && let Some(index) = candidates
                .iter()
                .position(|c| (c.bpm / relative - 1.0).abs() < 0.045)
            && index > slot
        {
            candidates[slot..=index].rotate_right(1);
        }
    }
    candidates.truncate(5);
    candidates
}

fn estimate_tonality(
    frames: &[[f32; 2]],
    peak: f32,
    hint: Option<Key>,
) -> (Vec<KeyCandidate>, Option<RootNote>) {
    const FFT: usize = 8192;
    const DECIMATE: usize = 4;
    const HZ_PER_BIN: f32 = SAMPLE_RATE as f32 / (FFT * DECIMATE) as f32;
    let count = frames.len().div_ceil(DECIMATE).min(FFT);
    if count < 150 {
        return (vec![], None);
    }
    let fft = FftPlanner::new().plan_fft_forward(FFT);
    let mut bins = vec![Complex32::default(); FFT];
    let mut spectrum = vec![0.0_f32; (3_600.0 / HZ_PER_BIN) as usize];
    let window: Vec<_> = (0..count)
        .map(|i| 0.5 - 0.5 * (TAU * i as f32 / (count - 1) as f32).cos())
        .collect();
    let windows = frames.len().div_ceil(count * DECIMATE).clamp(1, 64);
    let mut chroma = [0.0; 12];
    let mut roots = [(0.0_f64, 0.0_f64); 128];
    let mut total = 0.0_f64;
    for index in 0..windows {
        let start = if windows == 1 {
            0
        } else {
            (frames.len() - count * DECIMATE) * index / (windows - 1)
        };
        let end = (start + count * DECIMATE).min(frames.len());
        if rms(&frames[start..end]) < f64::from(peak) * 0.003 {
            continue;
        }
        spectrum.fill(0.0);
        for channel in 0..2 {
            bins.fill(Complex32::default());
            for (i, block) in frames[start..end].chunks(DECIMATE).enumerate() {
                let mean = block.iter().map(|frame| frame[channel] / peak).sum::<f32>()
                    / block.len() as f32;
                bins[i].re = mean * window[i];
            }
            fft.process(&mut bins);
            for (sum, bin) in spectrum.iter_mut().zip(&bins) {
                *sum += bin.norm_sqr();
            }
        }
        let band = 22..spectrum.len() - 1;
        let maximum = spectrum[band.clone()].iter().copied().fold(0.0, f32::max);
        let power: f32 = spectrum[band.clone()].iter().sum();
        if maximum <= f32::MIN_POSITIVE || maximum < 0.025 * power {
            continue;
        }
        let mut peaks = Vec::new();
        for i in band {
            let [a, b, c] = [spectrum[i - 1], spectrum[i], spectrum[i + 1]];
            if b > a && b >= c && b >= maximum * 0.012 {
                let [a, b_log, c] = [a.max(1e-30).ln(), b.ln(), c.max(1e-30).ln()];
                let offset = 0.5 * (a - c) / (a - 2.0 * b_log + c);
                peaks.push((f64::from((i as f32 + offset) * HZ_PER_BIN), b));
            }
        }
        let mut strongest = None;
        for (i, &(hz, power)) in peaks.iter().enumerate() {
            let harmonic = |high: f64, low: f64| {
                let ratio = high / low;
                let multiple = ratio.round();
                (2.0..=12.0).contains(&multiple) && (ratio / multiple - 1.0).abs() < 0.012
            };
            let midi = midi_for(hz).round() as usize;
            let is_overtone = peaks[..i]
                .iter()
                .any(|&(low, level)| level > power * 0.12 && harmonic(hz, low));
            chroma[midi % 12] += power.sqrt() * if is_overtone { 0.13 } else { 1.0 };
            if !is_overtone {
                let supported = power
                    + peaks[i + 1..]
                        .iter()
                        .filter(|&&(high, _)| harmonic(high, hz))
                        .map(|&(_, level)| level)
                        .sum::<f32>();
                if strongest.is_none_or(|(_, _, best)| supported > best) {
                    strongest = Some((midi, hz, supported));
                }
            }
        }
        let peak_power: f32 = peaks.iter().map(|&(_, level)| level).sum();
        // A strong attack must not outweigh seconds of a quieter fundamental.
        // A window only votes for a pitch if its harmonics carry most of the power.
        total += 1.0;
        if let Some((midi, hz, supported)) = strongest
            && supported >= 0.52 * peak_power
        {
            roots[midi].0 += 1.0;
            roots[midi].1 += hz;
        }
    }
    let root = roots
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a.0.total_cmp(&b.0))
        .filter(|&(_, &(weight, _))| weight > 0.0 && weight >= total * 0.56)
        .map(|(midi, &(weight, hz))| {
            let hz = hz / weight;
            RootNote {
                midi: midi as u8,
                hz,
                cents_from_midi: 100.0 * (midi_for(hz) - midi as f64),
            }
        });
    (rank_keys(chroma, hint), root)
}

fn midi_for(hz: f64) -> f64 {
    69.0 + 12.0 * (hz / 440.0).log2()
}

fn rank_keys(chroma: [f32; 12], hint: Option<Key>) -> Vec<KeyCandidate> {
    // Krumhansl-Schmuckler major and minor key profiles.
    const MAJOR: [f32; 12] = [
        6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
    ];
    const MINOR: [f32; 12] = [
        6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
    ];
    let highest = chroma.iter().copied().fold(0.0, f32::max);
    if chroma
        .iter()
        .filter(|&&value| value > 0.21 * highest)
        .count()
        < 2
    {
        return vec![];
    }
    let center = |data: [f32; 12]| {
        let mean = data.iter().sum::<f32>() / 12.0;
        let mut centered = data.map(|value| value - mean);
        let norm = centered
            .iter()
            .map(|value| value * value)
            .sum::<f32>()
            .sqrt()
            .max(f32::MIN_POSITIVE);
        for value in &mut centered {
            *value /= norm;
        }
        centered
    };
    let chroma = center(chroma);
    let candidate = |key: Key, profile: &[f32; 12]| KeyCandidate {
        key,
        score: profile
            .iter()
            .enumerate()
            .map(|(i, weight)| weight * chroma[(i + usize::from(key.tonic)) % 12])
            .sum(),
    };
    let mut ranked = Vec::with_capacity(25);
    for (mode, profile) in [(Mode::Major, center(MAJOR)), (Mode::Minor, center(MINOR))] {
        for tonic in 0..12 {
            ranked.push(candidate(Key { tonic, mode }, &profile));
        }
    }
    if let Some(key) = hint.filter(|key| !matches!(key.mode, Mode::Major | Mode::Minor)) {
        // Keep the major/minor analysis, and score the project's mode using
        // the parallel profile with its scale degrees shifted into place.
        let mut profile = if key.is_minor() { MINOR } else { MAJOR };
        match key.mode {
            Mode::Dorian => profile.swap(8, 9),
            Mode::Phrygian => profile.swap(1, 2),
            Mode::Lydian => profile.swap(5, 6),
            Mode::Mixolydian => profile.swap(10, 11),
            Mode::Locrian => {
                profile.swap(1, 2);
                profile.swap(6, 7);
            }
            Mode::Major | Mode::Minor => unreachable!("filtered to modal keys"),
        }
        ranked.push(candidate(key, &center(profile)));
    }
    ranked.sort_by(|a, b| b.score.total_cmp(&a.score));
    if let Some(index) = ranked
        .iter()
        .position(|c| Some(c.key) == hint && c.score >= ranked[0].score - 0.12)
    {
        ranked[..=index].rotate_right(1);
    }
    ranked.truncate(4);
    ranked
}
