use nada_core::{PROJECT_FILE, Project};
use std::{fs, path::PathBuf, process::Command};

struct Sketch(PathBuf);

const SKETCH: &str = r#"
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

impl Sketch {
    fn new() -> Self {
        let dir = Self(
            nada_core::export::create_exclusive_staging_dir(&std::env::temp_dir(), "nada-cli-vorm")
                .unwrap(),
        );
        nada_core::new_project_from_text(&dir.0, SKETCH).unwrap();
        dir
    }

    fn run(&self, command: &str, options: &[&str]) -> String {
        let output = Command::new(env!("CARGO_BIN_EXE_nada"))
            .arg(command)
            .arg(&self.0)
            .args(options)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn text(&self) -> String {
        fs::read_to_string(self.0.join(PROJECT_FILE)).unwrap()
    }
}

impl Drop for Sketch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn arrange_writes_a_spiral_with_a_threshold_in_one_revision() {
    let sketch = Sketch::new();
    assert!(
        sketch
            .run("arrange", &["--shape", "spiraal"])
            .contains("Spiraal naar stilte")
    );
    let arranged = Project::parse(&sketch.text()).unwrap();
    assert_eq!(arranged.sections.len(), 4);
    assert!(arranged.tide.iter().any(|point| point.snap));
    assert!(arranged.tracks["koor"].clips.len() > 1);
    sketch.run("undo", &[]);
    assert_eq!(sketch.text(), SKETCH);
}

#[test]
fn finish_writes_balancing_and_the_selected_master_in_one_revision() {
    let sketch = Sketch::new();
    assert!(
        sketch
            .run("finish", &["--style", "vinyl"])
            .contains("Warme plaat")
    );
    let finished = Project::parse(&sketch.text()).unwrap();
    assert!(finished.tracks["koor"].pan < 0.);
    assert!(finished.tracks["orgel"].pan > 0.);
    assert!(
        finished
            .master
            .fx
            .iter()
            .any(|fx| fx.name.as_deref() == Some("ai_master_limiter"))
    );
    sketch.run("undo", &[]);
    assert_eq!(sketch.text(), SKETCH);
}
