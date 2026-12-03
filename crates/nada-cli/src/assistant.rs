use clap::Parser;
use nada_agent::{
    AskOptions, AssistantProvider, Boldness, Conversation, Direction, Event, SoundMode,
    SoundOptions, SoundProvider, SoundRequest, StudioContext, Update,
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
        studio: StudioContext {
            klankreis: args.klankreis,
            ..StudioContext::default()
        },
        // Stage edits in memory first so `edit_project` + `studio_actions` + `ai_master`
        // fold cleanly into ONE atomic revision on disk (or discard cleanly on `--preview`)!
        preview_only: true,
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
            Update::LiveDraft { summary, .. } => eprintln!("{summary}"),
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
    finalize_cli_ask(dir, outcome.pending, &outcome.studio_actions, args.preview)?;
    let answer = nada_agent::parse_reply_tags(&outcome.answer).text;
    if !answer.is_empty() {
        println!("{answer}");
    }
    Ok(())
}

fn apply_cli_project_actions(
    project: &mut nada_core::Project,
    dir: &Path,
    actions: &[nada_agent::StudioAction],
) -> Result<bool, String> {
    use nada_core::{
        arranger::{VormBoog, arrange_project, finish_for_sharing},
        master::MasterStyle,
        room_band::{DEFAULT_AMOUNT, RoomFeel, apply_kamerband},
    };

    let mut mutated = false;
    for action in actions {
        if let Some(raw_kits) = &action.blend_songkits {
            use nada_core::songkits::{InfluenceLayers, SongKitId, blend_songkits};
            let mut slots: Vec<(SongKitId, InfluenceLayers)> = Vec::new();
            for raw in raw_kits {
                if slots.len() >= 3 {
                    break;
                }
                if let Some(id) = SongKitId::parse(raw)
                    && !slots.iter().any(|(k, _)| *k == id)
                {
                    let layers = match slots.len() {
                        0 => InfluenceLayers::ALL,
                        1 => InfluenceLayers::LEAD_AND_VOCAL,
                        _ => InfluenceLayers::RHYTHM_AND_FX,
                    };
                    slots.push((id, layers));
                }
            }
            if !slots.is_empty() {
                blend_songkits(project, &slots, true);
                mutated = true;
            }
        }
        if let Some(perc) = &action.add_perc_ensemble {
            let style = match perc.as_str() {
                "neural_swarm" => nada_core::rigs::PercEnsembleStyle::TransformingNeuralSwarm,
                "western_studio" => nada_core::rigs::PercEnsembleStyle::WesternStudioKit,
                "alien_shots" => nada_core::rigs::PercEnsembleStyle::AlienShotEnsemble,
                _ => nada_core::rigs::PercEnsembleStyle::IndianSacredEnsemble,
            };
            nada_core::rigs::add_neural_percussion_ensemble(project, style);
            mutated = true;
        }
        if action.whole_song_arc == Some(true) {
            nada_core::cadence::apply_whole_song_arc(project, true);
            mutated = true;
        }
        if action.field_auto_weave == Some(true) && project.order.len() >= 2 {
            if project.links.is_empty() {
                project.links.push(nada_core::project::WarpLink {
                    from: project.order[0].clone(),
                    to: project.order[1].clone(),
                    sound_warp: 0.62,
                    cadence_warp: 0.48,
                    bidirectional: true,
                });
            }
            project.field_gravity = project.field_gravity.max(0.58);
            project.warp = project.warp.max(0.65);
            for t in project.tracks.values_mut() {
                t.field_orbit = t.field_orbit.max(0.45);
            }
            mutated = true;
        }
    }
    for action in actions.iter().filter(|action| action.changes_klankreis()) {
        action.apply_klankreis(project);
        mutated = true;
    }
    let mut target = None;
    for action in actions {
        if let Some(name) = action.select_track.as_deref() {
            target = Some((name, None));
        }
        if let Some(summary) = action.apply_space(project)? {
            eprintln!("{summary}");
            mutated = true;
        }
        if let Some(summary) = action.apply_orbit(project, target)? {
            eprintln!("{summary}");
            mutated = true;
        }
        if let Some(summary) = action.apply_chant(project, target)? {
            eprintln!("{summary}");
            mutated = true;
        }
    }
    if let Some(raw) = actions
        .iter()
        .rev()
        .find_map(|action| action.arrange_shape.as_deref())
    {
        let shape = VormBoog::from_slug(raw).ok_or("Onbekende vorm voor Vormgever.")?;
        let report = arrange_project(project, shape)?;
        eprintln!("{}", report.summary_nl);
        mutated = true;
    }
    if let Some(raw) = actions
        .iter()
        .rev()
        .find_map(|action| action.room_band.as_deref())
    {
        let before = project.clone();
        let feel = RoomFeel::from_slug(raw).ok_or("Onbekende ruimte voor Kamerband.")?;
        let report = apply_kamerband(project, feel, DEFAULT_AMOUNT)?;
        eprintln!("{}", report.summary_nl);
        mutated |= *project != before;
    }
    if let Some(raw) = actions
        .iter()
        .rev()
        .find_map(|action| action.finish_mix.as_deref())
    {
        let report = finish_for_sharing(project, dir, MasterStyle::parse(raw)?)?;
        eprintln!("{}", report.summary_nl);
        mutated = true;
    } else if actions.iter().any(|action| action.mix_breath == Some(true)) {
        let before = project.clone();
        let report = nada_core::mix_breath::apply_mix_breath(project, dir)?;
        eprintln!("{}", report.summary_nl());
        mutated |= *project != before;
    }
    Ok(mutated)
}

fn finalize_cli_ask(
    dir: &Path,
    mut pending: Option<Box<nada_agent::PendingChange>>,
    actions: &[nada_agent::StudioAction],
    preview_only: bool,
) -> Result<(), String> {
    let res = finalize_cli_ask_inner(dir, &mut pending, actions, preview_only);
    if res.is_err()
        && let Some(p) = pending.take()
    {
        p.discard();
    }
    res
}

fn finalize_cli_ask_inner(
    dir: &Path,
    pending: &mut Option<Box<nada_agent::PendingChange>>,
    actions: &[nada_agent::StudioAction],
    preview_only: bool,
) -> Result<(), String> {
    if pending.is_none() && actions.is_empty() {
        return Ok(());
    }

    let mut deferred_master = None;
    let mut deferred_export: Option<(String, Option<String>, Option<String>)> = None;
    enum CliLoopOp {
        Section(String),
        Explicit(Option<f64>, Option<f64>),
    }
    let mut loop_ops: Vec<CliLoopOp> = Vec::new();

    let proj_path = dir.join(nada_core::PROJECT_FILE);
    let pre_turn_protected: Vec<std::path::PathBuf> = std::fs::read_to_string(&proj_path)
        .ok()
        .and_then(|t| nada_core::Project::parse(&t).ok())
        .map(|p| p.sounds.values().map(|s| dir.join(&s.file)).collect())
        .unwrap_or_default();
    let has_followup_work = pending.is_some()
        || actions.iter().any(|a| {
            a.new_project == Some(true)
                || a.blend_songkits.is_some()
                || a.add_perc_ensemble.is_some()
                || a.whole_song_arc == Some(true)
                || a.field_auto_weave == Some(true)
                || a.changes_klankreis()
                || a.chant_school.is_some()
                || a.samavikara.is_some()
                || a.orbit_rhythm.is_some()
                || a.mix_breath == Some(true)
                || a.space.is_some()
                || a.listen_mode.is_some()
                || a.room_band.is_some()
                || a.arrange_shape.is_some()
                || a.finish_mix.is_some()
                || a.ai_master.is_some()
                || a.export.as_deref().is_some_and(|e| e != "dialog")
        });
    let mut history_mutated = false;
    let mut reset_blank = false;
    for action in actions {
        if action.new_project == Some(true) {
            reset_blank = true;
        }
        if !preview_only {
            if action.undo == Some(true) {
                match nada_core::undo(dir) {
                    Ok(()) => history_mutated = true,
                    Err(e) if has_followup_work => eprintln!("[history] {e}"),
                    Err(e) => return Err(e),
                }
            }
            if action.redo == Some(true) {
                match nada_core::redo(dir) {
                    Ok(()) => history_mutated = true,
                    Err(e) if has_followup_work => eprintln!("[history] {e}"),
                    Err(e) => return Err(e),
                }
            }
        }
        if let Some(sec) = &action.loop_section {
            loop_ops.push(CliLoopOp::Section(sec.clone()));
        }
        if action.loop_start_beat.is_some() || action.loop_end_beat.is_some() {
            loop_ops.push(CliLoopOp::Explicit(
                action.loop_start_beat.map(|s| s.max(0.0)),
                action.loop_end_beat,
            ));
        }
        if let Some(m) = &action.ai_master {
            let style = match m.as_str() {
                "club" => nada_core::master::MasterStyle::Club,
                "vinyl" | "organic" => nada_core::master::MasterStyle::Vinyl,
                "cinema" | "experimental" => nada_core::master::MasterStyle::Cinema,
                _ => nada_core::master::MasterStyle::Streaming,
            };
            deferred_master = Some(style);
        }
        if let Some(exp) = &action.export
            && exp != "dialog"
        {
            deferred_export = Some((
                exp.clone(),
                action.export_range.clone(),
                action.export_path.clone(),
            ));
        }
    }

    let disk_text =
        std::fs::read_to_string(&proj_path).map_err(|e| format!("{}: {e}", proj_path.display()))?;
    if let Some(p) = pending.as_mut() {
        if reset_blank {
            let blank = nada_core::Project::default().to_text()?;
            let projected = p.project_onto_blank(&blank)?;
            if history_mutated {
                p.original_text = disk_text.clone();
            }
            p.proposed_text = projected;
        } else if history_mutated {
            p.rebase_onto_text(&disk_text, true)?;
        } else if !preview_only && disk_text != p.original_text {
            let _ = p.rebase_onto_text(&disk_text, false);
        }
    }
    let (orig_text, mut working_text) = match pending.as_ref() {
        Some(p) => (p.original_text.clone(), p.proposed_text.clone()),
        None if reset_blank => (disk_text, nada_core::Project::default().to_text()?),
        None => (disk_text.clone(), disk_text),
    };

    let mut project = nada_core::Project::parse(&working_text)?;

    if apply_cli_project_actions(&mut project, dir, actions)? {
        working_text = project.to_text()?;
    }

    if preview_only {
        let diff = nada_agent::ProjectDiff::between(&orig_text, &working_text);
        for line in &diff.summary_lines {
            eprintln!("[preview] {line}");
        }
        if let Some(p) = pending.take() {
            p.discard();
        }
        return Ok(());
    }

    if let Some(style) = deferred_master
        && !actions.iter().any(|action| action.finish_mix.is_some())
    {
        let (mastered, report) = nada_core::master::auto_master(&project, dir, style)?;
        working_text = mastered.to_text()?;
        project = mastered;
        eprintln!("[master] {}", report.summary());
    }

    // Fold `edit_project` + `studio_actions` + `ai_master` into AT MOST ONE atomic commit!
    if working_text != orig_text {
        nada_core::commit_if_current(dir, &orig_text, &working_text)?;
    }

    if let Some((exp, exp_range, custom_path)) = deferred_export {
        let session = nada_core::Session::from_text(dir, &working_text)?;
        let (start_beats, end_beats) = if exp_range.as_deref() == Some("loop") {
            let mut cur_start: Option<f64> = None;
            let mut cur_end: Option<f64> = None;
            for op in &loop_ops {
                match op {
                    CliLoopOp::Section(sec_name) => {
                        let sec = project
                            .sections
                            .get(sec_name)
                            .or_else(|| {
                                project
                                    .sections
                                    .iter()
                                    .find(|(k, _)| k.eq_ignore_ascii_case(sec_name))
                                    .map(|(_, v)| v)
                            })
                            .ok_or_else(|| {
                                format!("unknown loop_section {sec_name:?} for loop export")
                            })?;
                        cur_start = Some(sec.start_beats);
                        cur_end = Some(sec.start_beats + sec.length_beats);
                    }
                    CliLoopOp::Explicit(s_opt, e_opt) => {
                        if let Some(s) = s_opt {
                            cur_start = Some(*s);
                        }
                        if let Some(e) = e_opt {
                            cur_end = Some(*e);
                        }
                    }
                }
            }
            if let (Some(s), Some(e)) = (cur_start, cur_end)
                && e > s
            {
                (Some(s), Some(e))
            } else {
                return Err(
                    "loop export in CLI requires valid loop_section or loop_start_beat < loop_end_beat"
                        .into(),
                );
            }
        } else {
            (None, None)
        };

        let default_name = match exp.as_str() {
            "stems" => "stems",
            "mp3" => "mix-320kbps.mp3",
            "wav_16" => "mix-16bit.wav",
            "wav_24" => "mix-24bit.wav",
            _ => "mix-32bit.wav",
        };
        let explicit_out = custom_path.map(|raw| {
            let p = std::path::PathBuf::from(raw);
            if p.is_absolute() { p } else { dir.join(p) }
        });
        let options = nada_core::ExportOptions {
            bit_depth: match exp.as_str() {
                "wav_16" => nada_core::BitDepth::Int16,
                "wav_24" | "stems" => nada_core::BitDepth::Int24,
                _ => nada_core::BitDepth::Float32,
            },
            sample_rate: 48_000,
            start_beats,
            end_beats,
            tail_mode: nada_core::TailMode::Auto,
            normalize_peak_db: Some(-1.0),
            track: None,
        };
        if exp == "stems" {
            let (out_dir, reserved_fresh) = match explicit_out {
                Some(p) => (p, false),
                None => (
                    nada_core::export::create_unique_export_dir(
                        &session,
                        dir,
                        default_name,
                        &pre_turn_protected,
                    )?,
                    true,
                ),
            };
            let stems = match nada_core::export::export_all_stems_with_extra(
                &session,
                &out_dir,
                &options,
                None,
                &pre_turn_protected,
            ) {
                Ok(s) => s,
                Err(e) => {
                    if reserved_fresh {
                        let _ = std::fs::remove_dir(&out_dir);
                    }
                    return Err(e);
                }
            };
            eprintln!("[export] {} stems -> {}", stems.len(), out_dir.display());
        } else if exp == "mp3" {
            if let Some(ref out_path) = explicit_out {
                nada_core::export::ensure_safe_export_target_with_extra(
                    &session,
                    out_path,
                    &pre_turn_protected,
                )?;
            }
            let parent = explicit_out
                .as_deref()
                .and_then(|p| p.parent())
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(dir);
            let stage_dir =
                nada_core::export::create_exclusive_staging_dir(parent, "nada-cli-mp3-tmp")?;
            let tmp_wav = stage_dir.join("render.wav");
            let staged_mp3 = stage_dir.join("encoded.mp3");
            let mp3_res = (|| -> Result<(), String> {
                nada_core::export::export_wav_with_extra(
                    &session,
                    &tmp_wav,
                    &options,
                    None,
                    &pre_turn_protected,
                )?;
                let status = std::process::Command::new("ffmpeg")
                    .arg("-y")
                    .arg("-i")
                    .arg(&tmp_wav)
                    .args(["-ar", "48000", "-codec:a", "libmp3lame", "-b:a", "320k"])
                    .arg(&staged_mp3)
                    .status();
                match status {
                    Ok(s) if s.success() => {
                        let final_path = if let Some(out_path) = explicit_out {
                            nada_core::export::ensure_safe_export_target_with_extra(
                                &session,
                                &out_path,
                                &pre_turn_protected,
                            )?;
                            std::fs::rename(&staged_mp3, &out_path)
                                .map_err(|e| format!("{}: {e}", out_path.display()))?;
                            out_path
                        } else {
                            nada_core::export::publish_unique_export_file(
                                &session,
                                &staged_mp3,
                                dir,
                                default_name,
                                &pre_turn_protected,
                            )?
                        };
                        eprintln!("[export] 320 kbps MP3 -> {}", final_path.display());
                        Ok(())
                    }
                    Ok(_) => Err("ffmpeg exited with an error during MP3 export".into()),
                    Err(e) => Err(format!("Could not run ffmpeg for MP3 export: {e}")),
                }
            })();
            let _ = std::fs::remove_dir_all(&stage_dir);
            mp3_res?;
        } else if let Some(out_path) = explicit_out {
            nada_core::export::export_wav_with_extra(
                &session,
                &out_path,
                &options,
                None,
                &pre_turn_protected,
            )?;
            eprintln!("[export] WAV -> {}", out_path.display());
        } else {
            let stage_dir =
                nada_core::export::create_exclusive_staging_dir(dir, "nada-cli-wav-tmp")?;
            let staged_wav = stage_dir.join("render.wav");
            let wav_res = (|| -> Result<(), String> {
                nada_core::export::export_wav_with_extra(
                    &session,
                    &staged_wav,
                    &options,
                    None,
                    &pre_turn_protected,
                )?;
                let final_path = nada_core::export::publish_unique_export_file(
                    &session,
                    &staged_wav,
                    dir,
                    default_name,
                    &pre_turn_protected,
                )?;
                eprintln!("[export] WAV -> {}", final_path.display());
                Ok(())
            })();
            let _ = std::fs::remove_dir_all(&stage_dir);
            wav_res?;
        }
    }
    Ok(())
}

pub(super) fn parse_args<T: Parser>(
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
        value_name = "auto|anthropic|gemini|openai|agy"
    )]
    provider: AssistantProvider,
    #[arg(long, default_value = "bold", value_name = "subtle|bold|strange")]
    boldness: Boldness,
    #[arg(long, value_name = "id")]
    model: Option<String>,
    /// Compose with the Klankreis lens.
    #[arg(long)]
    klankreis: bool,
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
    provider: SoundProvider,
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

    #[test]
    fn ask_accepts_the_local_agy_provider() {
        let args = AskArgs::try_parse_from(["nada ask", "Listen", "--provider", "agy"]).unwrap();
        assert_eq!(args.provider, AssistantProvider::Agy);
    }

    #[test]
    fn ask_previews_a_room_action_before_committing_it() {
        let dir = nada_core::export::create_exclusive_staging_dir(
            &std::env::temp_dir(),
            "nada-ask-kamerband",
        )
        .unwrap();
        let text = r#"
            order = ["fluit"]
            [tracks.fluit]
            instrument = { kind = "bansuri" }
        "#;
        nada_core::new_project_from_text(&dir, text).unwrap();
        let path = dir.join(nada_core::PROJECT_FILE);
        let action = nada_agent::StudioAction::parse_json(r#"{"room_band":"mist"}"#).unwrap();
        let actions = &[action];
        finalize_cli_ask(&dir, None, actions, true).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        finalize_cli_ask(&dir, None, actions, false).unwrap();
        let project = nada_core::load(&dir).unwrap();
        let room = &project.returns[nada_core::room_band::KAMERBAND_RETURN];
        assert!(room.fx.iter().any(|fx| fx.kind == "memory"));
        assert_eq!(room.fx.last().unwrap().sidechain.as_deref(), Some("fluit"));
        nada_core::undo(&dir).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
