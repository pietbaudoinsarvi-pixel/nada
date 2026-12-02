use nada_core::{PROJECT_FILE, Project, project::Clip};
use std::{fs, path::PathBuf, process::Command};

struct Piece(PathBuf);
impl Drop for Piece {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn chant_persists_school_and_ornament_in_one_checked_revision() {
    let dir = Piece(
        nada_core::export::create_exclusive_staging_dir(&std::env::temp_dir(), "nada-chant")
            .unwrap(),
    );
    let original = r#"
key = "D minor"
order = ["fluit"]
[tracks.fluit]
instrument = {kind = "bansuri"}
[[tracks.fluit.clips]]
kind = "notes"
start_beats = 0.0
length_beats = 8.0
notes = "0 D5 0.6 0.8\n1 A4 2.5 0.9\n4 G4 0.5 0.6\n5 D4 1 0.7"
"#;
    nada_core::new_project_from_text(&dir.0, original).unwrap();
    let run = |cmd, args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_nada"))
            .arg(cmd)
            .arg(&dir.0)
            .args(args)
            .output()
            .unwrap()
    };
    let chant = run(
        "chant",
        &["vikarsana", "--school", "jaiminiya", "--track", "fluit"],
    );
    assert!(
        chant.status.success(),
        "{}",
        String::from_utf8_lossy(&chant.stderr)
    );
    let path = dir.0.join(PROJECT_FILE);
    let text = fs::read_to_string(&path).unwrap();
    let piece = Project::parse(&text).unwrap();
    assert_eq!(piece.chant_school.as_deref(), Some("jaiminiya"));
    let Clip::Notes(clip) = &piece.tracks["fluit"].clips[0] else {
        panic!("expected notes")
    };
    assert!(clip.notes.contains("~karsana:"));
    for flags in [
        &["parvan", "--track", "missing"][..],
        &["virama", "--school", "unknown"],
        &["unknown"],
    ] {
        assert!(!run("chant", flags).status.success());
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }
    assert!(run("undo", &[]).status.success());
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    assert!(run("chant", &["parvan"]).status.success());
}
