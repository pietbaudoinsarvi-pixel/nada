//! Sympathetic room ecology (`Kamerband`: "Samen in één ruimte").
//!
//! Places all parts into one shared acoustic space with role-aware send depth
//! (keeping bass tight and dry, rhythm crisp, melody warm, and harmony/grondtoon
//! wide) plus gentle lead-triggered sidechain breathing (`kamerband_adem`) so
//! background beds and room tails yield softly when the main voice speaks and
//! bloom into the silence during breath pauses.

use crate::{
    Project,
    mix_breath::{TrackMixRole, classify_track_role},
    project::{Bus, Device, Setting},
};

pub const KAMERBAND_RETURN: &str = "kamerband";
pub const DEFAULT_AMOUNT: f64 = 0.72;
const KAMERBAND_BREATH_COMP: &str = "kamerband_adem";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RoomFeel {
    #[default]
    HoutenKamer,
    OpenKapel,
    Nachtmist,
    Gramageya,
    Aranyageya,
}

impl RoomFeel {
    pub const ALL: [Self; 5] = [
        Self::HoutenKamer,
        Self::OpenKapel,
        Self::Nachtmist,
        Self::Gramageya,
        Self::Aranyageya,
    ];

    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug.trim().to_ascii_lowercase().as_str() {
            "hout" | "houtenkamer" | "warme_houtkamer" | "kamer" => Some(Self::HoutenKamer),
            "zaal" | "kapel" | "open_kapel" | "hall" => Some(Self::OpenKapel),
            "mist" | "nachtmist" | "nacht" | "dub" => Some(Self::Nachtmist),
            "gramageya" => Some(Self::Gramageya),
            "aranyageya" => Some(Self::Aranyageya),
            _ => None,
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::HoutenKamer => "hout",
            Self::OpenKapel => "zaal",
            Self::Nachtmist => "mist",
            Self::Gramageya => "gramageya",
            Self::Aranyageya => "aranyageya",
        }
    }

    pub fn label_nl(self) -> &'static str {
        match self {
            Self::HoutenKamer => "Warme houtkamer",
            Self::OpenKapel => "Open kapel",
            Self::Nachtmist => "Nachtmist",
            Self::Gramageya => "Dichtbij in huis",
            Self::Aranyageya => "Open bosruimte",
        }
    }

    pub fn help_nl(self) -> &'static str {
        match self {
            Self::HoutenKamer => {
                "Dichtbij en warm hout. Alle partijen staan in dezelfde kleine ruimte."
            }
            Self::OpenKapel => "Brede, heldere ademruimte die zacht opbloeit in elke pauze.",
            Self::Nachtmist => "Diepe ruimte met zachte nabeelden terwijl de vloer droog blijft.",
            Self::Gramageya => {
                "Hoor de aanzet van elke lettergreep vlakbij, in een kleine droge kamer."
            }
            Self::Aranyageya => {
                "Een verre weerklank tussen de bomen komt tevoorschijn zodra de stem ademhaalt."
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct KamerbandReport {
    pub feel: RoomFeel,
    pub connected_tracks: Vec<String>,
    pub breathing_tracks: Vec<String>,
    pub lead_track: Option<String>,
    pub summary_nl: String,
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn build_room_bus(feel: RoomFeel, lead_track: Option<&str>) -> Bus {
    let mut reverb = Device {
        kind: "reverb".into(),
        name: Some("kamerband_reverb".into()),
        ..Device::default()
    };
    reverb.params.insert("mix".into(), Setting::Number(1.0));
    let mut fx = Vec::new();
    match feel {
        RoomFeel::HoutenKamer => {
            reverb.params.insert("size".into(), Setting::Number(0.44));
            reverb
                .params
                .insert("decay_s".into(), Setting::Number(1.35));
            reverb
                .params
                .insert("damping".into(), Setting::Number(0.58));
            reverb
                .params
                .insert("pre_delay_ms".into(), Setting::Number(14.0));
            reverb
                .params
                .insert("low_cut_hz".into(), Setting::Number(170.0));
            reverb
                .params
                .insert("high_cut_hz".into(), Setting::Number(6800.0));
            reverb.params.insert("width".into(), Setting::Number(1.10));
            fx.push(reverb);
        }
        RoomFeel::OpenKapel => {
            reverb.params.insert("size".into(), Setting::Number(0.78));
            reverb
                .params
                .insert("decay_s".into(), Setting::Number(3.40));
            reverb
                .params
                .insert("damping".into(), Setting::Number(0.38));
            reverb
                .params
                .insert("pre_delay_ms".into(), Setting::Number(28.0));
            reverb
                .params
                .insert("low_cut_hz".into(), Setting::Number(190.0));
            reverb
                .params
                .insert("high_cut_hz".into(), Setting::Number(9200.0));
            reverb.params.insert("width".into(), Setting::Number(1.35));
            reverb
                .params
                .insert("shimmer".into(), Setting::Number(0.06));
            fx.push(reverb);
        }
        RoomFeel::Gramageya | RoomFeel::Aranyageya => {
            let outside = feel == RoomFeel::Aranyageya;
            for (key, value) in [
                ("size", if outside { 0.88 } else { 0.24 }),
                ("decay_s", if outside { 5.2 } else { 0.58 }),
                ("damping", if outside { 0.68 } else { 0.74 }),
                ("pre_delay_ms", if outside { 52.0 } else { 5.0 }),
                ("low_cut_hz", if outside { 230.0 } else { 160.0 }),
                ("high_cut_hz", if outside { 5400.0 } else { 7300.0 }),
                ("width", if outside { 1.48 } else { 0.76 }),
                ("shimmer", 0.0),
                ("mod_depth", 0.0),
            ] {
                reverb.params.insert(key.into(), Setting::Number(value));
            }
            fx.push(reverb);
            if outside {
                fx.push(memory_veil(1340.0, 0.56, 0.32, 0.13));
            }
        }
        RoomFeel::Nachtmist => {
            reverb.params.insert("size".into(), Setting::Number(0.84));
            reverb
                .params
                .insert("decay_s".into(), Setting::Number(4.20));
            reverb
                .params
                .insert("damping".into(), Setting::Number(0.54));
            reverb
                .params
                .insert("pre_delay_ms".into(), Setting::Number(36.0));
            reverb
                .params
                .insert("low_cut_hz".into(), Setting::Number(210.0));
            reverb
                .params
                .insert("high_cut_hz".into(), Setting::Number(5600.0));
            reverb.params.insert("width".into(), Setting::Number(1.45));
            fx.push(reverb);

            fx.push(memory_veil(920.0, 0.38, 0.72, 0.28));
        }
    }

    // Let the shared room bloom softly during lead breath pauses and tuck while lead speaks.
    if let Some(lead) = lead_track {
        let (threshold, ratio, attack, release) = match feel {
            RoomFeel::Gramageya => (-19.0, 1.8, 8.0, 90.0),
            RoomFeel::Aranyageya => (-29.0, 4.2, 12.0, 360.0),
            _ => (-22.0, 2.6, 18.0, 280.0),
        };
        fx.push(breath_comp(lead, threshold, ratio, attack, release));
    }

    Bus {
        gain_db: -3.5,
        fx,
        ..Bus::default()
    }
}

fn memory_veil(span_ms: f64, forgetting: f64, vividness: f64, mix: f64) -> Device {
    let mut memory = Device {
        kind: "memory".into(),
        name: Some("kamerband_nabeeld".into()),
        ..Device::default()
    };
    for (key, value) in [
        ("span_ms", span_ms),
        ("forgetting", forgetting),
        ("vividness", vividness),
        ("mix", mix),
    ] {
        memory.params.insert(key.into(), Setting::Number(value));
    }
    memory
}

fn breath_comp(
    lead_track: &str,
    threshold_db: f64,
    ratio: f64,
    attack_ms: f64,
    release_ms: f64,
) -> Device {
    let mut comp = Device {
        kind: "compressor".into(),
        name: Some(KAMERBAND_BREATH_COMP.into()),
        sidechain: Some(lead_track.into()),
        ..Device::default()
    };
    comp.params
        .insert("threshold_db".into(), Setting::Number(threshold_db));
    comp.params.insert("ratio".into(), Setting::Number(ratio));
    comp.params
        .insert("attack_ms".into(), Setting::Number(attack_ms));
    comp.params
        .insert("release_ms".into(), Setting::Number(release_ms));
    comp
}

/// Place all active tracks into one living acoustic space with sympathetic lead breathing.
///
/// Idempotent: refreshes `returns.kamerband` and replaces any prior `kamerband_adem` stage
/// without touching user-created returns, notes, or instruments.
pub fn apply_kamerband(
    project: &mut Project,
    feel: RoomFeel,
    amount: f64,
) -> Result<KamerbandReport, String> {
    if project.tracks.is_empty() {
        return Err("Voeg eerst minstens één spoor toe voor Kamerband.".into());
    }
    let amt = if amount.is_finite() {
        amount.clamp(0.15, 1.0)
    } else {
        0.7
    };
    let distance_db = match feel {
        RoomFeel::Gramageya => -4.5,
        RoomFeel::Aranyageya => 2.0,
        _ => 0.0,
    };
    let amt_offset_db = round2((amt - 0.7) * 9.0 + distance_db);
    let mut candidate = project.clone();

    // Strip prior kamerband_adem stages and orphaned automation lanes on candidate.
    for track in candidate.tracks.values_mut() {
        track
            .fx
            .retain(|d| d.name.as_deref() != Some(KAMERBAND_BREATH_COMP));
        track.automation.retain(|k, _| {
            let mut parts = k.split('.');
            !matches!(
                (parts.next(), parts.next()),
                (Some("fx"), Some(KAMERBAND_BREATH_COMP))
            )
        });
    }

    let roles: Vec<(String, TrackMixRole)> = candidate
        .order
        .iter()
        .filter_map(|name| {
            let t = candidate.tracks.get(name)?;
            if t.mute {
                return None;
            }
            Some((name.clone(), classify_track_role(name, t)))
        })
        .collect();

    let lead_track = roles
        .iter()
        .find(|(_, r)| *r == TrackMixRole::Lead)
        .or_else(|| {
            if matches!(feel, RoomFeel::Gramageya | RoomFeel::Aranyageya) {
                roles
                    .iter()
                    .find(|(_, role)| *role == TrackMixRole::Harmony)
            } else {
                None
            }
        })
        .map(|(n, _)| n.clone());

    let mut bus = build_room_bus(feel, lead_track.as_deref());
    // Preserve existing return fader/mute/solo/pan and automation for retained stages.
    if let Some(prev) = candidate.returns.get(KAMERBAND_RETURN) {
        bus.gain_db = prev.gain_db;
        bus.pan = prev.pan;
        bus.mute = prev.mute;
        bus.solo = prev.solo;
        let retained_names: Vec<&str> = bus.fx.iter().filter_map(|d| d.name.as_deref()).collect();
        for (lane_key, pts) in &prev.automation {
            let keep = if let Some(rest) = lane_key.strip_prefix("fx.") {
                rest.split('.')
                    .next()
                    .is_some_and(|stage| retained_names.contains(&stage))
            } else {
                true
            };
            if keep {
                bus.automation.insert(lane_key.clone(), pts.clone());
            }
        }
    }
    let replaced = candidate.returns.insert(KAMERBAND_RETURN.into(), bus);
    if replaced.is_none() && !candidate.return_order.is_empty() {
        candidate.return_order.push(KAMERBAND_RETURN.into());
    }

    let mut connected_tracks = Vec::new();
    let mut breathing_tracks = Vec::new();

    for (name, role) in &roles {
        let Some(track) = candidate.tracks.get_mut(name) else {
            continue;
        };
        let send_db = match role {
            TrackMixRole::Bass => None, // keep sub/bass dry and solid on the floor
            TrackMixRole::Rhythm => Some(round2((-21.0 + amt_offset_db).clamp(-36.0, -6.0))),
            TrackMixRole::Lead => Some(round2((-13.5 + amt_offset_db).clamp(-28.0, -3.0))),
            TrackMixRole::Harmony => Some(round2((-10.5 + amt_offset_db).clamp(-24.0, -2.0))),
            TrackMixRole::Foundation => Some(round2((-9.5 + amt_offset_db).clamp(-24.0, -2.0))),
        };
        if let Some(db) = send_db {
            track.sends.insert(KAMERBAND_RETURN.into(), db);
            connected_tracks.push(name.clone());
        } else {
            track.sends.remove(KAMERBAND_RETURN);
        }

        if let Some(lead) = lead_track.as_deref()
            && name != lead
            && matches!(role, TrackMixRole::Harmony | TrackMixRole::Foundation)
        {
            let (threshold, ratio, attack, release) = match feel {
                RoomFeel::Gramageya => (-20.0, 1.65, 10.0, 95.0),
                RoomFeel::Aranyageya => (-26.0, 3.2, 14.0, 315.0),
                _ => (-24.0, 2.2, 24.0, 260.0),
            };
            track
                .fx
                .push(breath_comp(lead, threshold, ratio, attack, release));
            breathing_tracks.push(name.clone());
        }
    }

    candidate.validate()?;
    *project = candidate;

    let breath_note = match (&lead_track, breathing_tracks.len()) {
        (Some(lead), 1) => format!(" 1 achtergrondlaag ademt zachtjes terug rond {lead}."),
        (Some(lead), n) if n > 0 => {
            format!(" {n} achtergrondlagen ademen zachtjes terug rond {lead}.")
        }
        (Some(lead), _) => format!(" De ruimte ademt mee met {lead}."),
        _ => String::new(),
    };
    let summary_nl = format!(
        "Kamerband ({}): {} sporen in één gedeelde ruimte geplaatst.{breath_note}",
        feel.label_nl(),
        connected_tracks.len()
    );

    Ok(KamerbandReport {
        feel,
        connected_tracks,
        breathing_tracks,
        lead_track,
        summary_nl,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Engine;
    use crate::measure::Measurements;
    use crate::project::{Clip, NoteClip, Track};
    use std::path::Path;

    fn band_project() -> Project {
        let mut p = Project {
            tempo_bpm: 94.0,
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
                    notes: "0 D4 1.8 0.78\n4 A4 2.0 0.80".into(),
                    loop_beats: None,
                })],
                gain_db: -6.0,
                ..Track::default()
            },
        );
        p.tracks.insert(
            "koor".into(),
            Track {
                instrument: Some(Device {
                    kind: "synth".into(),
                    ..Device::default()
                }),
                clips: vec![Clip::Notes(NoteClip {
                    start_beats: 0.0,
                    length_beats: 8.0,
                    notes: "0 D3 7.5 0.75".into(),
                    loop_beats: None,
                })],
                gain_db: -10.0,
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
        p.order = p.tracks.keys().cloned().collect();
        p
    }

    #[test]
    fn domestic_and_forest_spaces_have_distinct_early_reflections_and_breath_release() {
        let home = build_room_bus(RoomFeel::Gramageya, Some("stem"));
        let woods = build_room_bus(RoomFeel::Aranyageya, Some("stem"));
        for (bus, decay, delay) in [(&home, 0.58, 5.), (&woods, 5.2, 52.)] {
            let reverb = &bus.fx[0].params;
            for (key, value) in [
                ("mod_depth", 0.),
                ("shimmer", 0.),
                ("decay_s", decay),
                ("pre_delay_ms", delay),
            ] {
                assert_eq!(reverb[key], Setting::Number(value));
            }
            assert_eq!(bus.fx.last().unwrap().sidechain.as_deref(), Some("stem"));
        }
        assert_eq!(home.fx.len(), 2);
        assert_eq!(woods.fx[1].kind, "memory");
        assert_eq!(woods.fx[2].params["release_ms"], Setting::Number(360.));
    }

    #[test]
    fn all_room_feels_validate_render_and_are_idempotent() {
        for feel in RoomFeel::ALL {
            assert!(!feel.label_nl().contains('\u{2014}'));
            assert!(!feel.help_nl().contains('\u{2014}'));
            let mut p = band_project();
            let report = apply_kamerband(&mut p, feel, 0.72).expect("kamerband");
            assert!(!report.summary_nl.contains('\u{2014}'));
            assert!(p.returns.contains_key(KAMERBAND_RETURN));
            assert!(p.tracks["bamboefluit"].sends.contains_key(KAMERBAND_RETURN));
            assert!(p.tracks["koor"].sends.contains_key(KAMERBAND_RETURN));
            assert!(!p.tracks["warme_bas"].sends.contains_key(KAMERBAND_RETURN));
            assert_eq!(report.lead_track.as_deref(), Some("bamboefluit"));
            assert_eq!(report.breathing_tracks, vec!["koor".to_string()]);

            // Idempotent repeat.
            let _ = apply_kamerband(&mut p, feel, 0.72).expect("idempotent");
            let comp_count = p.tracks["koor"]
                .fx
                .iter()
                .filter(|d| d.name.as_deref() == Some(KAMERBAND_BREATH_COMP))
                .count();
            assert_eq!(comp_count, 1);

            let mut engine = Engine::prepare(&p, Path::new("."), None).expect("engine");
            let m = Measurements::analyze_range(&mut engine, 0, crate::SAMPLE_RATE as u64 * 4);
            assert!(m.peak_dbfs.is_finite() && m.peak_dbfs > -48.0);
        }
    }
}
