//! **Songkits** · Mixable artist, style & song-craft neural DNA profiles for Nada Shesha.
//!
//! Each Songkit distills a landmark musical world into 6 modular, pick-and-choose influence layers
//! built on Nada Shesha's boutique 4x-oversampled Neural Amp rigs, physical-modeled Guitar /
//! Bansuri / Indian-Neural Kit / Kala engines, Chimera vocal & brass DNA, microtonal intonation,
//! Hook Theory melodic contours, Field Cross-Warp links, and Arya/Lyria generative sample recipes.
//!
//! Musicians can pick any 1, 2, or 3 Songkits, toggle exactly which influence layers to pull from
//! each, and blend them cleanly into any project (in Studio, Guide, CLI, or via the AI Agent).

use crate::project::{Clip, Device, NoteClip, Project, Setting, TidePoint, Track, WarpLink};
use std::collections::BTreeMap;

mod discipline;
mod essence;
pub(crate) use essence::drape_crafted_essence;
pub use essence::{
    BridgeProfile, EssencePlan, FormAlgo, ResonanceBlend, SONGKIT_ESSENCES, SongKitEssence,
    TrackRole, blend_essences, drape_songkit_essence, infer_track_role, songkit_essence,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SongKitId {
    CannonsHurricane,
    InfectedMushroom,
    ShpongleStarBanner,
    ShpongleElation,
    BernsteinAdagio,
    HendrixLittleWing,
    MilesDavisModal,
    SpringsteenFire,
    TearsForFears,
    NirvanaKurt,
    AviciiHooks,
    BryanAdamsRun,
    KlangkarussellGhostkeeper,
    ThieveryLaFemme,
    ThieveryLebaneseBlonde,
    KingCrimsonDiscipline,
}

impl SongKitId {
    pub const ALL: [Self; 16] = [
        Self::CannonsHurricane,
        Self::InfectedMushroom,
        Self::ShpongleStarBanner,
        Self::ShpongleElation,
        Self::BernsteinAdagio,
        Self::HendrixLittleWing,
        Self::MilesDavisModal,
        Self::SpringsteenFire,
        Self::TearsForFears,
        Self::NirvanaKurt,
        Self::AviciiHooks,
        Self::BryanAdamsRun,
        Self::KlangkarussellGhostkeeper,
        Self::ThieveryLaFemme,
        Self::ThieveryLebaneseBlonde,
        Self::KingCrimsonDiscipline,
    ];

    pub fn slug(self) -> &'static str {
        match self {
            Self::CannonsHurricane => "cannons_hurricane",
            Self::InfectedMushroom => "infected_mushroom",
            Self::ShpongleStarBanner => "shpongle_star_banner",
            Self::ShpongleElation => "shpongle_elation",
            Self::BernsteinAdagio => "bernstein_adagio",
            Self::HendrixLittleWing => "hendrix_little_wing",
            Self::MilesDavisModal => "miles_davis",
            Self::SpringsteenFire => "springsteen_fire",
            Self::TearsForFears => "tears_for_fears",
            Self::NirvanaKurt => "nirvana_kurt",
            Self::AviciiHooks => "avicii_hooks",
            Self::BryanAdamsRun => "bryan_adams_run",
            Self::KlangkarussellGhostkeeper => "klangkarussell_ghostkeeper",
            Self::ThieveryLaFemme => "thievery_la_femme",
            Self::ThieveryLebaneseBlonde => "thievery_lebanese_blonde",
            Self::KingCrimsonDiscipline => "king_crimson_discipline",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim().to_ascii_lowercase();
        for kit in Self::ALL {
            if kit.slug() == s {
                return Some(kit);
            }
        }
        // Friendly fuzzy matching for Dutch/English natural prompts!
        if ["crimson", "fripp", "discipline", "starless", "bruford"]
            .iter()
            .any(|alias| s.contains(alias))
        {
            Some(Self::KingCrimsonDiscipline)
        } else if s.contains("cannon") || s.contains("hurricane") {
            Some(Self::CannonsHurricane)
        } else if s.contains("infected") || s.contains("mushroom") {
            Some(Self::InfectedMushroom)
        } else if s.contains("banner")
            || (s.contains("shpongle") && !s.contains("elation"))
            || (s.contains("sphongle") && !s.contains("elation"))
        {
            Some(Self::ShpongleStarBanner)
        } else if s.contains("elation") {
            Some(Self::ShpongleElation)
        } else if s.contains("adagio") || s.contains("bernstein") || s.contains("barber") {
            Some(Self::BernsteinAdagio)
        } else if s.contains("hendrix") || s.contains("little wing") {
            Some(Self::HendrixLittleWing)
        } else if s.contains("miles") || s.contains("davis") {
            Some(Self::MilesDavisModal)
        } else if s.contains("springsteen") || s.contains("on fire") {
            Some(Self::SpringsteenFire)
        } else if s.contains("tears") || s.contains("fears") {
            Some(Self::TearsForFears)
        } else if s.contains("nirvana") || s.contains("kurt") || s.contains("cobain") {
            Some(Self::NirvanaKurt)
        } else if s.contains("avicii") || s.contains("avicci") || s.contains("hook") {
            Some(Self::AviciiHooks)
        } else if s.contains("bryan") || s.contains("adams") || s.contains("run to you") {
            Some(Self::BryanAdamsRun)
        } else if s.contains("klang")
            || s.contains("klank")
            || s.contains("ghost")
            || s.contains("gost")
        {
            Some(Self::KlangkarussellGhostkeeper)
        } else if s.contains("femme")
            || s.contains("parallel")
            || (s.contains("thievery") && !s.contains("leban"))
        {
            Some(Self::ThieveryLaFemme)
        } else if s.contains("leban") || s.contains("blonde") {
            Some(Self::ThieveryLebaneseBlonde)
        } else {
            None
        }
    }
}

impl serde::Serialize for SongKitId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.slug())
    }
}

impl<'de> serde::Deserialize<'de> for SongKitId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let slug = <String as serde::Deserialize>::deserialize(deserializer)?;
        Self::ALL
            .into_iter()
            .find(|kit| kit.slug() == slug)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown Songkit slug {slug:?}")))
    }
}

/// A kit's timing and space between two performers. Gaps are (start, end)
/// pairs in quarter-note beats relative to the speaker's original entrance.
#[derive(Clone, Debug, PartialEq)]
pub struct SongKitManners {
    pub kit: SongKitId,
    pub label: &'static str,
    pub hesitation_beats: f64,
    pub overlap_beats: f64,
    pub duck_db: f64,
    pub release_gaps_beats: Vec<(f64, f64)>,
    pub interruption_beat: Option<f64>,
}

pub fn extract_songkit_manners(id: SongKitId) -> SongKitManners {
    use SongKitId::*;
    let (label, hesitation_beats, overlap_beats, duck_db, gaps, interruption_beat) = match id {
        CannonsHurricane => (
            "Deferred answer",
            0.16,
            0.25,
            -3.0,
            [(1.75, 2.05), (3.65, 4.0)],
            None,
        ),
        InfectedMushroom => (
            "Sudden handoff",
            0.04,
            0.09,
            -7.0,
            [(0.72, 0.88), (1.88, 2.02)],
            Some(2.75),
        ),
        ShpongleStarBanner => (
            "Uneven turn",
            0.22,
            0.41,
            -4.5,
            [(1.37, 1.69), (3.12, 3.55)],
            Some(2.38),
        ),
        ShpongleElation => (
            "Floating reply",
            0.31,
            0.56,
            -2.5,
            [(2.1, 2.68), (4.15, 4.58)],
            None,
        ),
        BernsteinAdagio => (
            "Long breath",
            0.44,
            0.68,
            -2.8,
            [(3.4, 4.0), (7.1, 7.9)],
            None,
        ),
        HendrixLittleWing => (
            "Answer under the last note",
            0.12,
            0.46,
            -3.6,
            [(1.4, 1.66), (3.25, 3.63)],
            Some(2.57),
        ),
        MilesDavisModal => (
            "Room after the call",
            0.38,
            0.18,
            -4.0,
            [(1.62, 2.25), (3.54, 4.27)],
            None,
        ),
        SpringsteenFire => (
            "Close whisper",
            0.08,
            0.20,
            -5.2,
            [(1.6, 1.82), (3.58, 3.85)],
            None,
        ),
        TearsForFears => (
            "Two replies overlap",
            0.18,
            0.62,
            -3.4,
            [(2.42, 2.74), (5.7, 6.0)],
            Some(4.5),
        ),
        NirvanaKurt => (
            "Frayed interruption",
            0.27,
            0.13,
            -6.0,
            [(0.87, 1.14), (2.82, 3.22)],
            Some(1.58),
        ),
        AviciiHooks => (
            "Leave the hook a door",
            0.11,
            0.08,
            -6.5,
            [(1.76, 2.18), (3.76, 4.18)],
            Some(3.5),
        ),
        BryanAdamsRun => (
            "Anticipated answer",
            0.06,
            0.28,
            -4.2,
            [(1.3, 1.47), (3.3, 3.64)],
            Some(2.67),
        ),
        KlangkarussellGhostkeeper => (
            "A reply drifts in",
            0.33,
            0.48,
            -3.2,
            [(2.76, 3.19), (6.68, 7.27)],
            None,
        ),
        ThieveryLaFemme => (
            "Half-spoken turn",
            0.20,
            0.34,
            -3.8,
            [(1.38, 1.8), (4.43, 4.88)],
            Some(3.12),
        ),
        KingCrimsonDiscipline => (
            "Meet on the forty-second pulse",
            0.125,
            0.25,
            -5.8,
            [(1.375, 1.5), (1.625, 1.75)],
            Some(10.5),
        ),
        ThieveryLebaneseBlonde => (
            "Lift after the stroke",
            0.15,
            0.32,
            -4.7,
            [(0.91, 1.22), (2.58, 2.96)],
            Some(3.44),
        ),
    };
    SongKitManners {
        kit: id,
        label,
        hesitation_beats,
        overlap_beats,
        duck_db,
        release_gaps_beats: gaps.into(),
        interruption_beat,
    }
}

/// Delay the first speaker clip and score the partner's breathing around its
/// entrance. Existing gain automation remains the baseline for the new dips.
pub fn apply_manners_swap_chairs(
    project: &mut Project,
    speaker_track: &str,
    partner_track: &str,
    manners: &SongKitManners,
) -> Result<String, String> {
    let nonnegative = |beat: f64| beat.is_finite() && beat >= 0.0;
    if !nonnegative(manners.hesitation_beats)
        || !nonnegative(manners.overlap_beats)
        || !(-96.0..=0.0).contains(&manners.duck_db)
        || manners
            .interruption_beat
            .is_some_and(|beat| !nonnegative(beat))
        || manners
            .release_gaps_beats
            .iter()
            .any(|&(start, end)| !nonnegative(start) || !nonnegative(end) || start >= end)
    {
        return Err("Invalid Songkit timing or duck level.".into());
    }
    let mut draft = project.clone();
    let entry = delay_entrance(
        &mut draft,
        speaker_track,
        partner_track,
        manners.hesitation_beats,
    )?
    .unwrap_or(0.0);
    let partner = draft
        .tracks
        .get_mut(partner_track)
        .expect("checked partner");
    let frames_per_beat = 60.0 * f64::from(crate::SAMPLE_RATE) / draft.tempo_bpm;
    let frame_at = |beat: f64| (beat * frames_per_beat).round() as u64;
    let entrance = entry + manners.hesitation_beats;
    let mut dips = Vec::new();
    let mut dip = |start: f64, end: f64, amount: f64| -> Result<(), String> {
        if !(0.0..(1u64 << 53) as f64).contains(&(end * frames_per_beat)) {
            return Err("Songkit breathing falls outside the project timeline.".into());
        }
        let ramp = ((end - start) * 0.3).min(0.06);
        let frames = [start, start + ramp, end - ramp, end].map(frame_at);
        if frames.windows(2).all(|pair| pair[0] < pair[1]) {
            let values = [0.0, amount, amount, 0.0];
            dips.push(std::array::from_fn::<_, 4, _>(|i| (frames[i], values[i])));
        }
        Ok(())
    };
    dip(
        (entrance - manners.overlap_beats).max(0.0),
        entrance + 0.12,
        manners.duck_db * 0.7,
    )?;
    for &(start, end) in &manners.release_gaps_beats {
        dip(entry + start, entry + end, manners.duck_db)?;
    }
    if let Some(at) = manners.interruption_beat {
        dip(entry + at, entry + at + 0.16, manners.duck_db)?;
    }

    let existing = partner.automation.get("gain_db");
    let baseline: Vec<_> = existing
        .into_iter()
        .flatten()
        .map(|(beat, value)| {
            let Setting::Number(db) = value else {
                return Err("Expected numeric gain automation.".to_owned());
            };
            Ok((frame_at(*beat), *db))
        })
        .collect::<Result<_, _>>()?;
    if !dips.is_empty() {
        let mut points: BTreeMap<_, _> = dips
            .iter()
            .flatten()
            .map(|&(frame, _)| (frame, frame as f64 / frames_per_beat))
            .collect();
        if let Some(existing) = existing {
            points.extend(existing.iter().map(|&(beat, _)| (frame_at(beat), beat)));
        }
        if let Some(&(first, _)) = baseline.first()
            && first > 0
            && points
                .first_key_value()
                .is_some_and(|(&frame, _)| frame < first)
        {
            points
                .entry(first - 1)
                .or_insert((first - 1) as f64 / frames_per_beat);
        }
        let lane = points
            .into_iter()
            .map(|(frame, beat)| {
                let baseline = gain_at(&baseline, frame, partner.gain_db);
                let duck: f64 = dips.iter().map(|dip| gain_at(dip, frame, 0.0)).sum();
                (beat, n((baseline + duck).clamp(-96.0, 24.0)))
            })
            .collect();
        partner.automation.insert("gain_db".into(), lane);
    }
    draft.validate()?;
    *project = draft;
    Ok(format!(
        "{}. {partner_track} makes room for {speaker_track}.",
        manners.label
    ))
}

fn gain_at(points: &[(u64, f64)], frame: u64, before: f64) -> f64 {
    let i = points.partition_point(|&(time, _)| time <= frame);
    let Some(&(start, left)) = i.checked_sub(1).and_then(|i| points.get(i)) else {
        return before;
    };
    if let Some(&(end, right)) = points.get(i) {
        left + (right - left) * (frame - start) as f64 / (end - start) as f64
    } else {
        left
    }
}

/// Let the first hook clip miss its cue. The partner keeps its original
/// automation and clip positions, including any breathing scored at that cue.
pub fn apply_missed_appointment(
    project: &mut Project,
    hook_track: &str,
    partner_track: &str,
    delay_beats: f64,
) -> Result<String, String> {
    let mut draft = project.clone();
    let entry = delay_entrance(&mut draft, hook_track, partner_track, delay_beats)?
        .ok_or_else(|| format!("{hook_track:?} needs a clip to move."))?;
    draft.validate()?;
    *project = draft;
    Ok(format!(
        "{hook_track} arrives {delay_beats} beats late. {partner_track} keeps its cue at beat {entry}."
    ))
}

fn delay_entrance(
    project: &mut Project,
    speaker: &str,
    partner: &str,
    delay: f64,
) -> Result<Option<f64>, String> {
    if speaker == partner || !project.tracks.contains_key(partner) {
        return Err("Choose a different existing partner track.".into());
    }
    if !delay.is_finite() || delay < 0.0 {
        return Err("Delay must be a finite nonnegative beat count.".into());
    }
    let track = project
        .tracks
        .get_mut(speaker)
        .ok_or_else(|| format!("No track named {speaker:?}."))?;
    let first = track
        .clips
        .iter_mut()
        .map(|clip| match clip {
            Clip::Audio(clip) => &mut clip.start_beats,
            Clip::Notes(clip) => &mut clip.start_beats,
        })
        .min_by(|a, b| a.total_cmp(b));
    Ok(first.map(|first| {
        let entry = *first;
        *first += delay;
        entry
    }))
}

/// Six pick-and-choose influence layers that can be toggled independently per Songkit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InfluenceLayers {
    pub key_tempo: bool,
    pub lead_neural: bool,
    pub harmony: bool,
    pub rhythm: bool,
    pub vocal_dna: bool,
    pub hooks_fx: bool,
}

impl InfluenceLayers {
    pub const ALL: Self = Self {
        key_tempo: true,
        lead_neural: true,
        harmony: true,
        rhythm: true,
        vocal_dna: true,
        hooks_fx: true,
    };

    pub const LEAD_AND_VOCAL: Self = Self {
        key_tempo: false,
        lead_neural: true,
        harmony: false,
        rhythm: false,
        vocal_dna: true,
        hooks_fx: true,
    };

    pub const RHYTHM_AND_FX: Self = Self {
        key_tempo: false,
        lead_neural: false,
        harmony: false,
        rhythm: true,
        vocal_dna: false,
        hooks_fx: true,
    };

    pub const HOOKS_ONLY: Self = Self {
        key_tempo: false,
        lead_neural: false,
        harmony: true,
        rhythm: false,
        vocal_dna: false,
        hooks_fx: true,
    };

    pub const NONE: Self = Self {
        key_tempo: false,
        lead_neural: false,
        harmony: false,
        rhythm: false,
        vocal_dna: false,
        hooks_fx: false,
    };

    pub fn any(self) -> bool {
        self.key_tempo
            || self.lead_neural
            || self.harmony
            || self.rhythm
            || self.vocal_dna
            || self.hooks_fx
    }
}

impl Default for InfluenceLayers {
    fn default() -> Self {
        Self::ALL
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SongKitProfile {
    pub id: SongKitId,
    pub title: &'static str,
    pub artist: &'static str,
    pub style_tag: &'static str,
    pub tempo_bpm: f64,
    pub key: &'static str,
    pub tagline: &'static str,
    pub neural_craft: &'static str,
    pub arya_lyria_prompts: &'static [&'static str],
}

pub fn profile(id: SongKitId) -> SongKitProfile {
    match id {
        SongKitId::KingCrimsonDiscipline => SongKitProfile {
            id,
            title: "Discipline",
            artist: "King Crimson",
            style_tag: "Interlocking Art Rock",
            tempo_bpm: 116.0,
            key: "E minor",
            tagline: "Two picked figures lose each other by one pulse, then meet over a tapped bass harmonic.",
            neural_craft: "Six against seven on open add9 and semitone-cluster guitars, dry wooden percussion, long tape recollections and a late Mellotron choir.",
            arya_lyria_prompts: &[
                "Dry two-handed tapped electric bass in E, low pedal with high minor-third replies and short rests, 116 BPM",
                "Held tape-string and choir chord moving from diminished tension to an open E fifth, gentle flutter, no drums",
            ],
        },
        SongKitId::CannonsHurricane => SongKitProfile {
            id,
            title: "Hurricane",
            artist: "Cannons",
            style_tag: "Nocturnal Synth-Pop",
            tempo_bpm: 114.0,
            key: "A minor",
            tagline: "Sultry late-night synthwave bass, glassy modulated Strat arps & whisper vocal haze.",
            neural_craft: "Velvety Juno/Prophet pulse + BoutiqueTube clean guitar shimmer + BreathVoice Chimera haze.",
            arya_lyria_prompts: &[
                "Sultry nocturnal female indie-pop whisper vocal chop in A minor, dreamy hall reverb, 114 BPM",
                "Warm analog Juno-106 nocturnal synthwave bass pulse in A minor, velvet chorus, 114 BPM",
            ],
        },
        SongKitId::InfectedMushroom => SongKitProfile {
            id,
            title: "Psy-Acid Neural",
            artist: "Infected Mushroom",
            style_tag: "Psytrance × Metal",
            tempo_bpm: 142.0,
            key: "F Phrygian",
            tagline: "Rolling 16th-note acid bass, RingCross neural guitar stabs & antimatter glitch drops.",
            neural_craft: "4x-oversampled HighGainWaveNet x BrokenSilicon RingCross + PsyShpongle kit + Mirror antimatter.",
            arya_lyria_prompts: &[
                "Aggressive psytrance TB-303 squelchy acid lead in F Phrygian, 142 BPM, tight psychedelic modulation",
                "Chopped Middle-Eastern vocal percussion glitch loop in F Phrygian, 142 BPM, crisp transients",
            ],
        },
        SongKitId::ShpongleStarBanner => SongKitProfile {
            id,
            title: "Star Shpongled Banner",
            artist: "Shpongle",
            style_tag: "Psybient World-Fusion",
            tempo_bpm: 104.0,
            key: "D Dorian",
            tagline: "Liquid hallucinogenic Bansuri meend, Indian Tabla Bayan bends, Kala mycelium & Doppler echoes.",
            neural_craft: "IndianSacred Tabla Bayan/Dayan + Kala mycelium + Bansuri meend + Gravity orbital Doppler + Field STFT warp.",
            arya_lyria_prompts: &[
                "Hypnotic psychedelic Indian bansuri flute solo with deep legato meend in D Dorian, lush canyon echo, 104 BPM",
                "Organic tabla bayan pitch-bending percussion loop with whispered ethnic chants, 104 BPM",
            ],
        },
        SongKitId::ShpongleElation => SongKitProfile {
            id,
            title: "Elation Station",
            artist: "Shpongle",
            style_tag: "Euphoric Psy-Dub",
            tempo_bpm: 122.0,
            key: "G Mixolydian",
            tagline: "Bouncy euphoric dub bass, joyous soaring flute/shamisen calls & frost-shimmer percussion.",
            neural_craft: "PsyShpongle liquid kit + Shamisen/Bansuri call-and-response + Erosion frost + Kala weave.",
            arya_lyria_prompts: &[
                "Joyous psychedelic world-fusion flute and kalimba groove in G Mixolydian, dub spring delay, 122 BPM",
                "Playful bouncing Indian ghatam clay pot and tabla dub groove, 122 BPM",
            ],
        },
        SongKitId::BernsteinAdagio => SongKitProfile {
            id,
            title: "Adagio for Strings",
            artist: "Leonard Bernstein / Barber",
            style_tag: "Orchestral Lament",
            tempo_bpm: 58.0,
            key: "Bb minor",
            tagline: "Heartbreaking slow 4-voice bowed string suspensions, just-intonation swells & sudden silence.",
            neural_craft: "BowedGlass x ElectricBow x ThroatChoir Chimera with microtonal +4c/-14c pure intervals & cathedral hall.",
            arya_lyria_prompts: &[
                "Slow heartbreaking symphonic string ensemble swell in Bb minor, warm concert hall acoustics, 58 BPM",
                "Intimate solo cello legato lament with deep bow rosin texture in Bb minor",
            ],
        },
        SongKitId::HendrixLittleWing => SongKitProfile {
            id,
            title: "Little Wing",
            artist: "Jimi Hendrix",
            style_tag: "Neural Strat Capture",
            tempo_bpm: 72.0,
            key: "E minor",
            tagline: "Glassy Stratocaster neck-pickup double-stops, Marshall/Twin tube sag & swirling Uni-Vibe.",
            neural_craft: "Physical Thiran Stratocaster RLC neck/middle chime -> 4x BoutiqueTube x TweedGrit + Open1x12 FIR + rotary chorus.",
            arya_lyria_prompts: &[
                "Expressive 1967 vintage Stratocaster neck pickup clean-to-edge-of-breakup double-stop guitar chord embellishments in E minor, 72 BPM",
                "Warm vintage tube spring reverb and Uni-Vibe rotary swirl guitar harmonic swells in E minor",
            ],
        },
        SongKitId::MilesDavisModal => SongKitProfile {
            id,
            title: "Modal Trumpet & Space",
            artist: "Miles Davis",
            style_tag: "Neural Brass Intonation",
            tempo_bpm: 96.0,
            key: "D Dorian",
            tagline: "Harmon-mute metallic trumpet whisper, bent -28c blue thirds, behind-the-beat rubato & pregnant silence.",
            neural_craft: "VaporBrass x BreathVoice Chimera -> TapeConsole neural amp -> muted horn cab + microtonal jazz blue-note intonation.",
            arya_lyria_prompts: &[
                "Intimate late-night Harmon-muted jazz trumpet solo in D Dorian with long contemplative pauses, 96 BPM, vintage 1959 tape warmth",
                "Soft jazz ride cymbal brush groove and walking upright bass in D Dorian, laid-back behind the beat, 96 BPM",
            ],
        },
        SongKitId::SpringsteenFire => SongKitProfile {
            id,
            title: "I'm On Fire",
            artist: "Bruce Springsteen",
            style_tag: "Noir Heartbeat Pulse",
            tempo_bpm: 88.0,
            key: "E major",
            tagline: "Hypnotic palm-muted Stratocaster 8th-note bed, slapback echo, rimshot heartbeat & warm synth haze.",
            neural_craft: "High-damping muted Stratocaster + BoutiqueTube clean + slapback tape delay + hushed LoversPad bed.",
            arya_lyria_prompts: &[
                "Hypnotic palm-muted vintage electric guitar 8th-note chug in E major with warm analog slapback delay, 88 BPM",
                "Intimate dark Americana warm analog synth pad and soft heartbeat cross-stick rimshot in E major, 88 BPM",
            ],
        },
        SongKitId::TearsForFears => SongKitProfile {
            id,
            title: "Widescreen 80s Art-Pop",
            artist: "Tears for Fears",
            style_tag: "Lush 80s Art-Pop",
            tempo_bpm: 112.0,
            key: "D Mixolydian",
            tagline: "Shuffling 12/8 art-pop groove, widescreen Juno chorus pads, chiming Strat & soaring gated hall.",
            neural_craft: "Chorus-soaked Juno Chimera + sparkling Stratocaster shuttle chords (A/D -> G/D) + lush hall lift.",
            arya_lyria_prompts: &[
                "Widescreen 1985 art-pop chorus-drenched analog synth pad and chiming clean electric guitar in D Mixolydian, 112 BPM",
                "Rolling shuffling 80s acoustic-electronic drum groove with warm gated snare hall, 112 BPM",
            ],
        },
        SongKitId::NirvanaKurt => SongKitProfile {
            id,
            title: "Kurt Vocal DNA & Grunge",
            artist: "Nirvana",
            style_tag: "Distilled Vocal + Quiet/Loud",
            tempo_bpm: 118.0,
            key: "F minor",
            tagline: "Distilled Kurt Cobain gravelly baritone-to-shred vocal DNA + quiet chorus verse to explosive fuzz wall.",
            neural_craft: "Kurt Distilled Vocal DNA (ThroatChoir x BreathVoice -> 4x TweedGrit x BrokenSilicon) + Quiet/Loud Fuzz guitars.",
            arya_lyria_prompts: &[
                "Raw emotional gravelly grunge baritone male vocal melody in F minor, intimate cracked whisper building to raspy scream, 118 BPM",
                "90s Seattle grunge chorus-soaked clean electric guitar snapping into heavy Big Muff fuzz power chords in F minor, 118 BPM",
            ],
        },
        SongKitId::AviciiHooks => SongKitProfile {
            id,
            title: "Hook Theory Euphoria",
            artist: "Avicii",
            style_tag: "Distilled Hook Theory",
            tempo_bpm: 126.0,
            key: "D major",
            tagline: "Distilled Hook Theory syncopated 3-3-2 pentatonic anthem hooks, acoustic folk pluck & soaring drop.",
            neural_craft: "Folk-acoustic pluck + ImagineSaw anthemic 3-3-2 call-and-response Hook Theory lead + Symbiosis sidechain pump.",
            arya_lyria_prompts: &[
                "Uplifting folk-EDM acoustic guitar strumming and bright piano chords in D major (Bm - G - D - A), 126 BPM",
                "Euphoric bright supersaw festival lead hook with syncopated 3-3-2 melody in D major, 126 BPM",
            ],
        },
        SongKitId::BryanAdamsRun => SongKitProfile {
            id,
            title: "Run to You",
            artist: "Bryan Adams",
            style_tag: "Driving Arena Riff",
            tempo_bpm: 126.0,
            key: "F# minor",
            tagline: "Iconic dark suspended minor 16th-note chugging arpeggio riff, twin crunch guitars & stadium punch.",
            neural_craft: "Tight palm-muted + ringing suspended arpeggio -> 4x TweedGrit x HighGainWaveNet + Vintage4x12 FIR cab.",
            arya_lyria_prompts: &[
                "Driving 1984 arena rock dark F# minor electric guitar suspended arpeggio riff with crisp chorus and tube crunch, 126 BPM",
                "Punchy tight stadium rock acoustic snare and kick drum groove, 126 BPM",
            ],
        },
        SongKitId::KlangkarussellGhostkeeper => SongKitProfile {
            id,
            title: "Ghostkeeper",
            artist: "Klangkarussell",
            style_tag: "Organic Melodic House",
            tempo_bpm: 118.0,
            key: "C minor",
            tagline: "Haunting deep melodic house sub-pulse, dusty piano/mallet ostinato, organic shakers & ghostly breath.",
            neural_craft: "Dusty SadnessPiano x IceMarimba ostinato + BreathVoice Memory/Moss haze + Kala weave + hypnotic house sub.",
            arya_lyria_prompts: &[
                "Haunting late-night European melodic house dusty felt piano ostinato in C minor, warm sub bass, 118 BPM",
                "Ghostly airy ethereal vocal texture floating over organic wooden shakers and deep kick in C minor, 118 BPM",
            ],
        },
        SongKitId::ThieveryLaFemme => SongKitProfile {
            id,
            title: "La Femme Parallel",
            artist: "Thievery Corporation",
            style_tag: "Parisian Acid-Bossa Dub",
            tempo_bpm: 96.0,
            key: "C minor",
            tagline: "Velvety Parisian trip-hop lounge, warm dub sub-bass, jazzy guitar & smoky French whisper haze.",
            neural_craft: "Warm boutique guitar chords + TapeConsole dub sub + BreathVoice Parisian haze + brushed bossa-dub groove.",
            arya_lyria_prompts: &[
                "Smoky Parisian French whisper female lounge vocal in C minor, warm vintage dub spring reverb, 96 BPM",
                "Hypnotic downtempo acid-bossa nylon guitar chords and deep analog dub sub bass in C minor, 96 BPM",
            ],
        },
        SongKitId::ThieveryLebaneseBlonde => SongKitProfile {
            id,
            title: "Lebanese Blonde",
            artist: "Thievery Corporation",
            style_tag: "Dub Sitar & Tabla Lounge",
            tempo_bpm: 92.0,
            key: "D Phrygian",
            tagline: "Washington DC downtempo dub meets ringing sitar overtones, Indian Tabla Bayan & tape echo splashes.",
            neural_craft: "High-ring sitar/shamisen guitar -> TapeConsole + IndianSacred Tabla Bayan/Dayan + Bansuri dub echo.",
            arya_lyria_prompts: &[
                "Hypnotic Indian sitar melody with deep sympathetic jawari drone over warm dub bass in D Phrygian, 92 BPM",
                "Laid-back downtempo trip-hop tabla and brushed snare dub groove with tape echo splashes, 92 BPM",
            ],
        },
    }
}

/// Curated 1-click multi-Songkit mashup presets to showcase instant creative blending!
#[derive(Clone, Copy, Debug)]
pub struct CuratedBlend {
    pub title: &'static str,
    pub subtitle: &'static str,
    pub slots: &'static [(SongKitId, InfluenceLayers)],
}

pub fn curated_blends() -> &'static [CuratedBlend] {
    &[
        CuratedBlend {
            title: "Thievery La Femme Parallel x Miles Davis x Shpongle",
            subtitle: "Parijse bossa en dub, gedempte trompet, handtrommels en glijdende bamboefluit.",
            slots: &[
                (SongKitId::ThieveryLaFemme, InfluenceLayers::ALL),
                (SongKitId::MilesDavisModal, InfluenceLayers::LEAD_AND_VOCAL),
                (
                    SongKitId::ShpongleStarBanner,
                    InfluenceLayers::RHYTHM_AND_FX,
                ),
            ],
        },
        CuratedBlend {
            title: "Hendrix Little Wing x Miles Davis x Shpongle",
            subtitle: "Glanzende gitaar, gedempte trompet met fijne toonbuigingen, handtrommels en bamboefluit.",
            slots: &[
                (SongKitId::HendrixLittleWing, InfluenceLayers::ALL),
                (SongKitId::MilesDavisModal, InfluenceLayers::LEAD_AND_VOCAL),
                (
                    SongKitId::ShpongleStarBanner,
                    InfluenceLayers::RHYTHM_AND_FX,
                ),
            ],
        },
        CuratedBlend {
            title: "Kurt Vocal DNA x Avicii Hook Theory x Cannons",
            subtitle: "Nachtelijke groove, stijgende motieven op drie-drie-twee en een korrelige stem.",
            slots: &[
                (SongKitId::CannonsHurricane, InfluenceLayers::ALL),
                (SongKitId::AviciiHooks, InfluenceLayers::HOOKS_ONLY),
                (SongKitId::NirvanaKurt, InfluenceLayers::LEAD_AND_VOCAL),
            ],
        },
        CuratedBlend {
            title: "Adagio Strings x Infected Mushroom x Ghostkeeper",
            subtitle: "Uitgestelde strijkersakkoorden lopen over in gebroken acidritmes en een diepe housepols.",
            slots: &[
                (SongKitId::KlangkarussellGhostkeeper, InfluenceLayers::ALL),
                (SongKitId::BernsteinAdagio, InfluenceLayers::HOOKS_ONLY),
                (SongKitId::InfectedMushroom, InfluenceLayers::RHYTHM_AND_FX),
            ],
        },
        CuratedBlend {
            title: "Springsteen On Fire x Tears for Fears x Bryan Adams",
            subtitle: "Een gedempte pols, breed jaren-tachtigglans en een voorwaarts gitaarriff.",
            slots: &[
                (SongKitId::SpringsteenFire, InfluenceLayers::ALL),
                (SongKitId::TearsForFears, InfluenceLayers::HOOKS_ONLY),
                (SongKitId::BryanAdamsRun, InfluenceLayers::LEAD_AND_VOCAL),
            ],
        },
    ]
}

#[derive(Clone, Debug, PartialEq)]
pub struct SongKitBlendOptions {
    /// Wire live STFT Spectral Cross-Warp + Cadence Gravity links and bespoke Neural Alchemy
    /// textures per Songkit, engaging the 12-neuron Echo-State Attractor.
    pub auto_field_warp: bool,
    /// 0.0 = faithful to the artist foundation; 1.0 = full parallel-universe neural drift & texture alchemy.
    pub weirdness: f64,
    /// Optional sound key from `project.sounds` (e.g., Voice Sketch or imported WAV) grafted as
    /// Chimera's 4th neural DNA corner so your own timbre fuses into the Songkit texture.
    pub own_sound_dna: Option<String>,
    /// Carve an Osho-style breathing silence / threshold around beats 20..24 where rhythm pulls
    /// back and the neural texture blooms alone before everything returns at beat 24.
    pub osho_threshold: bool,
}

impl Default for SongKitBlendOptions {
    fn default() -> Self {
        Self {
            auto_field_warp: true,
            weirdness: 0.45,
            own_sound_dna: None,
            osho_threshold: true,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SongKitBlendReport {
    pub tracks_added: Vec<String>,
    pub links_added: usize,
    pub tempo_bpm: f64,
    pub key: String,
    pub arya_prompts: Vec<String>,
}

fn unique_name(project: &Project, base: &str) -> String {
    if !project.tracks.contains_key(base) {
        return base.to_owned();
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base}_{n}");
        if !project.tracks.contains_key(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

fn push_track(project: &mut Project, base: &str, track: Track) -> String {
    let name = unique_name(project, base);
    project.order.push(name.clone());
    project.tracks.insert(name.clone(), track);
    name
}

fn n(v: f64) -> Setting {
    Setting::Number(v)
}

fn c(s: &str) -> Setting {
    Setting::Choice(s.into())
}

fn clip32(notes: &str, loop_beats: f64) -> Vec<Clip> {
    vec![Clip::Notes(NoteClip {
        start_beats: 0.0,
        length_beats: 32.0,
        loop_beats: Some(loop_beats),
        notes: notes.to_owned(),
    })]
}

pub(crate) fn key_root_semitone(key: &str) -> Option<i32> {
    let tok = key.split_whitespace().next()?;
    let mut chars = tok.chars();
    let base: i32 = match chars.next()?.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let acc = match chars.next() {
        Some('#') => 1,
        Some('b') => -1,
        _ => 0,
    };
    Some((base + acc).rem_euclid(12))
}

fn key_is_minor_family(key: &str) -> bool {
    let low = key.to_ascii_lowercase();
    low.contains("minor")
        || low.contains("dorian")
        || low.contains("phrygian")
        || low.contains("aeolian")
}

fn transpose_pitch_token(tok: &str, semitones: i32) -> String {
    if semitones == 0 {
        return tok.to_owned();
    }
    let bytes = tok.as_bytes();
    if bytes.is_empty() || bytes[0].is_ascii_digit() {
        return tok.to_owned();
    }
    let base = match (bytes[0] as char).to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return tok.to_owned(),
    };
    let mut i = 1usize;
    let mut acc = 0i32;
    if i < bytes.len() && bytes[i] == b'#' {
        acc = 1;
        i += 1;
    } else if i < bytes.len() && bytes[i] == b'b' {
        acc = -1;
        i += 1;
    }
    let oct_start = i;
    if i < bytes.len() && bytes[i] == b'-' {
        i += 1;
    }
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == oct_start {
        return tok.to_owned();
    }
    let Ok(oct) = tok[oct_start..i].parse::<i32>() else {
        return tok.to_owned();
    };
    let suffix = &tok[i..];
    let midi = ((oct + 1) * 12 + base + acc + semitones).clamp(12, 108);
    let names = [
        "C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B",
    ];
    let name = names[midi.rem_euclid(12) as usize];
    let new_oct = midi.div_euclid(12) - 1;
    format!("{name}{new_oct}{suffix}")
}

fn transpose_notes_block(notes: &str, semitones: i32) -> String {
    if semitones == 0 {
        return notes.to_owned();
    }
    let mut out = String::with_capacity(notes.len() + 16);
    for line in notes.lines() {
        let mut parts = line.split_whitespace();
        if let (Some(beat), Some(pitch), Some(dur), Some(vel)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        {
            let transposed = transpose_pitch_token(pitch, semitones);
            out.push_str(&format!("{beat:<5} {transposed:<7} {dur:<5} {vel}"));
            for extra in parts {
                out.push(' ');
                out.push_str(extra);
            }
            out.push('\n');
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn build_neural_portal_track(
    kit_id: SongKitId,
    anchor_track: &str,
    root_semi: i32,
    is_minor: bool,
    weirdness: f64,
    own_sound_dna: Option<&str>,
) -> (&'static str, Track) {
    let w = weirdness.clamp(0.0, 1.0);
    let note_name = |semi: i32, oct: i32| -> String {
        const NAMES: [&str; 12] = [
            "C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B",
        ];
        let s = semi.rem_euclid(12) as usize;
        let o = oct + semi.div_euclid(12);
        format!("{}{o}", NAMES[s])
    };
    let cents_tag = |base_c: i32| -> String {
        let scaled = ((f64::from(base_c) * (0.35 + 0.95 * w)).round() as i32).clamp(-42, 42);
        if scaled > 0 {
            format!("+{scaled}c")
        } else if scaled < 0 {
            format!("{scaled}c")
        } else {
            String::new()
        }
    };

    struct PortalRecipe {
        name: &'static str,
        corners: [&'static str; 4],
        orbit: &'static str,
        body_warp: f64,
        formant: f64,
        attack_graft: f64,
        attack_corner: &'static str,
        fx_kind_a: &'static str,
        fx_kind_b: &'static str,
        erosion_mat: &'static str,
        symbiosis_bond: &'static str,
        field_x: f64,
        field_y: f64,
    }
    let r = match kit_id {
        SongKitId::KingCrimsonDiscipline => PortalRecipe {
            name: "crimson_tape_shadow",
            corners: discipline::MELLOTRON,
            orbit: "figure8",
            body_warp: 0.12,
            formant: -1.5,
            attack_graft: 0.18,
            attack_corner: "c",
            fx_kind_a: "neural_glass",
            fx_kind_b: "symbiosis",
            erosion_mat: "rust",
            symbiosis_bond: "mutual",
            field_x: 0.64,
            field_y: 0.31,
        },
        SongKitId::CannonsHurricane => PortalRecipe {
            name: "cannons_frost_halo",
            corners: ["bowed_glass", "lovers_pad", "breath_voice", "ice_marimba"],
            orbit: "figure8",
            body_warp: 0.14,
            formant: 2.5,
            attack_graft: 0.25,
            attack_corner: "d",
            fx_kind_a: "erosion",
            fx_kind_b: "mirror",
            erosion_mat: "frost",
            symbiosis_bond: "mutual",
            field_x: 0.72,
            field_y: 0.22,
        },
        SongKitId::InfectedMushroom => PortalRecipe {
            name: "infected_quantum_lattice",
            corners: [
                "imagine_saw",
                "electric_bow",
                "bronze_reed",
                "plucked_membrane",
            ],
            orbit: "chaos",
            body_warp: 0.34,
            formant: -3.5,
            attack_graft: 0.45,
            attack_corner: "d",
            fx_kind_a: "mirror",
            fx_kind_b: "symbiosis",
            erosion_mat: "rust",
            symbiosis_bond: "predator",
            field_x: 0.84,
            field_y: 0.28,
        },
        SongKitId::ShpongleStarBanner => PortalRecipe {
            name: "shpongle_mercury_shimmer",
            corners: [
                "bansuri_flute",
                "bowed_glass",
                "throat_choir",
                "shamisen_pluck",
            ],
            orbit: "lissajous",
            body_warp: 0.26,
            formant: 3.0,
            attack_graft: 0.38,
            attack_corner: "d",
            fx_kind_a: "gravity",
            fx_kind_b: "memory",
            erosion_mat: "moss",
            symbiosis_bond: "mutual",
            field_x: 0.78,
            field_y: 0.20,
        },
        SongKitId::ShpongleElation => PortalRecipe {
            name: "elation_mycelium_cloud",
            corners: [
                "shamisen_pluck",
                "bansuri_flute",
                "bowed_glass",
                "breath_voice",
            ],
            orbit: "lissajous",
            body_warp: 0.22,
            formant: 1.5,
            attack_graft: 0.40,
            attack_corner: "a",
            fx_kind_a: "symbiosis",
            fx_kind_b: "gravity",
            erosion_mat: "moss",
            symbiosis_bond: "mutual",
            field_x: 0.74,
            field_y: 0.24,
        },
        SongKitId::BernsteinAdagio => PortalRecipe {
            name: "adagio_cathedral_ghost",
            corners: ["throat_choir", "sadness_piano", "bowed_glass", "sub_organ"],
            orbit: "drift",
            body_warp: -0.18,
            formant: -2.0,
            attack_graft: 0.12,
            attack_corner: "morph",
            fx_kind_a: "memory",
            fx_kind_b: "mirror",
            erosion_mat: "frost",
            symbiosis_bond: "mutual",
            field_x: 0.68,
            field_y: 0.18,
        },
        SongKitId::HendrixLittleWing => PortalRecipe {
            name: "hendrix_varanasi_aura",
            corners: [
                "shamisen_pluck",
                "midwest_guitar",
                "bowed_glass",
                "breath_voice",
            ],
            orbit: "lissajous",
            body_warp: 0.16,
            formant: 1.8,
            attack_graft: 0.35,
            attack_corner: "a",
            fx_kind_a: "erosion",
            fx_kind_b: "gravity",
            erosion_mat: "moss",
            symbiosis_bond: "mutual",
            field_x: 0.70,
            field_y: 0.26,
        },
        SongKitId::MilesDavisModal => PortalRecipe {
            name: "miles_antimatter_smoke",
            corners: ["vapor_brass", "breath_voice", "sadness_piano", "sub_organ"],
            orbit: "drift",
            body_warp: -0.14,
            formant: -1.5,
            attack_graft: 0.18,
            attack_corner: "c",
            fx_kind_a: "memory",
            fx_kind_b: "symbiosis",
            erosion_mat: "wind",
            symbiosis_bond: "mutual",
            field_x: 0.66,
            field_y: 0.22,
        },
        SongKitId::SpringsteenFire => PortalRecipe {
            name: "springsteen_ember_rust",
            corners: [
                "midwest_guitar",
                "electric_bow",
                "sub_organ",
                "breath_voice",
            ],
            orbit: "drift",
            body_warp: -0.12,
            formant: -2.2,
            attack_graft: 0.22,
            attack_corner: "a",
            fx_kind_a: "erosion",
            fx_kind_b: "memory",
            erosion_mat: "rust",
            symbiosis_bond: "parasite",
            field_x: 0.64,
            field_y: 0.30,
        },
        SongKitId::TearsForFears => PortalRecipe {
            name: "tff_prism_choir",
            corners: ["lovers_pad", "vapor_brass", "throat_choir", "ice_marimba"],
            orbit: "figure8",
            body_warp: 0.18,
            formant: 2.0,
            attack_graft: 0.26,
            attack_corner: "d",
            fx_kind_a: "gravity",
            fx_kind_b: "mirror",
            erosion_mat: "frost",
            symbiosis_bond: "mutual",
            field_x: 0.74,
            field_y: 0.22,
        },
        SongKitId::NirvanaKurt => PortalRecipe {
            name: "nirvana_silicon_ghost",
            corners: ["electric_bow", "throat_choir", "sub_organ", "bowed_glass"],
            orbit: "chaos",
            body_warp: -0.26,
            formant: -3.0,
            attack_graft: 0.30,
            attack_corner: "a",
            fx_kind_a: "erosion",
            fx_kind_b: "neural_glass",
            erosion_mat: "wind",
            symbiosis_bond: "predator",
            field_x: 0.78,
            field_y: 0.28,
        },
        SongKitId::AviciiHooks => PortalRecipe {
            name: "avicii_solar_swarm",
            corners: ["sadness_piano", "ice_marimba", "lovers_pad", "bowed_glass"],
            orbit: "lissajous",
            body_warp: 0.20,
            formant: 3.2,
            attack_graft: 0.34,
            attack_corner: "b",
            fx_kind_a: "gravity",
            fx_kind_b: "symbiosis",
            erosion_mat: "frost",
            symbiosis_bond: "mutual",
            field_x: 0.76,
            field_y: 0.20,
        },
        SongKitId::BryanAdamsRun => PortalRecipe {
            name: "adams_chrome_mirage",
            corners: [
                "midwest_guitar",
                "imagine_saw",
                "electric_bow",
                "vapor_brass",
            ],
            orbit: "figure8",
            body_warp: 0.15,
            formant: 1.2,
            attack_graft: 0.28,
            attack_corner: "a",
            fx_kind_a: "erosion",
            fx_kind_b: "mirror",
            erosion_mat: "wind",
            symbiosis_bond: "mutual",
            field_x: 0.72,
            field_y: 0.26,
        },
        SongKitId::KlangkarussellGhostkeeper => PortalRecipe {
            name: "ghostkeeper_salt_mist",
            corners: ["bansuri_flute", "bowed_glass", "lovers_pad", "breath_voice"],
            orbit: "drift",
            body_warp: 0.18,
            formant: 1.4,
            attack_graft: 0.20,
            attack_corner: "a",
            fx_kind_a: "erosion",
            fx_kind_b: "memory",
            erosion_mat: "moss",
            symbiosis_bond: "mutual",
            field_x: 0.70,
            field_y: 0.20,
        },
        SongKitId::ThieveryLaFemme => PortalRecipe {
            name: "la_femme_mercury_haze",
            corners: [
                "breath_voice",
                "shamisen_pluck",
                "bowed_glass",
                "vapor_brass",
            ],
            orbit: "lissajous",
            body_warp: 0.20,
            formant: 1.6,
            attack_graft: 0.32,
            attack_corner: "b",
            fx_kind_a: "memory",
            fx_kind_b: "symbiosis",
            erosion_mat: "moss",
            symbiosis_bond: "mutual",
            field_x: 0.74,
            field_y: 0.24,
        },
        SongKitId::ThieveryLebaneseBlonde => PortalRecipe {
            name: "lebanese_quantum_ether",
            corners: [
                "shamisen_pluck",
                "bansuri_flute",
                "throat_choir",
                "bowed_glass",
            ],
            orbit: "chaos",
            body_warp: 0.24,
            formant: -1.8,
            attack_graft: 0.36,
            attack_corner: "a",
            fx_kind_a: "mirror",
            fx_kind_b: "erosion",
            erosion_mat: "wind",
            symbiosis_bond: "mutual",
            field_x: 0.76,
            field_y: 0.22,
        },
    };

    let mut corners: Vec<String> = r.corners.iter().map(|s| (*s).to_owned()).collect();
    if let Some(own) = own_sound_dna {
        corners[3] = own.to_owned();
    }

    let chimera = Device {
        kind: "chimera".into(),
        corners,
        params: BTreeMap::from([
            ("morph_x".into(), n(round2(0.28 + 0.32 * w))),
            ("morph_y".into(), n(round2(0.32 + 0.36 * w))),
            ("orbit_shape".into(), c(r.orbit)),
            ("orbit_depth".into(), n(round2(0.24 + 0.54 * w))),
            ("orbit_rate_hz".into(), n(round2(0.11 + 0.34 * w))),
            (
                "body_warp".into(),
                n(round2((r.body_warp * (0.45 + 1.15 * w)).clamp(-0.85, 0.85))),
            ),
            (
                "formant_shift".into(),
                n(round2((r.formant * (0.40 + 1.0 * w)).clamp(-12.0, 12.0))),
            ),
            (
                "attack_graft".into(),
                n(round2(
                    (r.attack_graft * (0.50 + 0.80 * w)).clamp(0.0, 0.90),
                )),
            ),
            ("attack_corner".into(), c(r.attack_corner)),
            ("breath".into(), n(round2(0.36 + 0.26 * w))),
            ("mutate".into(), n(round2(0.10 + 0.48 * w))),
            ("stereo_spread".into(), n(round2(0.68 + 0.26 * w))),
            ("attack_ms".into(), n(240.0)),
            ("release_ms".into(), n(1850.0)),
            ("cutoff_hz".into(), n(round2(6800.0 + 4400.0 * w))),
        ]),
        ..Device::default()
    };

    let build_fx = |kind: &str, idx: usize| -> Device {
        let fx_name = Some(format!("portal_{kind}_{idx}"));
        match kind {
            "symbiosis" => Device {
                name: fx_name,
                kind: "symbiosis".into(),
                sidechain: Some(anchor_track.to_owned()),
                params: BTreeMap::from([
                    ("bond".into(), c(r.symbiosis_bond)),
                    ("metabolism".into(), n(round2(0.32 + 0.34 * w))),
                    ("appetite".into(), n(round2(0.42 + 0.40 * w))),
                    ("resonance".into(), n(round2(0.44 + 0.38 * w))),
                    ("mix".into(), n(round2(0.32 + 0.36 * w))),
                ]),
                ..Device::default()
            },
            "memory" => Device {
                name: fx_name,
                kind: "memory".into(),
                params: BTreeMap::from([
                    ("forgetting".into(), n(round2(0.42 + 0.26 * w))),
                    ("vividness".into(), n(round2(0.62 + 0.22 * w))),
                    ("drift_cents".into(), n(round2(9.0 + 22.0 * w))),
                    ("span_ms".into(), n(740.0)),
                    ("mix".into(), n(round2(0.30 + 0.32 * w))),
                ]),
                ..Device::default()
            },
            "gravity" => Device {
                name: fx_name,
                kind: "gravity".into(),
                params: BTreeMap::from([
                    ("mass".into(), n(round2(0.38 + 0.34 * w))),
                    ("orbit".into(), n(round2(0.36 + 0.42 * w))),
                    ("doppler".into(), n(round2(0.24 + 0.42 * w))),
                    ("damping".into(), n(0.30)),
                    ("mix".into(), n(round2(0.32 + 0.34 * w))),
                ]),
                ..Device::default()
            },
            "mirror" => Device {
                name: fx_name,
                kind: "mirror".into(),
                params: BTreeMap::from([
                    ("fold_ms".into(), n(round2(380.0 + 340.0 * w))),
                    ("sensitivity".into(), n(0.55)),
                    ("antimatter".into(), n(round2(0.18 + 0.46 * w))),
                    ("glide".into(), n(round2(0.12 * w))),
                    ("mix".into(), n(round2(0.26 + 0.34 * w))),
                ]),
                ..Device::default()
            },
            "neural_glass" => Device {
                name: fx_name,
                kind: "neural_amp".into(),
                model_a: Some("broken_silicon".into()),
                model_b: Some("tape_console".into()),
                params: BTreeMap::from([
                    ("input_db".into(), n(round2(1.5 + 3.5 * w))),
                    ("morph".into(), n(round2(0.35 + 0.35 * w))),
                    ("route".into(), c("ring_cross")),
                    ("mutate".into(), n(round2(0.18 + 0.46 * w))),
                    ("cabinet".into(), c("glass_resonator")),
                    ("output_db".into(), n(-4.5)),
                    ("mix".into(), n(round2(0.34 + 0.36 * w))),
                ]),
                ..Device::default()
            },
            _ => Device {
                name: fx_name,
                kind: "erosion".into(),
                params: BTreeMap::from([
                    ("material".into(), c(r.erosion_mat)),
                    ("age".into(), n(round2(0.24 + 0.40 * w))),
                    ("exposure".into(), n(round2(0.42 + 0.32 * w))),
                    ("heal".into(), n(0.36)),
                    ("mix".into(), n(round2(0.28 + 0.34 * w))),
                ]),
                ..Device::default()
            },
        }
    };

    let third = if is_minor { 3 } else { 4 };
    let r4 = note_name(root_semi, 4);
    let f4 = format!("{}{}", note_name(root_semi + 7, 4), cents_tag(12));
    let n9 = format!("{}{}", note_name(root_semi + 14, 4), cents_tag(-16));
    let t4 = format!("{}{}", note_name(root_semi + third, 4), cents_tag(18));
    let notes = format!(
        "0.00  {r4:<8} 7.60  0.54\n\
         2.00  {f4:<8} 5.50  0.48\n\
         8.00  {t4:<8} 7.40  0.52\n\
         10.50 {n9:<8} 5.20  0.46\n"
    );

    let gain_db = round2((-12.2 + 3.0 * w).clamp(-14.0, -8.5));
    let track = Track {
        gain_db,
        chaos: Some(round2(0.36 + 0.46 * w)),
        tide_follow: Some(round2(0.55 + 0.35 * w)),
        field_x: Some(r.field_x),
        field_y: Some(r.field_y),
        field_orbit: round2(0.22 + 0.46 * w),
        instrument: Some(chimera),
        fx: vec![build_fx(r.fx_kind_a, 1), build_fx(r.fx_kind_b, 2)],
        clips: clip32(&notes, 16.0),
        ..Track::default()
    };
    (r.name, track)
}

fn build_alien_spark_track(weirdness: f64) -> Track {
    let w = weirdness.clamp(0.0, 1.0);
    let kit = Device {
        kind: "kit".into(),
        params: BTreeMap::from([
            ("style".into(), c("neural_ritual")),
            ("punch".into(), n(0.56)),
            ("room".into(), n(round2(0.46 + 0.24 * w))),
            ("neural_morph".into(), n(round2(0.54 + 0.38 * w))),
        ]),
        ..Device::default()
    };
    let grav = Device {
        name: Some("spark_orbit".into()),
        kind: "gravity".into(),
        params: BTreeMap::from([
            ("mass".into(), n(0.42)),
            ("orbit".into(), n(round2(0.44 + 0.34 * w))),
            ("doppler".into(), n(round2(0.32 + 0.34 * w))),
            ("mix".into(), n(round2(0.36 + 0.28 * w))),
        ]),
        ..Device::default()
    };
    // Sparse never-existed alien shots (68 LiquidMercuryDrop, 69 GlassImplosion,
    // 70 NeuralCymbalFold, 71 SubQuakePulse, 72 QuantumRimFracture, 73 BreathGongHalo)
    let notes = "\
1.50  68  0.55  0.58
5.25  72  0.35  0.52
7.50  73  1.40  0.56
9.75  69  0.50  0.54
13.25 70  0.85  0.50
15.25 71  0.65  0.54
";
    Track {
        gain_db: round2((-14.2 + 2.8 * w).clamp(-15.0, -10.5)),
        chaos: Some(round2(0.48 + 0.38 * w)),
        tide_follow: Some(0.75),
        field_x: Some(0.82),
        field_y: Some(0.62),
        field_orbit: round2(0.30 + 0.38 * w),
        instrument: Some(kit),
        fx: vec![grav],
        clips: clip32(notes, 16.0),
        ..Track::default()
    }
}

/// Deliberately collide two contrasting Songkits from opposite sonic worlds into a brand-new genre!
pub fn blind_alchemy_slots(salt: u64) -> Vec<(SongKitId, InfluenceLayers)> {
    const COLLISIONS: &[(SongKitId, SongKitId)] = &[
        (SongKitId::BernsteinAdagio, SongKitId::InfectedMushroom),
        (SongKitId::HendrixLittleWing, SongKitId::ThieveryLaFemme),
        (SongKitId::MilesDavisModal, SongKitId::NirvanaKurt),
        (SongKitId::SpringsteenFire, SongKitId::ShpongleStarBanner),
        (
            SongKitId::KlangkarussellGhostkeeper,
            SongKitId::ThieveryLebaneseBlonde,
        ),
        (SongKitId::TearsForFears, SongKitId::ShpongleElation),
        (SongKitId::CannonsHurricane, SongKitId::HendrixLittleWing),
        (SongKitId::AviciiHooks, SongKitId::MilesDavisModal),
        (SongKitId::BryanAdamsRun, SongKitId::ThieveryLebaneseBlonde),
    ];
    let mut z = salt.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    let (a, b) = COLLISIONS[(z as usize) % COLLISIONS.len()];
    let b_layers = if (z >> 8) & 1 == 0 {
        InfluenceLayers::RHYTHM_AND_FX
    } else {
        InfluenceLayers::LEAD_AND_VOCAL
    };
    vec![(a, InfluenceLayers::ALL), (b, b_layers)]
}

/// Non-destructive, reversible 1-undo-step **Parallel Universe** mutation on ANY open project:
/// preserves every track, note, clip, tempo and key while cross-pollinating Chimera DNA across
/// all 15 archetypes, shifting Kala/Kit neural physics, evolving experimental FX, and weaving
/// live STFT Spectral Cross-Warp + Echo-State Attractor orbits.
pub fn mutate_project_parallel_universe(project: &mut Project, salt: u64) -> String {
    struct Rng(u64);
    impl Rng {
        fn next_u64(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }
        fn range(&mut self, lo: f64, hi: f64) -> f64 {
            let u = (self.next_u64() >> 11) as f64 / ((1u64 << 53) as f64);
            round2(lo + (hi - lo) * u)
        }
    }
    let mut rng = Rng(salt.wrapping_add(0xD1B5_4A32_D192_ED03));

    const ALL_ARCHETYPES: [&str; 15] = [
        "bowed_glass",
        "throat_choir",
        "bronze_reed",
        "sub_organ",
        "plucked_membrane",
        "vapor_brass",
        "ice_marimba",
        "electric_bow",
        "midwest_guitar",
        "bansuri_flute",
        "lovers_pad",
        "imagine_saw",
        "sadness_piano",
        "breath_voice",
        "shamisen_pluck",
    ];
    const ORBITS: [&str; 4] = ["lissajous", "figure8", "drift", "chaos"];
    const KALA_LAWS: [&str; 5] = ["cycle", "weave", "drop", "swarm", "mycelium"];
    const KALA_MATTERS: [&str; 8] = [
        "skin", "wood", "bronze", "obsidian", "water", "ice", "tabla", "clay",
    ];
    const EROSION_MATS: [&str; 4] = ["rust", "frost", "wind", "moss"];

    let mut summary_bits: Vec<String> = Vec::new();
    let track_names = project.order.clone();
    let mut mutated_exp_fx = false;
    let first_melodic = track_names.iter().find(|name| {
        project.tracks.get(*name).is_some_and(|t| {
            !t.instrument
                .as_ref()
                .is_some_and(|i| matches!(i.kind.as_str(), "kit" | "drums"))
        })
    });

    for name in &track_names {
        let Some(track) = project.tracks.get_mut(name) else {
            continue;
        };
        track.field_orbit = rng.range(0.24, 0.68);
        track.chaos = Some(rng.range(0.28, 0.78));
        if track.tide_follow.is_none() {
            track.tide_follow = Some(rng.range(0.35, 0.75));
        }
        if let Some(inst) = &mut track.instrument {
            match inst.kind.as_str() {
                "chimera" => {
                    if inst.corners.len() != 4 {
                        inst.corners = vec![
                            "bowed_glass".into(),
                            "shamisen_pluck".into(),
                            "breath_voice".into(),
                            "throat_choir".into(),
                        ];
                    }
                    // Mutate 2 archetype corners while preserving any user-supplied project sound DNA!
                    let mut replaced = 0usize;
                    for slot in 0..4 {
                        if replaced >= 2 {
                            break;
                        }
                        if project.sounds.contains_key(&inst.corners[slot]) {
                            continue;
                        }
                        let pick = ALL_ARCHETYPES[(rng.next_u64() as usize) % ALL_ARCHETYPES.len()];
                        if !inst.corners.iter().any(|c| c == pick) {
                            inst.corners[slot] = pick.to_owned();
                            replaced += 1;
                        }
                    }
                    let orbit = ORBITS[(rng.next_u64() as usize) % ORBITS.len()];
                    inst.params.insert("orbit_shape".into(), c(orbit));
                    inst.params
                        .insert("orbit_depth".into(), n(rng.range(0.34, 0.82)));
                    inst.params
                        .insert("body_warp".into(), n(rng.range(-0.38, 0.42)));
                    inst.params
                        .insert("mutate".into(), n(rng.range(0.18, 0.56)));
                    inst.params
                        .insert("formant_shift".into(), n(rng.range(-4.5, 4.5)));
                    summary_bits.push(format!("{name}: Chimera {orbit} DNA"));
                }
                "kala" => {
                    let law = KALA_LAWS[(rng.next_u64() as usize) % KALA_LAWS.len()];
                    let mat = KALA_MATTERS[(rng.next_u64() as usize) % KALA_MATTERS.len()];
                    inst.params.insert("law".into(), c(law));
                    inst.params.insert("matter".into(), c(mat));
                    inst.params
                        .insert("tension".into(), n(rng.range(0.38, 0.82)));
                    inst.params.insert("alive".into(), n(rng.range(0.62, 0.92)));
                    summary_bits.push(format!("{name}: Kala {law}/{mat}"));
                }
                "kit" => {
                    let nm = rng.range(0.46, 0.88);
                    inst.params.insert("neural_morph".into(), n(nm));
                    inst.params.insert("room".into(), n(rng.range(0.38, 0.72)));
                    summary_bits.push(format!("{name}: neural_morph {:.0}%", nm * 100.0));
                }
                "guitar" => {
                    inst.params.insert("ring".into(), n(rng.range(0.48, 0.88)));
                    inst.params
                        .insert("body_res".into(), n(rng.range(0.42, 0.82)));
                }
                "bansuri" => {
                    inst.params
                        .insert("breath".into(), n(rng.range(0.32, 0.68)));
                    inst.params
                        .insert("meend_ms".into(), n(rng.range(85.0, 210.0).round()));
                }
                "synth" => {
                    inst.params
                        .insert("detune_cents".into(), n(rng.range(6.0, 26.0)));
                }
                _ => {}
            }
        }
        for fx in &mut track.fx {
            match fx.kind.as_str() {
                "erosion" => {
                    let mat = EROSION_MATS[(rng.next_u64() as usize) % EROSION_MATS.len()];
                    fx.params.insert("material".into(), c(mat));
                    fx.params.insert("age".into(), n(rng.range(0.30, 0.68)));
                    fx.params.insert("mix".into(), n(rng.range(0.32, 0.58)));
                    mutated_exp_fx = true;
                }
                "mirror" => {
                    fx.params
                        .insert("antimatter".into(), n(rng.range(0.24, 0.64)));
                    fx.params
                        .insert("fold_ms".into(), n(rng.range(260.0, 880.0).round()));
                    fx.params.insert("mix".into(), n(rng.range(0.28, 0.54)));
                    mutated_exp_fx = true;
                }
                "memory" => {
                    fx.params
                        .insert("drift_cents".into(), n(rng.range(10.0, 32.0)));
                    fx.params
                        .insert("forgetting".into(), n(rng.range(0.42, 0.74)));
                    fx.params.insert("mix".into(), n(rng.range(0.32, 0.56)));
                    mutated_exp_fx = true;
                }
                "gravity" => {
                    fx.params.insert("orbit".into(), n(rng.range(0.42, 0.84)));
                    fx.params.insert("doppler".into(), n(rng.range(0.30, 0.66)));
                    fx.params.insert("mix".into(), n(rng.range(0.36, 0.64)));
                    mutated_exp_fx = true;
                }
                "symbiosis" => {
                    fx.params
                        .insert("appetite".into(), n(rng.range(0.48, 0.86)));
                    fx.params
                        .insert("resonance".into(), n(rng.range(0.48, 0.84)));
                    fx.params.insert("mix".into(), n(rng.range(0.36, 0.64)));
                    mutated_exp_fx = true;
                }
                "neural_amp" => {
                    fx.params.insert("mutate".into(), n(rng.range(0.14, 0.48)));
                    fx.params.insert("morph".into(), n(rng.range(0.20, 0.85)));
                }
                _ => {}
            }
        }
    }

    if !mutated_exp_fx
        && let Some(target_name) = first_melodic
        && let Some(track) = project.tracks.get_mut(target_name)
    {
        let pick = (rng.next_u64() as usize) % 3;
        let fx = match pick {
            0 => Device {
                name: Some("mutated_mirror".into()),
                kind: "mirror".into(),
                params: BTreeMap::from([
                    ("fold_ms".into(), n(rng.range(320.0, 760.0).round())),
                    ("antimatter".into(), n(rng.range(0.26, 0.52))),
                    ("mix".into(), n(rng.range(0.28, 0.44))),
                ]),
                ..Device::default()
            },
            1 => Device {
                name: Some("mutated_gravity".into()),
                kind: "gravity".into(),
                params: BTreeMap::from([
                    ("mass".into(), n(rng.range(0.40, 0.68))),
                    ("orbit".into(), n(rng.range(0.42, 0.72))),
                    ("doppler".into(), n(rng.range(0.28, 0.54))),
                    ("mix".into(), n(rng.range(0.32, 0.48))),
                ]),
                ..Device::default()
            },
            _ => {
                let mat = EROSION_MATS[(rng.next_u64() as usize) % EROSION_MATS.len()];
                Device {
                    name: Some("mutated_erosion".into()),
                    kind: "erosion".into(),
                    params: BTreeMap::from([
                        ("material".into(), c(mat)),
                        ("age".into(), n(rng.range(0.30, 0.58))),
                        ("mix".into(), n(rng.range(0.28, 0.44))),
                    ]),
                    ..Device::default()
                }
            }
        };
        let label_fx = fx.kind.clone();
        track.fx.push(fx);
        summary_bits.push(format!("{target_name} +{label_fx}"));
    }

    project.alive = round2((project.alive.max(0.26) + 0.14).clamp(0.32, 0.82));
    project.warp = round2((project.warp.max(0.36) + 0.14).clamp(0.44, 0.88));
    project.field_gravity = round2((project.field_gravity.max(0.34) + 0.14).clamp(0.40, 0.86));

    if track_names.len() >= 2 {
        let a_idx = (rng.next_u64() as usize) % track_names.len();
        let mut b_idx = (rng.next_u64() as usize) % track_names.len();
        if b_idx == a_idx {
            b_idx = (a_idx + 1) % track_names.len();
        }
        let a = track_names[a_idx].clone();
        let b = track_names[b_idx].clone();
        let sw = rng.range(0.38, 0.78);
        let cw = rng.range(0.28, 0.68);
        if let Some(existing) = project
            .links
            .iter_mut()
            .find(|l| (l.from == a && l.to == b) || (l.from == b && l.to == a))
        {
            existing.sound_warp = sw;
            existing.cadence_warp = cw;
            existing.bidirectional = true;
        } else {
            project.links.push(WarpLink {
                from: a.clone(),
                to: b.clone(),
                sound_warp: sw,
                cadence_warp: cw,
                bidirectional: true,
            });
        }
        summary_bits.push(format!("STFT {a} ↔ {b}"));
    }

    if summary_bits.is_empty() {
        format!(
            "Parallel Universum: Alive {:.0}% · Warp {:.0}%",
            project.alive * 100.0,
            project.warp * 100.0
        )
    } else {
        summary_bits.truncate(3);
        format!("Parallel Universum: {}", summary_bits.join(" · "))
    }
}

/// Blend 1..N Songkits into `project`, pulling only the toggled influence layers from each kit,
/// and optionally connecting blended tracks with live STFT Field Cross-Warp links + Neural Alchemy.
pub fn blend_songkits(
    project: &mut Project,
    slots: &[(SongKitId, InfluenceLayers)],
    auto_field_warp: bool,
) -> SongKitBlendReport {
    blend_songkits_with_options(
        project,
        slots,
        &SongKitBlendOptions {
            auto_field_warp,
            weirdness: if auto_field_warp { 0.45 } else { 0.0 },
            own_sound_dna: None,
            osho_threshold: auto_field_warp,
        },
    )
}

/// Full-control Songkit blender supporting `weirdness` (0% faithful ↔ 100% parallel universe),
/// bespoke per-Songkit Neural Alchemy textures, optional user-sound DNA corner grafting, and
/// an Osho-style breathing silence/threshold moment on the Tide wave.
pub fn blend_songkits_with_options(
    project: &mut Project,
    slots: &[(SongKitId, InfluenceLayers)],
    options: &SongKitBlendOptions,
) -> SongKitBlendReport {
    let auto_field_warp = options.auto_field_warp;
    let weirdness = if options.weirdness.is_finite() {
        options.weirdness.clamp(0.0, 1.0)
    } else {
        0.45
    };
    let valid_own_dna = options
        .own_sound_dna
        .as_deref()
        .filter(|s| project.sounds.contains_key(*s));
    let mut added = Vec::new();
    let mut portal_pairs: Vec<(String, String)> = Vec::new();
    let mut portal_names: Vec<String> = Vec::new();
    let mut arya_prompts = Vec::new();

    // Pass 0: resolve target key & tempo up-front from the first slot with `key_tempo` enabled
    // so EVERY other slot (even slot 0 if slot 1 owns `key_tempo`!) transposes cleanly into it!
    let mut key_owner_slot: Option<usize> = None;
    for (slot_idx, &(kit_id, layers)) in slots.iter().enumerate() {
        if layers.any() && layers.key_tempo {
            let prof = profile(kit_id);
            project.tempo_bpm = prof.tempo_bpm;
            project.key = prof.key.into();
            project.alive = project.alive.max(0.28);
            key_owner_slot = Some(slot_idx);
            break;
        }
    }

    for (slot_idx, &(kit_id, layers)) in slots.iter().enumerate() {
        if !layers.any() {
            continue;
        }
        let prof = profile(kit_id);
        let start_added = added.len();
        for &p in prof.arya_lyria_prompts {
            arya_prompts.push(format!("[{} - {}] {}", prof.artist, prof.title, p));
        }

        let x_base = 0.22 + (slot_idx as f64 * 0.26) % 0.56;
        let y_base = 0.30 + (slot_idx as f64 * 0.22) % 0.44;

        match kit_id {
            SongKitId::KingCrimsonDiscipline => discipline::add(project, layers, &mut added),
            SongKitId::HendrixLittleWing => {
                if layers.lead_neural || layers.harmony || layers.vocal_dna || layers.hooks_fx {
                    // Authentic Neural Stratocaster neck+middle double-stops & chord embellishments
                    let guitar = Device {
                        kind: "guitar".into(),
                        params: BTreeMap::from([
                            ("style".into(), c("midwest_emo")),
                            ("voicing".into(), c("single")),
                            ("pick_pos".into(), n(0.24)),
                            ("twang".into(), n(0.74)),
                            ("ring".into(), n(0.62)),
                            ("damping".into(), n(0.22)),
                            ("body_res".into(), n(0.56)),
                            ("decay_ms".into(), n(3100.0)),
                            ("cutoff_hz".into(), n(11200.0)),
                            ("stereo_width".into(), n(0.32)),
                            ("grit".into(), n(0.14)),
                        ]),
                        ..Device::default()
                    };
                    let amp = Device {
                        name: Some("hendrix_plexi".into()),
                        kind: "neural_amp".into(),
                        model_a: Some("boutique_tube".into()),
                        model_b: Some("tweed_grit".into()),
                        params: BTreeMap::from([
                            ("input_db".into(), n(4.4)),
                            ("morph".into(), n(0.46)),
                            ("route".into(), c("parallel")),
                            ("sag".into(), n(0.42)),
                            ("cabinet".into(), c("open_1x12")),
                            ("tone".into(), n(0.18)),
                            ("output_db".into(), n(-2.4)),
                            ("mix".into(), n(1.0)),
                        ]),
                        ..Device::default()
                    };
                    let univibe = Device {
                        name: Some("univibe".into()),
                        kind: "modulation".into(),
                        params: BTreeMap::from([
                            ("mode".into(), c("chorus")),
                            ("rate_hz".into(), n(0.85)),
                            ("depth".into(), n(0.42)),
                            ("mix".into(), n(0.36)),
                        ]),
                        ..Device::default()
                    };
                    let verb = Device {
                        name: Some("plate".into()),
                        kind: "reverb".into(),
                        params: BTreeMap::from([
                            ("size".into(), n(0.58)),
                            ("damping".into(), n(0.38)),
                            ("mix".into(), n(0.24)),
                        ]),
                        ..Device::default()
                    };
                    // Em -> G -> Am -> Em -> Bm -> Bb -> Am -> C -> G -> F -> C -> D style double-stops!
                    let notes = "\
0.00  E3  1.80  0.84
0.00  B3  1.40  0.76
0.75  E4  0.80  0.78
1.25  G4  0.70  0.82
2.00  G3  1.70  0.84
2.00  D4  1.40  0.74
2.75  A4  0.55  0.80
3.25  B4  0.65  0.84
4.00  A3  1.80  0.86
4.00  E4  1.45  0.78
4.75  G4  0.65  0.76
5.50  E4  0.65  0.72
6.00  E3  1.60  0.82
6.00  G4  1.20  0.76
6.75  F#4 0.55  0.72
7.25  E4  0.65  0.74
8.00  B3  1.50  0.82
8.00  F#4 1.30  0.76
9.50  A#3 0.50  0.74
10.00 A3  1.70  0.84
10.00 C4  1.50  0.76
11.00 G4  0.85  0.80
12.00 C3  1.60  0.84
12.00 E4  1.30  0.76
13.50 G3  1.10  0.80
14.50 F3  1.35  0.82
15.00 A3  0.90  0.78
";
                    let tr = Track {
                        gain_db: -5.5,
                        chaos: Some(0.18),
                        tide_follow: Some(0.45),
                        field_x: Some(x_base),
                        field_y: Some(y_base),
                        instrument: Some(guitar),
                        fx: vec![amp, univibe, verb],
                        clips: clip32(notes, 16.0),
                        ..Track::default()
                    };
                    added.push(push_track(project, "hendrix_strat", tr));
                }
                if layers.rhythm {
                    let kit = Device {
                        kind: "kit".into(),
                        params: BTreeMap::from([
                            ("style".into(), c("midwest_emo")),
                            ("punch".into(), n(0.58)),
                            ("room".into(), n(0.42)),
                            ("neural_morph".into(), n(0.30)),
                        ]),
                        ..Device::default()
                    };
                    let notes = "\
0.00  36  0.30  0.82
1.00  42  0.20  0.55
2.00  38  0.30  0.78
2.50  42  0.20  0.52
3.50  36  0.25  0.72
4.00  36  0.30  0.84
5.00  42  0.20  0.56
6.00  38  0.35  0.80
7.25  38  0.20  0.48
7.50  46  0.35  0.64
";
                    added.push(push_track(
                        project,
                        "hendrix_drums",
                        Track {
                            gain_db: -7.5,
                            chaos: Some(0.15),
                            field_x: Some(0.18),
                            field_y: Some(0.76),
                            instrument: Some(kit),
                            clips: clip32(notes, 8.0),
                            ..Track::default()
                        },
                    ));
                }
            }

            SongKitId::MilesDavisModal => {
                if layers.lead_neural || layers.vocal_dna || layers.hooks_fx {
                    // Neural Harmon-Mute Trumpet + Authentic Miles Microtonal Blue-Third Intonation!
                    let horn = Device {
                        kind: "chimera".into(),
                        corners: vec![
                            "vapor_brass".into(),
                            "breath_voice".into(),
                            "bronze_reed".into(),
                            "bansuri_flute".into(),
                        ],
                        params: BTreeMap::from([
                            ("morph_x".into(), n(0.24)),
                            ("morph_y".into(), n(0.32)),
                            ("orbit_shape".into(), c("drift")),
                            ("orbit_depth".into(), n(0.18)),
                            ("orbit_rate_hz".into(), n(0.14)),
                            ("breath".into(), n(0.34)),
                            ("formant_shift".into(), n(0.22)),
                            ("glide_ms".into(), n(55.0)),
                            ("attack_ms".into(), n(38.0)),
                            ("release_ms".into(), n(420.0)),
                        ]),
                        ..Device::default()
                    };
                    let mute_amp = Device {
                        name: Some("harmon_mute".into()),
                        kind: "neural_amp".into(),
                        model_a: Some("tape_console".into()),
                        model_b: Some("boutique_tube".into()),
                        params: BTreeMap::from([
                            ("input_db".into(), n(2.5)),
                            ("morph".into(), n(0.35)),
                            ("sag".into(), n(0.22)),
                            ("cabinet".into(), c("tiny_radio")),
                            ("tone".into(), n(0.12)),
                            ("output_db".into(), n(-1.5)),
                            ("mix".into(), n(0.78)),
                        ]),
                        ..Device::default()
                    };
                    let mem = Device {
                        name: Some("miles_space".into()),
                        kind: "memory".into(),
                        params: BTreeMap::from([
                            ("forgetting".into(), n(0.44)),
                            ("vividness".into(), n(0.68)),
                            ("drift_cents".into(), n(6.0)),
                            ("span_ms".into(), n(680.0)),
                            ("mix".into(), n(0.26)),
                        ]),
                        ..Device::default()
                    };
                    // Sparse behind-the-beat Miles phrasing: deliberate -28c blue thirds & Osho space!
                    let notes = "\
0.62  A4      1.45  0.74
2.18  C5-14c  0.90  0.66
3.24  F4-28c  1.85  0.70
7.68  E4      0.85  0.64
8.65  D4      2.20  0.72
12.14 A4-10c  1.25  0.76
13.62 G4      0.75  0.62
14.48 F4-28c  1.35  0.68
";
                    added.push(push_track(
                        project,
                        "miles_trumpet",
                        Track {
                            gain_db: -5.2,
                            chaos: Some(0.26),
                            tide_follow: Some(0.55),
                            field_x: Some(0.68),
                            field_y: Some(0.34),
                            field_orbit: 0.14,
                            instrument: Some(horn),
                            fx: vec![mute_amp, mem],
                            clips: clip32(notes, 16.0),
                            ..Track::default()
                        },
                    ));
                }
                if layers.harmony {
                    // So What Dorian modal Rhodes/Piano voicings (stack of 4ths + major 3rd)
                    let pad = Device {
                        kind: "chimera".into(),
                        corners: vec![
                            "sadness_piano".into(),
                            "lovers_pad".into(),
                            "sub_organ".into(),
                            "bowed_glass".into(),
                        ],
                        params: BTreeMap::from([
                            ("morph_x".into(), n(0.28)),
                            ("morph_y".into(), n(0.22)),
                            ("attack_ms".into(), n(45.0)),
                            ("release_ms".into(), n(900.0)),
                        ]),
                        ..Device::default()
                    };
                    let notes = "\
0.00  D3  3.20  0.68
0.00  G3  3.20  0.62
0.00  C4  3.20  0.60
0.00  F4  3.20  0.58
0.00  A4  3.20  0.56
4.00  E3  1.80  0.64
4.00  A3  1.80  0.60
4.00  D4  1.80  0.58
8.00  D3  3.50  0.66
8.00  G3  3.50  0.60
8.00  C4  3.50  0.58
8.00  F4  3.50  0.56
";
                    added.push(push_track(
                        project,
                        "miles_voicings",
                        Track {
                            gain_db: -9.5,
                            chaos: Some(0.22),
                            field_x: Some(0.45),
                            field_y: Some(0.65),
                            instrument: Some(pad),
                            clips: clip32(notes, 16.0),
                            ..Track::default()
                        },
                    ));
                }
                if layers.rhythm {
                    // Silky late-night jazz brush snare & ride-bell spang-a-lang swing!
                    let kit = Device {
                        kind: "kit".into(),
                        params: BTreeMap::from([
                            ("style".into(), c("midwest_emo")),
                            ("punch".into(), n(0.42)),
                            ("room".into(), n(0.38)),
                            ("snare_wire".into(), n(0.68)),
                            ("neural_morph".into(), n(0.24)),
                        ]),
                        ..Device::default()
                    };
                    let notes = "\
0.00  51  0.40  0.66
1.00  53  0.35  0.72
1.00  44  0.18  0.54
1.66  51  0.28  0.58
2.00  40  0.45  0.62
3.00  53  0.35  0.74
3.00  44  0.18  0.54
3.66  51  0.28  0.60
";
                    added.push(push_track(
                        project,
                        "miles_brushes",
                        Track {
                            gain_db: -8.5,
                            chaos: Some(0.18),
                            field_x: Some(0.22),
                            field_y: Some(0.74),
                            instrument: Some(kit),
                            clips: clip32(notes, 4.0),
                            ..Track::default()
                        },
                    ));
                }
            }

            SongKitId::NirvanaKurt => {
                if layers.vocal_dna || layers.lead_neural {
                    // Kurt Cobain Distilled Vocal DNA: raspy baritone-to-shred neural vocal chain!
                    let kurt_vox = Device {
                        kind: "chimera".into(),
                        corners: vec![
                            "throat_choir".into(),
                            "breath_voice".into(),
                            "electric_bow".into(),
                            "midwest_guitar".into(),
                        ],
                        params: BTreeMap::from([
                            ("morph_x".into(), n(0.32)),
                            ("morph_y".into(), n(0.38)),
                            ("orbit_shape".into(), c("chaos")),
                            ("orbit_depth".into(), n(0.26)),
                            ("orbit_rate_hz".into(), n(0.42)),
                            ("formant_shift".into(), n(-0.18)),
                            ("breath".into(), n(0.48)),
                            ("mutate".into(), n(0.22)),
                            ("glide_ms".into(), n(48.0)),
                            ("attack_ms".into(), n(24.0)),
                            ("release_ms".into(), n(260.0)),
                        ]),
                        ..Device::default()
                    };
                    let rasp_amp = Device {
                        name: Some("kurt_grit".into()),
                        kind: "neural_amp".into(),
                        model_a: Some("tweed_grit".into()),
                        model_b: Some("broken_silicon".into()),
                        params: BTreeMap::from([
                            ("input_db".into(), n(5.8)),
                            ("morph".into(), n(0.34)),
                            ("route".into(), c("parallel")),
                            ("sag".into(), n(0.44)),
                            ("cabinet".into(), c("open_1x12")),
                            ("tone".into(), n(0.14)),
                            ("output_db".into(), n(-3.2)),
                            ("mix".into(), n(0.82)),
                        ]),
                        ..Device::default()
                    };
                    let slap = Device {
                        name: Some("kurt_slap".into()),
                        kind: "delay".into(),
                        params: BTreeMap::from([
                            ("time_ms".into(), n(118.0)),
                            ("feedback".into(), n(0.24)),
                            ("mix".into(), n(0.22)),
                        ]),
                        ..Device::default()
                    };
                    let notes = "\
0.00  F3      1.35  0.84
1.50  G#3-18c 1.25  0.88
3.00  G3      0.90  0.78
4.00  F3      1.60  0.92
6.00  C4-12c  1.75  0.96
8.00  A#3     1.40  0.90
9.50  G#3-18c 1.30  0.86
11.00 G3      0.90  0.80
12.00 F3      2.80  0.94
";
                    added.push(push_track(
                        project,
                        "kurt_vocal_dna",
                        Track {
                            gain_db: -6.2,
                            chaos: Some(0.34),
                            tide_follow: Some(0.75),
                            field_x: Some(0.58),
                            field_y: Some(0.38),
                            instrument: Some(kurt_vox),
                            fx: vec![rasp_amp, slap],
                            clips: clip32(notes, 16.0),
                            ..Track::default()
                        },
                    ));
                }
                if layers.harmony || layers.hooks_fx {
                    // Grunge Quiet-Chorus -> Loud-Fuzz guitar
                    let guitar = Device {
                        kind: "guitar".into(),
                        params: BTreeMap::from([
                            ("style".into(), c("emo_drive")),
                            ("voicing".into(), c("overtone_wall")),
                            ("strum_ms".into(), n(14.0)),
                            ("grit".into(), n(0.22)),
                            ("stereo_width".into(), n(0.24)),
                        ]),
                        ..Device::default()
                    };
                    let fuzz = Device {
                        name: Some("seattle_fuzz".into()),
                        kind: "neural_amp".into(),
                        model_a: Some("high_gain_wavenet".into()),
                        model_b: Some("sub_fuzz".into()),
                        params: BTreeMap::from([
                            ("input_db".into(), n(5.5)),
                            ("morph".into(), n(0.45)),
                            ("sag".into(), n(0.38)),
                            ("cabinet".into(), c("vintage_4x12")),
                            ("output_db".into(), n(-4.0)),
                            ("mix".into(), n(1.0)),
                        ]),
                        ..Device::default()
                    };
                    let chorus = Device {
                        name: Some("small_clone".into()),
                        kind: "modulation".into(),
                        params: BTreeMap::from([
                            ("mode".into(), c("chorus")),
                            ("rate_hz".into(), n(0.65)),
                            ("depth".into(), n(0.55)),
                            ("mix".into(), n(0.34)),
                        ]),
                        ..Device::default()
                    };
                    let notes = "\
0.00  F2  1.80  0.88
2.00  A#2 1.80  0.86
4.00  G#2 1.80  0.90
6.00  C#2 1.80  0.88
";
                    added.push(push_track(
                        project,
                        "nirvana_grunge",
                        Track {
                            gain_db: -7.2,
                            chaos: Some(0.22),
                            field_x: Some(0.24),
                            field_y: Some(0.52),
                            instrument: Some(guitar),
                            fx: vec![chorus, fuzz],
                            clips: clip32(notes, 8.0),
                            ..Track::default()
                        },
                    ));
                }
                if layers.rhythm {
                    // Explosive Dave Grohl Seattle grunge drum groove (heavy kick, crack snare, open hats)
                    let kit = Device {
                        kind: "kit".into(),
                        params: BTreeMap::from([
                            ("style".into(), c("midwest_emo")),
                            ("punch".into(), n(0.86)),
                            ("room".into(), n(0.54)),
                            ("snare_wire".into(), n(0.64)),
                            ("neural_morph".into(), n(0.26)),
                        ]),
                        ..Device::default()
                    };
                    let notes = "\
0.00  36  0.30  0.96
0.00  49  0.55  0.80
0.50  36  0.25  0.84
1.00  38  0.30  0.96
1.50  46  0.30  0.76
2.00  36  0.30  0.94
2.50  36  0.25  0.88
2.75  38  0.20  0.68
3.00  38  0.32  0.98
3.50  46  0.30  0.82
";
                    added.push(push_track(
                        project,
                        "nirvana_drums",
                        Track {
                            gain_db: -6.4,
                            chaos: Some(0.18),
                            field_x: Some(0.20),
                            field_y: Some(0.78),
                            instrument: Some(kit),
                            clips: clip32(notes, 4.0),
                            ..Track::default()
                        },
                    ));
                }
            }

            SongKitId::AviciiHooks => {
                if layers.hooks_fx || layers.lead_neural || layers.vocal_dna {
                    // Distilled Hook Theory: iconic syncopated 3-3-2 dotted-8th pentatonic call-and-response!
                    let lead = Device {
                        kind: "chimera".into(),
                        corners: vec![
                            "imagine_saw".into(),
                            "sadness_piano".into(),
                            "midwest_guitar".into(),
                            "ice_marimba".into(),
                        ],
                        params: BTreeMap::from([
                            ("morph_x".into(), n(0.22)),
                            ("morph_y".into(), n(0.18)),
                            ("attack_ms".into(), n(6.0)),
                            ("release_ms".into(), n(240.0)),
                            ("glide_ms".into(), n(18.0)),
                        ]),
                        ..Device::default()
                    };
                    let reverb = Device {
                        name: Some("festival_hall".into()),
                        kind: "reverb".into(),
                        params: BTreeMap::from([
                            ("size".into(), n(0.76)),
                            ("damping".into(), n(0.32)),
                            ("mix".into(), n(0.28)),
                        ]),
                        ..Device::default()
                    };
                    // Syncopated 3-3-2 Hook Theory motif over Bm - G - D - A (D major pentatonic lift!)
                    let notes = "\
0.00  F#5 0.65  0.88
0.75  E5  0.65  0.84
1.50  D5  0.85  0.90
2.50  A4  0.45  0.78
3.00  B4  0.85  0.86
4.00  D5  0.65  0.88
4.75  E5  0.65  0.86
5.50  F#5 0.90  0.92
6.50  A5  0.65  0.94
7.25  F#5 0.65  0.84
8.00  F#5 0.65  0.88
8.75  E5  0.65  0.84
9.50  D5  0.85  0.90
10.50 E5  0.45  0.82
11.00 F#5 0.85  0.88
12.00 E5  0.65  0.86
12.75 D5  0.65  0.84
13.50 B4  1.25  0.88
15.00 A4  0.85  0.82
";
                    added.push(push_track(
                        project,
                        "avicii_hook",
                        Track {
                            gain_db: -6.0,
                            chaos: Some(0.14),
                            tide_follow: Some(0.40),
                            field_x: Some(0.72),
                            field_y: Some(0.30),
                            instrument: Some(lead),
                            fx: vec![reverb],
                            clips: clip32(notes, 16.0),
                            ..Track::default()
                        },
                    ));
                }
                if layers.harmony {
                    let folk = Device {
                        kind: "guitar".into(),
                        params: BTreeMap::from([
                            ("style".into(), c("midwest_emo")),
                            ("voicing".into(), c("daeac_add9")),
                            ("strum_ms".into(), n(22.0)),
                            ("twang".into(), n(0.68)),
                            ("ring".into(), n(0.48)),
                        ]),
                        ..Device::default()
                    };
                    let notes = "\
0.00  B2  1.80  0.82
2.00  G2  1.80  0.84
4.00  D3  1.80  0.86
6.00  A2  1.80  0.82
";
                    added.push(push_track(
                        project,
                        "avicii_chords",
                        Track {
                            gain_db: -8.0,
                            chaos: Some(0.12),
                            field_x: Some(0.36),
                            field_y: Some(0.54),
                            instrument: Some(folk),
                            clips: clip32(notes, 8.0),
                            ..Track::default()
                        },
                    ));
                }
                if layers.rhythm {
                    let kit = Device {
                        kind: "kit".into(),
                        params: BTreeMap::from([
                            ("style".into(), c("imagine_lovers")),
                            ("punch".into(), n(0.78)),
                            ("room".into(), n(0.28)),
                            ("neural_morph".into(), n(0.22)),
                        ]),
                        ..Device::default()
                    };
                    let notes = "\
0.00  36  0.25  0.92
0.50  42  0.15  0.55
1.00  36  0.25  0.88
1.00  39  0.25  0.82
1.50  46  0.30  0.65
2.00  36  0.25  0.92
2.50  42  0.15  0.55
3.00  36  0.25  0.88
3.00  38  0.25  0.84
3.50  46  0.30  0.68
";
                    added.push(push_track(
                        project,
                        "avicii_pulse",
                        Track {
                            gain_db: -6.8,
                            field_x: Some(0.20),
                            field_y: Some(0.78),
                            instrument: Some(kit),
                            clips: clip32(notes, 4.0),
                            ..Track::default()
                        },
                    ));
                }
            }

            SongKitId::ShpongleStarBanner | SongKitId::ShpongleElation => {
                let is_elation = kit_id == SongKitId::ShpongleElation;
                if layers.lead_neural || layers.vocal_dna {
                    let bansuri = Device {
                        kind: "bansuri".into(),
                        params: BTreeMap::from([
                            ("style".into(), c("bansuri")),
                            ("breath".into(), n(0.42)),
                            ("chiff".into(), n(0.52)),
                            ("meend_ms".into(), n(if is_elation { 95.0 } else { 155.0 })),
                            ("vibrato_depth".into(), n(0.40)),
                            ("overblow".into(), n(0.44)),
                            ("warmth".into(), n(0.62)),
                        ]),
                        ..Device::default()
                    };
                    let gravity = Device {
                        name: Some("shpongle_orbit".into()),
                        kind: "gravity".into(),
                        params: BTreeMap::from([
                            ("mass".into(), n(0.52)),
                            ("orbit".into(), n(0.58)),
                            ("mix".into(), n(0.34)),
                        ]),
                        ..Device::default()
                    };
                    let mem = Device {
                        name: Some("psy_memory".into()),
                        kind: "memory".into(),
                        params: BTreeMap::from([
                            ("forgetting".into(), n(0.36)),
                            ("vividness".into(), n(0.76)),
                            ("drift_cents".into(), n(14.0)),
                            ("span_ms".into(), n(520.0)),
                            ("mix".into(), n(0.32)),
                        ]),
                        ..Device::default()
                    };
                    let notes = if is_elation {
                        "\
0.00  G4  1.20  0.82
1.05  A4  1.10  0.86
2.00  B4  1.40  0.88
3.30  D5  1.30  0.90
4.50  C5  0.90  0.80
5.30  B4  1.20  0.82
6.40  G4  1.40  0.78
"
                    } else {
                        "\
0.00  D4      2.20  0.78
2.05  F4-12c  1.80  0.84
3.70  A4      2.10  0.86
6.00  G4      1.60  0.76
7.45  E4      1.80  0.80
10.00 D5      2.40  0.88
12.20 C5      1.70  0.82
13.80 A4      2.00  0.78
"
                    };
                    added.push(push_track(
                        project,
                        if is_elation {
                            "elation_flute"
                        } else {
                            "shpongle_bansuri"
                        },
                        Track {
                            gain_db: -5.8,
                            chaos: Some(0.44),
                            tide_follow: Some(0.65),
                            field_x: Some(0.66),
                            field_y: Some(0.32),
                            field_orbit: 0.28,
                            instrument: Some(bansuri),
                            fx: vec![gravity, mem],
                            clips: clip32(notes, if is_elation { 8.0 } else { 16.0 }),
                            ..Track::default()
                        },
                    ));
                }
                if layers.rhythm {
                    // Authentic Indian Tabla Bayan/Dayan + Ghatam + Kala mycelium psychedelic percussion!
                    let kit = Device {
                        kind: "kit".into(),
                        params: BTreeMap::from([
                            (
                                "style".into(),
                                c(if is_elation {
                                    "psy_shpongle"
                                } else {
                                    "indian_sacred"
                                }),
                            ),
                            ("punch".into(), n(0.70)),
                            ("room".into(), n(0.38)),
                            ("neural_morph".into(), n(0.64)),
                        ]),
                        ..Device::default()
                    };
                    let notes = "\
0.00  58  0.40  0.88
0.50  60  0.25  0.72
1.00  63  0.25  0.68
1.50  60  0.25  0.76
2.00  58  0.40  0.82
2.25  66  0.20  0.62
2.75  62  0.30  0.78
3.25  67  0.25  0.64
3.50  64  0.30  0.84
";
                    added.push(push_track(
                        project,
                        if is_elation {
                            "elation_tabla"
                        } else {
                            "shpongle_tabla"
                        },
                        Track {
                            gain_db: -6.5,
                            chaos: Some(0.38),
                            field_x: Some(0.28),
                            field_y: Some(0.72),
                            field_orbit: 0.20,
                            instrument: Some(kit),
                            clips: clip32(notes, 4.0),
                            ..Track::default()
                        },
                    ));
                }
                if layers.harmony || layers.hooks_fx {
                    let kala = Device {
                        kind: "kala".into(),
                        params: BTreeMap::from([
                            (
                                "law".into(),
                                c(if is_elation { "weave" } else { "mycelium" }),
                            ),
                            (
                                "matter".into(),
                                c(if is_elation { "water" } else { "skin" }),
                            ),
                            ("autonomous".into(), n(1.0)),
                            ("density".into(), n(0.46)),
                            ("tension".into(), n(0.42)),
                            ("alive".into(), n(0.62)),
                        ]),
                        ..Device::default()
                    };
                    added.push(push_track(
                        project,
                        "shpongle_kala",
                        Track {
                            gain_db: -10.5,
                            chaos: Some(0.55),
                            tide_follow: Some(0.50),
                            field_x: Some(0.48),
                            field_y: Some(0.58),
                            field_orbit: 0.32,
                            instrument: Some(kala),
                            ..Track::default()
                        },
                    ));
                }
            }

            SongKitId::InfectedMushroom => {
                if layers.lead_neural || layers.hooks_fx || layers.harmony || layers.vocal_dna {
                    // Acid + RingCross Neural Guitar/Synth stabs + Mirror Antimatter!
                    let synth = Device {
                        kind: "synth".into(),
                        params: BTreeMap::from([
                            ("wave_a".into(), c("saw")),
                            ("wave_b".into(), c("pulse")),
                            ("osc_mix".into(), n(0.55)),
                            ("cutoff_hz".into(), n(1850.0)),
                            ("resonance".into(), n(4.2)),
                            ("attack_ms".into(), n(3.0)),
                            ("decay_ms".into(), n(120.0)),
                            ("sustain".into(), n(0.28)),
                            ("release_ms".into(), n(90.0)),
                        ]),
                        ..Device::default()
                    };
                    let ring_amp = Device {
                        name: Some("psy_neural".into()),
                        kind: "neural_amp".into(),
                        model_a: Some("high_gain_wavenet".into()),
                        model_b: Some("broken_silicon".into()),
                        params: BTreeMap::from([
                            ("input_db".into(), n(5.0)),
                            ("morph".into(), n(0.35)),
                            ("route".into(), c("ring_cross")),
                            ("mutate".into(), n(0.18)),
                            ("cabinet".into(), c("vintage_4x12")),
                            ("output_db".into(), n(-4.5)),
                            ("mix".into(), n(0.75)),
                        ]),
                        ..Device::default()
                    };
                    let mirror = Device {
                        name: Some("psy_mirror".into()),
                        kind: "mirror".into(),
                        params: BTreeMap::from([
                            ("fold_ms".into(), n(180.0)),
                            ("sensitivity".into(), n(0.70)),
                            ("antimatter".into(), n(0.32)),
                            ("mix".into(), n(0.28)),
                        ]),
                        ..Device::default()
                    };
                    // Rolling F Phrygian Dominant 16th psy-bass/acid motif
                    let notes = "\
0.25  F2  0.18  0.88
0.50  F2  0.18  0.80
0.75  F2  0.18  0.86
1.25  F#2 0.18  0.90
1.50  F2  0.18  0.80
1.75  A2  0.18  0.86
2.25  F2  0.18  0.88
2.50  F2  0.18  0.80
2.75  C3  0.18  0.92
3.25  A#2 0.18  0.86
3.50  A2  0.18  0.82
3.75  F#2 0.18  0.90
";
                    added.push(push_track(
                        project,
                        "infected_acid",
                        Track {
                            gain_db: -6.8,
                            chaos: Some(0.36),
                            tide_follow: Some(0.72),
                            field_x: Some(0.74),
                            field_y: Some(0.46),
                            instrument: Some(synth),
                            fx: vec![ring_amp, mirror],
                            clips: clip32(notes, 4.0),
                            ..Track::default()
                        },
                    ));
                }
                if layers.rhythm {
                    let kit = Device {
                        kind: "kit".into(),
                        params: BTreeMap::from([
                            ("style".into(), c("psy_shpongle")),
                            ("punch".into(), n(0.88)),
                            ("neural_morph".into(), n(0.55)),
                        ]),
                        ..Device::default()
                    };
                    let notes = "\
0.00  36  0.22  0.96
0.50  42  0.12  0.58
1.00  36  0.22  0.92
1.00  39  0.20  0.82
1.50  63  0.18  0.70
2.00  36  0.22  0.96
2.50  42  0.12  0.62
3.00  36  0.22  0.92
3.00  38  0.22  0.86
3.75  58  0.22  0.76
";
                    added.push(push_track(
                        project,
                        "infected_drums",
                        Track {
                            gain_db: -6.2,
                            field_x: Some(0.20),
                            field_y: Some(0.80),
                            instrument: Some(kit),
                            clips: clip32(notes, 4.0),
                            ..Track::default()
                        },
                    ));
                }
            }

            SongKitId::BernsteinAdagio => {
                if layers.harmony || layers.lead_neural || layers.hooks_fx || layers.vocal_dna {
                    // Lush 4-voice bowed string lament with microtonal just-intonation suspensions!
                    let strings = Device {
                        kind: "chimera".into(),
                        corners: vec![
                            "bowed_glass".into(),
                            "electric_bow".into(),
                            "throat_choir".into(),
                            "sadness_piano".into(),
                        ],
                        params: BTreeMap::from([
                            ("morph_x".into(), n(0.38)),
                            ("morph_y".into(), n(0.28)),
                            ("orbit_shape".into(), c("drift")),
                            ("orbit_depth".into(), n(0.16)),
                            ("orbit_rate_hz".into(), n(0.08)),
                            ("attack_ms".into(), n(680.0)),
                            ("release_ms".into(), n(1600.0)),
                            ("glide_ms".into(), n(140.0)),
                        ]),
                        ..Device::default()
                    };
                    let hall = Device {
                        name: Some("symphony_hall".into()),
                        kind: "reverb".into(),
                        params: BTreeMap::from([
                            ("size".into(), n(0.88)),
                            ("damping".into(), n(0.42)),
                            ("mix".into(), n(0.42)),
                        ]),
                        ..Device::default()
                    };
                    // Iconic slow stepwise Bb minor Adagio suspension arch with pure-3rd micro-tuning!
                    let notes = "\
0.00  Bb2      7.80  0.62
0.00  F3+2c    7.80  0.58
0.00  Db4-14c  7.80  0.60
0.00  Bb4      3.80  0.68
4.00  C5       3.80  0.74
8.00  Ab2      7.80  0.64
8.00  Eb3+2c   7.80  0.60
8.00  C4-14c   7.80  0.62
8.00  Db5-14c  3.80  0.78
12.00 C5       3.80  0.72
";
                    added.push(push_track(
                        project,
                        "adagio_strings",
                        Track {
                            gain_db: -6.5,
                            chaos: Some(0.28),
                            tide_follow: Some(0.48),
                            field_x: Some(0.50),
                            field_y: Some(0.42),
                            field_orbit: 0.10,
                            instrument: Some(strings),
                            fx: vec![hall],
                            clips: clip32(notes, 16.0),
                            ..Track::default()
                        },
                    ));
                }
                if layers.rhythm {
                    // Deep orchestral contrabass pizzicato & distant concert-hall timpani pulse!
                    let timpani = Device {
                        kind: "kit".into(),
                        params: BTreeMap::from([
                            ("style".into(), c("naruto_taiko")),
                            ("punch".into(), n(0.42)),
                            ("taiko_depth".into(), n(0.78)),
                            ("room".into(), n(0.65)),
                            ("neural_morph".into(), n(0.20)),
                        ]),
                        ..Device::default()
                    };
                    let notes = "\
0.00  74  0.80  0.64
4.00  41  0.60  0.48
8.00  74  0.85  0.68
12.00 41  0.60  0.52
14.00 72  0.90  0.46
";
                    added.push(push_track(
                        project,
                        "adagio_timpani",
                        Track {
                            gain_db: -9.8,
                            chaos: Some(0.18),
                            field_x: Some(0.28),
                            field_y: Some(0.72),
                            instrument: Some(timpani),
                            clips: clip32(notes, 16.0),
                            ..Track::default()
                        },
                    ));
                }
            }

            SongKitId::CannonsHurricane => {
                if layers.harmony || layers.vocal_dna {
                    let haze = Device {
                        kind: "chimera".into(),
                        corners: vec![
                            "lovers_pad".into(),
                            "breath_voice".into(),
                            "sadness_piano".into(),
                            "midwest_guitar".into(),
                        ],
                        params: BTreeMap::from([
                            ("morph_x".into(), n(0.36)),
                            ("morph_y".into(), n(0.22)),
                            ("breath".into(), n(0.32)),
                            ("attack_ms".into(), n(160.0)),
                            ("release_ms".into(), n(900.0)),
                        ]),
                        ..Device::default()
                    };
                    let chorus = Device {
                        name: Some("velvet_chorus".into()),
                        kind: "modulation".into(),
                        params: BTreeMap::from([
                            ("mode".into(), c("chorus")),
                            ("rate_hz".into(), n(0.48)),
                            ("depth".into(), n(0.46)),
                            ("mix".into(), n(0.36)),
                        ]),
                        ..Device::default()
                    };
                    let notes = "\
0.00  F2  3.80  0.76
0.00  C3  3.80  0.70
0.00  E3  3.80  0.66
0.00  A3  3.80  0.64
4.00  G2  3.80  0.76
4.00  D3  3.80  0.70
4.00  E3  3.80  0.66
4.00  B3  3.80  0.64
8.00  A2  3.80  0.78
8.00  E3  3.80  0.72
8.00  G3  3.80  0.68
8.00  B3  3.80  0.66
12.00 E2  3.80  0.74
12.00 B2  3.80  0.68
12.00 D3  3.80  0.64
12.00 G3  3.80  0.62
";
                    added.push(push_track(
                        project,
                        "cannons_haze",
                        Track {
                            gain_db: -7.0,
                            chaos: Some(0.20),
                            field_x: Some(0.48),
                            field_y: Some(0.40),
                            instrument: Some(haze),
                            fx: vec![chorus],
                            clips: clip32(notes, 16.0),
                            ..Track::default()
                        },
                    ));
                }
                if layers.lead_neural || layers.hooks_fx {
                    let bass = Device {
                        kind: "synth".into(),
                        params: BTreeMap::from([
                            ("wave_a".into(), c("saw")),
                            ("wave_b".into(), c("triangle")),
                            ("osc_mix".into(), n(0.40)),
                            ("sub".into(), n(0.55)),
                            ("cutoff_hz".into(), n(820.0)),
                            ("resonance".into(), n(1.3)),
                            ("attack_ms".into(), n(8.0)),
                            ("decay_ms".into(), n(240.0)),
                            ("sustain".into(), n(0.45)),
                            ("release_ms".into(), n(140.0)),
                        ]),
                        ..Device::default()
                    };
                    let notes = "\
0.00  F2  0.45  0.84
0.50  F2  0.40  0.74
1.00  F2  0.45  0.80
1.50  F2  0.40  0.72
2.00  F2  0.45  0.82
3.00  E2  0.85  0.76
4.00  G2  0.45  0.84
4.50  G2  0.40  0.74
5.00  G2  0.45  0.80
6.00  G2  0.85  0.78
7.00  G2  0.85  0.74
8.00  A2  0.45  0.86
8.50  A2  0.40  0.76
9.00  A2  0.45  0.82
10.00 A2  0.85  0.80
12.00 E2  0.90  0.80
13.50 G2  0.90  0.76
15.00 E2  0.85  0.74
";
                    added.push(push_track(
                        project,
                        "cannons_bass",
                        Track {
                            gain_db: -6.5,
                            field_x: Some(0.28),
                            field_y: Some(0.62),
                            instrument: Some(bass),
                            clips: clip32(notes, 16.0),
                            ..Track::default()
                        },
                    ));
                }
                if layers.rhythm {
                    let kit = Device {
                        kind: "kit".into(),
                        params: BTreeMap::from([
                            ("style".into(), c("imagine_lovers")),
                            ("punch".into(), n(0.66)),
                            ("room".into(), n(0.36)),
                            ("neural_morph".into(), n(0.24)),
                        ]),
                        ..Device::default()
                    };
                    let notes = "\
0.00  36  0.25  0.86
0.50  42  0.15  0.50
1.00  39  0.25  0.74
1.50  42  0.15  0.52
2.00  36  0.25  0.84
2.50  46  0.30  0.58
3.00  38  0.28  0.78
3.50  42  0.15  0.52
";
                    added.push(push_track(
                        project,
                        "cannons_beat",
                        Track {
                            gain_db: -7.5,
                            field_x: Some(0.18),
                            field_y: Some(0.76),
                            instrument: Some(kit),
                            clips: clip32(notes, 4.0),
                            ..Track::default()
                        },
                    ));
                }
            }

            SongKitId::SpringsteenFire => {
                if layers.lead_neural || layers.harmony || layers.vocal_dna || layers.hooks_fx {
                    // Hypnotic palm-muted E major Stratocaster 8th-note pulse + warm slapback delay!
                    let guitar = Device {
                        kind: "guitar".into(),
                        params: BTreeMap::from([
                            ("style".into(), c("midwest_emo")),
                            ("voicing".into(), c("single")),
                            ("pick_pos".into(), n(0.26)),
                            ("twang".into(), n(0.54)),
                            ("damping".into(), n(0.68)),
                            ("decay_ms".into(), n(520.0)),
                            ("cutoff_hz".into(), n(5200.0)),
                            ("stereo_width".into(), n(0.22)),
                        ]),
                        ..Device::default()
                    };
                    let amp = Device {
                        name: Some("noir_tube".into()),
                        kind: "neural_amp".into(),
                        model_a: Some("boutique_tube".into()),
                        model_b: Some("tape_console".into()),
                        params: BTreeMap::from([
                            ("input_db".into(), n(1.8)),
                            ("morph".into(), n(0.35)),
                            ("cabinet".into(), c("open_1x12")),
                            ("output_db".into(), n(-2.0)),
                            ("mix".into(), n(1.0)),
                        ]),
                        ..Device::default()
                    };
                    let slap = Device {
                        name: Some("slapback".into()),
                        kind: "delay".into(),
                        params: BTreeMap::from([
                            ("time_ms".into(), n(132.0)),
                            ("feedback".into(), n(0.18)),
                            ("mix".into(), n(0.28)),
                        ]),
                        ..Device::default()
                    };
                    let notes = "\
0.00  E3  0.35  0.76
0.50  B3  0.35  0.64
1.00  E3  0.35  0.74
1.50  G#3 0.35  0.66
2.00  E3  0.35  0.76
2.50  B3  0.35  0.64
3.00  E3  0.35  0.72
3.50  G#3 0.35  0.66
4.00  C#3 0.35  0.76
4.50  G#3 0.35  0.64
5.00  C#3 0.35  0.74
5.50  E3  0.35  0.66
6.00  A2  0.35  0.76
6.50  E3  0.35  0.64
7.00  B2  0.35  0.74
7.50  F#3 0.35  0.66
";
                    added.push(push_track(
                        project,
                        "springsteen_pulse",
                        Track {
                            gain_db: -6.2,
                            chaos: Some(0.14),
                            field_x: Some(0.30),
                            field_y: Some(0.50),
                            instrument: Some(guitar),
                            fx: vec![amp, slap],
                            clips: clip32(notes, 8.0),
                            ..Track::default()
                        },
                    ));
                }
                if layers.rhythm {
                    let kit = Device {
                        kind: "kit".into(),
                        params: BTreeMap::from([
                            ("style".into(), c("midwest_emo")),
                            ("punch".into(), n(0.52)),
                            ("room".into(), n(0.45)),
                            ("neural_morph".into(), n(0.20)),
                        ]),
                        ..Device::default()
                    };
                    let notes = "\
0.00  36  0.30  0.76
1.00  37  0.20  0.66
2.00  36  0.30  0.72
2.50  36  0.25  0.62
3.00  37  0.20  0.68
";
                    added.push(push_track(
                        project,
                        "fire_heartbeat",
                        Track {
                            gain_db: -8.0,
                            field_x: Some(0.18),
                            field_y: Some(0.75),
                            instrument: Some(kit),
                            clips: clip32(notes, 4.0),
                            ..Track::default()
                        },
                    ));
                }
            }

            SongKitId::TearsForFears => {
                if layers.harmony || layers.hooks_fx || layers.lead_neural || layers.vocal_dna {
                    let juno = Device {
                        kind: "chimera".into(),
                        corners: vec![
                            "lovers_pad".into(),
                            "imagine_saw".into(),
                            "sadness_piano".into(),
                            "bowed_glass".into(),
                        ],
                        params: BTreeMap::from([
                            ("morph_x".into(), n(0.32)),
                            ("morph_y".into(), n(0.24)),
                            ("attack_ms".into(), n(85.0)),
                            ("release_ms".into(), n(820.0)),
                        ]),
                        ..Device::default()
                    };
                    let chorus = Device {
                        name: Some("artpop_chorus".into()),
                        kind: "modulation".into(),
                        params: BTreeMap::from([
                            ("mode".into(), c("chorus")),
                            ("rate_hz".into(), n(0.55)),
                            ("depth".into(), n(0.52)),
                            ("mix".into(), n(0.40)),
                        ]),
                        ..Device::default()
                    };
                    // Iconic D Mixolydian A/D <-> G/D widescreen shuttle!
                    let notes = "\
0.00  D3  3.80  0.76
0.00  A3  3.80  0.72
0.00  C#4 3.80  0.68
0.00  E4  3.80  0.66
4.00  D3  3.80  0.76
4.00  G3  3.80  0.72
4.00  B3  3.80  0.68
4.00  D4  3.80  0.66
";
                    added.push(push_track(
                        project,
                        "tff_widescreen",
                        Track {
                            gain_db: -7.5,
                            chaos: Some(0.18),
                            field_x: Some(0.56),
                            field_y: Some(0.44),
                            instrument: Some(juno),
                            fx: vec![chorus],
                            clips: clip32(notes, 8.0),
                            ..Track::default()
                        },
                    ));
                }
                if layers.rhythm {
                    // Iconic 80s gated-room snare & rolling 12/8 triplet shuffle groove!
                    let kit = Device {
                        kind: "kit".into(),
                        params: BTreeMap::from([
                            ("style".into(), c("imagine_lovers")),
                            ("punch".into(), n(0.76)),
                            ("room".into(), n(0.58)),
                            ("snare_wire".into(), n(0.62)),
                            ("neural_morph".into(), n(0.24)),
                        ]),
                        ..Device::default()
                    };
                    let notes = "\
0.00  36  0.30  0.90
0.66  42  0.18  0.58
1.00  38  0.32  0.92
1.66  42  0.18  0.60
2.00  36  0.30  0.88
2.66  36  0.24  0.82
3.00  38  0.32  0.94
3.66  46  0.26  0.68
";
                    added.push(push_track(
                        project,
                        "tff_shuffle",
                        Track {
                            gain_db: -6.8,
                            chaos: Some(0.16),
                            field_x: Some(0.22),
                            field_y: Some(0.76),
                            instrument: Some(kit),
                            clips: clip32(notes, 4.0),
                            ..Track::default()
                        },
                    ));
                }
            }

            SongKitId::BryanAdamsRun => {
                if layers.lead_neural || layers.harmony || layers.hooks_fx || layers.vocal_dna {
                    // Driving F#m suspended 16th-note arena-rock chugging arpeggio riff!
                    let guitar = Device {
                        kind: "guitar".into(),
                        params: BTreeMap::from([
                            ("style".into(), c("emo_drive")),
                            ("voicing".into(), c("single")),
                            ("pick_pos".into(), n(0.16)),
                            ("twang".into(), n(0.76)),
                            ("damping".into(), n(0.32)),
                            ("decay_ms".into(), n(1800.0)),
                            ("grit".into(), n(0.16)),
                            ("stereo_width".into(), n(0.28)),
                        ]),
                        ..Device::default()
                    };
                    let amp = Device {
                        name: Some("arena_stack".into()),
                        kind: "neural_amp".into(),
                        model_a: Some("tweed_grit".into()),
                        model_b: Some("high_gain_wavenet".into()),
                        params: BTreeMap::from([
                            ("input_db".into(), n(5.2)),
                            ("morph".into(), n(0.48)),
                            ("sag".into(), n(0.30)),
                            ("cabinet".into(), c("vintage_4x12")),
                            ("tone".into(), n(0.24)),
                            ("output_db".into(), n(-3.2)),
                            ("mix".into(), n(1.0)),
                        ]),
                        ..Device::default()
                    };
                    let notes = "\
0.00  F#3 0.45  0.88
0.50  C#4 0.45  0.82
1.00  F#4 0.45  0.86
1.50  A4  0.45  0.84
2.00  G#4 0.45  0.86
2.50  F#4 0.45  0.80
3.00  C#4 0.45  0.82
3.50  A3  0.45  0.78
4.00  A3  0.45  0.88
4.50  E4  0.45  0.82
5.00  A4  0.45  0.86
5.50  B4  0.45  0.84
6.00  E3  0.45  0.88
6.50  B3  0.45  0.82
7.00  E4  0.45  0.86
7.50  G#4 0.45  0.84
";
                    added.push(push_track(
                        project,
                        "adams_riff",
                        Track {
                            gain_db: -6.2,
                            chaos: Some(0.16),
                            field_x: Some(0.26),
                            field_y: Some(0.44),
                            instrument: Some(guitar),
                            fx: vec![amp],
                            clips: clip32(notes, 8.0),
                            ..Track::default()
                        },
                    ));
                }
                if layers.rhythm {
                    // Driving 80s arena-rock snare + hi-hat + crash pulse matching Run to You!
                    let kit = Device {
                        kind: "kit".into(),
                        params: BTreeMap::from([
                            ("style".into(), c("midwest_emo")),
                            ("punch".into(), n(0.76)),
                            ("room".into(), n(0.46)),
                            ("neural_morph".into(), n(0.24)),
                        ]),
                        ..Device::default()
                    };
                    let notes = "\
0.00  36  0.28  0.90
0.50  42  0.18  0.60
1.00  38  0.28  0.88
1.50  42  0.18  0.62
2.00  36  0.28  0.86
2.50  36  0.24  0.80
3.00  38  0.30  0.90
3.50  46  0.26  0.68
";
                    added.push(push_track(
                        project,
                        "adams_drums",
                        Track {
                            gain_db: -6.8,
                            field_x: Some(0.20),
                            field_y: Some(0.76),
                            instrument: Some(kit),
                            clips: clip32(notes, 4.0),
                            ..Track::default()
                        },
                    ));
                }
            }

            SongKitId::KlangkarussellGhostkeeper => {
                if layers.lead_neural || layers.harmony || layers.hooks_fx {
                    // Dusty felt-piano / ice-marimba hypnotic C minor melodic house ostinato
                    let keys = Device {
                        kind: "chimera".into(),
                        corners: vec![
                            "sadness_piano".into(),
                            "ice_marimba".into(),
                            "lovers_pad".into(),
                            "breath_voice".into(),
                        ],
                        params: BTreeMap::from([
                            ("morph_x".into(), n(0.26)),
                            ("morph_y".into(), n(0.20)),
                            ("attack_ms".into(), n(12.0)),
                            ("release_ms".into(), n(640.0)),
                        ]),
                        ..Device::default()
                    };
                    let moss = Device {
                        name: Some("ghost_moss".into()),
                        kind: "erosion".into(),
                        params: BTreeMap::from([
                            ("material".into(), c("moss")),
                            ("age".into(), n(0.34)),
                            ("mix".into(), n(0.24)),
                        ]),
                        ..Device::default()
                    };
                    let mem = Device {
                        name: Some("ghost_mem".into()),
                        kind: "memory".into(),
                        params: BTreeMap::from([
                            ("forgetting".into(), n(0.38)),
                            ("vividness".into(), n(0.72)),
                            ("drift_cents".into(), n(8.0)),
                            ("span_ms".into(), n(500.0)),
                            ("mix".into(), n(0.28)),
                        ]),
                        ..Device::default()
                    };
                    let notes = "\
0.00  C4  0.65  0.80
0.75  Eb4 0.65  0.76
1.50  G4  0.90  0.82
2.50  F4  0.65  0.74
3.25  Eb4 0.65  0.72
4.00  Ab3 0.65  0.80
4.75  C4  0.65  0.76
5.50  Eb4 0.90  0.82
6.50  D4  0.65  0.74
7.25  C4  0.65  0.72
";
                    added.push(push_track(
                        project,
                        "ghostkeeper_keys",
                        Track {
                            gain_db: -6.4,
                            chaos: Some(0.26),
                            tide_follow: Some(0.50),
                            field_x: Some(0.62),
                            field_y: Some(0.38),
                            instrument: Some(keys),
                            fx: vec![moss, mem],
                            clips: clip32(notes, 8.0),
                            ..Track::default()
                        },
                    ));
                }
                if layers.vocal_dna {
                    let vox = Device {
                        kind: "chimera".into(),
                        corners: vec![
                            "breath_voice".into(),
                            "throat_choir".into(),
                            "bowed_glass".into(),
                            "lovers_pad".into(),
                        ],
                        params: BTreeMap::from([
                            ("morph_x".into(), n(0.24)),
                            ("morph_y".into(), n(0.28)),
                            ("breath".into(), n(0.45)),
                            ("attack_ms".into(), n(420.0)),
                            ("release_ms".into(), n(1200.0)),
                        ]),
                        ..Device::default()
                    };
                    let notes = "\
0.00  G4  3.60  0.66
4.00  Eb4 3.60  0.64
8.00  F4  3.60  0.68
12.00 D4  3.60  0.62
";
                    added.push(push_track(
                        project,
                        "ghostkeeper_vox",
                        Track {
                            gain_db: -9.5,
                            chaos: Some(0.42),
                            field_x: Some(0.46),
                            field_y: Some(0.56),
                            instrument: Some(vox),
                            clips: clip32(notes, 16.0),
                            ..Track::default()
                        },
                    ));
                }
                if layers.rhythm {
                    let kit = Device {
                        kind: "kit".into(),
                        params: BTreeMap::from([
                            ("style".into(), c("neural_ritual")),
                            ("punch".into(), n(0.72)),
                            ("room".into(), n(0.34)),
                            ("neural_morph".into(), n(0.52)),
                        ]),
                        ..Device::default()
                    };
                    let notes = "\
0.00  36  0.25  0.88
0.50  67  0.15  0.48
1.00  36  0.25  0.84
1.00  37  0.20  0.72
1.50  42  0.15  0.54
2.00  36  0.25  0.88
2.50  66  0.20  0.56
3.00  36  0.25  0.84
3.00  39  0.22  0.76
3.50  42  0.15  0.54
";
                    added.push(push_track(
                        project,
                        "ghostkeeper_pulse",
                        Track {
                            gain_db: -6.8,
                            field_x: Some(0.22),
                            field_y: Some(0.78),
                            instrument: Some(kit),
                            clips: clip32(notes, 4.0),
                            ..Track::default()
                        },
                    ));
                }
            }

            SongKitId::ThieveryLaFemme => {
                if layers.harmony || layers.lead_neural {
                    // Jazzy Parisian Cm9 -> Fm9 -> Abmaj7 -> G7 velvet guitar + tape dub echo!
                    let guitar = Device {
                        kind: "guitar".into(),
                        params: BTreeMap::from([
                            ("style".into(), c("midwest_emo")),
                            ("voicing".into(), c("emo_m11")),
                            ("strum_ms".into(), n(34.0)),
                            ("pick_pos".into(), n(0.32)),
                            ("twang".into(), n(0.42)),
                            ("damping".into(), n(0.44)),
                            ("body_res".into(), n(0.62)),
                            ("cutoff_hz".into(), n(6800.0)),
                            ("stereo_width".into(), n(0.38)),
                        ]),
                        ..Device::default()
                    };
                    let tube = Device {
                        name: Some("paris_tube".into()),
                        kind: "neural_amp".into(),
                        model_a: Some("tape_console".into()),
                        model_b: Some("boutique_tube".into()),
                        params: BTreeMap::from([
                            ("input_db".into(), n(2.0)),
                            ("morph".into(), n(0.35)),
                            ("cabinet".into(), c("open_1x12")),
                            ("output_db".into(), n(-2.2)),
                            ("mix".into(), n(0.85)),
                        ]),
                        ..Device::default()
                    };
                    let dub_echo = Device {
                        name: Some("dub_tape".into()),
                        kind: "delay".into(),
                        params: BTreeMap::from([
                            ("time_ms".into(), n(312.0)),
                            ("feedback".into(), n(0.46)),
                            ("mix".into(), n(0.30)),
                        ]),
                        ..Device::default()
                    };
                    let notes = "\
0.00  C3  2.40  0.76
2.50  C3  1.20  0.64
4.00  F3  2.40  0.76
6.50  F3  1.20  0.64
8.00  Ab2 2.40  0.78
10.50 Ab2 1.20  0.66
12.00 G2  2.40  0.76
14.50 G2  1.20  0.62
";
                    added.push(push_track(
                        project,
                        "thievery_bossa",
                        Track {
                            gain_db: -6.4,
                            chaos: Some(0.24),
                            tide_follow: Some(0.42),
                            field_x: Some(0.36),
                            field_y: Some(0.44),
                            instrument: Some(guitar),
                            fx: vec![tube, dub_echo],
                            clips: clip32(notes, 16.0),
                            ..Track::default()
                        },
                    ));
                }
                if layers.vocal_dna || layers.hooks_fx {
                    // Smoky Parisian whisper lounge vocal haze + deep dub sub bass!
                    let vox = Device {
                        kind: "chimera".into(),
                        corners: vec![
                            "breath_voice".into(),
                            "lovers_pad".into(),
                            "throat_choir".into(),
                            "sadness_piano".into(),
                        ],
                        params: BTreeMap::from([
                            ("morph_x".into(), n(0.28)),
                            ("morph_y".into(), n(0.24)),
                            ("breath".into(), n(0.50)),
                            ("orbit_shape".into(), c("drift")),
                            ("orbit_depth".into(), n(0.22)),
                            ("attack_ms".into(), n(260.0)),
                            ("release_ms".into(), n(1100.0)),
                        ]),
                        ..Device::default()
                    };
                    let mem = Device {
                        name: Some("paris_memory".into()),
                        kind: "memory".into(),
                        params: BTreeMap::from([
                            ("forgetting".into(), n(0.42)),
                            ("vividness".into(), n(0.72)),
                            ("drift_cents".into(), n(7.0)),
                            ("span_ms".into(), n(620.0)),
                            ("mix".into(), n(0.30)),
                        ]),
                        ..Device::default()
                    };
                    let notes = "\
0.50  G4  3.10  0.68
4.50  Ab4 3.10  0.70
8.50  Eb4 3.10  0.66
12.50 D4  3.10  0.64
";
                    added.push(push_track(
                        project,
                        "la_femme_vox",
                        Track {
                            gain_db: -7.5,
                            chaos: Some(0.32),
                            field_x: Some(0.64),
                            field_y: Some(0.34),
                            field_orbit: 0.16,
                            instrument: Some(vox),
                            fx: vec![mem],
                            clips: clip32(notes, 16.0),
                            ..Track::default()
                        },
                    ));
                }
                if layers.rhythm {
                    let bass = Device {
                        kind: "guitar".into(),
                        params: BTreeMap::from([
                            ("style".into(), c("warm_bass")),
                            ("voicing".into(), c("single")),
                            ("damping".into(), n(0.46)),
                            ("cutoff_hz".into(), n(1400.0)),
                        ]),
                        ..Device::default()
                    };
                    let bass_notes = "\
0.00  C2  1.40  0.88
1.50  G1  0.90  0.74
2.50  C2  1.20  0.82
4.00  F1  1.40  0.88
5.50  C2  0.90  0.74
6.50  F1  1.20  0.82
8.00  Ab1 1.60  0.88
10.50 Eb2 1.20  0.76
12.00 G1  1.60  0.88
14.50 D2  1.20  0.74
";
                    added.push(push_track(
                        project,
                        "thievery_dub_bass",
                        Track {
                            gain_db: -5.5,
                            field_x: Some(0.20),
                            field_y: Some(0.68),
                            instrument: Some(bass),
                            clips: clip32(bass_notes, 16.0),
                            ..Track::default()
                        },
                    ));
                    let kit = Device {
                        kind: "kit".into(),
                        params: BTreeMap::from([
                            ("style".into(), c("neural_ritual")),
                            ("punch".into(), n(0.62)),
                            ("room".into(), n(0.44)),
                            ("neural_morph".into(), n(0.45)),
                        ]),
                        ..Device::default()
                    };
                    let kit_notes = "\
0.00  36  0.28  0.84
0.75  37  0.18  0.64
1.50  67  0.18  0.48
2.00  36  0.28  0.78
2.50  37  0.18  0.68
3.00  66  0.22  0.62
3.50  58  0.30  0.70
";
                    added.push(push_track(
                        project,
                        "la_femme_groove",
                        Track {
                            gain_db: -7.2,
                            field_x: Some(0.24),
                            field_y: Some(0.80),
                            instrument: Some(kit),
                            clips: clip32(kit_notes, 4.0),
                            ..Track::default()
                        },
                    ));
                }
            }

            SongKitId::ThieveryLebaneseBlonde => {
                if layers.lead_neural || layers.harmony {
                    // Twangy sitar-jawari sympathetic string + TapeConsole dub echo!
                    let sitar = Device {
                        kind: "guitar".into(),
                        params: BTreeMap::from([
                            ("style".into(), c("shamisen")),
                            ("voicing".into(), c("single")),
                            ("pick_pos".into(), n(0.14)),
                            ("twang".into(), n(0.88)),
                            ("ring".into(), n(0.86)),
                            ("damping".into(), n(0.18)),
                            ("decay_ms".into(), n(3400.0)),
                            ("stereo_width".into(), n(0.45)),
                        ]),
                        ..Device::default()
                    };
                    let tape = Device {
                        name: Some("dub_console".into()),
                        kind: "neural_amp".into(),
                        model_a: Some("tape_console".into()),
                        model_b: Some("boutique_tube".into()),
                        params: BTreeMap::from([
                            ("input_db".into(), n(3.0)),
                            ("morph".into(), n(0.32)),
                            ("cabinet".into(), c("open_1x12")),
                            ("output_db".into(), n(-2.5)),
                            ("mix".into(), n(0.75)),
                        ]),
                        ..Device::default()
                    };
                    let echo = Device {
                        name: Some("sitar_dub".into()),
                        kind: "delay".into(),
                        params: BTreeMap::from([
                            ("time_ms".into(), n(326.0)),
                            ("feedback".into(), n(0.50)),
                            ("mix".into(), n(0.34)),
                        ]),
                        ..Device::default()
                    };
                    // D Phrygian sitar phrase with subtle microtonal komal-Re inflection!
                    let notes = "\
0.00  D4      1.30  0.84
1.50  Eb4-18c 0.90  0.80
2.50  F4      1.20  0.82
4.00  G4      1.40  0.86
5.50  F4      0.90  0.76
6.50  Eb4-18c 1.20  0.80
8.00  D4      1.80  0.86
10.00 A4      1.40  0.88
11.50 G4      0.90  0.80
12.50 F4      1.20  0.82
14.00 Eb4-18c 0.90  0.78
15.00 D4      0.95  0.84
";
                    added.push(push_track(
                        project,
                        "thievery_sitar",
                        Track {
                            gain_db: -5.8,
                            chaos: Some(0.32),
                            tide_follow: Some(0.55),
                            field_x: Some(0.62),
                            field_y: Some(0.36),
                            field_orbit: 0.22,
                            instrument: Some(sitar),
                            fx: vec![tape, echo],
                            clips: clip32(notes, 16.0),
                            ..Track::default()
                        },
                    ));
                }
                if layers.rhythm {
                    let kit = Device {
                        kind: "kit".into(),
                        params: BTreeMap::from([
                            ("style".into(), c("indian_sacred")),
                            ("punch".into(), n(0.72)),
                            ("room".into(), n(0.40)),
                            ("neural_morph".into(), n(0.54)),
                        ]),
                        ..Device::default()
                    };
                    let notes = "\
0.00  58  0.42  0.90
0.50  60  0.22  0.68
1.00  64  0.28  0.78
1.50  63  0.22  0.64
2.00  58  0.42  0.84
2.50  66  0.22  0.66
3.00  62  0.30  0.82
3.50  67  0.24  0.62
";
                    added.push(push_track(
                        project,
                        "lebanese_tabla",
                        Track {
                            gain_db: -6.2,
                            field_x: Some(0.24),
                            field_y: Some(0.74),
                            instrument: Some(kit),
                            clips: clip32(notes, 4.0),
                            ..Track::default()
                        },
                    ));
                }
                if layers.vocal_dna || layers.hooks_fx {
                    let bansuri = Device {
                        kind: "bansuri".into(),
                        params: BTreeMap::from([
                            ("style".into(), c("bansuri")),
                            ("breath".into(), n(0.46)),
                            ("meend_ms".into(), n(135.0)),
                            ("warmth".into(), n(0.68)),
                        ]),
                        ..Device::default()
                    };
                    let notes = "\
2.00  A4  2.40  0.74
6.00  G4  1.80  0.70
10.00 F4  2.40  0.76
14.00 D4  1.80  0.72
";
                    added.push(push_track(
                        project,
                        "lebanese_flute",
                        Track {
                            gain_db: -7.8,
                            chaos: Some(0.36),
                            field_x: Some(0.48),
                            field_y: Some(0.52),
                            instrument: Some(bansuri),
                            clips: clip32(notes, 16.0),
                            ..Track::default()
                        },
                    ));
                }
            }
        }

        // Ensure every single InfluenceLayers switch (`lead_neural`, `harmony`, `vocal_dna`,
        // `hooks_fx`, `rhythm`) has a distinct, audible musical effect both when soloed and when
        // toggled off from `ALL`!
        let kit_slug = kit_id.slug().split('_').next().unwrap_or("kit");
        let root_semi = key_root_semitone(prof.key).unwrap_or(0);
        let is_min = key_is_minor_family(prof.key);
        let note_name = |semi: i32, oct: i32| -> String {
            const NAMES: [&str; 12] = [
                "C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B",
            ];
            let s = semi.rem_euclid(12) as usize;
            let o = oct + semi.div_euclid(12);
            format!("{}{o}", NAMES[s])
        };

        // 1. Dedicated Harmony cushion when `layers.harmony` is active on a kit that shared its lead/harmony stem
        let has_dedicated_harmony = added[start_added..].iter().any(|n| {
            n.contains("chord")
                || n.contains("voicing")
                || n.contains("widescreen")
                || n.contains("grunge")
                || n.contains("kala")
                || n.contains("haze")
                || n.contains("femme_guitar")
                || n.contains("strings")
        });
        if layers.harmony && !has_dedicated_harmony {
            let third = if is_min { 3 } else { 4 };
            let seventh = if is_min { 10 } else { 11 };
            let r3 = note_name(root_semi, 3);
            let f3 = note_name(root_semi + 7, 3);
            let t4 = note_name(root_semi + third, 4);
            let s4 = note_name(root_semi + seventh, 3);
            let pad = Device {
                kind: "chimera".into(),
                corners: vec![
                    "lovers_pad".into(),
                    "sadness_piano".into(),
                    "bowed_glass".into(),
                    "midwest_guitar".into(),
                ],
                params: BTreeMap::from([
                    ("morph_x".into(), n(0.28)),
                    ("morph_y".into(), n(0.24)),
                    ("attack_ms".into(), n(120.0)),
                    ("release_ms".into(), n(920.0)),
                ]),
                ..Device::default()
            };
            let notes = format!(
                "0.00  {r3}  3.80  0.66\n0.00  {f3}  3.80  0.62\n0.00  {t4}  3.80  0.60\n4.00  {r3}  3.80  0.64\n4.00  {s4}  3.80  0.60\n4.00  {t4}  3.80  0.58\n"
            );
            added.push(push_track(
                project,
                &format!("{kit_slug}_harmony"),
                Track {
                    gain_db: -10.5,
                    chaos: Some(0.20),
                    field_x: Some(0.42),
                    field_y: Some(0.58),
                    instrument: Some(pad),
                    clips: clip32(&notes, 8.0),
                    ..Track::default()
                },
            ));
        } else if !layers.harmony && kit_id != SongKitId::KingCrimsonDiscipline {
            // When Harmony is unchecked on a shared stem, strip full chord voicings down to single-note lines & tuck pads back!
            for tr_name in &added[start_added..] {
                if let Some(track) = project.tracks.get_mut(tr_name)
                    && let Some(inst) = &mut track.instrument
                {
                    if inst.kind == "guitar" {
                        inst.params.insert("voicing".into(), c("single"));
                    } else if matches!(inst.kind.as_str(), "chimera" | "kala") {
                        track.gain_db = (track.gain_db - 2.8).max(-36.0);
                    }
                }
            }
        }

        // 2. Dedicated Vocal DNA breath/formant layer when `layers.vocal_dna` is active
        let has_dedicated_vocal = added[start_added..].iter().any(|n| {
            n.contains("vox")
                || n.contains("vocal")
                || n.contains("bansuri")
                || n.contains("flute")
                || n.contains("trumpet")
                || n.contains("whisper")
        });
        if layers.vocal_dna && !has_dedicated_vocal {
            let fifth = note_name(root_semi + 7, 4);
            let root4 = note_name(root_semi, 4);
            let third4 = note_name(root_semi + if is_min { 3 } else { 4 }, 4);
            let vox = Device {
                kind: "chimera".into(),
                corners: vec![
                    "breath_voice".into(),
                    "throat_choir".into(),
                    "lovers_pad".into(),
                    "bowed_glass".into(),
                ],
                params: BTreeMap::from([
                    ("morph_x".into(), n(0.24)),
                    ("morph_y".into(), n(0.32)),
                    ("breath".into(), n(0.46)),
                    ("formant_shift".into(), n(2.0)),
                    ("attack_ms".into(), n(260.0)),
                    ("release_ms".into(), n(980.0)),
                ]),
                ..Device::default()
            };
            let notes = format!(
                "1.00  {fifth}   2.60  0.64\n5.00  {third4}  2.60  0.62\n9.00  {root4}   3.20  0.66\n"
            );
            added.push(push_track(
                project,
                &format!("{kit_slug}_vocal_dna"),
                Track {
                    gain_db: -10.8,
                    chaos: Some(0.30),
                    field_x: Some(0.56),
                    field_y: Some(0.36),
                    instrument: Some(vox),
                    clips: clip32(&notes, 16.0),
                    ..Track::default()
                },
            ));
        } else if !layers.vocal_dna {
            // When Vocal DNA is unchecked on a shared vocal/wind/horn stem, dial breath/formant back to instrumental!
            for tr_name in &added[start_added..] {
                if let Some(track) = project.tracks.get_mut(tr_name)
                    && let Some(inst) = &mut track.instrument
                    && matches!(inst.kind.as_str(), "chimera" | "bansuri")
                {
                    inst.params.insert("breath".into(), n(0.14));
                    if inst.kind == "chimera" {
                        inst.params.insert("formant_shift".into(), n(0.0));
                    }
                }
            }
        }

        // 3. Distinct Lead/Neural drive vs soft backing when `layers.lead_neural` is toggled off
        if !layers.lead_neural {
            for tr_name in &added[start_added..] {
                if let Some(track) = project.tracks.get_mut(tr_name) {
                    let is_perc = track
                        .instrument
                        .as_ref()
                        .is_some_and(|i| matches!(i.kind.as_str(), "kit" | "kala"));
                    if !is_perc {
                        track.gain_db = (track.gain_db - 2.4).max(-36.0);
                        for fx in &mut track.fx {
                            if fx.kind == "neural_amp" {
                                fx.params.insert("mix".into(), n(0.28));
                            }
                        }
                    }
                }
            }
        }

        // 4. Distinct Hooks/FX spatial/modulation chain: strip spatial hook FX when `layers.hooks_fx` is off,
        // or add a subtle signature space FX if `layers.hooks_fx` is on and none was present yet!
        if !layers.hooks_fx {
            for tr_name in &added[start_added..] {
                if let Some(track) = project.tracks.get_mut(tr_name) {
                    track.fx.retain(|d| {
                        !matches!(
                            d.kind.as_str(),
                            "reverb"
                                | "delay"
                                | "modulation"
                                | "memory"
                                | "mirror"
                                | "gravity"
                                | "erosion"
                        )
                    });
                }
            }
        } else {
            let any_spatial = added[start_added..].iter().any(|tr_name| {
                project.tracks.get(tr_name).is_some_and(|t| {
                    t.fx.iter().any(|d| {
                        matches!(
                            d.kind.as_str(),
                            "reverb"
                                | "delay"
                                | "modulation"
                                | "memory"
                                | "mirror"
                                | "gravity"
                                | "erosion"
                        )
                    })
                })
            });
            if !any_spatial
                && let Some(first_tr) = added.get(start_added)
                && let Some(track) = project.tracks.get_mut(first_tr)
            {
                track.fx.push(Device {
                    name: Some("hook_space".into()),
                    kind: "reverb".into(),
                    params: BTreeMap::from([
                        ("size".into(), n(0.62)),
                        ("damping".into(), n(0.38)),
                        ("mix".into(), n(0.24)),
                    ]),
                    ..Device::default()
                });
            }
        }

        // 5. Bespoke Neural Alchemy & Texture Portal for EVERY Songkit when `auto_field_warp` is on:
        // uses the Songkit as a living foundation and injects a 4-corner Chimera neural orbit +
        // experimental DSP (`Symbiosis`/`Memory`/`Gravity`/`Erosion`/`Mirror`/`NeuralAmp glass`)
        // coupled to the Songkit's anchor track via live STFT Spectral Cross-Warp + optional user DNA!
        if auto_field_warp && added.len() > start_added {
            let anchor_track = added[start_added].clone();
            let (portal_base, mut portal_track) = build_neural_portal_track(
                kit_id,
                &anchor_track,
                root_semi,
                is_min,
                weirdness,
                valid_own_dna,
            );
            // The tape shadow enters at the second meeting with the choir.
            if kit_id == SongKitId::KingCrimsonDiscipline
                && layers.lead_neural
                && let [Clip::Notes(tape)] = portal_track.clips.as_mut_slice()
            {
                tape.start_beats = 2.0 * discipline::MEETING;
                tape.length_beats = 32.0 - tape.start_beats;
            }
            let portal_name = push_track(project, portal_base, portal_track);
            portal_pairs.push((anchor_track, portal_name.clone()));
            portal_names.push(portal_name.clone());
            added.push(portal_name);

            if weirdness >= 0.55 {
                let spark_name = push_track(
                    project,
                    &format!("{kit_slug}_alien_sparks"),
                    build_alien_spark_track(weirdness),
                );
                added.push(spark_name);
            }
        }

        // Harmonic key-lock: automatically transpose pitched tracks from every non-owner Songkit
        // to the project's resolved key (including relative Major <-> Minor +3/-3 shift so
        // thirds never clash when blending Major/Mixolydian hooks over Minor grooves!),
        // while never transposing drum kits!
        if key_owner_slot != Some(slot_idx)
            && let (Some(target_root), Some(kit_root)) =
                (key_root_semitone(&project.key), key_root_semitone(prof.key))
        {
            let target_minor = key_is_minor_family(&project.key);
            let kit_minor = key_is_minor_family(prof.key);
            let effective_target = if target_minor && !kit_minor {
                // Transpose major-family kit to the target minor's relative major (+3 semitones)
                (target_root + 3).rem_euclid(12)
            } else if !target_minor && kit_minor {
                // Transpose minor-family kit to the target major's relative minor (-3 semitones)
                (target_root - 3).rem_euclid(12)
            } else {
                target_root
            };
            let mut delta = (effective_target - kit_root).rem_euclid(12);
            if delta > 6 {
                delta -= 12;
            }
            if delta != 0 {
                for tr_name in &added[start_added..] {
                    if let Some(track) = project.tracks.get_mut(tr_name) {
                        let is_kit = track.instrument.as_ref().is_some_and(|i| {
                            i.kind == "kit"
                                || (kit_id == SongKitId::KingCrimsonDiscipline && i.kind == "kala")
                        });
                        if !is_kit {
                            for clip in &mut track.clips {
                                if let Clip::Notes(nc) = clip {
                                    nc.notes = transpose_notes_block(&nc.notes, delta);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // Give EVERY newly blended Songkit track living bar-by-bar volume & tone breathing automation
    // so the blended arrangement moves dynamically from bar 1 through bar 8 (32 beats) right away!
    let multi_trim_db = if slots.len() >= 3 {
        -2.2
    } else if slots.len() == 2 {
        -1.2
    } else {
        0.0
    };
    let use_osho = options.osho_threshold && auto_field_warp;
    for (idx, tr_name) in added.iter().enumerate() {
        if let Some(track) = project.tracks.get_mut(tr_name) {
            track.gain_db = (track.gain_db + multi_trim_db).max(-24.0);
            let base_db = track.gain_db;
            let is_grunge = tr_name.contains("nirvana") || tr_name.contains("kurt");
            let is_adagio = tr_name.contains("adagio");
            let is_portal = portal_names.iter().any(|p| p == tr_name);
            let is_rhythm_or_bass = tr_name.contains("bass")
                || track
                    .instrument
                    .as_ref()
                    .is_some_and(|i| matches!(i.kind.as_str(), "kit" | "kala" | "drums"));
            let gain_pts = if use_osho && is_portal {
                // During the Osho threshold (beats 20..23.5) the neural texture blooms alone!
                vec![
                    (0.0, n((base_db - 2.6).max(-24.0))),
                    (8.0, n(base_db)),
                    (19.5, n(base_db)),
                    (20.0, n((base_db + 2.4).min(-1.0))),
                    (23.5, n((base_db + 2.8).min(-1.0))),
                    (24.5, n((base_db + 0.6).min(-1.0))),
                    (32.0, n(base_db)),
                ]
            } else if use_osho && is_rhythm_or_bass {
                // Rhythm & bass step back into an Osho-style breath at bar 6 (beats 20..23.5),
                // then drop back in with full weight at beat 24!
                vec![
                    (0.0, n((base_db - 2.0).max(-24.0))),
                    (8.0, n(base_db)),
                    (19.5, n(base_db)),
                    (20.0, n((base_db - 7.5).max(-26.0))),
                    (23.5, n((base_db - 7.5).max(-26.0))),
                    (24.0, n((base_db + 1.4).min(0.0))),
                    (30.0, n((base_db + 1.6).min(0.0))),
                ]
            } else if is_grunge {
                // Iconic Nirvana Quiet Verse (bars 1-4) -> Explosive Loud Chorus (bars 5-8)!
                vec![
                    (0.0, n((base_db - 5.5).max(-24.0))),
                    (15.5, n((base_db - 4.5).max(-24.0))),
                    (16.0, n((base_db + 2.2).min(0.0))),
                    (28.0, n((base_db + 2.6).min(0.0))),
                    (32.0, n(base_db)),
                ]
            } else if is_adagio {
                // Heartbreaking ppp -> ff orchestral swell!
                vec![
                    (0.0, n((base_db - 7.5).max(-24.0))),
                    (12.0, n((base_db - 2.5).max(-24.0))),
                    (24.0, n((base_db + 2.8).min(0.0))),
                    (30.0, n((base_db - 6.0).max(-24.0))),
                ]
            } else {
                // Staggered organic breathing swells per layer so every 4 bars something blooms!
                let phase_lift = if idx % 2 == 0 { -2.4 } else { -3.8 };
                vec![
                    (0.0, n((base_db + phase_lift).max(-24.0))),
                    (8.0, n(base_db)),
                    (16.0, n((base_db + 1.4).min(0.0))),
                    (24.0, n((base_db - 0.8).max(-24.0))),
                    (30.0, n((base_db + 1.8).min(0.0))),
                ]
            };
            track.automation.insert("gain_db".into(), gain_pts);

            if let Some(inst) = &track.instrument {
                match inst.kind.as_str() {
                    "synth" | "guitar" => {
                        let default_cut = if inst.kind == "guitar" {
                            7800.0
                        } else {
                            2200.0
                        };
                        let base_cut = match inst.params.get("cutoff_hz") {
                            Some(Setting::Number(v)) => *v,
                            _ => default_cut,
                        };
                        let cut_pts = vec![
                            (0.0, n((base_cut * 0.68).clamp(120.0, 18000.0))),
                            (16.0, n((base_cut * 1.32).clamp(160.0, 18000.0))),
                            (24.0, n((base_cut * 0.82).clamp(140.0, 18000.0))),
                            (30.0, n((base_cut * 1.50).clamp(180.0, 18000.0))),
                        ];
                        track
                            .automation
                            .insert("instrument.cutoff_hz".into(), cut_pts);
                    }
                    "chimera" => {
                        let morph_pts = vec![
                            (0.0, n(round2(0.18 + 0.14 * weirdness))),
                            (12.0, n(round2(0.62 + 0.18 * weirdness).min(0.95))),
                            (24.0, n(round2(0.32 + 0.14 * weirdness))),
                            (30.0, n(round2(0.76 + 0.18 * weirdness).min(0.98))),
                        ];
                        track
                            .automation
                            .entry("instrument.morph_x".into())
                            .or_insert(morph_pts);
                    }
                    "kit" => {
                        let nm_pts = vec![
                            (0.0, n(round2(0.26 + 0.24 * weirdness))),
                            (16.0, n(round2(0.66 + 0.24 * weirdness).min(0.96))),
                            (24.0, n(round2(0.38 + 0.24 * weirdness).min(0.92))),
                            (30.0, n(round2(0.76 + 0.22 * weirdness).min(0.98))),
                        ];
                        track
                            .automation
                            .insert("instrument.neural_morph".into(), nm_pts);
                    }
                    _ => {}
                }
            }
        }
    }

    // Automatically weave live STFT Field Cross-Warp links + 12-neuron Attractor living dynamics!
    let mut links_added = 0usize;
    if auto_field_warp && added.len() >= 2 {
        project.field_gravity = project.field_gravity.max(round2(0.38 + 0.34 * weirdness));
        project.alive = project.alive.max(round2(0.34 + 0.30 * weirdness));
        project.warp = project.warp.max(round2(0.45 + 0.35 * weirdness));

        // 1. Bidirectional STFT Sound & Cadence Cross-Warp between each Songkit's anchor and its Neural Portal
        for (anchor, portal) in &portal_pairs {
            let exists = project.links.iter().any(|l| {
                (l.from == *anchor && l.to == *portal) || (l.from == *portal && l.to == *anchor)
            });
            if !exists {
                project.links.push(WarpLink {
                    from: anchor.clone(),
                    to: portal.clone(),
                    sound_warp: round2(0.32 + 0.42 * weirdness),
                    cadence_warp: round2(0.24 + 0.36 * weirdness),
                    bidirectional: true,
                });
                links_added += 1;
            }
        }
        // 2. Chain adjacent blended tracks so multi-Songkit layers fuse spectrally & rhythmically
        for pair in added.windows(2) {
            let exists = project.links.iter().any(|l| {
                (l.from == pair[0] && l.to == pair[1]) || (l.from == pair[1] && l.to == pair[0])
            });
            if !exists {
                project.links.push(WarpLink {
                    from: pair[0].clone(),
                    to: pair[1].clone(),
                    sound_warp: round2(0.28 + 0.30 * weirdness),
                    cadence_warp: round2(0.22 + 0.26 * weirdness),
                    bidirectional: false,
                });
                links_added += 1;
            }
        }
        if project.tide.is_empty() {
            project.tide = if use_osho {
                vec![
                    TidePoint {
                        beat: 0.0,
                        value: 0.24,
                        snap: false,
                    },
                    TidePoint {
                        beat: 14.0,
                        value: 0.54,
                        snap: false,
                    },
                    TidePoint {
                        beat: 20.0,
                        value: 0.10,
                        snap: false,
                    },
                    TidePoint {
                        beat: 23.5,
                        value: 0.08,
                        snap: false,
                    },
                    TidePoint {
                        beat: 24.0,
                        value: 0.78,
                        snap: false,
                    },
                    TidePoint {
                        beat: 32.0,
                        value: 0.34,
                        snap: false,
                    },
                ]
            } else {
                vec![
                    TidePoint {
                        beat: 0.0,
                        value: 0.22,
                        snap: false,
                    },
                    TidePoint {
                        beat: 32.0,
                        value: 0.45,
                        snap: false,
                    },
                    TidePoint {
                        beat: 64.0,
                        value: 0.72,
                        snap: false,
                    },
                    TidePoint {
                        beat: 96.0,
                        value: 0.28,
                        snap: false,
                    },
                ]
            };
        }
    }

    SongKitBlendReport {
        tracks_added: added,
        links_added,
        tempo_bpm: project.tempo_bpm,
        key: project.key.clone(),
        arya_prompts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_songkit_has_distinct_valid_manners() {
        let mut labels = std::collections::BTreeSet::new();
        for id in SongKitId::ALL {
            let manners = extract_songkit_manners(id);
            assert_eq!(manners.kit, id);
            assert!(labels.insert(manners.label));
            assert!(manners.hesitation_beats > 0.0 && manners.overlap_beats > 0.0);
            assert!(manners.duck_db < 0.0);
            assert!(
                manners
                    .release_gaps_beats
                    .iter()
                    .all(|&(a, b)| a > 0.0 && b > a)
            );
            let mut project = appointment();
            apply_manners_swap_chairs(&mut project, "hook", "room", &manners).unwrap();
            assert!(project.tracks["room"].automation["gain_db"].len() > 4);
            assert_eq!(
                project.tracks["hook"].instrument,
                appointment().tracks["hook"].instrument
            );
        }
        assert_eq!(labels.len(), SongKitId::ALL.len());
    }

    fn appointment() -> Project {
        Project::parse(
            r#"
order = ["hook", "room"]
[tracks.hook.instrument]
kind = "synth"
[[tracks.hook.clips]]
kind = "notes"
start_beats = 2
length_beats = 2
notes = "0 C4 1 0.8"
[tracks.room.automation]
gain_db = [[1, -4], [8, -5]]
pan = [[2, 0.2]]
"#,
        )
        .unwrap()
    }

    #[test]
    fn missed_appointment_moves_only_the_hook_and_leaves_the_scored_breath() {
        let mut project = appointment();
        let manners = extract_songkit_manners(SongKitId::AviciiHooks);
        apply_manners_swap_chairs(&mut project, "hook", "room", &manners).unwrap();
        let original = project.clone();
        let mut expected = original.clone();
        let Clip::Notes(clip) = &mut expected.tracks.get_mut("hook").unwrap().clips[0] else {
            panic!("expected notes");
        };
        assert_eq!(clip.start_beats, 2.0 + manners.hesitation_beats);
        clip.start_beats += 2.5;
        let lane = &original.tracks["room"].automation["gain_db"];
        assert!(lane.iter().any(|(at, value)| (2.0..2.4).contains(at)
            && matches!(value, Setting::Number(db) if *db < -8.0)));
        assert_eq!(lane.first(), Some(&(1.0, n(-4.0))));
        assert_eq!(lane.last(), Some(&(8.0, n(-5.0))));
        apply_missed_appointment(&mut project, "hook", "room", 2.5).unwrap();
        assert_eq!(project, expected);
        assert!(apply_missed_appointment(&mut project, "hook", "room", f64::INFINITY).is_err());
        assert_eq!(project, expected);
    }

    #[test]
    fn manners_can_score_an_empty_chair_and_reject_a_gap_past_the_timeline() {
        let mut project = appointment();
        project.tracks.get_mut("hook").unwrap().clips.clear();
        let mut manners = extract_songkit_manners(SongKitId::MilesDavisModal);
        apply_manners_swap_chairs(&mut project, "hook", "room", &manners).unwrap();
        assert!(project.tracks["room"].automation["gain_db"][0].0 < 1.0);
        let before = project.clone();
        manners.release_gaps_beats.push((1e16, 2e16));
        assert!(apply_manners_swap_chairs(&mut project, "hook", "room", &manners).is_err());
        assert_eq!(project, before);
    }

    #[test]
    fn discipline_aliases_select_the_sixteenth_kit() {
        let kit = *SongKitId::ALL.last().unwrap();
        assert_eq!(kit.slug(), "king_crimson_discipline");
        for alias in [
            "King Crimson",
            "FRIPP",
            "discipline",
            "Starless",
            "Bruford",
            "Frippertronics",
        ] {
            assert_eq!(SongKitId::parse(alias), Some(kit), "{alias}");
        }
    }

    #[test]
    fn all_16_songkits_parse_blend_validate_and_render_finite_audio() {
        assert_eq!(SongKitId::ALL.len(), 16);
        for &kit in &SongKitId::ALL {
            assert_eq!(SongKitId::parse(kit.slug()), Some(kit));
            let mut p = Project::default();
            let rep = blend_songkits(&mut p, &[(kit, InfluenceLayers::ALL)], true);
            assert!(
                !rep.tracks_added.is_empty(),
                "Songkit {:?} produced no tracks",
                kit
            );
            assert!(!rep.arya_prompts.is_empty());
            for name in &rep.tracks_added {
                assert!(
                    p.tracks[name].automation.contains_key("gain_db"),
                    "Songkit {:?} track {name} missing living gain_db automation",
                    kit
                );
            }
            let text = p.to_text().expect("valid TOML");
            let parsed = Project::parse(&text).expect("round-trip TOML");
            let mut engine = crate::Engine::prepare(&parsed, std::path::Path::new("."), None)
                .unwrap_or_else(|e| panic!("Songkit {:?} failed engine prepare: {e}", kit));
            let mut buf = vec![[0.0f32; 2]; 4096];
            engine.render(&mut buf);
            let mut sq = 0.0f64;
            for f in &buf {
                assert!(f[0].is_finite() && f[1].is_finite());
                sq += f64::from(f[0]) * f64::from(f[0]) + f64::from(f[1]) * f64::from(f[1]);
            }
            assert!(sq > 1e-6, "Songkit {:?} rendered silence!", kit);
        }

        // Verify multi-Songkit blend (Thievery La Femme + Miles + Shpongle) creates Field Cross-Warp links!
        let mut p = Project::default();
        let rep = blend_songkits(
            &mut p,
            &[
                (SongKitId::ThieveryLaFemme, InfluenceLayers::ALL),
                (SongKitId::MilesDavisModal, InfluenceLayers::LEAD_AND_VOCAL),
                (
                    SongKitId::ShpongleStarBanner,
                    InfluenceLayers::RHYTHM_AND_FX,
                ),
            ],
            true,
        );
        assert!(rep.tracks_added.len() >= 5);
        assert!(rep.links_added >= 4);
        assert_eq!(p.tempo_bpm, 96.0);
        assert_eq!(p.key, "C minor");

        // Every single musical layer toggle on every single Songkit must add >= 1 real track!
        let single_layers = [
            (
                "lead_neural",
                InfluenceLayers {
                    lead_neural: true,
                    ..InfluenceLayers::NONE
                },
            ),
            (
                "harmony",
                InfluenceLayers {
                    harmony: true,
                    ..InfluenceLayers::NONE
                },
            ),
            (
                "rhythm",
                InfluenceLayers {
                    rhythm: true,
                    ..InfluenceLayers::NONE
                },
            ),
            (
                "vocal_dna",
                InfluenceLayers {
                    vocal_dna: true,
                    ..InfluenceLayers::NONE
                },
            ),
            (
                "hooks_fx",
                InfluenceLayers {
                    hooks_fx: true,
                    ..InfluenceLayers::NONE
                },
            ),
        ];
        for &kit in &SongKitId::ALL {
            for (label, layer) in single_layers {
                let mut single_p = Project::default();
                let single_rep = blend_songkits(&mut single_p, &[(kit, layer)], false);
                assert!(
                    !single_rep.tracks_added.is_empty(),
                    "Songkit {kit:?} with single layer {label} produced 0 tracks!"
                );
            }

            // Leave-One-Out test: turning OFF any single switch from ALL must audibly change the Project!
            let base_seed = Project {
                tempo_bpm: 111.5,
                key: "F# Lydian".into(),
                ..Project::default()
            };
            let mut full_p = base_seed.clone();
            blend_songkits(&mut full_p, &[(kit, InfluenceLayers::ALL)], false);
            let leave_one_out = [
                (
                    "key_tempo",
                    InfluenceLayers {
                        key_tempo: false,
                        ..InfluenceLayers::ALL
                    },
                ),
                (
                    "lead_neural",
                    InfluenceLayers {
                        lead_neural: false,
                        ..InfluenceLayers::ALL
                    },
                ),
                (
                    "harmony",
                    InfluenceLayers {
                        harmony: false,
                        ..InfluenceLayers::ALL
                    },
                ),
                (
                    "rhythm",
                    InfluenceLayers {
                        rhythm: false,
                        ..InfluenceLayers::ALL
                    },
                ),
                (
                    "vocal_dna",
                    InfluenceLayers {
                        vocal_dna: false,
                        ..InfluenceLayers::ALL
                    },
                ),
                (
                    "hooks_fx",
                    InfluenceLayers {
                        hooks_fx: false,
                        ..InfluenceLayers::ALL
                    },
                ),
            ];
            for (label, reduced) in leave_one_out {
                let mut sub_p = base_seed.clone();
                blend_songkits(&mut sub_p, &[(kit, reduced)], false);
                assert_ne!(
                    full_p, sub_p,
                    "Songkit {kit:?}: turning off {label} from ALL was a silent no-op!"
                );
            }
        }
    }

    #[test]
    fn songkit_neural_alchemy_weirdness_own_dna_blind_alchemy_and_mutate() {
        // 1. Every Songkit with full Neural Alchemy + Weirdness 0.85 adds a bespoke Chimera
        //    neural portal + alien spark layer, Osho threshold tide valley, and bidirectional warp!
        for &kit in &SongKitId::ALL {
            let mut p = Project::default();
            let rep = blend_songkits_with_options(
                &mut p,
                &[(kit, InfluenceLayers::ALL)],
                &SongKitBlendOptions {
                    auto_field_warp: true,
                    weirdness: 0.85,
                    own_sound_dna: None,
                    osho_threshold: true,
                },
            );
            assert!(
                rep.tracks_added.iter().any(|t| t.contains("alien_sparks")),
                "high weirdness must add alien percussion sparks for {kit:?}"
            );
            assert!(
                p.links.iter().any(|l| l.bidirectional),
                "Songkit {kit:?} must weave bidirectional STFT portal link"
            );
            assert!(p.alive >= 0.50 && p.warp >= 0.70);
            assert!(
                p.tide
                    .iter()
                    .any(|pt| (pt.beat - 20.0).abs() < 1e-6 && pt.value <= 0.12),
                "Osho threshold valley missing on tide for {kit:?}"
            );
            let parsed = Project::parse(&p.to_text().unwrap()).unwrap();
            crate::Engine::prepare(&parsed, std::path::Path::new("."), None).unwrap();
        }

        // 2. Own Sound DNA grafting places the user's sound into corner D of the Neural Portal!
        let mut with_own = Project::default();
        with_own.sounds.insert(
            "my_hum".into(),
            crate::project::Sound {
                file: "sounds/my_hum.wav".into(),
                ..crate::project::Sound::default()
            },
        );
        blend_songkits_with_options(
            &mut with_own,
            &[(SongKitId::ThieveryLaFemme, InfluenceLayers::ALL)],
            &SongKitBlendOptions {
                auto_field_warp: true,
                weirdness: 0.50,
                own_sound_dna: Some("my_hum".into()),
                osho_threshold: true,
            },
        );
        let portal = &with_own.tracks["la_femme_mercury_haze"];
        assert_eq!(
            portal.instrument.as_ref().unwrap().corners[3],
            "my_hum",
            "user sound must graft into Chimera corner D"
        );
        Project::parse(&with_own.to_text().unwrap()).unwrap();

        // 3. Blind Alchemy collides two distinct worlds and Mutate shifts the universe cleanly!
        let slots = blind_alchemy_slots(42);
        assert_eq!(slots.len(), 2);
        assert_ne!(slots[0].0, slots[1].0);
        let mut p = Project::default();
        blend_songkits_with_options(&mut p, &slots, &SongKitBlendOptions::default());
        let before = p.to_text().unwrap();
        let note = mutate_project_parallel_universe(&mut p, 777);
        assert!(note.starts_with("Parallel Universum:"));
        let after = p.to_text().unwrap();
        assert_ne!(before, after);
        let parsed = Project::parse(&after).unwrap();
        let mut engine = crate::Engine::prepare(&parsed, std::path::Path::new("."), None).unwrap();
        let mut buf = vec![[0.0f32; 2]; 2048];
        engine.render(&mut buf);
        assert!(buf.iter().all(|f| f[0].is_finite() && f[1].is_finite()));
    }
}
