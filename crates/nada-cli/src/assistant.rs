use clap::Parser;
use nada_agent::{Conversation, Event, Provider, SoundMode, SoundRequest};
use std::{
    ffi::OsString,
    io::{self, Write},
    num::NonZeroU8,
    path::Path,
};

pub(super) fn ask(dir: &Path, mut args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let prompt = args
        .next()
        .and_then(|arg| arg.into_string().ok())
        .filter(|prompt| !prompt.trim().is_empty())
        .ok_or("nada ask needs a nonempty UTF-8 prompt.")?;
    if args.next().is_some() {
        return Err("nada ask takes one prompt. Put it in quotes.".into());
    }
    let mut text_open = false;
    Conversation::default().ask(dir, &prompt, |event| {
        if text_open && !matches!(event, Event::Text(_)) {
            println!();
            text_open = false;
        }
        match event {
            Event::Text(text) => {
                print!("{text}");
                let _ = io::stdout().flush();
                text_open = !text.ends_with('\n');
            }
            Event::ToolStarted(line) | Event::ToolFinished(line) => eprintln!("{line}"),
            Event::Final(_) => {} // The final text has already streamed to stdout.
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
    })?;
    Ok(())
}

pub(super) fn sound(dir: &Path, args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let args = match SoundArgs::try_parse_from(std::iter::once("nada sound".into()).chain(args)) {
        Ok(args) => args,
        Err(error) if error.kind() == clap::error::ErrorKind::DisplayHelp => {
            print!("{error}");
            return Ok(());
        }
        Err(error) => return Err(error.to_string()),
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
    let sounds = nada_agent::sound(dir, request)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&sounds).map_err(|e| e.to_string())?
    );
    Ok(())
}

#[derive(Parser)]
#[command(
    about = "Generate sounds and add them to the project as one revision",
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
    #[arg(long, default_value = "auto")]
    provider: Provider,
    #[arg(long)]
    seed: Option<u32>,
}
