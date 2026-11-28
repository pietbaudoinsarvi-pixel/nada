mod assistant;
mod live;
mod measure;

use nada_core::{Engine, PROJECT_FILE, SAMPLE_RATE, Session};
use std::{
    env,
    ffi::OsString,
    fs,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

const USAGE: &str = "\
nada                       (open the studio)
nada new <dir>
nada check <dir>
nada describe
nada render <dir> -o <file.wav> [--start <beat>] [--end <beat>] [--track <name>]
nada play <dir> [--device <name>]
nada measure <dir>
nada ask <dir> \"<prompt>\"
nada sound <dir> <mode> <name> \"<prompt>\" [--help]
nada undo <dir>
nada redo <dir>

Beat zero is the beginning. Render includes start and excludes end.
Play loops the arrangement and its effect tail until Ctrl+C. Edit project.toml to hear changes.";

fn render_blocks(
    engine: &mut Engine,
    end: u64,
    mut consume: impl FnMut(&[[f32; 2]]) -> Result<(), String>,
) -> Result<(), String> {
    let mut buffer = [[0.0; 2]; 512];
    while engine.position() < end {
        let count = (end - engine.position()).min(buffer.len() as u64) as usize;
        engine.render(&mut buffer[..count]);
        consume(&buffer[..count])?;
    }
    Ok(())
}

#[derive(Default)]
struct RenderOptions {
    out: Option<PathBuf>,
    start: Option<f64>,
    end: Option<f64>,
    track: Option<String>,
}

impl RenderOptions {
    fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Self, String> {
        let mut options = Self::default();
        while let Some(arg) = args.next() {
            let flag = arg.to_str().ok_or("expected a render option")?;
            let value = args
                .next()
                .ok_or_else(|| format!("missing value for {flag}"))?;
            let beat = || {
                value
                    .to_str()
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|n| n.is_finite() && *n >= 0.0)
                    .ok_or_else(|| format!("{flag} requires a finite beat at or above 0"))
            };
            match flag {
                "-o" if options.out.is_none() => options.out = Some(value.into()),
                "--start" if options.start.is_none() => options.start = Some(beat()?),
                "--end" if options.end.is_none() => options.end = Some(beat()?),
                "--track" if options.track.is_none() => {
                    options.track = Some(
                        value
                            .into_string()
                            .map_err(|_| "expected UTF-8 track name")?,
                    )
                }
                _ => return Err(format!("unknown or repeated render option {flag}")),
            }
        }
        Ok(options)
    }
}

fn render(dir: &Path, options: RenderOptions) -> Result<(), String> {
    let out = options.out.ok_or("render requires -o <file.wav>")?;
    let session = Session::open(dir)?;
    if let Ok(existing) = out.canonicalize() {
        let sources = session.project.sounds.values().map(|s| dir.join(&s.file));
        for source in sources.chain(std::iter::once(dir.join(PROJECT_FILE))) {
            if source.canonicalize().is_ok_and(|path| path == existing) {
                return Err(format!(
                    "{} belongs to this project; choose another output",
                    out.display()
                ));
            }
        }
    }
    let mut engine = session.engine(options.track.as_deref())?;
    let start = engine.frames_at(options.start.unwrap_or(0.0));
    let end = options
        .end
        .map(|b| engine.frames_at(b))
        .unwrap_or_else(|| engine.duration());
    if end >= 1 << 53 || start >= 1 << 53 {
        return Err("start and end must fit below 2^53 timeline frames".into());
    }
    if end < start {
        return Err("render end must be at or after start".into());
    }
    // Hound writes RIFF, whose chunk lengths are 32-bit.
    if end - start > (u32::MAX as u64 - 128) / 8 {
        return Err("selected range exceeds the 4 GiB stereo float WAV limit".into());
    }
    if start < end {
        render_blocks(&mut engine, start, |_| Ok(()))?;
    }

    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    // Finish a complete WAV beside the destination before replacing an existing render.
    let temp = out.with_file_name(format!(".nada-render-{}.tmp", std::process::id()));
    let file = fs::File::create_new(&temp).map_err(|e| format!("{}: {e}", temp.display()))?;
    let write = || -> Result<(), String> {
        let mut buffer = BufWriter::new(file);
        let mut wav = hound::WavWriter::new(&mut buffer, spec).map_err(|e| e.to_string())?;
        render_blocks(&mut engine, if start == end { 0 } else { end }, |frames| {
            for sample in frames.iter().flatten() {
                wav.write_sample(*sample).map_err(|e| e.to_string())?;
            }
            Ok(())
        })?;
        wav.finalize().map_err(|e| e.to_string())?;
        buffer.flush().map_err(|e| e.to_string())?;
        fs::rename(&temp, &out).map_err(|e| e.to_string())
    };
    if let Err(e) = write() {
        let _ = fs::remove_file(&temp);
        return Err(format!("{}: {e}", out.display()));
    }
    println!(
        "Wrote {} frames at {} Hz to {}",
        end - start,
        SAMPLE_RATE,
        out.display()
    );
    Ok(())
}

fn run(mut args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let Some(command) = args.next() else {
        return nada_app::launch();
    };
    let command = command.to_str().ok_or(USAGE)?;
    match command {
        "describe" | "--help" | "-h" if args.next().is_none() => {
            if command == "describe" {
                println!("{}", nada_core::describe());
            } else {
                println!("{USAGE}");
            }
            return Ok(());
        }
        "new" | "check" | "render" | "play" | "measure" | "undo" | "redo" | "ask" | "sound" => {}
        _ => return Err(USAGE.into()),
    }
    let dir = PathBuf::from(
        args.next()
            .ok_or_else(|| format!("{command} requires <dir>"))?,
    );
    match command {
        "render" => return render(&dir, RenderOptions::parse(args)?),
        "ask" => return assistant::ask(&dir, args),
        "sound" => return assistant::sound(&dir, args),
        _ => {}
    }
    if command == "play" {
        let device = match args.next() {
            None => None,
            Some(flag) if flag == "--device" => Some(
                args.next()
                    .and_then(|s| s.into_string().ok())
                    .ok_or("--device requires a device name")?,
            ),
            _ => return Err("play accepts --device <name>".into()),
        };
        if args.next().is_some() {
            return Err(USAGE.into());
        }
        return live::play(&dir, device.as_deref());
    }
    if args.next().is_some() {
        return Err(format!("{command} takes one project directory"));
    }
    match command {
        "new" => nada_core::new_project(&dir),
        "check" => {
            let p = nada_core::load(&dir)?;
            println!(
                "Valid project: {} tracks, {} returns, {} sounds.",
                p.order.len(),
                p.returns.len(),
                p.sounds.len()
            );
            Ok(())
        }
        "measure" => measure::report(&Session::open(&dir)?),
        "undo" => nada_core::undo(&dir),
        "redo" => nada_core::redo(&dir),
        _ => unreachable!(),
    }
}

fn main() -> ExitCode {
    match run(env::args_os().skip(1)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_is_sample_identical_to_full_render_and_protects_project_file() {
        let dir = std::env::temp_dir().join(format!("nada-cli-crop-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        let text = r#"order = ["keys"]
[tracks.keys.instrument]
kind = "synth"
[[tracks.keys.clips]]
kind = "notes"
start_beats = 0
length_beats = 1
notes = "0 G3 1 1"
[[tracks.keys.fx]]
name = "echo"
kind = "delay"
params = { time_ms = 12, mix = 0.4 }
"#;
        fs::write(dir.join(PROJECT_FILE), text).unwrap();
        let full = dir.join("full.wav");
        let crop = dir.join("crop.wav");
        render(
            &dir,
            RenderOptions {
                out: Some(full.clone()),
                end: Some(1.0),
                ..Default::default()
            },
        )
        .unwrap();
        render(
            &dir,
            RenderOptions {
                out: Some(crop.clone()),
                start: Some(0.25),
                end: Some(0.75),
                track: Some("keys".into()),
            },
        )
        .unwrap();
        let samples = |path| {
            hound::WavReader::open(path)
                .unwrap()
                .into_samples::<f32>()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        };
        let full = samples(full);
        assert_eq!(samples(crop), full[12_000..36_000]);
        assert!(
            render(
                &dir,
                RenderOptions {
                    out: Some(dir.join(PROJECT_FILE)),
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert_eq!(fs::read_to_string(dir.join(PROJECT_FILE)).unwrap(), text);
    }
}
