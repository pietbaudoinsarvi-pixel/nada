use crate::analysis::{active_range, peak, rms};
use crate::fit::{fade_edge, parse_scale, scale_shift_semitones};
use crate::keys::{KeyStore, key_details, load_key, setting};
use crate::lyria::{self, LYRIA_MODEL, LYRIA_URL, LyriaRequest, lyria_scale};
use crate::providers::{
    self, ELEVENLABS_MODEL, ELEVENLABS_URL, FAL_AUDIO_TO_AUDIO_MODEL, FAL_DEFAULT_MODEL, FAL_URL,
    MAX_SEED, STABILITY_MODEL, STABILITY_URL,
};
use crate::{
    Analysis, AnalysisHints, Audio, Result, SAMPLE_RATE, SoundKind, analyse, cut_loop,
    stretch_and_shift, trim,
};
use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::num::NonZeroU8;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, SystemTime};

const MAX_PARALLEL_VARIATIONS: usize = 4;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    #[default]
    Auto,
    Stability,
    ElevenLabs,
    #[serde(alias = "fal.ai")]
    Fal,
    #[serde(alias = "google", alias = "lyria-realtime", alias = "lyria_realtime")]
    Lyria,
}

impl Provider {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Stability => "stability",
            Self::ElevenLabs => "elevenlabs",
            Self::Fal => "fal",
            Self::Lyria => "lyria",
        }
    }
}

impl FromStr for Provider {
    type Err = &'static str;

    fn from_str(text: &str) -> std::result::Result<Self, Self::Err> {
        match text.to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "stability" => Ok(Self::Stability),
            "elevenlabs" => Ok(Self::ElevenLabs),
            "fal" | "fal.ai" => Ok(Self::Fal),
            "lyria" | "google" | "lyria-realtime" | "lyria_realtime" => Ok(Self::Lyria),
            _ => Err("Expected auto, stability, elevenlabs, fal or lyria"),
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
    /// Defaults to source length for an edit, 10 s for Stability/fal/Lyria text, or ElevenLabs' auto length.
    pub seconds: Option<f64>,
    pub seed: Option<u32>,
    pub steps: Option<u8>,
    pub cfg_scale: Option<f32>,
    pub loop_audio: bool,
    pub eleven_wav: bool,
    pub prompt_influence: Option<f32>,
    /// Optional strength override for Transform, Blend, Sketch (default 0.35), or Variations with source (default 0.20).
    pub strength: Option<f32>,
    /// Weighting between Blend's first (0.0) and second (1.0) source. Defaults to 0.5.
    pub blend_ratio: Option<f32>,
    /// Optional fal.ai model override (e.g. "fal-ai/stable-audio-25", "fal-ai/elevenlabs/sound-effects").
    pub fal_model: Option<String>,
    /// Optional Lyria RealTime musical density steering (0.0..=1.0).
    pub density: Option<f32>,
    /// Optional Lyria RealTime timbral brightness steering (0.0..=1.0).
    pub brightness: Option<f32>,
    /// Optional multi-prompt weighted morphing for Lyria RealTime, e.g. `[("glass marimba", 1.0), ("whale brass", 0.7)]`.
    pub weighted_prompts: Vec<(String, f32)>,
    /// Optional intentional fractional pitch warp in semitones (e.g. `+3.37` or `-7.5`).
    pub pitch_shift_semitones: Option<f32>,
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
    /// When supplied, fit measured tempo (and bar-aligned loops when `loop_audio` is true) to the project.
    #[serde(default)]
    pub beats_per_bar: Option<f64>,
    /// Optional musical scale for key fitting or Lyria steering (e.g. `"D Dorian"`, `"C major"`, `"free"`).
    #[serde(default)]
    pub target_scale: Option<String>,
    /// When true, snap pitch into `target_scale` (or `hints.key`) in a single pass.
    /// Defaults to false so free/microtonal pitch stays untouched.
    #[serde(default)]
    pub fit_key: bool,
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
            target_scale: None,
            fit_key: false,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Provenance {
    pub prompt: String,
    pub provider: Provider,
    pub model: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    pub seed: Option<u32>,
    pub strength: Option<f32>,
    pub source_sounds: Vec<PathBuf>,
    pub generated_at_utc: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub density: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brightness: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blend_ratio: Option<f32>,
}

impl Provenance {
    /// Concrete model identifier (custom fal model when overridden, otherwise static model name).
    pub fn effective_model(&self) -> &str {
        self.model_id.as_deref().unwrap_or(self.model)
    }
}

#[derive(Clone, Debug, Serialize)]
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct GeneratedSound {
    pub path: PathBuf,
    pub provenance: Provenance,
    pub analysis: Analysis,
    pub processing: AudioProcessing,
}

#[derive(Clone, Debug, Serialize)]
pub struct GenerationProgress {
    pub take_index: usize,
    pub take_count: usize,
    pub stage: String,
    pub fraction: Option<f32>,
}

#[derive(Clone, Debug, Serialize)]
pub struct FailedTake {
    pub index: usize,
    pub error: String,
}

#[derive(Debug, Serialize)]
pub struct GenerationOutcome {
    pub sounds: Vec<GeneratedSound>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed_takes: Vec<FailedTake>,
}

#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct ProviderEndpoints<'a> {
    pub stability: &'a str,
    pub elevenlabs: &'a str,
    pub fal: &'a str,
    pub lyria: &'a str,
}

impl Default for ProviderEndpoints<'static> {
    fn default() -> Self {
        Self {
            stability: STABILITY_URL,
            elevenlabs: ELEVENLABS_URL,
            fal: FAL_URL,
            lyria: LYRIA_URL,
        }
    }
}

enum RawTake {
    Encoded(providers::ProviderAudio),
    Audio(Audio),
}

/// Generate, normalize, trim, optionally fit, and analyse one sound or a family of variations.
pub fn generate(request: &GenerationRequest) -> Result<Vec<GeneratedSound>> {
    generate_outcome(request, None, |_| {}).map(|outcome| outcome.sounds)
}

/// Generate with cancellation, progress reporting, and partial-failure preservation.
pub fn generate_outcome(
    request: &GenerationRequest,
    cancel: Option<&AtomicBool>,
    on_progress: impl Fn(GenerationProgress) + Sync,
) -> Result<GenerationOutcome> {
    generate_with_endpoints(
        request,
        ProviderEndpoints::default(),
        Duration::from_millis(1500),
        cancel,
        load_key,
        on_progress,
    )
}

/// Generate takes directly into `staging_dir` for audition-before-keep workflows
/// without touching `project.toml` or `sounds/`.
pub fn generate_to_dir(
    request: &GenerationRequest,
    keys: Option<&KeyStore>,
    staging_dir: &Path,
    cancel: Option<&AtomicBool>,
    on_progress: impl Fn(GenerationProgress) + Sync,
) -> Result<GenerationOutcome> {
    let mut staged = request.clone();
    staged.output_dir = staging_dir.to_path_buf();
    generate_with_endpoints(
        &staged,
        ProviderEndpoints::default(),
        Duration::from_millis(1500),
        cancel,
        |provider| match keys {
            Some(store) => Ok(store.for_provider(provider).map(str::to_owned)),
            None => load_key(provider),
        },
        on_progress,
    )
}

#[doc(hidden)]
pub fn generate_at(
    request: &GenerationRequest,
    stability_url: &str,
    eleven_url: &str,
    poll_interval: Duration,
    key_for: impl Fn(Provider) -> Result<Option<String>> + Sync,
) -> Result<Vec<GeneratedSound>> {
    let endpoints = ProviderEndpoints {
        stability: stability_url,
        elevenlabs: eleven_url,
        fal: FAL_URL,
        lyria: LYRIA_URL,
    };
    generate_with_endpoints(request, endpoints, poll_interval, None, key_for, |_| {})
        .map(|outcome| outcome.sounds)
}

#[doc(hidden)]
pub fn generate_with_endpoints(
    request: &GenerationRequest,
    endpoints: ProviderEndpoints<'_>,
    poll_interval: Duration,
    cancel: Option<&AtomicBool>,
    key_for: impl Fn(Provider) -> Result<Option<String>> + Sync,
    on_progress: impl Fn(GenerationProgress) + Sync,
) -> Result<GenerationOutcome> {
    let name = filename_stem(&request.name)?;
    validate(request)?;
    let count = match request.shape {
        Shape::Variations { count, .. } => count.get(),
        _ => 1,
    };
    let (provider, key) = select_provider(request, key_for)?;
    let (source, source_sounds, strength) = prepare_source(&request.shape, &request.options)?;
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

    let fal_model = if provider == Provider::Fal {
        Some(resolve_fal_model(options, upload.is_some())?)
    } else {
        None
    };

    fs::create_dir_all(&request.output_dir)?;

    let uses_seed = matches!(provider, Provider::Stability | Provider::Fal);
    let base_seed = if uses_seed {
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

    let fast_mode = poll_interval.is_zero();
    let count_usize = usize::from(count);
    let blend_ratio =
        matches!(request.shape, Shape::Blend { .. }).then_some(options.blend_ratio.unwrap_or(0.5));

    let run_take = |index: usize| -> Result<GeneratedSound> {
        if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            return Err("Generation cancelled".into());
        }
        let seed = if base_seed == 0 {
            0
        } else {
            ((u64::from(base_seed) - 1 + index as u64) % u64::from(MAX_SEED) + 1) as u32
        };
        let suffix = if count_usize > 1 {
            format!("{name}-{}", index + 1)
        } else {
            name.clone()
        };
        let mut emit = |stage: &str, fraction: Option<f32>| {
            on_progress(GenerationProgress {
                take_index: index,
                take_count: count_usize,
                stage: stage.to_owned(),
                fraction,
            });
        };
        let (raw, static_model, custom_model_id) = match provider {
            Provider::Stability => (
                RawTake::Encoded(providers::stability(
                    endpoints.stability,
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
                    cancel,
                    &mut emit,
                )?),
                STABILITY_MODEL,
                None,
            ),
            Provider::ElevenLabs => (
                RawTake::Encoded(providers::elevenlabs(
                    endpoints.elevenlabs,
                    &key,
                    &request.prompt,
                    wanted_seconds,
                    options.loop_audio,
                    options.prompt_influence.unwrap_or(0.3),
                    options.eleven_wav,
                    cancel,
                    fast_mode,
                    &mut emit,
                )?),
                ELEVENLABS_MODEL,
                None,
            ),
            Provider::Fal => {
                let resolved_model = fal_model.as_deref().unwrap_or(FAL_DEFAULT_MODEL);
                let fal_audio = providers::fal(
                    endpoints.fal,
                    &key,
                    providers::FalAudio {
                        prompt: &request.prompt,
                        model: resolved_model,
                        seconds: Some(model_seconds),
                        seed: (seed != 0).then_some(seed),
                        steps: options.steps,
                        cfg_scale: options.cfg_scale,
                        loop_audio: options.loop_audio,
                        prompt_influence: options.prompt_influence,
                        source: upload.as_deref().zip(strength),
                    },
                    poll_interval,
                    cancel,
                    &mut emit,
                )?;
                let (static_name, custom_id) = if resolved_model == FAL_DEFAULT_MODEL {
                    (FAL_DEFAULT_MODEL, None)
                } else if resolved_model == FAL_AUDIO_TO_AUDIO_MODEL {
                    (FAL_AUDIO_TO_AUDIO_MODEL, None)
                } else {
                    (FAL_DEFAULT_MODEL, Some(resolved_model.to_owned()))
                };
                (RawTake::Encoded(fal_audio), static_name, custom_id)
            }
            Provider::Lyria => {
                let effective_scale = if request.fit_key || request.target_scale.is_some() {
                    let key_hint = request.hints.key.map(|k| k.to_string());
                    let scale_str = request.target_scale.as_deref().or(key_hint.as_deref());
                    lyria_scale(scale_str)
                } else {
                    "SCALE_UNSPECIFIED"
                };
                let audio = lyria::lyria_realtime(
                    endpoints.lyria,
                    &key,
                    &LyriaRequest {
                        prompt: &request.prompt,
                        weighted_prompts: &options.weighted_prompts,
                        seconds: wanted_seconds.unwrap_or(10.0),
                        bpm: request.hints.bpm,
                        scale: effective_scale,
                        density: options.density,
                        brightness: options.brightness,
                        guidance: options.cfg_scale,
                    },
                    cancel,
                    &mut emit,
                )?;
                (RawTake::Audio(audio), LYRIA_MODEL, None)
            }
            Provider::Auto => unreachable!("provider is resolved before generation"),
        };

        let (mut audio, mut processing, returned_seed) = match raw {
            RawTake::Encoded(response) => {
                let (audio, processing) = process_result(&response.bytes, crop_frames)?;
                (audio, processing, response.seed)
            }
            RawTake::Audio(raw_audio) => {
                let (audio, processing) = process_decoded_audio(raw_audio, crop_frames);
                (audio, processing, None)
            }
        };
        processing.requested_seconds = wanted_seconds.or(matches!(
            provider,
            Provider::Stability | Provider::Fal | Provider::Lyria
        )
        .then_some(model_seconds));
        emit("Analysing and fitting audio", Some(0.95));
        let mut analysis = analyse(&audio, request.hints);
        let fitted = fit_result(&audio, &analysis, request, &mut processing)?;
        if let Some(mut fitted) = fitted {
            processing.gain_db += tame_peak(&mut fitted);
            analysis = analyse(&fitted, request.hints);
            audio = fitted;
        }
        let path = save_named(&audio, &request.output_dir, &suffix)?;
        emit("Complete", Some(1.0));
        Ok(GeneratedSound {
            path,
            provenance: Provenance {
                prompt: request.prompt.clone(),
                provider,
                model: static_model,
                model_id: custom_model_id,
                seed: returned_seed,
                strength,
                source_sounds: source_sounds.clone(),
                generated_at_utc: DateTime::<Utc>::from(SystemTime::now())
                    .to_rfc3339_opts(SecondsFormat::Secs, true),
                density: (provider == Provider::Lyria)
                    .then_some(options.density)
                    .flatten(),
                brightness: (provider == Provider::Lyria)
                    .then_some(options.brightness)
                    .flatten(),
                blend_ratio,
            },
            analysis,
            processing,
        })
    };

    let mut indexed_results: Vec<(usize, Result<GeneratedSound>)> = Vec::with_capacity(count_usize);
    if count_usize == 1 {
        indexed_results.push((0, run_take(0)));
    } else {
        let next = AtomicUsize::new(0);
        let collected = Mutex::new(Vec::with_capacity(count_usize));
        let workers = count_usize.min(MAX_PARALLEL_VARIATIONS);
        thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        if index >= count_usize {
                            break;
                        }
                        let outcome = run_take(index);
                        collected.lock().unwrap().push((index, outcome));
                    }
                });
            }
        });
        indexed_results = collected.into_inner().unwrap();
        indexed_results.sort_by_key(|(index, _)| *index);
    }

    let mut sounds = Vec::new();
    let mut warnings = Vec::new();
    let mut failed_takes = Vec::new();
    let mut first_error: Option<crate::Error> = None;

    for (index, result) in indexed_results {
        match result {
            Ok(sound) => {
                warnings.extend(sound.processing.warnings.iter().cloned());
                sounds.push(sound);
            }
            Err(error) => {
                let message = error.to_string();
                warnings.push(format!("Take {} failed: {message}", index + 1));
                failed_takes.push(FailedTake {
                    index,
                    error: message,
                });
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
    }

    if sounds.is_empty() {
        return Err(first_error.unwrap_or_else(|| "Generation failed".into()));
    }

    Ok(GenerationOutcome {
        sounds,
        warnings,
        failed_takes,
    })
}

fn process_result(bytes: &[u8], crop: Option<usize>) -> Result<(Audio, AudioProcessing)> {
    let audio = Audio::decode(bytes).map_err(|_| "Provider returned invalid WAV or MP3 audio")?;
    Ok(process_decoded_audio(audio, crop))
}

fn process_decoded_audio(mut audio: Audio, crop: Option<usize>) -> (Audio, AudioProcessing) {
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
        warnings: Vec::new(),
    };
    (audio, processing)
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
    report: &mut AudioProcessing,
) -> Result<Option<Audio>> {
    // 1. Tempo rate (only when project bar fitting is requested and sound is a rhythmic loop).
    if let Some(bpm) = request.beats_per_bar.and(request.hints.bpm)
        && analysis.kind == SoundKind::RhythmicLoop
    {
        report.source_bpm = analysis.tempo.first().map(|tempo| tempo.bpm);
        if let Some(source) = report.source_bpm {
            report.tempo_rate = bpm / source;
        }
    }

    // 2. Single-pass pitch fitting:
    //    - Only snap to scale when `fit_key` is explicitly true AND scale is not "free"/microtonal.
    //    - Add any intentional fractional `pitch_shift_semitones` warp.
    //    - Perform tempo-stretch + pitch-shift together in ONE `stretch_and_shift` call!
    let scale_shift = if request.fit_key {
        let fallback_key = request.hints.key.map(|k| k.to_string());
        let scale_str = match request.target_scale.as_deref() {
            Some(explicit) => {
                // If user explicitly set "free" / "microtonal", do not fall back to hints.key.
                parse_scale(explicit).map(|_| explicit)
            }
            None => fallback_key.as_deref(),
        };
        scale_str.map_or(0.0, |scale| scale_shift_semitones(analysis, scale))
    } else {
        0.0
    };
    let explicit_shift = request.options.pitch_shift_semitones.map_or(0.0, f64::from);
    let total_semitones = scale_shift + explicit_shift;
    if total_semitones.abs() >= 1e-4 {
        report.pitch_shift_cents = total_semitones * 100.0;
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

    // 3. Bar-aligned loop cutting (only when `loop_audio` AND `beats_per_bar` are active).
    //    If audio is shorter than 1 bar, warn and keep the trimmed take instead of failing!
    let Some(beats_per_bar) = request.beats_per_bar else {
        return Ok(fitted);
    };
    if !request.options.loop_audio {
        return Ok(fitted);
    }
    let bpm = request.hints.bpm.ok_or("Project fitting needs a tempo")?;
    let current = fitted.as_ref().unwrap_or(audio);
    let bar_seconds = beats_per_bar * 60.0 / bpm;
    let bars = (current.seconds() / bar_seconds).floor() as u32;
    if bars == 0 {
        report.warnings.push(format!(
            "Generated sound ({:.2} s) is shorter than one project bar ({bar_seconds:.2} s); kept trimmed take without loop cut",
            current.seconds()
        ));
        return Ok(fitted);
    }
    match cut_loop(current, 60.0 / bar_seconds, bars, 1).or_else(|error| {
        if bars > 1 {
            cut_loop(current, 60.0 / bar_seconds, bars - 1, 1)
        } else {
            Err(error)
        }
    }) {
        Ok(loop_audio) => {
            report.loop_cut_seconds = current.seconds() - loop_audio.seconds();
            Ok(Some(loop_audio))
        }
        Err(_) => {
            report.warnings.push(format!(
                "Could not cut a {bars}-bar loop at {bpm:.1} BPM; kept trimmed take"
            ));
            Ok(fitted)
        }
    }
}

fn resolve_fal_model(options: &GenerationOptions, has_audio_input: bool) -> Result<String> {
    let configured = if let Some(model) = options.fal_model.as_deref() {
        Some(model.trim().to_owned())
    } else {
        setting("FAL_MODEL")?.map(|m| m.trim().to_owned())
    };
    let model = match configured {
        Some(m) if !m.is_empty() => {
            if has_audio_input && m == FAL_DEFAULT_MODEL {
                FAL_AUDIO_TO_AUDIO_MODEL.to_owned()
            } else {
                m
            }
        }
        _ => {
            if has_audio_input {
                FAL_AUDIO_TO_AUDIO_MODEL.to_owned()
            } else {
                FAL_DEFAULT_MODEL.to_owned()
            }
        }
    };
    providers::validate_fal_model(&model)?;
    Ok(model)
}

fn validate(request: &GenerationRequest) -> Result<()> {
    let options = &request.options;
    let has_weighted = options
        .weighted_prompts
        .iter()
        .any(|(text, weight)| !text.trim().is_empty() && weight.is_finite());
    if request.prompt.trim().is_empty() && !has_weighted {
        return Err("A sound prompt is required".into());
    }
    if options
        .weighted_prompts
        .iter()
        .any(|(_, weight)| !weight.is_finite())
    {
        return Err("Weighted prompt weights must be finite numbers".into());
    }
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
    if options
        .strength
        .is_some_and(|n| !n.is_finite() || !(0.0..=1.0).contains(&n))
    {
        return Err("Strength must be between 0 and 1".into());
    }
    if options
        .blend_ratio
        .is_some_and(|n| !n.is_finite() || !(0.0..=1.0).contains(&n))
    {
        return Err("Blend ratio must be between 0 and 1".into());
    }
    if options
        .density
        .is_some_and(|n| !n.is_finite() || !(0.0..=1.0).contains(&n))
    {
        return Err("Lyria density must be between 0 and 1".into());
    }
    if options
        .brightness
        .is_some_and(|n| !n.is_finite() || !(0.0..=1.0).contains(&n))
    {
        return Err("Lyria brightness must be between 0 and 1".into());
    }
    if options
        .pitch_shift_semitones
        .is_some_and(|n| !n.is_finite() || !(-48.0..=48.0).contains(&n))
    {
        return Err("Pitch shift must be between -48 and 48 semitones".into());
    }
    if let Some(model) = options.fal_model.as_deref() {
        providers::validate_fal_model(model)?;
    }
    if let Shape::Transform { strength, .. } | Shape::Blend { strength, .. } = request.shape
        && !(0.0..=1.0).contains(&strength)
    {
        return Err("Transform and blend strength must be between 0 and 1".into());
    }
    Ok(())
}

fn provider_supports(provider: Provider, request: &GenerationRequest) -> bool {
    let o = &request.options;
    let audio_input = !matches!(
        request.shape,
        Shape::Text | Shape::Variations { source: None, .. }
    );
    let lyria_controls =
        o.density.is_some() || o.brightness.is_some() || !o.weighted_prompts.is_empty();
    let free_loop = o.loop_audio && request.beats_per_bar.is_none();
    let short_text = !audio_input && o.seconds.is_some_and(|n| n < 1.0);
    let long_audio = o.seconds.is_some_and(|n| n > 30.0);

    match provider {
        Provider::Stability => {
            !o.eleven_wav
                && o.prompt_influence.is_none()
                && o.fal_model.is_none()
                && !lyria_controls
                && !free_loop
                && !short_text
        }
        Provider::ElevenLabs => {
            !audio_input
                && !matches!(request.shape, Shape::Variations { .. })
                && o.seed.is_none()
                && o.steps.is_none()
                && o.cfg_scale.is_none()
                && o.fal_model.is_none()
                && !lyria_controls
                && !long_audio
        }
        Provider::Fal => {
            let fal_eleven = o
                .fal_model
                .as_deref()
                .is_some_and(|m| m.to_ascii_lowercase().contains("elevenlabs"));
            !o.eleven_wav
                && !lyria_controls
                && (o.prompt_influence.is_none() || fal_eleven)
                && (!free_loop || fal_eleven || request.provider == Provider::Fal)
                && (!short_text || fal_eleven || request.provider == Provider::Fal)
        }
        Provider::Lyria => {
            !audio_input
                && o.seed.is_none()
                && o.steps.is_none()
                && !o.eleven_wav
                && o.prompt_influence.is_none()
                && o.fal_model.is_none()
                && (!free_loop || request.provider == Provider::Lyria)
        }
        Provider::Auto => false,
    }
}

fn select_provider(
    request: &GenerationRequest,
    key_for: impl Fn(Provider) -> Result<Option<String>>,
) -> Result<(Provider, String)> {
    let o = &request.options;
    let candidates: Vec<Provider> = match request.provider {
        Provider::Auto => {
            let order: &[Provider] = if o.fal_model.is_some() {
                &[Provider::Fal]
            } else if o.density.is_some()
                || o.brightness.is_some()
                || !o.weighted_prompts.is_empty()
            {
                &[Provider::Lyria]
            } else {
                &[
                    Provider::Stability,
                    Provider::Fal,
                    Provider::ElevenLabs,
                    Provider::Lyria,
                ]
            };
            order
                .iter()
                .copied()
                .filter(|&p| provider_supports(p, request))
                .collect()
        }
        explicit => {
            if provider_supports(explicit, request) {
                vec![explicit]
            } else {
                vec![]
            }
        }
    };

    if candidates.is_empty() {
        return Err("No selected provider supports this combination of sound and options".into());
    }

    for &provider in &candidates {
        if provider == Provider::Stability && request.prompt.chars().count() > 10_000 {
            return Err("Stability prompts must be at most 10000 characters".into());
        }
        if let Some(key) = key_for(provider)? {
            return Ok((provider, key));
        }
    }
    Err(missing_key(&candidates))
}

fn prepare_source(
    shape: &Shape,
    options: &GenerationOptions,
) -> Result<(Option<Audio>, Vec<PathBuf>, Option<f32>)> {
    let (path, default_strength) = match shape {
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
            let ratio = options.blend_ratio.unwrap_or(0.5);
            let audio = blend_with_ratio(&Audio::read(first)?, &Audio::read(second)?, ratio)?;
            let effective_strength = options.strength.unwrap_or(*strength);
            return Ok((
                Some(audio),
                vec![first.clone(), second.clone()],
                Some(effective_strength),
            ));
        }
    };
    let effective_strength = options.strength.unwrap_or(default_strength);
    Ok((
        Some(Audio::read(path)?),
        vec![path.clone()],
        Some(effective_strength),
    ))
}

#[cfg(test)]
fn blend(a: &Audio, b: &Audio) -> Result<Audio> {
    blend_with_ratio(a, b, 0.5)
}

fn blend_with_ratio(a: &Audio, b: &Audio, ratio: f32) -> Result<Audio> {
    let (a, b) = (a.frames(), b.frames());
    let (a, b) = (&a[active_range(a, peak(a))], &b[active_range(b, peak(b))]);
    if a.is_empty() || b.is_empty() {
        return Err("Both blend sources must contain audible audio".into());
    }
    let (a_rms, b_rms) = (rms(a), rms(b));
    let ref_rms = a_rms.max(b_rms);
    let weight_b = f64::from(ratio.clamp(0.0, 1.0));
    let weight_a = 1.0 - weight_b;
    let a_gain = weight_a * ref_rms / a_rms;
    let b_gain = weight_b * ref_rms / b_rms;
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

fn missing_key(providers: &[Provider]) -> crate::Error {
    let path = KeyStore::config_path().map_or_else(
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

#[cfg(test)]
mod tests;
