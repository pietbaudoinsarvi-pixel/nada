//! File I/O and sample-rate conversion belong to project preparation.
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::SystemTime,
};

use hound::{SampleFormat, WavReader};
use rubato::{
    WindowFunction,
    interpolation::get_nearest_times_2,
    sinc_interpolator::{SincInterpolator, make_interpolator},
};

use crate::{
    Project, SAMPLE_RATE,
    devices::{
        SamplerWave, Sinc,
        chimera::{ARCHETYPE_PREFIX, Archetype, DEFAULT_CORNERS, TimbreDna},
        neural_amp::{NamModel, find_rig, load_rig},
    },
    project::Device,
};

pub type Frame = [f32; 2];

/// Cache key: `(sound_id, offset, slice_len, stretch_bits, pitch_bits)`.
type FitKey = (usize, usize, usize, u64, u64);
type FitCache = Arc<Mutex<BTreeMap<FitKey, Arc<[Frame]>>>>;
type SamplerCache = Arc<Mutex<BTreeMap<usize, Arc<SamplerWave>>>>;
/// Chimera analyses keyed by the decoded audio they came from and its root note.
type DnaCache = Arc<Mutex<Vec<(Arc<[Frame]>, Option<u8>, Arc<TimbreDna>)>>>;
type RigCache = Arc<Mutex<BTreeMap<String, Arc<NamModel>>>>;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct FileStamp {
    path: PathBuf,
    mtime: Option<SystemTime>,
    len: u64,
}

#[derive(Clone)]
struct DecodedEntry {
    stamp: FileStamp,
    samples: Arc<[Frame]>,
    waveform: Arc<Waveform>,
}

/// Immutable stereo audio shared by transport instances for the same project.
#[derive(Clone)]
pub struct Assets {
    pub(crate) samples: Arc<Vec<Arc<[Frame]>>>,
    fitted: FitCache,
    waves: Arc<Vec<Arc<Waveform>>>,
    samplers: SamplerCache,
    // Bind numeric sample indices to the exact names and files used at preparation.
    files: Arc<BTreeMap<String, String>>,
    unavailable: Arc<BTreeMap<String, String>>,
    decoded: Arc<BTreeMap<PathBuf, DecodedEntry>>,
    dnas: DnaCache,
    rigs: RigCache,
    dir: PathBuf,
    lenient: bool,
}

impl Assets {
    pub fn load(project: &Project, dir: &Path) -> Result<Self, String> {
        Self::load_media_reusing(project, dir, false, None)
    }

    /// Bind a newly recorded, engine-rate sound before it has a project file on disk.
    pub fn from_recording(name: &str, file: &str, frames: Arc<[Frame]>) -> Result<Self, String> {
        if frames.is_empty() {
            return Err("recording has no frames".into());
        }
        if frames.iter().flatten().any(|sample| !sample.is_finite()) {
            return Err("recording samples must be finite".into());
        }
        let mut assets = Self::load(&Project::default(), Path::new("."))?;
        assets.waves = Arc::new(vec![Arc::new(Waveform::new(frames.clone()))]);
        assets.samples = Arc::new(vec![frames]);
        assets.files = Arc::new(BTreeMap::from([(name.into(), file.into())]));
        Ok(assets)
    }

    pub(crate) fn load_media(
        project: &Project,
        dir: &Path,
        show_unavailable: bool,
    ) -> Result<Self, String> {
        Self::load_media_reusing(project, dir, show_unavailable, None)
    }

    /// Load media for `project`, reusing already-decoded WAVs from `previous` whenever
    /// their canonical path, modification time, and byte length match.
    pub(crate) fn load_media_reusing(
        project: &Project,
        dir: &Path,
        show_unavailable: bool,
        previous: Option<&Self>,
    ) -> Result<Self, String> {
        let root = dir
            .canonicalize()
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut samples = Vec::new();
        let mut waves = Vec::new();
        let mut files = BTreeMap::new();
        let mut unavailable = BTreeMap::new();
        let mut decoded = BTreeMap::new();
        let mut errors = Vec::new();
        let mut reused_samplers: BTreeMap<usize, Arc<SamplerWave>> = BTreeMap::new();

        for (new_idx, (name, sound)) in project.sounds.iter().enumerate() {
            match load_or_reuse(&root, sound, previous) {
                Ok((entry, was_reused)) => {
                    if was_reused
                        && let Some(prev) = previous
                        && let Some(old_idx) = prev.files.keys().position(|k| k == name)
                        && prev.files.get(name) == Some(&sound.file)
                        && Arc::ptr_eq(&prev.samples[old_idx], &entry.samples)
                        && let Ok(guard) = prev.samplers.lock()
                        && let Some(sw) = guard.get(&old_idx)
                    {
                        reused_samplers.insert(new_idx, sw.clone());
                    }
                    samples.push(entry.samples.clone());
                    waves.push(entry.waveform.clone());
                    decoded.insert(entry.stamp.path.clone(), entry);
                    files.insert(name.clone(), sound.file.clone());
                }
                Err(e) if show_unavailable => {
                    let silent: Arc<[Frame]> = Arc::from([[0.; 2]]);
                    waves.push(Arc::new(Waveform::new(silent.clone())));
                    samples.push(silent);
                    files.insert(name.clone(), sound.file.clone());
                    unavailable.insert(name.clone(), format!("{}: {e}", sound.file));
                }
                Err(e) => errors.push(format!("sounds.{name}.file: {e}")),
            }
        }
        for (track, t) in &project.tracks {
            for (i, clip) in t.clips.iter().enumerate() {
                if let crate::project::Clip::Audio(c) = clip
                    && !unavailable.contains_key(&c.sound)
                    && let Some(id) = files.keys().position(|name| name == &c.sound)
                    && (c.offset_s * f64::from(SAMPLE_RATE)).round() as usize >= samples[id].len()
                {
                    errors.push(format!(
                        "tracks.{track}.clips[{i}].offset_s: start inside sound {:?} ({} frames at 48000 Hz)",
                        c.sound,
                        samples[id].len()
                    ));
                }
            }
        }
        if !errors.is_empty() {
            return Err(errors.join("\n"));
        }
        let mut next = Self {
            waves: Arc::new(waves),
            samples: Arc::new(samples),
            fitted: Default::default(),
            samplers: Arc::new(Mutex::new(reused_samplers)),
            files: Arc::new(files),
            unavailable: Arc::new(unavailable),
            decoded: Arc::new(decoded),
            dnas: previous.map(|p| p.dnas.clone()).unwrap_or_default(),
            rigs: previous.map(|p| p.rigs.clone()).unwrap_or_default(),
            dir: root,
            lenient: show_unavailable,
        };
        if let Some(prev) = previous {
            next.reuse_fits(prev);
        }
        if !show_unavailable {
            let mut problems = Vec::new();
            for (path, d) in project.devices() {
                for (field, model) in [("model_a", &d.model_a), ("model_b", &d.model_b)] {
                    if let Some(name) = model
                        && let Err(e) = next.rig(name)
                    {
                        problems.push(format!("{path}.{field}: {e}"));
                    }
                }
            }
            if !problems.is_empty() {
                return Err(problems.join("\n"));
            }
        }
        Ok(next)
    }

    /// A qualified archetype key always names stock DNA. Bare keys can name project sounds.
    pub fn chimera_corner(&self, project: &Project, name: &str) -> Option<Arc<TimbreDna>> {
        if name.starts_with(ARCHETYPE_PREFIX) {
            return Archetype::from_key(name).map(Archetype::dna);
        }
        match self.files.keys().position(|k| k == name) {
            Some(id) => Some(self.dna(id, name, project.sounds.get(name)?.root_note)),
            None => Archetype::from_key(name).map(Archetype::dna),
        }
    }

    /// The four corners of a Chimera device, defaults filling any that are missing.
    pub fn chimera_corners(&self, project: &Project, device: &Device) -> [Arc<TimbreDna>; 4] {
        std::array::from_fn(|i| {
            device
                .corners
                .get(i)
                .and_then(|name| self.chimera_corner(project, name))
                .unwrap_or_else(|| DEFAULT_CORNERS[i].dna())
        })
    }

    /// The timbre of a sound for a Chimera corner, analysed once off the audio thread.
    fn dna(&self, id: usize, name: &str, root_note: Option<u8>) -> Arc<TimbreDna> {
        let samples = &self.samples[id];
        let mut cache = self.dnas.lock().expect("dna cache poisoned");
        if let Some((_, _, dna)) = cache
            .iter()
            .find(|(audio, root, _)| Arc::ptr_eq(audio, samples) && *root == root_note)
        {
            return dna.clone();
        }
        // Forget analyses of audio no other asset set holds any more.
        cache.retain(|(audio, _, _)| Arc::strong_count(audio) > 1);
        let root_hz = root_note.map(|n| 440. * 2f32.powf((f32::from(n) - 69.) / 12.));
        let dna = Arc::new(TimbreDna::from_audio(name, samples, root_hz));
        cache.push((samples.clone(), root_note, dna.clone()));
        dna
    }

    /// Load a NeuralAmp rig by its project name. Studio sessions fall back to the
    /// stock tube amp for a missing capture; [`Assets::rig_error`] says why.
    pub fn rig(&self, name: &str) -> Result<Arc<NamModel>, String> {
        let mut cache = self.rigs.lock().expect("rig cache poisoned");
        if let Some(model) = cache.get(name) {
            return Ok(model.clone());
        }
        let model = find_rig(name, Some(&self.dir)).and_then(|rig| load_rig(&rig))?;
        cache.insert(name.to_owned(), model.clone());
        Ok(model)
    }

    pub(crate) fn rig_or_fallback(&self, name: &str) -> Result<Arc<NamModel>, String> {
        match self.rig(name) {
            Err(_) if self.lenient => self.rig(crate::devices::neural_amp::builtin_rig_keys()[0]),
            other => other,
        }
    }

    /// Why a NeuralAmp rig name cannot be loaded, if it cannot.
    pub fn rig_error(&self, name: &str) -> Option<String> {
        self.rig(name).err()
    }

    pub(crate) fn sampler(&self, id: usize) -> (Arc<SamplerWave>, &'static Sinc) {
        let mut cache = self.samplers.lock().expect("sampler cache poisoned");
        let wave = cache
            .entry(id)
            .or_insert_with(|| Arc::new(SamplerWave::new(self.samples[id].clone())));
        (wave.clone(), Sinc::prepared())
    }

    pub(crate) fn reuse_fits(&mut self, previous: &Self) {
        if self.files == previous.files
            && self.samples.len() == previous.samples.len()
            && self
                .samples
                .iter()
                .zip(previous.samples.iter())
                .all(|(a, b)| Arc::ptr_eq(a, b) || a == b)
        {
            self.fitted = previous.fitted.clone();
        }
    }

    pub fn media_error(&self, name: &str) -> Option<&str> {
        self.unavailable.get(name).map(String::as_str)
    }

    pub fn waveform(&self, name: &str) -> Option<&Waveform> {
        if self.media_error(name).is_some() {
            return None;
        }
        self.files
            .keys()
            .position(|k| k == name)
            .map(|i| self.waves[i].as_ref())
    }
    /// Share the decoded 48 kHz sound for independent audition.
    pub fn sound_frames(&self, name: &str) -> Option<Arc<[Frame]>> {
        self.waveform(name).map(|wave| wave.samples.clone())
    }

    #[cfg(test)]
    pub(crate) fn region(
        &self,
        id: usize,
        offset: usize,
        stretch: f64,
        pitch: f64,
    ) -> Result<(Arc<[Frame]>, usize), String> {
        self.region_window(id, offset, None, stretch, pitch)
    }

    /// Prepare a time-stretched / pitch-shifted audio slice. When `max_source_frames` is
    /// smaller than the remaining source audio, only the needed window is passed to `nada_fit::fit`.
    pub(crate) fn region_window(
        &self,
        id: usize,
        offset: usize,
        max_source_frames: Option<usize>,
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
        let remaining = raw.len() - offset;
        let slice_len = max_source_frames
            .map_or(remaining, |limit| limit.min(remaining))
            .max(1);
        let key = (id, offset, slice_len, stretch.to_bits(), pitch.to_bits());
        let mut cache = self.fitted.lock().map_err(|_| "clip cache unavailable")?;
        if let Some(wave) = cache.get(&key) {
            return Ok((wave.clone(), 0));
        }
        let frames = nada_fit::fit(
            &raw[offset..offset + slice_len],
            SAMPLE_RATE,
            stretch,
            pitch,
        )?;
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

fn resolve_sound_path(root: &Path, file: &str) -> Result<(PathBuf, FileStamp), String> {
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
    let meta = fs::metadata(&path).map_err(|e| format!("{file:?}: {e}"))?;
    let stamp = FileStamp {
        path: path.clone(),
        mtime: meta.modified().ok(),
        len: meta.len(),
    };
    Ok((path, stamp))
}

fn load_or_reuse(
    root: &Path,
    sound: &crate::project::Sound,
    previous: Option<&Assets>,
) -> Result<(DecodedEntry, bool), String> {
    let file = &sound.file;
    let mut builtin = None;
    let (path, stamp) = match resolve_sound_path(root, file) {
        Ok(resolved) => resolved,
        Err(_)
            if crate::journey::is_lichtstreek(sound)
                && fs::symlink_metadata(root.join(file))
                    .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
        {
            let path = root.join(file);
            let frames = crate::journey::lichtstreek();
            let stamp = FileStamp {
                path: path.clone(),
                mtime: None,
                len: frames.len() as u64,
            };
            builtin = Some(frames);
            (path, stamp)
        }
        Err(error) => return Err(error),
    };
    if let Some(cached) = previous.and_then(|assets| assets.decoded.get(&path))
        && cached.stamp == stamp
    {
        return Ok((cached.clone(), true));
    }
    let samples = match builtin {
        Some(samples) => samples,
        None => decode_wav(&path, file)?.into(),
    };
    let waveform = Arc::new(Waveform::new(samples.clone()));
    Ok((
        DecodedEntry {
            stamp,
            samples,
            waveform,
        },
        false,
    ))
}

pub(crate) fn decode_wav(path: &Path, file: &str) -> Result<Vec<Frame>, String> {
    let reader = WavReader::open(path).map_err(|e| format!("{file:?}: expected WAV: {e}"))?;
    decode_wav_reader(reader, file)
}

pub(crate) fn decode_wav_reader<R: std::io::Read>(
    mut reader: WavReader<R>,
    file: &str,
) -> Result<Vec<Frame>, String> {
    let spec = reader.spec();
    if !(1..=2).contains(&spec.channels) || !(1_000..=768_000).contains(&spec.sample_rate) {
        return Err(format!(
            "{file:?}: expected mono or stereo audio with sample rate in 1000..=768000 Hz"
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
        resample_frames(&audio, spec.sample_rate, SAMPLE_RATE)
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

/// High-quality band-limited sinc resampling between arbitrary sample rates using Rubato.
pub fn resample_frames(
    audio: &[Frame],
    from_rate: u32,
    to_rate: u32,
) -> Result<Vec<Frame>, String> {
    if audio.is_empty() || from_rate == to_rate {
        return Ok(audio.to_vec());
    }
    let ratio = f64::from(to_rate) / f64::from(from_rate);
    let length = (audio.len() as f64 * ratio).round().max(1.) as usize;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Session;

    #[test]
    fn fitted_region_is_reused_after_preparation_and_a_knob_edit() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/first");
        let text = std::fs::read_to_string(dir.join(crate::PROJECT_FILE)).unwrap();
        let text = text.replace("tempo_bpm = 100", "tempo_bpm = 120").replace(
            "sound = \"reed\"\n\n[returns.room]",
            "sound = \"reed\"\ntempo_fit = true\ntranspose_semitones = -12\n\n[returns.room]",
        );
        let session = Session::from_text(&dir, &text).unwrap();
        session.engine(None).unwrap();
        let reed = session
            .project
            .sounds
            .keys()
            .position(|name| name == "reed")
            .unwrap();
        let region = |session: &Session| {
            session
                .assets()
                .region(reed, 0, 100. / 120., -12.)
                .unwrap()
                .0
        };
        let first = region(&session);
        assert!(Arc::ptr_eq(&first, &region(&session)));

        let edited = session
            .refresh(&text.replace("gain_db = -18", "gain_db = -21"))
            .unwrap();
        // Refresh also reuses decoded sample buffers without re-reading unchanged WAVs.
        assert!(Arc::ptr_eq(
            &session.assets().samples[reed],
            &edited.assets().samples[reed]
        ));
        edited.engine(None).unwrap();
        assert!(Arc::ptr_eq(&first, &region(&edited)));
    }

    #[test]
    fn chimera_corner_dna_cache_reuses_unchanged_wavs_across_refresh() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/first");
        let text = include_str!("../tests/data/neural_fx.toml");
        let session = Session::from_text(&dir, text).unwrap();
        let lead = session.project.tracks["lead"].instrument.as_ref().unwrap();
        let before = session.assets().chimera_corners(&session.project, lead);

        // Editing an unrelated knob via Session::refresh must reuse the exact same
        // Arc<TimbreDna> for every unchanged WAV corner without re-analyzing.
        let refreshed = session
            .refresh(&text.replace("morph_x = 0.3", "morph_x = 0.7"))
            .unwrap();
        let lead_after = refreshed.project.tracks["lead"]
            .instrument
            .as_ref()
            .unwrap();
        let after = refreshed
            .assets()
            .chimera_corners(&refreshed.project, lead_after);
        for i in 0..4 {
            assert!(
                Arc::ptr_eq(&before[i], &after[i]),
                "chimera corner {i} was needlessly re-analyzed on refresh"
            );
        }
    }
}
