use nada_core::{PROJECT_FILE, Project, Session};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let temp = std::env::temp_dir().canonicalize().unwrap();
        Self(nada_core::export::create_exclusive_staging_dir(&temp, "nada-cli-library").unwrap())
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn nada(root: &Path) -> Command {
    let mut cli = Command::new(env!("CARGO_BIN_EXE_nada"));
    cli.env("NADA_LIBRARY_DIR", root).arg("library");
    cli
}

fn json(output: Output, success: bool) -> Value {
    assert_eq!(
        output.status.success(),
        success,
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stdout)));
    assert_eq!(result["ok"], success);
    if success {
        result["data"].clone()
    } else {
        result["error"].clone()
    }
}

#[test]
fn library_cli_round_trip_and_json_errors() {
    let temp = Temp::new();
    let library = temp.0.join("library");
    let source = temp.0.join("project");
    let text = r#"
        key = "D minor"
        order = ["bas"]
        [tracks.bas]
        instrument = { kind = "synth" }
        [[tracks.bas.clips]]
        kind = "notes"
        start_beats = 0.0
        length_beats = 4.0
        notes = "0 38 3.5 0.8"
    "#;
    nada_core::new_project_from_text(&source, text).unwrap();
    let invoke = |args: &[&str]| nada(&library).args(args).output().unwrap();
    let saved = json(
        nada(&library)
            .arg("save")
            .arg(&source)
            .args([
                "--name",
                "Nachtkwik",
                "--track",
                "bas",
                "--bars",
                "1:3",
                "--origin",
                "kweek",
                "--detail",
                "Tegenspel",
                "--tag",
                "Glas",
                "--favorite",
                "--json",
            ])
            .output()
            .unwrap(),
        true,
    );
    assert_eq!(saved["id"], "n-nachtkwik");
    assert_eq!(saved["duration_s"], 1.0);
    assert_eq!(saved["favorite"], true);

    let mut damaged = library.join("n-damaged");
    fs::create_dir(&damaged).unwrap();
    damaged.push("entry.toml");
    fs::write(damaged, "[").unwrap();

    let listed = json(
        invoke(&[
            "list",
            "--query",
            "TEGENSPEL",
            "--kind",
            "creation",
            "--origin",
            "kweek",
            "--tag",
            "glas",
            "--favorite",
            "true",
            "--json",
        ]),
        true,
    );
    assert_eq!(listed["entries"].as_array().unwrap().len(), 1);
    assert_eq!(listed["warnings"].as_array().unwrap().len(), 1);
    assert_eq!(
        json(invoke(&["show", "n-nachtkwik", "--json"]), true),
        saved
    );
    let patched = json(
        invoke(&[
            "patch",
            "n-nachtkwik",
            "--name",
            "Kwikglas",
            "--favorite",
            "false",
            "--notes",
            "Een lange toon onder het refrein",
            "--clear-tags",
            "--json",
        ]),
        true,
    );
    assert_eq!(patched["name"], "Kwikglas");
    assert_eq!(patched["favorite"], false);
    assert_eq!(patched["tags"], serde_json::json!([]));

    let target = temp.0.join("target");
    nada_core::new_project(&target).unwrap();
    let before = fs::read_to_string(target.join(PROJECT_FILE)).unwrap();
    let loaded = json(
        nada(&library)
            .args(["load", "n-nachtkwik"])
            .arg(&target)
            .args(["--mode", "add-tracks", "--json"])
            .output()
            .unwrap(),
        true,
    );
    assert_eq!(loaded["added_tracks"], serde_json::json!(["bas"]));
    assert_eq!(Session::open(&target).unwrap().project.order, ["bas"]);
    nada_core::undo(&target).unwrap();
    assert_eq!(
        fs::read_to_string(target.join(PROJECT_FILE)).unwrap(),
        before
    );

    let standalone = temp.0.join("standalone");
    json(
        nada(&library)
            .args(["load", "n-nachtkwik"])
            .arg(&standalone)
            .args(["--mode", "new", "--json"])
            .output()
            .unwrap(),
        true,
    );
    assert_eq!(Session::open(&standalone).unwrap().project.order, ["bas"]);
    assert_eq!(
        json(invoke(&["delete", "n-nachtkwik", "--json"]), true)["id"],
        "n-nachtkwik"
    );
    assert_eq!(
        json(invoke(&["show", "n-nachtkwik", "--json"]), false)["code"],
        "not_found"
    );
    assert_eq!(
        json(invoke(&["show", "n-../bad", "--json"]), false)["code"],
        "invalid_id"
    );
    assert_eq!(
        json(invoke(&["list", "--favorite", "maybe", "--json"]), false)["code"],
        "invalid_input"
    );
}

#[test]
fn library_cli_validates_root_and_imports_samples() {
    let temp = Temp::new();
    for root in ["", "relative"] {
        let stdout = nada(Path::new(root))
            .args(["list", "--json"])
            .output()
            .unwrap();
        assert_eq!(json(stdout, false)["code"], "invalid_library_root");
    }
    let library = temp.0.join("library");
    let sample = temp.0.join("voice.wav");
    let mut wav = hound::WavWriter::create(
        &sample,
        hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for n in 0..2000 {
        wav.write_sample((n % 100 - 50) as i16 * 30).unwrap();
    }
    wav.finalize().unwrap();
    let entry = json(
        nada(&library)
            .arg("save-sample")
            .arg(&sample)
            .args([
                "--name",
                "Voice",
                "--root-note",
                "50",
                "--source-tempo-bpm",
                "108",
                "--key",
                "D minor",
                "--json",
            ])
            .output()
            .unwrap(),
        true,
    );
    assert_eq!(entry["kind"], "sample");
    let project_dir = temp.0.join("project");
    nada_core::new_project(&project_dir).unwrap();
    let load = || {
        json(
            nada(&library)
                .args(["load", "n-voice"])
                .arg(&project_dir)
                .args(["--mode", "import-sample", "--json"])
                .output()
                .unwrap(),
            true,
        )
    };
    assert_eq!(load()["imported_sound"], "voice");
    assert_eq!(load()["imported_sound"], "voice-2");
    let project =
        Project::parse(&fs::read_to_string(project_dir.join(PROJECT_FILE)).unwrap()).unwrap();
    assert_eq!(project.sounds["voice"].root_note, Some(50));
    assert_eq!(project.sounds["voice-2"].source_tempo_bpm, Some(108.0));
    assert_ne!(project.sounds["voice"].file, project.sounds["voice-2"].file);
}
