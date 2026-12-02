use nada_core::{PROJECT_FILE, Project};
use std::{fs, path::PathBuf, process::Command};

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn space_edits_one_revision_preserves_unspecified_coordinates_and_supports_inspection() {
    let temp = Temp(
        nada_core::export::create_exclusive_staging_dir(&std::env::temp_dir(), "nada-cli-space")
            .unwrap(),
    );
    let original = "order = ['fluit']\n[tracks.fluit]\npan = 0.2\n";
    nada_core::new_project_from_text(&temp.0, original).unwrap();
    let run = |cmd, args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_nada"))
            .arg(cmd)
            .arg(&temp.0)
            .args(args)
            .output()
            .unwrap()
    };
    let read = || fs::read_to_string(temp.0.join(PROJECT_FILE)).unwrap();
    let space = |args: &[&str]| {
        let mut flags = vec!["fluit"];
        flags.extend(args);
        let output = run("space", &flags);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    assert!(space(&[])["space"].is_null());
    assert_eq!(read(), original);
    assert_eq!(space(&["--listen", "speakers"])["listen_mode"], "speakers");
    assert!(
        Project::parse(&read()).unwrap().tracks["fluit"]
            .space
            .is_none()
    );
    assert!(run("undo", &[]).status.success());
    assert_eq!(read(), original);
    let initial = space(&[
        "--preset", "achter", "--height", "-30", "--listen", "speakers",
    ]);
    assert_eq!(initial["space"]["angle_deg"], -142.);
    assert_eq!(initial["space"]["height_deg"], -30.);
    let saved = read();
    let next = space(&["--angle", "-78", "--orbit", "0.42", "--doppler", "0.65"]);
    assert_eq!(next["space"]["angle_deg"], -78.);
    assert_eq!(next["space"]["distance_m"], 1.4);
    assert_eq!(next["space"]["doppler"], 0.65);
    assert_eq!(
        Project::parse(&read()).unwrap().tracks["fluit"]
            .space
            .unwrap()
            .doppler,
        0.65
    );
    assert_eq!(next["listen_mode"], "speakers");
    assert!(run("undo", &[]).status.success());
    assert_eq!(read(), saved);
    for args in [
        vec!["fluit", "--distance", "0.24"],
        vec!["fluit", "--angle", "NaN"],
        vec!["fluit", "--off", "--height", "1"],
        vec!["fluit", "--doppler", "1.01"],
        vec!["fluit", "--off", "--doppler", "0.5"],
        vec!["mist", "--listen", "koptelefoon"],
    ] {
        assert!(!run("space", &args).status.success());
        assert_eq!(read(), saved);
    }
    assert!(space(&["--off"])["space"].is_null());
    assert_eq!(Project::parse(&read()).unwrap().tracks["fluit"].pan, 0.2);
}
