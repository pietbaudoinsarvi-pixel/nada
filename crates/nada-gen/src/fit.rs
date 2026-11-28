use crate::analysis::{active_range, peak};
use crate::{Audio, Result, SAMPLE_RATE};
use timestretch::{Parameters, PitchRatio, RatioConstraint, SessionConfig, TempoRate, render};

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
    let tempo = TempoRate::new(tempo_rate).map_err(|_| "Tempo rate must be between 1/32 and 4")?;
    let pitch = PitchRatio::from_semitones(semitones)
        .map_err(|_| "Pitch shift must be between -24 and 24 semitones")?;
    if tempo == TempoRate::UNITY && pitch == PitchRatio::UNITY {
        return Ok(audio.clone());
    }
    let parameters = Parameters {
        tempo,
        pitch,
        constraint: RatioConstraint::PreserveDuration,
    };
    parameters
        .validate()
        .map_err(|_| "Combined tempo and pitch change is outside the supported range")?;
    let expected = (audio.frames.len() as f64 / tempo_rate).round().max(1.0) as usize;
    if expected > (u32::MAX as usize - 68) / 8 {
        return Err("Stretched audio is too long for a standard float WAV file".into());
    }
    let result = render(
        audio.frames.as_flattened(),
        SessionConfig {
            source_sample_rate: SAMPLE_RATE,
            output_sample_rate: SAMPLE_RATE,
            parameters,
            ..SessionConfig::default()
        },
    )?;
    let (rendered, _) = result.samples.as_chunks::<2>();
    let mut frames = rendered[..expected.min(rendered.len())].to_vec();
    // The renderer computes duration in f32. Absorb frame rounding at the tail.
    if frames.len().abs_diff(expected) > 32 {
        return Err(format!(
            "Stretch returned {} frames, expected {expected}",
            frames.len()
        )
        .into());
    }
    frames.resize(expected, frames.last().copied().unwrap_or_default());
    Audio::from_stereo(frames)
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
