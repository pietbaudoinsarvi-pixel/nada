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
}

impl FeelPreset {
    pub const ALL: [Self; 3] = [Self::ZachteAdem, Self::NatuurlijkeHand, Self::VrijeZang];

    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug.trim().to_ascii_lowercase().as_str() {
            "adem" | "zachte_adem" | "zacht" => Some(Self::ZachteAdem),
            "hand" | "natuurlijke_hand" | "natuurlijk" => Some(Self::NatuurlijkeHand),
            "zang" | "vrije_zang" | "vrij" => Some(Self::VrijeZang),
            _ => None,
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::ZachteAdem => "adem",
            Self::NatuurlijkeHand => "hand",
            Self::VrijeZang => "zang",
        }
    }

    pub fn label_nl(self) -> &'static str {
        match self {
            Self::ZachteAdem => "Zachte adem",
            Self::NatuurlijkeHand => "Natuurlijke hand",
            Self::VrijeZang => "Vrije zang",
        }
    }

    pub fn help_nl(self) -> &'static str {
        match self {
            Self::ZachteAdem => "Intieme boog met zachte inzet en ruime dynamiek.",
            Self::NatuurlijkeHand => "Subtiele studio-aanslag met vaste eerste tel.",
            Self::VrijeZang => "Expressieve melodieboog met levendige frasering.",
        }
    }

    fn params(self) -> (f64, f64, f64) {
        // (vel_floor, vel_peak, max_shift_ms)
        match self {
            Self::ZachteAdem => (0.34, 0.84, 10.0),
            Self::NatuurlijkeHand => (0.48, 0.88, 7.0),
            Self::VrijeZang => (0.38, 0.94, 14.0),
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
    let mut lines = Vec::with_capacity(notes.len());
    for n in notes {
        let pitch_tok = if n.cents != 0.0 {
            format!("{}{:+}c", n.pitch, n.cents)
        } else {
            format!("{}", n.pitch)
        };
        lines.push(format!(
            "{:.4} {} {:.4} {:.3}",
            n.start_beats, pitch_tok, n.length_beats, n.velocity
        ));
    }
    lines.join("\n")
}

/// Apply human phrase-arc velocity & subtle microtiming to a single `NoteClip`.
/// Returns the number of notes shaped.
pub fn humanize_clip(
    clip: &mut NoteClip,
    tempo_bpm: f64,
    preset: FeelPreset,
) -> Result<usize, String> {
    let mut notes = parse_tuned_notes(&clip.notes)?;
    if notes.is_empty() {
        return Ok(0);
    }

    let bpm = if tempo_bpm.is_finite() {
        tempo_bpm.clamp(30.0, 260.0)
    } else {
        96.0
    };
    let pattern_len = clip.loop_beats.unwrap_or(clip.length_beats).max(0.25);
    let (v_floor, v_peak, max_ms) = preset.params();
    let max_shift_beats = (max_ms / 1000.0) * (bpm / 60.0);
    let phi = 0.5 * (1.0 + 5.0_f64.sqrt());

    // Group notes into natural phrases split by gaps > 0.75 beats.
    let mut phrases: Vec<(usize, usize)> = Vec::new();
    let mut start = 0usize;
    for i in 1..notes.len() {
        let prev_end = notes[i - 1].start_beats + notes[i - 1].length_beats;
        if notes[i].start_beats - prev_end > 0.75 {
            phrases.push((start, i));
            start = i;
        }
    }
    phrases.push((start, notes.len()));

    for (p_start, p_end) in phrases {
        let len = p_end - p_start;
        // Locate the melodic apex (highest pitch, tie-broken by longest duration) in the phrase.
        let mut apex_rel = len / 2;
        let mut best_score = f64::NEG_INFINITY;
        for (rel, n) in notes[p_start..p_end].iter().enumerate() {
            let score = f64::from(n.pitch) + n.length_beats * 1.5;
            if score > best_score {
                best_score = score;
                apex_rel = rel;
            }
        }

        for (rel, n) in notes[p_start..p_end].iter_mut().enumerate() {
            // Smooth arch peaking at apex_rel, softening both entry and phrase release.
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
                // Gentle raised cosine curve with slightly softer release tail.
                let tail_soften = if rel == len - 1 && len >= 3 {
                    0.82
                } else {
                    1.0
                };
                (0.5 - 0.5 * (std::f64::consts::PI * dist.clamp(0.0, 1.0)).cos()) * tail_soften
            };

            let beat_mod = n.start_beats.rem_euclid(4.0);
            let is_downbeat = beat_mod < 0.04 || (4.0 - beat_mod) < 0.04;
            let beat_accent = if is_downbeat { 0.08 } else { 0.0 };

            let target_vel = (v_floor + (v_peak - v_floor) * shape + beat_accent).clamp(0.18, 0.96);
            // Blend 75% phrase arc with 25% original velocity so author intent still shines.
            n.velocity = ((0.75 * target_vel + 0.25 * n.velocity).clamp(0.18, 0.96) * 1000.0)
                .round()
                / 1000.0;

            // Keep beat 1 (*Sam*) rock-solid; add subtle human breath to interior notes only.
            if !is_downbeat && n.start_beats > 0.05 {
                let phase = (rel as f64 * phi).fract() * 2.0 - 1.0;
                let shift = phase * max_shift_beats;
                let max_start = (pattern_len - 0.08).max(0.0);
                let new_start = (n.start_beats + shift).clamp(0.0, max_start);
                let new_len = n.length_beats.min((pattern_len - new_start).max(0.05));
                n.start_beats = new_start;
                n.length_beats = new_len;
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
    let tempo = project.tempo_bpm;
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
                track_notes += humanize_clip(nc, tempo, preset)?;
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
            assert!(!preset.label_nl().contains('—'));
            assert!(!preset.help_nl().contains('—'));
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
            assert!(!report.summary_nl.contains('—'));
            assert_eq!(report.touched_tracks, 1);
            assert_eq!(report.touched_notes, 4);
        }
    }
}
