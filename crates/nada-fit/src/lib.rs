//! Offline, pitch-independent fitting of stereo regions.
use timestretch::{Parameters, PitchRatio, RatioConstraint, SessionConfig, TempoRate, render};

/// Apply an output duration multiplier and a pitch shift in semitones.
pub fn fit(
    input: &[[f32; 2]],
    sample_rate: u32,
    stretch: f64,
    semitones: f64,
) -> Result<Vec<[f32; 2]>, String> {
    if input.is_empty() {
        return Err("Fitting requires audio".into());
    }
    if !(1. / 999. ..=999.).contains(&stretch) || !(-48. ..=48.).contains(&semitones) {
        return Err(
            "Fitting supports duration ratios from 1/999 to 999 and pitch shifts of ±48 semitones"
                .into(),
        );
    }
    if stretch == 1. && semitones == 0. {
        return Ok(input.to_vec());
    }
    let expected = (input.len() as f64 * stretch).round().max(1.) as usize;
    if expected > (u32::MAX as usize - 68) / 8 {
        return Err("Stretched audio is too long for a standard stereo float WAV".into());
    }
    let parameters = |stretch: f64, semitones| {
        let params = Parameters {
            tempo: TempoRate::new(1. / stretch)?,
            pitch: PitchRatio::from_semitones(semitones)?,
            constraint: RatioConstraint::PreserveDuration,
        };
        params.validate()?;
        Ok::<_, timestretch::SessionError>(params)
    };
    if let Ok(params) = parameters(stretch, semitones) {
        return render_fit(input, sample_rate, params, expected);
    }

    // The project supports a wider range than one DSP pass. Split extreme
    // changes into equal steps of at most an octave and a factor of two.
    let passes = stretch
        .log2()
        .abs()
        .max(semitones.abs() / 12.)
        .ceil()
        .max(2.) as i32;
    let step = stretch.powf(1. / f64::from(passes));
    let params = parameters(step, semitones / f64::from(passes)).map_err(|e| e.to_string())?;
    let mut frames = Vec::new();
    for pass in 1..=passes {
        let length = if pass == passes {
            expected
        } else {
            (input.len() as f64 * step.powi(pass)).round().max(1.) as usize
        };
        let source = if pass == 1 { input } else { &frames };
        frames = render_fit(source, sample_rate, params, length)?;
    }
    Ok(frames)
}

fn render_fit(
    input: &[[f32; 2]],
    sample_rate: u32,
    parameters: Parameters,
    expected: usize,
) -> Result<Vec<[f32; 2]>, String> {
    let result = render(
        input.as_flattened(),
        SessionConfig {
            source_sample_rate: sample_rate,
            output_sample_rate: sample_rate,
            parameters,
            ..SessionConfig::default()
        },
    )
    .map_err(|e| e.to_string())?;
    let (rendered, _) = result.samples.as_chunks::<2>();
    let mut frames = rendered[..expected.min(rendered.len())].to_vec();
    // Absorb renderer precision and intermediate frame rounding at the tail.
    if frames.len().abs_diff(expected) > 32 {
        return Err(format!(
            "Stretch returned {} frames, expected {expected}",
            frames.len()
        ));
    }
    frames.resize(expected, frames.last().copied().unwrap_or_default());
    Ok(frames)
}
