use crate::assistant::parse_args;
use clap::Parser;
use nada_agent::StudioAction;
use nada_core::{
    PROJECT_FILE, Project, commit_if_current,
    orbit_rhythm::{OrbitRatio, OrbitSettings},
};
use std::{ffi::OsString, fs, path::Path};

#[derive(Parser)]
#[command(override_usage = "nada orbit <dir> [options]")]
struct Args {
    #[arg(long)]
    track: Option<String>,
    #[arg(long, value_name = "34|345|579|4567|phi", value_parser = parse_ratio)]
    ratio: Option<OrbitRatio>,
    #[arg(long, allow_negative_numbers = true, value_name = "-1..1")]
    converge: Option<f64>,
    #[arg(long, value_name = "0..1")]
    density: Option<f64>,
    #[arg(long, value_name = "0..1")]
    collision: Option<f64>,
}

fn parse_ratio(s: &str) -> Result<OrbitRatio, String> {
    serde_json::from_value(serde_json::Value::String(s.into())).map_err(|e| e.to_string())
}

pub(super) fn run(dir: &Path, args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let Some(args) = parse_args::<Args>("nada orbit", args)? else {
        return Ok(());
    };
    let defaults = OrbitSettings::default();
    let settings = OrbitSettings {
        ratio: args.ratio.unwrap_or(defaults.ratio),
        converge: args.converge.unwrap_or(defaults.converge),
        density: args.density.unwrap_or(defaults.density),
        collision: args.collision.unwrap_or(defaults.collision),
    };
    settings.validate()?;
    let path = dir.join(PROJECT_FILE);
    let source = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut project = Project::parse(&source)?;
    let action = StudioAction {
        select_track: args.track,
        orbit_rhythm: Some(settings),
        ..Default::default()
    };
    let summary = action.apply_orbit(&mut project, None)?;
    commit_if_current(dir, &source, &project.to_text()?)?;
    println!(
        "{}",
        serde_json::json!({"orbit_rhythm":settings,"summary":summary})
    );
    Ok(())
}
