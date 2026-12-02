mod assistant;
mod library;
mod live;
mod measure;
mod orbit;
mod space;
mod yoga;

use nada_core::{
    Engine, SAMPLE_RATE, Session,
    export::{BitDepth, ExportOptions, ExportResult, TailMode, export_all_stems, export_wav},
};
use std::{
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

const USAGE: &str = "\
Nada Shesha · Sounds from another universe

nada                       (open the studio)
nada new <dir>
nada journey <dir> <1..7 | 1a..7b> [--finished]
nada check <dir>
nada plan <dir|project.toml>
nada validate-action <action.json>
nada apply-action <dir|project.toml> <action.json>  (apply a plan and its agreed key/tempo)
nada describe
nada shruti <dir> [--tuning <12tet|22_shruti|just_5>] [--raga <slug>] [--ascent <0..1>]
nada tanpura <dir> [--on|--off] [--string <sa_pa|sa_ma|sa_ni>] [--jawari <0..1>] [--track]
nada sadhana <dir> [--start <0..1>] [--peak <0..1>]
nada library <list|show|save|save-sample|load|patch|delete> [--help]
nada render <dir> (-o <file.wav> [--track <name>] | --stems <DIR>)
                  [--start <beat>] [--end <beat> | --tail <auto|seconds>]
                  [--bits <16|24|32>] [--rate <44100|48000|96000>] [--normalize <dB>]
nada play <dir> [--device <name>]
nada devices
nada measure <dir>
nada compass <dir>
nada balance <dir>
nada chant <dir> <vikara|vislesana|vikarsana|abhyasa|virama|stobha|parvan> [--school <school>] [--track <name>]
nada feel <dir> [--preset <adem|hand|zang|adem_zang>]
nada motif <dir> [--track <name>] --op <mirror|reverse|double|half>
nada orbit <dir> [--track <name>] [--ratio 34|345|579|4567|phi] [--converge -1..1] [--density 0..1] [--collision 0..1]
nada space <dir> <track> [--angle -180..180] [--height -60..90] [--distance 0.25..12] [--orbit 0..1] [--doppler 0..1]
                         [--preset oor|voor|achter|boven|rondom] [--off] [--listen koptelefoon|speakers]
nada room <dir> [--feel <hout|zaal|mist|gramageya|aranyageya>] [--amount <0.15..1.0>]
nada arrange <dir> [--shape <rustige_reis|band|spiraal|samaveda>]
nada finish <dir> [--style <streaming|club|vinyl|cinema>]
nada master <dir> [--style <streaming|club|vinyl|cinema>]
nada distill <dir> <sound> [--track <name>]
nada cadence <dir> (<sound>|osho|sadhguru|maharishi) [--mode <pauses-to-tide|kala|bansuri|guitar|drone|bed|ghost-kala>]
nada warp <dir> <0..1|off> [--bars <1..256>] [--invert <track>] [--follow <track>]
nada link <dir> <from> <to> [--sound <0..1>] [--cadence <0..1>] [--both] [--remove]
nada field <dir> [--gravity <0..1>] [--orbit <track|all> <0..1>]
nada rig <dir> (<emo-wall|facgce|analog-wall> | chop <sound>)
nada songkit list
nada songkit blend <dir> <kit1> [kit2] [kit3]
nada songkit drape <dir> <kit>
nada perc <dir> <indian|swarm|western|alien>
nada rave <dir> <sound_a> <sound_b> [--ratio <0..1>] [--evolve] [--model <model.ts>]
nada ask <dir> \"<prompt>\" [--provider <auto|anthropic|gemini|openai|agy>]
               [--boldness <subtle|bold|strange>] [--model <id>] [--klankreis] [--preview]
nada sound <dir> <mode> <name> \"<prompt>\" [--help]
nada undo <dir>
nada redo <dir>

Beat zero is the beginning. Render includes start and excludes end.
Render defaults to 32-bit float at 48000 Hz.
Play loops the arrangement and its effect tail until Ctrl+C. Edit project.toml to hear changes.";

#[derive(Default)]
struct RenderOptions {
    out: Option<PathBuf>,
    stems: Option<PathBuf>,
    start: Option<f64>,
    end: Option<f64>,
    track: Option<String>,
    tail: Option<TailMode>,
    bits: Option<BitDepth>,
    rate: Option<u32>,
    normalize: Option<f32>,
}

impl RenderOptions {
    fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Self, String> {
        let mut options = Self::default();
        while let Some(arg) = args.next() {
            let flag = arg.to_str().ok_or("expected a render option")?;
            let known = matches!(
                flag,
                "-o" | "--stems"
                    | "--start"
                    | "--end"
                    | "--tail"
                    | "--track"
                    | "--bits"
                    | "--rate"
                    | "--normalize"
            );
            if !known {
                return Err(format!("unknown render option {flag}"));
            }
            let value = args
                .next()
                .ok_or_else(|| format!("missing value for {flag}"))?;
            let number = || value.to_str().and_then(|s| s.parse::<f64>().ok());
            let beat = || {
                number()
                    .filter(|n| n.is_finite() && *n >= 0.0)
                    .ok_or_else(|| format!("{flag} requires a finite beat at or above 0"))
            };
            match flag {
                "-o" if options.out.is_none() => options.out = Some(value.into()),
                "--stems" if options.stems.is_none() => options.stems = Some(value.into()),
                "--start" if options.start.is_none() => options.start = Some(beat()?),
                "--end" if options.end.is_none() => options.end = Some(beat()?),
                "--tail" if options.tail.is_none() => {
                    options.tail = Some(if value == "auto" {
                        TailMode::Auto
                    } else {
                        let seconds = number()
                            .filter(|n| (0.0..=600.0).contains(n))
                            .ok_or("--tail requires auto or seconds in 0..=600")?;
                        TailMode::Fixed(seconds as f32)
                    });
                }
                "--track" if options.track.is_none() => {
                    options.track = Some(
                        value
                            .into_string()
                            .map_err(|_| "expected UTF-8 track name")?,
                    );
                }
                "--bits" if options.bits.is_none() => {
                    options.bits = Some(match value.to_str() {
                        Some("16") => BitDepth::Int16,
                        Some("24") => BitDepth::Int24,
                        Some("32") => BitDepth::Float32,
                        _ => return Err("--bits requires 16, 24 or 32".into()),
                    });
                }
                "--rate" if options.rate.is_none() => {
                    options.rate = Some(match value.to_str() {
                        Some("44100") => 44_100,
                        Some("48000") => 48_000,
                        Some("96000") => 96_000,
                        _ => return Err("--rate requires 44100, 48000 or 96000".into()),
                    });
                }
                "--normalize" if options.normalize.is_none() => {
                    let db = number()
                        .filter(|n| (-60.0..=0.0).contains(n))
                        .ok_or("--normalize requires dBFS in -60..=0")?;
                    options.normalize = Some(db as f32);
                }
                _ => return Err(format!("repeated render option {flag}")),
            }
        }
        if options.end.is_some() && options.tail.is_some() {
            return Err("--end and --tail cannot be used together".into());
        }
        Ok(options)
    }
}

// Pick the legacy CLI auto-tail endpoint, including its quarter-second exit pad.
// The core exporter handles the final render, output format and atomic write.
fn auto_tail_end(engine: &mut Engine, body_end: u64, limit: u64) -> Result<u64, String> {
    let mut buffer = [[0.0; 2]; 512];
    while engine.position() < body_end {
        let count = (body_end - engine.position()).min(buffer.len() as u64) as usize;
        engine.render(&mut buffer[..count]);
    }
    let quiet_needed = engine.tail_quiet_frames();
    let mut quiet = 0;
    while engine.position() < limit {
        let position = engine.position();
        let count = (limit - position).min(buffer.len() as u64) as usize;
        let pending = engine.tail_pending();
        engine.render(&mut buffer[..count]);
        for (i, frame) in buffer[..count].iter().enumerate() {
            if pending || frame.iter().any(|sample| sample.abs() >= 0.0001) {
                quiet = 0;
            } else {
                quiet += 1;
                if quiet >= quiet_needed {
                    let end = position + i as u64 + 1;
                    return Ok(end - quiet.saturating_sub(u64::from(SAMPLE_RATE) / 4));
                }
            }
        }
    }
    Err("tail did not become quiet before the 4 GiB WAV limit".into())
}

fn render(dir: &Path, options: RenderOptions) -> Result<(), String> {
    let stems = options.stems.as_deref();
    let out = options.out.as_deref();
    match (out, stems) {
        (None, None) => return Err("render requires -o <file.wav> or --stems <DIR>".into()),
        (Some(_), Some(_)) => return Err("-o and --stems cannot be used together".into()),
        (_, Some(_)) if options.track.is_some() => {
            return Err("--track selects one track and cannot be used with --stems".into());
        }
        (Some(out_path), None) if out_path.is_dir() => {
            return Err(format!(
                "{} is a directory; supply a WAV file path for -o",
                out_path.display()
            ));
        }
        (None, Some(stems_dir)) if stems_dir.is_file() => {
            return Err(format!(
                "{} is a file; supply a directory path for --stems",
                stems_dir.display()
            ));
        }
        _ => {}
    }
    let session = Session::open(dir)?;
    if let Some(out_path) = out {
        nada_core::export::ensure_safe_export_target(&session, out_path)?;
    }
    if let Some(stems_dir) = stems {
        if stems_dir.as_os_str().is_empty() {
            return Err("invalid stem export directory".into());
        }
        nada_core::export::ensure_safe_export_target(
            &session,
            &stems_dir.join("__stem_probe__.wav"),
        )?;
        for name in &session.project.order {
            nada_core::export::ensure_safe_export_target(
                &session,
                &stems_dir.join(format!("{name}.wav")),
            )?;
        }
    }

    let mut engine = session.engine(options.track.as_deref())?;
    let start = options.start.map_or(0, |beat| engine.frames_at(beat));
    let mut tail = options.tail.unwrap_or(TailMode::Fixed(0.0));
    let mut end = match options.tail {
        None => options
            .end
            .map_or_else(|| engine.duration(), |beat| engine.frames_at(beat)),
        Some(TailMode::Auto) if engine.duration() == 0 => {
            tail = TailMode::Fixed(0.0);
            0
        }
        Some(TailMode::Auto) => engine.arrangement_end().max(start),
        Some(TailMode::Fixed(_)) => engine.arrangement_end(),
    };
    if end >= 1 << 53 || start >= 1 << 53 {
        return Err("start and end must fit below 2^53 timeline frames".into());
    }
    if end < start {
        return Err("render end must be at or after start".into());
    }
    let empty_initial = start == end && tail == TailMode::Fixed(0.0);
    let max_preroll = engine
        .arrangement_end()
        .saturating_add(600 * u64::from(SAMPLE_RATE));
    if !empty_initial && start > max_preroll {
        return Err("render start exceeds maximum allowed timeline span".into());
    }
    let bit_depth = options.bits.unwrap_or(BitDepth::Float32);
    let sample_rate = options.rate.unwrap_or(SAMPLE_RATE);
    let bytes_per_frame = match bit_depth {
        BitDepth::Int16 => 4,
        BitDepth::Int24 => 6,
        BitDepth::Float32 => 8,
    };
    // Bound both the core render buffer (stereo f32) and the output RIFF size.
    let wav_limit = u64::from(u32::MAX) - 128;
    let max_core_frames = wav_limit / 8;
    let max_frames = max_core_frames
        .min(wav_limit / bytes_per_frame * u64::from(SAMPLE_RATE) / u64::from(sample_rate));
    if !empty_initial && (start > max_core_frames || end > max_core_frames) {
        return Err("selected range exceeds the 4 GiB WAV limit".into());
    }
    let extra = match tail {
        TailMode::Fixed(seconds) => (f64::from(seconds) * f64::from(SAMPLE_RATE)).round() as u64,
        TailMode::Auto if stems.is_some() => 30 * u64::from(SAMPLE_RATE),
        TailMode::Auto => 0,
    };
    if end - start + extra > max_frames {
        return Err("selected range exceeds the 4 GiB WAV limit".into());
    }
    if tail == TailMode::Auto && out.is_some() {
        end = auto_tail_end(
            &mut engine,
            end,
            start.saturating_add(max_frames).min(max_core_frames),
        )?;
        tail = TailMode::Fixed(0.0);
    }

    let beat_at =
        |frame| frame as f64 / (60.0 * f64::from(SAMPLE_RATE) / session.project.tempo_bpm);
    // An empty range needs no preroll, even when its endpoints are far along the timeline.
    let empty = start == end && tail == TailMode::Fixed(0.0);
    let export = ExportOptions {
        bit_depth,
        sample_rate,
        start_beats: Some(beat_at(if empty { 0 } else { start })),
        end_beats: Some(beat_at(if empty { 0 } else { end })),
        tail_mode: tail,
        normalize_peak_db: options.normalize,
        track: options.track,
    };
    let report = |result: ExportResult| {
        println!(
            "Wrote {} frames at {} Hz to {}",
            result.frames,
            result.sample_rate,
            result.path.display()
        );
    };
    if let Some(out) = out {
        report(export_wav(&session, out, &export, None)?);
    }
    if let Some(stems) = stems {
        for result in export_all_stems(&session, stems, &export, None)? {
            report(result);
        }
    }
    Ok(())
}

fn read_action(path: &Path) -> Result<nada_agent::StudioAction, String> {
    let input = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    nada_agent::StudioAction::parse_json(&input)
}

fn run(mut args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let Some(command) = args.next() else {
        return nada_app::launch();
    };
    let command = command.to_str().ok_or(USAGE)?;
    match command {
        "library" => return library::run(args),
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
        "validate-action" => {
            let path = args
                .next()
                .ok_or("validate-action requires <action.json>")?;
            if path == "--help" || path == "-h" {
                println!("{USAGE}");
                return Ok(());
            }
            if args.next().is_some() {
                return Err("validate-action takes one action file".into());
            }
            read_action(Path::new(&path))?;
            println!("{}", serde_json::json!({"valid":true}));
            return Ok(());
        }
        "songkit" => {
            let sub = args
                .next()
                .and_then(|s| s.into_string().ok())
                .ok_or("songkit requires 'list', 'blend', or 'drape'")?;
            match sub.as_str() {
                "list" => {
                    if args.next().is_some() {
                        return Err("songkit list takes no extra arguments".into());
                    }
                    println!(
                        "Songkits ({} mixable neural artist/style DNA profiles):",
                        nada_core::songkits::SongKitId::ALL.len()
                    );
                    for id in nada_core::songkits::SongKitId::ALL {
                        let p = nada_core::songkits::profile(id);
                        println!(
                            "  {:28} {} · {} ({}, {:.0} BPM, {})",
                            id.slug(),
                            p.title,
                            p.artist,
                            p.style_tag,
                            p.tempo_bpm,
                            p.key
                        );
                    }
                    println!("\nCurated multi-kit blends:");
                    for combo in nada_core::songkits::curated_blends() {
                        let slugs: Vec<&str> = combo.slots.iter().map(|(k, _)| k.slug()).collect();
                        println!("  {}  [{}]", combo.title, slugs.join(" + "));
                    }
                    return Ok(());
                }
                "blend" => {
                    let dir = PathBuf::from(
                        args.next()
                            .ok_or("songkit blend requires <dir> <kit1> [kit2] [kit3]")?,
                    );
                    let mut raw_kits = Vec::new();
                    for arg in args {
                        let s = arg
                            .into_string()
                            .map_err(|_| "expected UTF-8 Songkit name")?;
                        raw_kits.push(s);
                    }
                    if raw_kits.is_empty() || raw_kits.len() > 3 {
                        return Err("songkit blend requires 1 to 3 Songkit slugs or names".into());
                    }
                    let mut slots = Vec::new();
                    for raw in &raw_kits {
                        let id = nada_core::songkits::SongKitId::parse(raw).ok_or_else(|| {
                            format!(
                                "unknown Songkit {raw:?}; run `nada songkit list` to see all {}",
                                nada_core::songkits::SongKitId::ALL.len()
                            )
                        })?;
                        if !slots.iter().any(|(k, _)| *k == id) {
                            let layers = match slots.len() {
                                0 => nada_core::songkits::InfluenceLayers::ALL,
                                1 => nada_core::songkits::InfluenceLayers::LEAD_AND_VOCAL,
                                _ => nada_core::songkits::InfluenceLayers::RHYTHM_AND_FX,
                            };
                            slots.push((id, layers));
                        }
                    }
                    let mut last_report = None;
                    for attempt in 0..3 {
                        let path = dir.join(nada_core::PROJECT_FILE);
                        let original = fs::read_to_string(&path)
                            .map_err(|e| format!("{}: {e}", path.display()))?;
                        let session = Session::from_text(&dir, &original)?;
                        let mut project = session.project;
                        let report =
                            nada_core::songkits::blend_songkits(&mut project, &slots, true);
                        let text = project.to_text()?;
                        match nada_core::commit_if_current(&dir, &original, &text) {
                            Ok(()) => {
                                last_report = Some(report);
                                break;
                            }
                            Err(e) if attempt < 2 && e.contains("changed since it was read") => {
                                continue;
                            }
                            Err(e) => return Err(e),
                        }
                    }
                    let report =
                        last_report.ok_or("project.toml kept changing concurrently; retry")?;
                    println!(
                        "Blended {} Songkit(s): added {} tracks ({}), {} Field links · {:.0} BPM · {}.",
                        slots.len(),
                        report.tracks_added.len(),
                        report.tracks_added.join(", "),
                        report.links_added,
                        report.tempo_bpm,
                        report.key
                    );
                    if !report.arya_prompts.is_empty() {
                        println!("Arya/Lyria sample prompts:");
                        for prompt in &report.arya_prompts {
                            println!("  - {prompt}");
                        }
                    }
                    return Ok(());
                }
                "drape" => {
                    use nada_core::songkits::SongKitId;
                    let dir =
                        PathBuf::from(args.next().ok_or("songkit drape requires <dir> <kit>")?);
                    let name = args
                        .next()
                        .and_then(|name| name.into_string().ok())
                        .ok_or("songkit drape requires a Songkit name or slug")?;
                    if args.next().is_some() {
                        return Err("songkit drape takes exactly one Songkit".into());
                    }
                    let id = SongKitId::parse(&name).ok_or_else(|| {
                        format!("unknown Songkit {name:?}; run `nada songkit list`")
                    })?;
                    let path = dir.join(nada_core::PROJECT_FILE);
                    let original = fs::read_to_string(&path)
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                    let draped = nada_agent::drape_songkit_text(&original, id, 1.0)?;
                    nada_core::commit_if_current(&dir, &original, &draped)?;
                    println!("Draped {} over the whole project.", id.slug());
                    return Ok(());
                }
                "--help" | "-h" => {
                    println!("{USAGE}");
                    return Ok(());
                }
                _ => {
                    return Err(format!(
                        "unknown songkit subcommand {sub:?}; use 'list', 'blend', or 'drape'"
                    ));
                }
            }
        }
        "new" | "journey" | "check" | "render" | "play" | "measure" | "compass" | "balance"
        | "room" | "orbit" | "space" | "arrange" | "finish" | "master" | "distill" | "cadence"
        | "warp" | "link" | "field" | "rig" | "perc" | "rave" | "undo" | "redo" | "ask"
        | "sound" | "plan" | "apply-action" | "shruti" | "tanpura" | "sadhana" | "feel"
        | "motif" | "chant" => {}
        _ => return Err(USAGE.into()),
    }
    let first = args
        .next()
        .ok_or_else(|| format!("{command} requires <dir>"))?;
    if first == "--help" || first == "-h" {
        return match command {
            "ask" => assistant::ask(Path::new("."), std::iter::once(first)),
            "sound" => assistant::sound(Path::new("."), std::iter::once(first)),
            _ => {
                println!("{USAGE}");
                Ok(())
            }
        };
    }
    let mut dir = PathBuf::from(first);
    if matches!(command, "plan" | "apply-action")
        && !dir.is_dir()
        && dir
            .file_name()
            .is_some_and(|name| name == nada_core::PROJECT_FILE)
    {
        dir.pop();
        if dir.as_os_str().is_empty() {
            dir.push(".");
        }
    }
    match command {
        "journey" => {
            use nada_core::journey::{JourneyEdition, JourneyKey, build_journey_key};
            let key: JourneyKey = args
                .next()
                .and_then(|n| n.to_str()?.parse().ok())
                .ok_or("journey requires a number 1..7 or a journey 1a..7b")?;
            let edition = match args.next() {
                None => JourneyEdition::Starter,
                Some(flag) if flag == "--finished" && args.next().is_none() => {
                    JourneyEdition::Finished
                }
                _ => {
                    return Err(
                        "journey accepts <1..7 | 1a..7b> followed by optional --finished".into(),
                    );
                }
            };
            let project = build_journey_key(key, edition)?;
            nada_core::new_project_from_text(&dir, &project.to_text()?)?;
            println!(
                "{}",
                serde_json::json!({"journey_key": key, "edition": edition, "project_dir": dir})
            );
            return Ok(());
        }
        "render" => return render(&dir, RenderOptions::parse(args)?),
        "ask" => return assistant::ask(&dir, args),
        "sound" => return assistant::sound(&dir, args),
        "shruti" | "tanpura" | "sadhana" => return yoga::run(command, &dir, args),
        "orbit" => return orbit::run(&dir, args),
        "space" => return space::run(&dir, args),
        "motif" => return motif(&dir, args),
        "apply-action" => {
            let action = PathBuf::from(args.next().ok_or("apply-action requires <action.json>")?);
            if args.next().is_some() {
                return Err("apply-action takes one project and one action file".into());
            }
            let action = read_action(&action)?;
            if action
                != (nada_agent::StudioAction {
                    plan: action.plan.clone(),
                    ..Default::default()
                })
            {
                return Err("apply-action accepts only the plan field".into());
            }
            let changed = action.apply_plan(&dir)?;
            println!("{}", serde_json::json!({"changed":changed}));
            return Ok(());
        }
        _ => {}
    }
    if command == "perc" {
        let raw_style = args
            .next()
            .and_then(|s| s.into_string().ok())
            .ok_or("perc requires <indian|swarm|western|alien>")?;
        if args.next().is_some() {
            return Err("perc takes <dir> <indian|swarm|western|alien>".into());
        }
        let style = match raw_style.trim().to_ascii_lowercase().as_str() {
            "indian" | "indian_sacred" | "sacred" | "tabla" => {
                nada_core::rigs::PercEnsembleStyle::IndianSacredEnsemble
            }
            "swarm" | "neural" | "neural_swarm" | "ritual" => {
                nada_core::rigs::PercEnsembleStyle::TransformingNeuralSwarm
            }
            "western" | "western_studio" | "studio" => {
                nada_core::rigs::PercEnsembleStyle::WesternStudioKit
            }
            "alien" | "alien_shots" | "otherworldly" => {
                nada_core::rigs::PercEnsembleStyle::AlienShotEnsemble
            }
            _ => {
                return Err(format!(
                    "unknown perc ensemble {raw_style:?}; choose 'indian', 'swarm', 'western', or 'alien'"
                ));
            }
        };
        let mut added_pair = None;
        for attempt in 0..3 {
            let path = dir.join(nada_core::PROJECT_FILE);
            let original =
                fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let session = Session::from_text(&dir, &original)?;
            let mut project = session.project;
            let pair = nada_core::rigs::add_neural_percussion_ensemble(&mut project, style);
            let text = project.to_text()?;
            match nada_core::commit_if_current(&dir, &original, &text) {
                Ok(()) => {
                    added_pair = Some(pair);
                    break;
                }
                Err(e) if attempt < 2 && e.contains("changed since it was read") => continue,
                Err(e) => return Err(e),
            }
        }
        let (kit_name, kala_name) =
            added_pair.ok_or("project.toml kept changing concurrently; retry")?;
        println!(
            "Added {:?} percussion ensemble ({kit_name} <-> {kala_name}) with Field Cross-Warp.",
            style
        );
        return Ok(());
    }
    if command == "rig" {
        let kind = args
            .next()
            .and_then(|s| s.into_string().ok())
            .ok_or("rig requires emo-wall, facgce, analog-wall, or 'chop <sound>'")?;
        let path = dir.join(nada_core::PROJECT_FILE);
        let original = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let session = Session::from_text(&dir, &original)?;
        let mut project = session.project.clone();
        let msg = if kind == "chop" {
            let sound = args
                .next()
                .and_then(|s| s.into_string().ok())
                .ok_or("rig chop requires <sound> name from [sounds]")?;
            if args.next().is_some() {
                return Err(USAGE.into());
            }
            let dur = session
                .assets()
                .waveform(&sound)
                .map_or(2.0, |w| w.frames() as f64 / f64::from(SAMPLE_RATE));
            let name = nada_core::rigs::add_chopped_chord_sampler(&mut project, &sound, dur)?;
            format!("Sliced {sound:?} into chopped Neural Chord Sampler track {name:?}.")
        } else {
            if args.next().is_some() {
                return Err(USAGE.into());
            }
            let style = nada_core::rigs::EmoRigStyle::parse(&kind)?;
            let name = nada_core::rigs::add_emo_rig(&mut project, style);
            format!("Added Midwest Emo / Neural rig track {name:?}.")
        };
        let text = project.to_text()?;
        nada_core::commit_if_current(&dir, &original, &text)?;
        println!("{msg}");
        return Ok(());
    }
    if command == "rave" {
        let sound_a = args
            .next()
            .and_then(|s| s.into_string().ok())
            .ok_or("rave requires <sound_a> <sound_b>")?;
        let sound_b = args
            .next()
            .and_then(|s| s.into_string().ok())
            .ok_or("rave requires <sound_a> <sound_b>")?;
        let mut ratio = 0.5_f64;
        let mut evolving = false;
        let mut model: Option<PathBuf> = None;
        while let Some(flag) = args.next() {
            let flag = flag.to_str().ok_or("expected a rave option")?;
            match flag {
                "--evolve" => evolving = true,
                "--ratio" => {
                    let raw = args
                        .next()
                        .and_then(|s| s.into_string().ok())
                        .ok_or("missing value for --ratio")?;
                    ratio = raw
                        .parse::<f64>()
                        .ok()
                        .filter(|v| (0.0..=1.0).contains(v))
                        .ok_or("--ratio requires a number in 0..1")?;
                }
                "--model" => {
                    let path = args.next().ok_or("missing path for --model")?;
                    model = Some(PathBuf::from(path));
                }
                _ => {
                    return Err(format!(
                        "unknown rave option {flag}; use --ratio, --evolve, or --model"
                    ));
                }
            }
        }
        let session = Session::open(&dir)?;
        let mut project = session.project.clone();
        let res = nada_core::neural_latent::morph_project_sounds(
            &dir,
            &mut project,
            &sound_a,
            &sound_b,
            ratio,
            evolving,
            model.as_deref(),
        )?;
        let created_sound = project
            .sounds
            .get(&res.sound_name)
            .cloned()
            .ok_or_else(|| "missing morphed sound entry".to_string())?;
        let disk_path = dir.join(nada_core::PROJECT_FILE);
        for attempt in 0..16 {
            let current_text = fs::read_to_string(&disk_path)
                .map_err(|e| format!("{}: {e}", disk_path.display()))?;
            let mut fresh_proj = nada_core::Project::parse(&current_text)?;
            fresh_proj
                .sounds
                .insert(res.sound_name.clone(), created_sound.clone());
            let next_text = fresh_proj.to_text()?;
            match nada_core::commit_if_current(&dir, &current_text, &next_text) {
                Ok(()) => break,
                Err(_) if attempt < 15 => continue,
                Err(e) => {
                    let _ = fs::remove_file(dir.join(&res.file_rel));
                    return Err(e);
                }
            }
        }
        println!(
            "Created latent morph {:?} ({:.2}s, {}) -> {}",
            res.sound_name, res.duration_s, res.backend, res.file_rel
        );
        return Ok(());
    }
    if command == "link" {
        let from = args
            .next()
            .and_then(|s| s.into_string().ok())
            .filter(|s| !s.trim().is_empty())
            .ok_or("link requires <from> <to> track names")?;
        let to = args
            .next()
            .and_then(|s| s.into_string().ok())
            .filter(|s| !s.trim().is_empty())
            .ok_or("link requires <from> <to> track names")?;
        let mut sound = 0.65_f64;
        let mut cadence = 0.35_f64;
        let mut bidirectional = false;
        let mut remove = false;
        while let Some(flag) = args.next() {
            let flag = flag.to_str().ok_or("expected a link option")?;
            match flag {
                "--both" => bidirectional = true,
                "--remove" => remove = true,
                "--sound" | "--cadence" => {
                    let raw = args
                        .next()
                        .and_then(|s| s.into_string().ok())
                        .ok_or_else(|| format!("missing value for {flag}"))?;
                    let v = raw
                        .parse::<f64>()
                        .ok()
                        .filter(|v| (0.0..=1.0).contains(v))
                        .ok_or_else(|| format!("{flag} requires a number in 0..1"))?;
                    if flag == "--sound" {
                        sound = v;
                    } else {
                        cadence = v;
                    }
                }
                _ => {
                    return Err(format!(
                        "unknown link option {flag}; use --sound, --cadence, --both, or --remove"
                    ));
                }
            }
        }
        let session = Session::open(&dir)?;
        let mut project = session.project.clone();
        if remove {
            let before = project.links.len();
            project.links.retain(|l| !(l.from == from && l.to == to));
            if project.links.len() == before {
                return Err(format!("no link from {from:?} to {to:?}"));
            }
            let text = project.to_text()?;
            nada_core::commit(&dir, &text)?;
            println!("Removed warp link {from} → {to}.");
            return Ok(());
        }
        if let Some(existing) = project
            .links
            .iter_mut()
            .find(|l| l.from == from && l.to == to)
        {
            existing.sound_warp = sound;
            existing.cadence_warp = cadence;
            existing.bidirectional = bidirectional;
        } else {
            project.links.push(nada_core::project::WarpLink {
                from: from.clone(),
                to: to.clone(),
                sound_warp: sound,
                cadence_warp: cadence,
                bidirectional,
            });
        }
        let text = project.to_text()?;
        nada_core::commit(&dir, &text)?;
        println!(
            "Linked {from} {} {to} (sound {}%, cadence {}%).",
            if bidirectional { "⇄" } else { "→" },
            (sound * 100.0).round() as u32,
            (cadence * 100.0).round() as u32
        );
        return Ok(());
    }
    if command == "field" {
        let mut gravity: Option<f64> = None;
        let mut orbits: Vec<(String, f64)> = Vec::new();
        while let Some(flag) = args.next() {
            let flag = flag.to_str().ok_or("expected a field option")?;
            match flag {
                "--gravity" => {
                    let raw = args
                        .next()
                        .and_then(|s| s.into_string().ok())
                        .ok_or("missing value for --gravity")?;
                    let v = raw
                        .parse::<f64>()
                        .ok()
                        .filter(|v| (0.0..=1.0).contains(v))
                        .ok_or("--gravity requires a number in 0..1")?;
                    gravity = Some(v);
                }
                "--orbit" => {
                    let track = args
                        .next()
                        .and_then(|s| s.into_string().ok())
                        .ok_or("--orbit requires <track|all> <0..1>")?;
                    let raw = args
                        .next()
                        .and_then(|s| s.into_string().ok())
                        .ok_or("--orbit requires <track|all> <0..1>")?;
                    let v = raw
                        .parse::<f64>()
                        .ok()
                        .filter(|v| (0.0..=1.0).contains(v))
                        .ok_or("--orbit amount requires a number in 0..1")?;
                    orbits.push((track, v));
                }
                _ => {
                    return Err(format!(
                        "unknown field option {flag}; use --gravity <0..1> or --orbit <track|all> <0..1>"
                    ));
                }
            }
        }
        let session = Session::open(&dir)?;
        let mut project = session.project.clone();
        if let Some(g) = gravity {
            project.field_gravity = g;
        }
        for (target, orb) in &orbits {
            if target == "all" {
                for t in project.tracks.values_mut() {
                    t.field_orbit = *orb;
                }
            } else {
                let t = project
                    .tracks
                    .get_mut(target)
                    .ok_or_else(|| format!("no track named {target:?} in project"))?;
                t.field_orbit = *orb;
            }
        }
        let text = project.to_text()?;
        nada_core::commit(&dir, &text)?;
        println!(
            "Updated Field: gravity {}%, {} orbit updates.",
            (project.field_gravity * 100.0).round() as u32,
            orbits.len()
        );
        return Ok(());
    }
    if command == "warp" {
        let raw_amount = args
            .next()
            .and_then(|s| s.into_string().ok())
            .ok_or("warp requires an amount in 0..1 or 'off'")?;
        let amount = if raw_amount.eq_ignore_ascii_case("off") {
            0.0
        } else {
            let v = raw_amount
                .parse::<f64>()
                .map_err(|_| "warp amount must be a number in 0..1 or 'off'")?;
            if !(0.0..=1.0).contains(&v) {
                return Err("warp amount must be in 0..1".into());
            }
            v
        };
        let mut bars: Option<f64> = None;
        let mut invert_tracks: Vec<String> = Vec::new();
        let mut follow_tracks: Vec<String> = Vec::new();
        while let Some(flag) = args.next() {
            let flag = flag.to_str().ok_or("expected a warp option")?;
            let val = args
                .next()
                .and_then(|s| s.into_string().ok())
                .ok_or_else(|| format!("missing value for {flag}"))?;
            match flag {
                "--bars" => {
                    let b = val
                        .parse::<f64>()
                        .ok()
                        .filter(|b| (1.0..=256.0).contains(b))
                        .ok_or("--bars requires a number in 1..256")?;
                    bars = Some(b);
                }
                "--invert" => invert_tracks.push(val),
                "--follow" => follow_tracks.push(val),
                _ => {
                    return Err(format!(
                        "unknown warp option {flag}; use --bars, --invert, or --follow"
                    ));
                }
            }
        }
        let session = Session::open(&dir)?;
        let mut project = session.project.clone();
        project.warp = amount;
        if let Some(b) = bars {
            project.warp_bars = b;
        }
        for name in &invert_tracks {
            let t = project
                .tracks
                .get_mut(name)
                .ok_or_else(|| format!("no track named {name:?} in project"))?;
            t.tide_follow = Some(-1.0);
        }
        for name in &follow_tracks {
            let t = project
                .tracks
                .get_mut(name)
                .ok_or_else(|| format!("no track named {name:?} in project"))?;
            t.tide_follow = Some(1.0);
        }
        let text = project.to_text()?;
        nada_core::commit(&dir, &text)?;
        if amount == 0.0 {
            println!("Continuous Structure ↔ Chaos warp turned off.");
        } else {
            println!(
                "Set continuous Structure ↔ Chaos warp to {}% ({:.0} bars).",
                (amount * 100.0).round() as u32,
                project.warp_bars
            );
        }
        return Ok(());
    }
    if command == "cadence" {
        let source = args
            .next()
            .and_then(|s| s.into_string().ok())
            .filter(|s| !s.trim().is_empty())
            .ok_or("cadence requires <sound>, osho, sadhguru, or maharishi")?;
        let mode = match args.next() {
            None => "pauses-to-tide".to_owned(),
            Some(flag) if flag == "--mode" => args
                .next()
                .and_then(|s| s.into_string().ok())
                .ok_or("--mode requires pauses-to-tide, kala, bansuri, guitar, drone, bed, or ghost-kala")?,
            _ => return Err("cadence accepts <source> [--mode <mode>]".into()),
        };
        if args.next().is_some() {
            return Err(USAGE.into());
        }
        let session = Session::open(&dir)?;
        let mut project = session.project.clone();
        let summary = match mode.as_str() {
            "drone" => {
                let name = nada_core::cadence::add_voice_neural_drone(&mut project, &source)?;
                format!("Created neural voice-drone underlayer {name:?} from {source:?}.")
            }
            "bed" => {
                let name = nada_core::cadence::add_organic_underlayer(
                    &mut project,
                    nada_core::cadence::UnderlayerStyle::LivingBed,
                );
                format!("Added living organic Chimera underlayer {name:?}.")
            }
            "ghost-kala" => {
                let name = nada_core::cadence::add_organic_underlayer(
                    &mut project,
                    nada_core::cadence::UnderlayerStyle::GhostKala,
                );
                format!("Added ghost Kala organic rhythm underlayer {name:?}.")
            }
            other => {
                let analysis = if let Some(frames) = session.assets().sound_frames(&source) {
                    nada_core::cadence::analyse_audio(&frames, project.tempo_bpm)
                } else {
                    let profile = nada_core::cadence::SpeechProfile::parse(&source)?;
                    let bpb = f64::from(project.time_signature[0]) * 4.0
                        / f64::from(project.time_signature[1]);
                    nada_core::cadence::from_profile(profile, 16, bpb)
                };
                match other {
                    "pauses-to-tide" => {
                        nada_core::cadence::apply_pauses_to_tide(&mut project, &analysis, true);
                        format!(
                            "Applied {} pauses from {source:?} onto project [[tide]].",
                            analysis.pauses.len()
                        )
                    }
                    "kala" => {
                        let name = nada_core::cadence::add_cadence_track(
                            &mut project,
                            &analysis,
                            nada_core::cadence::CadenceTarget::Kala,
                            &source,
                        );
                        format!(
                            "Extracted {} speech beats from {source:?} into Kala track {name:?}.",
                            analysis.onsets.len()
                        )
                    }
                    "bansuri" => {
                        let name = nada_core::cadence::add_cadence_track(
                            &mut project,
                            &analysis,
                            nada_core::cadence::CadenceTarget::Bansuri,
                            &source,
                        );
                        format!(
                            "Extracted speech melody from {source:?} into Bansuri track {name:?}."
                        )
                    }
                    "guitar" => {
                        let name = nada_core::cadence::add_cadence_track(
                            &mut project,
                            &analysis,
                            nada_core::cadence::CadenceTarget::Guitar,
                            &source,
                        );
                        format!(
                            "Extracted speech phrasing from {source:?} into Guitar track {name:?}."
                        )
                    }
                    _ => {
                        return Err(format!(
                            "unknown cadence mode {other:?}; use pauses-to-tide, kala, bansuri, guitar, drone, bed, or ghost-kala"
                        ));
                    }
                }
            }
        };
        let text = project.to_text()?;
        nada_core::commit(&dir, &text)?;
        println!("{summary}");
        return Ok(());
    }
    if command == "distill" {
        let sound_name = args
            .next()
            .and_then(|s| s.into_string().ok())
            .filter(|s| !s.trim().is_empty())
            .ok_or("distill requires <sound> name from [sounds]")?;
        let track_name = match args.next() {
            None => format!("{sound_name}_chimera"),
            Some(flag) if flag == "--track" => args
                .next()
                .and_then(|s| s.into_string().ok())
                .filter(|s| !s.trim().is_empty())
                .ok_or("--track requires a track name")?,
            _ => return Err("distill accepts <sound> [--track <name>]".into()),
        };
        if args.next().is_some() {
            return Err(USAGE.into());
        }
        let session = Session::open(&dir)?;
        if !session.project.sounds.contains_key(&sound_name) {
            return Err(format!("no sound named {sound_name:?} in project"));
        }
        let mut project = session.project.clone();
        let mut final_name = track_name.clone();
        let mut suffix = 2usize;
        while project.tracks.contains_key(&final_name) {
            final_name = format!("{track_name}_{suffix}");
            suffix += 1;
        }
        let mut instrument = nada_core::project::Device {
            kind: "chimera".into(),
            corners: vec![
                sound_name.clone(),
                "bansuri_flute".into(),
                "lovers_pad".into(),
                "bowed_glass".into(),
            ],
            ..Default::default()
        };
        instrument
            .params
            .insert("morph_x".into(), nada_core::project::Setting::Number(0.18));
        instrument
            .params
            .insert("morph_y".into(), nada_core::project::Setting::Number(0.15));
        instrument.params.insert(
            "orbit_depth".into(),
            nada_core::project::Setting::Number(0.28),
        );
        let track = nada_core::project::Track {
            gain_db: -4.0,
            instrument: Some(instrument),
            ..Default::default()
        };
        project.order.push(final_name.clone());
        project.tracks.insert(final_name.clone(), track);
        let text = project.to_text()?;
        nada_core::commit(&dir, &text)?;
        println!("Distilled sound {sound_name:?} into playable Chimera track {final_name:?}.");
        return Ok(());
    }
    if matches!(command, "arrange" | "finish") {
        return arrange_or_finish(command, &dir, args);
    }
    if command == "room" {
        return room(&dir, args);
    }
    if command == "chant" {
        return chant(&dir, args);
    }
    if command == "feel" {
        return feel(&dir, args);
    }
    if command == "master" {
        let style = match args.next() {
            None => nada_core::master::MasterStyle::Streaming,
            Some(flag) if flag == "--style" => {
                let raw = args
                    .next()
                    .and_then(|s| s.into_string().ok())
                    .ok_or("--style requires streaming, club, vinyl, or cinema")?;
                nada_core::master::MasterStyle::parse(&raw)?
            }
            _ => return Err("master accepts --style <streaming|club|vinyl|cinema>".into()),
        };
        if args.next().is_some() {
            return Err(USAGE.into());
        }
        let path = dir.join(nada_core::PROJECT_FILE);
        let original =
            fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        let project = nada_core::Project::parse(&original)?;
        let (mastered, report) = nada_core::master::auto_master(&project, &dir, style)?;
        let text = mastered.to_text()?;
        nada_core::commit_if_current(&dir, &original, &text)?;
        println!("{}", report.summary());
        return Ok(());
    }
    if command == "play" {
        let device = match args.next() {
            None => None,
            Some(flag) if flag == "--device" => Some(
                args.next()
                    .and_then(|s| s.into_string().ok())
                    .filter(|s| !s.trim().is_empty())
                    .ok_or("--device requires a nonempty device name")?,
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
        "compass" => {
            let project = nada_core::load(&dir)?;
            let report = nada_core::listening_compass::inspect_compass(&project);
            println!("{}", report.headline_nl);
            for hint in report.hints {
                println!(
                    "\n{}\n  {}\n  Probeer: {}",
                    hint.title_nl,
                    hint.reason_nl,
                    hint.action.button_nl()
                );
            }
            Ok(())
        }
        "balance" => {
            use nada_core::{
                Project,
                mix_breath::{TrackMixRole, apply_mix_breath},
            };

            let path = dir.join(nada_core::PROJECT_FILE);
            let original =
                fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let before = Project::parse(&original)?;
            let mut project = before.clone();
            let report = apply_mix_breath(&mut project, &dir)?;
            if project != before {
                nada_core::commit_if_current(&dir, &original, &project.to_text()?)?;
            }
            println!("{}", report.summary_nl());
            for track in report.tracks {
                let role = match track.role {
                    TrackMixRole::Lead => "Hoofdpartij",
                    TrackMixRole::Bass => "Bas",
                    TrackMixRole::Foundation => "Grondtoon",
                    TrackMixRole::Rhythm => "Ritme",
                    TrackMixRole::Harmony => "Begeleiding",
                };
                println!(
                    "{} · {role} · {:.1} LUFS",
                    track.name, track.measurements.loudness_lufs
                );
            }
            Ok(())
        }
        "plan" => {
            let path = dir.join(nada_core::PROJECT_FILE);
            let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let project = nada_core::Project::parse(&text)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&project.plan).map_err(|e| e.to_string())?
            );
            Ok(())
        }
        "undo" => nada_core::undo(&dir),
        "redo" => nada_core::redo(&dir),
        _ => unreachable!(),
    }
}

fn chant(dir: &Path, mut args: impl Iterator<Item = OsString>) -> Result<(), String> {
    use nada_core::samaveda::{ChantSchool, SamavikaraOp};
    let op = args.next().ok_or("Geef een stemvorm op.")?;
    if op == "--help" || op == "-h" {
        println!(
            "nada chant <dir> <vikara|vislesana|vikarsana|abhyasa|virama|stobha|parvan> [--school <kauthuma_noord|kauthuma_zuid|jaiminiya>] [--track <name>]"
        );
        return Ok(());
    }
    let mut action = nada_agent::StudioAction {
        samavikara: Some(
            op.to_str()
                .and_then(SamavikaraOp::from_slug)
                .ok_or("Onbekende stemvorm.")?,
        ),
        ..Default::default()
    };
    while let Some(flag) = args.next() {
        let value = args
            .next()
            .and_then(|v| v.into_string().ok())
            .ok_or("Geef een waarde na de optie.")?;
        match flag.to_str() {
            Some("--track") if action.select_track.is_none() => action.select_track = Some(value),
            Some("--school") if action.chant_school.is_none() => {
                action.chant_school =
                    Some(ChantSchool::from_slug(&value).ok_or("Onbekende stemkleur.")?);
            }
            _ => return Err(format!("Onbekende of dubbele optie {flag:?}.")),
        }
    }
    let path = dir.join(nada_core::PROJECT_FILE);
    let original = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut project = nada_core::Project::parse(&original)?;
    let before = project.clone();
    let summary = action.apply_chant(&mut project, None)?;
    if project != before {
        nada_core::commit_if_current(dir, &original, &project.to_text()?)?;
    }
    println!("{}", summary.unwrap_or_default());
    Ok(())
}

fn feel(dir: &Path, mut args: impl Iterator<Item = OsString>) -> Result<(), String> {
    use nada_core::{
        Project,
        human_feel::{FeelPreset, humanize_project_melodies},
    };

    let preset = match args.next() {
        None => FeelPreset::default(),
        Some(flag) if flag == "--preset" => args
            .next()
            .and_then(|value| FeelPreset::ALL.into_iter().find(|p| value == p.slug()))
            .ok_or("--preset: kies adem, hand, zang of adem_zang.")?,
        Some(flag) if flag == "--help" || flag == "-h" => {
            println!("nada feel <dir> [--preset <adem|hand|zang|adem_zang>]");
            return Ok(());
        }
        _ => return Err("nada feel accepteert --preset <adem|hand|zang|adem_zang>.".into()),
    };
    if args.next().is_some() {
        return Err("Geef voor nada feel hoogstens één --preset optie op.".into());
    }
    let path = dir.join(nada_core::PROJECT_FILE);
    let original =
        fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut project = Project::parse(&original)?;
    let report = humanize_project_melodies(&mut project, preset)?;
    nada_core::commit_if_current(dir, &original, &project.to_text()?)?;
    println!("{}", report.summary_nl);
    Ok(())
}

fn motif(dir: &Path, mut args: impl Iterator<Item = OsString>) -> Result<(), String> {
    use nada_core::{
        Project,
        mix_breath::{TrackMixRole, classify_track_role},
        motif_mirror::{MotifOp, transform_clip},
        project::{Clip, parse_tuned_notes},
    };

    let mut track = None;
    let mut op = None;
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--track") if track.is_none() => {
                track = Some(
                    args.next()
                        .and_then(|value| value.into_string().ok())
                        .ok_or("--track: geef de naam van een spoor.")?,
                );
            }
            Some("--op") if op.is_none() => {
                op = Some(
                    args.next()
                        .and_then(|value| MotifOp::from_slug(value.to_str()?))
                        .ok_or("--op: kies mirror, reverse, double of half.")?,
                );
            }
            Some("--help" | "-h") => {
                println!("nada motif <dir> [--track <name>] --op <mirror|reverse|double|half>");
                return Ok(());
            }
            _ => {
                return Err(format!(
                    "Onbekende of dubbele optie voor nada motif: {flag:?}"
                ));
            }
        }
    }
    let op = op.ok_or("Geef --op <mirror|reverse|double|half> op.")?;
    let path = dir.join(nada_core::PROJECT_FILE);
    let original =
        fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut project = Project::parse(&original)?;
    let name = match track {
        Some(name) => name,
        None => project
            .order
            .iter()
            .find(|&name| {
                let track = &project.tracks[name];
                !matches!(
                    classify_track_role(name, track),
                    TrackMixRole::Foundation | TrackMixRole::Rhythm
                ) && track
                    .clips
                    .iter()
                    .any(|clip| matches!(clip, Clip::Notes(notes) if parse_tuned_notes(&notes.notes).is_ok_and(|notes| !notes.is_empty())))
            })
            .cloned()
            .ok_or("Geen melodisch spoor met notenclips gevonden.")?,
    };
    let track = project
        .tracks
        .get_mut(&name)
        .ok_or_else(|| format!("Spoor {name:?} bestaat niet."))?;
    let mut summaries = Vec::new();
    let start = |clip: &Clip| match clip {
        Clip::Notes(clip) => clip.start_beats,
        Clip::Audio(clip) => clip.start_beats,
    };
    let mut order: Vec<_> = (0..track.clips.len()).collect();
    if op == MotifOp::DoubleBreath {
        order.sort_by(|&a, &b| start(&track.clips[a]).total_cmp(&start(&track.clips[b])));
    }
    let mut shift = 0.;
    let mut grown_end: f64 = 0.;
    for index in order {
        let clip = &mut track.clips[index];
        let time = start(clip) + shift;
        let shifted = if op == MotifOp::DoubleBreath {
            time.max(grown_end)
        } else {
            time
        };
        shift += shifted - time;
        match clip {
            Clip::Audio(clip) => clip.start_beats = shifted,
            Clip::Notes(clip) => {
                clip.start_beats = shifted;
                if !parse_tuned_notes(&clip.notes)?.is_empty() {
                    let length = clip.length_beats;
                    let summary = transform_clip(clip, op)
                        .map_err(|error| format!("Spoor {name:?}, clip {}. {error}", index + 1))?;
                    shift += (clip.length_beats - length).max(0.);
                    summaries.push(summary);
                }
            }
        }
        if op == MotifOp::DoubleBreath {
            let length = match clip {
                Clip::Audio(clip) => clip.length_beats,
                Clip::Notes(clip) => clip.length_beats,
            };
            grown_end = grown_end.max(shifted + length);
        }
    }
    if summaries.is_empty() {
        return Err(format!("Spoor {name:?} heeft geen notenclips."));
    }
    nada_core::commit_if_current(dir, &original, &project.to_text()?)?;
    for summary in summaries {
        println!("{summary}");
    }
    Ok(())
}

fn room(dir: &Path, mut args: impl Iterator<Item = OsString>) -> Result<(), String> {
    use nada_core::{
        Project,
        room_band::{DEFAULT_AMOUNT, RoomFeel, apply_kamerband},
    };

    let mut feel = None;
    let mut amount = None;
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--feel") if feel.is_none() => {
                feel = Some(
                    args.next()
                        .and_then(|value| {
                            RoomFeel::ALL.into_iter().find(|room| value == room.slug())
                        })
                        .ok_or("--feel: kies hout, zaal, mist, gramageya of aranyageya.")?,
                );
            }
            Some("--amount") if amount.is_none() => {
                amount = Some(
                    args.next()
                        .and_then(|value| value.to_str()?.parse::<f64>().ok())
                        .filter(|value| (0.15..=1.0).contains(value))
                        .ok_or("--amount: geef een getal tussen 0.15 en 1.0.")?,
                );
            }
            Some("--help" | "-h") => {
                println!(
                    "nada room <dir> [--feel <hout|zaal|mist|gramageya|aranyageya>] [--amount <0.15..1.0>]"
                );
                return Ok(());
            }
            _ => {
                return Err(format!(
                    "Onbekende of dubbele optie voor nada room: {flag:?}"
                ));
            }
        }
    }
    let path = dir.join(nada_core::PROJECT_FILE);
    let original =
        fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let before = Project::parse(&original)?;
    let mut project = before.clone();
    let report = apply_kamerband(
        &mut project,
        feel.unwrap_or_default(),
        amount.unwrap_or(DEFAULT_AMOUNT),
    )?;
    if project != before {
        nada_core::commit_if_current(dir, &original, &project.to_text()?)?;
    }
    println!("{}", report.summary_nl);
    Ok(())
}

fn arrange_or_finish(
    command: &str,
    dir: &Path,
    mut args: impl Iterator<Item = OsString>,
) -> Result<(), String> {
    use nada_core::{
        Project,
        arranger::{VormBoog, arrange_project, finish_for_sharing},
        master::MasterStyle,
    };

    let (flag, choices, default) = if command == "arrange" {
        (
            "--shape",
            "rustige_reis|band|spiraal|samaveda",
            "rustige_reis",
        )
    } else {
        ("--style", "streaming|club|vinyl|cinema", "streaming")
    };
    let invalid = || format!("Usage: nada {command} <dir> [{flag} <{choices}>]");
    let value = match args.next() {
        None => default.to_owned(),
        Some(arg) if arg == "--help" || arg == "-h" => {
            println!("{}", invalid());
            return Ok(());
        }
        Some(arg) if arg == flag => {
            let value = args
                .next()
                .and_then(|value| value.into_string().ok())
                .filter(|value| choices.split('|').any(|choice| choice == value))
                .ok_or_else(invalid)?;
            if args.next().is_some() {
                return Err(invalid());
            }
            value
        }
        Some(_) => return Err(invalid()),
    };

    let path = dir.join(nada_core::PROJECT_FILE);
    let original = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let before = Project::parse(&original)?;
    let mut project = before.clone();
    let summary = if command == "arrange" {
        let shape = VormBoog::from_slug(&value).ok_or_else(invalid)?;
        arrange_project(&mut project, shape)?.summary_nl
    } else {
        finish_for_sharing(&mut project, dir, MasterStyle::parse(&value)?)?.summary_nl
    };
    if project != before {
        nada_core::commit_if_current(dir, &original, &project.to_text()?)?;
    }
    println!("{summary}");
    Ok(())
}

fn main() -> ExitCode {
    match run(env::args_os().skip(1)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if !error.is_empty() {
                eprintln!("{error}");
            }
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nada_core::PROJECT_FILE;
    use std::fs;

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

    fn run_in_project(dir: &TestDir, command: &str, options: &[&str]) -> Result<(), String> {
        run([OsString::from(command), dir.0.as_os_str().to_owned()]
            .into_iter()
            .chain(options.iter().map(OsString::from)))
    }

    #[test]
    fn journey_creates_the_requested_edition_and_preserves_existing_work() {
        use nada_core::journey::{JourneyEdition, JourneyId, build_journey};
        let depth_dir = TestDir::new("depth-journey");
        run_in_project(&depth_dir, "journey", &["5b"]).unwrap();
        assert_eq!(
            nada_core::load(&depth_dir.0)
                .unwrap()
                .journey_key
                .unwrap()
                .slug(),
            "5b"
        );
        let light = TestDir::new("geschilderde-reis");
        run_in_project(&light, "journey", &["6b", "--finished"]).unwrap();
        let painted = nada_core::load(&light.0).unwrap();
        let stroke = &painted.sounds["lichtstreek"];
        assert_eq!(stroke.model.as_deref(), Some("paint"));
        assert!(light.0.join(&stroke.file).is_file());
        let assets = nada_core::Assets::load(&painted, &light.0).unwrap();
        let frames = assets.sound_frames("lichtstreek").unwrap();
        assert_eq!(frames.len(), 90_000);
        assert!(frames.iter().flatten().any(|v| v.abs() > 0.1));
        let dir = TestDir::new("journey");
        for bad in [
            &["0"][..],
            &["8"],
            &["5", "--unknown"],
            &["5", "--finished", "extra"],
        ] {
            assert!(run_in_project(&dir, "journey", bad).is_err());
            assert!(!dir.0.join(PROJECT_FILE).exists());
        }
        run_in_project(&dir, "journey", &["5", "--finished"]).unwrap();
        let finished = build_journey(JourneyId::Stem, JourneyEdition::Finished).unwrap();
        assert_eq!(nada_core::load(&dir.0).unwrap(), finished);
        assert!(run_in_project(&dir, "journey", &["2"]).is_err());
        assert_eq!(nada_core::load(&dir.0).unwrap(), finished);
    }

    #[test]
    fn shruti_sets_canonical_values_and_rejects_bad_options_atomically() {
        let dir = TestDir::new("shruti");
        nada_core::new_project(&dir.0).unwrap();
        run_in_project(
            &dir,
            "shruti",
            &["--tuning", "22_shruti", "--raga", "desh", "--ascent", "0.5"],
        )
        .unwrap();
        let path = dir.0.join(PROJECT_FILE);
        let text = fs::read_to_string(&path).unwrap();
        let project = nada_core::Project::parse(&text).unwrap();
        assert_eq!(project.tuning.as_deref(), Some("22_shruti"));
        assert_eq!(project.raga.as_deref(), Some("desh"));
        assert_eq!(project.ascent, Some(0.5));
        assert!(run_in_project(&dir, "shruti", &["--ascent", "1.1"]).is_err());
        assert!(run_in_project(&dir, "shruti", &["--raga", "hart"]).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }

    #[test]
    fn tanpura_adds_a_playable_track_and_preserves_settings_when_disabled() {
        let dir = TestDir::new("tanpura");
        nada_core::new_project(&dir.0).unwrap();
        run_in_project(
            &dir,
            "tanpura",
            &["--on", "--string", "sa_ma", "--jawari", "0.73", "--track"],
        )
        .unwrap();
        run_in_project(&dir, "tanpura", &["--track"]).unwrap();
        let path = dir.0.join(PROJECT_FILE);
        let text = fs::read_to_string(&path).unwrap();
        let project = nada_core::Project::parse(&text).unwrap();
        let config = project.tanpura.unwrap();
        assert!(config.enabled);
        assert_eq!(config.jawari, Some(0.73));
        assert_eq!(config.string.as_deref(), Some("sa_ma"));
        assert_eq!(project.order, ["grondtoon"]);
        assert_eq!(
            project.tracks["grondtoon"]
                .instrument
                .as_ref()
                .unwrap()
                .kind,
            "tanpura"
        );
        assert!(run_in_project(&dir, "tanpura", &["--on", "--off"]).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        run_in_project(&dir, "tanpura", &["--off"]).unwrap();
        let project = nada_core::Project::parse(&fs::read_to_string(path).unwrap()).unwrap();
        assert!(!project.tanpura.unwrap().enabled);
    }

    #[test]
    fn sadhana_uses_requested_endpoints_in_one_undoable_edit() {
        let dir = TestDir::new("sadhana");
        nada_core::new_project(&dir.0).unwrap();
        let path = dir.0.join(PROJECT_FILE);
        let original = fs::read_to_string(&path).unwrap();
        run_in_project(&dir, "sadhana", &["--start", "0.2", "--peak", "0.83"]).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        let project = nada_core::Project::parse(&text).unwrap();
        assert_eq!(project.tuning.as_deref(), Some("22_shruti"));
        assert_eq!(project.raga.as_deref(), Some("marwa"));
        assert_eq!(project.ascent, Some(0.83));
        assert_eq!(project.sections.len(), 4);
        assert!((project.tide[0].value - 0.144).abs() < 1e-12);
        assert!(project.tide[4].snap);
        nada_core::undo(&dir.0).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }

    #[test]
    fn motif_double_shifts_later_clips_in_time_order_and_feel_skips_empty_clips() {
        use nada_core::project::Clip;

        let dir = TestDir::new("motif-double");
        let text = r#"
order = ["fluit"]
[tracks.fluit.instrument]
kind = "bansuri"
[[tracks.fluit.clips]]
kind = "notes"
start_beats = 4
length_beats = 2
notes = "0 D4 1 0.8"
[[tracks.fluit.clips]]
kind = "notes"
start_beats = 0
length_beats = 4
notes = "0 D4 1 0.8"
[[tracks.fluit.clips]]
kind = "notes"
start_beats = 6
length_beats = 2
notes = ""
"#;
        nada_core::new_project_from_text(&dir.0, text).unwrap();
        run_in_project(&dir, "motif", &["--op", "double"]).unwrap();
        run_in_project(&dir, "feel", &[]).unwrap();
        let piece = nada_core::load(&dir.0).unwrap();
        let clips: Vec<_> = piece.tracks["fluit"]
            .clips
            .iter()
            .map(|clip| {
                let Clip::Notes(clip) = clip else {
                    unreachable!()
                };
                (clip.start_beats, clip.length_beats, clip.notes.is_empty())
            })
            .collect();
        assert_eq!(clips, [(8., 4., false), (0., 8., false), (12., 2., true)]);
    }

    #[test]
    fn orbit_cli_matches_agent_draft_and_undo_restores_the_microtonal_clip() {
        use nada_agent::StudioAction;
        let dir = TestDir::new("orbit");
        let text = r#"
order = ["fluit"]
[tracks.fluit.instrument]
kind = "bansuri"
[[tracks.fluit.clips]]
kind = "notes"
start_beats = 0.125
length_beats = 8
loop_beats = 4
notes = "0 D4-13.686286c 0.45 0.72"
"#;
        nada_core::new_project_from_text(&dir.0, text).unwrap();
        let mut expected = nada_core::Project::parse(text).unwrap();
        let action = StudioAction::parse_json(r#"{"select_track":"fluit","orbit_rhythm":{"ratio":"phi","converge":-0.7,"density":1,"collision":0.83}}"#).unwrap();
        action.apply_orbit(&mut expected, None).unwrap();
        run_in_project(
            &dir,
            "orbit",
            &[
                "--track",
                "fluit",
                "--ratio",
                "phi",
                "--converge",
                "-0.7",
                "--density",
                "1",
                "--collision",
                "0.83",
            ],
        )
        .unwrap();
        assert_eq!(nada_core::load(&dir.0).unwrap(), expected);
        for bad in [
            &["--density", "1.01"][..],
            &["--ratio", "777"],
            &["--converge", "NaN"],
        ] {
            assert!(run_in_project(&dir, "orbit", bad).is_err());
        }
        assert!(StudioAction::parse_json(r#"{"orbit_rhythm":{"density":2}}"#).is_err());
        assert_eq!(nada_core::load(&dir.0).unwrap(), expected);
        nada_core::undo(&dir.0).unwrap();
        assert_eq!(fs::read_to_string(dir.0.join(PROJECT_FILE)).unwrap(), text);
    }

    #[test]
    fn motif_transforms_every_note_clip_on_the_requested_or_first_melodic_track() {
        use nada_core::project::{Clip, parse_tuned_notes};

        let dir = TestDir::new("motif");
        let original = r#"
order = ["puls", "fluit", "strijkers"]
[tracks.puls.instrument]
kind = "kala"
[[tracks.puls.clips]]
kind = "notes"
start_beats = 0
length_beats = 4
notes = "0 60 1 0.8"
[tracks.fluit.instrument]
kind = "bansuri"
[[tracks.fluit.clips]]
kind = "notes"
start_beats = 0
length_beats = 4
notes = "0 D4 1 0.8\n1 F4-13.686286c 0.5 0.7\n2 E4+0.0022c 1 0.6"
[tracks.strijkers.instrument]
kind = "synth"
[[tracks.strijkers.clips]]
kind = "notes"
start_beats = 0
length_beats = 8
loop_beats = 4
notes = "0 D4 1 0.8\n1 F4-13.686286c 0.5 0.7"
[[tracks.strijkers.clips]]
kind = "notes"
start_beats = 8
length_beats = 4
notes = "1 E4+0.0022c 1.5 0.6"
"#;
        let path = dir.0.join(PROJECT_FILE);
        nada_core::new_project_from_text(&dir.0, original).unwrap();
        let before = nada_core::Project::parse(original).unwrap();

        run_in_project(&dir, "motif", &["--track", "strijkers", "--op", "reverse"]).unwrap();
        let after = nada_core::Project::parse(&fs::read_to_string(&path).unwrap()).unwrap();
        for unchanged in ["puls", "fluit"] {
            assert_eq!(after.tracks[unchanged], before.tracks[unchanged]);
        }
        for (index, expected) in [
            (0, "2.5 F4-13.686286c 0.5 0.7\n3 D4 1 0.8"),
            (1, "1.5 E4+0.0022c 1.5 0.6"),
        ] {
            let Clip::Notes(clip) = &after.tracks["strijkers"].clips[index] else {
                panic!("expected a note clip");
            };
            assert_eq!(parse_tuned_notes(&clip.notes), parse_tuned_notes(expected));
        }
        let saved = fs::read_to_string(&path).unwrap();
        assert!(
            run_in_project(&dir, "motif", &["--track", "onbekend", "--op", "reverse"]).is_err()
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), saved);
        nada_core::undo(&dir.0).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), original);

        run_in_project(&dir, "motif", &["--op", "mirror"]).unwrap();
        let after = nada_core::load(&dir.0).unwrap();
        let Clip::Notes(clip) = &after.tracks["fluit"].clips[0] else {
            panic!("expected a note clip");
        };
        assert_eq!(
            parse_tuned_notes(&clip.notes),
            parse_tuned_notes("0 D4 1 0.8\n1 B3+13.686286c 0.5 0.7\n2 C4-0.0022c 1 0.6")
        );
        for unchanged in ["puls", "strijkers"] {
            assert_eq!(after.tracks[unchanged], before.tracks[unchanged]);
        }
    }

    #[test]
    fn songkit_drape_resolves_discipline_and_keeps_the_existing_phrase() {
        let temp = TestDir::new("discipline");
        nada_core::new_project(&temp.0).unwrap();
        let original = r#"
# Keep my session note
tempo_bpm = 120
order = ["gitaar"]
[tracks.gitaar.instrument]
kind = "guitar"
[[tracks.gitaar.clips]]
kind = "notes"
start_beats = 0
length_beats = 24
loop_beats = 4
notes = "0 E4 0.8 0.8"
"#;
        let path = temp.0.join(PROJECT_FILE);
        fs::write(&path, original).unwrap();
        let drape = |name: &str| {
            run([
                "songkit".into(),
                "drape".into(),
                temp.0.as_os_str().to_owned(),
                name.into(),
            ]
            .into_iter())
        };
        assert!(drape("unlisted").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        drape("bruford").unwrap();
        let before = nada_core::Project::parse(original).unwrap();
        let draped = fs::read_to_string(&path).unwrap();
        assert!(draped.contains("# Keep my session note"));
        let after = Session::from_text(&temp.0, &draped).unwrap().project;
        assert_eq!(after.tracks["gitaar"].clips, before.tracks["gitaar"].clips);
        assert!(
            after.tracks["gitaar"]
                .fx
                .iter()
                .any(|fx| fx.kind == "memory")
        );
        assert!(!after.tide.is_empty());
        nada_core::undo(&temp.0).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }

    #[test]
    fn plan_commands_apply_one_revision_and_report_invalid_field_paths() {
        let temp = TestDir::new("guide-plan");
        nada_core::new_project(&temp.0).unwrap();
        let path = temp.0.join(PROJECT_FILE);
        let action = temp.0.join("action.json");
        let original = fs::read_to_string(&path).unwrap();
        let apply = || {
            run([
                "apply-action".into(),
                path.as_os_str().to_owned(),
                action.as_os_str().to_owned(),
            ]
            .into_iter())
        };
        let show = || run(["plan".into(), path.as_os_str().to_owned()].into_iter());
        let validate =
            || run(["validate-action".into(), action.as_os_str().to_owned()].into_iter());
        show().unwrap();
        let mut input = serde_json::json!({"plan":{
            "understood":"Je wilt je refrein lager zingen.", "summary":"Zangproef", "tempo_bpm":301,
            "roles":[{"id":"zang", "name":"Zang", "job":"Draagt de melodie van het refrein."}],
            "steps":[{"id":"stemligging", "title":"Stemligging", "task":"Zing de hoogste noot zonder druk.", "workform":"voice", "role":"zang"}]
        }});
        fs::write(&action, input.to_string()).unwrap();
        assert!(apply().unwrap_err().starts_with("plan.tempo_bpm:"));
        assert!(validate().unwrap_err().starts_with("plan.tempo_bpm:"));
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        input["plan"]["tempo_bpm"] = 104.into();
        input["module"] = serde_json::json!({"workform":"sound", "role":"bas"});
        fs::write(&action, input.to_string()).unwrap();
        assert!(validate().unwrap_err().starts_with("module.role:"));
        input["module"]["role"] = "zang".into();
        fs::write(&action, input.to_string()).unwrap();
        validate().unwrap();
        assert_eq!(
            apply().unwrap_err(),
            "apply-action accepts only the plan field"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        input.as_object_mut().unwrap().remove("module");
        fs::write(&action, input.to_string()).unwrap();
        validate().unwrap();
        apply().unwrap();
        let applied = fs::read_to_string(&path).unwrap();
        let project = nada_core::Project::parse(&applied).unwrap();
        assert_eq!(project.tempo_bpm, 104.0);
        let plan = project.plan.unwrap();
        assert_eq!(plan.active_step().unwrap().id, "stemligging");
        assert_eq!(plan.active_step().unwrap().role.as_deref(), Some("zang"));
        assert_eq!(plan.roles[0].job, "Draagt de melodie van het refrein.");
        show().unwrap();
        apply().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), applied);
        nada_core::undo(&temp.0).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }

    #[test]
    fn render_flags_export_16_bit_at_44100_hz() {
        let temp = TestDir::new("render-format");
        let dir = &temp.0;
        fs::write(dir.join(PROJECT_FILE), "tempo_bpm = 120\n").unwrap();
        let output = dir.join("mix.wav");
        run([
            "render".into(),
            dir.as_os_str().to_owned(),
            "-o".into(),
            output.as_os_str().to_owned(),
            "--bits".into(),
            "16".into(),
            "--rate".into(),
            "44100".into(),
            "--tail".into(),
            "0.25".into(),
            "--normalize".into(),
            "-1.0".into(),
        ]
        .into_iter())
        .unwrap();
        let reader = hound::WavReader::open(output).unwrap();
        let spec = reader.spec();
        assert_eq!(spec.sample_format, hound::SampleFormat::Int);
        assert_eq!(spec.bits_per_sample, 16);
        assert_eq!(spec.sample_rate, 44_100);
        assert_eq!(reader.duration(), 11_025);
    }

    #[test]
    fn render_stems_writes_every_track_at_the_requested_format() {
        let temp = TestDir::new("stems");
        let dir = &temp.0;
        fs::write(
            dir.join(PROJECT_FILE),
            "order = ['keys', 'drums']\n[tracks.keys]\n[tracks.drums]\n",
        )
        .unwrap();
        let stems = dir.join("stems");
        run([
            "render".into(),
            dir.as_os_str().to_owned(),
            "--stems".into(),
            stems.as_os_str().to_owned(),
            "--bits".into(),
            "24".into(),
            "--end".into(),
            "0.25".into(),
        ]
        .into_iter())
        .unwrap();
        assert_eq!(fs::read_dir(&stems).unwrap().count(), 2);
        for name in ["keys", "drums"] {
            let reader = hound::WavReader::open(stems.join(format!("{name}.wav"))).unwrap();
            assert_eq!(reader.spec().bits_per_sample, 24);
            assert_eq!(reader.spec().sample_rate, 48_000);
            assert_eq!(reader.duration(), 6_000);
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

    #[test]
    fn render_rejects_unknown_flags_and_mismatched_output_paths() {
        let temp = TestDir::new("render-errors");
        let dir = &temp.0;
        fs::write(dir.join(PROJECT_FILE), "tempo_bpm = 120\n").unwrap();

        let err = run([
            "render".into(),
            dir.as_os_str().to_owned(),
            "--bogus".into(),
        ]
        .into_iter())
        .unwrap_err();
        assert!(err.contains("unknown render option --bogus"), "{err}");

        let err = run([
            "render".into(),
            dir.as_os_str().to_owned(),
            "-o".into(),
            dir.as_os_str().to_owned(),
        ]
        .into_iter())
        .unwrap_err();
        assert!(err.contains("is a directory"), "{err}");

        let existing_file = dir.join("not_a_dir");
        fs::write(&existing_file, b"occupied").unwrap();
        let err = run([
            "render".into(),
            dir.as_os_str().to_owned(),
            "--stems".into(),
            existing_file.as_os_str().to_owned(),
        ]
        .into_iter())
        .unwrap_err();
        assert!(err.contains("is a file"), "{err}");

        // Help works both at top level and directly on subcommands without a dummy <dir>.
        run(["--help".into()].into_iter()).unwrap();
        run(["ask".into(), "--help".into()].into_iter()).unwrap();
        run(["sound".into(), "--help".into()].into_iter()).unwrap();
        run(["render".into(), "--help".into()].into_iter()).unwrap();
    }
}
