mod assistant;
mod live;
mod measure;

use nada_core::{Engine, PROJECT_FILE, SAMPLE_RATE, Session};
use std::{
    env,
    ffi::OsString,
    fs,
    io::{BufWriter, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

const USAGE: &str = "\
nada                       (open the studio)
nada new <dir>
nada check <dir>
nada describe
nada render <dir> -o <file.wav> [--start <beat>] [--end <beat> | --tail auto] [--track <name>]
nada play <dir> [--device <name>]
nada devices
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
    auto_tail: bool,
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
                "--end" if options.end.is_none() && !options.auto_tail => {
                    options.end = Some(beat()?)
                }
                "--tail" if options.end.is_none() && !options.auto_tail && value == "auto" => {
                    options.auto_tail = true;
                }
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

fn trim_quiet_end(file: &mut fs::File, frames: u64) -> Result<(), String> {
    let trim = || -> Result<(), hound::Error> {
        file.rewind()?;
        let data = hound::WavReader::new(file)?.into_inner();
        let audio_start = data.stream_position()?;
        let data_bytes = frames * 8;
        let end = audio_start + data_bytes;
        // WAV chunk lengths exclude the chunk identifier and the size field.
        data.seek(SeekFrom::Start(4))?;
        data.write_all(&((end - 8) as u32).to_le_bytes())?;
        data.seek(SeekFrom::Start(audio_start - 4))?;
        data.write_all(&(data_bytes as u32).to_le_bytes())?;
        data.set_len(end)?;
        Ok(())
    };
    trim().map_err(|e| e.to_string())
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
    let auto_tail = options.auto_tail && engine.duration() != 0;
    let end = if auto_tail {
        start.max(engine.arrangement_end())
    } else {
        options
            .end
            .map_or_else(|| engine.duration(), |b| engine.frames_at(b))
    };
    if end >= 1 << 53 || start >= 1 << 53 {
        return Err("start and end must fit below 2^53 timeline frames".into());
    }
    if end < start {
        return Err("render end must be at or after start".into());
    }
    // Hound writes RIFF, whose chunk lengths are 32-bit.
    const MAX_WAV_FRAMES: u64 = (u32::MAX as u64 - 128) / 8;
    if end - start > MAX_WAV_FRAMES {
        return Err("selected range exceeds the 4 GiB stereo float WAV limit".into());
    }
    let quiet_frames = auto_tail.then(|| engine.tail_quiet_frames());
    if start < end || auto_tail {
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
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&temp)
        .map_err(|e| format!("{}: {e}", temp.display()))?;
    let write = || -> Result<u64, String> {
        let mut buffer = BufWriter::new(file);
        let mut wav = hound::WavWriter::new(&mut buffer, spec).map_err(|e| e.to_string())?;
        let mut write_frames = |frames: &[[f32; 2]]| {
            for sample in frames.iter().flatten() {
                wav.write_sample(*sample).map_err(|e| e.to_string())?;
            }
            Ok(())
        };
        render_blocks(
            &mut engine,
            if start == end { 0 } else { end },
            &mut write_frames,
        )?;
        let mut trim = 0;
        if let Some(quiet_frames) = quiet_frames {
            let mut buffer = [[0.; 2]; 512];
            let mut quiet = 0;
            let mut remaining = MAX_WAV_FRAMES - (end - start);
            while quiet < quiet_frames {
                if remaining == 0 {
                    return Err("tail did not become quiet before the 4 GiB WAV limit".into());
                }
                let n = (remaining.min(buffer.len() as u64)) as usize;
                let pending = engine.tail_pending();
                engine.render(&mut buffer[..n]);
                let mut count = n;
                for (i, frame) in buffer[..n].iter().enumerate() {
                    // -80 dBFS peak. Quiet between echoes is included in the WAV.
                    if pending || frame.iter().any(|x| x.abs() >= 0.0001) {
                        quiet = 0;
                    } else {
                        quiet += 1;
                        if quiet >= quiet_frames {
                            count = i + 1;
                            break;
                        }
                    }
                }
                write_frames(&buffer[..count])?;
                remaining -= count as u64;
            }
            // A long echo interval is needed to confirm silence. Keep only a
            // quarter second of that final quiet interval in the finished WAV.
            trim = quiet.saturating_sub(u64::from(SAMPLE_RATE) / 4);
        }
        let written = u64::from(wav.duration()) - trim;
        wav.finalize().map_err(|e| e.to_string())?;
        buffer.flush().map_err(|e| e.to_string())?;
        if trim != 0 {
            trim_quiet_end(buffer.get_mut(), written)?;
        }
        drop(buffer);
        fs::rename(&temp, &out).map_err(|e| e.to_string())?;
        Ok(written)
    };
    let written = match write() {
        Ok(n) => n,
        Err(e) => {
            let _ = fs::remove_file(&temp);
            return Err(format!("{}: {e}", out.display()));
        }
    };
    println!(
        "Wrote {} frames at {} Hz to {}",
        written,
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
        "devices" if args.next().is_none() => {
            let devices = nada_core::live::devices()?;
            for (title, list) in [("Outputs", devices.outputs), ("Inputs", devices.inputs)] {
                println!("{title} (besides the system default)");
                for device in list {
                    println!("  {}    {}", device.name, device.id);
                }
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

    struct TestDir(PathBuf);
    impl TestDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("nada-cli-{name}-{}", std::process::id()));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn crop_is_sample_identical_to_full_render_and_protects_project_file() {
        let temp = TestDir::new("crop");
        let dir = &temp.0;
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
            dir,
            RenderOptions {
                out: Some(full.clone()),
                end: Some(1.0),
                ..Default::default()
            },
        )
        .unwrap();
        render(
            dir,
            RenderOptions {
                out: Some(crop.clone()),
                start: Some(0.25),
                end: Some(0.75),
                track: Some("keys".into()),
                ..Default::default()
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
                dir,
                RenderOptions {
                    out: Some(dir.join(PROJECT_FILE)),
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert_eq!(fs::read_to_string(dir.join(PROJECT_FILE)).unwrap(), text);
    }

    #[test]
    fn automatic_tail_waits_through_silence_for_a_late_echo() {
        let temp = TestDir::new("tail");
        let dir = &temp.0;
        fs::write(
            dir.join(PROJECT_FILE),
            r#"
order=['keys']
[tracks.keys.instrument]
kind='synth'
params={attack_ms=0,release_ms=0,wave_a='sine',osc_mix=0}
[[tracks.keys.clips]]
kind='notes'
start_beats=0
length_beats=0.25
notes='0 G3 0.02 1'
[[tracks.keys.fx]]
name='echo'
kind='delay'
params={sync=false,time_ms=3000,feedback=0,mix=1}
"#,
        )
        .unwrap();
        let output = dir.join("auto.wav");
        run([
            "render".into(),
            dir.as_os_str().to_owned(),
            "-o".into(),
            output.as_os_str().to_owned(),
            "--tail".into(),
            "auto".into(),
        ]
        .into_iter())
        .unwrap();
        let samples: Vec<_> = hound::WavReader::open(output)
            .unwrap()
            .into_samples::<f32>()
            .map(Result::unwrap)
            .collect();
        let end = samples.len() / 2;
        let echo = 3 * SAMPLE_RATE as usize;
        assert!(samples[..echo * 2].iter().all(|x| *x == 0.));
        assert!(
            samples[echo * 2..(echo + 1000) * 2]
                .iter()
                .any(|x| x.abs() > 0.1)
        );
        assert!(
            (echo + SAMPLE_RATE as usize / 4..echo + SAMPLE_RATE as usize / 4 + 2000)
                .contains(&end),
            "{end}"
        );
    }
}
