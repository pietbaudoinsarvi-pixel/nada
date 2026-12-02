//! Whole-song arrangement engine (`Vormgever`) and 1-click finish (`Klaar om te delen`).
//!
//! Turns any short sketch (1 to 8+ tracks) into a breathing, editable multi-section
//! piece with organic layer entries, a real 2-beat breath drop-out before the peak,
//! and a natural release, preserving every original note, cent offset, and effect.

use crate::{
    Project,
    master::{MasterReport, MasterStyle, auto_master},
    mix_breath::{MixBreathReport, TrackMixRole, apply_mix_breath, classify_track_role},
    project::{
        Clip, Device, NoteClip, Section, Setting, TidePoint, Track, TunedNote, parse_tuned_notes,
    },
    samaveda::{ChantSchool, PitchOrnament},
};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum VormBoog {
    #[default]
    RustigeReis,
    BandOpPodium,
    SpiraalNaarStilte,
    SamavedaKoor,
}

impl VormBoog {
    pub const ALL: [Self; 4] = [
        Self::RustigeReis,
        Self::BandOpPodium,
        Self::SpiraalNaarStilte,
        Self::SamavedaKoor,
    ];

    pub fn section_weights(self) -> impl Iterator<Item = (&'static str, usize)> {
        blueprints(self)
            .iter()
            .map(|section| (section.name, section.units))
    }

    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug.trim().to_ascii_lowercase().as_str() {
            "rustige_reis" | "reis" | "rustig" => Some(Self::RustigeReis),
            "band" | "band_op_podium" | "podium" => Some(Self::BandOpPodium),
            "spiraal" | "spiraal_naar_stilte" | "stilte" => Some(Self::SpiraalNaarStilte),
            "samaveda" => Some(Self::SamavedaKoor),
            _ => None,
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::RustigeReis => "rustige_reis",
            Self::BandOpPodium => "band",
            Self::SpiraalNaarStilte => "spiraal",
            Self::SamavedaKoor => "samaveda",
        }
    }

    pub fn label_nl(self) -> &'static str {
        match self {
            Self::RustigeReis => "Rustige reis",
            Self::BandOpPodium => "Band op het podium",
            Self::SpiraalNaarStilte => "Spiraal naar stilte",
            Self::SamavedaKoor => "Samen naar één toon",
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
            Self::SamavedaKoor => {
                "Een tweede stem valt in op de laatste lettergreep. Samen zakken ze naar één rusttoon."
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
    pub ear_anchors: Option<[crate::samaveda::EarAnchor; 2]>,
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
        VormBoog::SamavedaKoor => &[
            SectionBlueprint {
                key: "opening",
                name: "Opening",
                units: 1,
                tide_start: 0.12,
                tide_end: 0.24,
                snap_start: false,
                breath_drop_end: false,
                roles: OPEN_ROLES,
            },
            SectionBlueprint {
                key: "hoofdzang",
                name: "Hoofdzang",
                units: 2,
                tide_start: 0.32,
                tide_end: 0.48,
                snap_start: false,
                breath_drop_end: false,
                roles: CORE_ROLES,
            },
            SectionBlueprint {
                key: "tegenstem",
                name: "Tegenstem",
                units: 1,
                tide_start: 0.5,
                tide_end: 0.62,
                snap_start: false,
                breath_drop_end: false,
                roles: OPEN_ROLES,
            },
            SectionBlueprint {
                key: "stuw",
                name: "Stuw",
                units: 2,
                tide_start: 0.64,
                tide_end: 0.83,
                snap_start: false,
                breath_drop_end: false,
                roles: ALL_ROLES,
            },
            SectionBlueprint {
                key: "landing",
                name: "Landing",
                units: 1,
                tide_start: 0.06,
                tide_end: 0.06,
                snap_start: true,
                breath_drop_end: false,
                roles: &[Foundation, Harmony, Bass, Lead],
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
    notes
        .into_iter()
        .filter_map(|mut note| {
            note.length_beats = note.length_beats.min(max_beats - note.start_beats);
            (note.length_beats > 0.02).then(|| note.to_line())
        })
        .collect::<Vec<_>>()
        .join("\n")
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

/// Last actual syllable, including the final partial repeat of a looped clip.
fn closing_syllable(clips: &[Clip]) -> Option<(f64, TunedNote)> {
    let mut latest: Option<(f64, TunedNote)> = None;
    for clip in clips {
        let Clip::Notes(c) = clip else { continue };
        for note in parse_tuned_notes(&c.notes).ok()? {
            if note.start_beats >= c.length_beats {
                continue;
            }
            let mut beat = c.start_beats + note.start_beats;
            if let Some(period) = c.loop_beats {
                let repeats = ((c.length_beats - note.start_beats) / period).ceil() - 1.0;
                beat += repeats * period;
            }
            if latest.is_none_or(|(last, _)| beat >= last) {
                latest = Some((beat, note));
            }
        }
    }
    latest
}

fn landing_clip(
    start: f64,
    length: f64,
    tonic_class: i32,
    school: ChantSchool,
    from: Option<TunedNote>,
) -> Clip {
    // Stay in this singer's register; every voice reaches an exact octave of the same tonic.
    let mut voice = from.unwrap_or(TunedNote {
        pitch: (60 + tonic_class + 5) as u8,
        cents: 0.0,
        start_beats: 0.0,
        length_beats: 1.0,
        velocity: 0.65,
        ornament: PitchOrnament::None,
    });
    let height = f32::from(voice.pitch) + voice.cents / 100.;
    let octave = (height.floor() as i32 - tonic_class)
        .div_euclid(12)
        .clamp(0, (127 - tonic_class) / 12);
    let mut tonic = (tonic_class + octave * 12) as u8;
    let mut drop = (height - f32::from(tonic)) * 100.;
    if drop < 1.0 {
        if tonic > 124 {
            tonic -= 12;
        }
        voice.pitch = tonic + 2;
        voice.cents = 0.0;
        drop = 200.;
    }
    let turn = length.min(3.) * 0.8;
    voice.start_beats = 0.;
    voice.length_beats = turn;
    voice.velocity = (voice.velocity * 0.84).clamp(0.1, 0.8);
    voice.ornament = if drop <= 200. {
        PitchOrnament::Vinata { drop_cents: -drop }
    } else {
        PitchOrnament::Karsana {
            steps: [school.yama_offsets()[3].min(drop * 0.9) - drop, -drop, 0.],
            count: 2,
        }
    };
    let rest = TunedNote {
        start_beats: turn,
        pitch: tonic,
        cents: 0.0,
        length_beats: length - turn,
        velocity: voice.velocity * 0.86,
        ornament: PitchOrnament::None,
    };
    Clip::Notes(NoteClip {
        start_beats: start,
        length_beats: length,
        notes: format!("{}\n{}", voice.to_line(), rest.to_line()),
        loop_beats: None,
    })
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

    let choir = shape == VormBoog::SamavedaKoor;
    // A one-part sketch can answer itself. Prefer a different pitched voice whenever available.
    let mut voices = [
        TrackMixRole::Lead,
        TrackMixRole::Harmony,
        TrackMixRole::Foundation,
        TrackMixRole::Bass,
    ]
    .into_iter()
    .flat_map(|role| {
        originals
            .iter()
            .filter(move |(_, r, clips, _)| *r == role && !clips.is_empty())
    })
    .filter(|(name, _, _, _)| !candidate.tracks[name].mute)
    .map(|(name, _, _, _)| name.as_str());
    let caller = voices.next();
    let answer = voices.next().or(caller);
    let tonic_class = i32::from(crate::nada_yoga::parse_tonic_pc(&candidate.key));
    let school = ChantSchool::from_project(&candidate);
    let mut sections = std::collections::BTreeMap::new();
    let mut tide = Vec::with_capacity(plan.len() * 2);
    let mut new_clips: std::collections::BTreeMap<String, Vec<Clip>> = originals
        .iter()
        .map(|(n, _, _, _)| (n.clone(), Vec::new()))
        .collect();

    let mut ear_anchors = None;
    let mut latest_shared = -1.;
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
        let any_role_match = originals.iter().any(|(name, role, clips, _)| {
            !clips.is_empty()
                && sec.roles.contains(role)
                && (!choir || !candidate.tracks[name].mute)
        });

        if choir
            && sec.key == "tegenstem"
            && let (Some(caller), Some(answer)) = (caller, answer)
        {
            // The answer attacks on the caller's final syllable, even inside a repeated pattern.
            let (beat, mut pickup) = closing_syllable(&new_clips[caller]).unwrap_or((
                cursor - 1.0,
                TunedNote {
                    pitch: (60 + tonic_class) as u8,
                    cents: 0.,
                    length_beats: 1.,
                    start_beats: 0.,
                    velocity: 0.65,
                    ornament: PitchOrnament::None,
                },
            ));
            let beat = beat.max(sections["hoofdzang"].start_beats);
            let length = (cursor - beat).min(pickup.length_beats);
            if length > 0.001 {
                pickup.start_beats = 0.;
                pickup.length_beats = length;
                pickup.pitch = (0..pickup.pitch)
                    .rev()
                    .find(|pitch| crate::nada_yoga::permits_pitch(&candidate, beat, *pitch))
                    .unwrap_or(pickup.pitch);
                pickup.cents = 0.;
                pickup.velocity *= 0.78;
                pickup.ornament = PitchOrnament::None;
                new_clips
                    .get_mut(answer)
                    .expect("known voice")
                    .push(Clip::Notes(NoteClip {
                        start_beats: beat,
                        length_beats: length,
                        loop_beats: None,
                        notes: pickup.to_line(),
                    }));
            }
        }

        for (name, role, src_clips, pat_len) in &originals {
            if src_clips.is_empty() {
                continue;
            }
            let active = if choir && sec.key == "hoofdzang" && caller.is_some() {
                Some(name.as_str()) == caller
                    || (*role == TrackMixRole::Foundation && Some(name.as_str()) != answer)
            } else if choir && sec.key == "tegenstem" && answer.is_some() {
                Some(name.as_str()) == answer || *role == TrackMixRole::Foundation
            } else if any_role_match {
                sec.roles.contains(role)
            } else {
                true
            };
            if !active {
                continue;
            }
            if choir && sec.key == "landing" && *role != TrackMixRole::Rhythm {
                let closing = closing_syllable(&new_clips[name]);
                let landing = landing_clip(
                    cursor,
                    sec_len,
                    tonic_class,
                    school,
                    closing.map(|(_, n)| n),
                );
                let approach = closing.map(|(at, n)| (at, n.length_beats)).or_else(|| {
                    // A recording supplies the shared lead-in for an audio-only sketch.
                    new_clips[name]
                        .iter()
                        .filter_map(|clip| {
                            if let Clip::Audio(c) = clip {
                                let shared = c.length_beats.min(candidate.tempo_bpm / 60.);
                                Some((c.start_beats + c.length_beats - shared, shared))
                            } else {
                                None
                            }
                        })
                        .max_by(|a, b| a.0.total_cmp(&b.0))
                });
                if !candidate.tracks[name].mute
                    && let Some((at, duration)) = approach
                    && at > latest_shared
                    && let Some(section) = sections
                        .values()
                        .find(|s| at >= s.start_beats && at < s.start_beats + s.length_beats)
                    && let Clip::Notes(cl) = &landing
                    && let Some(arrival) = parse_tuned_notes(&cl.notes)?.last()
                {
                    // Tiling copies the source at exactly these offsets, including partial loop repeats.
                    let source = (at - section.start_beats) % pat_len.max(1.);
                    let shared = duration.min(cursor - at);
                    latest_shared = at;
                    let hear_landing =
                        arrival.start_beats + arrival.length_beats.min(candidate.tempo_bpm / 60.);
                    let bpm = candidate.tempo_bpm;
                    ear_anchors = Some([
                        crate::samaveda::EarAnchor::from_beats(
                            source,
                            source + shared,
                            source + cursor - at + hear_landing,
                            bpm,
                        ),
                        crate::samaveda::EarAnchor::from_beats(
                            at,
                            at + shared,
                            cursor + hear_landing,
                            bpm,
                        ),
                    ]);
                }
                new_clips.get_mut(name).expect("known voice").push(landing);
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
            // A recorded voice keeps its audio in the relay and sings the pitched landing through a breath voice.
            if track.instrument.is_none() && clips.iter().any(|clip| matches!(clip, Clip::Notes(_)))
            {
                track.instrument = Some(Device {
                    kind: "chimera".into(),
                    corners: [
                        "breath_voice",
                        "throat_choir",
                        "ferrofluid_choir",
                        "bansuri_flute",
                    ]
                    .map(str::to_owned)
                    .into(),
                    ..Default::default()
                });
            }
            if choir
                && track
                    .instrument
                    .as_ref()
                    .is_some_and(|d| d.kind == "guitar")
            {
                // A chord voicing would turn the shared tonic into a different chord on every attack.
                let landing = sections["landing"].start_beats;
                let frame = |beat: f64| {
                    (beat * 60. * f64::from(crate::SAMPLE_RATE) / candidate.tempo_bpm).round()
                        as u64
                };
                let range = frame(landing)..frame(cursor);
                let voicing = track
                    .automation
                    .entry("instrument.voicing".into())
                    .or_default();
                voicing.retain(|(beat, _)| !range.contains(&frame(*beat)));
                let index = voicing.partition_point(|(beat, _)| *beat < landing);
                voicing.insert(index, (landing, Setting::Choice("single".into())));
            }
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
        ear_anchors,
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
    fn all_vorm_shapes_expand_validly_with_breath_threshold_and_zero_em_dashes() {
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
    fn choir_enters_on_final_looped_syllable_and_lands_every_voice_on_exact_tonic() {
        let mut p = four_part_sketch();
        p.key = "F♯ minor".into();
        let Clip::Notes(flute) = &mut p.tracks.get_mut("bamboefluit").unwrap().clips[0] else {
            panic!()
        };
        flute.loop_beats = Some(4.);
        flute.notes = "0 D4 1.8 0.8\n2.25 A4+12c 1.25 0.72 ~kampa:22".into();
        let harmony = Track {
            instrument: Some(Device {
                kind: "chimera".into(),
                ..Default::default()
            }),
            clips: vec![Clip::Notes(NoteClip {
                start_beats: 0.,
                length_beats: 8.,
                notes: "0 G3+33c 7.5 0.7".into(),
                loop_beats: None,
            })],
            ..Default::default()
        };
        p.order.push("koor".into());
        p.tracks.insert("koor".into(), harmony);

        let mut guitar = p.tracks["koor"].clone();
        guitar.instrument = Some(Device {
            kind: "guitar".into(),
            params: [("voicing".into(), Setting::Choice("facgce_maj9".into()))].into(),
            ..Default::default()
        });
        guitar.automation.insert(
            "instrument.voicing".into(),
            vec![(8.0, Setting::Choice("emo_m11".into()))],
        );
        p.order.push("gitaar".into());
        p.tracks.insert("gitaar".into(), guitar);

        let r = arrange_project(&mut p, VormBoog::SamavedaKoor).unwrap();
        assert_eq!(
            r.section_names,
            ["Opening", "Hoofdzang", "Tegenstem", "Stuw", "Landing"]
        );
        let answer = p.sections["tegenstem"].start_beats;
        let pickup_at = answer - 1.75;
        assert!(
            p.tracks["koor"]
                .clips
                .iter()
                .any(|clip| matches!(clip, Clip::Notes(n)
            if (n.start_beats-pickup_at).abs() < 1e-8 && n.length_beats > 0.2))
        );
        let landing = p.sections["landing"].start_beats;
        assert!(
            p.tide
                .iter()
                .any(|point| point.snap && point.beat == landing && point.value == 0.06)
        );
        assert_eq!(
            p.tracks["gitaar"].automation["instrument.voicing"],
            vec![
                (8., Setting::Choice("emo_m11".into())),
                (landing, Setting::Choice("single".into()))
            ]
        );
        for name in ["koor", "bamboefluit", "grondtoon", "warme_bas", "gitaar"] {
            let Clip::Notes(c) = p.tracks[name].clips.last().unwrap() else {
                panic!()
            };
            assert_eq!(c.start_beats, landing);
            let ns = parse_tuned_notes(&c.notes).unwrap();
            let [from, to] = ns.as_slice() else { panic!() };
            assert_eq!(
                (to.pitch % 12, to.cents, to.ornament),
                (6, 0., PitchOrnament::None)
            );
            assert_eq!(from.length_beats, to.start_beats);
            let end_bend = from.ornament.eval_cents(1.0, 1.0, Default::default()).0;
            assert!(
                (f32::from(from.pitch) * 100. + from.cents + end_bend - f32::from(to.pitch) * 100.)
                    .abs()
                    < 0.01
            );
        }
    }

    #[test]
    fn recorded_voice_keeps_its_takes_and_gets_a_pitched_landing() {
        let mut p = Project::default();
        p.sounds.insert(
            "neurie".into(),
            crate::project::Sound {
                file: "sounds/neurie.wav".into(),
                ..Default::default()
            },
        );
        p.order.push("stem".into());
        p.tracks.insert(
            "stem".into(),
            Track {
                clips: vec![Clip::Audio(crate::project::AudioClip {
                    sound: "neurie".into(),
                    length_beats: 4.,
                    ..Default::default()
                })],
                ..Default::default()
            },
        );
        arrange_project(&mut p, VormBoog::SamavedaKoor).unwrap();
        let voice = &p.tracks["stem"];
        assert!(
            voice
                .clips
                .iter()
                .any(|clip| matches!(clip, Clip::Audio(a) if a.sound == "neurie"))
        );
        assert_eq!(voice.instrument.as_ref().unwrap().kind, "chimera");
        assert!(
            matches!(voice.clips.last(), Some(Clip::Notes(c)) if c.start_beats == p.sections["landing"].start_beats)
        );
        p.validate().unwrap();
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
