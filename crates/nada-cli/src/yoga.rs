use crate::assistant::parse_args;
use clap::{Parser, builder::PossibleValuesParser};
use nada_core::{
    PROJECT_FILE, Project, commit_if_current,
    nada_yoga::{RAGA_SLUGS, TANPURA_STRINGS, TUNING_SLUGS, add_tanpura_track, apply_sadhana_arc},
};
use std::{ffi::OsString, fs, path::Path};

#[derive(Parser)]
#[command(override_usage = "nada shruti <dir> [options]")]
struct ShrutiArgs {
    #[arg(long, value_parser = PossibleValuesParser::new(TUNING_SLUGS))]
    tuning: Option<String>,
    #[arg(long, value_parser = PossibleValuesParser::new(RAGA_SLUGS))]
    raga: Option<String>,
    #[arg(long, value_parser = unit)]
    ascent: Option<f64>,
}

#[derive(Parser)]
#[command(override_usage = "nada tanpura <dir> [options]")]
struct TanpuraArgs {
    #[arg(long, conflicts_with = "off")]
    on: bool,
    #[arg(long)]
    off: bool,
    #[arg(long, value_parser = PossibleValuesParser::new(TANPURA_STRINGS))]
    string: Option<String>,
    #[arg(long, value_parser = unit)]
    jawari: Option<f64>,
    /// Add the configured drone as a playable arrangement track.
    #[arg(long)]
    track: bool,
}

#[derive(Parser)]
#[command(override_usage = "nada sadhana <dir> [options]")]
struct SadhanaArgs {
    #[arg(long, value_parser = unit)]
    start: Option<f64>,
    #[arg(long, value_parser = unit)]
    peak: Option<f64>,
}

fn unit(value: &str) -> Result<f64, String> {
    value
        .parse()
        .ok()
        .filter(|n| (0.0..=1.0).contains(n))
        .ok_or_else(|| "expected a number in 0..1".into())
}

pub(super) fn run(
    command: &str,
    dir: &Path,
    args: impl Iterator<Item = OsString>,
) -> Result<(), String> {
    match command {
        "shruti" => {
            if let Some(args) = parse_args::<ShrutiArgs>("nada shruti", args)? {
                update(dir, |project| {
                    let action = nada_agent::StudioAction {
                        set_tuning: args.tuning,
                        set_raga: args.raga,
                        set_ascent: args.ascent,
                        ..Default::default()
                    };
                    action.apply_klankreis(project);
                    serde_json::json!({
                        "tuning": project.tuning.as_deref().unwrap_or("12tet"),
                        "raga": project.raga,
                        "ascent": project.ascent,
                    })
                })?;
            }
        }
        "tanpura" => {
            if let Some(args) = parse_args::<TanpuraArgs>("nada tanpura", args)? {
                update(dir, |project| {
                    let action = nada_agent::StudioAction {
                        set_tanpura: (args.on || args.off).then_some(args.on),
                        ..Default::default()
                    };
                    action.apply_klankreis(project);
                    if let Some(string) = args.string {
                        project.tanpura.get_or_insert_with(Default::default).string = Some(string);
                    }
                    if let Some(jawari) = args.jawari {
                        project.tanpura.get_or_insert_with(Default::default).jawari = Some(jawari);
                    }
                    let track = args.track.then(|| add_tanpura_track(project));
                    serde_json::json!({
                        "tanpura": project.tanpura,
                        "track": track,
                    })
                })?;
            }
        }
        "sadhana" => {
            if let Some(args) = parse_args::<SadhanaArgs>("nada sadhana", args)? {
                update(dir, |project| {
                    let start = args.start.or(project.ascent).unwrap_or(0.0);
                    let peak = args.peak.or(project.ascent).unwrap_or(0.5);
                    let summary = apply_sadhana_arc(project, start, peak);
                    serde_json::json!({ "summary": summary })
                })?;
            }
        }
        _ => unreachable!("validated Yoga command"),
    }
    Ok(())
}

fn update(dir: &Path, edit: impl FnOnce(&mut Project) -> serde_json::Value) -> Result<(), String> {
    let path = dir.join(PROJECT_FILE);
    let text = fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let before = Project::parse(&text)?;
    let mut project = before.clone();
    let result = edit(&mut project);
    if project != before {
        commit_if_current(dir, &text, &project.to_text()?)?;
    }
    println!("{result}");
    Ok(())
}
