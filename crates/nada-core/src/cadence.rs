//! Speech cadence, pause extraction (Osho pauses, Sadhguru pulse, Maharishi melodic wave),
//! Neural Voice-Drone distillation, and persistent Organic Underlayers for structured music.
//!
//! Designed so structured sections (Midwest Emo, Imagine, Lovers, rock) never sound sterile:
//! real speech recordings or archetypal cadence profiles drive the `[[tide]]` wave, organic
//! rhythmic underlayers, Bansuri speech-melodies, and Chimera + Neural Amp voice drones.

use crate::{
    Frame, Project, SAMPLE_RATE,
    project::{Clip, Device, NoteClip, Setting, TidePoint, Track, TunedNote},
};
use std::collections::BTreeMap;

/// Built-in archetypal speech cadence profiles for one-click organic phrasing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeechProfile {
    /// Slow, velvety syllables separated by deep dramatic silences (Osho pauses).
    Osho,
    /// Grounded, resonant baritone cadence with firm rhythmic stresses (Sadhguru).
    Sadhguru,
    /// Light, lilting, singing melodic wave contour (Maharishi Mahesh Yogi).
    Maharishi,
}

impl SpeechProfile {
    pub const ALL: [Self; 3] = [Self::Osho, Self::Sadhguru, Self::Maharishi];

    pub fn key(self) -> &'static str {
        match self {
            Self::Osho => "osho",
            Self::Sadhguru => "sadhguru",
            Self::Maharishi => "maharishi",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Osho => "Osho (Deep Pauses)",
            Self::Sadhguru => "Sadhguru (Grounded Pulse)",
            Self::Maharishi => "Maharishi (Singing Wave)",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "osho" => Ok(Self::Osho),
            "sadhguru" | "sg" => Ok(Self::Sadhguru),
            "maharishi" | "mahesh" => Ok(Self::Maharishi),
            _ => Err(format!(
                "unknown cadence profile {raw:?}; use osho, sadhguru, or maharishi"
            )),
        }
    }
}

/// Target instrument role when turning speech cadence into a musical track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CadenceTarget {
    Kala,
    Bansuri,
    Guitar,
}

/// Persistent organic underlayers built to sit underneath structured sections so they never feel sterile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnderlayerStyle {
    /// Breathing Chimera formant bed through Neural Amp (glass_resonator) + Moss Erosion + Memory.
    LivingBed,
    /// Whisper-quiet organic wood/water Kala pulse tucked underneath structured drums.
    GhostKala,
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SpeechOnset {
    pub beat: f64,
    pub length_beats: f64,
    pub strength: f32,
    /// Estimated fundamental pitch in Hz when voiced (`75..=1000 Hz`).
    pub pitch_hz: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpeechPause {
    pub start_beat: f64,
    pub end_beat: f64,
    pub duration_s: f64,
}

#[derive(Clone, Debug, Default)]
pub struct SpeechAnalysis {
    pub onsets: Vec<SpeechOnset>,
    pub pauses: Vec<SpeechPause>,
    pub total_beats: f64,
}

/// Analyse a 48 kHz stereo speech/voice buffer for syllable onsets, voiced pitch contour,
/// and dramatic silence pauses (Osho-style breathing gaps).
pub fn analyse_audio(frames: &[Frame], tempo_bpm: f64) -> SpeechAnalysis {
    let rate = f64::from(SAMPLE_RATE);
    let beats_per_sec = tempo_bpm.clamp(1.0, 999.0) / 60.0;
    let total_beats = (frames.len() as f64 / rate) * beats_per_sec;
    if frames.len() < 480 {
        return SpeechAnalysis {
            total_beats,
            ..Default::default()
        };
    }

    // 10 ms hop (480 samples at 48 kHz), 20 ms analysis window.
    let hop = (SAMPLE_RATE / 100) as usize;
    let win = hop * 2;
    let mut mono = Vec::with_capacity(frames.len());
    for f in frames {
        mono.push(0.5 * (f[0] + f[1]));
    }

    let mut rms = Vec::with_capacity(mono.len() / hop + 1);
    let mut pos = 0;
    while pos + win <= mono.len() {
        let sum_sq: f32 = mono[pos..pos + win].iter().map(|x| x * x).sum();
        rms.push((sum_sq / win as f32).sqrt());
        pos += hop;
    }
    if rms.is_empty() {
        return SpeechAnalysis {
            total_beats,
            ..Default::default()
        };
    }

    let mut sorted = rms.clone();
    sorted.sort_by(f32::total_cmp);
    let peak = sorted[sorted.len() - 1];
    const QUIET_FLOOR: f32 = 1e-4;
    if peak < QUIET_FLOOR {
        return SpeechAnalysis {
            total_beats,
            ..Default::default()
        };
    }
    // Measure the upper percentile among active windows, even for very sparse speech.
    let p20 = sorted[sorted.len() / 5];
    let floor = (p20 * 1.8).max(peak * 0.08).max(QUIET_FLOOR).min(peak);
    let active = &sorted[sorted.partition_point(|&energy| energy < floor)..];
    let p95 = active[active.len() * 95 / 100];
    let silence_thresh = (p20 * 1.8).max(p95 * 0.08).min(p95 * 0.35);

    // 1. Detect pauses (>= 0.32 s continuous below silence_thresh).
    let min_pause_hops = 32usize; // 320 ms
    let mut pauses = Vec::new();
    let mut run_start: Option<usize> = None;
    for (i, &e) in rms.iter().enumerate() {
        if e < silence_thresh {
            if run_start.is_none() {
                run_start = Some(i);
            }
        } else if let Some(s) = run_start.take()
            && i - s >= min_pause_hops
        {
            let start_s = s as f64 * 0.01;
            let end_s = i as f64 * 0.01;
            pauses.push(SpeechPause {
                start_beat: start_s * beats_per_sec,
                end_beat: end_s * beats_per_sec,
                duration_s: end_s - start_s,
            });
        }
    }
    if let Some(s) = run_start
        && rms.len() - s >= min_pause_hops
    {
        let start_s = s as f64 * 0.01;
        let end_s = rms.len() as f64 * 0.01;
        pauses.push(SpeechPause {
            start_beat: start_s * beats_per_sec,
            end_beat: end_s * beats_per_sec,
            duration_s: end_s - start_s,
        });
    }

    // 2. Detect syllable onsets (local energy rise with 140 ms refractory gap).
    let mut onsets = Vec::new();
    let mut env = 0.0f32;
    let mut last_onset_hop: Option<usize> = None;
    let refractory = 14usize; // 140 ms
    for i in 1..rms.len().saturating_sub(1) {
        let cur = rms[i];
        let prev = rms[i - 1];
        let next = rms[i + 1];
        env = env * 0.86 + cur * 0.14;
        let local_peak = cur >= prev && cur >= next && cur > silence_thresh * 1.45;
        let rising = cur > env * 1.15 || cur > prev * 1.25;
        let far_enough = last_onset_hop.is_none_or(|p| i - p >= refractory);
        if local_peak && rising && far_enough {
            last_onset_hop = Some(i);
            let beat = (i as f64 * 0.01) * beats_per_sec;
            let strength = (cur / p95).clamp(0.28, 1.0);
            let sample_idx = i * hop;
            let pitch_hz = estimate_voice_pitch(&mono, sample_idx);
            onsets.push(SpeechOnset {
                beat,
                length_beats: 0.5,
                strength,
                pitch_hz,
            });
        }
    }
    // Set natural syllable durations up to next onset or first upcoming pause.
    for i in 0..onsets.len() {
        let cur = onsets[i].beat;
        let next_onset = onsets
            .get(i + 1)
            .map_or(total_beats, |n| n.beat)
            .min(total_beats);
        let next_pause = pauses
            .iter()
            .find(|p| p.start_beat > cur)
            .map(|p| p.start_beat);
        let boundary = next_pause.map_or(next_onset, |ps| next_onset.min(ps));
        let mut dur = ((boundary - cur) * 0.85).clamp(0.18, 2.5);
        if let Some(ps) = next_pause
            && ps <= next_onset
        {
            // End crisply right as the Osho silence opens (never bleed into pause).
            dur = dur.min((ps - cur).max(0.05));
        }
        onsets[i].length_beats = dur;
    }

    SpeechAnalysis {
        onsets,
        pauses,
        total_beats,
    }
}

/// Follow sustained and legato humming between syllable onsets. Keep its timing and cents.
pub fn analyse_melody(frames: &[Frame], tempo_bpm: f64) -> Vec<TunedNote> {
    let hop = (SAMPLE_RATE / 50) as usize;
    let win = (SAMPLE_RATE * 3 / 100) as usize;
    let beat = |frames: usize| frames as f64 * tempo_bpm / (60. * f64::from(SAMPLE_RATE));
    let mono: Vec<_> = frames.iter().map(|f| (f[0] + f[1]) * 0.5).collect();
    let mut notes: Vec<TunedNote> = Vec::new();
    let mut voiced_until = 0;
    for start in (0..mono.len()).step_by(hop) {
        let left = start.saturating_sub((win - hop) / 2);
        let end = (start + hop).min(mono.len());
        if let Some(hz) = estimate_voice_pitch(&mono, left) {
            let midi = (69. + 12. * (hz / 440.).log2()).clamp(0., 127.);
            let pitch = midi.round() as u8;
            let cents = (midi - f32::from(pitch)) * 100.;
            if let Some(previous) = notes.last_mut()
                && voiced_until == start
                && previous.pitch == pitch
            {
                let duration = beat(end) - previous.start_beats;
                previous.cents += (cents - previous.cents) * (beat(end - start) / duration) as f32;
                previous.length_beats = duration;
            } else {
                notes.push(TunedNote {
                    start_beats: beat(start),
                    length_beats: beat(end - start),
                    pitch,
                    cents,
                    velocity: 0.75,
                });
            }
            voiced_until = end;
        }
    }
    notes
}

/// Place an extracted phrase as an editable note clip with its original spacing.
pub fn melody_clip(notes: &[TunedNote], start_beats: f64) -> NoteClip {
    use std::fmt::Write as _;
    let mut clip = NoteClip {
        start_beats,
        ..Default::default()
    };
    for note in notes {
        clip.length_beats = clip.length_beats.max(note.start_beats + note.length_beats);
        let _ = writeln!(
            clip.notes,
            "{} {}{:+.3}c {} {}",
            note.start_beats, note.pitch, note.cents, note.length_beats, note.velocity
        );
    }
    clip
}

/// Pick the first strong autocorrelation peak after removing DC.
fn estimate_voice_pitch(mono: &[f32], start: usize) -> Option<f32> {
    const STRIDE: usize = 4;
    const RATE: usize = SAMPLE_RATE as usize / STRIDE;
    const WIN: usize = RATE * 3 / 100;
    let slice = mono.get(start..(start + WIN * STRIDE).min(mono.len()))?;
    let len = slice.len() / STRIDE;
    if len < RATE / 75 + RATE / 200 {
        return None;
    }
    let mut centered = [0.0f32; WIN];
    for (dst, block) in centered.iter_mut().zip(slice.as_chunks::<STRIDE>().0) {
        *dst = block.iter().sum::<f32>() / STRIDE as f32;
    }
    let centered = &mut centered[..len];
    let mean = centered.iter().copied().sum::<f32>() / len as f32;
    let mut energy = 0.0f32;
    for value in centered.iter_mut() {
        *value -= mean;
        energy += *value * *value;
    }
    if energy < len as f32 * 1e-10 {
        return None;
    }
    let min_lag = RATE / 1000;
    let max_lag = (RATE / 75).min(len / 2);
    let span = max_lag - min_lag + 1;
    let mut corrs = [0.0f32; WIN / 2 + 1];
    let mut best_lag = 0usize;
    let mut best_corr = 0.0f32;
    for (idx, lag) in (min_lag..=max_lag).enumerate() {
        let mut dot = 0.0f32;
        let mut e1 = 0.0f32;
        let mut e2 = 0.0f32;
        let n = len - lag;
        for i in 0..n {
            let a = centered[i];
            let b = centered[i + lag];
            dot += a * b;
            e1 += a * a;
            e2 += b * b;
        }
        let denom = (e1 * e2).sqrt().max(1e-9);
        let r = dot / denom;
        corrs[idx] = r;
        if r > best_corr {
            best_corr = r;
            best_lag = lag;
        }
    }
    if best_corr <= 0.42 || best_lag == 0 {
        return None;
    }
    // Pick the first local peak >= 0.85 * best_corr (shortest valid period -> true fundamental).
    let thresh = best_corr * 0.85;
    let mut chosen_lag = best_lag;
    if span >= 2 && corrs[0] >= thresh && corrs[0] >= corrs[1] {
        chosen_lag = min_lag;
    } else {
        for idx in 1..span.saturating_sub(1) {
            let r = corrs[idx];
            if r >= thresh && r >= corrs[idx - 1] && r >= corrs[idx + 1] {
                chosen_lag = min_lag + idx;
                break;
            }
        }
    }
    let idx = chosen_lag - min_lag;
    let sub_sample = if (1..span - 1).contains(&idx) {
        let (a, b, c) = (corrs[idx - 1], corrs[idx], corrs[idx + 1]);
        (0.5 * (a - c) / (a - 2. * b + c).min(-1e-7)).clamp(-0.5, 0.5)
    } else {
        0.
    };
    Some(RATE as f32 / (chosen_lag as f32 + sub_sample))
}

/// Generate an archetypal speech cadence & pause structure (Osho, Sadhguru, or Maharishi)
/// over `bars` bars so Piet can sculpt organic cadences immediately even without a WAV.
pub fn from_profile(profile: SpeechProfile, bars: usize, beats_per_bar: f64) -> SpeechAnalysis {
    let bars = bars.max(4);
    let total_beats = bars as f64 * beats_per_bar;
    let mut onsets = Vec::new();
    let mut pauses = Vec::new();
    let cycle = 16.0_f64; // 4-bar conversational paragraph
    let mut base = 0.0;
    let mut para = 0usize;
    while base < total_beats - 0.5 {
        match profile {
            SpeechProfile::Osho => {
                // Velvety unhurried phrase → long 3.5-beat Osho silence → soft whisper → deep 4.5-beat silence.
                let phrase: &[(f64, f64, f32, f32)] = &[
                    (0.00, 0.85, 0.62, 118.0),
                    (0.95, 0.70, 0.48, 112.0),
                    (1.80, 1.05, 0.72, 126.0),
                    (3.05, 1.15, 0.55, 108.0),
                    // Deep Osho pause: 4.25..8.00
                    (8.00, 0.90, 0.58, 122.0),
                    (9.05, 0.80, 0.68, 134.0),
                    (10.10, 1.35, 0.50, 105.0),
                    // Second deep Osho pause: 11.50..16.00
                ];
                for &(dt, len, vel, hz) in phrase {
                    let b = base + dt;
                    if b + 0.15 < total_beats {
                        let shift = 1.0 + 0.04 * ((para % 3) as f32 - 1.0);
                        onsets.push(SpeechOnset {
                            beat: b,
                            length_beats: len.min(total_beats - b),
                            strength: vel,
                            pitch_hz: Some(hz * shift),
                        });
                    }
                }
                for &(ps, pe) in &[(4.25, 8.0), (11.5, 16.0)] {
                    let s = base + ps;
                    let e = (base + pe).min(total_beats);
                    if e - s > 0.5 {
                        pauses.push(SpeechPause {
                            start_beat: s,
                            end_beat: e,
                            duration_s: (e - s) * 0.5,
                        });
                    }
                }
            }
            SpeechProfile::Sadhguru => {
                // Grounded resonant baritone pulse: firm rhythmic stresses with decisive breath gaps.
                let phrase: &[(f64, f64, f32, f32)] = &[
                    (0.00, 0.45, 0.86, 98.0),
                    (0.55, 0.40, 0.64, 104.0),
                    (1.10, 0.55, 0.78, 110.0),
                    (1.75, 0.40, 0.58, 102.0),
                    (2.35, 0.70, 0.90, 116.0),
                    (3.25, 0.45, 0.54, 96.0),
                    // Grounded breath pause: 3.8..6.0
                    (6.00, 0.45, 0.84, 108.0),
                    (6.55, 0.35, 0.62, 114.0),
                    (7.00, 0.50, 0.80, 122.0),
                    (7.65, 0.65, 0.72, 104.0),
                    (8.50, 0.45, 0.58, 98.0),
                    (9.20, 0.85, 0.92, 118.0),
                    (10.30, 0.55, 0.60, 94.0),
                    // Decisive resonant pause: 11.0..13.5
                    (13.50, 0.55, 0.76, 106.0),
                    (14.20, 0.80, 0.68, 96.0),
                ];
                for &(dt, len, vel, hz) in phrase {
                    let b = base + dt;
                    if b + 0.15 < total_beats {
                        let shift = 1.0 + 0.03 * ((para % 2) as f32);
                        onsets.push(SpeechOnset {
                            beat: b,
                            length_beats: len.min(total_beats - b),
                            strength: vel,
                            pitch_hz: Some(hz * shift),
                        });
                    }
                }
                for &(ps, pe) in &[(3.8, 6.0), (11.0, 13.5)] {
                    let s = base + ps;
                    let e = (base + pe).min(total_beats);
                    if e - s > 0.5 {
                        pauses.push(SpeechPause {
                            start_beat: s,
                            end_beat: e,
                            duration_s: (e - s) * 0.5,
                        });
                    }
                }
            }
            SpeechProfile::Maharishi => {
                // Light, lilting, singing melodic wave cadence with rising lilt and gentle chuckle-pauses.
                let phrase: &[(f64, f64, f32, f32)] = &[
                    (0.00, 0.65, 0.66, 175.0),
                    (0.55, 0.75, 0.74, 196.0),
                    (1.20, 0.85, 0.82, 220.0),
                    (1.95, 0.75, 0.68, 246.0),
                    (2.60, 0.95, 0.78, 220.0),
                    (3.45, 0.70, 0.58, 196.0),
                    // Gentle floating pause: 4.3..6.5
                    (6.50, 0.65, 0.70, 196.0),
                    (7.05, 0.75, 0.78, 220.0),
                    (7.70, 0.90, 0.85, 261.0),
                    (8.50, 0.80, 0.74, 246.0),
                    (9.20, 1.00, 0.66, 220.0),
                    (10.10, 0.90, 0.58, 175.0),
                    // Floating melodic pause: 11.2..14.0
                    (14.00, 0.85, 0.68, 196.0),
                    (14.75, 0.95, 0.62, 165.0),
                ];
                for &(dt, len, vel, hz) in phrase {
                    let b = base + dt;
                    if b + 0.15 < total_beats {
                        let shift = if para % 2 == 1 { 1.122 } else { 1.0 };
                        onsets.push(SpeechOnset {
                            beat: b,
                            length_beats: len.min(total_beats - b),
                            strength: vel,
                            pitch_hz: Some(hz * shift),
                        });
                    }
                }
                for &(ps, pe) in &[(4.3, 6.5), (11.2, 14.0)] {
                    let s = base + ps;
                    let e = (base + pe).min(total_beats);
                    if e - s > 0.5 {
                        pauses.push(SpeechPause {
                            start_beat: s,
                            end_beat: e,
                            duration_s: (e - s) * 0.5,
                        });
                    }
                }
            }
        }
        base += cycle;
        para += 1;
    }
    SpeechAnalysis {
        onsets,
        pauses,
        total_beats,
    }
}

/// Convert extracted speech pauses directly into the project's global `[[tide]]` curve.
/// When `bloom_in_pauses` is true, speech stays grounded (`0.14`) and every Osho pause opens
/// smoothly into alien Nada Shesha space (`0.88`), snapping back cleanly as the next phrase starts.
pub fn apply_pauses_to_tide(
    project: &mut Project,
    analysis: &SpeechAnalysis,
    bloom_in_pauses: bool,
) {
    let (speech_val, pause_val) = if bloom_in_pauses {
        (0.14, 0.88)
    } else {
        (0.76, 0.08)
    };
    let mut pts = Vec::new();
    let push_unique = |pts: &mut Vec<TidePoint>, beat: f64, value: f64, snap: bool| {
        let beat = (beat * 100.0).round() / 100.0;
        if beat < 0.0 {
            return;
        }
        if let Some(last) = pts.last_mut() {
            if (last.beat - beat).abs() < 0.05 {
                last.value = value;
                last.snap = snap;
                return;
            }
            if beat < last.beat {
                return;
            }
        }
        pts.push(TidePoint { beat, value, snap });
    };

    push_unique(&mut pts, 0.0, speech_val, false);
    for pause in &analysis.pauses {
        let mid = pause.start_beat + (pause.end_beat - pause.start_beat) * 0.55;
        push_unique(&mut pts, pause.start_beat, speech_val, false);
        push_unique(&mut pts, mid, pause_val, false);
        // Clean threshold snap back into grounded clarity right as the next spoken phrase lands.
        push_unique(&mut pts, pause.end_beat, speech_val, true);
    }
    if pts.len() == 1 {
        push_unique(&mut pts, analysis.total_beats.max(16.0), pause_val, false);
    }
    project.tide = pts;
}

fn project_root_midi(key: &str) -> u8 {
    (60 + crate::songkits::key_root_semitone(key).unwrap_or(2)) as u8
}

fn key_scale_intervals(key: &str) -> &'static [i32] {
    let k = key.to_ascii_lowercase();
    if k.contains("maj") {
        &[0, 2, 4, 7, 9, 11] // luminous maj9/pentatonic color
    } else {
        &[0, 2, 3, 5, 7, 10] // natural minor / soulful modal
    }
}

fn unique_track_name(project: &Project, base: &str) -> String {
    let clean: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let base = if clean.is_empty() {
        "organic".to_owned()
    } else {
        clean
    };
    if !project.tracks.contains_key(&base) {
        return base;
    }
    for n in 2..999 {
        let cand = format!("{base}_{n}");
        if !project.tracks.contains_key(&cand) {
            return cand;
        }
    }
    format!("{base}_x")
}

/// Turn speech cadence & pitch contour into a living, organic instrument track (`Kala`, `Bansuri`, or `Guitar`)
/// layered at `chaos = 0.58, tide_follow = 0.35` so it weaves naturally underneath structured grooves.
pub fn add_cadence_track(
    project: &mut Project,
    analysis: &SpeechAnalysis,
    target: CadenceTarget,
    label: &str,
) -> String {
    let root = project_root_midi(&project.key);
    let scale = key_scale_intervals(&project.key);
    let length_beats = analysis.total_beats.max(16.0).ceil();

    // Map average voiced pitch so melodic excursions translate naturally into scale degrees.
    let avg_hz = {
        let mut sum = 0.0f32;
        let mut count = 0usize;
        for o in &analysis.onsets {
            if let Some(hz) = o.pitch_hz {
                sum += hz;
                count += 1;
            }
        }
        if count > 0 { sum / count as f32 } else { 150.0 }
    };

    let mut note_lines = String::new();
    for (idx, onset) in analysis.onsets.iter().enumerate() {
        if onset.beat + 0.08 >= length_beats {
            continue;
        }
        let ratio = onset
            .pitch_hz
            .map_or(1.0, |hz| (hz / avg_hz).clamp(0.5, 2.0));
        let semi_offset = (12.0 * ratio.log2()).round() as i32;
        let octave = semi_offset.div_euclid(12);
        let rem = semi_offset.rem_euclid(12);
        let nearest = *scale.iter().min_by_key(|&&s| (s - rem).abs()).unwrap_or(&0);
        let base_oct = match target {
            CadenceTarget::Bansuri => 12,
            CadenceTarget::Guitar => 0,
            CadenceTarget::Kala => -12,
        };
        let pitch = (i32::from(root) + base_oct + octave * 12 + nearest).clamp(36, 96) as u8;
        // Subtle organic microtonal inflection from speech prosody for Bansuri.
        let cents_suffix = if target == CadenceTarget::Bansuri {
            let micro = ((12.0 * ratio.log2() - semi_offset as f32) * 35.0).round() as i32;
            if micro.abs() >= 4 {
                format!("{micro:+}c")
            } else {
                String::new()
            }
        } else {
            String::new()
        };
        let next_pause = analysis
            .pauses
            .iter()
            .find(|p| p.start_beat > onset.beat)
            .map(|p| p.start_beat);
        let max_len = next_pause
            .map_or(length_beats - onset.beat, |ps| {
                (length_beats - onset.beat).min(ps - onset.beat)
            })
            .max(0.05);
        // Overlap consecutive Bansuri notes slightly so true Indian *meend* glides sing,
        // unless an Osho silence opens before the next syllable.
        let desired_len = match target {
            CadenceTarget::Bansuri => {
                let next_start = analysis
                    .onsets
                    .get(idx + 1)
                    .map_or(length_beats, |n| n.beat);
                let gap = next_start - onset.beat;
                if gap > 0.15 && gap < 2.2 && next_pause.is_none_or(|ps| ps >= next_start) {
                    gap + 0.14
                } else {
                    onset.length_beats.max(0.6)
                }
            }
            CadenceTarget::Guitar => onset.length_beats.clamp(0.4, 2.5),
            CadenceTarget::Kala => onset.length_beats.clamp(0.2, 1.0),
        };
        let len = desired_len.min(max_len);
        let vel = onset.strength.clamp(0.25, 0.92);
        note_lines.push_str(&format!(
            "{:.2} {}{} {:.2} {:.2}\n",
            onset.beat, pitch, cents_suffix, len, vel
        ));
    }

    let (suffix, instrument, fx, gain_db) = match target {
        CadenceTarget::Kala => {
            let mut params = BTreeMap::new();
            params.insert("law".into(), Setting::Choice("weave".into()));
            params.insert("matter".into(), Setting::Choice("wood".into()));
            params.insert("cohesion".into(), Setting::Number(0.55));
            params.insert("alive".into(), Setting::Number(0.72));
            params.insert("density".into(), Setting::Number(0.0));
            params.insert("sub_weight".into(), Setting::Number(0.25));
            params.insert("pocket_sway".into(), Setting::Number(0.45));
            params.insert("autonomous".into(), Setting::Switch(false));
            let mut er_p = BTreeMap::new();
            er_p.insert("material".into(), Setting::Choice("wind".into()));
            er_p.insert("age".into(), Setting::Number(0.32));
            er_p.insert("mix".into(), Setting::Number(0.36));
            (
                "kala",
                Device {
                    kind: "kala".into(),
                    params,
                    ..Default::default()
                },
                vec![Device {
                    name: Some("cadence_wind".into()),
                    kind: "erosion".into(),
                    params: er_p,
                    ..Default::default()
                }],
                -8.5,
            )
        }
        CadenceTarget::Bansuri => {
            let mut params = BTreeMap::new();
            params.insert("style".into(), Setting::Choice("bansuri".into()));
            params.insert("breath".into(), Setting::Number(0.44));
            params.insert("meend_ms".into(), Setting::Number(135.0));
            params.insert("vibrato_depth".into(), Setting::Number(0.36));
            params.insert("warmth".into(), Setting::Number(0.62));
            let mut mem_p = BTreeMap::new();
            mem_p.insert("forgetting".into(), Setting::Number(0.50));
            mem_p.insert("drift_cents".into(), Setting::Number(12.0));
            mem_p.insert("mix".into(), Setting::Number(0.38));
            (
                "bansuri",
                Device {
                    kind: "bansuri".into(),
                    params,
                    ..Default::default()
                },
                vec![Device {
                    name: Some("cadence_memory".into()),
                    kind: "memory".into(),
                    params: mem_p,
                    ..Default::default()
                }],
                -6.5,
            )
        }
        CadenceTarget::Guitar => {
            let mut params = BTreeMap::new();
            params.insert("style".into(), Setting::Choice("midwest_emo".into()));
            params.insert("ring".into(), Setting::Number(0.55));
            params.insert("twang".into(), Setting::Number(0.52));
            let mut amp_p = BTreeMap::new();
            amp_p.insert("cabinet".into(), Setting::Choice("open_1x12".into()));
            amp_p.insert("sag".into(), Setting::Number(0.30));
            amp_p.insert("mix".into(), Setting::Number(0.85));
            (
                "guitar",
                Device {
                    kind: "guitar".into(),
                    params,
                    ..Default::default()
                },
                vec![Device {
                    name: Some("cadence_amp".into()),
                    kind: "neural_amp".into(),
                    model_a: Some("boutique_tube".into()),
                    params: amp_p,
                    ..Default::default()
                }],
                -7.0,
            )
        }
    };

    let name = unique_track_name(project, &format!("{label}_{suffix}"));
    let clips = if note_lines.is_empty() {
        Vec::new()
    } else {
        vec![Clip::Notes(NoteClip {
            start_beats: 0.0,
            length_beats,
            notes: note_lines,
            loop_beats: None,
        })]
    };
    let track = Track {
        gain_db,
        chaos: Some(0.58),
        tide_follow: Some(0.35),
        instrument: Some(instrument),
        fx,
        clips,
        ..Default::default()
    };
    project.order.push(name.clone());
    project.tracks.insert(name.clone(), track);
    name
}

/// Distill ANY voice sound in `[sounds]` into a persistent Neural Voice-Drone Underlayer
/// (`Chimera` voice-DNA → `Neural Amp (glass_resonator)` → `Moss Erosion` → `Memory`),
/// pinned at `chaos = 0.62, tide_follow = 0.35` so it breathes beneath structured grooves.
pub fn add_voice_neural_drone(project: &mut Project, sound_name: &str) -> Result<String, String> {
    if !project.sounds.contains_key(sound_name) {
        return Err(format!("no sound named {sound_name:?} in project"));
    }
    let root = project_root_midi(&project.key).saturating_sub(12); // Deep resonant baritone drone
    let fifth = root + 7;
    let length_beats = arrangement_beats(project).max(32.0);

    let mut inst_params = BTreeMap::new();
    inst_params.insert("morph_x".into(), Setting::Number(0.22));
    inst_params.insert("morph_y".into(), Setting::Number(0.24));
    inst_params.insert("breath".into(), Setting::Number(0.48));
    inst_params.insert("orbit_shape".into(), Setting::Choice("drift".into()));
    inst_params.insert("orbit_rate_hz".into(), Setting::Number(0.11));
    inst_params.insert("orbit_depth".into(), Setting::Number(0.46));
    inst_params.insert("mutate".into(), Setting::Number(0.20));
    inst_params.insert("stereo_spread".into(), Setting::Number(0.78));
    inst_params.insert("attack_ms".into(), Setting::Number(680.0));
    inst_params.insert("release_ms".into(), Setting::Number(2400.0));
    inst_params.insert("cutoff_hz".into(), Setting::Number(3600.0));

    let mut amp_params = BTreeMap::new();
    amp_params.insert("input_db".into(), Setting::Number(2.0));
    amp_params.insert("sag".into(), Setting::Number(0.42));
    amp_params.insert("feedback".into(), Setting::Number(0.28));
    amp_params.insert("cabinet".into(), Setting::Choice("glass_resonator".into()));
    amp_params.insert("tone".into(), Setting::Number(-0.22));
    amp_params.insert("mix".into(), Setting::Number(0.62));

    let mut er_params = BTreeMap::new();
    er_params.insert("material".into(), Setting::Choice("moss".into()));
    er_params.insert("age".into(), Setting::Number(0.38));
    er_params.insert("mix".into(), Setting::Number(0.42));

    let mut mem_params = BTreeMap::new();
    mem_params.insert("forgetting".into(), Setting::Number(0.58));
    mem_params.insert("drift_cents".into(), Setting::Number(16.0));
    mem_params.insert("span_ms".into(), Setting::Number(780.0));
    mem_params.insert("mix".into(), Setting::Number(0.46));

    let name = unique_track_name(project, &format!("{sound_name}_drone"));
    let clip = Clip::Notes(NoteClip {
        start_beats: 0.0,
        length_beats,
        loop_beats: Some(16.0),
        notes: format!("0.00 {root} 15.80 0.72\n0.50 {fifth} 15.30 0.48\n"),
    });
    let track = Track {
        gain_db: -9.5,
        chaos: Some(0.62),
        tide_follow: Some(0.35),
        instrument: Some(Device {
            kind: "chimera".into(),
            corners: vec![
                sound_name.to_owned(),
                "bowed_glass".into(),
                "breath_voice".into(),
                "bansuri_flute".into(),
            ],
            params: inst_params,
            ..Default::default()
        }),
        fx: vec![
            Device {
                name: Some("drone_amp".into()),
                kind: "neural_amp".into(),
                model_a: Some("boutique_tube".into()),
                model_b: Some("tape_console".into()),
                params: amp_params,
                ..Default::default()
            },
            Device {
                name: Some("drone_moss".into()),
                kind: "erosion".into(),
                params: er_params,
                ..Default::default()
            },
            Device {
                name: Some("drone_memory".into()),
                kind: "memory".into(),
                params: mem_params,
                ..Default::default()
            },
        ],
        clips: vec![clip],
        ..Default::default()
    };
    project.order.push(name.clone());
    project.tracks.insert(name.clone(), track);
    Ok(name)
}

/// Add a persistent Organic Underlayer track designed to sit underneath structured Midwest Emo /
/// Lovers / Imagine sections at `chaos = 0.58, tide_follow = 0.35` so structured sections stay
/// alive, tactile, and unmistakably Nada Shesha.
pub fn add_organic_underlayer(project: &mut Project, style: UnderlayerStyle) -> String {
    let root = project_root_midi(&project.key).saturating_sub(12);
    let fifth = root + 7;
    let ninth = root + 14;
    let length_beats = arrangement_beats(project).max(32.0);

    match style {
        UnderlayerStyle::LivingBed => {
            let mut inst_params = BTreeMap::new();
            inst_params.insert("morph_x".into(), Setting::Number(0.35));
            inst_params.insert("morph_y".into(), Setting::Number(0.28));
            inst_params.insert("breath".into(), Setting::Number(0.50));
            inst_params.insert("orbit_shape".into(), Setting::Choice("lissajous".into()));
            inst_params.insert("orbit_rate_hz".into(), Setting::Number(0.14));
            inst_params.insert("orbit_depth".into(), Setting::Number(0.52));
            inst_params.insert("mutate".into(), Setting::Number(0.24));
            inst_params.insert("stereo_spread".into(), Setting::Number(0.82));
            inst_params.insert("attack_ms".into(), Setting::Number(520.0));
            inst_params.insert("release_ms".into(), Setting::Number(2200.0));
            inst_params.insert("cutoff_hz".into(), Setting::Number(4200.0));

            let mut amp_params = BTreeMap::new();
            amp_params.insert("cabinet".into(), Setting::Choice("glass_resonator".into()));
            amp_params.insert("sag".into(), Setting::Number(0.32));
            amp_params.insert("mix".into(), Setting::Number(0.45));

            let mut er_params = BTreeMap::new();
            er_params.insert("material".into(), Setting::Choice("moss".into()));
            er_params.insert("age".into(), Setting::Number(0.35));
            er_params.insert("mix".into(), Setting::Number(0.40));

            let mut mem_params = BTreeMap::new();
            mem_params.insert("forgetting".into(), Setting::Number(0.55));
            mem_params.insert("drift_cents".into(), Setting::Number(14.0));
            mem_params.insert("mix".into(), Setting::Number(0.42));

            let name = unique_track_name(project, "organic_bed");
            let track = Track {
                gain_db: -10.5,
                chaos: Some(0.58),
                tide_follow: Some(0.35),
                instrument: Some(Device {
                    kind: "chimera".into(),
                    corners: vec![
                        "breath_voice".into(),
                        "bowed_glass".into(),
                        "bansuri_flute".into(),
                        "lovers_pad".into(),
                    ],
                    params: inst_params,
                    ..Default::default()
                }),
                fx: vec![
                    Device {
                        name: Some("bed_resonator".into()),
                        kind: "neural_amp".into(),
                        model_a: Some("tape_console".into()),
                        params: amp_params,
                        ..Default::default()
                    },
                    Device {
                        name: Some("bed_moss".into()),
                        kind: "erosion".into(),
                        params: er_params,
                        ..Default::default()
                    },
                    Device {
                        name: Some("bed_memory".into()),
                        kind: "memory".into(),
                        params: mem_params,
                        ..Default::default()
                    },
                ],
                clips: vec![Clip::Notes(NoteClip {
                    start_beats: 0.0,
                    length_beats,
                    loop_beats: Some(16.0),
                    notes: format!(
                        "0.00 {root} 15.80 0.68\n0.25 {fifth} 15.50 0.48\n4.00 {ninth}+12c 11.60 0.36\n"
                    ),
                })],
                ..Default::default()
            };
            project.order.push(name.clone());
            project.tracks.insert(name.clone(), track);
            name
        }
        UnderlayerStyle::GhostKala => {
            let mut params = BTreeMap::new();
            params.insert("law".into(), Setting::Choice("mycelium".into()));
            params.insert("matter".into(), Setting::Choice("wood".into()));
            params.insert("cohesion".into(), Setting::Number(0.52));
            params.insert("tension".into(), Setting::Number(0.44));
            params.insert("body".into(), Setting::Number(0.42));
            params.insert("alive".into(), Setting::Number(0.76));
            params.insert("speed_hz".into(), Setting::Number(project.tempo_bpm / 60.0));
            params.insert("density".into(), Setting::Number(0.42));
            params.insert("sub_weight".into(), Setting::Number(0.12));
            params.insert("pocket_sway".into(), Setting::Number(0.42));
            params.insert("autonomous".into(), Setting::Switch(true));

            let mut mir_params = BTreeMap::new();
            mir_params.insert("fold_ms".into(), Setting::Number(420.0));
            mir_params.insert("antimatter".into(), Setting::Number(0.32));
            mir_params.insert("mix".into(), Setting::Number(0.38));

            let name = unique_track_name(project, "organic_kala");
            let track = Track {
                gain_db: -12.5,
                chaos: Some(0.60),
                tide_follow: Some(0.35),
                instrument: Some(Device {
                    kind: "kala".into(),
                    params,
                    ..Default::default()
                }),
                fx: vec![Device {
                    name: Some("ghost_mirror".into()),
                    kind: "mirror".into(),
                    params: mir_params,
                    ..Default::default()
                }],
                ..Default::default()
            };
            project.order.push(name.clone());
            project.tracks.insert(name.clone(), track);
            name
        }
    }
}

fn arrangement_beats(project: &Project) -> f64 {
    project
        .tracks
        .values()
        .flat_map(|t| &t.clips)
        .map(|c| match c {
            Clip::Audio(a) => a.start_beats + a.length_beats,
            Clip::Notes(n) => n.start_beats + n.length_beats,
        })
        .fold(0.0_f64, f64::max)
}

/// Apply a complete 48-bar whole-song arc + breathing volume & filter/morph automation across all tracks!
pub fn apply_whole_song_arc(project: &mut Project, with_osho_threshold: bool) {
    use crate::project::Section;
    let bar = project.beats_per_bar();
    let total_beats = 48.0 * bar;

    project.sections.clear();
    for (name, start_b, len_b) in [
        ("intro", 0.0, 8.0),
        ("opbouw", 8.0, 12.0),
        ("drempel", 20.0, 8.0),
        ("climax", 28.0, 12.0),
        ("uitloop", 40.0, 8.0),
    ] {
        project.sections.insert(
            name.into(),
            Section {
                start_beats: start_b * bar,
                length_beats: len_b * bar,
                key: None,
            },
        );
    }

    for track in project.tracks.values_mut() {
        for clip in &mut track.clips {
            if let Clip::Notes(nc) = clip
                && nc.start_beats == 0.0
                && nc.length_beats < total_beats
            {
                if nc.loop_beats.is_none() && nc.length_beats >= bar {
                    nc.loop_beats = Some(nc.length_beats);
                }
                if nc.loop_beats.is_some() {
                    nc.length_beats = total_beats;
                }
            }
        }
    }

    let intro_end = 8.0 * bar;
    let build_end = 20.0 * bar;
    let thresh_mid = 24.0 * bar;
    let climax_start = 28.0 * bar;
    let outro_start = 40.0 * bar;

    let pre_climax = climax_start - (0.5_f64).min(bar * 2.0);
    for (name, track) in &mut project.tracks {
        let base_db = track.gain_db.clamp(-96.0, 24.0);
        let peak_cap = base_db.clamp(6.0, 24.0);
        let kind = track
            .instrument
            .as_ref()
            .map_or("audio", |d| d.kind.as_str());
        let is_bed = name.contains("bed")
            || name.contains("drone")
            || matches!(kind, "chimera" | "bansuri" | "texture");
        let is_rhythm = matches!(kind, "kit" | "drums" | "kala");

        let gain_lane = if base_db <= -90.0 {
            vec![
                (0.0, Setting::Number(base_db)),
                (total_beats, Setting::Number(base_db)),
            ]
        } else if is_bed {
            vec![
                (0.0, Setting::Number((base_db - 2.0).clamp(-96.0, 24.0))),
                (intro_end, Setting::Number(base_db)),
                (
                    build_end,
                    Setting::Number((base_db - 1.5).clamp(-96.0, 24.0)),
                ),
                (
                    thresh_mid,
                    Setting::Number((base_db + 3.0).clamp(-96.0, peak_cap)),
                ),
                (
                    climax_start,
                    Setting::Number((base_db + 1.0).clamp(-96.0, peak_cap)),
                ),
                (outro_start, Setting::Number(base_db)),
                (
                    total_beats,
                    Setting::Number((base_db - 14.0).clamp(-96.0, 24.0)),
                ),
            ]
        } else if is_rhythm {
            vec![
                (0.0, Setting::Number((base_db - 9.0).clamp(-96.0, 24.0))),
                (intro_end, Setting::Number(base_db)),
                (
                    build_end,
                    Setting::Number((base_db - 12.0).clamp(-96.0, 24.0)),
                ),
                (
                    pre_climax,
                    Setting::Number((base_db - 12.0).clamp(-96.0, 24.0)),
                ),
                (
                    climax_start,
                    Setting::Number((base_db + 1.5).clamp(-96.0, peak_cap)),
                ),
                (
                    outro_start,
                    Setting::Number((base_db - 3.5).clamp(-96.0, 24.0)),
                ),
                (
                    total_beats,
                    Setting::Number((base_db - 18.0).clamp(-96.0, 24.0)),
                ),
            ]
        } else {
            vec![
                (0.0, Setting::Number((base_db - 4.0).clamp(-96.0, 24.0))),
                (
                    intro_end,
                    Setting::Number((base_db - 1.0).clamp(-96.0, 24.0)),
                ),
                (
                    build_end,
                    Setting::Number((base_db - 3.0).clamp(-96.0, 24.0)),
                ),
                (
                    thresh_mid,
                    Setting::Number((base_db - 1.0).clamp(-96.0, 24.0)),
                ),
                (
                    climax_start,
                    Setting::Number((base_db + 1.5).clamp(-96.0, peak_cap)),
                ),
                (
                    outro_start,
                    Setting::Number((base_db - 2.5).clamp(-96.0, 24.0)),
                ),
                (
                    total_beats,
                    Setting::Number((base_db - 16.0).clamp(-96.0, 24.0)),
                ),
            ]
        };
        track.automation.insert("gain_db".into(), gain_lane);

        match kind {
            "synth" | "guitar" => {
                let (default_cut, min_hz, max_hz) = if kind == "guitar" {
                    (7800.0, 200.0, 18_000.0)
                } else {
                    (2200.0, 20.0, 22_000.0)
                };
                let base_cut = track
                    .instrument
                    .as_ref()
                    .and_then(|d| d.params.get("cutoff_hz"))
                    .and_then(|s| match s {
                        Setting::Number(v) => Some(*v),
                        _ => None,
                    })
                    .unwrap_or(default_cut);
                let lo = (base_cut * 0.65).clamp(min_hz, max_hz);
                let mid = base_cut.clamp(min_hz, max_hz);
                let hi = (base_cut * 1.48).clamp(min_hz, max_hz);
                track.automation.insert(
                    "instrument.cutoff_hz".into(),
                    vec![
                        (0.0, Setting::Number(lo)),
                        (intro_end, Setting::Number(mid)),
                        (
                            build_end,
                            Setting::Number((lo * 1.12).clamp(min_hz, max_hz)),
                        ),
                        (climax_start, Setting::Number(hi)),
                        (outro_start, Setting::Number(mid)),
                        (total_beats, Setting::Number(lo)),
                    ],
                );
            }
            "chimera" => {
                track.automation.insert(
                    "instrument.morph_x".into(),
                    vec![
                        (0.0, Setting::Number(0.18)),
                        (intro_end, Setting::Number(0.46)),
                        (build_end, Setting::Number(0.32)),
                        (climax_start, Setting::Number(0.78)),
                        (outro_start, Setting::Number(0.44)),
                        (total_beats, Setting::Number(0.20)),
                    ],
                );
            }
            "kit" => {
                track.automation.insert(
                    "instrument.neural_morph".into(),
                    vec![
                        (0.0, Setting::Number(0.26)),
                        (intro_end, Setting::Number(0.48)),
                        (build_end, Setting::Number(0.62)),
                        (climax_start, Setting::Number(0.84)),
                        (outro_start, Setting::Number(0.42)),
                        (total_beats, Setting::Number(0.24)),
                    ],
                );
            }
            _ => {}
        }
    }

    project.alive = project.alive.max(0.28);
    if with_osho_threshold {
        project.tide = vec![
            TidePoint {
                beat: 0.0,
                value: 0.22,
                snap: false,
            },
            TidePoint {
                beat: intro_end,
                value: 0.16,
                snap: false,
            },
            TidePoint {
                beat: build_end,
                value: 0.86,
                snap: true,
            },
            TidePoint {
                beat: thresh_mid,
                value: 0.94,
                snap: false,
            },
            TidePoint {
                beat: climax_start,
                value: 0.14,
                snap: true,
            },
            TidePoint {
                beat: outro_start,
                value: 0.72,
                snap: false,
            },
            TidePoint {
                beat: total_beats,
                value: 0.90,
                snap: false,
            },
        ];
    } else if project.tide.is_empty() {
        project.tide = vec![
            TidePoint {
                beat: 0.0,
                value: 0.24,
                snap: false,
            },
            TidePoint {
                beat: build_end,
                value: 0.76,
                snap: false,
            },
            TidePoint {
                beat: climax_start,
                value: 0.18,
                snap: false,
            },
            TidePoint {
                beat: total_beats,
                value: 0.82,
                snap: false,
            },
        ];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Sound;
    use std::f32::consts::TAU;

    #[test]
    fn detects_a_short_voiced_phrase_in_ten_seconds_of_quiet() {
        let rate = SAMPLE_RATE as usize;
        let mut frames = vec![[0.0; 2]; 10 * rate];
        assert!(analyse_audio(&frames, 120.0).onsets.is_empty());
        for (i, frame) in frames[4 * rate..4 * rate + rate / 5].iter_mut().enumerate() {
            *frame = [(TAU * 140.0 * i as f32 / rate as f32).sin() * 0.3; 2];
        }
        let analysis = analyse_audio(&frames, 120.0);
        assert!(analysis.onsets.iter().any(|onset| {
            (7.95..8.4).contains(&onset.beat)
                && onset
                    .pitch_hz
                    .is_some_and(|hz| (130.0..150.0).contains(&hz))
        }));
        assert_eq!(analysis.pauses.len(), 2);
    }

    #[test]
    fn a_six_second_recording_is_one_beat_at_ten_bpm() {
        let frames = vec![[0.0; 2]; 6 * SAMPLE_RATE as usize];
        assert_eq!(analyse_audio(&frames, 10.0).total_beats, 1.0);
    }

    #[test]
    fn natural_c_keys_use_middle_c() {
        assert_eq!(project_root_midi("C major"), 60);
        assert_eq!(project_root_midi("C minor"), 60);
    }

    #[test]
    fn audio_analysis_detects_speech_onsets_pitch_and_osho_pauses() {
        // Synthesize 4 seconds of speech-like voiced syllables (140 Hz) with a 1.0 s pause in the middle.
        let total = 4 * SAMPLE_RATE as usize;
        let mut frames = vec![[0.0f32; 2]; total];
        let intervals = [
            (0.10_f32, 0.35_f32, 135.0_f32),
            (0.50, 0.78, 152.0),
            (0.92, 1.20, 128.0),
            // 1.20..2.30 -> 1.1 s Osho pause!
            (2.30, 2.65, 145.0),
            (2.85, 3.20, 160.0),
        ];
        for (i, frame) in frames.iter_mut().enumerate() {
            let t = i as f32 / SAMPLE_RATE as f32;
            for &(s, e, hz) in &intervals {
                if t >= s && t <= e {
                    let env = ((t - s) / 0.03).min(1.0) * ((e - t) / 0.04).min(1.0);
                    let sig =
                        ((TAU * hz * t).sin() + 0.4 * (TAU * 2.0 * hz * t).sin()) * 0.45 * env;
                    frame[0] += sig;
                    frame[1] += sig;
                }
            }
        }
        let analysis = analyse_audio(&frames, 120.0);
        assert!(
            analysis.onsets.len() >= 4,
            "expected >=4 speech onsets, got {}",
            analysis.onsets.len()
        );
        assert!(
            analysis.pauses.iter().any(|p| p.duration_s >= 0.8),
            "expected Osho pause >=0.8s, got {:?}",
            analysis.pauses
        );
        assert!(
            analysis
                .onsets
                .iter()
                .any(|o| o.pitch_hz.is_some_and(|hz| (115.0..=180.0).contains(&hz))),
            "expected voiced pitch estimate around 140 Hz, got {:?}",
            analysis.onsets
        );
    }

    #[test]
    fn profiles_neural_drone_and_organic_underlayers_produce_valid_projects() {
        let mut project = Project {
            tempo_bpm: 120.0,
            key: "D minor".into(),
            ..Default::default()
        };
        project.sounds.insert(
            "guru_talk".into(),
            Sound {
                file: "sounds/guru.wav".into(),
                ..Default::default()
            },
        );
        for profile in SpeechProfile::ALL {
            let a = from_profile(profile, 8, 4.0);
            assert!(!a.onsets.is_empty());
            assert!(!a.pauses.is_empty());
            apply_pauses_to_tide(&mut project, &a, true);
            let target = match profile {
                SpeechProfile::Osho => CadenceTarget::Kala,
                SpeechProfile::Sadhguru => CadenceTarget::Guitar,
                SpeechProfile::Maharishi => CadenceTarget::Bansuri,
            };
            add_cadence_track(&mut project, &a, target, profile.key());
        }
        add_voice_neural_drone(&mut project, "guru_talk").unwrap();
        add_organic_underlayer(&mut project, UnderlayerStyle::LivingBed);
        add_organic_underlayer(&mut project, UnderlayerStyle::GhostKala);
        project
            .validate()
            .expect("generated cadence/underlayer project must be valid");
        assert!(project.tide.len() >= 4);
        assert_eq!(project.order.len(), 6);

        // Deliberately quiet tracks (-60 dB and -96 dB) must stay quiet under apply_whole_song_arc,
        // and extreme supported time signatures (1/64, 1/128) must produce strictly ascending valid automation!
        project.tracks.get_mut(&project.order[0]).unwrap().gain_db = -60.0;
        project.tracks.get_mut(&project.order[1]).unwrap().gain_db = -96.0;
        for denom in [4, 64, 128] {
            project.time_signature = [1, denom];
            apply_whole_song_arc(&mut project, true);
            project
                .validate()
                .expect("whole_song_arc project must validate at every supported meter");
            for (_, val) in &project.tracks[&project.order[0]].automation["gain_db"] {
                if let Setting::Number(db) = *val {
                    assert!(
                        (-80.0..=-56.0).contains(&db),
                        "quiet -60 dB track jumped to {db} dB!"
                    );
                }
            }
            for (_, val) in &project.tracks[&project.order[1]].automation["gain_db"] {
                if let Setting::Number(db) = *val {
                    assert!(
                        (db - -96.0).abs() < 1e-9,
                        "minimum -96 dB fader moved to {db} dB!"
                    );
                }
            }
        }
    }
}
