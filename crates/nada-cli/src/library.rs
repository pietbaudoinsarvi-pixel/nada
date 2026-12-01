use clap::{Parser, Subcommand, ValueEnum, error::ErrorKind};
use nada_core::{
    PROJECT_FILE, Project,
    library::{
        AssetSource, Library, LibraryError, LibraryFilter, LibraryId, LibraryKind, LibraryOrigin,
        LoadMode, MetaPatch, NewEntry, SampleInput,
    },
    project::Sound,
};
use serde_json::{Value, json};
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

#[derive(Parser)]
#[command(
    name = "nada library",
    about = "Browse, save and load portable Nada Library bundles"
)]
struct Args {
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    List {
        #[arg(long)]
        query: Option<String>,
        #[arg(long, value_parser = parse_kind)]
        kind: Option<LibraryKind>,
        #[arg(long, value_parser = parse_origin)]
        origin: Option<LibraryOrigin>,
        #[arg(long = "tag")]
        tags: Vec<String>,
        #[arg(long, action = clap::ArgAction::Set)]
        favorite: Option<bool>,
    },
    Show {
        id: LibraryId,
    },
    Save {
        dir: PathBuf,
        #[arg(long)]
        name: String,
        #[arg(long = "track")]
        tracks: Vec<String>,
        #[arg(long, value_parser = parse_bars)]
        bars: Option<(f64, f64)>,
        #[arg(long, default_value = "studio", value_parser = parse_origin)]
        origin: LibraryOrigin,
        #[arg(long, default_value = "")]
        detail: String,
        #[arg(long = "tag")]
        tags: Vec<String>,
        #[arg(long)]
        favorite: bool,
    },
    SaveSample {
        wav: PathBuf,
        #[arg(long)]
        name: String,
        #[arg(long, value_parser = clap::value_parser!(u8).range(0..=127))]
        root_note: Option<u8>,
        #[arg(long)]
        source_tempo_bpm: Option<f64>,
        #[arg(long)]
        key: Option<String>,
        #[arg(long = "tag")]
        tags: Vec<String>,
        #[arg(long)]
        favorite: bool,
    },
    Load {
        id: LibraryId,
        dir: PathBuf,
        #[arg(long)]
        mode: Mode,
        #[arg(long)]
        track: Option<String>,
    },
    Patch {
        id: LibraryId,
        #[arg(long)]
        name: Option<String>,
        #[arg(long, action = clap::ArgAction::Set)]
        favorite: Option<bool>,
        #[arg(long)]
        notes: Option<String>,
        #[arg(long = "tag", conflicts_with = "clear_tags")]
        tags: Vec<String>,
        #[arg(long)]
        clear_tags: bool,
    },
    Delete {
        id: LibraryId,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Mode {
    AddTracks,
    ReplaceSound,
    ImportSample,
    New,
}

fn parse_kind(value: &str) -> Result<LibraryKind, String> {
    serde_json::from_value(json!(value)).map_err(|_| "expected creation or sample".into())
}

fn parse_origin(value: &str) -> Result<LibraryOrigin, String> {
    serde_json::from_value(json!(value))
        .map_err(|_| "expected kweek, klanklab, studio, opname, paint or agent".into())
}

fn parse_bars(value: &str) -> Result<(f64, f64), String> {
    let parse = || {
        let (start, end) = value.split_once(':')?;
        let (start, end) = (start.parse::<f64>().ok()?, end.parse::<f64>().ok()?);
        (start.is_finite() && end.is_finite() && start >= 0.0 && end > start)
            .then_some((start, end))
    };
    parse().ok_or_else(|| "expected START:END in beats with 0 <= START < END".into())
}

pub(super) fn run(args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let args: Vec<_> = args.collect();
    let wants_json = args
        .iter()
        .take_while(|arg| *arg != "--")
        .any(|arg| arg == "--json");
    let parsed =
        match Args::try_parse_from(std::iter::once(OsString::from("nada library")).chain(args)) {
            Ok(parsed) => parsed,
            Err(error) if error.kind() == ErrorKind::DisplayHelp => {
                if wants_json {
                    println!(
                        "{}",
                        json!({"ok": true, "data": {"help": error.to_string()}})
                    );
                } else {
                    print!("{error}");
                }
                return Ok(());
            }
            Err(error) => {
                let code = if error.kind() == ErrorKind::ValueValidation
                    && error.to_string().contains("Invalid Library ID")
                {
                    "invalid_id"
                } else {
                    "invalid_input"
                };
                return fail(wants_json, code, error.to_string());
            }
        };
    match execute(parsed.command) {
        Ok(data) => {
            if parsed.json {
                println!("{}", json!({"ok": true, "data": data}));
            } else {
                print_human(&data);
            }
            Ok(())
        }
        Err(error) => fail(parsed.json, error.code(), error.to_string()),
    }
}

fn fail(json_output: bool, code: &str, message: String) -> Result<(), String> {
    if json_output {
        println!(
            "{}",
            json!({"ok": false, "error": {"code": code, "message": message}})
        );
        Err(String::new())
    } else {
        Err(message)
    }
}

fn print_human(data: &Value) {
    if let Some(entries) = data["entries"].as_array() {
        for entry in entries {
            println!(
                "{}  {}",
                entry["id"].as_str().unwrap_or_default(),
                entry["name"].as_str().unwrap_or_default()
            );
        }
        if let Some(warnings) = data["warnings"].as_array() {
            for warning in warnings {
                eprintln!(
                    "{}  {}",
                    warning["path"].as_str().unwrap_or_default(),
                    warning["message"].as_str().unwrap_or_default()
                );
            }
        }
    } else {
        println!(
            "{}",
            serde_json::to_string_pretty(data).expect("JSON value")
        );
    }
}

fn execute(command: Command) -> Result<Value, LibraryError> {
    let library = Library::open_default()?;
    Ok(match command {
        Command::List {
            query,
            kind,
            origin,
            tags,
            favorite,
        } => {
            let (entries, warnings) = library.list(&LibraryFilter {
                query,
                kind,
                origin,
                tags,
                favorite,
                has_craft: None,
            })?;
            json!({"entries": entries, "warnings": warnings})
        }
        Command::Show { id } => json!(library.get(&id)?.0),
        Command::Save {
            dir,
            name,
            tracks,
            bars,
            origin,
            detail,
            tags,
            favorite,
        } => {
            let text = project_text(&dir)?;
            let project = Project::parse(&text).map_err(LibraryError::InvalidProject)?;
            let new = NewEntry {
                name,
                origin,
                detail,
                tags,
                favorite,
                ..NewEntry::default()
            };
            json!(library.save_creation(
                new,
                &project,
                &tracks,
                bars,
                None,
                AssetSource::from_project(&dir),
                None
            )?)
        }
        Command::SaveSample {
            wav,
            name,
            root_note,
            source_tempo_bpm,
            key,
            tags,
            favorite,
        } => {
            let new = NewEntry {
                name,
                origin: LibraryOrigin::Opname,
                tags,
                favorite,
                ..NewEntry::default()
            };
            let sound = Sound {
                root_note,
                source_tempo_bpm,
                key,
                ..Sound::default()
            };
            json!(library.save_sample(new, SampleInput::File(&wav), &sound)?)
        }
        Command::Load {
            id,
            dir,
            mode,
            track,
        } => {
            let new = matches!(mode, Mode::New);
            let mode = match (mode, track) {
                (Mode::ReplaceSound, Some(track_name)) => {
                    LoadMode::ReplaceTrackSound { track_name }
                }
                (Mode::ReplaceSound, None) => {
                    return Err(LibraryError::InvalidInput(
                        "--track is required for replace-sound".into(),
                    ));
                }
                (_, Some(_)) => {
                    return Err(LibraryError::InvalidInput(
                        "--track is only used with replace-sound".into(),
                    ));
                }
                (Mode::AddTracks, None) => LoadMode::AddTracks,
                (Mode::ImportSample, None) => LoadMode::ImportSample,
                (Mode::New, None) => LoadMode::NewProject,
            };
            let original = if new {
                let path = dir.join(PROJECT_FILE);
                match fs::symlink_metadata(&path) {
                    Ok(_) => {
                        return Err(LibraryError::InvalidInput(format!(
                            "{} already contains a Nada project",
                            dir.display()
                        )));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                    Err(source) => return Err(LibraryError::Io { path, source }),
                }
                None
            } else {
                Some(project_text(&dir)?)
            };
            let target = original
                .as_deref()
                .map(Project::parse)
                .transpose()
                .map_err(LibraryError::InvalidProject)?
                .unwrap_or_default();
            let prepared = library.apply(&id, &target, Some(&dir), mode)?;
            let text = prepared
                .project
                .to_text()
                .map_err(LibraryError::InvalidProject)?;
            prepared.materialize_into(&dir)?;
            if let Some(original) = original {
                nada_core::commit_if_current(&dir, &original, &text)
            } else {
                nada_core::new_project_from_text(&dir, &text)
            }
            .map_err(LibraryError::InvalidProject)?;
            json!({"id": id, "added_tracks": prepared.added_tracks, "primary_track": prepared.primary_track, "imported_sound": prepared.imported_sound})
        }
        Command::Patch {
            id,
            name,
            favorite,
            notes,
            tags,
            clear_tags,
        } => {
            let tags = (clear_tags || !tags.is_empty()).then_some(tags);
            json!(library.patch(
                &id,
                MetaPatch {
                    name,
                    favorite,
                    notes,
                    tags,
                    detail: None
                }
            )?)
        }
        Command::Delete { id } => {
            library.delete(&id)?;
            json!({"id": id})
        }
    })
}

fn project_text(dir: &Path) -> Result<String, LibraryError> {
    let path = dir.join(PROJECT_FILE);
    fs::read_to_string(&path).map_err(|source| LibraryError::Io { path, source })
}
