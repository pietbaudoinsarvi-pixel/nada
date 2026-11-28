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
    /// Change an existing sound with Stable Audio.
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
        #[command(flatten)]
        output: GenerationArgs,
    },
    /// Use a hum or beatbox recording as the sketch for an instrument.
    Sketch {
        voice: PathBuf,
        instrument: String,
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
    /// auto, stability or elevenlabs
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
    /// Ask ElevenLabs for a looping sound.
    #[arg(long = "loop")]
    loop_audio: bool,
    /// Request ElevenLabs WAV at 44.1 kHz (Pro plan).
    #[arg(long)]
    wav: bool,
    #[arg(long)]
    prompt_influence: Option<f32>,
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
    let (prompt, shape, output) = match command {
        Command::Text { prompt, output } => (prompt, Shape::Text, output),
        Command::Transform {
            source,
            prompt,
            strength,
            output,
        } => (prompt, Shape::Transform { source, strength }, output),
        Command::Blend {
            first,
            second,
            prompt,
            strength,
            output,
        } => (
            prompt,
            Shape::Blend {
                first,
                second,
                strength,
            },
            output,
        ),
        Command::Sketch {
            voice,
            instrument,
            output,
        } => (instrument, Shape::Sketch { voice }, output),
        Command::Variations {
            prompt,
            source,
            count,
            output,
        } => (prompt, Shape::Variations { source, count }, output),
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
    request.options = GenerationOptions {
        seconds: output.seconds,
        seed: output.seed,
        steps: output.steps,
        cfg_scale: output.cfg_scale,
        loop_audio: output.loop_audio,
        eleven_wav: output.wav,
        prompt_influence: output.prompt_influence,
    };
    println!("{}", serde_json::to_string_pretty(&generate(&request)?)?);
    Ok(())
}

fn fitted_path(file: &Path) -> PathBuf {
    let mut name = file.file_stem().unwrap_or(file.as_os_str()).to_os_string();
    name.push("-fit.wav");
    file.with_file_name(name)
}
