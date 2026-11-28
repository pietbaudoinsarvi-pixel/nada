use crate::analysis::{active_range, peak};
use crate::{Analysis, Audio, Key, Result, SAMPLE_RATE};

const FADE: usize = SAMPLE_RATE as usize * 3 / 1000;

/// Trims quiet edges and leaves 3 ms of fade material on either side.
pub fn trim(audio: &Audio) -> Audio {
    let active = active_range(audio.frames(), peak(audio.frames()));
    if active.is_empty() {
        return Audio {
            frames: vec![[0.0; 2]],
        };
    }
    let start = active.start.saturating_sub(FADE);
    let end = (active.end + FADE).min(audio.frames.len());
    let mut frames = audio.frames[start..end].to_vec();
    fade_edge(&mut frames, true, active.start - start);
    fade_edge(&mut frames, false, end - active.end);
    Audio { frames }
}

pub(crate) fn fade_edge(frames: &mut [[f32; 2]], start: bool, length: usize) {
    let length = frames.len().min(length);
    for i in 0..length {
        let gain = i as f32 / length as f32;
        let index = if start { i } else { frames.len() - 1 - i };
        frames[index][0] *= gain;
        frames[index][1] *= gain;
    }
}

/// Tempo rate is target BPM divided by source BPM. Semitones may be fractional.
pub fn stretch_and_shift(audio: &Audio, tempo_rate: f64, semitones: f64) -> Result<Audio> {
    if !tempo_rate.is_finite() || tempo_rate <= 0.0 || !semitones.is_finite() {
        return Err("Tempo rate must be positive and pitch shift must be finite".into());
    }
    let frames = nada_fit::fit(audio.frames(), SAMPLE_RATE, 1.0 / tempo_rate, semitones)?;
    Audio::from_stereo(frames)
}

/// Parses a musical key/mode such as `"D Dorian"`, `"C major"`, or `"Bb minor"`
/// into `(tonic_pitch_class, scale_intervals)`.
///
/// Returns `None` for `"free"`, `"microtonal"`, or unrecognized strings so experimental
/// pitch material is preserved untouched.
pub fn parse_scale(scale: &str) -> Option<(u8, &'static [u8])> {
    let text = scale
        .trim()
        .replace('♭', "b")
        .replace('♯', "#")
        .to_ascii_lowercase();
    if text.is_empty() || matches!(text.as_str(), "free" | "none" | "microtonal" | "chromatic") {
        return None;
    }
    let mut chars = text.chars();
    let note = match chars.next()? {
        'c' => 0_u8,
        'd' => 2,
        'e' => 4,
        'f' => 5,
        'g' => 7,
        'a' => 9,
        'b' => 11,
        _ => return None,
    };
    let rest = chars.as_str();
    let (tonic, mode) = match rest.as_bytes().first() {
        Some(b'#') => ((note + 1) % 12, &rest[1..]),
        Some(b'b') => ((note + 11) % 12, &rest[1..]),
        _ => (note, rest),
    };
    let intervals: &'static [u8] = match mode.trim() {
        "" | "maj" | "major" | "ionian" => &[0, 2, 4, 5, 7, 9, 11],
        "m" | "min" | "minor" | "aeolian" => &[0, 2, 3, 5, 7, 8, 10],
        "dorian" => &[0, 2, 3, 5, 7, 9, 10],
        "phrygian" => &[0, 1, 3, 5, 7, 8, 10],
        "lydian" => &[0, 2, 4, 6, 7, 9, 11],
        "mixolydian" => &[0, 2, 4, 5, 7, 9, 10],
        "locrian" => &[0, 1, 3, 5, 6, 8, 10],
        _ => return None,
    };
    Some((tonic, intervals))
}

/// Computes the single-pass pitch shift (in semitones) required to snap an analysed sound into
/// `target_scale`, combining cent fine-tuning and nearest-scale-degree snapping into one shift.
///
/// Returns `0.0` when `target_scale` is free/unrecognized or when the required shift is under 5 cents.
pub fn scale_shift_semitones(analysis: &Analysis, target_scale: &str) -> f64 {
    let Some((tonic, intervals)) = parse_scale(target_scale) else {
        return 0.0;
    };
    if let Some(root) = analysis.root_note {
        let relative = i16::from(root.midi) - i16::from(tonic);
        let cents_offset = root.cents_from_midi / 100.0;
        // Evaluate nearby semitone offsets and pick the in-scale target closest to the true pitch.
        let best_shift = (-6_i16..=6_i16)
            .filter(|&step| {
                let pc = (relative + step).rem_euclid(12) as u8;
                intervals.contains(&pc)
            })
            .map(|step| f64::from(step) - cents_offset)
            .min_by(|a, b| a.abs().total_cmp(&b.abs()))
            .unwrap_or(0.0);
        return if best_shift.abs() < 0.05 {
            0.0
        } else {
            best_shift
        };
    }
    if let (Ok(target), Some(detected)) = (target_scale.parse::<Key>(), analysis.keys.first())
        && target.is_minor() == detected.key.is_minor()
        && detected.score >= 0.6
    {
        let distance = i16::from(target.tonic()) - i16::from(detected.key.tonic());
        let shift = f64::from((distance + 6).rem_euclid(12) - 6);
        return if shift.abs() < 0.05 { 0.0 } else { shift };
    }
    0.0
}

/// Cuts bars from the first audible beat, using the preceding audio to crossfade the seam.
pub fn cut_loop(audio: &Audio, bpm: f64, bars: u32, beats_per_bar: u32) -> Result<Audio> {
    if !bpm.is_finite() || bpm <= 0.0 || bars == 0 || beats_per_bar == 0 {
        return Err("Loop requires positive BPM, bars and beats per bar".into());
    }
    let source = audio.frames();
    let active = active_range(source, peak(source));
    let length =
        (f64::from(bars) * f64::from(beats_per_bar) * 60.0 / bpm * f64::from(SAMPLE_RATE)).round();
    if active.is_empty() {
        return Err("Take contains no audible audio".into());
    }
    let fade = FADE.min(length as usize / 2);
    let mut start = active.start.saturating_sub(fade);
    if length < 2.0 || length > (source.len() - start) as f64 {
        return Err("Take is too short to cut that many bars at the supplied tempo".into());
    }
    let length = length as usize;
    let bar = (f64::from(beats_per_bar) * 60.0 / bpm * f64::from(SAMPLE_RATE)).round() as usize;
    let next_bar = active.start.saturating_add(bar).saturating_sub(fade);
    // With no pre-roll, a later bar gives us room to preserve the downbeat.
    if seam_step(source[start], source[start + length - 1]) > 0.02
        && start < fade
        && next_bar >= fade
        && next_bar <= source.len() - length
    {
        start = next_bar;
    }
    let end = start + length;
    let mut frames = source[start..end].to_vec();
    if seam_step(source[start], source[end - 1]) <= 0.02 {
        return Ok(Audio { frames });
    }
    if start >= fade {
        let tail = &mut frames[length - fade..];
        crossfade(tail, &source[start - fade..start], true);
    } else if end + fade <= source.len() && seam_step(source[end - 1], source[end]) < 0.02 {
        crossfade(&mut frames[..fade], &source[end..end + fade], false);
    } else {
        fade_edge(&mut frames, true, fade);
        fade_edge(&mut frames, false, fade);
    }
    Ok(Audio { frames })
}

fn seam_step(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).abs().max((a[1] - b[1]).abs())
}

fn crossfade(target: &mut [[f32; 2]], reference: &[[f32; 2]], fade_in: bool) {
    let length = target.len();
    for (i, (frame, other)) in target.iter_mut().zip(reference).enumerate() {
        let phase = std::f32::consts::PI * i as f32 / (length - 1).max(1) as f32;
        let mix = 0.5 - 0.5 * phase.cos();
        let weight = if fade_in { mix } else { 1.0 - mix };
        for channel in 0..2 {
            frame[channel] = frame[channel] * (1.0 - weight) + other[channel] * weight;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RootNote, SoundKind};

    fn tone_analysis(midi: u8, cents: f64) -> Analysis {
        Analysis {
            seconds: 1.0,
            peak: 0.5,
            rms_dbfs: Some(-9.0),
            loudness_lufs: Some(-12.0),
            leading_silence_seconds: 0.0,
            trailing_silence_seconds: 0.0,
            kind: SoundKind::SustainedTone,
            tempo: vec![],
            keys: vec![],
            root_note: Some(RootNote {
                midi,
                hz: 440.0 * 2.0_f64.powf((f64::from(midi) + cents / 100.0 - 69.0) / 12.0),
                cents_from_midi: cents,
            }),
        }
    }

    #[test]
    fn parse_scale_supports_modes_and_returns_none_for_free() {
        assert_eq!(
            parse_scale("D Dorian"),
            Some((2, &[0, 2, 3, 5, 7, 9, 10][..]))
        );
        assert_eq!(
            parse_scale("Bb minor"),
            Some((10, &[0, 2, 3, 5, 7, 8, 10][..]))
        );
        assert_eq!(
            parse_scale("F♯ Lydian"),
            Some((6, &[0, 2, 4, 6, 7, 9, 11][..]))
        );
        assert_eq!(parse_scale("free"), None);
        assert_eq!(parse_scale("microtonal"), None);
        assert_eq!(parse_scale("chromatic"), None);
    }

    #[test]
    fn scale_shift_combines_cents_and_scale_snap_in_one_value() {
        // C#4 (MIDI 61) + 20 cents in C major (C=60, D=62): closest in-scale note is D4 (+0.80 semitones)
        let analysis = tone_analysis(61, 20.0);
        let shift = scale_shift_semitones(&analysis, "C major");
        assert!((shift - 0.80).abs() < 1e-6, "got {shift}");

        // C#4 (MIDI 61) - 20 cents in C major: closest in-scale note is C4 (-0.80 semitones)
        let analysis = tone_analysis(61, -20.0);
        let shift = scale_shift_semitones(&analysis, "C major");
        assert!((shift - (-0.80)).abs() < 1e-6, "got {shift}");

        // D4 (MIDI 62) + 25 cents in D Dorian: already on D, just -0.25 semitones
        let analysis = tone_analysis(62, 25.0);
        let shift = scale_shift_semitones(&analysis, "D Dorian");
        assert!((shift - (-0.25)).abs() < 1e-6, "got {shift}");

        // Free / microtonal leaves natural pitch untouched
        assert_eq!(scale_shift_semitones(&analysis, "free"), 0.0);
        assert_eq!(scale_shift_semitones(&analysis, "microtonal"), 0.0);
    }
}
