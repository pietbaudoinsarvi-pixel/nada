//! Psychoacoustic mix breathing & unmasking (`Klankbalans`).
//!
//! Measures per-track ITU-R BS.1770 loudness, 4x true peak, and 4-band spectral
//! balance (`<120 Hz`, `120-500 Hz`, `500-2000 Hz`, `>2000 Hz`), then applies
//! clean, reversible, idempotent unmasking (`mix_breath_eq`), gentle stereo
//! separation for centered companion beds, lead breathing space, and safe
//! headroom (`<= -2.0 dBTP`) without touching a single note.

use crate::{
    Assets, Engine, Project, SAMPLE_RATE,
    measure::Measurements,
    project::{Device, Setting, Track},
};
use std::path::Path;

const MIX_BREATH_EQ: &str = "mix_breath_eq";
const MIX_BREATH_TRIM: &str = "mix_breath_trim";
/// Analyze up to 4 seconds per track starting from its first audible clip (10+ BS.1770 blocks).
const MAX_TRACK_FRAMES: u64 = SAMPLE_RATE as u64 * 4;
/// Analyze up to 12 seconds directly, or two representative 6s windows (opening + climax) on longer pieces.
const MAX_MIX_WINDOW_FRAMES: u64 = SAMPLE_RATE as u64 * 6;
const FULL_MIX_THRESHOLD_FRAMES: u64 = SAMPLE_RATE as u64 * 12;

fn sporen_label(n: usize) -> String {
    if n == 1 {
        "1 spoor".into()
    } else {
        format!("{n} sporen")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackMixRole {
    Lead,
    Bass,
    Foundation,
    Rhythm,
    Harmony,
}

#[derive(Clone, Debug)]
pub struct TrackBreathAnalysis {
    pub name: String,
    pub role: TrackMixRole,
    pub measurements: Measurements,
    /// Fraction of total band energy in `120..500 Hz` (`0.0..=1.0`).
    pub low_mid_share: f64,
    /// Fraction of total band energy above `2000 Hz` (`0.0..=1.0`).
    pub high_share: f64,
}

#[derive(Clone, Debug)]
pub struct MixBreathReport {
    pub before: Measurements,
    pub after: Measurements,
    pub tracks: Vec<TrackBreathAnalysis>,
    pub adjusted_tracks: Vec<String>,
    /// Zero-jargon Dutch explanations (zero em-dashes) for PROEF / CLI / Agent Nada.
    pub notes_nl: Vec<String>,
}

impl MixBreathReport {
    pub fn band_deltas_db(&self) -> Option<[f64; 4]> {
        let deltas =
            std::array::from_fn(|i| self.after.band_power_dbfs[i] - self.before.band_power_dbfs[i]);
        deltas.iter().all(|v| v.is_finite()).then_some(deltas)
    }

    pub fn summary_nl(&self) -> String {
        if self.notes_nl.is_empty() {
            return format!(
                "Klankbalans: mix ademt al schoon (piek {:.1} dBTP).",
                self.after.true_peak_db
            );
        }
        format!(
            "Klankbalans ({}): {} (piek {:.1} -> {:.1} dBTP)",
            sporen_label(self.adjusted_tracks.len()),
            self.notes_nl.join(" "),
            self.before.true_peak_db,
            self.after.true_peak_db,
        )
    }
}

pub fn classify_track_role(name: &str, track: &Track) -> TrackMixRole {
    let lower = name.to_ascii_lowercase();
    let kind = track
        .instrument
        .as_ref()
        .map(|d| d.kind.as_str())
        .unwrap_or("audio");

    if kind == "tanpura"
        || lower.contains("grondtoon")
        || lower.contains("tanpura")
        || lower.contains("drone")
    {
        return TrackMixRole::Foundation;
    }
    if kind == "kit"
        || kind == "drums"
        || kind == "kala"
        || lower.contains("drum")
        || lower.contains("slagwerk")
        || lower.contains("ritme")
        || lower.contains("perc")
        || lower.contains("kick")
    {
        return TrackMixRole::Rhythm;
    }
    if lower.contains("bas") || lower.contains("sub") || lower.contains("stick") {
        return TrackMixRole::Bass;
    }
    if kind == "bansuri"
        || lower.contains("stem")
        || lower.contains("zang")
        || lower.contains("vocal")
        || lower.contains("melod")
        || lower.contains("fluit")
        || lower.contains("duet")
        || lower.contains("lead")
        || lower.contains("vloedlijn")
    {
        return TrackMixRole::Lead;
    }
    TrackMixRole::Harmony
}

fn band_shares(m: &Measurements) -> [f64; 4] {
    let lin = m.band_power_dbfs.map(|db| {
        if db.is_finite() {
            10.0_f64.powf(db / 10.0)
        } else {
            0.0
        }
    });
    let total: f64 = lin.iter().sum();
    if total <= 1e-18 {
        [0.0; 4]
    } else {
        lin.map(|x| x / total)
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn first_clip_frame(project: &Project, track: &Track) -> u64 {
    let first_beat = track
        .clips
        .iter()
        .map(|c| match c {
            crate::project::Clip::Notes(n) => n.start_beats,
            crate::project::Clip::Audio(a) => a.start_beats,
        })
        .fold(f64::INFINITY, f64::min);
    if !first_beat.is_finite() || first_beat <= 0.0 {
        return 0;
    }
    let bpm = if project.tempo_bpm.is_finite() && project.tempo_bpm > 1.0 {
        project.tempo_bpm
    } else {
        120.0
    };
    ((first_beat * 60.0 / bpm) * f64::from(SAMPLE_RATE))
        .round()
        .max(0.0) as u64
}

fn merge_measurements(a: Measurements, b: Measurements) -> Measurements {
    let loudness_lufs = match (a.loudness_lufs.is_finite(), b.loudness_lufs.is_finite()) {
        (true, true) => {
            let ea = 10.0_f64.powf(a.loudness_lufs / 10.0);
            let eb = 10.0_f64.powf(b.loudness_lufs / 10.0);
            10.0 * (0.5 * (ea + eb)).log10()
        }
        (true, false) => a.loudness_lufs,
        (false, true) => b.loudness_lufs,
        (false, false) => f64::NEG_INFINITY,
    };
    let peak_dbfs = a.peak_dbfs.max(b.peak_dbfs);
    let true_peak_db = a.true_peak_db.max(b.true_peak_db);
    let mut band_power_dbfs = [f64::NEG_INFINITY; 4];
    for (i, band) in band_power_dbfs.iter_mut().enumerate() {
        let ba = a.band_power_dbfs[i];
        let bb = b.band_power_dbfs[i];
        *band = match (ba.is_finite(), bb.is_finite()) {
            (true, true) => {
                10.0 * (0.5 * (10.0_f64.powf(ba / 10.0) + 10.0_f64.powf(bb / 10.0))).log10()
            }
            (true, false) => ba,
            (false, true) => bb,
            (false, false) => f64::NEG_INFINITY,
        };
    }
    Measurements {
        loudness_lufs,
        peak_dbfs,
        true_peak_db,
        crest_db: a.crest_db.max(b.crest_db),
        width_percent: 0.5 * (a.width_percent + b.width_percent),
        band_power_dbfs,
    }
}

fn measure_mix(
    project: &Project,
    assets: &Assets,
    max_frames: u64,
) -> Result<Measurements, String> {
    let mut engine = Engine::with_assets(project, assets, None)?;
    let dur = engine.duration();
    if dur <= max_frames {
        return Ok(Measurements::analyze_range(&mut engine, 0, dur));
    }
    let w = MAX_MIX_WINDOW_FRAMES.min(dur);
    let first = Measurements::analyze_range(&mut engine, 0, w);
    let mid_start = ((dur.saturating_sub(w)) / 2).max(w);
    let mid_end = (mid_start.saturating_add(w)).min(dur);
    if mid_end > mid_start + SAMPLE_RATE as u64 / 2 {
        let mut engine2 = Engine::with_assets(project, assets, None)?;
        engine2.seek_offline(mid_start.saturating_sub(SAMPLE_RATE as u64));
        let second = Measurements::analyze_range(&mut engine2, mid_start, mid_end);
        Ok(merge_measurements(first, second))
    } else {
        Ok(first)
    }
}

fn measure_single_track(
    project: &Project,
    assets: &Assets,
    track_name: &str,
) -> Result<Measurements, String> {
    let mut solo_proj = project.clone();
    let start_frame = solo_proj
        .tracks
        .get(track_name)
        .map(|t| first_clip_frame(&solo_proj, t))
        .unwrap_or(0);
    for (name, track) in &mut solo_proj.tracks {
        track.solo = name == track_name;
        if name == track_name {
            track.mute = false;
        }
    }
    let mut engine = Engine::with_assets(&solo_proj, assets, None)?;
    let dur = engine.duration();
    let start = start_frame.min(dur);
    let end = (start.saturating_add(MAX_TRACK_FRAMES)).min(dur);
    engine.seek_offline(start.saturating_sub(SAMPLE_RATE as u64));
    Ok(Measurements::analyze_range(&mut engine, start, end))
}

fn strip_mix_breath(project: &mut Project) {
    for track in project.tracks.values_mut() {
        track.fx.retain(|d| {
            !matches!(
                d.name.as_deref(),
                Some(MIX_BREATH_EQ) | Some(MIX_BREATH_TRIM)
            )
        });
        track.automation.retain(|k, _| {
            let mut parts = k.split('.');
            !matches!(
                (parts.next(), parts.next()),
                (Some("fx"), Some(MIX_BREATH_EQ) | Some(MIX_BREATH_TRIM))
            )
        });
    }
}

fn set_managed_trim(track: &mut Track, trim_db: f64) {
    let clamped = round2(trim_db.clamp(-24.0, 0.0));
    if clamped >= -0.05 {
        return;
    }
    if let Some(existing) = track
        .fx
        .iter_mut()
        .find(|d| d.name.as_deref() == Some(MIX_BREATH_TRIM))
    {
        let prev = match existing.params.get("makeup_db") {
            Some(Setting::Number(v)) => *v,
            _ => 0.0,
        };
        existing.params.insert(
            "makeup_db".into(),
            Setting::Number(round2((prev + clamped).clamp(-24.0, 0.0))),
        );
        return;
    }
    // Transparent zero-latency managed trim via compressor at ratio 1.0 so user faders stay untouched.
    let mut trim = Device {
        kind: "compressor".into(),
        name: Some(MIX_BREATH_TRIM.into()),
        ..Device::default()
    };
    trim.params
        .insert("threshold_db".into(), Setting::Number(0.0));
    trim.params.insert("ratio".into(), Setting::Number(1.0));
    trim.params
        .insert("makeup_db".into(), Setting::Number(clamped));
    trim.params.insert("mix".into(), Setting::Number(1.0));
    track.fx.push(trim);
}

/// Analyze and gently balance an entire `Project` in-place so every voice breathes.
///
/// Idempotent & atomic: recomputes managed `mix_breath_eq` and `mix_breath_trim` stages
/// from the musician's authored baseline on a candidate copy, never alters notes or user faders,
/// and validates before publishing.
pub fn apply_mix_breath(project: &mut Project, dir: &Path) -> Result<MixBreathReport, String> {
    let assets = Assets::load(project, dir)?;
    let mut candidate = project.clone();
    strip_mix_breath(&mut candidate);
    let before = measure_mix(&candidate, &assets, FULL_MIX_THRESHOLD_FRAMES)?;

    let audible_names: Vec<String> = candidate
        .tracks
        .iter()
        .filter(|(_, t)| !t.mute && (!t.clips.is_empty() || t.instrument.is_some()))
        .map(|(n, _)| n.clone())
        .collect();

    let mut analyses = Vec::with_capacity(audible_names.len());
    for name in &audible_names {
        let role = classify_track_role(name, &candidate.tracks[name]);
        let m = measure_single_track(&candidate, &assets, name)?;
        if m.peak_dbfs.is_finite() && m.peak_dbfs > -70.0 {
            let shares = band_shares(&m);
            analyses.push(TrackBreathAnalysis {
                name: name.clone(),
                role,
                measurements: m,
                low_mid_share: shares[1],
                high_share: shares[3],
            });
        }
    }

    let has_bass_or_lead = analyses
        .iter()
        .any(|a| matches!(a.role, TrackMixRole::Bass | TrackMixRole::Lead));
    let lead_lufs = analyses
        .iter()
        .filter(|a| a.role == TrackMixRole::Lead && a.measurements.loudness_lufs.is_finite())
        .map(|a| a.measurements.loudness_lufs)
        .fold(f64::NEG_INFINITY, f64::max);

    let mut adjusted = Vec::new();
    let mut notes_nl = Vec::new();
    let mut carved_low_mid = 0usize;
    let mut softened_highs = 0usize;
    let mut tucked_beds = 0usize;

    // 1. Carve low-mid mud & soften harsh upper-mid glare where needed.
    for info in &analyses {
        let mut needs_eq = false;
        let mut eq = Device {
            kind: "eq".into(),
            name: Some(MIX_BREATH_EQ.into()),
            ..Device::default()
        };

        if has_bass_or_lead
            && matches!(info.role, TrackMixRole::Harmony | TrackMixRole::Foundation)
            && info.low_mid_share > 0.30
        {
            needs_eq = true;
            carved_low_mid += 1;
            let excess = ((info.low_mid_share - 0.30) / 0.35).clamp(0.0, 1.0);
            let cut_db = round2(-(2.0 + 1.8 * excess));
            if info.role == TrackMixRole::Harmony {
                eq.params
                    .insert("low_cut_hz".into(), Setting::Number(115.0));
                eq.params.insert("mid_hz".into(), Setting::Number(275.0));
            } else {
                // Keep Foundation (tanpura/grondtoon) sub-grounding intact; only clear upper warmth.
                eq.params.insert("mid_hz".into(), Setting::Number(315.0));
            }
            eq.params.insert("mid_db".into(), Setting::Number(cut_db));
            eq.params.insert("mid_q".into(), Setting::Number(1.15));
        }

        if matches!(info.role, TrackMixRole::Harmony | TrackMixRole::Rhythm)
            && info.high_share > 0.42
        {
            needs_eq = true;
            softened_highs += 1;
            let excess = ((info.high_share - 0.42) / 0.35).clamp(0.0, 1.0);
            eq.params.insert("bell2_hz".into(), Setting::Number(3600.0));
            eq.params.insert(
                "bell2_db".into(),
                Setting::Number(round2(-(1.6 + 1.4 * excess))),
            );
            eq.params.insert("bell2_q".into(), Setting::Number(1.3));
        }

        if needs_eq && let Some(track) = candidate.tracks.get_mut(&info.name) {
            track.fx.push(eq);
            if !adjusted.contains(&info.name) {
                adjusted.push(info.name.clone());
            }
        }

        // 2. Give Lead breathing space via non-compounding managed trim stage.
        if lead_lufs.is_finite()
            && matches!(info.role, TrackMixRole::Harmony | TrackMixRole::Foundation)
            && info.measurements.loudness_lufs.is_finite()
            && info.measurements.loudness_lufs > lead_lufs - 1.5
        {
            let diff = (info.measurements.loudness_lufs - (lead_lufs - 3.5)).clamp(1.2, 3.8);
            if let Some(track) = candidate.tracks.get_mut(&info.name) {
                set_managed_trim(track, -diff);
                tucked_beds += 1;
                if !adjusted.contains(&info.name) {
                    adjusted.push(info.name.clone());
                }
            }
        }
    }

    // 3. Gentle complementary stereo breathing for 2+ centered Harmony companions.
    let centered_harmonies: Vec<String> = analyses
        .iter()
        .filter(|a| a.role == TrackMixRole::Harmony)
        .filter(|a| candidate.tracks[&a.name].pan.abs() < 0.04)
        .map(|a| a.name.clone())
        .collect();
    if centered_harmonies.len() >= 2 {
        let pans = [-0.24, 0.24, -0.34, 0.34, -0.18, 0.18];
        for (i, name) in centered_harmonies.iter().enumerate() {
            if let Some(track) = candidate.tracks.get_mut(name) {
                track.pan = pans[i % pans.len()];
                if !adjusted.contains(name) {
                    adjusted.push(name.clone());
                }
            }
        }
        notes_nl.push(format!(
            "{} begeleidingssporen licht links en rechts gezet zodat het midden vrij blijft.",
            centered_harmonies.len()
        ));
    }

    if carved_low_mid > 0 {
        notes_nl.push(format!(
            "Ruimte gemaakt in het warme laag op {} voor meer lucht.",
            sporen_label(carved_low_mid)
        ));
    }
    if softened_highs > 0 {
        notes_nl.push(format!(
            "Scherpe rand rond 3,6 kHz verzacht op {}.",
            sporen_label(softened_highs)
        ));
    }
    if tucked_beds > 0 {
        notes_nl.push(format!(
            "Begeleiding op {} iets teruggelegd zodat de hoofdpartij draagt.",
            sporen_label(tucked_beds)
        ));
    }

    // 4. Headroom safety check: keep summed true peak cleanly <= -2.0 dBTP via managed trim.
    let mut after = measure_mix(&candidate, &assets, FULL_MIX_THRESHOLD_FRAMES)?;
    if after.true_peak_db.is_finite() && after.true_peak_db > -2.0 {
        let trim = round2((after.true_peak_db + 2.5).clamp(0.5, 18.0));
        for info in &analyses {
            if let Some(track) = candidate.tracks.get_mut(&info.name) {
                set_managed_trim(track, -trim);
                if !adjusted.contains(&info.name) {
                    adjusted.push(info.name.clone());
                }
            }
        }
        after = measure_mix(&candidate, &assets, FULL_MIX_THRESHOLD_FRAMES)?;
        notes_nl.push(format!(
            "Alle sporen gelijkmatig {trim:.1} dB teruggenomen voor veilige ruimte zonder clippen."
        ));
    }

    candidate.validate()?;
    *project = candidate;
    Ok(MixBreathReport {
        before,
        after,
        tracks: analyses,
        adjusted_tracks: adjusted,
        notes_nl,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nada_yoga::apply_sadhana_arc;
    use crate::project::{Clip, NoteClip};
    use crate::songkits::{InfluenceLayers, SongKitId, blend_songkits};

    fn dense_test_project() -> Project {
        let mut p = Project {
            tempo_bpm: 92.0,
            key: "D minor".into(),
            ..Project::default()
        };
        // Quiet bansuri lead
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
                    notes: "0 D4 1.8 0.72\n2 F4 1.8 0.74\n4 A4 2.0 0.78\n6 G4 1.8 0.70".into(),
                    loop_beats: None,
                })],
                gain_db: -11.0,
                ..Track::default()
            },
        );
        // Loud warm chord bed 1 centered
        p.tracks.insert(
            "koor_laag".into(),
            Track {
                instrument: Some(Device {
                    kind: "synth".into(),
                    ..Device::default()
                }),
                clips: vec![Clip::Notes(NoteClip {
                    start_beats: 0.0,
                    length_beats: 8.0,
                    notes: "0 D3 7.5 0.88\n0 A3 7.5 0.84".into(),
                    loop_beats: None,
                })],
                gain_db: -2.0,
                ..Track::default()
            },
        );
        // Second centered harmony bed
        p.tracks.insert(
            "snaar_bed".into(),
            Track {
                instrument: Some(Device {
                    kind: "guitar".into(),
                    ..Device::default()
                }),
                clips: vec![Clip::Notes(NoteClip {
                    start_beats: 0.0,
                    length_beats: 8.0,
                    notes: "0 D3 3.5 0.85\n4 C3 3.5 0.82".into(),
                    loop_beats: None,
                })],
                gain_db: -3.0,
                ..Track::default()
            },
        );
        // Deep bass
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
                    notes: "0 D2 3.8 0.90\n4 A1 3.8 0.88".into(),
                    loop_beats: None,
                })],
                gain_db: -4.0,
                ..Track::default()
            },
        );
        p.order = p.tracks.keys().cloned().collect();
        p
    }

    #[test]
    fn mix_breath_clears_low_mid_spreads_beds_and_keeps_safe_headroom() {
        let mut p = dense_test_project();
        let report = apply_mix_breath(&mut p, Path::new(".")).expect("mix breath");
        assert_eq!(
            report.band_deltas_db(),
            Some(std::array::from_fn(
                |i| report.after.band_power_dbfs[i] - report.before.band_power_dbfs[i]
            ))
        );
        let mut invalid = report.clone();
        invalid.after.band_power_dbfs[2] = f64::NEG_INFINITY;
        assert!(invalid.band_deltas_db().is_none());
        eprintln!("DENSE MIX: {}", report.summary_nl());
        assert!(!report.adjusted_tracks.is_empty());
        assert!(
            report.after.true_peak_db <= -1.9,
            "after peak {}",
            report.after.true_peak_db
        );
        assert!(p.tracks["koor_laag"].pan.abs() > 0.15);
        assert!(p.tracks["snaar_bed"].pan.abs() > 0.15);
        assert_eq!(p.tracks["warme_bas"].pan, 0.0);
        for note in &report.notes_nl {
            assert!(!note.contains('\u{2014}'));
        }
        // Idempotency: re-running keeps at most one mix_breath_eq per track.
        let _second = apply_mix_breath(&mut p, Path::new(".")).expect("idempotent");
        for track in p.tracks.values() {
            let eq_count = track
                .fx
                .iter()
                .filter(|d| d.name.as_deref() == Some(MIX_BREATH_EQ))
                .count();
            assert!(eq_count <= 1);
        }
    }

    #[test]
    fn audio_dogfood_sadhana_arc_and_discipline_measure_cleanly() {
        // 1. SadhanaArc dogfood
        let mut yoga = dense_test_project();
        let _ = apply_sadhana_arc(&mut yoga, 0.15, 0.85);
        let assets = Assets::load(&yoga, Path::new(".")).unwrap();
        let m_yoga = measure_mix(&yoga, &assets, SAMPLE_RATE as u64 * 12).expect("yoga");
        eprintln!(
            "SADHANA ARC: LUFS={:.1} TP={:.1} dBTP width={:.0}% bands={:?}",
            m_yoga.loudness_lufs, m_yoga.true_peak_db, m_yoga.width_percent, m_yoga.band_power_dbfs
        );
        assert!(m_yoga.peak_dbfs.is_finite() && m_yoga.peak_dbfs > -40.0);
        assert!(
            m_yoga.true_peak_db <= 1.0,
            "yoga true peak {}",
            m_yoga.true_peak_db
        );

        // 2. King Crimson Discipline Ziel #16 dogfood
        let mut kc = Project {
            tempo_bpm: 112.0,
            key: "E minor".into(),
            ..Project::default()
        };
        let layers = InfluenceLayers {
            key_tempo: true,
            rhythm: true,
            harmony: true,
            lead_neural: true,
            vocal_dna: true,
            hooks_fx: true,
        };
        let summary = blend_songkits(
            &mut kc,
            &[(SongKitId::KingCrimsonDiscipline, layers)],
            false,
        );
        assert!(!summary.tracks_added.is_empty());
        let report = apply_mix_breath(&mut kc, Path::new(".")).expect("kc balance");
        eprintln!("DISCIPLINE: {}", report.summary_nl());
        assert!(report.after.peak_dbfs.is_finite() && report.after.peak_dbfs > -36.0);
        assert!(
            report.after.true_peak_db <= -1.8,
            "balanced discipline true peak {}",
            report.after.true_peak_db
        );
    }
}
