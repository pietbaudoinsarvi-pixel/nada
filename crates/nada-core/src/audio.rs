//! File I/O and sample-rate conversion belong to project preparation.
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, Mutex},
};

use hound::{SampleFormat, WavReader};
use rubato::{
    WindowFunction,
    interpolation::get_nearest_times_2,
    sinc_interpolator::{SincInterpolator, make_interpolator},
};

use crate::{
    Project, SAMPLE_RATE,
    devices::{SamplerWave, Sinc},
};

pub type Frame = [f32; 2];

/// Output duration multiplier at neutral pitch. The fallback is a tape-speed change.
pub type Fit = fn(&[Frame], f64, f64) -> Result<Vec<Frame>, String>;
type FitKey = (usize, usize, u64, u64);
type FitCache = Arc<Mutex<BTreeMap<FitKey, Arc<[Frame]>>>>;

fn tape_fit(input: &[Frame], stretch: f64, semitones: f64) -> Result<Vec<Frame>, String> {
    let step = 2f64.powf(semitones / 12.) / stretch;
    let len = (input.len() as f64 / step).ceil() as usize;
    let mut out = Vec::new();
    out.try_reserve_exact(len).map_err(|e| e.to_string())?;
    for n in 0..len {
        let pos = n as f64 * step;
        let i = (pos as usize).min(input.len() - 1);
        let j = (i + 1).min(input.len() - 1);
        out.push(std::array::from_fn(|c| {
            input[i][c] + (input[j][c] - input[i][c]) * pos.fract() as f32
        }));
    }
    Ok(out)
}

type SamplerCache = Arc<Mutex<BTreeMap<usize, Arc<SamplerWave>>>>;

/// Immutable stereo audio shared by transport instances for the same project.
#[derive(Clone)]
pub struct Assets {
    pub(crate) samples: Arc<Vec<Arc<[Frame]>>>,
    pub(crate) fit: Fit,
    fitted: FitCache,
    waves: Arc<Vec<Waveform>>,
    samplers: SamplerCache,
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
                    samples.push(Arc::<[Frame]>::from(audio));
                    files.insert(name.clone(), sound.file.clone());
                }
                Err(e) => errors.push(format!("sounds.{name}.file: {e}")),
            }
        }
        for (track, t) in &project.tracks {
            for (i, clip) in t.clips.iter().enumerate() {
                if let crate::project::Clip::Audio(c) = clip
                    && let Some(id) = files.keys().position(|name| name == &c.sound)
                    && (c.offset_s * f64::from(SAMPLE_RATE)).round() as usize >= samples[id].len()
                {
                    errors.push(format!("tracks.{track}.clips[{i}].offset_s: start inside sound {:?} ({} frames at 48000 Hz)",c.sound,samples[id].len()));
                }
            }
        }
        if !errors.is_empty() {
            return Err(errors.join("\n"));
        }
        Ok(Self {
            waves: Arc::new(samples.iter().cloned().map(Waveform::new).collect()),
            samples: Arc::new(samples),
            fit: tape_fit,
            fitted: Default::default(),
            samplers: Default::default(),
            files: Arc::new(files),
        })
    }

    pub(crate) fn sampler(&self, id: usize) -> (Arc<SamplerWave>, &'static Sinc) {
        let mut cache = self.samplers.lock().expect("sampler cache poisoned");
        let wave = cache
            .entry(id)
            .or_insert_with(|| Arc::new(SamplerWave::new(self.samples[id].clone())));
        (wave.clone(), Sinc::prepared())
    }

    /// Install a fitter on the preparation thread. A new algorithm starts a fresh cache.
    pub fn with_fitter(mut self, fit: Fit) -> Self {
        self.fit = fit;
        self.fitted = Default::default();
        self
    }
    pub fn waveform(&self, name: &str) -> Option<&Waveform> {
        self.files
            .keys()
            .position(|k| k == name)
            .map(|i| &self.waves[i])
    }
    pub(crate) fn region(
        &self,
        id: usize,
        offset: usize,
        stretch: f64,
        pitch: f64,
    ) -> Result<(Arc<[Frame]>, usize), String> {
        let raw = &self.samples[id];
        if offset >= raw.len() {
            return Err("offset_s must start inside the sound".into());
        }
        if stretch == 1. && pitch == 0. {
            return Ok((raw.clone(), offset));
        }
        let key = (id, offset, stretch.to_bits(), pitch.to_bits());
        let mut cache = self.fitted.lock().map_err(|_| "clip cache unavailable")?;
        if let Some(wave) = cache.get(&key) {
            return Ok((wave.clone(), 0));
        }
        let frames = (self.fit)(&raw[offset..], stretch, pitch)?;
        if frames.is_empty() || frames.iter().flatten().any(|x| !x.is_finite()) {
            return Err("fitter returned empty or non-finite audio".into());
        }
        let wave: Arc<[Frame]> = frames.into();
        // A knob drag can visit hundreds of pitches. Keep active regions, and
        // release unused preview buffers when the warm cache reaches 64 MiB.
        const WARM_FRAMES: usize = 64 * 1024 * 1024 / size_of::<Frame>();
        if cache
            .values()
            .map(|w| w.len())
            .sum::<usize>()
            .saturating_add(wave.len())
            > WARM_FRAMES
        {
            cache.retain(|_, w| Arc::strong_count(w) > 1);
        }
        cache.insert(key, wave.clone());
        Ok((wave, 0))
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

/// Exact stereo extrema. Upper levels combine adjacent 64-frame blocks.
pub struct Waveform {
    samples: Arc<[Frame]>,
    levels: Vec<Vec<Peaks>>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Peaks {
    pub min: Frame,
    pub max: Frame,
}
impl Peaks {
    fn single(f: Frame) -> Self {
        Self { min: f, max: f }
    }
    fn union(self, b: Self) -> Self {
        Self {
            min: std::array::from_fn(|i| self.min[i].min(b.min[i])),
            max: std::array::from_fn(|i| self.max[i].max(b.max[i])),
        }
    }
}
impl Waveform {
    fn new(samples: Arc<[Frame]>) -> Self {
        let mut level: Vec<_> = samples
            .as_chunks::<64>()
            .0
            .iter()
            .map(|c| {
                c.iter()
                    .copied()
                    .map(Peaks::single)
                    .reduce(Peaks::union)
                    .unwrap()
            })
            .collect();
        let mut levels = Vec::new();
        while !level.is_empty() {
            let next = level
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| p[0].union(p[1]))
                .collect();
            levels.push(level);
            level = next;
        }
        Self { samples, levels }
    }
    pub fn frames(&self) -> usize {
        self.samples.len()
    }
    pub fn peaks(&self, range: std::ops::Range<usize>) -> Option<Peaks> {
        let end = range.end.min(self.frames());
        let mut i = range.start;
        if i >= end {
            return None;
        }
        let mut result = Peaks::single(self.samples[i]);
        while i < end {
            if i.is_multiple_of(64) && end - i >= 64 {
                let level = ((end - i) / 64).ilog2().min((i / 64).trailing_zeros()) as usize;
                result = result.union(self.levels[level][(i / 64) >> level]);
                i += 64 << level;
            } else {
                result = result.union(Peaks::single(self.samples[i]));
                i += 1;
            }
        }
        Some(result)
    }
}
