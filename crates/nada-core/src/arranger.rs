//! Whole-song arrangement engine (`Vormgever`) and 1-click finish (`Klaar om te delen`).
//!
//! Turns any short sketch (1 to 8+ tracks) into a breathing, editable multi-section
//! piece with organic layer entries, a real 2-beat breath drop-out before the peak,
//! and a natural release, preserving every original note, cent offset, and effect.

use crate::{
    Project,
    master::{MasterReport, MasterStyle, auto_master},
    mix_breath::{MixBreathReport, TrackMixRole, apply_mix_breath, classify_track_role},
    project::{Clip, Section, TidePoint, Track, parse_tuned_notes},
};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum VormBoog {
    #[default]
    RustigeReis,
    BandOpPodium,
    SpiraalNaarStilte,
}

impl VormBoog {
    pub const ALL: [Self; 3] = [
        Self::RustigeReis,
        Self::BandOpPodium,
        Self::SpiraalNaarStilte,
    ];

    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug.trim().to_ascii_lowercase().as_str() {
            "rustige_reis" | "reis" | "rustig" => Some(Self::RustigeReis),
            "band" | "band_op_podium" | "podium" => Some(Self::BandOpPodium),
            "spiraal" | "spiraal_naar_stilte" | "stilte" => Some(Self::SpiraalNaarStilte),
            _ => None,
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::RustigeReis => "rustige_reis",
            Self::BandOpPodium => "band",
            Self::SpiraalNaarStilte => "spiraal",
        }
    }

    pub fn label_nl(self) -> &'static str {
        match self {
            Self::RustigeReis => "Rustige reis",
            Self::BandOpPodium => "Band op het podium",
            Self::SpiraalNaarStilte => "Spiraal naar stilte",
        }
    }

    pub fn help_nl(self) -> &'static str {
        match self {
            Self::RustigeReis => {
                "Bouwt laag voor laag op vanuit stilte, ademt kort voor de piek en landt zacht."
            }
            Self::BandOpPodium => {
                "Start direct met groove en bas, opent naar het hoogtepunt en sluit strak af."
            }
            Self::SpiraalNaarStilte => {
                "Begint vol in het hart en pelt laag voor laag af tot alleen de kern overblijft."
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct VormReport {
    pub shape: VormBoog,
    pub total_beats: f64,
    pub section_names: Vec<String>,
    pub summary_nl: String,
}

struct SectionBlueprint {
    key: &'static str,
    name: &'static str,
    units: usize,
    tide_start: f64,
    tide_end: f64,
    snap_start: bool,
    breath_drop_end: bool,
    roles: &'static [TrackMixRole],
}

fn blueprints(shape: VormBoog) -> &'static [SectionBlueprint] {
    use TrackMixRole::*;
    const ALL_ROLES: &[TrackMixRole] = &[Foundation, Harmony, Bass, Rhythm, Lead];
    const OPEN_ROLES: &[TrackMixRole] = &[Foundation, Harmony];
    const PULSE_ROLES: &[TrackMixRole] = &[Foundation, Harmony, Bass, Lead];
    const REST_ROLES: &[TrackMixRole] = &[Foundation, Harmony, Lead];
    const CORE_ROLES: &[TrackMixRole] = &[Foundation, Lead];
    const BAND_START: &[TrackMixRole] = &[Foundation, Bass, Rhythm];
    const BAND_END: &[TrackMixRole] = &[Foundation, Harmony, Lead];

    match shape {
        VormBoog::RustigeReis => &[
            SectionBlueprint {
                key: "uit_stilte",
                name: "Uit stilte",
                units: 1,
                tide_start: 0.14,
                tide_end: 0.24,
                snap_start: false,
                breath_drop_end: false,
                roles: OPEN_ROLES,
            },
            SectionBlueprint {
                key: "eerste_pols",
                name: "Eerste pols",
                units: 2,
                tide_start: 0.28,
                tide_end: 0.46,
                snap_start: false,
                breath_drop_end: false,
                roles: PULSE_ROLES,
            },
            SectionBlueprint {
                key: "adem_drempel",
                name: "Adem-drempel",
                units: 1,
                tide_start: 0.50,
                tide_end: 0.72,
                snap_start: false,
                breath_drop_end: true,
                roles: ALL_ROLES,
            },
            SectionBlueprint {
                key: "volle_stroom",
                name: "Volle stroom",
                units: 2,
                tide_start: 0.78,
                tide_end: 0.68,
                snap_start: true,
                breath_drop_end: false,
                roles: ALL_ROLES,
            },
            SectionBlueprint {
                key: "terug_naar_rust",
                name: "Terug naar rust",
                units: 1,
                tide_start: 0.24,
                tide_end: 0.08,
                snap_start: false,
                breath_drop_end: false,
                roles: REST_ROLES,
            },
        ],
        VormBoog::BandOpPodium => &[
            SectionBlueprint {
                key: "inzet",
                name: "Inzet",
                units: 1,
                tide_start: 0.34,
                tide_end: 0.42,
                snap_start: false,
                breath_drop_end: false,
                roles: BAND_START,
            },
            SectionBlueprint {
                key: "groei",
                name: "Groei",
                units: 2,
                tide_start: 0.46,
                tide_end: 0.64,
                snap_start: false,
                breath_drop_end: false,
                roles: ALL_ROLES,
            },
            SectionBlueprint {
                key: "stilte_opmaat",
                name: "Stilte-opmaat",
                units: 1,
                tide_start: 0.66,
                tide_end: 0.78,
                snap_start: false,
                breath_drop_end: true,
                roles: ALL_ROLES,
            },
            SectionBlueprint {
                key: "hoogtepunt",
                name: "Hoogtepunt",
                units: 2,
                tide_start: 0.84,
                tide_end: 0.74,
                snap_start: true,
                breath_drop_end: false,
                roles: ALL_ROLES,
            },
            SectionBlueprint {
                key: "slot",
                name: "Slot",
                units: 1,
                tide_start: 0.30,
                tide_end: 0.12,
                snap_start: false,
                breath_drop_end: false,
                roles: BAND_END,
            },
        ],
        VormBoog::SpiraalNaarStilte => &[
            SectionBlueprint {
                key: "vol_open",
                name: "Vol open",
                units: 2,
                tide_start: 0.74,
                tide_end: 0.64,
                snap_start: false,
                breath_drop_end: false,
                roles: ALL_ROLES,
            },
            SectionBlueprint {
                key: "zachter_ademen",
                name: "Zachter ademen",
                units: 2,
                tide_start: 0.52,
                tide_end: 0.36,
                snap_start: false,
                breath_drop_end: true,
                roles: PULSE_ROLES,
            },
            SectionBlueprint {
                key: "alleen_de_kern",
                name: "Alleen de kern",
                units: 1,
                tide_start: 0.24,
                tide_end: 0.14,
                snap_start: true,
                breath_drop_end: false,
                roles: CORE_ROLES,
            },
            SectionBlueprint {
                key: "stille_naklank",
                name: "Stille naklank",
                units: 1,
                tide_start: 0.10,
                tide_end: 0.05,
                snap_start: false,
                breath_drop_end: false,
                roles: OPEN_ROLES,
            },
        ],
    }
}

fn bar_beats(project: &Project) -> f64 {
    let beats = f64::from(project.time_signature[0]) * (4.0 / f64::from(project.time_signature[1]));
    if beats.is_finite() && beats >= 1.0 {
        beats
    } else {
        4.0
    }
}

fn sketch_unit_beats(project: &Project) -> f64 {
    let bar = bar_beats(project);
    let max_end = project
        .tracks
        .values()
        .flat_map(|t| t.clips.iter())
        .map(|c| match c {
            Clip::Notes(n) => n.start_beats + n.length_beats,
            Clip::Audio(a) => a.start_beats + a.length_beats,
        })
        .fold(0.0_f64, f64::max);
    // Use the sketch's natural cycle clamped to 2..=8 bars so full arrangements stay musical.
    let raw_bars = (max_end / bar).ceil().clamp(2.0, 8.0);
    // Prefer 4-bar units for short 1..2 bar loops so sections feel generous.
    let bars = if raw_bars <= 2.0 { 4.0 } else { raw_bars };
    bars * bar
}

fn clip_span(track: &Track, fallback: f64) -> f64 {
    let end = track
        .clips
        .iter()
        .map(|c| match c {
            Clip::Notes(n) => n.start_beats + n.length_beats,
            Clip::Audio(a) => a.start_beats + a.length_beats,
        })
        .fold(0.0_f64, f64::max);
    if end > 0.25 { end } else { fallback }
}

fn trim_note_lines(raw: &str, max_beats: f64) -> String {
    let Ok(notes) = parse_tuned_notes(raw) else {
        return raw.to_string();
    };
    let mut lines = Vec::new();
    for note in notes {
        if note.start_beats >= max_beats - 1e-4 {
            continue;
        }
        let dur = note.length_beats.min(max_beats - note.start_beats);
        if dur <= 0.02 {
            continue;
        }
        let pitch_tok = if note.cents.abs() >= 0.05 {
            format!("{}{:+.1}c", note.pitch, note.cents)
        } else {
            format!("{}", note.pitch)
        };
        lines.push(format!(
            "{:.4} {} {:.4} {:.3}",
            note.start_beats, pitch_tok, dur, note.velocity
        ));
    }
    lines.join("\n")
}

fn tile_clips_for_window(
    source_clips: &[Clip],
    pattern_len: f64,
    win_start: f64,
    win_len: f64,
) -> Vec<Clip> {
    if source_clips.is_empty() || win_len <= 0.25 {
        return Vec::new();
    }
    let span = pattern_len.max(1.0);
    let mut out = Vec::new();
    let mut offset = 0.0;
    while offset < win_len - 1e-4 {
        let remaining = (win_len - offset).min(span);
        for clip in source_clips {
            match clip {
                Clip::Notes(n) => {
                    if n.start_beats >= remaining - 1e-4 {
                        continue;
                    }
                    let len = n.length_beats.min(remaining - n.start_beats);
                    if len <= 0.05 {
                        continue;
                    }
                    let mut c = n.clone();
                    c.start_beats = win_start + offset + n.start_beats;
                    c.length_beats = len;
                    if let Some(lb) = c.loop_beats {
                        let clipped_lb = lb.min(len);
                        c.loop_beats = Some(clipped_lb);
                        if clipped_lb < lb - 1e-4 {
                            c.notes = trim_note_lines(&c.notes, clipped_lb);
                        }
                    } else if len < n.length_beats - 1e-4 {
                        c.notes = trim_note_lines(&c.notes, len);
                    }
                    if !c.notes.trim().is_empty() {
                        out.push(Clip::Notes(c));
                    }
                }
                Clip::Audio(a) => {
                    if a.start_beats >= remaining - 1e-4 {
                        continue;
                    }
                    let len = a.length_beats.min(remaining - a.start_beats);
                    if len <= 0.05 {
                        continue;
                    }
                    let mut c = a.clone();
                    c.start_beats = win_start + offset + a.start_beats;
                    c.length_beats = len;
                    out.push(Clip::Audio(c));
                }
            }
        }
        offset += span;
    }
    out
}

/// Arrange a short sketch into an editable multi-section piece following `shape`.
pub fn arrange_project(project: &mut Project, shape: VormBoog) -> Result<VormReport, String> {
    if project.tracks.is_empty() {
        return Err("Voeg eerst minstens één spoor toe voor Vormgever.".into());
    }

    let mut candidate = project.clone();
    let unit = sketch_unit_beats(&candidate);
    let plan = blueprints(shape);
    let bar = bar_beats(&candidate);

    // Snapshot original track clips & roles. Preserve full source span so long performances
    // never wrap over themselves when tiled across a multi-unit section.
    let originals: Vec<(String, TrackMixRole, Vec<Clip>, f64)> = candidate
        .order
        .iter()
        .filter_map(|name| {
            let t = candidate.tracks.get(name)?;
            let role = classify_track_role(name, t);
            let span = clip_span(t, unit);
            Some((name.clone(), role, t.clips.clone(), span))
        })
        .collect();

    let mut sections = std::collections::BTreeMap::new();
    let mut tide = Vec::with_capacity(plan.len() * 2);
    let mut new_clips: std::collections::BTreeMap<String, Vec<Clip>> = originals
        .iter()
        .map(|(n, _, _, _)| (n.clone(), Vec::new()))
        .collect();

    let mut cursor = 0.0_f64;
    for (idx, sec) in plan.iter().enumerate() {
        let sec_len = unit * sec.units as f64;
        sections.insert(
            sec.key.into(),
            Section {
                start_beats: cursor,
                length_beats: sec_len,
                key: if idx == 0 && !candidate.key.trim().is_empty() {
                    Some(candidate.key.clone())
                } else {
                    None
                },
            },
        );
        tide.push(TidePoint {
            beat: cursor,
            value: sec.tide_start,
            snap: sec.snap_start,
        });
        tide.push(TidePoint {
            beat: (cursor + sec_len - 0.5).max(cursor + 0.5),
            value: sec.tide_end,
            snap: false,
        });

        // Guarantee at least one track plays in every section (important for 1-2 track sketches!).
        let any_role_match = originals
            .iter()
            .any(|(_, role, clips, _)| !clips.is_empty() && sec.roles.contains(role));

        for (name, role, src_clips, pat_len) in &originals {
            if src_clips.is_empty() {
                continue;
            }
            let active = if any_role_match {
                sec.roles.contains(role)
            } else {
                true
            };
            if !active {
                continue;
            }
            // Carve an authentic 2-beat breath pause on Rhythm & Bass right before the climax!
            let effective_len = if sec.breath_drop_end
                && matches!(role, TrackMixRole::Rhythm | TrackMixRole::Bass)
                && sec_len > bar
            {
                (sec_len - 2.0).max(bar * 0.5)
            } else {
                sec_len
            };
            let clips = tile_clips_for_window(src_clips, *pat_len, cursor, effective_len);
            if let Some(bucket) = new_clips.get_mut(name) {
                bucket.extend(clips);
            }
        }

        cursor += sec_len;
    }

    for (name, clips) in new_clips {
        if let Some(track) = candidate.tracks.get_mut(&name)
            && !clips.is_empty()
        {
            track.clips = clips;
        }
    }
    candidate.sections = sections;
    candidate.tide = tide;
    candidate.validate()?;
    *project = candidate;

    let section_names: Vec<String> = plan.iter().map(|s| s.name.into()).collect();
    let total_bars = (cursor / bar).round() as usize;
    let summary_nl = format!(
        "Vormgever ({}): {} secties over {} maten ({}).",
        shape.label_nl(),
        section_names.len(),
        total_bars,
        section_names.join(" · ")
    );
    Ok(VormReport {
        shape,
        total_beats: cursor,
        section_names,
        summary_nl,
    })
}

/// Combined 1-click finish (`Klaar om te delen`): runs `Klankbalans` unmasking + `AI Master`.
#[derive(Clone, Debug)]
pub struct FinishReport {
    pub balance: MixBreathReport,
    pub master: MasterReport,
    pub summary_nl: String,
}

pub fn finish_for_sharing(
    project: &mut Project,
    dir: &Path,
    style: MasterStyle,
) -> Result<FinishReport, String> {
    let mut candidate = project.clone();
    let balance = apply_mix_breath(&mut candidate, dir)?;
    let (mastered, master) = auto_master(&candidate, dir, style)?;
    *project = mastered;
    let summary_nl = format!(
        "Klaar om te delen ({}): {:.1} LUFS · piek {:.1} dBTP · {} sporen in balans.",
        style.label(),
        master.after.loudness_lufs,
        master.after.true_peak_db,
        balance.adjusted_tracks.len(),
    );
    Ok(FinishReport {
        balance,
        master,
        summary_nl,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Engine;
    use crate::measure::Measurements;
    use crate::project::{Device, NoteClip};

    fn four_part_sketch() -> Project {
        let mut p = Project {
            tempo_bpm: 96.0,
            key: "D minor".into(),
            ..Project::default()
        };
        p.tracks.insert(
            "grondtoon".into(),
            Track {
                instrument: Some(Device {
                    kind: "tanpura".into(),
                    ..Device::default()
                }),
                clips: vec![Clip::Notes(NoteClip {
                    start_beats: 0.0,
                    length_beats: 8.0,
                    notes: "0 D3 8.0 0.72".into(),
                    loop_beats: None,
                })],
                gain_db: -15.0,
                ..Track::default()
            },
        );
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
                    notes: "0 D4 1.8 0.75\n2 F4 1.8 0.78\n4 A4 2.0 0.80\n6 G4 1.8 0.72".into(),
                    loop_beats: None,
                })],
                gain_db: -6.0,
                ..Track::default()
            },
        );
        p.tracks.insert(
            "warme_bas".into(),
            Track {
                instrument: Some(Device {
                    kind: "synth".into(),
                    ..Device::default()
                }),
                clips: vec![Clip::Notes(NoteClip {
                    start_beats: 0.0,
                    length_beats: 8.0,
                    notes: "0 D2 3.8 0.82\n4 A1 3.8 0.80".into(),
                    loop_beats: None,
                })],
                gain_db: -8.0,
                ..Track::default()
            },
        );
        p.tracks.insert(
            "slagwerk".into(),
            Track {
                instrument: Some(Device {
                    kind: "kit".into(),
                    ..Device::default()
                }),
                clips: vec![Clip::Notes(NoteClip {
                    start_beats: 0.0,
                    length_beats: 4.0,
                    notes: "0 36 0.25 0.85\n1 42 0.15 0.55\n2 38 0.25 0.78\n3 42 0.15 0.55".into(),
                    loop_beats: None,
                })],
                gain_db: -8.0,
                ..Track::default()
            },
        );
        p.order = p.tracks.keys().cloned().collect();
        p
    }

    #[test]
    fn all_three_vorm_shapes_expand_validly_with_breath_threshold_and_zero_em_dashes() {
        for shape in VormBoog::ALL {
            assert!(!shape.label_nl().contains('\u{2014}'));
            assert!(!shape.help_nl().contains('\u{2014}'));
            let mut p = four_part_sketch();
            let report = arrange_project(&mut p, shape).expect("arrange");
            assert!(!report.summary_nl.contains('\u{2014}'));
            assert!(
                report.total_beats >= 64.0,
                "{shape:?} total {}",
                report.total_beats
            );
            assert!(p.sections.len() >= 4);
            assert!(
                p.tide.iter().any(|t| t.snap),
                "{shape:?} must have a snap Drempel"
            );
            // Verify the arranged piece parses cleanly from TOML and renders finite audio.
            let text = p.to_text().expect("serialize");
            let parsed = Project::parse(&text).expect("roundtrip");
            parsed.validate().expect("valid");
            let mut engine = Engine::prepare(&parsed, Path::new("."), None).expect("engine");
            let m = Measurements::analyze_range(&mut engine, 0, crate::SAMPLE_RATE as u64 * 4);
            assert!(m.peak_dbfs.is_finite() && m.peak_dbfs > -50.0);
        }
    }

    #[test]
    fn solo_track_sketch_stays_audible_in_every_section() {
        let mut p = Project::default();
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
                    notes: "0 D4 1.8 0.75\n2 A4 1.8 0.78".into(),
                    loop_beats: None,
                })],
                ..Track::default()
            },
        );
        p.order = vec!["bamboefluit".into()];
        let report = arrange_project(&mut p, VormBoog::RustigeReis).expect("solo arrange");
        assert!(report.total_beats >= 64.0);
        assert!(p.tracks["bamboefluit"].clips.len() >= 5);
    }

    #[test]
    fn finish_for_sharing_balances_and_masters_under_minus_one_dbtp() {
        let mut p = four_part_sketch();
        let report = finish_for_sharing(&mut p, Path::new("."), MasterStyle::Streaming)
            .expect("finish_for_sharing");
        assert!(!report.summary_nl.contains('\u{2014}'));
        assert!(
            report.master.after.true_peak_db <= -0.9,
            "true peak {}",
            report.master.after.true_peak_db
        );
    }
}
