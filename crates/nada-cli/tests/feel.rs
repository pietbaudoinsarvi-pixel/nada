use nada_core::{
    PROJECT_FILE, Project,
    project::{Clip, parse_tuned_notes},
};
use std::{fs, path::PathBuf, process::Command};

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn feel_shapes_flat_velocities_and_commits_one_valid_revision() {
    let temp = Temp(
        nada_core::export::create_exclusive_staging_dir(&std::env::temp_dir(), "nada-cli-feel")
            .unwrap(),
    );
    let original = r#"
        tempo_bpm = 96
        order = ["bamboefluit"]
        [tracks.bamboefluit]
        instrument = { kind = "bansuri" }
        [[tracks.bamboefluit.clips]]
        kind = "notes"
        start_beats = 0.0
        length_beats = 4.0
        notes = "0 D4 0.9 0.80\n1 F4-13.686286c 0.9 0.80\n2 A4 0.9 0.80\n3 G4 0.9 0.80"
    "#;
    nada_core::new_project_from_text(&temp.0, original).unwrap();
    let path = temp.0.join(PROJECT_FILE);
    let run = |options: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_nada"))
            .arg("feel")
            .arg(&temp.0)
            .args(options)
            .output()
            .unwrap()
    };
    assert!(!run(&["--preset", "onbekend"]).status.success());
    assert_eq!(fs::read_to_string(&path).unwrap(), original);

    for (options, preset, apex) in [
        (&[][..], "Natuurlijke hand", 0.880),
        (&["--preset", "adem"][..], "Zachte adem", 0.840),
        (&["--preset", "zang"][..], "Vrije zang", 0.940),
    ] {
        let output = run(options);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8(output.stdout).unwrap().trim(),
            format!(
                "Levend spel ({preset}): 4 noten op 1 spoor kregen een natuurlijke frase-boog."
            )
        );
        let project = Project::parse(&fs::read_to_string(&path).unwrap()).unwrap();
        let Clip::Notes(clip) = &project.tracks["bamboefluit"].clips[0] else {
            panic!("expected a note clip");
        };
        let notes = parse_tuned_notes(&clip.notes).unwrap();
        assert_eq!(notes.len(), 4);
        assert_eq!(notes[0].start_beats, 0.);
        assert_ne!(notes[1].start_beats, 1.);
        assert_eq!(notes[1].cents, -13.686_286);
        assert!(notes[0].velocity < notes[1].velocity && notes[1].velocity < notes[2].velocity);
        assert_eq!(notes[2].velocity, apex);
        assert!(notes[2].velocity > notes[3].velocity + 0.2);
        nada_core::undo(&temp.0).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        assert!(nada_core::undo(&temp.0).is_err());
    }
}
