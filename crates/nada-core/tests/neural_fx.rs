//! Chimera, NeuralAmp and the five experimental effects as project devices.
use nada_core::{Engine, Project, describe};
use std::path::{Path, PathBuf};

const TEXT: &str = include_str!("data/neural_fx.toml");

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/first")
}

#[test]
fn every_new_device_validates_round_trips_and_renders_clean_stereo() {
    let project = Project::parse(TEXT).unwrap();
    let canonical = project.to_text().unwrap();
    assert_eq!(Project::parse(&canonical).unwrap(), project);
    assert_eq!(
        Project::parse(&canonical).unwrap().to_text().unwrap(),
        canonical
    );
    assert!(canonical.contains(
        "corners = [\n    \"glass\",\n    \"throat_choir\",\n    \"reed\",\n    \"ice_marimba\",\n]"
    ));
    assert!(canonical.contains(r#"model_a = "tape_console""#));
    assert!(
        !canonical.contains("model_b = \"tweed_grit\""),
        "defaults stay implicit"
    );

    let mut engine = Engine::prepare(&project, &dir(), None).unwrap();
    let mut wave = vec![[0f32; 2]; engine.duration() as usize];
    engine.render(&mut wave);
    assert!(wave.iter().flatten().all(|x| x.is_finite()));
    let peak = wave.iter().flatten().fold(0f32, |m, x| m.max(x.abs()));
    assert!(peak > 0.05 && peak <= 1.0, "peak {peak}");
    let side: f32 = wave.iter().map(|f| (f[0] - f[1]).abs()).sum();
    assert!(side > 1.0, "the new devices keep a stereo image");

    for track in ["lead", "keys"] {
        let mut stem = Engine::prepare(&project, &dir(), Some(track)).unwrap();
        let mut wave = vec![[0f32; 2]; 48_000];
        stem.render(&mut wave);
        assert!(
            wave.iter().flatten().any(|x| x.abs() > 1e-3),
            "{track} is silent"
        );
    }
}

#[test]
fn chimera_alone_sits_beside_the_synth_without_clipping() {
    let chord = "notes='''\n0 C4 3 1\n0 E4 3 1\n0 G4 3 1\n0 B4 3 1\n1 D5 2 1\n'''";
    let render = |kind: &str| {
        let text = format!(
            "order=['k']\n[tracks.k.instrument]\nkind='{kind}'\n[[tracks.k.clips]]\nkind='notes'\nstart_beats=0\nlength_beats=4\n{chord}"
        );
        let mut engine = Engine::prepare(&Project::parse(&text).unwrap(), &dir(), None).unwrap();
        let mut wave = vec![[0f32; 2]; engine.duration() as usize];
        engine.render(&mut wave);
        wave.iter().flatten().fold(0f32, |m, x| m.max(x.abs()))
    };
    let (chimera, synth) = (render("chimera"), render("synth"));
    assert!(chimera < 1.0, "chimera chord peaks at {chimera}");
    assert!(
        chimera > synth / 8.,
        "chimera {chimera} is far below synth {synth}"
    );
}

#[test]
fn new_device_fields_are_checked_with_clear_messages() {
    let errors = |from: &str, to: &str| {
        assert!(TEXT.contains(from), "{from}");
        Project::parse(&TEXT.replacen(from, to, 1)).unwrap_err()
    };
    assert!(errors(r#""ice_marimba"]"#, r#""ice_marimbas"]"#).contains(
        "tracks.lead.instrument.corners[3]: \"ice_marimbas\" is neither a sound nor an archetype"
    ));
    assert!(errors(r#", "ice_marimba"]"#, "]").contains("list exactly four corners"));
    assert!(
        errors(
            "kind = \"synth\"",
            "kind = \"synth\"\ncorners = [\"glass\"]"
        )
        .contains("only chimera has corners")
    );
    assert!(
        errors(
            "kind = \"gravity\"",
            "kind = \"gravity\"\nmodel_a = \"tweed_grit\""
        )
        .contains("tracks.keys.fx[0].model_a: only neural_amp loads amp models")
    );
    assert!(
        errors(
            "kind = \"mirror\"",
            "kind = \"mirror\"\nsidechain = \"lead\""
        )
        .contains("only compressor, symbiosis and bridge accept a partner track")
    );
    assert!(errors("sidechain = \"lead\"", "sidechain = \"nobody\"").contains("no track named"));

    let missing = Project::parse(&TEXT.replace("\"tape_console\"", "\"no_such_capture\"")).unwrap();
    let error = Engine::prepare(&missing, &dir(), None).err().unwrap();
    assert!(
        error.contains("tracks.lead.fx[0].model_a: no rig named \"no_such_capture\""),
        "{error}"
    );
}

#[test]
fn describe_documents_every_new_device_and_field() {
    let reference = describe();
    for needle in [
        "chimera (instrument)",
        "neural_amp (effect)",
        "memory (effect)",
        "gravity (effect)",
        "erosion (effect)",
        "mirror (effect)",
        "symbiosis (effect)",
        "corners = [",
        "model_a",
        "model_b",
        "orbit_shape  off|lissajous|figure8|drift|chaos [lissajous]",
        "material  rust|frost|wind|moss [frost]",
        "Symbiosis takes sidechain",
    ] {
        assert!(reference.contains(needle), "describe lacks {needle:?}");
    }
}
