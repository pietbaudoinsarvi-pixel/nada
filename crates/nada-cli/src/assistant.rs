use clap::Parser;
use nada_agent::{
    AskOptions, AssistantProvider, Boldness, Conversation, Direction, Event, Provider, SoundMode,
    SoundOptions, SoundRequest, Update,
};
use std::{ffi::OsString, num::NonZeroU8, path::Path};

pub(super) fn ask(dir: &Path, args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let Some(args) = parse_args::<AskArgs>("nada ask", args)? else {
        return Ok(());
    };
    if args.prompt.trim().is_empty() {
        return Err("nada ask needs a nonempty UTF-8 prompt.".into());
    }
    let direction = Direction {
        provider: args.provider,
        boldness: args.boldness,
        preview_only: args.preview,
        ..Direction::default()
    };
    let options = AskOptions {
        model: args.model.as_deref(),
        ..AskOptions::default()
    };
    let mut thinking = false;
    let outcome = Conversation::default().ask_directed(
        dir,
        &args.prompt,
        options,
        &direction,
        nada_agent::generate_sound,
        |update| match update {
            Update::Thinking(_) if !thinking => {
                eprintln!("[thinking]");
                thinking = true;
            }
            Update::Thinking(_) => {}
            Update::Event(event) => {
                thinking = false;
                match event {
                    Event::Text(_) | Event::Final(_) => {}
                    Event::ToolStarted(line) | Event::ToolFinished(line) => eprintln!("{line}"),
                    Event::Usage(usage) => {
                        let cost = usage
                            .cost_usd
                            .map_or_else(|| "price unknown".into(), |usd| format!("USD ${usd:.6}"));
                        eprintln!(
                            "Tokens: {} input, {} output, {} cache write, {} cache read. {cost}.",
                            usage.input_tokens,
                            usage.output_tokens,
                            usage.cache_creation_input_tokens,
                            usage.cache_read_input_tokens
                        );
                    }
                }
            }
        },
    )?;
    if let Some(pending) = outcome.pending {
        for line in &pending.diff.summary_lines {
            eprintln!("[preview] {line}");
        }
        pending.discard();
    }
    if !outcome.answer.is_empty() {
        println!("{}", outcome.answer);
    }
    Ok(())
}

fn parse_args<T: Parser>(
    command: &str,
    args: impl Iterator<Item = OsString>,
) -> Result<Option<T>, String> {
    match T::try_parse_from(std::iter::once(command.into()).chain(args)) {
        Ok(args) => Ok(Some(args)),
        Err(error) if error.kind() == clap::error::ErrorKind::DisplayHelp => {
            print!("{error}");
            Ok(None)
        }
        Err(error) => Err(error.to_string()),
    }
}

#[derive(Parser)]
#[command(
    about = "Direct the Nada Shesha AI creative director on a project",
    override_usage = "nada ask <dir> <prompt> [options]"
)]
struct AskArgs {
    prompt: String,
    #[arg(
        long,
        default_value = "auto",
        value_name = "auto|anthropic|gemini|openai"
    )]
    provider: AssistantProvider,
    #[arg(long, default_value = "bold", value_name = "subtle|bold|strange")]
    boldness: Boldness,
    #[arg(long, value_name = "id")]
    model: Option<String>,
    /// Print proposed changes and discard the draft.
    #[arg(long)]
    preview: bool,
}

pub(super) fn sound(dir: &Path, args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let Some(args) = parse_args::<SoundArgs>("nada sound", args)? else {
        return Ok(());
    };
    let request = SoundRequest {
        mode: args.mode,
        name: args.name,
        prompt: args.prompt,
        seconds: args.seconds,
        loop_audio: args.loop_audio,
        sources: args.sources,
        strength: args.strength,
        count: args.count,
        provider: args.provider,
        seed: args.seed,
    };
    let options = SoundOptions {
        fit_key: args.fit_key.then_some(true),
        blend_ratio: args.blend_ratio,
        density: args.density,
        brightness: args.brightness,
        pitch_shift_semitones: args.pitch_shift,
    };
    let sounds = nada_agent::sound_with_options(dir, request, options)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&sounds).map_err(|e| e.to_string())?
    );
    Ok(())
}

#[derive(Parser)]
#[command(
    about = "Generate sounds for Nada Shesha and add them to the project as one revision",
    override_usage = "nada sound <dir> <mode> <name> <prompt> [options]"
)]
struct SoundArgs {
    /// text, transform, blend, sketch or variations
    mode: SoundMode,
    name: String,
    prompt: String,
    #[arg(long)]
    seconds: Option<f64>,
    /// Fit the result to a whole number of bars at the project tempo.
    #[arg(long = "loop")]
    loop_audio: bool,
    /// A name in [sounds]. Supply twice for blend; use a recorded sound for sketch.
    #[arg(long = "source")]
    sources: Vec<String>,
    #[arg(long)]
    strength: Option<f32>,
    #[arg(long)]
    count: Option<NonZeroU8>,
    #[arg(
        long,
        default_value = "auto",
        value_name = "auto|stability|elevenlabs|fal|lyria"
    )]
    provider: Provider,
    #[arg(long)]
    seed: Option<u32>,
    /// Blend balance from 0 (first source) to 1 (second source).
    #[arg(long)]
    blend_ratio: Option<f32>,
    /// Lyria musical density from 0 to 1.
    #[arg(long)]
    density: Option<f32>,
    /// Lyria timbral brightness from 0 to 1.
    #[arg(long)]
    brightness: Option<f32>,
    /// Warp pitch by a fractional number of semitones (-48 to 48).
    #[arg(long, allow_negative_numbers = true)]
    pitch_shift: Option<f32>,
    /// Fit the result to the project key.
    #[arg(long)]
    fit_key: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ask_accepts_direction_flags_around_the_prompt() {
        let args = AskArgs::try_parse_from([
            "nada ask",
            "--provider",
            "gemini",
            "Take this further",
            "--boldness",
            "strange",
            "--model",
            "gemini-2.5-flash",
            "--preview",
        ])
        .unwrap();
        assert_eq!(args.prompt, "Take this further");
        assert_eq!(args.provider, AssistantProvider::Gemini);
        assert_eq!(args.boldness, Boldness::Strange);
        assert_eq!(args.model.as_deref(), Some("gemini-2.5-flash"));
        assert!(args.preview);
    }

    #[test]
    fn ask_rejects_empty_prompt_and_accepts_help() {
        let err = ask(Path::new("."), ["   ".into()].into_iter()).unwrap_err();
        assert!(err.contains("nonempty UTF-8 prompt"), "{err}");
        ask(Path::new("."), ["--help".into()].into_iter()).unwrap();
        sound(Path::new("."), ["--help".into()].into_iter()).unwrap();
    }
}
