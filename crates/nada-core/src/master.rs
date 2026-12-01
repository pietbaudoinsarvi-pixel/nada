//! Built-in adaptive AI mastering: measures ITU-R BS.1770 loudness, 4x true peak,
//! crest factor, stereo width, and 4-band spectral balance, then builds a clean,
//! editable, undoable 5-stage mastering chain on `project.master.fx` with closed-loop
//! loudness calibration.

use crate::{
    Assets, Engine, Project, SAMPLE_RATE,
    measure::Measurements,
    project::{Device, Setting},
};
use std::{collections::BTreeMap, path::Path};

const AI_MASTER_PREFIX: &str = "ai_master_";
const AI_MASTER_STAGES: [&str; 5] = [
    "ai_master_eq",
    "ai_master_glue",
    "ai_master_color",
    "ai_master_width",
    "ai_master_limiter",
];
/// Analyze up to 36 seconds directly; on longer arrangements sample both opening and mid-climax windows.
const MAX_ANALYZE_FRAMES: u64 = SAMPLE_RATE as u64 * 36;
const CLIMAX_WINDOW_FRAMES: u64 = SAMPLE_RATE as u64 * 12;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MasterStyle {
    #[default]
    Streaming,
    Club,
    Vinyl,
    Cinema,
}

impl MasterStyle {
    pub const ALL: [Self; 4] = [Self::Streaming, Self::Club, Self::Vinyl, Self::Cinema];

    pub fn parse(text: &str) -> Result<Self, String> {
        match text.trim().to_ascii_lowercase().as_str() {
            "streaming" | "stream" | "balanced" | "auto" => Ok(Self::Streaming),
            "club" | "loud" | "punchy" => Ok(Self::Club),
            "vinyl" | "warm" | "analog" | "tape" => Ok(Self::Vinyl),
            "cinema" | "stillness" | "ambient" | "wide" => Ok(Self::Cinema),
            other => Err(format!(
                "unknown mastering style {other:?} (expected streaming, club, vinyl, or cinema)"
            )),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Streaming => "Online uitgave",
            Self::Club => "Luide clubmix",
            Self::Vinyl => "Warme plaat",
            Self::Cinema => "Film met veel dynamiek",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::Streaming => "−14 LUFS · helder in balans",
            Self::Club => "−9,5 LUFS · krachtige druk",
            Self::Vinyl => "−13,5 LUFS · warme afronding",
            Self::Cinema => "−16,5 LUFS · ruime dynamiek",
        }
    }

    pub fn target_lufs(self) -> f64 {
        match self {
            Self::Streaming => -14.0,
            Self::Club => -9.5,
            Self::Vinyl => -13.5,
            Self::Cinema => -16.5,
        }
    }

    pub fn ceiling_db(self) -> f64 {
        match self {
            Self::Streaming | Self::Club => -1.0,
            Self::Vinyl => -1.2,
            Self::Cinema => -1.5,
        }
    }
}

#[derive(Clone, Debug)]
pub struct MasterReport {
    pub style: MasterStyle,
    pub before: Measurements,
    pub after: Measurements,
    pub notes: Vec<String>,
}

impl MasterReport {
    pub fn summary(&self) -> String {
        format!(
            "Eindmix ({}): {:.1} -> {:.1} LUFS · Piek {:.1} dBTP · Breedte {:.0}% -> {:.0}% · {}",
            self.style.label(),
            self.before.loudness_lufs,
            self.after.loudness_lufs,
            self.after.true_peak_db,
            self.before.width_percent,
            self.after.width_percent,
            self.notes.join(" · "),
        )
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn analyze_project(project: &Project, assets: &Assets) -> Result<Measurements, String> {
    let mut engine = Engine::with_assets(project, assets, None)?;
    let dur = engine.duration();
    if dur <= MAX_ANALYZE_FRAMES {
        return Ok(Measurements::analyze_range(&mut engine, 0, dur));
    }
    let first_end = (MAX_ANALYZE_FRAMES - CLIMAX_WINDOW_FRAMES).min(dur);
    let first = Measurements::analyze_range(&mut engine, 0, first_end);
    let mid_start = ((dur.saturating_sub(CLIMAX_WINDOW_FRAMES)) / 2).max(first_end);
    let mid_end = (mid_start.saturating_add(CLIMAX_WINDOW_FRAMES)).min(dur);
    if mid_end <= mid_start + SAMPLE_RATE as u64 / 2 {
        return Ok(first);
    }
    let mut engine2 = Engine::with_assets(project, assets, None)?;
    engine2.seek_offline(mid_start.saturating_sub(SAMPLE_RATE as u64));
    let second = Measurements::analyze_range(&mut engine2, mid_start, mid_end);
    let loudness_lufs = match (
        first.loudness_lufs.is_finite(),
        second.loudness_lufs.is_finite(),
    ) {
        (true, true) => {
            10.0 * (0.5
                * (10.0_f64.powf(first.loudness_lufs / 10.0)
                    + 10.0_f64.powf(second.loudness_lufs / 10.0)))
            .log10()
        }
        (true, false) => first.loudness_lufs,
        (false, true) => second.loudness_lufs,
        (false, false) => f64::NEG_INFINITY,
    };
    let mut band_power_dbfs = [f64::NEG_INFINITY; 4];
    for (i, band) in band_power_dbfs.iter_mut().enumerate() {
        let a = first.band_power_dbfs[i];
        let b = second.band_power_dbfs[i];
        *band = match (a.is_finite(), b.is_finite()) {
            (true, true) => {
                10.0 * (0.5 * (10.0_f64.powf(a / 10.0) + 10.0_f64.powf(b / 10.0))).log10()
            }
            (true, false) => a,
            (false, true) => b,
            (false, false) => f64::NEG_INFINITY,
        };
    }
    Ok(Measurements {
        loudness_lufs,
        peak_dbfs: first.peak_dbfs.max(second.peak_dbfs),
        true_peak_db: first.true_peak_db.max(second.true_peak_db),
        crest_db: first.crest_db.max(second.crest_db),
        width_percent: 0.5 * (first.width_percent + second.width_percent),
        band_power_dbfs,
    })
}

fn strip_ai_master(project: &mut Project) {
    project.master.fx.retain(|d| {
        !d.name
            .as_deref()
            .is_some_and(|n| AI_MASTER_STAGES.contains(&n))
    });
    project.master.automation.retain(|k, _| {
        let mut parts = k.split('.');
        !matches!(
            (parts.next(), parts.next()),
            (Some("fx"), Some(stage)) if AI_MASTER_STAGES.contains(&stage)
        )
    });
}

fn build_chain(
    before: &Measurements,
    style: MasterStyle,
    makeup_db: f64,
) -> (Vec<Device>, Vec<String>) {
    let num = |v: f64| Setting::Number(round2(v));
    let choice = |v: &str| Setting::Choice(v.into());
    let mut notes = Vec::new();

    // 1. Adaptive Spectral Balance EQ
    let [sub, low_mid, mid, air] = before.band_power_dbfs;
    let (ideal_low_mid_vs_mid, ideal_air_vs_mid, ideal_sub_vs_low_mid, low_cut_hz) = match style {
        MasterStyle::Streaming => (3.5, -3.5, 1.5, 26.0),
        MasterStyle::Club => (2.5, -2.5, 3.0, 30.0),
        MasterStyle::Vinyl => (4.5, -5.5, 1.0, 28.0),
        MasterStyle::Cinema => (3.5, -2.5, 2.0, 24.0),
    };

    let low_mid_db = if low_mid.is_finite() && mid.is_finite() {
        let excess = (low_mid - mid) - ideal_low_mid_vs_mid;
        (-excess * 0.32).clamp(-3.2, 1.8)
    } else {
        0.0
    };
    let high_db = if air.is_finite() && mid.is_finite() {
        let deficit = ideal_air_vs_mid - (air - mid);
        (deficit * 0.28).clamp(-2.0, 3.6)
    } else {
        0.0
    };
    let low_db = if sub.is_finite() && low_mid.is_finite() {
        let deficit = ideal_sub_vs_low_mid - (sub - low_mid);
        (deficit * 0.22).clamp(-2.2, 2.4)
    } else {
        0.0
    };

    let eq = Device {
        name: Some(format!("{AI_MASTER_PREFIX}eq")),
        kind: "eq".into(),
        params: BTreeMap::from([
            ("low_cut_hz".into(), num(low_cut_hz)),
            ("low_shelf_hz".into(), num(110.0)),
            ("low_db".into(), num(low_db)),
            ("mid_hz".into(), num(280.0)),
            ("mid_q".into(), num(0.85)),
            ("mid_db".into(), num(low_mid_db)),
            ("high_shelf_hz".into(), num(7500.0)),
            ("high_db".into(), num(high_db)),
        ]),
        ..Device::default()
    };
    if high_db.abs() >= 0.4 || low_mid_db.abs() >= 0.4 {
        notes.push(format!(
            "Toonbalans laag-midden {:+.1} dB / lucht {:+.1} dB",
            low_mid_db, high_db
        ));
    }

    // 2. Mastering Glue Compressor + Calibrated Loudness Makeup
    let (ratio, attack_ms, release_ms, knee_db, sc_hp_hz, thresh_offset) = match style {
        MasterStyle::Streaming => (2.0, 28.0, 160.0, 8.0, 95.0, 7.0),
        MasterStyle::Club => (2.8, 22.0, 125.0, 6.0, 115.0, 9.5),
        MasterStyle::Vinyl => (2.2, 32.0, 190.0, 10.0, 85.0, 7.5),
        MasterStyle::Cinema => (1.6, 38.0, 240.0, 12.0, 80.0, 5.0),
    };
    let threshold_db = if before.peak_dbfs.is_finite() {
        (before.peak_dbfs - thresh_offset).clamp(-38.0, -4.0)
    } else {
        -18.0
    };
    let glue = Device {
        name: Some(format!("{AI_MASTER_PREFIX}glue")),
        kind: "compressor".into(),
        params: BTreeMap::from([
            ("threshold_db".into(), num(threshold_db)),
            ("ratio".into(), num(ratio)),
            ("attack_ms".into(), num(attack_ms)),
            ("release_ms".into(), num(release_ms)),
            ("knee_db".into(), num(knee_db)),
            ("sc_hp_hz".into(), num(sc_hp_hz)),
            ("makeup_db".into(), num(makeup_db.clamp(-12.0, 24.0))),
            ("mix".into(), num(1.0)),
        ]),
        ..Device::default()
    };

    // 3. Subtle 4x-Oversampled Harmonic Polish
    let (sat_char, drive_db, sat_mix, tone_hz) = match style {
        MasterStyle::Streaming => ("tape", 2.4, 0.20, 19000.0),
        MasterStyle::Club => ("tube", 4.2, 0.28, 18000.0),
        MasterStyle::Vinyl => ("tape", 4.8, 0.36, 13500.0),
        MasterStyle::Cinema => ("tape", 1.4, 0.14, 21000.0),
    };
    let color = Device {
        name: Some(format!("{AI_MASTER_PREFIX}color")),
        kind: "saturation".into(),
        params: BTreeMap::from([
            ("character".into(), choice(sat_char)),
            ("drive_db".into(), num(drive_db)),
            ("mix".into(), num(sat_mix)),
            ("tone_hz".into(), num(tone_hz)),
        ]),
        ..Device::default()
    };

    // 4. Adaptive Stereo Width + Mono-Safe Bass
    let mono_below_hz = match style {
        MasterStyle::Club => 125.0,
        MasterStyle::Streaming | MasterStyle::Vinyl => 115.0,
        MasterStyle::Cinema => 100.0,
    };
    let target_width = if before.width_percent < 8.0 {
        match style {
            MasterStyle::Cinema => 1.38,
            _ => 1.30,
        }
    } else if before.width_percent < 16.0 {
        1.18
    } else if before.width_percent > 45.0 {
        0.88
    } else {
        match style {
            MasterStyle::Cinema => 1.12,
            _ => 1.05,
        }
    };
    let width = Device {
        name: Some(format!("{AI_MASTER_PREFIX}width")),
        kind: "width".into(),
        params: BTreeMap::from([
            ("width".into(), num(target_width)),
            ("mono_below_hz".into(), num(mono_below_hz)),
        ]),
        ..Device::default()
    };
    notes.push(format!(
        "Breedte {:.0}% · bas mono < {:.0} Hz",
        target_width * 100.0,
        mono_below_hz
    ));

    // 5. Lookahead True-Peak Limiter
    let limiter = Device {
        name: Some(format!("{AI_MASTER_PREFIX}limiter")),
        kind: "limiter".into(),
        params: BTreeMap::from([
            ("ceiling_db".into(), num(style.ceiling_db())),
            (
                "release_ms".into(),
                num(match style {
                    MasterStyle::Club => 85.0,
                    MasterStyle::Streaming => 115.0,
                    MasterStyle::Vinyl => 145.0,
                    MasterStyle::Cinema => 170.0,
                }),
            ),
        ]),
        ..Device::default()
    };
    notes.push(format!("Piekplafond {:.1} dBTP", style.ceiling_db()));

    (vec![eq, glue, color, width, limiter], notes)
}

/// Analyze `project` and produce an adaptively mastered copy with a verified Before/After report.
///
/// Any prior `ai_master_*` devices on `project.master.fx` are replaced cleanly so
/// switching mastering styles is idempotent and reversible in a single undo step.
pub fn auto_master(
    project: &Project,
    dir: &Path,
    style: MasterStyle,
) -> Result<(Project, MasterReport), String> {
    let mut base = project.clone();
    strip_ai_master(&mut base);

    let assets = Assets::load(project, dir)?;
    let before = analyze_project(&base, &assets)?;
    if !before.loudness_lufs.is_finite() {
        return Err("Je stuk is nog stil. Voeg eerst noten of geluid toe voor je eindmix.".into());
    }

    let target = style.target_lufs();
    // Initial makeup estimate accounting for gentle glue compression (~1.2 dB).
    let mut makeup_db = (target - before.loudness_lufs + 1.0).clamp(-8.0, 20.0);

    let apply = |makeup: f64| -> Result<(Project, Measurements, Vec<String>), String> {
        let mut candidate = base.clone();
        let (chain, notes) = build_chain(&before, style, makeup);
        candidate.master.fx.extend(chain);
        let after = analyze_project(&candidate, &assets)?;
        Ok((candidate, after, notes))
    };

    let (mut mastered, mut after, mut notes) = apply(makeup_db)?;

    // Closed-loop calibration pass: trim makeup to land closely on target LUFS.
    if after.loudness_lufs.is_finite() {
        let error = target - after.loudness_lufs;
        if error.abs() > 0.6 {
            let trimmed = (makeup_db + error * 0.92).clamp(-10.0, 22.0);
            if (trimmed - makeup_db).abs() > 0.25 {
                makeup_db = trimmed;
                (mastered, after, notes) = apply(makeup_db)?;
            }
        }
    }

    Ok((
        mastered,
        MasterReport {
            style,
            before,
            after,
            notes,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quiet_dark_project() -> Project {
        let text = r#"
tempo_bpm = 80
order = ["pad"]
[tracks.pad]
gain_db = -14
[tracks.pad.instrument]
kind = "chimera"
params = { stereo_spread = 0.25, cutoff_hz = 1600 }
[[tracks.pad.clips]]
kind = "notes"
start_beats = 0
length_beats = 8
notes = """
0 D3 7.5 0.55
0.5 A3 7.0 0.48
2 F4 5.5 0.50
"""
"#;
        Project::parse(text).unwrap()
    }

    #[test]
    fn auto_master_calibrates_loudness_ceiling_and_replaces_idempotently() {
        let project = quiet_dark_project();
        let (mastered, report) =
            auto_master(&project, Path::new("."), MasterStyle::Streaming).unwrap();

        assert!(
            report.before.loudness_lufs < -20.0,
            "raw mix should start quiet: {}",
            report.before.loudness_lufs
        );
        assert!(
            (report.after.loudness_lufs - MasterStyle::Streaming.target_lufs()).abs() < 2.0,
            "mastered loudness {} should approach -14 LUFS",
            report.after.loudness_lufs
        );
        assert!(
            report.after.true_peak_db <= -0.7,
            "true peak {} should respect -1.0 dBTP ceiling",
            report.after.true_peak_db
        );
        assert_eq!(mastered.master.fx.len(), 5);

        // Switching style replaces ai_master_* cleanly instead of stacking 10 devices.
        let (cinema, cinema_report) =
            auto_master(&mastered, Path::new("."), MasterStyle::Cinema).unwrap();
        assert_eq!(cinema.master.fx.len(), 5);
        assert!(cinema_report.after.loudness_lufs < report.after.loudness_lufs);
    }

    #[test]
    fn silent_project_refuses_mastering_cleanly() {
        let err =
            auto_master(&Project::default(), Path::new("."), MasterStyle::Streaming).unwrap_err();
        assert!(err.contains("stil") && !err.contains('\u{2014}'), "{err}");
    }

    #[test]
    fn auto_master_preserves_user_limiter_and_its_automation() {
        let mut project = quiet_dark_project();
        project.master.fx.push(Device {
            name: Some("user_lim".into()),
            kind: "limiter".into(),
            params: BTreeMap::from([("ceiling_db".into(), Setting::Number(-2.5))]),
            ..Device::default()
        });
        project.master.automation.insert(
            "fx.user_lim.ceiling_db".into(),
            vec![(0.0, Setting::Number(-2.5)), (4.0, Setting::Number(-2.0))],
        );
        let (mastered, _) = auto_master(&project, Path::new("."), MasterStyle::Streaming).unwrap();
        let round_trip = Project::parse(&mastered.to_text().unwrap())
            .expect("mastered project with user limiter + automation must validate");
        assert!(
            round_trip
                .master
                .fx
                .iter()
                .any(|d| d.name.as_deref() == Some("user_lim") && d.kind == "limiter"),
            "user limiter must remain intact"
        );
        assert!(
            round_trip
                .master
                .automation
                .contains_key("fx.user_lim.ceiling_db")
        );
        assert_eq!(round_trip.master.fx.len(), 6);

        // A user-authored limiter named `ai_master_custom` (matching prefix `ai_master_` but not
        // one of the 5 managed AI Master stage names) and its automation MUST also survive!
        let mut custom_proj = project.clone();
        custom_proj.master.fx.push(Device {
            name: Some("ai_master_custom".into()),
            kind: "limiter".into(),
            params: BTreeMap::from([("ceiling_db".into(), Setting::Number(-1.8))]),
            ..Device::default()
        });
        custom_proj.master.automation.insert(
            "fx.ai_master_custom.ceiling_db".into(),
            vec![(0.0, Setting::Number(-1.8)), (4.0, Setting::Number(-1.2))],
        );
        let (mastered_custom, _) =
            auto_master(&custom_proj, Path::new("."), MasterStyle::Vinyl).unwrap();
        let rt_custom = Project::parse(&mastered_custom.to_text().unwrap()).unwrap();
        assert!(
            rt_custom
                .master
                .fx
                .iter()
                .any(|d| d.name.as_deref() == Some("ai_master_custom") && d.kind == "limiter"),
            "user limiter `ai_master_custom` must not be stripped by prefix"
        );
        assert!(
            rt_custom
                .master
                .automation
                .contains_key("fx.ai_master_custom.ceiling_db")
        );
        assert_eq!(rt_custom.master.fx.len(), 7);
    }
}
