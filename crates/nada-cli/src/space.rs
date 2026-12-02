use crate::assistant::parse_args;
use clap::Parser;
use nada_agent::{SpaceAction, StudioAction};
use nada_core::{
    PROJECT_FILE, Project, commit_if_current,
    project::{ListenMode, SpacePreset},
};
use std::{ffi::OsString, fs, path::Path};

#[derive(Parser)]
#[command(override_usage = "nada space <dir> <track> [options]")]
struct SpaceArgs {
    track: String,
    #[arg(long, allow_negative_numbers = true)]
    angle: Option<f64>,
    #[arg(long, allow_negative_numbers = true)]
    height: Option<f64>,
    #[arg(long)]
    distance: Option<f64>,
    #[arg(long)]
    orbit: Option<f64>,
    #[arg(long, value_name = "0..1")]
    doppler: Option<f64>,
    #[arg(long, value_parser = parse_preset)]
    preset: Option<SpacePreset>,
    #[arg(long, conflicts_with_all = ["angle", "height", "distance", "orbit", "doppler", "preset"])]
    off: bool,
    #[arg(long, value_parser = parse_mode)]
    listen: Option<ListenMode>,
}

fn parse_preset(s: &str) -> Result<SpacePreset, String> {
    SpacePreset::from_slug(s).ok_or_else(|| "kies oor, voor, achter, boven of rondom".into())
}
fn parse_mode(s: &str) -> Result<ListenMode, String> {
    ListenMode::from_slug(s).ok_or_else(|| "kies koptelefoon of speakers".into())
}

pub(super) fn run(dir: &Path, args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let Some(args) = parse_args::<SpaceArgs>("nada space", args)? else {
        return Ok(());
    };
    let path = dir.join(PROJECT_FILE);
    let source =
        fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut project = Project::parse(&source)?;
    let track = args.track;
    let before = project
        .tracks
        .get(&track)
        .ok_or_else(|| format!("Onbekend spoor {track:?}"))?
        .space;
    let old_mode = project.listen_mode;
    let placement = SpaceAction {
        track: track.clone(),
        preset: args.preset,
        angle_deg: args.angle,
        height_deg: args.height,
        distance_m: args.distance,
        orbit: args.orbit,
        doppler: args.doppler,
        off: args.off,
    };
    let action = StudioAction {
        space: (placement.places_source() || placement.off).then_some(placement),
        listen_mode: args.listen,
        ..Default::default()
    };
    action.apply_space(&mut project)?;
    let space = project.tracks[&track].space;
    if space != before || project.listen_mode != old_mode {
        project.validate()?;
        commit_if_current(dir, &source, &project.to_text()?)?;
    }
    println!(
        "{}",
        serde_json::json!({"track": track, "space": space, "listen_mode": project.listen_mode})
    );
    Ok(())
}
