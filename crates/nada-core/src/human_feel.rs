//! Human phrase-arc velocity & microtiming breath (`Levend Spel`).
//!
//! Replaces flat, mechanical uniform velocities (`0.80`) and robotic grid starts
//! with genuine musical phrasing: detects natural phrases separated by breath gaps,
//! swells velocity smoothly toward each phrase's melodic apex, softens phrase endings,
//! keeps downbeat 1 (*Sam*) rock-solid on the floor, and preserves 100% of microtonal
//! `cents` offsets (`22-shruti` / Organism Keys) strictly within clip bounds.

use crate::{
    Project,
    mix_breath::{TrackMixRole, classify_track_role},
    project::{Clip, NoteClip, TunedNote, parse_tuned_notes},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FeelPreset {
    ZachteAdem,
    #[default]
    NatuurlijkeHand,
    VrijeZang,
    AdemZang,
}

impl FeelPreset {
    pub const ALL: [Self; 4] = [
        Self::ZachteAdem,
        Self::NatuurlijkeHand,
        Self::VrijeZang,
        Self::AdemZang,
    ];

    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug.trim().to_ascii_lowercase().as_str() {
            "adem" | "zachte_adem" | "zacht" => Some(Self::ZachteAdem),
            "hand" | "natuurlijke_hand" | "natuurlijk" => Some(Self::NatuurlijkeHand),
            "zang" | "vrije_zang" | "vrij" => Some(Self::VrijeZang),
            "adem_zang" => Some(Self::AdemZang),
            _ => None,
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::ZachteAdem => "adem",
            Self::NatuurlijkeHand => "hand",
            Self::VrijeZang => "zang",
            Self::AdemZang => "adem_zang",
        }
    }

    pub fn label_nl(self) -> &'static str {
        match self {
            Self::ZachteAdem => "Zachte adem",
            Self::NatuurlijkeHand => "Natuurlijke hand",
            Self::VrijeZang => "Vrije zang",
            Self::AdemZang => "Vrije adem-maat",
        }
    }

    pub fn help_nl(self) -> &'static str {
        match self {
            Self::ZachteAdem => "Intieme boog met zachte inzet en ruime dynamiek.",
            Self::NatuurlijkeHand => "Subtiele studio-aanslag met vaste eerste tel.",
            Self::AdemZang => crate::samaveda::SamavikaraOp::Parvan.help_nl(),
            Self::VrijeZang => "Expressieve melodieboog met levendige frasering.",
        }
    }

    fn grid_params(self) -> Option<(f64, f64, f64)> {
        // (vel_floor, vel_peak, max_shift_ms)
        match self {
            Self::ZachteAdem => Some((0.34, 0.84, 10.0)),
            Self::NatuurlijkeHand => Some((0.48, 0.88, 7.0)),
            Self::VrijeZang => Some((0.38, 0.94, 14.0)),
            Self::AdemZang => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct FeelReport {
    pub preset: FeelPreset,
    pub touched_tracks: usize,
    pub touched_notes: usize,
    pub summary_nl: String,
}

fn format_tuned_notes(notes: &[TunedNote]) -> String {
    notes
        .iter()
        .map(TunedNote::to_line)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Apply human phrase-arc velocity & subtle microtiming to a single `NoteClip`.
/// Returns the number of notes shaped.
pub fn humanize_clip(
    clip: &mut NoteClip,
    tempo_bpm: f64,
    preset: FeelPreset,
) -> Result<usize, String> {
    humanize_clip_with_school(clip, tempo_bpm, preset, Default::default())
}

fn humanize_clip_with_school(
    clip: &mut NoteClip,
    tempo_bpm: f64,
    preset: FeelPreset,
    school: crate::samaveda::ChantSchool,
) -> Result<usize, String> {
    if clip.notes.trim().is_empty() {
        return Ok(0);
    }
    let Some((v_floor, v_peak, max_ms)) = preset.grid_params() else {
        crate::samaveda::apply_parvan_timing(clip, tempo_bpm, school)?;
        return Ok(clip.notes.lines().count());
    };
    let mut notes = parse_tuned_notes(&clip.notes)?;

    let bpm = if tempo_bpm.is_finite() {
        tempo_bpm.clamp(30.0, 260.0)
    } else {
        96.0
    };
    let pattern_len = clip.loop_beats.unwrap_or(clip.length_beats);
    if !pattern_len.is_finite() || pattern_len <= 0.0 {
        return Ok(0);
    }
    let min_dur = (pattern_len * 0.1).clamp(1e-4, 0.05);
    let max_shift_beats = (max_ms / 1000.0) * (bpm / 60.0);
    let phi = 0.5 * (1.0 + 5.0_f64.sqrt());

    // Group simultaneous notes into onset clusters (chords) so chord tones never flam or smear.
    let mut groups: Vec<(usize, usize)> = Vec::new();
    let mut g_start = 0usize;
    for i in 1..notes.len() {
        if (notes[i].start_beats - notes[g_start].start_beats).abs() > 0.025 {
            groups.push((g_start, i));
            g_start = i;
        }
    }
    groups.push((g_start, notes.len()));

    // Group onset clusters into natural phrases split by silence gaps > 0.75 beats.
    let mut phrases: Vec<(usize, usize)> = Vec::new();
    let mut p_g_start = 0usize;
    for gi in 1..groups.len() {
        let (prev_s, prev_e) = groups[gi - 1];
        let prev_end = notes[prev_s..prev_e]
            .iter()
            .map(|n| n.start_beats + n.length_beats)
            .fold(0.0_f64, f64::max);
        let cur_start = notes[groups[gi].0].start_beats;
        if cur_start - prev_end > 0.75 {
            phrases.push((p_g_start, gi));
            p_g_start = gi;
        }
    }
    phrases.push((p_g_start, groups.len()));

    for (pg_start, pg_end) in phrases {
        let len = pg_end - pg_start;
        // Locate the melodic apex onset group (highest pitch, tie-broken by longest duration).
        let mut apex_rel = len / 2;
        let mut best_score = f64::NEG_INFINITY;
        for (rel, &(ns, ne)) in groups[pg_start..pg_end].iter().enumerate() {
            let group_score = notes[ns..ne]
                .iter()
                .map(|n| f64::from(n.pitch) + n.length_beats * 1.5)
                .fold(f64::NEG_INFINITY, f64::max);
            if group_score > best_score {
                best_score = group_score;
                apex_rel = rel;
            }
        }

        for (rel, &(ns, ne)) in groups[pg_start..pg_end].iter().enumerate() {
            let shape = if len <= 1 {
                0.78
            } else {
                let dist = if rel <= apex_rel {
                    let denom = apex_rel.max(1) as f64;
                    1.0 - (apex_rel - rel) as f64 / denom
                } else {
                    let denom = (len - 1 - apex_rel).max(1) as f64;
                    1.0 - (rel - apex_rel) as f64 / denom
                };
                let tail_soften = if rel == len - 1 && len >= 3 {
                    0.82
                } else {
                    1.0
                };
                (0.5 - 0.5 * (std::f64::consts::PI * dist.clamp(0.0, 1.0)).cos()) * tail_soften
            };

            let group_onset = notes[ns].start_beats;
            // Grid-anchored idempotence: snap reference to nearest 16th so repeated runs
            // land on the exact same human microtiming instead of accumulating drift.
            let grid_base = (group_onset * 4.0).round() / 4.0;
            let beat_mod = grid_base.rem_euclid(4.0);
            let is_downbeat = beat_mod < 0.04 || (4.0 - beat_mod) < 0.04;
            let beat_accent = if is_downbeat { 0.08 } else { 0.0 };
            let target_vel = (v_floor + (v_peak - v_floor) * shape + beat_accent).clamp(0.18, 0.96);

            let near_grid = (group_onset - grid_base).abs() <= max_shift_beats * 1.25 + 0.002;
            let phase = ((grid_base * 4.0).round() * phi).fract() * 2.0 - 1.0;
            let shifted_onset = if !is_downbeat && grid_base > 0.05 && near_grid {
                let max_start = (pattern_len - min_dur).max(0.0);
                Some((grid_base + phase * max_shift_beats).clamp(0.0, max_start))
            } else {
                None
            };

            for n in &mut notes[ns..ne] {
                n.velocity = (target_vel * 1000.0).round() / 1000.0;
                if let Some(new_start) = shifted_onset {
                    let avail = (pattern_len - new_start).max(min_dur);
                    n.start_beats = new_start;
                    n.length_beats = n.length_beats.min(avail).max(min_dur.min(avail));
                }
            }
        }
    }

    notes.sort_by(|a, b| a.start_beats.total_cmp(&b.start_beats));
    clip.notes = format_tuned_notes(&notes);
    Ok(notes.len())
}

/// Apply human phrase-arc feel across all melodic/harmonic/bass tracks in a `Project`.
/// Keeps `tanpura`/`grondtoon` and drum kits untouched unless no other melodic tracks exist.
pub fn humanize_project_melodies(
    project: &mut Project,
    preset: FeelPreset,
) -> Result<FeelReport, String> {
    let mut candidate = project.clone();
    let report = humanize_project(&mut candidate, preset)?;
    *project = candidate;
    Ok(report)
}

fn humanize_project(project: &mut Project, preset: FeelPreset) -> Result<FeelReport, String> {
    let tempo = project.tempo_bpm;
    let school = crate::samaveda::ChantSchool::from_project(project);
    let mut touched_tracks = 0usize;
    let mut touched_notes = 0usize;

    let names: Vec<String> = project.order.clone();
    for name in names {
        let Some(track) = project.tracks.get_mut(&name) else {
            continue;
        };
        if track.mute {
            continue;
        }
        let role = classify_track_role(&name, track);
        if matches!(role, TrackMixRole::Foundation | TrackMixRole::Rhythm) {
            continue;
        }
        let mut track_notes = 0usize;
        for clip in &mut track.clips {
            if let Clip::Notes(nc) = clip {
                track_notes += humanize_clip_with_school(nc, tempo, preset, school)?;
            }
        }
        if track_notes > 0 {
            touched_tracks += 1;
            touched_notes += track_notes;
        }
    }

    if touched_notes == 0 {
        return Err("Geen melodie- of akkoordnoten gevonden om adem te geven.".into());
    }

    project.validate()?;
    let sporen = if touched_tracks == 1 {
        "1 spoor".to_string()
    } else {
        format!("{touched_tracks} sporen")
    };
    let summary_nl = format!(
        "Levend spel ({}): {touched_notes} noten op {sporen} kregen een natuurlijke frase-boog.",
        preset.label_nl()
    );
    Ok(FeelReport {
        preset,
        touched_tracks,
        touched_notes,
        summary_nl,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Device, Track};

    #[test]
    fn humanize_clip_creates_phrase_velocity_arc_and_preserves_shrutis_and_sam() {
        let mut clip = NoteClip {
            start_beats: 0.0,
            length_beats: 4.0,
            notes: "0 62 0.9 0.80\n1 66-13.7c 0.9 0.80\n2 69+2.0c 0.9 0.80\n3 64 0.9 0.80".into(),
            loop_beats: None,
        };
        let count = humanize_clip(&mut clip, 96.0, FeelPreset::VrijeZang).expect("humanize");
        assert_eq!(count, 4);
        let parsed = parse_tuned_notes(&clip.notes).expect("valid");
        assert_eq!(parsed.len(), 4);
        // Beat 1 (*Sam*) stays rock-solid at 0.0!
        assert!((parsed[0].start_beats - 0.0).abs() < 1e-6);
        // Microtonal shrutis preserved!
        assert!((parsed[1].cents - (-13.7)).abs() < 0.1);
        assert!((parsed[2].cents - 2.0).abs() < 0.1);
        // Apex note (pitch 69) is louder than the soft phrase tail (pitch 64)!
        assert!(parsed[2].velocity > parsed[3].velocity + 0.12);
        // All notes stay strictly within clip length.
        for n in &parsed {
            assert!(n.start_beats + n.length_beats <= clip.length_beats + 1e-3);
        }
    }

    #[test]
    fn humanize_project_melodies_validates_and_has_zero_em_dashes() {
        for preset in FeelPreset::ALL {
            assert!(!preset.label_nl().contains('\u{2014}'));
            assert!(!preset.help_nl().contains('\u{2014}'));
            let mut p = Project {
                tempo_bpm: 92.0,
                key: "D minor".into(),
                ..Project::default()
            };
            p.tracks.insert(
                "bamboefluit".into(),
                Track {
                    instrument: Some(Device {
                        kind: "bansuri".into(),
                        ..Device::default()
                    }),
                    clips: vec![Clip::Notes(NoteClip {
                        start_beats: 0.0,
                        length_beats: 4.0,
                        notes: "0 D4 0.9 0.80\n1 F4 0.9 0.80\n2 A4 0.9 0.80\n3 G4 0.9 0.80".into(),
                        loop_beats: None,
                    })],
                    ..Track::default()
                },
            );
            p.order = vec!["bamboefluit".into()];
            let report = humanize_project_melodies(&mut p, preset).expect("humanize");
            assert!(!report.summary_nl.contains('\u{2014}'));
            assert_eq!(report.touched_tracks, 1);
            assert_eq!(report.touched_notes, 4);
        }
    }
}
