use nada_core::{PROJECT_FILE, Project};
use std::{fs, path::PathBuf, process::Command};

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn balance_reports_tracks_and_commits_one_valid_revision() {
    let temp = Temp(
        nada_core::export::create_exclusive_staging_dir(&std::env::temp_dir(), "nada-cli-balance")
            .unwrap(),
    );
    let text = r#"
        order = ["koor", "orgel"]
        [tracks.koor]
        instrument = { kind = "synth" }
        [[tracks.koor.clips]]
        kind = "notes"
        start_beats = 0.0
        length_beats = 4.0
        notes = "0 D3 3.5 0.8"
        [tracks.orgel]
        instrument = { kind = "synth" }
        [[tracks.orgel.clips]]
        kind = "notes"
        start_beats = 0.0
        length_beats = 4.0
        notes = "0 A3 3.5 0.8"
    "#;
    nada_core::new_project_from_text(&temp.0, text).unwrap();
    let run = |subcommand| {
        let output = Command::new(env!("CARGO_BIN_EXE_nada"))
            .arg(subcommand)
            .arg(&temp.0)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    let report = run("balance");
    assert!(report.contains("Klankbalans"));
    for track in ["koor", "orgel"] {
        assert!(report.lines().any(|line| line.contains(track)
            && line.contains("Begeleiding")
            && line.contains("LUFS")));
    }
    assert!(run("check").contains("Valid project"));
    let project = Project::parse(&fs::read_to_string(temp.0.join(PROJECT_FILE)).unwrap()).unwrap();
    assert!(project.tracks["koor"].pan < 0.0);
    assert!(project.tracks["orgel"].pan > 0.0);
    run("undo");
    assert_eq!(fs::read_to_string(temp.0.join(PROJECT_FILE)).unwrap(), text);
}
