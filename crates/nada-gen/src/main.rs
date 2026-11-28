use clap::{Args, Parser, Subcommand};
use nada_gen::{
    AnalysisHints, Audio, GenerationOptions, GenerationRequest, Key, Provider, Result, Shape,
    analyse, cut_loop, generate, stretch_and_shift, trim,
};
use std::num::{NonZeroU8, NonZeroU32};
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(version, about = "Generate and fit individual sounds for Nada")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Make a sound from a text prompt.
    Text {
        prompt: String,
        #[command(flatten)]
        output: GenerationArgs,
    },
    /// Change an existing sound with Stable Audio or fal.ai.
    Transform {
        source: PathBuf,
        prompt: String,
        #[arg(long, default_value_t = 0.5)]
        strength: f32,
        #[command(flatten)]
        output: GenerationArgs,
    },
    /// Align and level-match two sounds, then transform the mix.
    Blend {
        first: PathBuf,
        second: PathBuf,
        prompt: String,
        #[arg(long, default_value_t = 0.5)]
        strength: f32,
        /// Balance between first (0.0) and second (1.0) source.
        #[arg(long)]
        blend_ratio: Option<f32>,
        #[command(flatten)]
        output: GenerationArgs,
    },
    /// Use a hum or beatbox recording as the sketch for an instrument.
    Sketch {
        voice: PathBuf,
        instrument: String,
        /// Optional transform strength override (default 0.35).
        #[arg(long)]
        strength: Option<f32>,
        #[command(flatten)]
        output: GenerationArgs,
    },
    /// Generate a family of sounds with distinct seeds.
    Variations {
        prompt: String,
        /// Apply each seed at low strength to this input audio.
        #[arg(long)]
        source: Option<PathBuf>,
        #[arg(long, default_value = "3")]
        count: NonZeroU8,
        /// Optional transform strength override when --source is given (default 0.20).
        #[arg(long)]
        strength: Option<f32>,
        #[command(flatten)]
        output: GenerationArgs,
    },
    /// Measure a WAV or MP3 and print the results as JSON.
    Analyse {
        file: PathBuf,
        #[command(flatten)]
        hints: HintArgs,
    },
    /// Adjust tempo and pitch, trim a sound or extract a loop.
    Fit {
        file: PathBuf,
        /// Source tempo. When omitted with --to-bpm, it is estimated.
        #[arg(long)]
        from_bpm: Option<f64>,
        #[arg(long)]
        to_bpm: Option<f64>,
        #[arg(long, allow_negative_numbers = true, default_value_t = 0.0)]
        semitones: f64,
        #[arg(long, conflicts_with = "bars")]
        trim: bool,
        #[arg(long)]
        bars: Option<NonZeroU32>,
        #[arg(long, default_value = "4")]
        beats_per_bar: NonZeroU32,
        /// Destination WAV file. Defaults to FILE-fit.wav alongside the source.
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

#[derive(Args)]
struct GenerationArgs {
    #[arg(long)]
    name: String,
    /// Output directory for generated WAV files.
    #[arg(long, default_value = ".")]
    out: PathBuf,
    /// auto, stability, elevenlabs, fal or lyria
    #[arg(long, default_value = "auto")]
    provider: Provider,
    #[arg(long)]
    seconds: Option<f64>,
    #[arg(long)]
    seed: Option<u32>,
    #[arg(long)]
    steps: Option<u8>,
    #[arg(long)]
    cfg_scale: Option<f32>,
    /// Ask ElevenLabs for a looping sound or cut a bar-aligned loop.
    #[arg(long = "loop")]
    loop_audio: bool,
    /// Request ElevenLabs WAV at 44.1 kHz (Pro plan).
    #[arg(long)]
    wav: bool,
    #[arg(long)]
    prompt_influence: Option<f32>,
    /// Optional fal.ai model path (e.g. fal-ai/stable-audio-25).
    #[arg(long)]
    fal_model: Option<String>,
    /// Optional Lyria RealTime density steering (0..1).
    #[arg(long)]
    density: Option<f32>,
    /// Optional Lyria RealTime brightness steering (0..1).
    #[arg(long)]
    brightness: Option<f32>,
    /// Optional intentional pitch warp in fractional semitones (e.g. +3.37 or -7.5).
    #[arg(long, allow_negative_numbers = true)]
    pitch_shift: Option<f32>,
    /// Optional target scale for key fitting or Lyria steering (e.g. "D Dorian" or "free").
    #[arg(long)]
    target_scale: Option<String>,
    /// Snap generated pitch into --target-scale / --hint-key in a single pass.
    #[arg(long)]
    fit_key: bool,
    #[command(flatten)]
    hints: HintArgs,
}

#[derive(Args)]
struct HintArgs {
    #[arg(long)]
    hint_bpm: Option<f64>,
    /// Project key, for example "D minor".
    #[arg(long)]
    hint_key: Option<Key>,
}

impl From<HintArgs> for AnalysisHints {
    fn from(hints: HintArgs) -> Self {
        Self {
            bpm: hints.hint_bpm,
            key: hints.hint_key,
        }
    }
}

fn main() {
    if let Err(error) = run(Cli::parse().command) {
        eprintln!("nada-gen: {error}");
        std::process::exit(1);
    }
}

fn run(command: Command) -> Result<()> {
    let (prompt, shape, output, strength_override, blend_ratio) = match command {
        Command::Text { prompt, output } => (prompt, Shape::Text, output, None, None),
        Command::Transform {
            source,
            prompt,
            strength,
            output,
        } => (
            prompt,
            Shape::Transform { source, strength },
            output,
            None,
            None,
        ),
        Command::Blend {
            first,
            second,
            prompt,
            strength,
            blend_ratio,
            output,
        } => (
            prompt,
            Shape::Blend {
                first,
                second,
                strength,
            },
            output,
            None,
            blend_ratio,
        ),
        Command::Sketch {
            voice,
            instrument,
            strength,
            output,
        } => (instrument, Shape::Sketch { voice }, output, strength, None),
        Command::Variations {
            prompt,
            source,
            count,
            strength,
            output,
        } => (
            prompt,
            Shape::Variations { source, count },
            output,
            strength,
            None,
        ),
        Command::Analyse { file, hints } => {
            let audio = Audio::read(file)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&analyse(&audio, hints.into()))?
            );
            return Ok(());
        }
        Command::Fit {
            file,
            from_bpm,
            to_bpm,
            semitones,
            trim: trim_audio,
            bars,
            beats_per_bar,
            out,
        } => {
            if [from_bpm, to_bpm]
                .into_iter()
                .flatten()
                .any(|bpm| !bpm.is_finite() || bpm <= 0.0)
            {
                return Err("BPM must be finite and positive".into());
            }
            let mut audio = Audio::read(&file)?;
            if trim_audio {
                audio = trim(&audio);
            }
            let rate = if let Some(target) = to_bpm {
                let source = from_bpm
                    .or_else(|| {
                        analyse(
                            &audio,
                            AnalysisHints {
                                bpm: Some(target),
                                key: None,
                            },
                        )
                        .tempo
                        .first()
                        .map(|c| c.bpm)
                    })
                    .ok_or("Could not estimate the source tempo. Supply --from-bpm")?;
                target / source
            } else {
                1.0
            };
            if rate != 1.0 || semitones != 0.0 {
                audio = stretch_and_shift(&audio, rate, semitones)?;
            }
            if let Some(bars) = bars {
                let output_bpm = to_bpm
                    .or(from_bpm)
                    .ok_or("Loop extraction needs --to-bpm or --from-bpm")?;
                audio = cut_loop(&audio, output_bpm, bars.get(), beats_per_bar.get())?;
            }
            let out = out.unwrap_or_else(|| fitted_path(&file));
            audio
                .save_wav(&out)
                .map_err(|error| format!("Could not write {} ({error})", out.display()))?;
            println!("{}", out.display());
            return Ok(());
        }
    };

    let mut request = GenerationRequest::new(output.name, prompt, shape, output.out);
    request.provider = output.provider;
    request.hints = output.hints.into();
    request.target_scale = output.target_scale;
    request.fit_key = output.fit_key;
    request.options = GenerationOptions {
        seconds: output.seconds,
        seed: output.seed,
        steps: output.steps,
        cfg_scale: output.cfg_scale,
        loop_audio: output.loop_audio,
        eleven_wav: output.wav,
        prompt_influence: output.prompt_influence,
        strength: strength_override,
        blend_ratio,
        fal_model: output.fal_model,
        density: output.density,
        brightness: output.brightness,
        weighted_prompts: Vec::new(),
        pitch_shift_semitones: output.pitch_shift,
    };
    println!("{}", serde_json::to_string_pretty(&generate(&request)?)?);
    Ok(())
}

fn fitted_path(file: &Path) -> PathBuf {
    let mut name = file.file_stem().unwrap_or(file.as_os_str()).to_os_string();
    name.push("-fit.wav");
    file.with_file_name(name)
}
