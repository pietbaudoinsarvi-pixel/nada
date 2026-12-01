//! An original picked cell. The upper hand adds one sixteenth each turn.
use super::{InfluenceLayers, SongKitId, c, clip32, n, push_track, songkit_essence};
use crate::{
    project::{Clip, Device, NoteClip, Project, TidePoint, Track},
    rigs::{device, e8_device},
};

pub(super) const MELLOTRON: [&str; 4] = [
    "mycelium_strings",
    "ferrofluid_choir",
    "quantum_cello",
    "shattered_obsidian",
];

pub(super) const MEETING: f64 = 10.5;

pub(super) fn memory(strength: f64) -> Device {
    device(
        "memory",
        &[
            ("span_ms", 1450.0),
            ("forgetting", 0.28),
            ("vividness", 0.84),
            ("drift_cents", 4.0),
            ("mix", 0.34 * strength),
        ],
        &[],
    )
}

fn amp(torn: &str) -> Device {
    Device {
        model_a: Some("boutique_tube".into()),
        model_b: Some(torn.into()),
        ..device(
            "neural_amp",
            &[("morph", 0.04), ("sag", 0.14), ("output_db", -3.0)],
            &[("cabinet", "open_1x12")],
        )
    }
}

fn guitar(style: &str, voicing: &str) -> Device {
    device(
        "guitar",
        &[
            ("strum_ms", 4.0),
            ("damping", 0.67),
            ("ring", 0.18),
            ("decay_ms", 370.0),
            ("grit", 0.025),
        ],
        &[("style", style), ("voicing", voicing)],
    )
}

pub(super) fn add(project: &mut Project, layers: InfluenceLayers, added: &mut Vec<String>) {
    if layers.lead_neural {
        let six = "0 E3 .19 .84\n.25 Bb3 .12 .46\n.5 F#3 .16 .65\n.75 C4 .15 .55\n1 G#3 .14 .71\n1.25 D4 .17 .53";
        let seven = format!("{six}\n1.5 A3 .14 .69");
        for (name, notes, period, style, voicing, tear, pan) in [
            (
                "crimson_six",
                six,
                1.5,
                "midwest_emo",
                "daeac_add9",
                "broken_silicon",
                -0.51,
            ),
            (
                "crimson_seven",
                seven.as_str(),
                1.75,
                "emo_drive",
                "cluster_bite",
                "high_gain_wavenet",
                0.51,
            ),
        ] {
            let essence = songkit_essence(SongKitId::KingCrimsonDiscipline);
            let mut resonance = e8_device(essence.home_root, essence.turing, essence.chimera);
            resonance.params.insert("mix".into(), n(0.16));
            let mut track = Track {
                instrument: Some(guitar(style, voicing)),
                fx: vec![amp(tear), resonance],
                clips: clip32(notes, period),
                gain_db: -12.0,
                pan,
                chaos: Some(0.12),
                tide_follow: Some(0.24),
                field_x: Some((pan + 1.0) / 2.0),
                ..Track::default()
            };
            track.automation.insert(
                "fx.neural_amp.morph".into(),
                vec![
                    (0.0, n(0.04)),
                    (MEETING - 0.125, n(0.04)),
                    (MEETING, n(0.79)),
                    (20.0, n(0.67)),
                    (21.0, n(0.03)),
                    (31.5, n(0.03)),
                ],
            );
            added.push(push_track(project, name, track));
        }
    }

    if layers.harmony {
        // The left hand pedals E. The right hand outlines E/G/Bb/Db above it.
        let mut stick = guitar("warm_bass", "single");
        stick.params.insert("pick_pos".into(), n(0.11));
        let notes = "0 E2 .32 .89\n.75 G3 .14 .48\n1.5 Bb3 .16 .55\n2 E2 .26 .74\n2.75 Db4 .19 .59\n3.75 Bb2 .23 .65\n4.5 G3 .13 .52";
        added.push(push_track(
            project,
            "crimson_stick_voicing_bass",
            Track {
                instrument: Some(stick),
                clips: clip32(notes, MEETING / 2.0),
                gain_db: -9.5,
                pan: -0.08,
                ..Track::default()
            },
        ));
    }

    if layers.rhythm {
        let mut wood = Track {
            instrument: Some(device(
                "kala",
                &[
                    ("speed_hz", (project.tempo_bpm / 60.0).clamp(0.25, 16.0)),
                    ("density", 0.27),
                    ("decay_ms", 85.0),
                    ("alive", 0.12),
                    ("pocket_sway", 0.08),
                    ("cohesion", 0.84),
                    ("body", 0.24),
                ],
                &[("law", "weave"), ("matter", "wood")],
            )),
            clips: clip32(".5 60 .12 .56\n1.25 64 .1 .47\n2.25 62 .12 .68", 3.5),
            gain_db: -14.0,
            pan: 0.22,
            ..Track::default()
        };
        wood.automation.insert(
            "instrument.law".into(),
            vec![(0.0, c("weave")), (MEETING, c("cycle")), (21.0, c("weave"))],
        );
        added.push(push_track(project, "crimson_kala_wood", wood));
        added.push(push_track(project, "crimson_dry_kit", Track {
            instrument: Some(device("kit", &[("room", 0.025), ("punch", 0.81), ("snare_wire", 0.21)], &[("style", "midwest_emo")])),
            clips: clip32("0 36 .13 .78\n.75 37 .09 .62\n1.5 44 .09 .40\n2.25 48 .12 .58\n2.75 37 .09 .64\n3.5 53 .09 .42", 4.0),
            gain_db: -12.0, ..Track::default()
        }));
    }

    if layers.vocal_dna {
        let entrance = if layers.lead_neural || layers.rhythm || layers.harmony {
            2.0 * MEETING
        } else {
            0.0
        };
        let notes = "0 G3 4.9 .50\n0 Db4 4.9 .46\n0 Bb4 4.9 .40\n5.25 F#3 4.8 .52\n5.25 C4 4.8 .47\n5.25 G#4 4.8 .42\n10 E3 .85 .60\n10 B3 .85 .53";
        added.push(push_track(
            project,
            "crimson_mellotron_vocal",
            Track {
                instrument: Some(Device {
                    corners: MELLOTRON.map(str::to_owned).into(),
                    ..device(
                        "chimera",
                        &[
                            ("morph_x", 0.16),
                            ("morph_y", 0.13),
                            ("attack_ms", 230.0),
                            ("release_ms", 760.0),
                        ],
                        &[],
                    )
                }),
                clips: vec![Clip::Notes(NoteClip {
                    start_beats: entrance,
                    length_beats: 32.0 - entrance,
                    notes: notes.into(),
                    loop_beats: None,
                })],
                automation: std::collections::BTreeMap::from([(
                    "instrument.morph_x".into(),
                    vec![
                        (entrance, n(0.06)),
                        (entrance + 8.0, n(0.7)),
                        (entrance + 10.0, n(0.86)),
                    ],
                )]),
                gain_db: -12.5,
                ..Track::default()
            },
        ));
    }

    if layers.hooks_fx {
        let mut sustained = guitar("midwest_emo", "single");
        sustained.params.insert("decay_ms".into(), n(2800.0));
        added.push(push_track(
            project,
            "crimson_tape_replies",
            Track {
                instrument: Some(sustained),
                clips: clip32("0 E4 1.6 .55\n3.25 Bb4 2 .46\n7 Db5 1.5 .50", MEETING),
                fx: vec![memory(1.0)],
                gain_db: -14.5,
                pan: 0.15,
                ..Track::default()
            },
        ));
        if project.tide.is_empty() {
            project.tide = [
                (0.0, 0.13),
                (MEETING, 0.91),
                (20.0, 0.08),
                (21.0, 0.82),
                (31.5, 0.18),
            ]
            .map(|(beat, value)| TidePoint {
                beat,
                value,
                snap: beat > 0.0,
            })
            .into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Engine, Frame,
        engine::frame_at,
        project::parse_tuned_notes,
        songkits::{
            TrackRole, blend_essences, blend_songkits, drape_songkit_essence, infer_track_role,
        },
    };
    use std::{collections::BTreeMap, path::Path};

    fn render(project: &Project, beats: f64) -> Vec<Frame> {
        let mut frames = vec![[0.0; 2]; frame_at(beats, project.tempo_bpm) as usize];
        Engine::prepare(project, Path::new("."), None)
            .unwrap()
            .render(&mut frames);
        assert!(frames.iter().flatten().all(|sample| sample.is_finite()));
        assert!(frames.iter().flatten().any(|sample| sample.abs() > 0.001));
        frames
    }

    #[test]
    fn both_hands_reunite_on_the_forty_second_pulse_and_slipping_one_changes_the_sound() {
        let mut song = Project {
            tempo_bpm: 240.0,
            key: "E minor".into(),
            ..Project::default()
        };
        blend_songkits(
            &mut song,
            &[(
                SongKitId::KingCrimsonDiscipline,
                InfluenceLayers {
                    lead_neural: true,
                    ..InfluenceLayers::NONE
                },
            )],
            false,
        );
        assert_eq!(song.order, ["crimson_six", "crimson_seven"]);
        let [six, seven] = ["crimson_six", "crimson_seven"].map(|name| {
            let [Clip::Notes(notes)] = song.tracks[name].clips.as_slice() else {
                panic!("missing phrase");
            };
            notes.clone()
        });
        let left = parse_tuned_notes(&six.notes).unwrap();
        let right = parse_tuned_notes(&seven.notes).unwrap();
        assert_eq!(left.as_slice(), &right[..6]);
        for (phrase, notes, pulses) in [(&six, left, 6), (&seven, right, 7)] {
            assert_eq!(notes.len(), pulses);
            assert_eq!(phrase.loop_beats, Some(pulses as f64 / 4.0));
            for (step, note) in notes.iter().enumerate() {
                assert_eq!(note.start_beats, step as f64 / 4.0);
            }
        }
        let first_meeting = (1..=42)
            .find(|pulse| pulse % 6 == 0 && pulse % 7 == 0)
            .unwrap();
        assert_eq!(f64::from(first_meeting) / 4.0, MEETING);

        let slipped = render(&song, 3.5);
        // Keep the entire second rig, level and stereo image; change only its phrase.
        song.tracks.get_mut("crimson_seven").unwrap().clips = vec![Clip::Notes(six)];
        let locked = render(&song, 3.5);
        let edge = frame_at(1.5, song.tempo_bpm) as usize;
        assert!(
            slipped[..edge]
                .iter()
                .flatten()
                .zip(locked[..edge].iter().flatten())
                .all(|(a, b)| (a - b).abs() < 1e-6),
            "the hands must begin with the same six audible attacks"
        );
        let difference: f64 = slipped[edge..]
            .iter()
            .flatten()
            .zip(locked[edge..].iter().flatten())
            .map(|(a, b)| f64::from(a - b).powi(2))
            .sum();
        assert!(
            difference > 0.01,
            "the seventh pulse did not sound: {difference}"
        );
    }

    #[test]
    fn interlock_recognizes_recorded_guitars_and_respects_bass_and_role_overrides() {
        use crate::project::{AudioClip, Sound};
        let mut original = Project::default();
        original.sounds.insert(
            "take".into(),
            Sound {
                file: "sounds/glass.wav".into(),
                ..Sound::default()
            },
        );
        for (name, instrument) in [
            ("Gitaar_links", None),
            ("Basgitaar", None),
            ("Guitar_2", None),
            ("DI", Some(guitar("midwest_emo", "single"))),
            ("Guitar_4", Some(guitar("warm_bass", "single"))),
            ("Guitar_ambient", None),
        ] {
            push_track(
                &mut original,
                name,
                Track {
                    instrument,
                    clips: vec![Clip::Audio(AudioClip {
                        sound: "take".into(),
                        length_beats: 24.0,
                        ..AudioClip::default()
                    })],
                    ..Track::default()
                },
            );
        }
        let plan = blend_essences(&[(SongKitId::KingCrimsonDiscipline, 1.0)]).unwrap();
        let overrides = BTreeMap::from([("Guitar_ambient".into(), TrackRole::Texture)]);
        let out = drape_songkit_essence(&original, &plan, 1.0, &overrides).unwrap();
        for (name, role) in [
            ("Gitaar_links", TrackRole::Lead),
            ("Guitar_2", TrackRole::Lead),
            ("DI", TrackRole::Lead),
            ("Basgitaar", TrackRole::Bass),
            ("Guitar_4", TrackRole::Bass),
            ("Guitar_ambient", TrackRole::Texture),
        ] {
            let track = &out.tracks[name];
            assert_eq!(track.depth, Some(plan.role_depths[role as usize]), "{name}");
            assert_eq!(
                track.fx.contains(&memory(1.0)),
                role == TrackRole::Lead,
                "{name}"
            );
            assert_eq!(track.clips, original.tracks[name].clips);
            assert_eq!(
                infer_track_role(&original.tracks[name], None),
                TrackRole::Texture
            );
        }
        assert_eq!(out.sounds, original.sounds);
        assert!(out.tracks["Gitaar_links"].automation["gain_db"].contains(&(1.5, n(0.0))));
        assert!(out.tracks["Guitar_2"].automation["gain_db"].contains(&(1.75, n(0.0))));
        assert!(
            out.links
                .iter()
                .any(|link| link.from == "Gitaar_links" && link.to == "Guitar_2")
        );
    }

    #[test]
    fn drape_keeps_the_players_parts_and_scores_their_shared_accent() {
        let original = Project::parse(
            r#"
tempo_bpm = 143
order = ["left", "drums", "right"]
[tracks.drums.instrument]
kind = "kit"
[tracks.left.instrument]
kind = "guitar"
[[tracks.left.clips]]
kind = "notes"
start_beats = 0
length_beats = 32
loop_beats = 2
notes = "0 E4 0.7 .85"
[tracks.right.instrument]
kind = "guitar"
[[tracks.right.clips]]
kind = "notes"
start_beats = 0.25
length_beats = 32
loop_beats = 3
notes = "0 G4-8c 0.6 .73"
"#,
        )
        .unwrap();
        let plan = blend_essences(&[(SongKitId::KingCrimsonDiscipline, 1.0)]).unwrap();
        let out =
            drape_songkit_essence(&original, &plan, 1.0, &BTreeMap::<String, TrackRole>::new())
                .unwrap();
        assert_eq!(out.order, original.order);
        for (name, period) in [("left", 1.5), ("right", 1.75)] {
            let track = &out.tracks[name];
            assert_eq!(track.clips, original.tracks[name].clips);
            assert_eq!(track.instrument, original.tracks[name].instrument);
            let gain = &track.automation["gain_db"];
            assert!(gain.contains(&(period, n(0.0))));
            assert!(gain.contains(&(MEETING, n(0.0))));
            assert!(track.fx.contains(&memory(1.0)));
            assert!(
                track.fx.iter().any(|fx| fx.kind == "e8"
                    && fx.params["root"] == n(f64::from(plan.genome.root().get())))
            );
        }
        assert!(
            out.tide
                .iter()
                .any(|point| point.snap && point.beat == MEETING)
        );
        assert!(out.warp > 0.0);
        assert!(
            out.links
                .iter()
                .any(|link| link.from == "left" && link.to == "right")
        );
        assert_eq!(Project::parse(&out.to_text().unwrap()).unwrap(), out);
    }
}
