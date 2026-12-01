use nada_core::{PROJECT_FILE, Project, room_band::KAMERBAND_RETURN};
use std::{fs, path::PathBuf, process::Command};

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn room_sets_a_shared_space_in_one_undoable_revision() {
    let temp = Temp(
        nada_core::export::create_exclusive_staging_dir(&std::env::temp_dir(), "nada-cli-room")
            .unwrap(),
    );
    let text = r#"
        order = ["bamboefluit", "koor", "bas"]
        return_order = ["echo"]
        [returns.echo]
        [tracks.bamboefluit]
        instrument = { kind = "bansuri" }
        [tracks.koor]
        instrument = { kind = "synth" }
        [tracks.bas]
        instrument = { kind = "synth" }
    "#;
    nada_core::new_project_from_text(&temp.0, text).unwrap();
    let run = |subcommand, args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_nada"))
            .arg(subcommand)
            .arg(&temp.0)
            .args(args)
            .output()
            .unwrap()
    };
    let output = run("room", &["--feel", "zaal", "--amount", "0.5"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("Open kapel"));
    let path = temp.0.join(PROJECT_FILE);
    let saved = fs::read_to_string(&path).unwrap();
    let project = Project::parse(&saved).unwrap();
    assert!(project.returns.contains_key(KAMERBAND_RETURN));
    assert_eq!(project.return_order, ["echo", KAMERBAND_RETURN]);
    assert!((project.tracks["koor"].sends[KAMERBAND_RETURN] - (-12.3)).abs() < 1e-9);
    assert!(!project.tracks["bas"].sends.contains_key(KAMERBAND_RETURN));
    assert_eq!(
        project.tracks["koor"].fx[0].sidechain.as_deref(),
        Some("bamboefluit")
    );
    assert!(
        run("room", &["--amount", "0.5", "--feel", "zaal"])
            .status
            .success()
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), saved);
    for args in [
        ["--feel", "kelder"],
        ["--amount", "NaN"],
        ["--amount", "1.1"],
    ] {
        assert!(!run("room", &args).status.success());
        assert_eq!(fs::read_to_string(&path).unwrap(), saved);
    }
    assert!(run("undo", &[]).status.success());
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
}
