//! Poetic word-soup vibes and unique universe seeding for Nada Shesha.
//!
//! No two summons ever repeat the same MIDI sequence or the same creature. Optional
//! vibe words (typed or picked from the shifting word-soup chips) tint the Chimera's
//! four corners, its experimental effects chain, an optional Kala companion, and the
//! harmonic/microtonal contour of the opening phrase.

use nada_core::{
    Project,
    project::{Bus, Clip, Device, NoteClip, Setting, TidePoint, Track, WarpLink},
};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static SUMMON_COUNTER: AtomicU64 = AtomicU64::new(1);

const ARCHETYPES: [&str; 15] = [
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

/// Curated surreal word-soup fragments for starting a new universe.
const WORLD_ADJECTIVES: &[&str] = &[
    "thawing",
    "submerged",
    "velvet",
    "hollow",
    "molten",
    "forgotten",
    "drifting",
    "silver",
    "slow",
    "sleeping",
    "translucent",
    "amber",
    "distant",
    "tidal",
    "phosphor",
    "weathered",
];

const WORLD_SUBJECTS: &[&str] = &[
    "obsidian",
    "cathedral",
    "monsoon",
    "glass insects",
    "cassette",
    "static",
    "temple bell",
    "lightning",
    "choir",
    "comet",
    "bronze",
    "cedar",
    "mercury rain",
    "salt harp",
    "lantern",
    "mycelium",
];

const WORLD_PLACES: &[&str] = &[
    "underwater",
    "at dawn",
    "in orbit",
    "through bone",
    "in fog",
    "over bronze",
    "in amber",
    "after rain",
    "before silence",
    "inside ice",
    "under moss",
    "at dusk",
];

/// Whisper-quiet vibe suggestions for the Assistant bar inside an open piece.
const AWAKEN_VIBES: &[&str] = &[
    "pull the floor away for a breath",
    "let only frost and shimmer remain",
    "drift the rhythm out of orbit",
    "wake it with obsidian and antimatter",
    "turn repetition into warm mist",
    "fold the phrase backwards like a mirror",
    "add a slow breathing bronze Kala pulse",
    "hollow out the center until one voice glows",
    "bend it into another gravity",
    "graft glass onto bone",
    "dissolve into underwater cathedral haze",
    "let the silence listen back",
    "shift from sleep into sharp crystalline light",
    "weather the edges with rust and wind",
    "open a sudden threshold of stillness",
    "weave a quiet swarm beneath the harmony",
    "slip a living moss-and-voice underlayer beneath the structure",
    "carve long Osho-like pauses into the tide wave",
    "distill a voice into a neural glass-resonator drone",
    "let a bamboo bansuri glide across the chord changes",
    "let a ghost mycelium Kala breathe underneath the groove",
    "let structure continuously warp into chaos and crystallize back",
    "invert the underlayer so chaos and structure trade places",
    "melt two tracks into each other's spectrum and cadence in the Field",
    "set the instruments into slow neural orbits so they meet and fuse",
];

/// Deterministic splitmix64 PRNG so every seed is reproducible in tests and unique in use.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_add(0x9E37_79B9_7F4A_7C15))
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn usize(&mut self, len: usize) -> usize {
        if len == 0 {
            0
        } else {
            (self.next_u64() as usize) % len
        }
    }

    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        let u = (self.next_u64() >> 11) as f64 / ((1_u64 << 53) as f64);
        lo + (hi - lo) * u
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.usize(items.len())]
    }
}

/// Fresh entropy for each new summon or shuffle.
pub fn fresh_salt() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    let n = SUMMON_COUNTER.fetch_add(1, Ordering::Relaxed);
    nanos ^ n.wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

fn hash_str(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b.to_ascii_lowercase())).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Generate `count` distinct poetic word-soup chips for the Start screen.
pub fn world_vibe_chips(salt: u64, count: usize) -> Vec<String> {
    let mut rng = Rng::new(salt ^ 0x51A7_C0DE);
    let mut out = Vec::with_capacity(count);
    let mut used_subj = Vec::new();
    for i in 0..count {
        let adj = *rng.pick(WORLD_ADJECTIVES);
        let mut subj = *rng.pick(WORLD_SUBJECTS);
        for _ in 0..8 {
            if !used_subj.contains(&subj) {
                break;
            }
            subj = *rng.pick(WORLD_SUBJECTS);
        }
        used_subj.push(subj);
        let phrase = if i % 2 == 0 {
            let place = *rng.pick(WORLD_PLACES);
            format!("{subj} {place}")
        } else {
            format!("{adj} {subj}")
        };
        out.push(phrase);
    }
    out
}

/// Generate `count` distinct whisper-quiet awakening prompts for the Assistant bar.
pub fn awaken_vibe_chips(salt: u64, count: usize) -> Vec<String> {
    let mut rng = Rng::new(salt ^ 0xA4A4_E001);
    let mut indices: Vec<usize> = (0..AWAKEN_VIBES.len()).collect();
    let mut out = Vec::with_capacity(count);
    for _ in 0..count.min(indices.len()) {
        let pick = rng.usize(indices.len());
        let idx = indices.swap_remove(pick);
        out.push(AWAKEN_VIBES[idx].to_owned());
    }
    out
}

/// Turn an optional vibe phrase into a clean title-case folder name (e.g. `"Thawing Obsidian"`).
pub fn folder_name_for_vibe(vibe: Option<&str>) -> String {
    let Some(raw) = vibe.map(str::trim).filter(|s| !s.is_empty()) else {
        return "Chimera".into();
    };
    let words: Vec<String> = raw
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(3)
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => {
                    let mut s = first.to_uppercase().to_string();
                    s.push_str(&chars.as_str().to_lowercase());
                    s
                }
                None => String::new(),
            }
        })
        .collect();
    if words.is_empty() {
        "Chimera".into()
    } else {
        words.join(" ")
    }
}

#[derive(Clone, Copy)]
enum Mood {
    Crystal,
    BronzePulse,
    DeepWater,
    Obsidian,
    Cosmos,
    Organic,
}

fn classify_mood(vibe: Option<&str>, rng: &mut Rng) -> Mood {
    if let Some(raw) = vibe {
        let v = raw.to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| v.contains(w));
        if has(&[
            "ice", "frost", "glass", "crystal", "snow", "winter", "glacier", "silver", "ijs",
            "glas", "kristal", "dawn", "light",
        ]) {
            return Mood::Crystal;
        }
        if has(&[
            "bronze", "monsoon", "temple", "bell", "drum", "pulse", "earth", "wood", "cedar",
            "thunder", "koper", "regen", "ritme", "kala",
        ]) {
            return Mood::BronzePulse;
        }
        if has(&[
            "water",
            "ocean",
            "sea",
            "underwater",
            "cathedral",
            "rain",
            "mist",
            "fog",
            "tidal",
            "salt",
            "zee",
            "mist",
            "velvet",
        ]) {
            return Mood::DeepWater;
        }
        if has(&[
            "obsidian", "dark", "shadow", "void", "night", "bone", "hollow", "dusk", "donker",
            "nacht", "schaduw", "molten", "rust",
        ]) {
            return Mood::Obsidian;
        }
        if has(&[
            "orbit",
            "space",
            "comet",
            "cassette",
            "static",
            "lightning",
            "amber",
            "phosphor",
            "ruimte",
            "ster",
            "cosmos",
        ]) {
            return Mood::Cosmos;
        }
    }
    *rng.pick(&[
        Mood::Crystal,
        Mood::BronzePulse,
        Mood::DeepWater,
        Mood::Obsidian,
        Mood::Cosmos,
        Mood::Organic,
    ])
}

struct ScaleSpec {
    name: &'static str,
    root_midi: i32,
    intervals: &'static [i32],
}

const SCALES: &[ScaleSpec] = &[
    ScaleSpec {
        name: "D Dorian",
        root_midi: 50,
        intervals: &[0, 2, 3, 5, 7, 9, 10, 12, 14, 15, 19],
    },
    ScaleSpec {
        name: "F Lydian",
        root_midi: 53,
        intervals: &[0, 2, 4, 6, 7, 9, 11, 12, 14, 18, 19],
    },
    ScaleSpec {
        name: "E Phrygian",
        root_midi: 52,
        intervals: &[0, 1, 3, 5, 7, 8, 10, 12, 13, 15, 19],
    },
    ScaleSpec {
        name: "C Hirajoshi",
        root_midi: 48,
        intervals: &[0, 2, 3, 7, 8, 12, 14, 15, 19, 20, 24],
    },
    ScaleSpec {
        name: "A Hijaz",
        root_midi: 45,
        intervals: &[0, 1, 4, 5, 7, 8, 10, 12, 13, 16, 19],
    },
    ScaleSpec {
        name: "G Pentatonic",
        root_midi: 43,
        intervals: &[0, 2, 5, 7, 10, 12, 14, 17, 19, 22, 24],
    },
];

fn midi_note_name(midi: i32) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    let clamped = midi.clamp(36, 84);
    let pc = (clamped % 12) as usize;
    let octave = clamped / 12 - 1;
    format!("{}{octave}", NAMES[pc])
}

fn generate_phrase(scale: &ScaleSpec, loop_beats: f64, rng: &mut Rng) -> String {
    let count = 7 + rng.usize(5); // 7..11 spacious notes
    let contour = rng.usize(4);
    let mut lines = Vec::with_capacity(count);
    let mut cursor = 0.0_f64;

    for i in 0..count {
        if cursor >= loop_beats - 0.75 {
            break;
        }
        let u = i as f64 / count.max(1) as f64;
        let idx = match contour {
            // Rising bloom with an anchor bass
            0 => {
                if i == 0 || i == count / 2 {
                    rng.usize(2)
                } else {
                    (2 + (u * (scale.intervals.len() - 3) as f64) as usize + rng.usize(2))
                        .min(scale.intervals.len() - 1)
                }
            }
            // Suspended call and answer
            1 => {
                if i % 2 == 0 {
                    rng.usize(4)
                } else {
                    (4 + rng.usize(scale.intervals.len().saturating_sub(4)))
                        .min(scale.intervals.len() - 1)
                }
            }
            // Pendulum arch
            2 => {
                let arch = 1.0 - (2.0 * u - 1.0).abs();
                let target = (arch * (scale.intervals.len() - 1) as f64).round() as usize;
                target.clamp(0, scale.intervals.len() - 1)
            }
            // Sparse cloud
            _ => rng.usize(scale.intervals.len()),
        };
        let pitch = scale.root_midi + scale.intervals[idx];
        let mut note = midi_note_name(pitch);
        // Subtle organic microtonal inflection on ~35% of upper notes.
        if i > 0 && idx >= 3 && rng.usize(3) == 0 {
            let cents: i32 = *rng.pick(&[-24, -14, 14, 22, 31]);
            if cents > 0 {
                note.push_str(&format!("+{cents}c"));
            } else {
                note.push_str(&format!("{cents}c"));
            }
        }
        let dur = ((rng.range(2.2, 5.8)) * 4.0).round() / 4.0;
        let dur = dur.min((loop_beats - cursor).max(0.75));
        let vel = ((rng.range(0.42, 0.72)) * 100.0).round() / 100.0;
        let start = (cursor * 4.0).round() / 4.0;
        lines.push(format!("{start:.2}  {note:<8} {dur:.2}  {vel:.2}"));

        let step = ((rng.range(0.75, 2.75)) * 4.0).round() / 4.0;
        cursor += step;
    }
    if lines.is_empty() {
        lines.push(format!(
            "0.00  {}  4.00  0.58",
            midi_note_name(scale.root_midi)
        ));
    }
    lines.join("\n") + "\n"
}

fn pick_four_corners(preferred: &[&str], rng: &mut Rng) -> [String; 4] {
    let mut chosen: Vec<&str> = Vec::with_capacity(4);
    for &p in preferred {
        if chosen.len() < 4 && !chosen.contains(&p) {
            chosen.push(p);
        }
    }
    while chosen.len() < 4 {
        let candidate = *rng.pick(&ARCHETYPES);
        if !chosen.contains(&candidate) {
            chosen.push(candidate);
        }
    }
    // Gently rotate so the same corner isn't always corner A.
    let rot = rng.usize(4);
    chosen.rotate_left(rot);
    [
        chosen[0].into(),
        chosen[1].into(),
        chosen[2].into(),
        chosen[3].into(),
    ]
}

/// Seed a unique, living Nada Shesha universe shaped by an optional vibe phrase and salt.
///
/// Every call with a fresh salt generates a distinct Chimera quartet, FX chain, musical
/// scale, phrasing contour, and microtonal inflections — and optionally pairs it with a
/// breathing Kala companion track.
pub fn seed_chimera_universe(vibe: Option<&str>, salt: u64) -> Project {
    let vibe_hash = vibe.map_or(0, hash_str);
    let mut rng = Rng::new(salt ^ vibe_hash.rotate_left(17));
    let mood = classify_mood(vibe, &mut rng);

    let num = |v: f64| Setting::Number((v * 1000.0).round() / 1000.0);
    let choice = |v: &str| Setting::Choice(v.into());

    struct MoodRecipe {
        corners: &'static [&'static str],
        scales: &'static [usize],
        tempo: (f64, f64),
        add_kala: bool,
        kala_law: &'static str,
        kala_matter: &'static str,
    }
    let recipe = match mood {
        Mood::Crystal => MoodRecipe {
            corners: &["bowed_glass", "ice_marimba", "breath_voice"],
            scales: &[1, 3, 5],
            tempo: (62.0, 82.0),
            add_kala: rng.usize(3) == 0,
            kala_law: "drop",
            kala_matter: rng.pick(&["ice", "clay"]),
        },
        Mood::BronzePulse => MoodRecipe {
            corners: &["shamisen_pluck", "bronze_reed", "plucked_membrane"],
            scales: &[0, 4, 2],
            tempo: (74.0, 98.0),
            add_kala: true,
            kala_law: rng.pick(&["cycle", "weave"]),
            kala_matter: rng.pick(&["tabla", "clay", "bronze", "wood"]),
        },
        Mood::DeepWater => MoodRecipe {
            corners: &["bansuri_flute", "throat_choir", "bowed_glass"],
            scales: &[0, 1, 5],
            tempo: (56.0, 74.0),
            add_kala: rng.usize(2) == 0,
            kala_law: "mycelium",
            kala_matter: rng.pick(&["water", "clay"]),
        },
        Mood::Obsidian => MoodRecipe {
            corners: &["sub_organ", "electric_bow", "sadness_piano"],
            scales: &[2, 4, 3],
            tempo: (58.0, 78.0),
            add_kala: rng.usize(2) == 0,
            kala_law: rng.pick(&["swarm", "mycelium"]),
            kala_matter: "obsidian",
        },
        Mood::Cosmos => MoodRecipe {
            corners: &["lovers_pad", "vapor_brass", "imagine_saw"],
            scales: &[1, 0, 3],
            tempo: (66.0, 88.0),
            add_kala: rng.usize(3) == 0,
            kala_law: "swarm",
            kala_matter: "bronze",
        },
        Mood::Organic => MoodRecipe {
            corners: &["midwest_guitar", "bansuri_flute", "breath_voice"],
            scales: &[0, 5, 1],
            tempo: (64.0, 86.0),
            add_kala: rng.usize(2) == 0,
            kala_law: "cycle",
            kala_matter: rng.pick(&["tabla", "wood", "clay"]),
        },
    };
    let (preferred_corners, scale_choices, tempo_range, add_kala, kala_law, kala_matter) = (
        recipe.corners,
        recipe.scales,
        recipe.tempo,
        recipe.add_kala,
        recipe.kala_law,
        recipe.kala_matter,
    );

    let corners = pick_four_corners(preferred_corners, &mut rng);
    let scale = &SCALES[*rng.pick(scale_choices)];
    let tempo_bpm = rng.range(tempo_range.0, tempo_range.1).round();
    let loop_beats = *rng.pick(&[12.0, 16.0, 20.0]);
    let alive = (rng.range(0.28, 0.54) * 100.0).round() / 100.0;

    let chimera = Device {
        kind: "chimera".into(),
        corners: corners.to_vec(),
        params: BTreeMap::from([
            ("morph_x".into(), num(rng.range(0.22, 0.78))),
            ("morph_y".into(), num(rng.range(0.22, 0.78))),
            ("orbit_shape".into(), choice(rng.pick(&ORBITS))),
            ("orbit_depth".into(), num(rng.range(0.28, 0.62))),
            ("orbit_rate_hz".into(), num(rng.range(0.08, 0.28))),
            ("body_warp".into(), num(rng.range(-0.18, 0.24))),
            ("breath".into(), num(rng.range(0.28, 0.56))),
            ("mutate".into(), num(rng.range(0.06, 0.24))),
            ("stereo_spread".into(), num(rng.range(0.58, 0.86))),
            ("attack_ms".into(), num(rng.range(60.0, 280.0).round())),
            ("release_ms".into(), num(rng.range(900.0, 2200.0).round())),
        ]),
        ..Device::default()
    };

    let fx: Vec<Device> = match mood {
        Mood::Crystal => vec![
            Device {
                name: Some("erosion".into()),
                kind: "erosion".into(),
                params: BTreeMap::from([
                    ("material".into(), choice("frost")),
                    ("age".into(), num(rng.range(0.32, 0.62))),
                    ("exposure".into(), num(rng.range(0.35, 0.68))),
                    ("mix".into(), num(rng.range(0.32, 0.52))),
                ]),
                ..Device::default()
            },
            Device {
                name: Some("mirror".into()),
                kind: "mirror".into(),
                params: BTreeMap::from([
                    ("fold_ms".into(), num(rng.range(380.0, 860.0).round())),
                    ("antimatter".into(), num(rng.range(0.18, 0.45))),
                    ("mix".into(), num(rng.range(0.28, 0.48))),
                ]),
                ..Device::default()
            },
        ],
        Mood::Obsidian => vec![
            Device {
                name: Some("mirror".into()),
                kind: "mirror".into(),
                params: BTreeMap::from([
                    ("fold_ms".into(), num(rng.range(420.0, 920.0).round())),
                    ("antimatter".into(), num(rng.range(0.28, 0.58))),
                    ("mix".into(), num(rng.range(0.30, 0.52))),
                ]),
                ..Device::default()
            },
            Device {
                name: Some("erosion".into()),
                kind: "erosion".into(),
                params: BTreeMap::from([
                    ("material".into(), choice(rng.pick(&["rust", "wind"]))),
                    ("age".into(), num(rng.range(0.28, 0.58))),
                    ("mix".into(), num(rng.range(0.26, 0.48))),
                ]),
                ..Device::default()
            },
        ],
        Mood::DeepWater => vec![
            Device {
                name: Some("memory".into()),
                kind: "memory".into(),
                params: BTreeMap::from([
                    ("forgetting".into(), num(rng.range(0.45, 0.70))),
                    ("vividness".into(), num(rng.range(0.60, 0.85))),
                    ("drift_cents".into(), num(rng.range(10.0, 24.0).round())),
                    ("span_ms".into(), num(rng.range(640.0, 1100.0).round())),
                    ("mix".into(), num(rng.range(0.36, 0.54))),
                ]),
                ..Device::default()
            },
            Device {
                name: Some("erosion".into()),
                kind: "erosion".into(),
                params: BTreeMap::from([
                    ("material".into(), choice("moss")),
                    ("age".into(), num(rng.range(0.25, 0.52))),
                    ("mix".into(), num(rng.range(0.24, 0.44))),
                ]),
                ..Device::default()
            },
        ],
        _ => vec![
            Device {
                name: Some("memory".into()),
                kind: "memory".into(),
                params: BTreeMap::from([
                    ("forgetting".into(), num(rng.range(0.38, 0.64))),
                    ("vividness".into(), num(rng.range(0.58, 0.82))),
                    ("drift_cents".into(), num(rng.range(10.0, 22.0).round())),
                    ("span_ms".into(), num(rng.range(540.0, 980.0).round())),
                    ("mix".into(), num(rng.range(0.32, 0.50))),
                ]),
                ..Device::default()
            },
            Device {
                name: Some("gravity".into()),
                kind: "gravity".into(),
                params: BTreeMap::from([
                    ("mass".into(), num(rng.range(0.40, 0.68))),
                    ("orbit".into(), num(rng.range(0.38, 0.68))),
                    ("doppler".into(), num(rng.range(0.28, 0.56))),
                    ("damping".into(), num(rng.range(0.24, 0.44))),
                    ("mix".into(), num(rng.range(0.34, 0.54))),
                ]),
                ..Device::default()
            },
        ],
    };

    let reverb = Device {
        name: Some("reverb".into()),
        kind: "reverb".into(),
        params: BTreeMap::from([
            ("size".into(), num(rng.range(0.74, 0.94))),
            ("decay_s".into(), num(rng.range(4.2, 7.8))),
            ("damping".into(), num(rng.range(0.28, 0.52))),
            ("shimmer".into(), num(rng.range(0.18, 0.44))),
            ("mix".into(), num(1.0)),
        ]),
        ..Device::default()
    };
    let limiter = Device {
        name: Some("limiter".into()),
        kind: "limiter".into(),
        params: BTreeMap::from([
            ("ceiling_db".into(), num(-1.0)),
            ("release_ms".into(), num(120.)),
        ]),
        ..Device::default()
    };

    let notes = generate_phrase(scale, loop_beats, &mut rng);
    let add_alien_sparks = !add_kala && rng.usize(2) == 0;
    let mut order = vec!["chimera".into()];
    if add_kala {
        order.push("kala".into());
    } else if add_alien_sparks {
        order.push("sparks".into());
    }
    let has_companion = order.len() >= 2;
    let companion_name = order.get(1).cloned();

    let mut project = Project {
        tempo_bpm,
        key: scale.name.into(),
        alive,
        warp: if has_companion { 0.48 } else { 0.34 },
        field_gravity: if has_companion { 0.45 } else { 0.0 },
        tide: vec![
            TidePoint {
                beat: 0.0,
                value: 0.22,
                snap: false,
            },
            TidePoint {
                beat: loop_beats,
                value: 0.52,
                snap: false,
            },
            TidePoint {
                beat: loop_beats * 2.0,
                value: 0.14,
                snap: false,
            },
            TidePoint {
                beat: loop_beats * 3.0,
                value: 0.72,
                snap: false,
            },
            TidePoint {
                beat: loop_beats * 4.0,
                value: 0.28,
                snap: false,
            },
        ],
        order,
        return_order: vec!["room".into()],
        ..Project::default()
    };
    project.tracks.insert(
        "chimera".into(),
        Track {
            gain_db: -4.,
            chaos: Some(0.42),
            tide_follow: Some(0.55),
            field_x: Some(0.36),
            field_y: Some(0.38),
            field_orbit: if has_companion { 0.32 } else { 0.0 },
            instrument: Some(chimera),
            fx,
            sends: BTreeMap::from([("room".into(), -7.)]),
            clips: vec![Clip::Notes(NoteClip {
                start_beats: 0.,
                length_beats: loop_beats * 4.0,
                loop_beats: Some(loop_beats),
                notes,
            })],
            ..Track::default()
        },
    );
    if add_kala {
        let kala = Device {
            kind: "kala".into(),
            params: BTreeMap::from([
                ("law".into(), choice(kala_law)),
                ("matter".into(), choice(kala_matter)),
                ("cohesion".into(), num(rng.range(0.42, 0.72))),
                ("tension".into(), num(rng.range(0.32, 0.62))),
                ("body".into(), num(rng.range(0.45, 0.74))),
                ("alive".into(), num(rng.range(0.55, 0.82))),
                ("speed_hz".into(), num(rng.range(1.1, 2.4))),
                ("density".into(), num(rng.range(0.32, 0.56))),
            ]),
            ..Device::default()
        };
        project.tracks.insert(
            "kala".into(),
            Track {
                gain_db: -7.,
                chaos: Some(0.56),
                tide_follow: Some(0.62),
                field_x: Some(0.66),
                field_y: Some(0.60),
                field_orbit: 0.38,
                instrument: Some(kala),
                sends: BTreeMap::from([("room".into(), -11.)]),
                ..Track::default()
            },
        );
    } else if add_alien_sparks {
        let kit = Device {
            kind: "kit".into(),
            params: BTreeMap::from([
                ("style".into(), choice("neural_ritual")),
                ("punch".into(), num(0.58)),
                ("room".into(), num(0.54)),
                ("neural_morph".into(), num(rng.range(0.52, 0.84))),
            ]),
            ..Device::default()
        };
        let spark_notes = "\
0.50  68  0.55  0.60
3.25  72  0.35  0.54
6.00  73  1.45  0.58
8.75  69  0.50  0.56
10.50 70  0.80  0.52
";
        project.tracks.insert(
            "sparks".into(),
            Track {
                gain_db: -11.,
                chaos: Some(0.64),
                tide_follow: Some(0.70),
                field_x: Some(0.72),
                field_y: Some(0.56),
                field_orbit: 0.42,
                instrument: Some(kit),
                sends: BTreeMap::from([("room".into(), -9.)]),
                clips: vec![Clip::Notes(NoteClip {
                    start_beats: 0.,
                    length_beats: loop_beats * 4.0,
                    loop_beats: Some(loop_beats),
                    notes: spark_notes.into(),
                })],
                ..Track::default()
            },
        );
    }
    if let Some(comp) = companion_name {
        project.links.push(WarpLink {
            from: "chimera".into(),
            to: comp,
            sound_warp: (rng.range(0.34, 0.62) * 100.0).round() / 100.0,
            cadence_warp: (rng.range(0.28, 0.56) * 100.0).round() / 100.0,
            bidirectional: true,
        });
    }
    project.returns.insert(
        "room".into(),
        Bus {
            gain_db: -2.,
            fx: vec![reverb],
            ..Bus::default()
        },
    );
    project.master.fx.push(limiter);
    project
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn every_summon_is_valid_and_distinct() {
        let a = seed_chimera_universe(None, 101);
        let b = seed_chimera_universe(None, 202);
        let crystal = seed_chimera_universe(Some("glass insects at dawn"), 303);
        let bronze = seed_chimera_universe(Some("monsoon over bronze"), 404);
        let water = seed_chimera_universe(Some("cathedral underwater"), 505);
        let obsidian = seed_chimera_universe(Some("thawing obsidian"), 606);
        let cosmos = seed_chimera_universe(Some("forgotten cassette in orbit"), 707);

        for proj in [&a, &b, &crystal, &bronze, &water, &obsidian, &cosmos] {
            let text = proj.to_text().expect("serialize");
            let parsed = Project::parse(&text).expect("parse");
            nada_core::Engine::prepare(&parsed, Path::new("."), None).expect("engine prepare");
        }

        assert_ne!(a.to_text().unwrap(), b.to_text().unwrap());
        assert!(
            bronze.tracks.contains_key("kala"),
            "bronze monsoon summons Kala"
        );
        assert_eq!(
            folder_name_for_vibe(Some("thawing obsidian!")),
            "Thawing Obsidian"
        );
        assert_eq!(folder_name_for_vibe(Some("   ")), "Chimera");
    }

    #[test]
    fn word_soup_chips_are_non_empty_and_shift_with_salt() {
        let a = world_vibe_chips(1, 4);
        let b = world_vibe_chips(999, 4);
        assert_eq!(a.len(), 4);
        assert_ne!(a, b);
        let wake = awaken_vibe_chips(42, 3);
        assert_eq!(wake.len(), 3);
    }
}
