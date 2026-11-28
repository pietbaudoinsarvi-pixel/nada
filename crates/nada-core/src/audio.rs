//! File I/O and sample-rate conversion belong to project preparation.
use std::{collections::BTreeMap, path::Path, sync::Arc};

use hound::{SampleFormat, WavReader};
use rubato::{
    WindowFunction,
    interpolation::get_nearest_times_2,
    sinc_interpolator::{SincInterpolator, make_interpolator},
};

use crate::{Project, SAMPLE_RATE};

pub(crate) type Frame = [f32; 2];

/// Immutable stereo audio shared by transport instances for the same project.
#[derive(Clone)]
pub struct Assets {
    pub(crate) samples: Arc<Vec<Vec<Frame>>>,
    // Bind numeric sample indices to the exact names and files used at preparation.
    files: Arc<BTreeMap<String, String>>,
}

impl Assets {
    pub fn load(project: &Project, dir: &Path) -> Result<Self, String> {
        let root = dir
            .canonicalize()
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut samples = Vec::new();
        let mut files = BTreeMap::new();
        let mut errors = Vec::new();
        for (name, sound) in &project.sounds {
            match read_sound(&root, &sound.file) {
                Ok(audio) => {
                    samples.push(audio);
                    files.insert(name.clone(), sound.file.clone());
                }
                Err(e) => errors.push(format!("sounds.{name}.file: {e}")),
            }
        }
        if !errors.is_empty() {
            return Err(errors.join("\n"));
        }
        Ok(Self {
            samples: Arc::new(samples),
            files: Arc::new(files),
        })
    }

    pub(crate) fn matches(&self, project: &Project) -> bool {
        self.files.len() == project.sounds.len()
            && project
                .sounds
                .iter()
                .all(|(name, sound)| self.files.get(name) == Some(&sound.file))
    }
}

fn read_sound(root: &Path, file: &str) -> Result<Vec<Frame>, String> {
    let path = Path::new(file);
    if path.is_absolute()
        || path.components().any(|c| {
            matches!(
                c,
                std::path::Component::ParentDir | std::path::Component::Prefix(_)
            )
        })
    {
        return Err(format!("{file:?} must be relative to the project folder"));
    }
    let path = root
        .join(path)
        .canonicalize()
        .map_err(|e| format!("{file:?}: {e}"))?;
    if !path.starts_with(root) {
        return Err(format!("{file:?} resolves outside the project folder"));
    }
    if !path.is_file() {
        return Err(format!("{file:?}: expected a regular WAV file"));
    }
    let mut reader = WavReader::open(&path).map_err(|e| format!("{file:?}: expected WAV: {e}"))?;
    let spec = reader.spec();
    if !(1..=2).contains(&spec.channels) || spec.sample_rate == 0 {
        return Err(format!(
            "{file:?}: expected mono or stereo audio with a positive sample rate"
        ));
    }
    let audio = match (spec.sample_format, spec.bits_per_sample) {
        (SampleFormat::Float, 32) => frames(reader.samples::<f32>(), spec.channels),
        (SampleFormat::Int, 8 | 16 | 24 | 32) => {
            let scale = 2.0f32.powi(1 - i32::from(spec.bits_per_sample));
            frames(
                reader.samples::<i32>().map(|s| s.map(|v| v as f32 * scale)),
                spec.channels,
            )
        }
        _ => return Err(format!("{file:?}: expected PCM 8/16/24/32 or float32 WAV")),
    }
    .map_err(|e| format!("{file:?}: {e}"))?;
    if audio.is_empty() {
        return Err(format!("{file:?}: WAV must contain at least one frame"));
    }
    if spec.sample_rate == SAMPLE_RATE {
        Ok(audio)
    } else {
        resample(&audio, spec.sample_rate)
    }
}

fn frames(
    mut samples: impl Iterator<Item = Result<f32, hound::Error>>,
    channels: u16,
) -> Result<Vec<Frame>, String> {
    let mut audio = Vec::new();
    while let Some(s) = samples.next() {
        let l = s.map_err(|e| e.to_string())?;
        let r = if channels == 2 {
            samples
                .next()
                .ok_or("incomplete stereo frame")?
                .map_err(|e| e.to_string())?
        } else {
            l
        };
        if !l.is_finite() || !r.is_finite() {
            return Err("samples must be finite".into());
        }
        audio.push([l, r]);
    }
    Ok(audio)
}

fn resample(audio: &[Frame], rate: u32) -> Result<Vec<Frame>, String> {
    let ratio = f64::from(SAMPLE_RATE) / f64::from(rate);
    let length = (audio.len() as f64 * ratio).round().max(1.) as usize;
    // A file has a known time origin. Read each output frame directly at its
    // source position with Rubato's band-limited, ratio-aware sinc interpolator.
    let sinc = make_interpolator::<f32>(128, ratio, None, 128, WindowFunction::BlackmanHarris2);
    let pad = sinc.nbr_points();
    let phases = sinc.nbr_sincs() as f64;
    let channels: [Vec<f32>; 2] = std::array::from_fn(|ch| {
        let mut wave = vec![0.0; audio.len() + 2 * pad];
        for (dest, frame) in wave[pad..].iter_mut().zip(audio) {
            *dest = frame[ch];
        }
        wave
    });
    let mut converted = Vec::new();
    converted
        .try_reserve_exact(length)
        .map_err(|e| e.to_string())?;
    // Rubato addresses the left edge of its FIR window. Translate the
    // desired sample center to that origin, including the subphase offset.
    let origin = (pad - sinc.nbr_points() / 2) as f64 + 1.0 - 1.0 / phases;
    for n in 0..length {
        let t = origin + n as f64 / ratio;
        let mut pair = [(0, 0); 2];
        get_nearest_times_2(t, sinc.nbr_sincs() as isize, &mut pair);
        let fraction = (t * phases).fract() as f32;
        converted.push(std::array::from_fn(|ch| {
            let [a, b] = pair.map(|(index, phase)| {
                sinc.get_sinc_interpolated(&channels[ch], index as usize, phase as usize)
            });
            a + (b - a) * fraction
        }));
    }
    Ok(converted)
}
