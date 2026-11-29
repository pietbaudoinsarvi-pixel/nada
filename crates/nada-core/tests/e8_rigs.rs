use nada_core::{
    Project,
    project::Setting,
    rigs::{apply_e8_composition_arc, apply_e8_drum_warp},
};

#[test]
fn drums_pads_and_kit_notes_survive_the_two_insert_warp() {
    let mut project = Project::parse(
        r#"
order = ["pads", "kit"]
[sounds.kick]
file = "kick.wav"
[sounds.snare]
file = "snare.wav"
[tracks.pads.instrument]
kind = "drums"
[tracks.pads.instrument.pads.36]
sound = "kick"
gain_db = -3
[tracks.pads.instrument.pads.38]
sound = "snare"
choke_group = 1
[[tracks.pads.clips]]
kind = "notes"
start_beats = 0
length_beats = 2
notes = "0 36 .2 .8\n1 38 .2 .6"
[tracks.kit.instrument]
kind = "kit"
[[tracks.kit.clips]]
kind = "notes"
start_beats = 0
length_beats = 2
notes = "0 36 .2 .8\n1 38 .2 .6"
"#,
    )
    .unwrap();
    let original = project.clone();
    for track in ["pads", "kit"] {
        let _ = apply_e8_drum_warp(&mut project, track, 15, 0.7, 0.4).unwrap();
        let warped = &project.tracks[track];
        assert_eq!(warped.instrument, original.tracks[track].instrument);
        assert_eq!(warped.clips, original.tracks[track].clips);
        assert_eq!(
            warped
                .fx
                .iter()
                .map(|fx| fx.kind.as_str())
                .collect::<Vec<_>>(),
            ["e8", "bridge"]
        );
        assert_eq!(warped.fx[0].params["root"], Setting::Number(15.));
    }
    assert_eq!(project.sounds, original.sounds);
    assert_eq!(
        Project::parse(&project.to_text().unwrap()).unwrap(),
        project
    );
}

#[test]
fn composition_arc_round_trips_and_invalid_root_is_atomic() {
    let mut project =
        Project::parse("order = ['line']\n[tracks.line.instrument]\nkind = 'synth'").unwrap();
    let before = project.clone();
    assert!(apply_e8_composition_arc(&mut project, "line", 240, 8).is_err());
    assert_eq!(project, before);
    assert!(apply_e8_composition_arc(&mut project, "line", 15, 0).is_err());
    assert_eq!(project, before);
    apply_e8_composition_arc(&mut project, "line", 15, 8).unwrap();
    let roundtrip = Project::parse(&project.to_text().unwrap()).unwrap();
    assert_eq!(roundtrip, project);
    let lane = &roundtrip.tracks["line"].automation["fx.e8.root"];
    assert_eq!(
        lane.iter().map(|(_, v)| v.clone()).collect::<Vec<_>>(),
        [15., 12., 5., 15.].map(Setting::Number)
    );
    assert_eq!(lane.first().unwrap().0, 0.0);
    assert_eq!(lane.last().unwrap().0, 28.0);
    assert!(roundtrip.tide[1].snap);
}
