use crate::analysis::{active_range, peak, rms};
use crate::fit::fade_edge;
use crate::providers::{
    self, ELEVENLABS_MODEL, ELEVENLABS_URL, MAX_SEED, STABILITY_MODEL, STABILITY_URL,
};
use crate::{
    Analysis, AnalysisHints, Audio, Result, SAMPLE_RATE, SoundKind, analyse, cut_loop,
    stretch_and_shift, trim,
};
use chrono::{DateTime, SecondsFormat, Utc};
use etcetera::BaseStrategy;
use serde::{Deserialize, Serialize};
use std::env::{self, VarError};
use std::fs;
use std::io;
use std::num::NonZeroU8;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::{Duration, SystemTime};

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    #[default]
    Auto,
    Stability,
    ElevenLabs,
}

impl FromStr for Provider {
    type Err = &'static str;

    fn from_str(text: &str) -> std::result::Result<Self, Self::Err> {
        match text.to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "stability" => Ok(Self::Stability),
            "elevenlabs" => Ok(Self::ElevenLabs),
            _ => Err("Expected auto, stability or elevenlabs"),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Shape {
    Text,
    Transform {
        source: PathBuf,
        strength: f32,
    },
    Blend {
        first: PathBuf,
        second: PathBuf,
        strength: f32,
    },
    /// Use the instrument description as the request prompt.
    Sketch {
        voice: PathBuf,
    },
    /// With a source, generates low-strength transforms. Without one, uses distinct seeds.
    Variations {
        source: Option<PathBuf>,
        count: NonZeroU8,
    },
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct GenerationOptions {
    /// Defaults to source length for an edit, 10 s for Stability text, or ElevenLabs' auto length.
    pub seconds: Option<f64>,
    pub seed: Option<u32>,
    pub steps: Option<u8>,
    pub cfg_scale: Option<f32>,
    pub loop_audio: bool,
    pub eleven_wav: bool,
    pub prompt_influence: Option<f32>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct GenerationRequest {
    pub name: String,
    pub prompt: String,
    pub shape: Shape,
    pub output_dir: PathBuf,
    #[serde(default)]
    pub provider: Provider,
    #[serde(default)]
    pub options: GenerationOptions,
    #[serde(default)]
    pub hints: AnalysisHints,
    /// When supplied, fit measured tempo and tuning to the project.
    #[serde(default)]
    pub beats_per_bar: Option<f64>,
}

impl GenerationRequest {
    pub fn new(name: String, prompt: String, shape: Shape, output_dir: PathBuf) -> Self {
        Self {
            name,
            prompt,
            shape,
            output_dir,
            provider: Provider::Auto,
            options: GenerationOptions::default(),
            hints: AnalysisHints::default(),
            beats_per_bar: None,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Provenance {
    pub prompt: String,
    pub provider: Provider,
    pub model: &'static str,
    pub seed: Option<u32>,
    pub strength: Option<f32>,
    pub source_sounds: Vec<PathBuf>,
    pub generated_at_utc: String,
}

#[derive(Debug, Serialize)]
pub struct AudioProcessing {
    pub requested_seconds: Option<f64>,
    pub received_seconds: f64,
    pub cropped_seconds: f64,
    pub trimmed_seconds: f64,
    pub gain_db: f64,
    pub source_bpm: Option<f64>,
    pub tempo_rate: f64,
    pub pitch_shift_cents: f64,
    pub loop_cut_seconds: f64,
}

#[derive(Debug, Serialize)]
pub struct GeneratedSound {
    pub path: PathBuf,
    pub provenance: Provenance,
    pub analysis: Analysis,
    pub processing: AudioProcessing,
}

/// Generate, normalize, trim and analyse one sound or a family of variations.
pub fn generate(request: &GenerationRequest) -> Result<Vec<GeneratedSound>> {
    generate_at(
        request,
        STABILITY_URL,
        ELEVENLABS_URL,
        Duration::from_secs(10),
        load_key,
    )
}

#[doc(hidden)]
pub fn generate_at(
    request: &GenerationRequest,
    stability_url: &str,
    eleven_url: &str,
    poll_interval: Duration,
    key_for: impl Fn(Provider) -> Result<Option<String>>,
) -> Result<Vec<GeneratedSound>> {
    let name = filename_stem(&request.name)?;
    validate(request)?;
    let count = match request.shape {
        Shape::Variations { count, .. } => count.get(),
        _ => 1,
    };
    let (provider, key) = select_provider(request, key_for)?;
    let (source, source_sounds, strength) = prepare_source(&request.shape)?;
    let options = &request.options;
    let wanted_seconds = options
        .seconds
        .or_else(|| source.as_ref().map(Audio::seconds));
    let mut crop_frames = None;
    let mut model_seconds = wanted_seconds.unwrap_or(10.0);
    let upload = if let Some(source) = source {
        let (wav, seconds, crop) = prepare_upload(source, model_seconds)?;
        model_seconds = seconds;
        crop_frames = crop;
        Some(wav)
    } else {
        None
    };

    fs::create_dir_all(&request.output_dir)?;
    let mut results: Vec<GeneratedSound> = Vec::with_capacity(usize::from(count));
    let base_seed = if provider == Provider::Stability {
        match options.seed.filter(|&seed| seed > 0) {
            Some(seed) => seed,
            None => {
                // A known request seed still identifies the take if a response has no seed header.
                let mut random = [0; 4];
                getrandom::fill(&mut random).map_err(|_| "Could not choose a generation seed")?;
                (u32::from_ne_bytes(random) % MAX_SEED) + 1
            }
        }
    } else {
        0
    };

    for index in 0..count {
        let seed = if base_seed == 0 {
            0
        } else {
            ((u64::from(base_seed) - 1 + u64::from(index)) % u64::from(MAX_SEED) + 1) as u32
        };
        let suffix = if count > 1 {
            format!("{name}-{}", index + 1)
        } else {
            name.clone()
        };
        let one = (|| {
            let (response, model) = match provider {
                Provider::Stability => (
                    providers::stability(
                        stability_url,
                        &key,
                        providers::StableAudio {
                            prompt: &request.prompt,
                            seconds: model_seconds,
                            seed,
                            steps: options.steps.unwrap_or(8),
                            cfg_scale: options.cfg_scale.unwrap_or(1.0),
                            source: upload.as_deref().zip(strength),
                        },
                        poll_interval,
                    )?,
                    STABILITY_MODEL,
                ),
                Provider::ElevenLabs => (
                    providers::elevenlabs(
                        eleven_url,
                        &key,
                        &request.prompt,
                        wanted_seconds,
                        options.loop_audio,
                        options.prompt_influence.unwrap_or(0.3),
                        options.eleven_wav,
                    )?,
                    ELEVENLABS_MODEL,
                ),
                Provider::Auto => unreachable!("provider is resolved before generation"),
            };
            let (mut audio, mut processing) = process_result(&response.bytes, crop_frames)?;
            processing.requested_seconds =
                wanted_seconds.or((provider == Provider::Stability).then_some(model_seconds));
            let mut analysis = analyse(&audio, request.hints);
            if let Some(beats_per_bar) = request.beats_per_bar {
                let fitted =
                    fit_result(&audio, &analysis, request, beats_per_bar, &mut processing)?;
                if let Some(mut fitted) = fitted {
                    processing.gain_db += tame_peak(&mut fitted);
                    analysis = analyse(&fitted, request.hints);
                    audio = fitted;
                }
            }
            let path = save_named(&audio, &request.output_dir, &suffix)?;
            Ok(GeneratedSound {
                path,
                provenance: Provenance {
                    prompt: request.prompt.clone(),
                    provider,
                    model,
                    seed: response.seed,
                    strength,
                    source_sounds: source_sounds.clone(),
                    generated_at_utc: DateTime::<Utc>::from(SystemTime::now())
                        .to_rfc3339_opts(SecondsFormat::Secs, true),
                },
                analysis,
                processing,
            })
        })();
        match one {
            Ok(sound) => results.push(sound),
            Err(error) => {
                for sound in &results {
                    let _ = fs::remove_file(&sound.path);
                }
                return Err(error);
            }
        }
    }
    Ok(results)
}

fn process_result(bytes: &[u8], crop: Option<usize>) -> Result<(Audio, AudioProcessing)> {
    let mut audio =
        Audio::decode(bytes).map_err(|_| "Provider returned invalid WAV or MP3 audio")?;
    let received_seconds = audio.seconds();
    if let Some(frames) = crop.filter(|&frames| frames < audio.frames.len()) {
        audio.frames.truncate(frames);
        fade_edge(&mut audio.frames, false, SAMPLE_RATE as usize * 3 / 1000);
    }
    let after_crop = audio.seconds();
    let mut audio = trim(&audio);
    let processing = AudioProcessing {
        requested_seconds: None,
        received_seconds,
        cropped_seconds: received_seconds - after_crop,
        trimmed_seconds: (after_crop - audio.seconds()).max(0.0),
        gain_db: tame_peak(&mut audio),
        source_bpm: None,
        tempo_rate: 1.0,
        pitch_shift_cents: 0.0,
        loop_cut_seconds: 0.0,
    };
    Ok((audio, processing))
}

fn tame_peak(audio: &mut Audio) -> f64 {
    let maximum = peak(audio.frames());
    if maximum <= 0.98 {
        return 0.0;
    }
    let gain = 0.98 / maximum;
    for sample in audio.frames.iter_mut().flatten() {
        *sample *= gain;
    }
    20.0 * f64::from(gain).log10()
}

fn fit_result(
    audio: &Audio,
    analysis: &Analysis,
    request: &GenerationRequest,
    beats_per_bar: f64,
    report: &mut AudioProcessing,
) -> Result<Option<Audio>> {
    let bpm = request.hints.bpm.ok_or("Project fitting needs a tempo")?;
    if analysis.kind == SoundKind::RhythmicLoop {
        report.source_bpm = analysis.tempo.first().map(|tempo| tempo.bpm);
        if let Some(source) = report.source_bpm {
            report.tempo_rate = bpm / source;
        }
    }
    if let Some(root) = analysis
        .root_note
        .filter(|root| root.cents_from_midi.abs() >= 5.0)
    {
        report.pitch_shift_cents = -root.cents_from_midi;
    }
    let changed = report.tempo_rate != 1.0 || report.pitch_shift_cents != 0.0;
    let fitted = if changed {
        Some(stretch_and_shift(
            audio,
            report.tempo_rate,
            report.pitch_shift_cents / 100.0,
        )?)
    } else {
        None
    };
    if !request.options.loop_audio {
        return Ok(fitted);
    }
    let audio = fitted.as_ref().unwrap_or(audio);
    let bar_seconds = beats_per_bar * 60.0 / bpm;
    let bars = (audio.seconds() / bar_seconds).floor() as u32;
    if bars == 0 {
        return Err(format!(
            "Generated sound is too short for one project bar ({bar_seconds:.2} s)"
        )
        .into());
    }
    let loop_audio = cut_loop(audio, 60.0 / bar_seconds, bars, 1).or_else(|error| {
        if bars > 1 {
            cut_loop(audio, 60.0 / bar_seconds, bars - 1, 1)
        } else {
            Err(error)
        }
    })?;
    report.loop_cut_seconds = audio.seconds() - loop_audio.seconds();
    Ok(Some(loop_audio))
}

fn validate(request: &GenerationRequest) -> Result<()> {
    if request.prompt.trim().is_empty() {
        return Err("A sound prompt is required".into());
    }
    let options = &request.options;
    if request
        .beats_per_bar
        .is_some_and(|beats| !beats.is_finite() || beats <= 0.0)
        || (request.beats_per_bar.is_some()
            && !request
                .hints
                .bpm
                .is_some_and(|bpm| (1.0..=999.0).contains(&bpm)))
    {
        return Err(
            "Project fitting needs a positive bar length and a tempo between 1 and 999 BPM".into(),
        );
    }
    if options.seconds.is_some_and(|n| !(0.5..=380.0).contains(&n)) {
        return Err("Duration must be between 0.5 and 380 seconds".into());
    }
    if options.steps.is_some_and(|n| !(4..=8).contains(&n)) {
        return Err("Stability steps must be between 4 and 8".into());
    }
    if options
        .cfg_scale
        .is_some_and(|n| !(1.0..=25.0).contains(&n))
    {
        return Err("Stability guidance must be between 1 and 25".into());
    }
    if options.seed.is_some_and(|n| n > MAX_SEED) {
        return Err(format!("Stability seed must be between 0 and {MAX_SEED}").into());
    }
    if options
        .prompt_influence
        .is_some_and(|n| !(0.0..=1.0).contains(&n))
    {
        return Err("ElevenLabs prompt influence must be between 0 and 1".into());
    }
    if let Shape::Transform { strength, .. } | Shape::Blend { strength, .. } = request.shape
        && !(0.0..=1.0).contains(&strength)
    {
        return Err("Transform and blend strength must be between 0 and 1".into());
    }
    Ok(())
}

fn select_provider(
    request: &GenerationRequest,
    key_for: impl Fn(Provider) -> Result<Option<String>>,
) -> Result<(Provider, String)> {
    let o = &request.options;
    let audio_input = !matches!(
        request.shape,
        Shape::Text | Shape::Variations { source: None, .. }
    );
    let stability_only = audio_input
        || matches!(request.shape, Shape::Variations { .. })
        || o.seed.is_some()
        || o.steps.is_some()
        || o.cfg_scale.is_some()
        || o.seconds.is_some_and(|n| n > 30.0);
    let eleven_only = (o.loop_audio && request.beats_per_bar.is_none())
        || o.eleven_wav
        || o.prompt_influence.is_some()
        || (!audio_input && o.seconds.is_some_and(|n| n < 1.0));
    let allowed = match (request.provider, stability_only, eleven_only) {
        (Provider::Auto, false, false) => &[Provider::Stability, Provider::ElevenLabs][..],
        (Provider::Auto | Provider::Stability, _, false) => &[Provider::Stability],
        (Provider::Auto | Provider::ElevenLabs, false, _) => &[Provider::ElevenLabs],
        _ => {
            return Err(
                "No selected provider supports this combination of sound and options".into(),
            );
        }
    };
    for &provider in allowed {
        if provider == Provider::Stability && request.prompt.chars().count() > 10_000 {
            return Err("Stability prompts must be at most 10000 characters".into());
        }
        if let Some(key) = key_for(provider)? {
            return Ok((provider, key));
        }
    }
    Err(missing_key(allowed))
}

fn prepare_source(shape: &Shape) -> Result<(Option<Audio>, Vec<PathBuf>, Option<f32>)> {
    let (path, strength) = match shape {
        Shape::Text | Shape::Variations { source: None, .. } => return Ok((None, vec![], None)),
        Shape::Transform { source, strength } => (source, *strength),
        Shape::Sketch { voice } => (voice, 0.35),
        Shape::Variations {
            source: Some(source),
            ..
        } => (source, 0.20),
        Shape::Blend {
            first,
            second,
            strength,
        } => {
            let audio = blend(&Audio::read(first)?, &Audio::read(second)?)?;
            return Ok((
                Some(audio),
                vec![first.clone(), second.clone()],
                Some(*strength),
            ));
        }
    };
    Ok((Some(Audio::read(path)?), vec![path.clone()], Some(strength)))
}

fn blend(a: &Audio, b: &Audio) -> Result<Audio> {
    let (a, b) = (a.frames(), b.frames());
    let (a, b) = (&a[active_range(a, peak(a))], &b[active_range(b, peak(b))]);
    if a.is_empty() || b.is_empty() {
        return Err("Both blend sources must contain audible audio".into());
    }
    let (a_rms, b_rms) = (rms(a), rms(b));
    let target_rms = 0.5 * a_rms.max(b_rms);
    let a_gain = target_rms / a_rms;
    let b_gain = target_rms / b_rms;
    let mut frames: Vec<_> = (0..a.len().max(b.len()))
        .map(|i| {
            let a = a.get(i).copied().unwrap_or_default();
            let b = b.get(i).copied().unwrap_or_default();
            std::array::from_fn(|ch| (f64::from(a[ch]) * a_gain + f64::from(b[ch]) * b_gain) as f32)
        })
        .collect();
    let maximum = peak(&frames);
    if maximum > 0.98 {
        for sample in frames.iter_mut().flatten() {
            *sample *= 0.98 / maximum;
        }
    }
    Audio::from_stereo(frames)
}

fn prepare_upload(mut source: Audio, seconds: f64) -> Result<(Vec<u8>, f64, Option<usize>)> {
    if source.seconds() > 380.0 {
        return Err("Stability audio input must be no longer than 380 seconds".into());
    }
    source
        .frames
        .resize(source.frames.len().max(SAMPLE_RATE as usize * 6), [0.0; 2]);
    let crop =
        (seconds < 6.0).then(|| (seconds * f64::from(SAMPLE_RATE)).round().max(1.0) as usize);
    Ok((source.provider_wav()?, seconds.max(6.0), crop))
}

fn filename_stem(name: &str) -> Result<String> {
    let mut stem = String::new();
    for c in name.trim().chars().take(48) {
        if c.is_alphabetic() || c.is_ascii_digit() || c == '_' {
            stem.push(c);
        } else if !stem.is_empty() && !stem.ends_with('-') {
            stem.push('-');
        }
    }
    let stem = stem.trim_end_matches('-');
    if stem.is_empty() {
        return Err("Sound name must contain at least one letter or digit".into());
    }
    let upper = stem.to_ascii_uppercase();
    let reserved = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.as_bytes()[3].is_ascii_digit());
    Ok(if reserved {
        format!("sound-{stem}")
    } else {
        stem.to_owned()
    })
}

fn save_named(audio: &Audio, folder: &Path, stem: &str) -> Result<PathBuf> {
    for suffix in 1.. {
        let file = if suffix == 1 {
            format!("{stem}.wav")
        } else {
            format!("{stem}-{suffix}.wav")
        };
        let path = folder.join(file);
        match audio.save_wav(&path) {
            Ok(()) => return Ok(path),
            Err(error)
                if error
                    .downcast_ref::<io::Error>()
                    .is_some_and(|e| e.kind() == io::ErrorKind::AlreadyExists) => {}
            Err(error) => {
                return Err(format!("Could not write {} ({error})", path.display()).into());
            }
        }
    }
    unreachable!()
}

pub fn config_path() -> Option<PathBuf> {
    Some(
        etcetera::choose_base_strategy()
            .ok()?
            .config_dir()
            .join("nada")
            .join("keys.toml"),
    )
}

fn key_details(provider: Provider) -> (&'static str, &'static str) {
    match provider {
        Provider::Stability => (
            "STABILITY_API_KEY",
            "https://platform.stability.ai/account/keys",
        ),
        Provider::ElevenLabs => (
            "ELEVENLABS_API_KEY",
            "https://elevenlabs.io/app/settings/api-keys",
        ),
        Provider::Auto => unreachable!("key lookup requires an explicit provider"),
    }
}

fn missing_key(providers: &[Provider]) -> crate::Error {
    let path = config_path().map_or_else(
        || "Nada's config folder (keys.toml)".to_owned(),
        |p| p.display().to_string(),
    );
    let options = providers
        .iter()
        .map(|&provider| {
            let (key, url) = key_details(provider);
            format!("{key} from {url}")
        })
        .collect::<Vec<_>>()
        .join(" or ");
    format!("Missing API key. Set {options} in the environment or add the same name as a TOML string in {path}").into()
}

fn load_key(provider: Provider) -> Result<Option<String>> {
    let (name, _) = key_details(provider);
    api_key(name)
}

pub fn api_key(name: &str) -> Result<Option<String>> {
    key_from_sources(name, env::var(name), config_path().as_deref())
}

pub fn setting(name: &str) -> Result<Option<String>> {
    value_from_sources(name, env::var(name), config_path().as_deref())
}

fn key_from_sources(
    name: &str,
    env_key: std::result::Result<String, VarError>,
    path: Option<&Path>,
) -> Result<Option<String>> {
    if let Some(value) = value_from_sources(name, env_key, path)? {
        let value = value.trim();
        if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(format!("{name} must be a nonempty API key without whitespace").into());
        }
        return Ok(Some(value.to_owned()));
    }
    Ok(None)
}

fn value_from_sources(
    name: &str,
    env_key: std::result::Result<String, VarError>,
    path: Option<&Path>,
) -> Result<Option<String>> {
    match env_key {
        Ok(value) if !value.trim().is_empty() => return Ok(Some(value)),
        Err(VarError::NotUnicode(_)) => return Err(format!("{name} contains invalid text").into()),
        _ => {}
    }
    let Some(path) = path else {
        return Ok(None);
    };
    let content = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(format!("Could not read {}", path.display()).into()),
    };
    let table: toml::Table = content
        .parse()
        .map_err(|_| format!("Invalid TOML in {}", path.display()))?;
    match table.get(name) {
        Some(toml::Value::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(format!("{name} must be a TOML string in {}", path.display()).into()),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests;
