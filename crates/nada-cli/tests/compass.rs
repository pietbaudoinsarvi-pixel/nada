use nada_core::PROJECT_FILE;
use std::{fs, path::PathBuf, process::Command};

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn compass_prints_three_musical_next_steps_without_editing_the_loop() {
    let temp = Temp(
        nada_core::export::create_exclusive_staging_dir(&std::env::temp_dir(), "nada-cli-compass")
            .unwrap(),
    );
    let text = r#"
        key = "D minor"
        tempo_bpm = 92
        order = ["bamboefluit"]
        [tracks.bamboefluit]
        instrument = { kind = "bansuri" }
        [[tracks.bamboefluit.clips]]
        kind = "notes"
        start_beats = 0
        length_beats = 8
        notes = "0 D4 1.8 0.76\n2 F4 1.8 0.78\n4 A4 2.0 0.80\n6 G4 1.8 0.74"
    "#;
    nada_core::new_project_from_text(&temp.0, text).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_nada"))
        .arg("compass")
        .arg(&temp.0)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = String::from_utf8(output.stdout).unwrap();
    assert!(report.starts_with("3 gerichte vervolgstappen gevonden voor dit stuk."));
    for (title, reason, button) in [
        (
            "Warme grond onder je stuk",
            "een rustige vloer onderin",
            "Leg grondtoon onder",
        ),
        (
            "Laat intervallen stil inklappen",
            "zuiver op je grondtoon",
            "Zet Reine klank aan",
        ),
        (
            "Van lus naar heel stuk",
            "adempauze en zachte landing",
            "Maak heel stuk",
        ),
    ] {
        let hint = report
            .split("\n\n")
            .find(|hint| hint.starts_with(title))
            .unwrap();
        assert!(hint.contains(reason), "{hint}");
        assert!(hint.contains(button), "{hint}");
    }
    assert_eq!(fs::read_to_string(temp.0.join(PROJECT_FILE)).unwrap(), text);
}
