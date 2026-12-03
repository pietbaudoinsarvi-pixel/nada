//! Drum-pocket edits operate in quarter-note beats, with the sixteenth as timing unit.
//! Pitched hat accents keep their GM pad and use the note's independent cents field.

use crate::project::{
    Clip, MAX_WRITTEN_EVENTS, NoteClip, Project, RollAccent, Setting, Track, TunedNote,
    parse_tuned_notes,
};
use crate::samaveda::PitchOrnament;

const SIXTEENTH: f64 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PocketFeel {
    Raster,
    Zak,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RollDivision {
    TwentyFourth,
    ThirtySecond,
    FortyEighth,
}

impl RollDivision {
    fn step(self) -> f64 {
        match self {
            Self::TwentyFourth => 4.0 / 24.0,
            Self::ThirtySecond => 4.0 / 32.0,
            Self::FortyEighth => 4.0 / 48.0,
        }
    }
}

fn is_hat(pitch: u8) -> bool {
    matches!(pitch, 42 | 44 | 46)
}

pub(crate) fn is_kick(pitch: u8) -> bool {
    matches!(pitch, 35 | 36)
}

fn write_notes(notes: &mut [TunedNote]) -> String {
    notes.sort_by(|a, b| {
        a.start_beats
            .total_cmp(&b.start_beats)
            .then(a.pitch.cmp(&b.pitch))
    });
    notes
        .iter()
        .map(TunedNote::to_line)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Replace hats in the selected pattern interval with discrete, editable closed-hat hits.
/// Optional downward pitch (2..=5 semitones) falls across the accented second half.
pub fn apply_hihat_roll(
    clip: &mut NoteClip,
    start_beats: f64,
    length_beats: f64,
    subdivision: RollDivision,
    drop_semitones: Option<u8>,
) -> Result<bool, String> {
    let pattern = clip.loop_beats.unwrap_or(clip.length_beats);
    if !start_beats.is_finite()
        || !(0.0..pattern).contains(&start_beats)
        || !length_beats.is_finite()
        || length_beats <= 0.0
    {
        return Err("Kies een stuk binnen je notenclip voor de rol.".into());
    }
    if drop_semitones.is_some_and(|drop| !(2..=5).contains(&drop)) {
        return Err("Kies een daling van 2 tot 5 st.".into());
    }
    let step = subdivision.step();
    let end = (start_beats + length_beats).min(pattern);
    let count = roll_count(start_beats, end, step);
    let mut notes = parse_tuned_notes(&clip.notes)?;
    notes.retain(|n| !is_hat(n.pitch) || !(start_beats..end).contains(&n.start_beats));
    if count > MAX_WRITTEN_EVENTS.saturating_sub(notes.len()) {
        return Err("Kies een korter stuk voor je rol.".into());
    }
    for i in 0..count {
        notes.push(roll_hit(start_beats, end, step, count, i, drop_semitones));
    }
    let written = write_notes(&mut notes);
    if clip.notes == written {
        return Ok(false);
    }
    clip.notes = written;
    Ok(true)
}

fn roll_hit(
    start: f64,
    end: f64,
    step: f64,
    count: usize,
    i: usize,
    drop: Option<u8>,
) -> TunedNote {
    let at = start + i as f64 * step;
    let progress = i as f64 / count.saturating_sub(1).max(1) as f64;
    let cents = drop.map_or(0.0, |st| {
        -100.0 * ((progress * 2.0 - 1.0).max(0.0) * f64::from(st)).round() as f32
    });
    TunedNote {
        start_beats: at,
        pitch: 42,
        cents,
        ornament: PitchOrnament::None,
        length_beats: (step * 0.68).min(end - at),
        velocity: 0.42 + 0.5 * progress,
    }
}

fn roll_count(start: f64, end: f64, step: f64) -> usize {
    ((end - start) / step - 1e-10).ceil().max(1.0) as usize
}

// A lane can contain several takes. Clear only notes in the rewritten score
// span, and reuse a clip that can hold the new accents at that same position.
fn rewrite_accents(lane: &mut Track, mut accent: NoteClip, end: f64) -> Result<(), String> {
    let span = accent.start_beats..end;
    let clip_end = accent.start_beats + accent.length_beats;
    let mut placed = false;
    for clip in &mut lane.clips {
        let Clip::Notes(clip) = clip else { continue };
        let existing_end = clip.start_beats + clip.length_beats;
        if clip.loop_beats != accent.loop_beats
            || (clip.loop_beats.is_some() && (existing_end - clip_end).abs() > 1e-9)
            || existing_end <= span.start
            || clip.start_beats >= span.end
        {
            continue;
        }
        let mut notes = parse_tuned_notes(&clip.notes)?;
        let old_len = notes.len();
        notes.retain(|n| n.pitch != 42 || !span.contains(&(clip.start_beats + n.start_beats)));
        let fits = clip.start_beats <= span.start && existing_end + 1e-9 >= clip_end;
        if !placed && fits {
            let offset = accent.start_beats - clip.start_beats;
            let mut hits = parse_tuned_notes(&std::mem::take(&mut accent.notes))?;
            for hit in &mut hits {
                hit.start_beats += offset;
            }
            notes.append(&mut hits);
            clip.notes = write_notes(&mut notes);
            placed = true;
        } else if notes.len() != old_len {
            clip.notes = write_notes(&mut notes);
        }
    }
    if !accent.notes.is_empty() {
        lane.clips.push(Clip::Notes(accent));
    }
    Ok(())
}

/// Write a roll and its optional accent route as one validated project edit.
/// Switching routing off returns the hits to the dry clip. The empty accent
/// clip keeps its score position, so its effects are ready if routed again.
pub fn write_hihat_roll(
    project: &mut Project,
    source_track: &str,
    clip_index: usize,
    span: std::ops::Range<f64>,
    division: RollDivision,
    drop: Option<u8>,
    split: bool,
) -> Result<bool, String> {
    let source = project
        .tracks
        .get(source_track)
        .ok_or("Kies eerst je drumspoor.")?;
    let instrument = source
        .instrument
        .as_ref()
        .filter(|d| matches!(d.kind.as_str(), "kit" | "drums"))
        .ok_or("Kies eerst je drumspoor.")?;
    let Some(Clip::Notes(original)) = source.clips.get(clip_index) else {
        return Err("Kies eerst je notenclip.".into());
    };
    let mut dry = original.clone();
    apply_hihat_roll(&mut dry, span.start, span.end - span.start, division, drop)?;
    let end = span
        .end
        .min(original.loop_beats.unwrap_or(original.length_beats));
    let mut accent = NoteClip {
        start_beats: original.start_beats + span.start,
        length_beats: if original.loop_beats.is_some() {
            original.length_beats - span.start
        } else {
            end - span.start
        },
        loop_beats: original.loop_beats,
        notes: String::new(),
    };
    let accent_source = RollAccent {
        source_track: source_track.into(),
    };
    let existing = project
        .order
        .iter()
        .find(|name| project.tracks[*name].roll_accent.as_ref() == Some(&accent_source));
    if split {
        let notes = parse_tuned_notes(&dry.notes)?;
        let count = roll_count(span.start, end, division.step());
        let last = span.start + (count - 1) as f64 * division.step();
        let (mut accents, mut rest): (Vec<_>, Vec<_>) = notes.into_iter().partition(|n| {
            n.pitch == 42
                && (span.start..end).contains(&n.start_beats)
                && (n.cents < 0. || n.start_beats == last)
        });
        for n in &mut accents {
            n.start_beats -= span.start;
        }
        accent.notes = write_notes(&mut accents);
        dry.notes = write_notes(&mut rest);
    }
    let mut candidate = project.clone();
    candidate.tracks.get_mut(source_track).unwrap().clips[clip_index] = Clip::Notes(dry);
    if let Some(name) = existing {
        let lane = candidate.tracks.get_mut(name).unwrap();
        rewrite_accents(lane, accent, original.start_beats + end)?;
    } else if split {
        let name = crate::rigs::unique_track_name(project, &format!("{source_track}-Rolaccent"));
        let mut instrument = instrument.clone();
        if instrument.kind == "kit" {
            instrument.params.insert("room".into(), Setting::Number(0.));
        } else if let Some(pad) = instrument.pads.get_mut("42") {
            pad.pan = 0.;
        }
        let t = Track {
            gain_db: source.gain_db,
            mute: source.mute,
            solo: source.solo,
            instrument: Some(instrument),
            clips: vec![Clip::Notes(accent)],
            roll_accent: Some(accent_source),
            ..Track::default()
        };
        let idx = candidate
            .order
            .iter()
            .position(|n| n == source_track)
            .ok_or("Je drumspoor staat buiten de volgorde.")?;
        candidate.order.insert(idx + 1, name.clone());
        candidate.tracks.insert(name, t);
    }
    if candidate == *project {
        return Ok(false);
    }
    candidate.validate()?;
    *project = candidate;
    Ok(true)
}

// Signed fractions of a sixteenth, independent of tempo.
pub(crate) fn zak_offset(pitch: u8, bass: bool, grid_step: i64) -> Option<f64> {
    Some(if bass || is_kick(pitch) {
        0.0
    } else {
        match pitch {
            37 => 0.20,
            38..=40 => 0.16,
            42 | 44 | 46 => {
                if grid_step.rem_euclid(2) == 1 {
                    0.16
                } else {
                    0.0
                }
            }
            _ => return None,
        }
    })
}

/// Place all drum and bass parts in the same pocket as one atomic document edit.
/// Off-grid subdivisions and unrelated instruments keep their played timing.
pub fn apply_drum_pocket(project: &mut Project, feel: PocketFeel) -> Result<bool, String> {
    let mut candidate = project.clone();
    let mut changed = false;
    for track in candidate.tracks.values_mut() {
        let Some(kind @ ("kit" | "drums" | "sub808")) =
            track.instrument.as_ref().map(|d| d.kind.as_str())
        else {
            continue;
        };
        let bass = kind == "sub808";
        for clip in &mut track.clips {
            let Clip::Notes(clip) = clip else { continue };
            let pattern = clip.loop_beats.unwrap_or(clip.length_beats);
            let mut notes = parse_tuned_notes(&clip.notes)?;
            let mut hats: Vec<_> = notes
                .iter()
                .filter(|n| is_hat(n.pitch))
                .map(|n| n.start_beats)
                .collect();
            hats.sort_by(f64::total_cmp);
            let mut moved = false;
            for n in &mut notes {
                // Keep a roll's anchor and subdivisions together, including a
                // pitched final accent routed onto a separate kit lane.
                if !bass && is_hat(n.pitch) {
                    let i = hats.partition_point(|t| *t < n.start_beats);
                    let in_roll = i
                        .checked_sub(1)
                        .and_then(|j| hats.get(j))
                        .is_some_and(|prev| n.start_beats - prev <= 1.0 / 6.0 + 1e-8)
                        || hats
                            .get(i + 1)
                            .is_some_and(|next| next - n.start_beats <= 1.0 / 6.0 + 1e-8);
                    if in_roll || n.cents < 0.0 {
                        continue;
                    }
                }
                let timeline = clip.start_beats + n.start_beats;
                let step = (timeline / SIXTEENTH).round() as i64;
                let grid = step as f64 * SIXTEENTH;
                let Some(fraction) = zak_offset(n.pitch, bass, step) else {
                    continue;
                };
                // Capture an existing pocket up to 22% either side of the
                // sixteenth. Triplet and 32nd/48th subdivisions fall outside.
                if (timeline - grid).abs() > 0.22 * SIXTEENTH + 1e-7 {
                    continue;
                }
                let target = if feel == PocketFeel::Zak {
                    grid + fraction * SIXTEENTH
                } else {
                    grid
                };
                let relative = target - clip.start_beats;
                if relative < 0.0
                    || relative + n.length_beats > pattern + 1e-9
                    || (timeline - target).abs() < 1e-9
                {
                    continue;
                }
                n.start_beats = relative;
                moved = true;
            }
            if moved {
                clip.notes = write_notes(&mut notes);
                changed = true;
            }
        }
    }
    if changed {
        candidate.validate()?;
        *project = candidate;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Device, Track};

    fn clip(text: &str) -> NoteClip {
        NoteClip {
            notes: text.into(),
            length_beats: 4.0,
            ..Default::default()
        }
    }

    fn track(project: &mut Project, name: &str, notes: NoteClip) {
        project.order.push(name.to_owned());
        project.tracks.insert(
            name.to_owned(),
            Track {
                instrument: Some(Device {
                    kind: name.into(),
                    ..Default::default()
                }),
                clips: vec![Clip::Notes(notes)],
                ..Default::default()
            },
        );
    }

    fn read(project: &Project, name: &str) -> Vec<TunedNote> {
        let Clip::Notes(c) = &project.tracks[name].clips[0] else {
            panic!("note clip")
        };
        parse_tuned_notes(&c.notes).unwrap()
    }

    #[test]
    fn pocket_preserves_loop_head_and_matches_kick_and_bass_in_seconds_at_both_tempos() {
        for bpm in [92.0, 155.0] {
            let mut p = Project {
                tempo_bpm: bpm,
                ..Default::default()
            };
            track(
                &mut p,
                "kit",
                clip("0 36 .1 1\n.75 36 .1 .8\n1 38 .15 .9\n1.25 42 .1 .65"),
            );
            track(&mut p, "sub808", clip("0 41+0.001c .75 .9\n.75 48 .20 .8"));
            let original = read(&p, "kit");
            assert!(apply_drum_pocket(&mut p, PocketFeel::Zak).unwrap());
            let drums = read(&p, "kit");
            let bass = read(&p, "sub808");
            for (kick, sub) in drums[..2].iter().zip(bass.iter()) {
                assert!((sub.start_beats - kick.start_beats).abs() < 1e-6);
                assert!(sub.start_beats >= 0.0 && sub.start_beats + sub.length_beats <= 4.0);
            }
            assert_eq!(bass[0].start_beats, 0.0);
            assert_eq!(bass[0].cents, 0.001);
            let seconds = 60.0 / bpm;
            assert_eq!(bass[1].start_beats, 0.75);
            assert!(bass[0].start_beats + bass[0].length_beats <= bass[1].start_beats);
            assert!(((drums[2].start_beats - 1.) * seconds - 0.16 * seconds / 4.).abs() < 1e-8);
            assert!((drums[3].start_beats - (1.0 + 0.58 * 0.5)).abs() < 1e-9);
            assert!(!apply_drum_pocket(&mut p, PocketFeel::Zak).unwrap());
            assert!(apply_drum_pocket(&mut p, PocketFeel::Raster).unwrap());
            assert_eq!(read(&p, "kit"), original);
        }
    }

    #[test]
    fn accent_retake_keeps_its_routing_and_leaves_existing_tracks_and_dry_hits_alone() {
        let mut p = Project::default();
        track(&mut p, "kit", clip("0 36 .2 1"));
        p.order.push("kit-Rolaccent".into());
        p.tracks.insert("kit-Rolaccent".into(), Track::default());
        let generate = |p: &mut Project, division, split| {
            write_hihat_roll(p, "kit", 0, 1.0..2.0, division, Some(4), split).unwrap()
        };
        assert!(generate(&mut p, RollDivision::ThirtySecond, true));
        let lane = "kit-Rolaccent_2";
        assert!(p.tracks["kit-Rolaccent"].clips.is_empty());
        assert_eq!(p.tracks[lane].pan, 0.);
        p.tracks.get_mut(lane).unwrap().space =
            Some(crate::project::SpacePreset::BehindShoulder.space());
        assert!(!generate(&mut p, RollDivision::ThirtySecond, true));
        let Clip::Notes(accent) = &mut p.tracks.get_mut(lane).unwrap().clips[0] else {
            unreachable!();
        };
        let mut notes = parse_tuned_notes(&accent.notes).unwrap();
        notes[0].velocity = 0.2;
        accent.notes = write_notes(&mut notes);
        p = Project::parse(&p.to_text().unwrap()).unwrap();
        assert!(generate(&mut p, RollDivision::FortyEighth, true));
        assert_eq!(p.order.len(), 3);
        assert!(p.tracks[lane].space.is_some());
        assert!(read(&p, "kit").iter().all(|n| n.cents == 0.));
        assert!(read(&p, lane).iter().all(|n| n.pitch == 42 && n.cents < 0.));
        assert_eq!(read(&p, "kit").len() + read(&p, lane).len(), 13);
        assert!(generate(&mut p, RollDivision::ThirtySecond, false));
        assert!(read(&p, lane).is_empty());
        assert_eq!(read(&p, "kit").len(), 9);
        assert!(!generate(&mut p, RollDivision::ThirtySecond, false));
        assert!(generate(&mut p, RollDivision::TwentyFourth, true));
        assert_eq!(p.order.len(), 3);
        assert!(p.tracks[lane].space.is_some());
        p.validate().unwrap();
    }

    #[test]
    fn overlapping_roll_rewrites_keep_hand_played_kicks_and_snares() {
        use crate::nada_yoga::{ShowcaseKind, build_showcase_project};
        let mut blank = Project::default();
        track(&mut blank, "kit", clip("0 36 .2 1"));
        write_hihat_roll(
            &mut blank,
            "kit",
            0,
            3.5..4.,
            RollDivision::ThirtySecond,
            Some(4),
            true,
        )
        .unwrap();
        let nachtbrons = build_showcase_project(ShowcaseKind::Nachtbrons).unwrap();
        for (mut project, kit, lane) in [
            (blank, "kit", "kit-Rolaccent"),
            (nachtbrons, "Nacht-808", "Rolaccent"),
        ] {
            let Clip::Notes(accent) = &mut project.tracks.get_mut(lane).unwrap().clips[0] else {
                panic!("expected accent clip");
            };
            let at = 3.5 - accent.start_beats;
            accent.notes.push_str(&format!(
                "\n{} 36 .05 .77\n{} 38 .08 .62",
                at + 0.125,
                at + 0.25
            ));
            let hand_played = |project: &Project| {
                read(project, lane)
                    .into_iter()
                    .filter(|n| matches!(n.pitch, 36 | 38))
                    .collect::<Vec<_>>()
            };
            let expected = hand_played(&project);
            assert_eq!(expected.len(), 2);
            for split in [true, false] {
                assert!(
                    write_hihat_roll(
                        &mut project,
                        kit,
                        0,
                        3.5..3.95,
                        RollDivision::FortyEighth,
                        Some(3),
                        split,
                    )
                    .unwrap()
                );
                assert_eq!(hand_played(&project), expected);
            }
        }
    }

    #[test]
    fn switching_pocket_keeps_triplet_roll_spacing() {
        let mut p = Project::default();
        let mut c = clip("1 38 .2 .9");
        apply_hihat_roll(&mut c, 0.25, 0.5, RollDivision::FortyEighth, Some(3)).unwrap();
        track(&mut p, "kit", c);
        let hats = |p: &Project| {
            read(p, "kit")
                .into_iter()
                .filter(|n| n.pitch == 42)
                .collect::<Vec<_>>()
        };
        let before = hats(&p);
        assert!(apply_drum_pocket(&mut p, PocketFeel::Zak).unwrap());
        assert_eq!(hats(&p), before);
    }

    #[test]
    fn registered_clip_boundaries_keep_split_bass_pickup_with_kick() {
        let mut p = Project::default();
        track(&mut p, "kit", clip("1.75 36 .1 1"));
        let mut bass = clip("0 41 .2 .9");
        bass.start_beats = 1.75;
        track(&mut p, "sub808", bass);
        apply_drum_pocket(&mut p, PocketFeel::Zak).unwrap();
        assert_eq!(
            read(&p, "kit")[0].start_beats,
            1.75 + read(&p, "sub808")[0].start_beats
        );
    }

    #[test]
    fn rolls_share_one_lane_after_source_clip_indices_change() {
        let mut p = Project::default();
        let mut first = clip("0 36 .2 1");
        first.start_beats = 4.;
        track(&mut p, "kit", first);
        let mut second = clip("0 36 .2 1");
        second.start_beats = 8.;
        p.tracks
            .get_mut("kit")
            .unwrap()
            .clips
            .push(Clip::Notes(second));
        let roll = |p: &mut Project, index, split| {
            write_hihat_roll(
                p,
                "kit",
                index,
                2.0..4.0,
                RollDivision::ThirtySecond,
                Some(4),
                split,
            )
            .unwrap()
        };
        assert!(roll(&mut p, 0, true));
        assert!(roll(&mut p, 1, true));
        let lane = &p.order[1].clone();
        assert_eq!(p.order.len(), 2);
        assert_eq!(p.tracks[lane].clips.len(), 2);
        p.tracks
            .get_mut("kit")
            .unwrap()
            .clips
            .insert(0, Clip::Notes(clip("0 36 .2 1")));
        assert!(roll(&mut p, 1, false));
        p.tracks.get_mut("kit").unwrap().clips.remove(0);
        assert!(roll(&mut p, 0, true));
        assert_eq!(p.order.len(), 2);
        assert!(
            p.tracks[lane]
                .clips
                .iter()
                .all(|c| matches!(c, Clip::Notes(c) if !c.notes.is_empty()))
        );
        assert_eq!(p.tracks[lane].clips.len(), 2);
    }

    #[test]
    fn nachtbrons_can_replace_the_factory_accent_with_a_dry_roll() {
        use crate::nada_yoga::{ShowcaseKind, build_showcase_project};
        let mut p = build_showcase_project(ShowcaseKind::Nachtbrons).unwrap();
        let order = p.order.clone();
        let later = p.tracks["Rolaccent"].clips[1..].to_vec();
        assert!(!read(&p, "Rolaccent").is_empty());
        write_hihat_roll(
            &mut p,
            "Nacht-808",
            0,
            2.0..4.0,
            RollDivision::ThirtySecond,
            None,
            false,
        )
        .unwrap();
        assert!(read(&p, "Rolaccent").is_empty());
        assert_eq!(p.tracks["Rolaccent"].clips[1..], later);
        assert_eq!(p.order, order);
        write_hihat_roll(
            &mut p,
            "Nacht-808",
            0,
            2.0..4.0,
            RollDivision::ThirtySecond,
            Some(4),
            true,
        )
        .unwrap();
        assert_eq!(p.order, order);
        assert_eq!(
            p.tracks["Rolaccent"]
                .clips
                .iter()
                .filter(
                    |c| matches!(c, Clip::Notes(c) if c.start_beats < 4. && !c.notes.is_empty())
                )
                .count(),
            1
        );
    }

    #[test]
    fn rolls_rewrite_only_hats_in_selection_and_preserve_editable_gates_velocity_and_drop() {
        for (division, count) in [
            (RollDivision::TwentyFourth, 6),
            (RollDivision::ThirtySecond, 8),
            (RollDivision::FortyEighth, 12),
        ] {
            let mut c =
                clip("0 46 .125 .70\n1 42 .125 .70\n1.25 36 .2 1\n1.5 46 .125 .7\n2 42 .125 .72");
            apply_hihat_roll(&mut c, 1., 1., division, Some(4)).unwrap();
            let notes = parse_tuned_notes(&c.notes).unwrap();
            let roll: Vec<_> = notes
                .iter()
                .filter(|n| is_hat(n.pitch) && (1.0..2.0).contains(&n.start_beats))
                .collect();
            assert_eq!(notes.len(), count + 3);
            assert_eq!(roll.len(), count);
            assert!(notes.iter().any(|n| n.pitch == 36 && n.velocity == 1.0));
            assert_eq!(roll[0].velocity, 0.42);
            assert!((roll[count - 1].velocity - 0.92).abs() < 1e-9);
            assert_eq!(roll[count - 1].cents, -400.0);
            assert!(roll.windows(2).all(|w| {
                (w[1].start_beats - w[0].start_beats - division.step()).abs() < 1e-9
                    && w[0].pitch == 42
                    && w[0].velocity < w[1].velocity
            }));
            assert!(!apply_hihat_roll(&mut c, 1., 1., division, Some(4)).unwrap());
        }
    }
}
