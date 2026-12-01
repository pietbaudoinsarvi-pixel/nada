use crate::model::pitch_scale;
use nada_core::{
    Project,
    nada_yoga::{AscentLevel, MelodicDir, ShrutiResolver, parse_tonic_pc},
    project::{Clip, parse_tuned_notes},
};

const WHITE: [u8; 7] = [0, 2, 4, 5, 7, 9, 11];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pitch {
    pub note: u8,
    pub cents: f32,
}

impl Pitch {
    pub fn hz(self) -> f32 {
        440. * 2_f32.powf((f32::from(self.note) - 69. + self.cents / 100.) / 12.)
    }

    /// The tuning offset added by a destination track to a stationary note.
    pub fn static_shruti_cents(self, project: &Project, shruti_follow: f64) -> f32 {
        ShrutiResolver::from_project(project).cents_for(
            self.note,
            MelodicDir::Static,
            shruti_follow as f32,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum KeySound {
    Note(Pitch),
    Bridge(Pitch, Pitch),
}

/// The pitches audible at the playhead, including the active cycle of looped clips.
pub(crate) fn piece_pitches(project: &Project, beat: f64) -> Vec<Pitch> {
    let resolver = ShrutiResolver::from_project(project);
    let mut pitches = Vec::new();
    let solo = project.tracks.values().any(|track| track.solo);
    for track in project.tracks.values() {
        if track
            .instrument
            .as_ref()
            .is_none_or(|device| matches!(device.kind.as_str(), "drums" | "kit"))
            || track.mute
            || (solo && !track.solo)
        {
            continue;
        }
        for clip in &track.clips {
            let Clip::Notes(clip) = clip else { continue };
            let elapsed = beat - clip.start_beats;
            if !(0. ..clip.length_beats).contains(&elapsed) {
                continue;
            }
            if let Ok(notes) = parse_tuned_notes(&clip.notes) {
                for note in notes {
                    let age = elapsed - note.start_beats;
                    if note.velocity > 0.
                        && age >= 0.
                        && clip.loop_beats.map_or(age, |length| age % length) < note.length_beats
                    {
                        pitches.push(Pitch {
                            note: note.pitch,
                            cents: if resolver.is_active() && note.cents.abs() < 0.05 {
                                resolver.cents_for(note.pitch, MelodicDir::Static, 1.)
                            } else {
                                note.cents
                            },
                        });
                    }
                }
            }
        }
    }
    pitches.sort_by(|a, b| {
        let position = |p: &Pitch| f64::from(p.note) + f64::from(p.cents) / 100.;
        position(a)
            .total_cmp(&position(b))
            .then(a.note.cmp(&b.note))
            .then(a.cents.total_cmp(&b.cents))
    });
    pitches.dedup();
    if pitches.is_empty() {
        let key = project.key_at(beat);
        if resolver.is_active() || project.raga.is_some() || project.ascent.is_some() {
            let level = project
                .raga
                .as_deref()
                .and_then(AscentLevel::from_slug)
                .unwrap_or_else(|| AscentLevel::from_unit(project.ascent.unwrap_or(0.5)));
            let sa_pc = parse_tonic_pc(key);
            let resolver = if sa_pc == resolver.sa_pc {
                resolver
            } else {
                ShrutiResolver::new(resolver.tuning, sa_pc, resolver.tanpura)
            };
            pitches.extend(level.profile().arohana_semis.iter().map(|degree| {
                let note = 60 + sa_pc + degree;
                Pitch {
                    note,
                    cents: resolver.cents_for(note, MelodicDir::Static, 1.),
                }
            }));
        } else {
            let (tonic, scale) = pitch_scale(key).unwrap_or((0, &WHITE));
            pitches.extend(scale.iter().map(|degree| Pitch {
                note: 60 + tonic + degree,
                cents: 0.,
            }));
        }
    }
    pitches
}

pub(crate) fn key_sound(key: u8, pitches: &[Pitch]) -> KeySound {
    let degree = isize::from(key / 12) * 7 - 35;
    let position = WHITE.partition_point(|white| *white < key % 12);
    let index = degree + position as isize;
    let pitch = |i: isize| pitches[i.rem_euclid(pitches.len() as isize) as usize];
    if WHITE.get(position) == Some(&(key % 12)) {
        KeySound::Note(pitch(index))
    } else {
        KeySound::Bridge(pitch(index - 1), pitch(index))
    }
}

pub(crate) fn seam_neighbors(a: u8, b: u8) -> bool {
    a.abs_diff(b) == 1 && matches!(a.min(b) % 12, 4 | 11)
}

pub(crate) fn wheel_light(value: u8) -> f64 {
    1. - f64::from(value.min(127)) / 127.
}

#[cfg(test)]
mod tests {
    use super::*;
    use nada_core::project::{Device, NoteClip, Section, Track};

    #[test]
    fn empty_yaman_bar_offers_the_exact_shruti_degrees() {
        let mut project = Project {
            key: "D minor".into(),
            tuning: Some("22_shruti".into()),
            raga: Some("yaman".into()),
            ..Project::default()
        };
        let degrees = [0, 2, 4, 6, 7, 9, 11];
        let ratios = [
            1.,
            9. / 8.,
            5. / 4.,
            45. / 32.,
            3. / 2.,
            27. / 16.,
            15. / 8.,
        ];
        let expected = std::array::from_fn::<_, 7, _>(|i| Pitch {
            note: 62 + degrees[i],
            cents: (1200. * f64::log2(ratios[i]) - 100. * f64::from(degrees[i])) as f32,
        });
        assert_eq!(piece_pitches(&project, 8.), expected);

        project.sections.insert(
            "change".into(),
            Section {
                start_beats: 12.,
                length_beats: 4.,
                key: Some("F minor".into()),
            },
        );
        assert_eq!(
            piece_pitches(&project, 12.),
            expected.map(|pitch| Pitch {
                note: pitch.note + 3,
                ..pitch
            })
        );
    }

    #[test]
    fn raga_and_ascent_each_select_the_scale_in_equal_temperament() {
        let mut project = Project {
            key: "D minor".into(),
            raga: Some("yaman".into()),
            ascent: Some(AscentLevel::VrijeStroming.unit()),
            ..Project::default()
        };
        let notes = |project: &Project| {
            let pitches = piece_pitches(project, 0.);
            assert!(pitches.iter().all(|pitch| pitch.cents == 0.));
            pitches
                .into_iter()
                .map(|pitch| pitch.note)
                .collect::<Vec<_>>()
        };
        assert_eq!(notes(&project), [62, 64, 66, 68, 69, 71, 73]);
        project.raga = None;
        assert_eq!(notes(&project), [62, 65, 67, 70, 72]);
    }

    #[test]
    fn legacy_keys_keep_the_original_scale_and_unknown_key_fallback() {
        for (key, notes) in [
            ("D minor", [62, 64, 65, 67, 69, 70, 72]),
            ("F major", [65, 67, 69, 70, 72, 74, 76]),
            ("?", [60, 62, 64, 65, 67, 69, 71]),
        ] {
            let project = Project {
                key: key.into(),
                tuning: None,
                raga: None,
                ascent: None,
                ..Project::default()
            };
            assert_eq!(
                piece_pitches(&project, 0.)
                    .into_iter()
                    .map(|pitch| (pitch.note, pitch.cents.to_bits()))
                    .collect::<Vec<_>>(),
                notes.map(|note| (note, 0.0_f32.to_bits()))
            );
        }
    }

    #[test]
    fn sounding_notes_take_pure_cents_only_without_a_manual_bend() {
        let project = Project::parse(
            r#"
key = "D minor"
tuning = "22_shruti"
order = ["fluit"]
[tracks.fluit.instrument]
kind = "bansuri"
[[tracks.fluit.clips]]
kind = "notes"
start_beats = 0
length_beats = 4
notes = "0 F#4+0.04c 1 0.8\n0 A4-0.05c 1 0.8"
"#,
        )
        .unwrap();
        assert_eq!(
            piece_pitches(&project, 0.5),
            [
                Pitch {
                    note: 66,
                    cents: (1200. * f64::log2(5. / 4.) - 400.) as f32,
                },
                Pitch {
                    note: 69,
                    cents: -0.05,
                },
            ]
        );
    }

    #[test]
    fn white_keys_derive_exact_tuning_from_sounding_notes_and_loop_cycles() {
        let mut project = Project {
            key: "D minor".into(),
            ..Project::default()
        };
        project.tracks.insert(
            "strings".into(),
            Track {
                instrument: Some(Device {
                    kind: "guitar".into(),
                    ..Device::default()
                }),
                clips: vec![Clip::Notes(NoteClip {
                    start_beats: 2.,
                    length_beats: 8.,
                    loop_beats: Some(2.),
                    notes: "0 F3+17c 1 0.8\n0 A3-12c 1 0.8\n0 F3+17c 1 0.8\n1 C4 0.5 0.8".into(),
                })],
                ..Track::default()
            },
        );
        let pitches = piece_pitches(&project, 4.5);
        assert_eq!(
            pitches,
            [
                Pitch {
                    note: 53,
                    cents: 17.
                },
                Pitch {
                    note: 57,
                    cents: -12.
                }
            ]
        );
        for key in (0..=127).filter(|key| WHITE.contains(&(key % 12))) {
            assert!(matches!(key_sound(key, &pitches), KeySound::Note(p) if pitches.contains(&p)));
        }
        assert_eq!(
            key_sound(61, &pitches),
            KeySound::Bridge(pitches[0], pitches[1])
        );
        assert_eq!(
            piece_pitches(&project, 5.25),
            [Pitch {
                note: 60,
                cents: 0.
            }]
        );
        assert_eq!(piece_pitches(&project, 10.)[0].note, 62);
        project.sections.insert(
            "change".into(),
            Section {
                start_beats: 12.,
                length_beats: 2.,
                key: Some("F major".into()),
            },
        );
        assert_eq!(piece_pitches(&project, 12.)[0].note, 65);
        project.tracks.get_mut("strings").unwrap().mute = true;
        assert_eq!(piece_pitches(&project, 4.5)[0].note, 62);
    }

    #[test]
    fn only_adjacent_e_f_and_b_c_form_seams() {
        for a in 0..127 {
            assert_eq!(seam_neighbors(a, a + 1), matches!(a % 12, 4 | 11));
            assert_eq!(seam_neighbors(a, a + 1), seam_neighbors(a + 1, a));
            assert!(!seam_neighbors(a, a + 2));
        }
        assert!(!seam_neighbors(64, 64));
    }

    #[test]
    fn wheel_moves_monotonically_from_day_to_night() {
        assert_eq!(wheel_light(0), 1.);
        assert_eq!(wheel_light(127), 0.);
        for value in 1..=127 {
            assert!(wheel_light(value) < wheel_light(value - 1));
        }
    }
}
