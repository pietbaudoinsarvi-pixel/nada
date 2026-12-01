//! Offline musical advisor (`Luisterkompas`: "Wat mist mijn stuk nog?").
//!
//! Inspects any open `Project` instantaneously (< 0.2 ms) across six musical
//! dimensions (grounding, pure intonation, macro form, shared room, mix breathing,
//! and final polish) and surfaces at most 3 concrete, zero-jargon Dutch suggestions,
//! each wired to a deterministic 1-click `PROEF` action.

use crate::{
    Project,
    arranger::{VormBoog, arrange_project, finish_for_sharing},
    master::MasterStyle,
    mix_breath::{TrackMixRole, apply_mix_breath, classify_track_role},
    nada_yoga::{AscentLevel, TuningSystem, parse_tonic_pc},
    project::{Clip, Device, NoteClip, Setting, Track},
    room_band::{RoomFeel, apply_kamerband},
};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompassAction {
    AddGrondtoon,
    EnableReineKlank,
    ArrangeWholePiece,
    PlaceInRoom,
    BalanceMix,
    FinishForSharing,
}

impl CompassAction {
    pub fn button_nl(self) -> &'static str {
        match self {
            Self::AddGrondtoon => "Leg grondtoon onder",
            Self::EnableReineKlank => "Zet Reine klank aan",
            Self::ArrangeWholePiece => "Maak heel stuk",
            Self::PlaceInRoom => "Zet in één ruimte",
            Self::BalanceMix => "Ademruimte in mix",
            Self::FinishForSharing => "Klaar om te delen",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompassHint {
    pub title_nl: String,
    pub reason_nl: String,
    pub action: CompassAction,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CompassReport {
    pub hints: Vec<CompassHint>,
    pub headline_nl: String,
}

fn project_span_beats(project: &Project) -> f64 {
    project
        .tracks
        .values()
        .flat_map(|t| t.clips.iter())
        .map(|c| match c {
            Clip::Notes(n) => n.start_beats + n.length_beats,
            Clip::Audio(a) => a.start_beats + a.length_beats,
        })
        .fold(0.0_f64, f64::max)
}

/// Inspect a project instantaneously and return up to 3 high-leverage musical suggestions.
pub fn inspect_compass(project: &Project) -> CompassReport {
    let active_tracks: Vec<(&String, &Track, TrackMixRole)> = project
        .order
        .iter()
        .filter_map(|name| {
            let t = project.tracks.get(name)?;
            if t.mute {
                return None;
            }
            Some((name, t, classify_track_role(name, t)))
        })
        .collect();

    if active_tracks.is_empty() {
        return CompassReport {
            hints: Vec::new(),
            headline_nl: "Voeg eerst een eerste klank of melodie toe; het kompas luistert mee."
                .into(),
        };
    }

    let mut hints = Vec::new();
    let has_foundation_or_bass = active_tracks
        .iter()
        .any(|(_, _, r)| matches!(r, TrackMixRole::Foundation | TrackMixRole::Bass));
    let has_pure_tuning = project
        .tuning
        .as_deref()
        .and_then(TuningSystem::from_slug)
        .is_some_and(TuningSystem::is_pure);
    let has_acoustic_indian = active_tracks.iter().any(|(_, t, _)| {
        t.instrument
            .as_ref()
            .is_some_and(|d| matches!(d.kind.as_str(), "tanpura" | "bansuri" | "kala"))
    });
    let span = project_span_beats(project);
    let has_room = project
        .tracks
        .values()
        .any(|t| !t.mute && t.sends.keys().any(|r| project.returns.contains_key(r)));
    let has_mix_breath = active_tracks.iter().any(|(_, t, _)| {
        t.fx.iter()
            .any(|d| d.name.as_deref() == Some("mix_breath_eq"))
    });
    let centered_harmonies = active_tracks
        .iter()
        .filter(|(_, t, r)| *r == TrackMixRole::Harmony && t.pan.abs() < 0.04)
        .count();
    let has_master = project.master.fx.iter().any(|d| {
        d.name
            .as_deref()
            .is_some_and(|n| n.starts_with("ai_master_"))
    });

    // 1. Grounding floor
    if !has_foundation_or_bass {
        hints.push(CompassHint {
            title_nl: "Warme grond onder je stuk".into(),
            reason_nl: "Je melodie zweeft mooi, maar mist nog een rustige vloer onderin.".into(),
            action: CompassAction::AddGrondtoon,
        });
    }

    // 2. Pure 22-shruti intonation when acoustic/drone parts exist
    if !has_pure_tuning && has_acoustic_indian {
        hints.push(CompassHint {
            title_nl: "Laat intervallen stil inklappen".into(),
            reason_nl: "Stem alle tonen zuiver op je grondtoon voor warmere samenklank.".into(),
            action: CompassAction::EnableReineKlank,
        });
    }

    // 3. Macro arrangement when still a short loop
    if span > 0.5 && span <= 16.5 && project.sections.is_empty() {
        hints.push(CompassHint {
            title_nl: "Van lus naar heel stuk".into(),
            reason_nl: "Dit idee draagt een volledige opbouw met adempauze en zachte landing."
                .into(),
            action: CompassAction::ArrangeWholePiece,
        });
    }

    // 4. Shared acoustic room when 2+ tracks play dry
    if active_tracks.len() >= 2 && !has_room {
        hints.push(CompassHint {
            title_nl: "Zet de partijen samen".into(),
            reason_nl: "De sporen klinken nog los van elkaar. Eén houten ruimte verbindt ze."
                .into(),
            action: CompassAction::PlaceInRoom,
        });
    }

    // 5. Mix breathing when 3+ tracks or twin centered harmony beds exist without mix_breath_eq
    if (active_tracks.len() >= 3 || centered_harmonies >= 2) && !has_mix_breath {
        hints.push(CompassHint {
            title_nl: "Geef de mix ademruimte".into(),
            reason_nl: "Ruim het warme laag licht op zodat je hoofdpartij vrij blijft dragen."
                .into(),
            action: CompassAction::BalanceMix,
        });
    }

    // 6. Final polish when the piece already has form (> 24 beats or sections) and no master yet
    if (span >= 24.0 || !project.sections.is_empty()) && !has_master {
        hints.push(CompassHint {
            title_nl: "Eindglans om te delen".into(),
            reason_nl: "Je opbouw staat. Geef het stuk veilige piekruimte en helder luistervolume."
                .into(),
            action: CompassAction::FinishForSharing,
        });
    }

    hints.truncate(3);

    let headline_nl = if hints.is_empty() {
        "Je stuk is in balans, gegrond en klaar om te beluisteren of te exporteren.".into()
    } else if hints.len() == 1 {
        "1 gerichte vervolgstap gevonden voor dit stuk.".into()
    } else {
        format!(
            "{} gerichte vervolgstappen gevonden voor dit stuk.",
            hints.len()
        )
    };

    CompassReport { hints, headline_nl }
}

/// Apply one `CompassAction` deterministically to `project`, ready for `PROEF`.
pub fn apply_compass_action(
    project: &mut Project,
    dir: &Path,
    action: CompassAction,
) -> Result<String, String> {
    match action {
        CompassAction::AddGrondtoon => {
            let sa_pc = parse_tonic_pc(&project.key);
            let sa_midi = 48 + sa_pc;
            let span = project_span_beats(project).max(16.0);
            // Floor to 2 decimals so formatted note duration NEVER rounds up above clip.length_beats.
            let note_len = ((span * 100.0).floor() / 100.0).clamp(0.125, span);
            let level = AscentLevel::from_unit(project.ascent.unwrap_or(0.35));
            let prof = level.profile();

            let mut dev = Device {
                kind: "tanpura".into(),
                ..Device::default()
            };
            let tuning_slug = project
                .tanpura
                .as_ref()
                .and_then(|t| t.string.as_deref())
                .unwrap_or_else(|| prof.tanpura.slug());
            let jawari = project
                .tanpura
                .as_ref()
                .and_then(|t| t.jawari)
                .unwrap_or_else(|| f64::from(prof.jawari_openness));
            dev.params
                .insert("tuning".into(), Setting::Choice(tuning_slug.into()));
            dev.params
                .insert("jawari".into(), Setting::Number(jawari.clamp(0.0, 1.0)));
            dev.params.insert("breath".into(), Setting::Number(0.42));
            dev.params.insert("autonomous".into(), Setting::Number(1.0));

            let mut name = "grondtoon".to_string();
            let mut n = 2usize;
            while project.tracks.contains_key(&name) {
                name = format!("grondtoon_{n}");
                n += 1;
            }
            project.tracks.insert(
                name.clone(),
                Track {
                    instrument: Some(dev),
                    clips: vec![Clip::Notes(NoteClip {
                        start_beats: 0.0,
                        length_beats: span,
                        notes: format!("0 {sa_midi} {note_len:.2} 0.72"),
                        loop_beats: None,
                    })],
                    gain_db: -15.5,
                    depth: Some(0.70),
                    shruti_follow: Some(1.0),
                    ..Track::default()
                },
            );
            project.order.push(name.clone());
            project.validate()?;
            Ok(format!("Warme grondtoon ({name}) onder je stuk gelegd."))
        }
        CompassAction::EnableReineKlank => {
            project.tuning = Some(TuningSystem::Shruti22.slug().to_string());
            project.validate()?;
            Ok("Reine klank aangezet op basis van je grondtoon.".into())
        }
        CompassAction::ArrangeWholePiece => {
            let report = arrange_project(project, VormBoog::RustigeReis)?;
            Ok(report.summary_nl)
        }
        CompassAction::PlaceInRoom => {
            let report = apply_kamerband(project, RoomFeel::HoutenKamer, 0.72)?;
            Ok(report.summary_nl)
        }
        CompassAction::BalanceMix => {
            let report = apply_mix_breath(project, dir)?;
            Ok(report.summary_nl())
        }
        CompassAction::FinishForSharing => {
            let report = finish_for_sharing(project, dir, MasterStyle::Streaming)?;
            Ok(report.summary_nl)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn starter_flute_loop() -> Project {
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
                    length_beats: 8.0,
                    notes: "0 D4 1.8 0.76\n2 F4 1.8 0.78\n4 A4 2.0 0.80\n6 G4 1.8 0.74".into(),
                    loop_beats: None,
                })],
                ..Track::default()
            },
        );
        p.order = vec!["bamboefluit".into()];
        p
    }

    #[test]
    fn compass_progressively_guides_a_starter_loop_to_a_finished_piece() {
        let mut p = starter_flute_loop();
        let mut seen = Vec::new();
        for _ in 0..6 {
            let report = inspect_compass(&p);
            assert!(!report.headline_nl.contains('\u{2014}'));
            assert!(report.hints.len() <= 3);
            let Some(first) = report.hints.first() else {
                break;
            };
            assert!(!first.title_nl.contains('\u{2014}'));
            assert!(!first.reason_nl.contains('\u{2014}'));
            assert!(!first.action.button_nl().contains('\u{2014}'));
            let msg = apply_compass_action(&mut p, Path::new("."), first.action)
                .expect("apply compass action");
            assert!(!msg.contains('\u{2014}'));
            p.validate().expect("valid project after compass action");
            seen.push(first.action);
        }
        // Should have guided through grounding, pure tuning, arrangement, room, and finishing!
        assert!(seen.contains(&CompassAction::AddGrondtoon));
        assert!(seen.contains(&CompassAction::EnableReineKlank));
        assert!(seen.contains(&CompassAction::ArrangeWholePiece));
        let final_report = inspect_compass(&p);
        assert!(
            final_report.hints.is_empty(),
            "expected piece to reach balanced state, remaining: {:?}",
            final_report.hints
        );
    }
}
