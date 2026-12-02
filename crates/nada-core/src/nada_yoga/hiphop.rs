use super::*;
use crate::pocket::{PocketFeel, RollDivision, apply_drum_pocket, apply_hihat_roll};
use crate::project::{RollAccent, TrackSpace, TunedNote, parse_tuned_notes};
use crate::samaveda::PitchOrnament;

fn hit(beat: f64, pitch: u8, gate: f64, velocity: f64) -> TunedNote {
    TunedNote {
        pitch,
        cents: 0.0,
        ornament: PitchOrnament::None,
        start_beats: beat,
        length_beats: gate,
        velocity,
    }
}

fn bar(index: usize, mut notes: Vec<TunedNote>) -> NoteClip {
    notes.sort_by(|a, b| a.start_beats.total_cmp(&b.start_beats));
    NoteClip {
        start_beats: index as f64 * 4.0,
        length_beats: 4.0,
        notes: notes
            .iter()
            .map(TunedNote::to_line)
            .collect::<Vec<_>>()
            .join("\n"),
        loop_beats: None,
    }
}

fn part(project: &mut Project, name: &str, instrument: Device, gain_db: f64, bars: Vec<NoteClip>) {
    project.order.push(name.to_owned());
    project.tracks.insert(
        name.to_owned(),
        Track {
            instrument: Some(instrument),
            gain_db,
            clips: bars.into_iter().map(Clip::Notes).collect(),
            ..Track::default()
        },
    );
}

fn drums(style: &str, punch: f64, clip: f64) -> Device {
    device(
        "kit",
        &[
            ("room", 0.0),
            ("neural_morph", 0.0),
            ("punch", punch),
            ("clip", clip),
        ],
        &[("style", style)],
    )
}

pub(super) fn nachtbrons(project: &mut Project) -> Result<(), String> {
    let mut kit = Vec::new();
    let mut bass = Vec::new();
    let mut accents = Vec::new();
    for i in 0..7 {
        let kicks: &[f64] = match i {
            0 | 4 => &[0.0, 1.50, 3.25],
            1 | 5 => &[0.0, 2.75],
            2 => &[0.0, 1.75, 3.50],
            3 => &[0.0, 1.50],
            _ => &[0.0, 1.25],
        };
        let mut hits: Vec<_> = kicks
            .iter()
            .enumerate()
            .map(|(k, &t)| hit(t, 36, 0.10, if k == 0 { 0.99 } else { 0.86 }))
            .collect();
        hits.push(hit(2.0, 38, 0.17, 0.97));
        let hat_vel = [0.71, 0.43, 0.58, 0.39, 0.65, 0.42, 0.55, 0.38];
        for (h, velocity) in hat_vel.into_iter().enumerate() {
            if (i == 6 && h > 4) || (i % 2 == 1 && h == 3) {
                continue;
            }
            let pitch = if i == 2 && h == 6 { 46 } else { 42 };
            hits.push(hit(h as f64 / 2.0, pitch, 0.12, velocity));
        }
        let mut kit_bar = bar(i, hits);
        if matches!(i, 0 | 3 | 5) {
            apply_hihat_roll(&mut kit_bar, 3.0, 0.5, RollDivision::ThirtySecond, None)?;
            apply_hihat_roll(&mut kit_bar, 3.5, 0.5, RollDivision::FortyEighth, Some(4))?;
            // The final accent alone steps away from centre. The dry groove stays
            // on its own track, so editing its direction never moves a kick.
            let mut notes = parse_tuned_notes(&kit_bar.notes)?;
            let accent = notes.pop().expect("nonempty roll");
            accents.push(bar(i, vec![accent]));
            kit_bar.notes = notes
                .iter()
                .map(TunedNote::to_line)
                .collect::<Vec<_>>()
                .join("\n");
        }
        kit.push(kit_bar);

        // Sub-808 is an octave-transposing instrument. Key 41 rings at F1.
        let mut line = Vec::new();
        for (k, &t) in kicks.iter().enumerate() {
            let pitch = match (i, k) {
                (1 | 5, 1) => 39,
                (2, 1) => 44,
                (_, 2) => 36,
                _ => 41,
            };
            let gate = if i == 3 && k == 1 {
                1.65
            } else if k == 0 {
                0.98
            } else {
                0.40
            };
            line.push(hit(t, pitch, gate, if k == 0 { 0.96 } else { 0.84 }));
        }
        if i == 3 {
            line.extend([hit(3.0, 44, 0.58, 0.82), hit(3.5, 56, 0.38, 0.78)]);
        }
        bass.push(bar(i, line));
    }
    let drum = drums("nacht_808", 0.78, 0.26);
    part(project, "Nacht-808", drum.clone(), -2.0, kit);
    part(
        project,
        "Sub-808",
        device(
            "sub808",
            &[
                ("glide_ms", 112.0),
                ("punch", 0.45),
                ("grit", 0.46),
                ("release_ms", 205.0),
            ],
            &[],
        ),
        -3.2,
        bass,
    );
    part(project, "Rolaccent", drum, -4.5, accents);
    let accent = project.tracks.get_mut("Rolaccent").unwrap();
    accent.roll_accent = Some(RollAccent {
        source_track: "Nacht-808".into(),
    });
    accent.space = Some(TrackSpace {
        angle_deg: 30.,
        height_deg: 12.,
        ..TrackSpace::default()
    });
    for name in ["Nacht-808", "Sub-808", "Rolaccent"] {
        project.tracks.get_mut(name).unwrap().automation.insert(
            "mute".into(),
            vec![(0., Setting::Switch(false)), (27.95, Setting::Switch(true))],
        );
    }

    part(
        project,
        "Kielwater",
        device(
            "kielwater",
            &[
                ("strike_position", 0.69),
                ("release_ms", 820.0),
                ("waterline", 0.52),
            ],
            &[
                ("tuning", "klankschaal_cb"),
                ("profile", "tibetan_bright_bronze"),
            ],
        ),
        -8.0,
        vec![bar(7, vec![hit(0.5, 53, 1.45, 0.91)])],
    );
    project.tracks.get_mut("Kielwater").unwrap().fx.push(device(
        "eq",
        &[("low_cut_hz", 200.0)],
        &[],
    ));
    project
        .master
        .fx
        .push(device("drum_clip", &[("clip", 0.20)], &[]));
    project.master.gain_db = -3.0;
    apply_drum_pocket(project, PocketFeel::Raster)?;
    Ok(())
}

pub(super) fn mond_in_de_zak(project: &mut Project) -> Result<(), String> {
    let mut kit = Vec::new();
    let mut bass = Vec::new();
    let mut hook = Vec::new();
    for i in 0..8 {
        let kicks: &[f64] = match i {
            0 | 4 => &[0., 1.75, 2.5],
            1 | 5 => &[0., 2.25, 3.5],
            2 => &[0., 1.5, 2.75],
            3 => &[0., 2.5],
            6 => &[0., 1.75],
            _ => &[0., 2.5],
        };
        let mut hits = vec![hit(1.0, 37, 0.09, 0.87), hit(3.0, 38, 0.11, 0.84)];
        let mut line = Vec::new();
        for (k, &t) in kicks.iter().enumerate() {
            hits.push(hit(t, 36, 0.1, if k == 0 { 0.97 } else { 0.81 }));
            let pitch = match (i % 4, k) {
                (1, 0) | (3, 0) => 46,
                (_, 1) => 48,
                (_, 2) => 43,
                _ => 41,
            };
            line.push(hit(
                t,
                pitch,
                if k == 0 { 0.46 } else { 0.18 },
                if k == 0 { 0.92 } else { 0.77 },
            ));
        }
        for (t, v) in [
            (0.0, 0.64),
            (0.75, 0.45),
            (1.5, 0.56),
            (2.0, 0.63),
            (2.25, 0.35),
            (3.5, 0.53),
        ] {
            if (i == 6 && t >= 2.0) || (i == 7 && t < 2.0) {
                continue;
            }
            hits.push(hit(t, 42, 0.10, v));
        }
        kit.push(bar(i, hits));
        bass.push(bar(i, line));
        if matches!(i, 0 | 2 | 4) {
            hook.push(bar(
                i,
                vec![
                    hit(0.5, 60, 0.37, 0.77),
                    hit(1.75, 63, 0.54, 0.64),
                    hit(3.25, 58, 0.37, 0.71),
                ],
            ));
        }
    }
    part(
        project,
        "Fluister-Groove",
        drums("fluister_groove", 0.58, 0.18),
        -2.0,
        kit,
    );
    part(
        project,
        "Sub-808",
        device(
            "sub808",
            &[
                ("glide_ms", 25.),
                ("punch", 0.25),
                ("grit", 0.32),
                ("release_ms", 110.),
            ],
            &[],
        ),
        -3.0,
        bass,
    );
    part(
        project,
        "Mondzijde",
        device(
            "mondzijde",
            &[
                ("mouth", 0.47),
                ("lips_ms", 75.),
                ("breath", 0.03),
                ("bow_point", 0.30),
            ],
            &[("tuning", "klankschaal_cb")],
        ),
        -8.0,
        hook,
    );
    // Three pulses across eight beats. Open the clay only for its last two
    // answers, between the backbeats. The short ring dies before the next snare.
    let clay = device(
        "kala",
        &[
            ("body", 0.32),
            ("sub_weight", 0.0),
            ("pitch_hz", 174.61),
            ("density", 0.24),
            ("decay_ms", 135.),
            ("alive", 0.08),
            ("pocket_sway", 0.0),
        ],
        &[("matter", "clay"), ("tegenstem", "3/8")],
    );
    // Two soft finger taps answer the transport pulse a moment later; both
    // are ordinary score notes that can be lifted or moved in the piano roll.
    part(
        project,
        "Klei",
        clay,
        -6.0,
        vec![
            bar(6, vec![hit(2.84, 65, 0.075, 0.48)]),
            bar(7, vec![hit(1.58, 60, 0.09, 0.54)]),
        ],
    );
    project.tracks.get_mut("Klei").unwrap().automation.insert(
        "mute".into(),
        vec![
            (0.0, Setting::Switch(true)),
            (26.60, Setting::Switch(false)),
            (26.98, Setting::Switch(true)),
            (29.27, Setting::Switch(false)),
            (29.85, Setting::Switch(true)),
        ],
    );
    project
        .master
        .fx
        .push(device("drum_clip", &[("clip", 0.20)], &[]));
    project.master.gain_db = -3.0;
    apply_drum_pocket(project, PocketFeel::Zak)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Engine, SAMPLE_RATE, measure::true_peak};
    use std::path::Path;

    #[test]
    fn eight_bar_showcases_have_transient_headroom_and_sub_bass() {
        for kind in [ShowcaseKind::Nachtbrons, ShowcaseKind::MondInDeZak] {
            let project = build_showcase_project(kind).unwrap();
            let mut engine = Engine::prepare(&project, Path::new("."), None).unwrap();
            let end = engine.frames_at(32.);
            assert_eq!(engine.arrangement_end(), end);
            let mut frames = vec![[0.; 2]; end as usize];
            engine.render(&mut frames);
            assert!(frames.iter().flatten().all(|s| s.is_finite()));
            if kind == ShowcaseKind::Nachtbrons {
                let peak_in = |a: f64, b: f64| {
                    frames[engine.frames_at(a) as usize..engine.frames_at(b) as usize]
                        .iter()
                        .flatten()
                        .map(|s| s.abs())
                        .fold(0., f32::max)
                };
                assert!(peak_in(28.08, 28.45) < 1e-6, "ruimte voor het brons");
                assert!(peak_in(28.50, 29.0) > 0.01, "hoorbare bronzen slag");
            }
            let peak = 20. * true_peak(&frames).log10();
            let alpha = 1. - (-std::f64::consts::TAU * 120. / f64::from(SAMPLE_RATE)).exp();
            let (mut low, mut low2, mut bass, mut power) = (0., 0., 0., 0.);
            for &[l, r] in &frames {
                let x = f64::from((l + r) * 0.5);
                low += alpha * (x - low);
                low2 += alpha * (low - low2);
                bass += low2 * low2;
                power += (f64::from(l).powi(2) + f64::from(r).powi(2)) * 0.5;
            }
            let crest = peak - 10. * (power / frames.len() as f64).log10();
            let bass_dbfs = 10. * (bass / frames.len() as f64).log10();
            eprintln!(
                "{kind:?} {peak:.2} dBTP, {crest:.2} dB crest, {bass_dbfs:.2} dBFS below 120 Hz"
            );
            assert!(
                (-12.0..-1.0).contains(&peak),
                "{kind:?} peak {peak:.2} dBTP"
            );
            assert!(crest > 8.0, "{kind:?} crest {crest:.2} dB");
            assert!(
                bass_dbfs > -34.0 && bass / power > 0.12,
                "{kind:?} bass {bass_dbfs:.2} dBFS"
            );
        }
    }

    #[test]
    fn clay_answers_audibly_only_in_the_last_two_bars() {
        let project = build_showcase_project(ShowcaseKind::MondInDeZak).unwrap();
        let mut engine = Engine::prepare(&project, Path::new("."), Some("Klei")).unwrap();
        let frame = |beat: f64| (beat * 0.6 * f64::from(SAMPLE_RATE)).round() as usize;
        let mut audio = vec![[0.; 2]; frame(32.)];
        engine.render(&mut audio);
        let peak = |a: f64, b: f64| {
            audio[frame(a)..frame(b)]
                .iter()
                .flatten()
                .map(|s| s.abs())
                .fold(0., f32::max)
        };
        assert!(peak(0.0, 24.0) < 1e-6);
        for (a, b) in [(26.66, 26.80), (29.33, 29.48)] {
            assert!(peak(a, b) > 0.015, "klei {a}..{b}: {}", peak(a, b));
        }
    }
}
