use nada_core::{
    Engine, Project,
    nada_yoga::{MelodicDir, ShrutiResolver},
};
use std::path::Path;

fn render(project: &Project, stem: &str, frames: usize) -> Vec<[f32; 2]> {
    let mut engine = Engine::prepare(project, Path::new("."), Some(stem)).unwrap();
    let mut audio = vec![[0.; 2]; frames];
    engine.render(&mut audio);
    audio
}

#[test]
fn kit_ducks_bass_on_kick_and_only_locked_clay_on_kick_and_snare_in_either_track_order() {
    for (receiver, params, pitch, should_dip) in [
        ("sub808", "grit=0.4", 36, true),
        ("sub808", "grit=0.4", 38, false),
        ("kala", "tegenstem=2, autonomous=false", 36, true),
        ("kala", "tegenstem=2, autonomous=false", 38, true),
        ("kala", "tegenstem=0, autonomous=false", 36, false),
    ] {
        let project = Project::parse(&format!(
            r#"
tempo_bpm=120
order=["voice","kit"]
[tracks.voice.instrument]
kind="{receiver}"
params={{ {params} }}
[[tracks.voice.clips]]
kind="notes"
start_beats=0
length_beats=2
notes="0 F2 1 1"
[tracks.kit.instrument]
kind="kit"
[[tracks.kit.clips]]
kind="notes"
start_beats=0
length_beats=2
notes="0.125 {pitch} 0.1 1"
"#
        ))
        .unwrap();
        let mut muted = project.clone();
        muted.tracks.get_mut("kit").unwrap().mute = true;
        let reference = render(&muted, "voice", 6000);
        let ducked = render(&project, "voice", 6000);
        let mut reversed = project;
        reversed.order.reverse();
        assert_eq!(ducked, render(&reversed, "voice", 6000));
        assert_eq!(reference[..3000], ducked[..3000]);
        assert_eq!(reference[4536..], ducked[4536..]);
        let energy = |a: &[[f32; 2]]| a[3072..3264].iter().map(|f| f[0] * f[0]).sum::<f32>();
        assert!(energy(&reference) > 0.00001);
        if should_dip {
            assert!(energy(&ducked) < 0.38 * energy(&reference));
        } else {
            assert_eq!(ducked, reference);
        }
    }
}

#[test]
fn sub808_inherits_project_shruti_and_keeps_fine_note_cents() {
    let text = |follow: f32, cents: f32| {
        Project::parse(&format!(
            r#"
key="C"
tuning="22_shruti"
order=["bass"]
[tracks.bass]
shruti_follow={follow}
[tracks.bass.instrument]
kind="sub808"
[[tracks.bass.clips]]
kind="notes"
start_beats=0
length_beats=1
notes="0 E2{cents:+}c .8 1"
"#
        ))
        .unwrap()
    };
    let cents = 0.00731;
    let project = text(1., cents);
    let offset = ShrutiResolver::from_project(&project).cents_for(40, MelodicDir::Static, 1.);
    assert!(offset.abs() > 0.1);
    let rendered = render(&project, "bass", 6000);
    assert_eq!(rendered, render(&text(0., cents + offset), "bass", 6000));
    assert_ne!(rendered, render(&text(0., cents), "bass", 6000));
    assert_ne!(rendered, render(&text(0., offset), "bass", 6000));
}

#[test]
fn mapped_sampled_drums_key_the_bass_with_audible_hits_and_stems_preserve_it() {
    let source = r#"
tempo_bpm=120
order=["bass","kit"]
[sounds.hit]
file="hit.wav"
[tracks.bass.instrument]
kind="sub808"
[[tracks.bass.clips]]
kind="notes"
start_beats=0
length_beats=2
notes="0 F2 1 1"
[tracks.kit.instrument]
kind="drums"
[tracks.kit.instrument.pads.36]
sound="hit"
[[tracks.kit.fx]]
kind="eq"
name="colour"
bypass=true
[[tracks.kit.clips]]
kind="notes"
start_beats=0
length_beats=2
notes="0.125 36 .1 1"
"#;
    let assets =
        nada_core::Assets::from_recording("hit", "hit.wav", vec![[0.8; 2]; 400].into()).unwrap();
    let hear = |p: &Project, stem| {
        let mut engine = Engine::with_assets(p, &assets, stem).unwrap();
        let mut audio = vec![[0.; 2]; 6000];
        engine.render(&mut audio);
        audio
    };
    let mut p = Project::parse(source).unwrap();
    let keyed = hear(&p, Some("bass"));
    p.tracks.get_mut("kit").unwrap().mute = true;
    let unkeyed = hear(&p, Some("bass"));
    assert!(keyed[..3000] == unkeyed[..3000] && keyed[4536..] == unkeyed[4536..]);
    assert!(keyed[3072..3264] != unkeyed[3072..3264]);
    p.tracks.get_mut("kit").unwrap().mute = false;
    p.tracks.get_mut("bass").unwrap().solo = true;
    assert!(hear(&p, None) == unkeyed);
    assert!(hear(&p, Some("bass")) == keyed);
    let rim = source
        .replace("pads.36", "pads.38")
        .replace("0.125 36", "0.125 38")
        .replace(
            r#"kind="sub808""#,
            "kind=\"kala\"\nparams={tegenstem=2, autonomous=false}",
        );
    let mut clay = Project::parse(&rim).unwrap();
    let reply = hear(&clay, Some("bass"));
    clay.tracks.get_mut("kit").unwrap().mute = true;
    let unkeyed_clay = hear(&clay, Some("bass"));
    assert!(reply[3072..3264] != unkeyed_clay[3072..3264]);
    assert!(reply[4536..] == unkeyed_clay[4536..]);

    // The score validator rejects unmapped pads; MIDI can still send one.
    let live_hit = |pitch| {
        let engine = Engine::with_assets(&p, &assets, Some("bass")).unwrap();
        let (mut live, mut output) = nada_core::live::Live::null(engine);
        let mut block = [[0.; 2]; 4096];
        live.note_on("bass", 41, 1.).unwrap();
        output.render(&mut block);
        if let Some(pitch) = pitch {
            live.note_on("kit", pitch, 1.).unwrap();
        }
        output.render(&mut block);
        block
    };
    assert!(live_hit(Some(35)) == live_hit(None));
    assert!(live_hit(Some(36)) != live_hit(None));
}
