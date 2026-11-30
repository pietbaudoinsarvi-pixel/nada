//! `Guide` · Nada Shesha's alternative single-focus, AI-directed music-making & mentor interface.
//!
//! Core design principles:
//! 1. **Strictly one calm focus element at a time**: Spark prompt, A/B/C live-auditionable choice
//!    cards, 4–6 soulful controls with compass anchors, Full-Song Arrangement & Living Automation,
//!    Voice Hum/Sketch → AI Instrument, Field Cross-Warp mini-card, or AI Master & Export.
//! 2. **Always grounded in the bigger picture**: Top Journey ribbon + live miniature Tension/Chaos
//!    arc showing the whole song and highlighting exactly where you are working right now.
//! 3. **Adaptive Nada Shesha Mentor**: Learns your experience level slowly over time (`Verkenner` →
//!    `Bouwer` → `Alchemist`, persisted in `studio.json`) AND responds immediately on command
//!    ("te beginner / te basic" or "simpeler"), teaching *why* each musical move works.
//! 4. **Whole-Song Composition & Living Automation**: One-click full-song arcs (48–64 bars) with
//!    breathing `gain_db` & `cutoff_hz` automation lanes and live `▶ Proefluister` auditioning.
//! 5. **Every full-Studio capability potentially reachable** + calm "Ook mogelijk (buiten het plan)"
//!    discovery hints for extra DSPs & effects outside the current blueprint.

mod crafter;

use super::*;
use crate::model::{add_track, device};
use eframe::egui::{
    Align, Color32, Frame, Id, Layout, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind,
};
use nada_core::{
    cadence::{CadenceTarget, SpeechProfile, UnderlayerStyle},
    devices::{Control, spec},
    master::MasterStyle,
    project::{Setting, WarpLink},
    rigs::EmoRigStyle,
};

// Warm obsidian-walnut surface harmonizing strictly with theme.rs (zero cold blue-slate split).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MentorLevel {
    Verkenner = 0,
    Bouwer = 1,
    Alchemist = 2,
}

impl MentorLevel {
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Verkenner,
            1 => Self::Bouwer,
            _ => Self::Alchemist,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Verkenner => "Verkenner",
            Self::Bouwer => "Bouwer",
            Self::Alchemist => "Alchemist",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Verkenner => Self::Bouwer,
            Self::Bouwer => Self::Alchemist,
            Self::Alchemist => Self::Verkenner,
        }
    }

    pub fn max_knobs(self) -> usize {
        match self {
            Self::Verkenner => 4,
            Self::Bouwer => 6,
            Self::Alchemist => 10,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChoiceStep {
    SoundCraft,
    CadenceAndPauses,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TweakTarget {
    Track(Option<String>),
    GlobalWarp,
    EffectKind(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FocusKind {
    Spark,
    Choices(ChoiceStep),
    SoulTweaker(TweakTarget),
    FieldMini,
    SimpleArrangement,
    VoiceSketch,
    SongKits,
    MasterExport,
}

#[derive(Default)]
pub struct GuideState {
    pub selected_step: Option<String>,
    starter_open: bool,
    pub detour: Option<(String, String, FocusKind)>,
    pub last_applied: Option<String>,
    /// Key of the currently dismissed Wekker whisper chip, if any.
    pub dismissed_whisper: Option<String>,
    pub show_all_studio_tools: bool,
    pub(crate) crafter: crafter::Crafter,
}

pub use nada_core::cadence::apply_whole_song_arc;

/// Human-readable Dutch knob labels for Guide tweakers.
fn knob_label_nl(device_kind: &str, knob: &str) -> String {
    let known = match (device_kind, knob) {
        ("guitar", "style") => Some("Gitaar-karakter"),
        ("guitar", "voicing") => Some("Akkoord-voicing"),
        ("guitar", "strum_ms") => Some("Strum-snelheid (ms)"),
        ("guitar", "grit") => Some("Voorversterker Grit"),
        ("guitar", "twang") => Some("Twang & Snijkracht"),
        ("guitar", "ring") => Some("Open Snaar-halo"),
        ("guitar", "damping") => Some("Demping"),
        ("guitar", "body_res") => Some("Klankkast-resonantie"),
        ("bansuri", "style") => Some("Fluit-type"),
        ("bansuri", "breath") => Some("Ademlucht"),
        ("bansuri", "meend_ms") => Some("Meend Glijtijd (ms)"),
        ("bansuri", "vibrato_depth") => Some("Vibrato-diepte"),
        ("bansuri", "warmth") => Some("Warmte"),
        ("chimera", "morph_x") => Some("Morph Horizontaal (X)"),
        ("chimera", "morph_y") => Some("Morph Verticaal (Y)"),
        ("chimera", "body_warp") => Some("Boventoon-vervorming"),
        ("chimera", "orbit_depth") => Some("Zelfstandige Baan"),
        ("chimera", "mutate") => Some("Levendigheid (Mutate)"),
        ("chimera", "breath") => Some("Organische Adem"),
        ("kala", "law") => Some("Tijdswet"),
        ("kala", "matter") => Some("Materiaal"),
        ("kala", "cohesion") => Some("Samenhang"),
        ("kala", "tension") => Some("Ritmische Spanning"),
        ("kala", "alive") => Some("Levendigheid (Alive)"),
        ("kit", "style") => Some("Kit-karakter"),
        ("kit", "punch") => Some("Slagkracht (Punch)"),
        ("kit", "tone") => Some("Klankkleur"),
        ("kit", "room") => Some("Ruimte"),
        ("kit", "taiko_depth") => Some("Taiko Diepte"),
        ("synth", "cutoff_hz") => Some("Helderheid (Cutoff)"),
        ("synth", "resonance") => Some("Resonantie"),
        ("synth", "detune_cents") => Some("Ontstemming (Cents)"),
        ("synth", "sub") => Some("Sub-bas"),
        ("synth", "unison") => Some("Unison-stemmen"),
        ("neural_amp", "morph") => Some("Amp Morph (A ↔ B)"),
        ("neural_amp", "input_db") => Some("Ingangs-drive (dB)"),
        ("neural_amp", "mutate") => Some("Circuit-vervorming"),
        ("neural_amp", "cabinet") => Some("Speakerkast"),
        ("neural_amp", "route") => Some("Keten-routing"),
        ("neural_amp", "sag") => Some("Buizen-sag"),
        ("memory", "forgetting") => Some("Vergeten (Mist)"),
        ("memory", "drift_cents") => Some("Toonhoogte-drift"),
        ("erosion", "material") => Some("Verwering-type"),
        ("erosion", "age") => Some("Verwering-leeftijd"),
        ("mirror", "antimatter") => Some("Antimatter Schaduw"),
        ("mirror", "fold_ms") => Some("Palindroom-lengte (ms)"),
        ("gravity", "mass") => Some("Zwaartekracht-massa"),
        ("symbiosis", "bond") => Some("Ecologische Band"),
        ("reverb", "shimmer") => Some("Shimmer Glans"),
        ("reverb", "decay_s") => Some("Nagalmduur (s)"),
        ("filter", "cutoff_hz") => Some("Helderheid (Cutoff)"),
        ("compressor", "threshold_db") => Some("Drempel (dB)"),
        ("saturation", "drive_db") => Some("Verzadiging (Drive)"),
        ("modulation", "mode") => Some("Modulatie-type"),
        ("width", "width") => Some("Stereobreedte"),
        (_, "mix") => Some("Droog / Nat (Mix)"),
        (_, "output_db") => Some("Uitgangsniveau (dB)"),
        (_, "cutoff_hz") => Some("Helderheid (Cutoff)"),
        _ => None,
    };
    if let Some(lbl) = known {
        return lbl.to_owned();
    }
    let clean = knob.replace('_', " ");
    let mut chars = clean.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => clean,
    }
}

/// Plain-Dutch explanation of soulful knobs adapted to depth.
fn explain_knob(device_kind: &str, knob: &str) -> &'static str {
    match (device_kind, knob) {
        ("guitar", "style") => {
            "Karakter van de gitaar: open Midwest Emo chime, agressieve Emo Drive bite, Shamisen of warme bas."
        }
        ("guitar", "voicing") => {
            "Breidt elke noot uit tot echte Math Rock / Midwest Emo akkoorden (FACGCE maj9, DAEAC#E add9, m11, cluster_bite, overtone_wall)."
        }
        ("guitar", "strum_ms") => {
            "Snelheid waarmee het plectrum fysiek over de snaren raakt (afwisselend neer- en opslag)."
        }
        ("guitar", "grit") => {
            "Analoge voorversterker-crunch: laat maj7/add9-intervallen rijk schuren vóór de Neural Amp."
        }
        ("guitar", "twang") => "Heldere single-coil snijkracht en plectrum-attack.",
        ("guitar", "ring") => {
            "Laat open FACGCE-snaren sympathetisch meezingen als een zwevende halo."
        }
        ("bansuri", "style") => {
            "Warme Indiase bamboe-bansuri of donkere, ademende Japanse shakuhachi."
        }
        ("bansuri", "breath") => "Hoeveel houtige ademlucht door de fluittoon heen ruist.",
        ("bansuri", "meend_ms") => {
            "Lengte van vloeiende legato-glijtonen (meend) bij overlappende noten."
        }
        ("bansuri", "vibrato_depth") => "Hoe diep de aangehouden toon organisch wiegt.",
        ("chimera", "morph_x") => {
            "Beweegt het timbre horizontaal tussen de 4 spectrale DNA-hoeken (A/C ↔ B/D)."
        }
        ("chimera", "morph_y") => {
            "Beweegt het timbre verticaal tussen de boven- en onderhoeken (A/B ↔ C/D)."
        }
        ("chimera", "body_warp") => {
            "Buigt boventonen uit de harmonische reeks: negatief = gong, positief = glazen bel."
        }
        ("chimera", "orbit_depth") => {
            "Hoe ver het klankpunt zelfstandig ronddwaalt over de vier hoeken."
        }
        ("chimera", "mutate") => {
            "Laat elke boventoon subtiel eigen leven leiden zodat geen twee noten identiek klinken."
        }
        ("chimera", "breath") => "Mengt gefilterde adem en organische ruis door de hybride klank.",
        ("kala", "law") => {
            "Tijdswet: cycle (tala/sam), weave (Afrikaanse 3-tegen-2), drop (stenen), swarm (zwerm) of mycelium."
        }
        ("kala", "matter") => "Materiaal: huid, hout, brons, obsidiaan, water of ijs.",
        ("kala", "cohesion") => {
            "Hoe strak de zes ritmeknopen samen op één puls blijven (laag = zwevende zwerm)."
        }
        ("kala", "tension") => {
            "Verhoogt de ritmische spanning: meer tihai-cadensen of fellere polyritmiek."
        }
        ("kala", "alive") => {
            "Laat elke aanslag organisch verschuiven in timing, plek en materiaal."
        }
        ("neural_amp", "morph") => {
            "Vloeit traploos tussen amp-model A en amp-model B in de neurale keten."
        }
        ("neural_amp", "input_db") => {
            "Duwt het signaal harder de amp in voor meer bijt en compressie."
        }
        ("neural_amp", "mutate") => {
            "Buigt het virtuele versterkercircuit voor gebroken, levende randjes."
        }
        ("neural_amp", "cabinet") => {
            "Speakerkast: van Open 1x12 / Vintage 4x12 tot Cathedral Horn en Glass Resonator."
        }
        ("memory", "forgetting") => {
            "Laat herhaalde frasen wegzakken in warme mist, terwijl nieuwe noten helder oplichten."
        }
        ("memory", "drift_cents") => "Laat herinneringen langzaam in toonhoogte wegdrijven.",
        ("erosion", "material") => {
            "Verwering: rust (knetter), frost (kristal), wind (hol) of moss (zacht organisch)."
        }
        ("erosion", "age") => "Hoeveel verwering het geluid standaard meedraagt.",
        ("mirror", "antimatter") => {
            "Voegt een frequentieverschoven schaduw toe die voorspelbare grondtonen wegtrekt."
        }
        ("mirror", "fold_ms") => {
            "Lengte van de achteruit-gevouwen palindroom-reflecties bij elke aanslag."
        }
        ("gravity", "mass") => {
            "Hoe sterk diepe bas de zes frequentiebanden in omloopbanen slingeren laat."
        }
        ("symbiosis", "bond") => {
            "Ecologische band met partner-spoor: predator (jaagt), mutual (resoneert) of parasite (voedt zich)."
        }
        ("reverb", "shimmer") => "Mengt een octaaf-hoge glinsterende laag in de nagalmstaart.",
        ("reverb", "decay_s") => "Hoe lang de ruimte doorklinkt.",
        ("filter", "cutoff_hz") => {
            "Opent of sluit de helderheid · ideaal voor automatische opbouw-sweeps."
        }
        ("compressor", "threshold_db") => {
            "Vanaf welk niveau pieken worden opgevangen (of weggedrukt door sidechain)."
        }
        ("saturation", "drive_db") => "Warme tape/tube verzadiging of agressieve wavefold.",
        ("modulation", "mode") => "Chorus, flanger, phaser, ring_mod of buitenaardse freq_shift.",
        ("width", "width") => {
            "Stereobreedte (0 = mono, >1 = extra wijd) met strakke mono-bas eronder."
        }
        _ => "Vormt het klankkarakter live terwijl je speelt.",
    }
}

/// Detect explicit skill-level adjustment commands ("te beginner / te basic" vs "simpeler").
pub fn detect_level_command(text: &str) -> Option<(MentorLevel, &'static str)> {
    let q = text.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| q.contains(w));
    if has(&[
        "te beginner",
        "te basic",
        "te simpel",
        "schroef op",
        "meer diepgang",
        "expert",
        "alchemist",
        "complexer",
    ]) {
        return Some((
            MentorLevel::Alchemist,
            "Duidelijk · ik schroef het niveau direct op naar Alchemist! Je krijgt nu diepere DSP-uitleg, extra knoppen en scherpere mix/automation-tips.",
        ));
    }
    if has(&["iets dieper", "bouwer", "gemiddeld", "gevorderd"]) {
        return Some((
            MentorLevel::Bouwer,
            "Niveau staat nu op Bouwer: focus op muzikaal vakmanschap, spanning, headroom en levende automation.",
        ));
    }
    if has(&[
        "simpeler",
        "rustiger",
        "minder knoppen",
        "verkenner",
        "basis",
        "makkelijker",
    ]) {
        return Some((
            MentorLevel::Verkenner,
            "Helemaal goed · terug naar Verkenner: maximaal 4 kernknoppen en heldere uitleg zonder jargon.",
        ));
    }
    None
}

/// Instant comprehensive router covering ALL instruments, ALL 15 Studio effects, Voice Sketch,
/// Arrangement/Automation, Field, Cadence, Paint, and Mastering.
pub fn route_tweak_request(
    text: &str,
    project: &Project,
) -> Option<(String, String, FocusKind, String)> {
    let q = text.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| q.contains(w));

    // 0. Zielen artist/style neural blender
    if has(&[
        "songkit",
        "hendrix",
        "miles",
        "shpongle",
        "sphongle",
        "avicii",
        "avicci",
        "nirvana",
        "kurt",
        "cannons",
        "infected",
        "adagio",
        "springsteen",
        "tears",
        "bryan",
        "ghostkeeper",
        "thievery",
        "la femme",
        "lebanese",
        "klangkarussell",
    ]) {
        return Some((
            "Zielen · 15 Artiesten & Stijlen Mengen".into(),
            "Kies 1 tot 3 Zielen, vink per artiest de gewenste lagen aan en meng ze direct met live Field Cross-Warp en Arya/Lyria sample-recepten.".into(),
            FocusKind::SongKits,
            "Kies links tot 3 Zielen of laad rechts met één klik een Curated Multi-Kit Combo, pas de 6 laag-knoppen aan en klik 'Meng in Project →'.".into(),
        ));
    }

    // 1. Voice hum / recording -> AI instrument sketch
    if has(&[
        "voice",
        "voice_sketch",
        "stem-schets",
        "neurie",
        "neuri",
        "opnem",
        "microfoon",
        "mic",
        "lyria",
        "sketch",
        "inzingen",
        "inspreken",
    ]) {
        return Some((
            "Voice Sketch → AI Instrument / Drone".into(),
            "Neem je geneurie of spraak op en laat Lyria/Stability/Fal er een instrumentpartij of solo van maken, of distilleer hem naar een Neural Drone.".into(),
            FocusKind::VoiceSketch,
            "Klik op 'Start microfoon-opname', neurie of spreek je idee in, en kies daarna of je er met AI een instrument/solo van laat maken (Sketch), een Neural Voice-Drone van bouwt of Osho-pauzes uit haalt.".into(),
        ));
    }

    // 2. Direct track name match
    for name in &project.order {
        if q.contains(&name.to_ascii_lowercase()) {
            let kind = project
                .tracks
                .get(name)
                .and_then(|t| t.instrument.as_ref())
                .map_or("audio", |d| d.kind.as_str());
            return Some((
                format!("Tweak: {name} ({kind})"),
                "Gerichte zielknoppen, 3 kompas-uitersten en extra Studio-effecten voor dit spoor."
                    .into(),
                FocusKind::SoulTweaker(TweakTarget::Track(Some(name.clone()))),
                format!(
                    "Spoor '{name}' ({kind}) staat klaar. Gebruik 'Alleen dit spoor ↔ In de mix' om gericht te luisteren, en kijk onderaan bij 'Ook mogelijk (buiten het plan)' voor extra effecten die je erbij kunt klikken."
                ),
            ));
        }
    }

    // 3. ALL 15 Studio effects reachable directly by name or musical intent!
    for (fx_kind, keywords, title, explanation) in [
        (
            "neural_amp",
            &["amp", "neural", "buizen", "overdrive", "cabinet", "grit"][..],
            "Effect: Neural Amp",
            "Morph twee versterkers (Boutique Tube, Tweed Grit, High-Gain WaveNet, Broken Silicon of eigen .nam-rigs) door Open 1x12, Vintage 4x12, Cathedral Horn of Glass Resonator.",
        ),
        (
            "mirror",
            &["mirror", "spiegel", "antimatter", "palindroom"][..],
            "Effect: Mirror",
            "Vouwt elke aanslag om in een palindroom. Met 'Antimatter' trek je de voorspelbare grondtoon weg voor een krachtig Wekker-drempelmoment.",
        ),
        (
            "erosion",
            &[
                "erosion", "roest", "rust", "frost", "vorst", "moss", "mos", "wind", "verwer",
            ][..],
            "Effect: Erosion",
            "Vier organische verweringen: Moss (zachte onderlaag), Rust (gruizig emo/punk randje), Frost (kristallen in stilte) en Wind (holle adem).",
        ),
        (
            "memory",
            &["memory", "geheugen", "herinnering", "mist"][..],
            "Effect: Memory",
            "Herhalingen zakken weg in warme, licht ontstemde mist ('Forgetting' + 'Drift'), terwijl verrassende nieuwe noten helder en wijd opbloeien.",
        ),
        (
            "gravity",
            &["gravity", "zwaartekracht", "doppler"][..],
            "Effect: Gravity",
            "Bas-energie slingert zes frequentiebanden in omloopbanen door het stereobeeld met subtiele Doppler-pitchbeweging.",
        ),
        (
            "symbiosis",
            &["symbiosis", "ecosysteem", "predator", "parasiet", "mutual"][..],
            "Effect: Symbiosis",
            "Koppelt twee sporen ecologisch via sidechain: laat dit spoor jagen op (predator), meeresoneren met (mutual) of zich voeden aan (parasite) een ander spoor.",
        ),
        (
            "reverb",
            &["reverb", "galm", "shimmer", "ruimte", "cathedral", "freeze"][..],
            "Effect: Reverb & Shimmer",
            "Van intieme kamer tot eindeloze kathedraal. 'Shimmer' voegt een octaaf-hoge zwevende laag toe; 'Freeze' bevriest één akkoord als drone.",
        ),
        (
            "delay",
            &["delay", "echo", "ping"][..],
            "Effect: Delay",
            "Tempo-gesyncte echo's met Ping-Pong stereo, donkere Feedback Cutoff en oneindige Freeze.",
        ),
        (
            "filter",
            &["filter", "cutoff", "sweep", "lowpass", "highpass"][..],
            "Effect: Filter",
            "Beweeg de helderheid met Low-Pass, Band-Pass of High-Pass · supersterk om te automatiseren tijdens een opbouw.",
        ),
        (
            "compressor",
            &["compressor", "compressie", "punch", "sidechain", "duck"][..],
            "Effect: Compressor",
            "Houdt dynamiek strak, geeft punch met langere attack, of laat een pad subtiel ademen op je kick via sidechain.",
        ),
        (
            "saturation",
            &["saturation", "verzadig", "tape", "tube", "warmte", "fold"][..],
            "Effect: Saturation",
            "Voegt analoge Tape-, Tube-, Hard-Clip- of Wavefold-boventonen toe om sporen dikker en levendiger te maken.",
        ),
        (
            "modulation",
            &[
                "modulation",
                "chorus",
                "flanger",
                "phaser",
                "ring_mod",
                "freq_shift",
            ][..],
            "Effect: Modulation",
            "Van klassieke brede Chorus/Phaser tot buitenaardse Ring Mod en lineaire Frequency Shift.",
        ),
        (
            "eq",
            &["eq", "equalizer", "laag", "hoog", "modder", "helder"][..],
            "Effect: EQ",
            "Ruimt modder onder 250 Hz op met Low Cut / Shelf en geeft lucht of aanwezigheid zonder de mix te overladen.",
        ),
        (
            "width",
            &["width", "breed", "stereo", "mono"][..],
            "Effect: Stereo Width",
            "Verbreedt je harmonie terwijl 'mono_below_hz' het laag onder 120 Hz strak in het midden houdt.",
        ),
        (
            "limiter",
            &["limiter", "plafond", "clipping"][..],
            "Effect: Limiter",
            "Bewaakt je absolute piekplafond (bijv. -1.0 dB) zodat niets ooit digitaal overstuurt.",
        ),
    ] {
        if has(keywords) {
            return Some((
                title.into(),
                "Volledige controle & uitleg over dit specifieke Studio-effect, direct op je actieve spoor.".into(),
                FocusKind::SoulTweaker(TweakTarget::EffectKind(fx_kind.into())),
                explanation.into(),
            ));
        }
    }

    // 4. Instruments
    for (inst_kind, keywords, label_nl) in [
        (
            "guitar",
            &[
                "gitaar", "guitar", "akkoord", "chord", "math", "emo", "strum",
            ][..],
            "gitaar",
        ),
        (
            "bansuri",
            &["bansuri", "fluit", "flute", "shakuhachi", "meend"][..],
            "bansuri",
        ),
        (
            "chimera",
            &["chimera", "onderlaag", "bed", "drone", "pad"][..],
            "chimera",
        ),
        (
            "kala",
            &["kala", "ritme", "percussie", "zwerm", "mycelium"][..],
            "kala",
        ),
        (
            "kit",
            &["drum", "kit", "kick", "snare", "taiko"][..],
            "drumkit",
        ),
        (
            "synth",
            &["synth", "bas", "bass", "saw", "analoog"][..],
            "synth",
        ),
        (
            "sampler",
            &["sampler", "sample", "chop", "slice"][..],
            "sampler",
        ),
        (
            "texture",
            &["texture", "granular", "korrel", "cloud"][..],
            "texture",
        ),
    ] {
        if has(keywords) {
            let found = project
                .order
                .iter()
                .find(|n| {
                    project
                        .tracks
                        .get(*n)
                        .and_then(|t| t.instrument.as_ref())
                        .is_some_and(|d| d.kind == inst_kind)
                })
                .cloned();
            return Some((
                format!("Tweak: {}", found.as_deref().unwrap_or(label_nl)),
                "Zielknoppen, 3 kompas-uitersten en extra effecten voor dit instrument.".into(),
                FocusKind::SoulTweaker(TweakTarget::Track(found.clone())),
                match found {
                    Some(name) => format!(
                        "Spoor '{name}' staat klaar met zielknoppen en kompas-uitersten. Wil je ook noten of variaties laten componeren? Klik dan op 'Vraag Agent Nada'."
                    ),
                    None => format!(
                        "Er staat nog geen {label_nl}-spoor in dit project. Klik onderaan op 'Vraag Agent Nada' om hem direct muzikaal voor je te laten bouwen, of open '+ Alle Studio-gereedschappen'."
                    ),
                },
            ));
        }
    }

    // 5. Whole-song composition / automation / arrangement / warp / field / cadence / master
    if has(&[
        "heel nummer",
        "hele nummer",
        "automat",
        "volume",
        "beweeg",
        "opbouw",
        "arrangement",
        "structuur",
        "sectie",
        "saai",
        "gebeurt",
    ]) {
        return Some((
            "Heel Nummer & Levende Automation".into(),
            "Bouw een volledige 48-maten spanningsboog met ademende volume- & filter-automation · altijd met live Proefluister.".into(),
            FocusKind::SimpleArrangement,
            "Hier bouw je met één klik een volledige 48-maten boog (Intro → Opbouw → Drempel → Climax → Uitloop) én levende volume-/filter-automation zodat er elke 4–8 maten iets beweegt. Proefluister eerst, klik dan 'Kies deze'!".into(),
        ));
    }
    if has(&["warp", "chaos", "tide", "fluctu", "alive", "attractor"]) {
        return Some((
            "Tweak: Structuur ↔ Chaos & Neural Warp".into(),
            "Stuur de zelfluisterende 12-neuronen Echo-State Attractor, de globale Warp-diepte en Alive.".into(),
            FocusKind::SoulTweaker(TweakTarget::GlobalWarp),
            "Zet 'Warp' omhoog zodat de Echo-State Attractor live meeluistert: herhaling trekt het stuk de chaos in, Osho-stiltes kristalliseren terug naar structuur.".into(),
        ));
    }
    if has(&["field", "link", "kruis", "versmelt", "elkaar", "orbit"]) {
        return Some((
            "Focus: Field Cross-Warp".into(),
            "Smelt sporen live in elkaars STFT-spectrum en kadans/pauzes samen.".into(),
            FocusKind::FieldMini,
            "Met Auto-Weave verbind je sporen direct met STFT Sound-warp, Cadence-gravity en rustige orbits. Of open het volledige 2D Field.".into(),
        ));
    }
    if has(&[
        "cadence",
        "osho",
        "sadhguru",
        "maharishi",
        "pauze",
        "kadans",
        "stem",
    ]) {
        return Some((
            "Focus: Spraak-kadans & Osho-pauzes".into(),
            "Vertaal echte spreekritmes en dramatische stiltes naar Tide, Kala of Bansuri.".into(),
            FocusKind::Choices(ChoiceStep::CadenceAndPauses),
            "Proefluister eerst Osho-pauzes, Sadhguru-Kala of Maharishi-Bansuri in je eigen nummer voordat je ze vastzet.".into(),
        ));
    }
    if has(&["master", "export", "mp3", "wav", "afmak", "luid"]) {
        return Some((
            "Focus: AI Master & Exporteren".into(),
            "Eindkleur, loudness en export op studiokwaliteit.".into(),
            FocusKind::MasterExport,
            "Kies Streaming, Club, Vinyl of Cinema, luister Voor/Na en exporteer je nummer.".into(),
        ));
    }
    None
}

impl Studio {
    pub(crate) fn switch_main_mode(&mut self, mode: crate::MainMode) {
        if mode == self.main_mode {
            return;
        }
        self.finish_voice_mic();
        self.stop_all_auditions();
        if self.doc.is_none() {
            self.reset_start_audio();
        }
        self.main_mode = mode;
        self.songkits_open = false;
    }

    pub(crate) fn mentor_level(&self) -> MentorLevel {
        MentorLevel::from_u8(self.prefs.mentor_level)
    }

    pub(crate) fn set_mentor_level(&mut self, level: MentorLevel) {
        self.prefs.mentor_level = level as u8;
        self.send(Command::SavePreferences(self.prefs.clone()));
        self.notice(format!("Mentor-niveau aangepast naar {}", level.label()));
    }

    pub(crate) fn guide_current_step_label(&self) -> Option<String> {
        if let Some((title, _, _)) = &self.guide.detour {
            return Some(format!("Uitstapje · {title}"));
        }
        if self.main_mode != MainMode::Guide {
            return None;
        }
        self.doc
            .as_ref()
            .and_then(|doc| self.guide_plan_step(&doc.project))
            .map(|step| step.title.clone())
    }

    fn guide_plan_step<'a>(&self, project: &'a Project) -> Option<&'a nada_core::PlanStep> {
        let plan = project.plan.as_ref()?;
        self.guide
            .selected_step
            .as_ref()
            .and_then(|id| plan.steps.iter().find(|step| &step.id == id))
            .or_else(|| plan.active_step())
    }

    pub(crate) fn guide_focus_from_name(&mut self, focus: &str, doc: &Arc<Document>) {
        let low = focus.trim().to_ascii_lowercase();
        self.stop_all_auditions();
        self.guide.detour = None;
        if let Some(plan) = &doc.project.plan {
            let current = self
                .guide_plan_step(&doc.project)
                .and_then(|step| plan.steps.iter().position(|item| item.id == step.id))
                .unwrap_or(0);
            if let Some(step) = match low.as_str() {
                "next" => plan.steps.get(current + 1),
                "prev" | "previous" => plan.steps.get(current.saturating_sub(1)),
                _ => plan
                    .steps
                    .iter()
                    .find(|step| step.id.eq_ignore_ascii_case(focus)),
            } {
                self.guide.selected_step = Some(step.id.clone());
                return;
            }
        }
        if let Some((title, body, kind, advice)) = route_tweak_request(&low, &doc.project) {
            self.guide.detour = Some((title, body, kind));
            self.notice(advice);
        }
    }

    /// Gently grow mentor experience as the user completes steps and tweaks (never abruptly!).
    fn reward_mentor_xp(&mut self, delta: u32) {
        self.prefs.mentor_xp = self.prefs.mentor_xp.saturating_add(delta);
        let auto_level = if self.prefs.mentor_xp >= 28 {
            2
        } else if self.prefs.mentor_xp >= 10 {
            1
        } else {
            0
        };
        if auto_level > self.prefs.mentor_level {
            self.prefs.mentor_level = auto_level;
            self.notice(format!(
                "Mentor-niveau gegroeid naar {} (altijd bij te stellen)",
                self.mentor_level().label()
            ));
        }
        self.send(Command::SavePreferences(self.prefs.clone()));
    }

    pub(crate) fn start_guide_audition(
        &mut self,
        doc: &Arc<Document>,
        card_id: &str,
        candidate: Project,
    ) {
        self.claim_audition(AuditionOwner::GuideCard(card_id.to_owned()));
        let candidate_end = candidate
            .tracks
            .values()
            .flat_map(|t| t.clips.iter())
            .map(|c| {
                let (s, l) = crate::model::clip_range(c);
                s + l
            })
            .fold(0.0_f64, f64::max)
            .max(bar_beats(&candidate) * 4.0);
        // Bypass the 70ms preview throttle so rapid A/B/C audition clicks always swap cleanly.
        self.preview_at = None;
        self.send(Command::Preview(doc.clone(), Box::new(candidate)));
        if self.position.beat >= candidate_end {
            self.seek(0.0);
        }
        self.play_guide_audition();
    }

    pub(crate) fn guide_view(&mut self, ui: &mut Ui, doc: &Arc<Document>) -> f32 {
        use nada_core::PlanWorkform;
        let has_preview = self.pending_change.is_some();
        let coach = Panel::bottom("guide_coach")
            .frame(frame(PANEL, 12, 7).stroke(Stroke::new(1., NEON_SOFT)))
            .exact_size(if has_preview { 96. } else { 36. })
            .show(ui, |ui| {
                if has_preview {
                    self.preview_bar(ui);
                }
                ui.horizontal_wrapped(|ui| {
                    if !self.agent_nada.open && action(ui, "Vraag Agent Nada →", true).clicked() {
                        self.open_agent_nada();
                    }
                    for (title, description, focus) in [
                        (
                            "Zielen",
                            "Meng klanken en speelgebaren uit je gekozen Zielen.",
                            FocusKind::SongKits,
                        ),
                        (
                            "Field",
                            "Geef je sporen een plek in het klankveld.",
                            FocusKind::FieldMini,
                        ),
                        (
                            "Master",
                            "Vergelijk de eindmix op gelijk luistervolume.",
                            FocusKind::MasterExport,
                        ),
                    ] {
                        if cockpit_button(ui, title, false).clicked() {
                            self.stop_all_auditions();
                            self.guide.detour = Some((title.into(), description.into(), focus));
                        }
                    }
                    if cockpit_button(ui, "Studio", false).clicked() {
                        self.switch_main_mode(MainMode::Studio);
                    }
                });
            });
        let level = self.mentor_level();
        ui.horizontal(|ui| {
            ui.label(strong("Guide", 17.).color(NEON_BRIGHT));
            if ui
                .small_keycap(level.label())
                .on_hover_text("Hoeveel uitleg wil je bij de knoppen?")
                .clicked()
            {
                self.set_mentor_level(level.next());
            }
            if self.guide.detour.is_some() && ui.small_keycap("← Terug").clicked() {
                self.stop_all_auditions();
                self.guide.detour = None;
            }
        });
        if let Some(plan) = &doc.project.plan
            && let Some(id) = theme::plan_arc(ui, plan, self.guide.selected_step.as_deref())
        {
            self.stop_all_auditions();
            self.guide.selected_step = Some(id);
            self.guide.detour = None;
            self.guide.last_applied = None;
        }

        let current = self.guide_plan_step(&doc.project).cloned();
        let blank = doc.project.order.is_empty()
            && doc.project.plan.is_none()
            && doc.project.story.as_deref().is_none_or(str::is_empty);
        let (title, task, focus) = if let Some((title, task, focus)) = &self.guide.detour {
            (title.clone(), task.clone(), Some(focus.clone()))
        } else if let Some(step) = &current {
            let focus = match step.workform {
                PlanWorkform::Sound => Some(FocusKind::Choices(ChoiceStep::SoundCraft)),
                PlanWorkform::Voice => Some(FocusKind::VoiceSketch),
                PlanWorkform::Arrangement => Some(FocusKind::SimpleArrangement),
                PlanWorkform::Field => Some(FocusKind::FieldMini),
                PlanWorkform::Master => Some(FocusKind::MasterExport),
                _ => None,
            };
            (step.title.clone(), step.task.clone(), focus)
        } else if blank {
            (
                "Begin met een klank".into(),
                String::new(),
                Some(FocusKind::Spark),
            )
        } else if doc.project.plan.is_some() {
            ("Je plan staat".into(), String::new(), None)
        } else {
            (
                "Bouw verder op je eerste klank".into(),
                String::new(),
                Some(FocusKind::Choices(ChoiceStep::SoundCraft)),
            )
        };
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(10., 8.);
                ui.label(strong(title, 25.));
                if !task.is_empty() {
                    cockpit_frame(false).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(task).size(14.).color(BONE));
                        if let Some(choice) = current.as_ref().and_then(|step| step.choice.as_ref())
                        {
                            ui.label(strong(choice, 12.).color(GOLD));
                        }
                    });
                }
                if let Some(card) = self.audition.guide_card().map(str::to_owned) {
                    ui.horizontal(|ui| {
                        ui.label(small(format!("Proefluisteren · {card}")).color(GOLD));
                        if ui.small_keycap("▪ Stop proefluister").clicked() {
                            self.stop_all_auditions();
                        }
                    });
                } else if let Some(msg) = &self.guide.last_applied {
                    ui.label(small(msg).color(GOLD));
                }
                if self.guide.detour.is_none()
                    && (focus == Some(FocusKind::Choices(ChoiceStep::SoundCraft))
                        || current
                            .as_ref()
                            .is_some_and(|step| step.workform == PlanWorkform::Groove))
                    && let Some(track) = self.track.as_ref()
                    && track
                        .track(&doc.project)
                        .is_some_and(|track| !track.clips.is_empty())
                {
                    let name = track.name();
                    let label = format!("Hoor · {name}");
                    if self.audition.guide_card() != Some(name)
                        && cockpit_led_button(ui, label, false, GOLD).clicked()
                        && let Some(project) =
                            crate::model::isolated_phrase(&doc.project, name, self.clip)
                    {
                        let name = name.to_owned();
                        self.seek(0.);
                        self.start_guide_audition(doc, &name, project);
                    }
                }
                if let Some(focus) = focus {
                    if current.is_none() {
                        self.guide_wekker_whisper(ui, doc, &focus);
                    }
                    match focus {
                        FocusKind::Spark => self.guide_spark_card(ui, doc),
                        FocusKind::Choices(ChoiceStep::SoundCraft) => {
                            ui.collapsing("Vorm de klank", |ui| self.craft_card(ui, doc));
                            ui.collapsing("Zielknoppen & effecten", |ui| {
                                self.guide_tweaker_card(ui, doc, TweakTarget::Track(None), level);
                            });
                        }
                        FocusKind::Choices(step) => self.guide_choices_card(ui, doc, step),
                        FocusKind::SoulTweaker(target) => {
                            self.guide_tweaker_card(ui, doc, target, level)
                        }
                        FocusKind::FieldMini => self.guide_field_mini_card(ui, doc),
                        FocusKind::SimpleArrangement => self.guide_arrangement_card(ui, doc),
                        FocusKind::VoiceSketch => self.guide_voice_sketch_card(ui, doc),
                        FocusKind::SongKits => self.guide_songkits_view(ui, doc),
                        FocusKind::MasterExport => self.guide_master_card(ui, doc),
                    }
                } else if self.guide.detour.is_none()
                    && let Some(step) = current
                {
                    if step.workform == PlanWorkform::Chords
                        && let Some(plan) = &doc.project.plan
                        && !plan.chords.is_empty()
                    {
                        ui.label(strong(plan.chords.join(" · "), 18.).color(GOLD));
                    }
                    match step.workform {
                        PlanWorkform::Chords | PlanWorkform::Groove => {
                            self.craft_card(ui, doc);
                        }
                        PlanWorkform::Paint if action(ui, "Open Paint", true).clicked() => {
                            self.switch_main_mode(MainMode::Studio);
                            self.editor = Editor::Paint;
                        }
                        _ => {}
                    }
                }
                if cockpit_button(ui, "Meer gereedschap", self.guide.show_all_studio_tools)
                    .clicked()
                {
                    self.guide.show_all_studio_tools = !self.guide.show_all_studio_tools;
                }
                if self.guide.show_all_studio_tools {
                    self.guide_all_tools_drawer(ui, doc);
                }
            });
        coach.response.rect.top()
    }

    /// Unobtrusive audio-reactive Wekker whisper chip based on live engine telemetry & project state.
    fn guide_wekker_whisper(&mut self, ui: &mut Ui, doc: &Arc<Document>, focus: &FocusKind) {
        let ft = self.position.field;
        let has_auto = doc
            .project
            .tracks
            .values()
            .any(|t| !t.automation.is_empty());
        let whisper: Option<(&str, &str, &str, FocusKind)> = if self.running
            && ft.predictability > 0.62
        {
            Some((
                "predictability",
                "Wekker merkt sterke herhaling (autopiloot) · breek hem open met Warp of een Osho-pauze?",
                "Open Warp →",
                FocusKind::SoulTweaker(TweakTarget::GlobalWarp),
            ))
        } else if doc.project.order.len() >= 2
            && !doc.project.has_field_warp()
            && !matches!(focus, FocusKind::FieldMini | FocusKind::Spark)
        {
            Some((
                "field_warp",
                "Tip buiten het plan: je hebt losse sporen · proefluister hoe ze versmelten in het Field.",
                "Open Field →",
                FocusKind::FieldMini,
            ))
        } else if !doc.project.order.is_empty()
            && !has_auto
            && !matches!(focus, FocusKind::SimpleArrangement | FocusKind::Spark)
        {
            Some((
                "whole_song_auto",
                "Tip voor een heel nummer: je volumes staan nog stil · bouw een ademende 48-maten opbouw.",
                "Open Automation →",
                FocusKind::SimpleArrangement,
            ))
        } else {
            None
        };
        if let Some((key, msg, btn, next_focus)) = whisper {
            if self.guide.dismissed_whisper.as_deref() == Some(key) {
                return;
            }
            Frame::new()
                .fill(PANEL)
                .stroke(Stroke::new(
                    1.0,
                    Color32::from_rgba_unmultiplied(90, 212, 232, 85),
                ))
                .corner_radius(6.0)
                .inner_margin(8.0)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(format!("• {msg}")).size(11.5).color(CYAN));
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .small_keycap("×")
                                .on_hover_text("Verberg deze suggestie")
                                .clicked()
                            {
                                self.guide.dismissed_whisper = Some(key.to_owned());
                            }
                            if ui.small_keycap(btn).clicked() {
                                self.stop_all_auditions();
                                self.guide.detour =
                                    Some(("Wekker Suggestie".into(), msg.into(), next_focus));
                            }
                        });
                    });
                });
        }
    }

    fn guide_spark_card(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        if cockpit_button(ui, "Geef me een startidee", self.guide.starter_open).clicked() {
            self.guide.starter_open = !self.guide.starter_open;
        }
        if self.guide.starter_open {
            self.render_choice_option(
                ui,
                doc,
                "Open snaren in 3+3+2",
                "Een FACGCE-gitaar laat de hoge snaren liggen boven korte, ongelijke accenten.",
                |project| nada_core::rigs::add_emo_rig(project, EmoRigStyle::FacgceTwinkle),
            );
            self.render_choice_option(ui, doc, "Glas en adem",
                "Een zachte koortoon ademt door een glasresonator en laat ruimte vóór de volgende inzet.",
                |project| nada_core::cadence::add_organic_underlayer(project, UnderlayerStyle::LivingBed));
        }
    }

    /// Reusable live A/B/C auditionable choice card!
    fn render_choice_option(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        title: &str,
        why: &str,
        build: impl Fn(&mut Project) -> String,
    ) {
        let is_auditioning = self.audition.guide_card() == Some(title);
        Frame::new()
            .fill(PANEL)
            .stroke(Stroke::new(
                1.0,
                if is_auditioning { GOLD } else { LINE },
            ))
            .corner_radius(10.0)
            .inner_margin(14.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(strong(title, 13.8).color(BONE));
                ui.add_space(3.0);
                ui.label(RichText::new(why).size(12.0).color(MUTED));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                Keycap::new(strong("Kies deze", 12.0).color(GOLD)).accent(GOLD),
                            )
                            .clicked()
                        {
                            self.replace_audition_project();
                            let mut p = doc.project.clone();
                            let msg = build(&mut p);
                            self.edit(doc, p);
                            self.guide.last_applied = Some(msg);
                            self.reward_mentor_xp(2);
                        }
                        let preview_lbl = if is_auditioning {
                            "▪ Stop"
                        } else {
                            "Proefluister"
                        };
                        if action(ui, preview_lbl, is_auditioning)
                            .on_hover_text("Hoor deze optie eerst live in jouw eigen nummer zonder hem vast te zetten")
                            .clicked()
                        {
                            if is_auditioning {
                                self.stop_all_auditions();
                            } else {
                                let mut p = doc.project.clone();
                                let _ = build(&mut p);
                                self.start_guide_audition(doc, title, p);
                            }
                        }
                    });
                });
            });
        ui.add_space(6.0);
    }

    fn guide_choices_card(&mut self, ui: &mut Ui, doc: &Arc<Document>, step: ChoiceStep) {
        let bpb = doc.project.beats_per_bar();
        match step {
            ChoiceStep::SoundCraft => {}
            ChoiceStep::CadenceAndPauses => {
                self.render_choice_option(
                    ui,
                    doc,
                    "A · Osho Pauzes → Tide Drempels",
                    "Dramatische, hangende stiltes die de hele ruimte ineens laten stilstaan en openbreken.",
                    move |p| {
                        let a = nada_core::cadence::from_profile(SpeechProfile::Osho, 16, bpb);
                        nada_core::cadence::apply_pauses_to_tide(p, &a, true);
                        "Osho-pauzes op de Tide gezet".into()
                    },
                );
                self.render_choice_option(
                    ui,
                    doc,
                    "B · Sadhguru Kadans → Organische Kala Puls",
                    "Geaarde, resonante bariton-spreekkadans vertaald naar een levend Kala-ritmespoor.",
                    move |p| {
                        let a = nada_core::cadence::from_profile(SpeechProfile::Sadhguru, 16, bpb);
                        let name = nada_core::cadence::add_cadence_track(
                            p,
                            &a,
                            CadenceTarget::Kala,
                            "sadhguru",
                        );
                        format!("Sadhguru Kala '{name}' toegevoegd")
                    },
                );
                self.render_choice_option(
                    ui,
                    doc,
                    "C · Maharishi Golvende Kadans → Bansuri Meend",
                    "De zangerige spreekmelodie van Maharishi omgezet naar vloeiende bamboefluit-glijtonen.",
                    move |p| {
                        let a = nada_core::cadence::from_profile(SpeechProfile::Maharishi, 16, bpb);
                        let name = nada_core::cadence::add_cadence_track(
                            p,
                            &a,
                            CadenceTarget::Bansuri,
                            "maharishi",
                        );
                        format!("Maharishi Bansuri '{name}' toegevoegd")
                    },
                );
            }
        }
    }

    fn guide_tweaker_card(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        target: TweakTarget,
        level: MentorLevel,
    ) {
        match target {
            TweakTarget::GlobalWarp => {
                Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0, LINE))
                    .corner_radius(10.0)
                    .inner_margin(18.0)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(strong("Structuur ↔ Chaos Warp (Echo-State Attractor)", 14.0).color(CYAN));
                        ui.label(small("Luistert live naar herhaling en stiltes: herhaling trekt het stuk de chaos in, Osho-pauzes kristalliseren terug naar structuur."));
                        let wr = crate::field::live_slider(
                            ui,
                            Id::unique("guide_global_warp"),
                            doc.project.warp,
                            |v| {
                                egui::Slider::new(v, 0.0..=1.0)
                                    .text("Warp diepte")
                                    .custom_formatter(|x, _| format!("{}%", (x * 100.0).round() as u32))
                            },
                        );

                        ui.add_space(6.0);
                        let br = crate::field::live_slider(
                            ui,
                            Id::unique("guide_global_warp_bars"),
                            doc.project.warp_bars,
                            |v| {
                                egui::Slider::new(v, 4.0..=32.0)
                                    .step_by(2.0)
                                    .text("Adem-cyclus (maten)")
                            },
                        );

                        ui.add_space(6.0);
                        let ar = crate::field::live_slider(
                            ui,
                            Id::unique("guide_global_alive"),
                            doc.project.alive,
                            |v| {
                                egui::Slider::new(v, 0.0..=1.0)
                                    .text("Alive (anti-autopiloot loops)")
                                    .custom_formatter(|x, _| format!("{}%", (x * 100.0).round() as u32))
                            },
                        );

                        for (act, slot) in [(wr, 0u8), (br, 1u8), (ar, 2u8)] {
                            let build = |val: f64| {
                                let mut p = doc.project.clone();
                                match slot {
                                    0 => p.warp = (val * 100.0).round() / 100.0,
                                    1 => p.warp_bars = val.round(),
                                    _ => p.alive = (val * 100.0).round() / 100.0,
                                }
                                p
                            };
                            match act {
                                crate::field::SliderAct::Preview(v) => self.preview(doc, || build(v)),
                                crate::field::SliderAct::Commit(v) => self.edit(doc, build(v)),
                                crate::field::SliderAct::None => {}
                            }
                        }
                    });
            }
            TweakTarget::Track(opt_name) => {
                let track_name = opt_name
                    .filter(|n| doc.project.tracks.contains_key(n))
                    .or_else(|| {
                        self.track.as_ref().and_then(|c| match c {
                            Channel::Track(n) if doc.project.tracks.contains_key(n) => {
                                Some(n.clone())
                            }
                            _ => None,
                        })
                    })
                    .or_else(|| doc.project.order.first().cloned());

                let Some(name) = track_name else {
                    ui.label(small(
                        "Voeg eerst een spoor toe om zijn zielknoppen te tweaken.",
                    ));
                    return;
                };
                let Some(track_solo) = doc.project.tracks.get(&name).map(|t| t.solo) else {
                    return;
                };

                // Track picker + Auto-Spotlight Solo toggle!
                ui.horizontal_wrapped(|ui| {
                    for other in &doc.project.order {
                        if action(ui, other, other == &name).clicked() {
                            self.select(Channel::Track(other.clone()), None);
                            if self.guide.detour.is_some() {
                                self.guide.detour = Some((
                                    format!("Tweak: {other}"),
                                    "Je past nu direct de zielknoppen van dit spoor aan.".into(),
                                    FocusKind::SoulTweaker(TweakTarget::Track(Some(other.clone()))),
                                ));
                            }
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if action(
                            ui,
                            if track_solo {
                                "Alleen dit spoor"
                            } else {
                                "In de mix"
                            },
                            track_solo,
                        )
                        .on_hover_text("Auto-Spotlight: luister geïsoleerd naar dit spoor of direct in de hele mix")
                        .clicked()
                        {
                            let mut p = doc.project.clone();
                            if let Some(t) = p.tracks.get_mut(&name) {
                                t.solo = !t.solo;
                            }
                            self.edit(doc, p);
                        }
                    });
                });

                Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0, LINE))
                    .corner_radius(10.0)
                    .inner_margin(16.0)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        // 3 Compass Extremes so you feel the full sonic range in 3 seconds!
                        ui.horizontal_wrapped(|ui| {
                            ui.label(label("KOMPAS:"));
                            for (lbl, chaos_v, follow_v, tip) in [
                                (
                                    "Intiem & Helder",
                                    0.12,
                                    0.25,
                                    "Strak geaard in structuur, helder en dichtbij",
                                ),
                                (
                                    "Schurend & Rauw",
                                    0.44,
                                    0.65,
                                    "Warme spanning, bite en organische beweging",
                                ),
                                (
                                    "Opgelost in Chaos",
                                    0.88,
                                    1.0,
                                    "Volledig Nada Shesha: verweerd, zwevend en onvoorspelbaar",
                                ),
                            ] {
                                if ui
                                    .add(Keycap::new(RichText::new(lbl).size(11.5).color(GOLD)))
                                    .on_hover_text(tip)
                                    .clicked()
                                {
                                    let mut p = doc.project.clone();
                                    if let Some(t) = p.tracks.get_mut(&name) {
                                        t.chaos = Some(chaos_v);
                                        t.tide_follow = Some(follow_v);
                                    }
                                    self.edit(doc, p);
                                    self.guide.last_applied =
                                        Some(format!("'{name}' op '{lbl}' gezet"));
                                }
                            }
                        });
                        ui.add_space(6.0);

                        if let Some(track) = doc.project.tracks.get(&name)
                            && let Some(inst) = &track.instrument
                            && let Some(sp) = spec(&inst.kind)
                        {
                            let inst_kind = inst.kind.as_str();
                            let soul_names: &[&str] = match inst_kind {
                                "guitar" => {
                                    &["style", "voicing", "strum_ms", "grit", "twang", "ring"]
                                }
                                "bansuri" => {
                                    &["style", "breath", "meend_ms", "vibrato_depth", "warmth"]
                                }
                                "chimera" => &[
                                    "morph_x",
                                    "morph_y",
                                    "body_warp",
                                    "orbit_depth",
                                    "mutate",
                                    "breath",
                                ],
                                "kala" => &["law", "matter", "cohesion", "tension", "alive"],
                                "kit" => &["style", "punch", "tone", "room", "taiko_depth"],
                                "synth" => {
                                    &["cutoff_hz", "resonance", "detune_cents", "sub", "unison"]
                                }
                                _ => &[],
                            };
                            let limit = level.max_knobs();
                            let params_to_show: Vec<_> = if level == MentorLevel::Alchemist {
                                sp.params.iter().take(limit).collect()
                            } else {
                                sp.params
                                    .iter()
                                    .filter(|p| {
                                        soul_names.is_empty() || soul_names.contains(&p.name)
                                    })
                                    .take(limit)
                                    .collect()
                            };
                            for param in params_to_show {
                                let cur = inst
                                    .params
                                    .get(param.name)
                                    .and_then(|s| s.value(param).ok())
                                    .unwrap_or(param.default);
                                let val = cur;
                                ui.label(
                                    strong(knob_label_nl(inst_kind, param.name), 12.2).color(BONE),
                                );
                                ui.label(
                                    RichText::new(explain_knob(inst_kind, param.name))
                                        .size(10.8)
                                        .color(MUTED),
                                );
                                match param.control {
                                    Control::Choice(words) => {
                                        ui.horizontal_wrapped(|ui| {
                                            for (wi, &word) in words.iter().enumerate() {
                                                if action(ui, word, cur.round() as usize == wi)
                                                    .clicked()
                                                {
                                                    let mut p = doc.project.clone();
                                                    if let Some(t) = p.tracks.get_mut(&name)
                                                        && let Some(d) = t.instrument.as_mut()
                                                    {
                                                        d.params.insert(
                                                            param.name.into(),
                                                            Setting::Choice(word.into()),
                                                        );
                                                    }
                                                    self.edit(doc, p);
                                                }
                                            }
                                        });
                                    }
                                    Control::Switch => {
                                        let on = cur != 0.0;
                                        if action(ui, if on { "Aan" } else { "Uit" }, on).clicked()
                                        {
                                            let mut p = doc.project.clone();
                                            if let Some(t) = p.tracks.get_mut(&name)
                                                && let Some(d) = t.instrument.as_mut()
                                            {
                                                d.params.insert(
                                                    param.name.into(),
                                                    Setting::Switch(!on),
                                                );
                                            }
                                            self.edit(doc, p);
                                        }
                                    }
                                    _ => {
                                        let act = crate::field::live_slider(
                                            ui,
                                            Id::unique(("guide_inst_param", &name, param.name)),
                                            val,
                                            |v| {
                                                let mut slider =
                                                    egui::Slider::new(v, param.min..=param.max);
                                                if param.scale
                                                    == nada_core::devices::Scale::Logarithmic
                                                    && param.min > 0.0
                                                {
                                                    slider = slider.logarithmic(true);
                                                }
                                                slider
                                            },
                                        );
                                        let build = |next: f64| {
                                            let mut p = doc.project.clone();
                                            if let Some(t) = p.tracks.get_mut(&name)
                                                && let Some(d) = t.instrument.as_mut()
                                            {
                                                let rounded = if param.control == Control::Stepped {
                                                    next.round()
                                                } else {
                                                    (next * 1000.0).round() / 1000.0
                                                };
                                                d.params.insert(
                                                    param.name.into(),
                                                    Setting::Number(rounded),
                                                );
                                            }
                                            p
                                        };
                                        match act {
                                            crate::field::SliderAct::Preview(v) => {
                                                self.preview(doc, || build(v));
                                            }
                                            crate::field::SliderAct::Commit(v) => {
                                                self.edit(doc, build(v));
                                            }
                                            crate::field::SliderAct::None => {}
                                        }
                                    }
                                }
                                ui.add_space(4.0);
                            }
                        }

                        // Proactive "Ook mogelijk (buiten het plan)" DSP Discovery Strip!
                        ui.separator();
                        ui.label(label(
                            "OOK MOGELIJK OP DIT SPOOR (EXTRA EFFECTEN & DSP'S BUITEN HET PLAN)",
                        ));
                        ui.horizontal_wrapped(|ui| {
                            let track_ref = doc.project.tracks.get(&name);
                            for (kind, title, tip) in [
                                (
                                    "neural_amp",
                                    "Neural Amp",
                                    "Buizen/WaveNet morph + Glass Resonator / 4x12",
                                ),
                                (
                                    "memory",
                                    "Memory",
                                    "Herhaling vervaagt in mist, verrassing glanst",
                                ),
                                ("erosion", "Erosion", "Moss, Rust, Frost of Wind verwering"),
                                (
                                    "mirror",
                                    "Mirror",
                                    "Palindroom-reflecties & Antimatter drempel",
                                ),
                                ("gravity", "Gravity", "Bas-gestuurde omloopbanen & Doppler"),
                                (
                                    "symbiosis",
                                    "Symbiosis",
                                    "Ecologische band met een ander spoor",
                                ),
                                (
                                    "reverb",
                                    "Reverb Shimmer",
                                    "Kathedraal-ruimte & octaaf-glans",
                                ),
                                ("filter", "Filter", "Low/High/Band-pass voor opbouw-sweeps"),
                                ("saturation", "Saturation", "Tape, Tube of Wavefold warmte"),
                                (
                                    "modulation",
                                    "Modulation",
                                    "Chorus, Phaser, Ring Mod of Freq Shift",
                                ),
                            ] {
                                let has_fx = track_ref.is_some_and(|t| {
                                    t.fx.iter().any(|f| f.kind == kind && !f.bypass)
                                });
                                if action(ui, title, has_fx).on_hover_text(tip).clicked() {
                                    self.stop_all_auditions();
                                    self.guide.detour = Some((
                                        format!("Effect: {title}"),
                                        tip.into(),
                                        FocusKind::SoulTweaker(TweakTarget::EffectKind(
                                            kind.into(),
                                        )),
                                    ));
                                }
                            }
                        });
                    });
            }
            TweakTarget::EffectKind(fx_kind) => {
                let track_name = self
                    .track
                    .as_ref()
                    .and_then(|c| match c {
                        Channel::Track(n) if doc.project.tracks.contains_key(n) => Some(n.clone()),
                        _ => None,
                    })
                    .or_else(|| doc.project.order.first().cloned());
                let Some(name) = track_name else {
                    ui.label(small(
                        "Voeg eerst een spoor toe om dit effect op aan te zetten.",
                    ));
                    return;
                };
                if !doc.project.tracks.contains_key(&name) {
                    return;
                }
                // Track selector so the musician can put/tweak this effect on ANY track
                ui.horizontal_wrapped(|ui| {
                    ui.label(label("SPOOR:"));
                    for other in &doc.project.order {
                        if action(ui, other, other == &name).clicked() {
                            self.select(Channel::Track(other.clone()), None);
                        }
                    }
                });
                Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0, LINE))
                    .corner_radius(10.0)
                    .inner_margin(16.0)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let fx_idx = doc.project.tracks[&name]
                            .fx
                            .iter()
                            .position(|f| f.kind == fx_kind);
                        ui.horizontal(|ui| {
                            ui.label(strong(format!("{fx_kind} op '{name}'"), 14.5).color(CYAN));
                            ui.with_layout(
                                Layout::right_to_left(Align::Center),
                                |ui| match fx_idx {
                                    Some(i) => {
                                        if ui
                                            .small_keycap("Verwijder")
                                            .on_hover_text(
                                                "Verwijder dit effect van het spoor (1 undo-stap)",
                                            )
                                            .clicked()
                                        {
                                            let mut p = doc.project.clone();
                                            if let Some(t) = p.tracks.get_mut(&name)
                                                && i < t.fx.len()
                                            {
                                                t.fx.remove(i);
                                            }
                                            self.edit(doc, p);
                                            self.guide.last_applied =
                                                Some(format!("{fx_kind} verwijderd van '{name}'"));
                                        }
                                        let on = !doc.project.tracks[&name].fx[i].bypass;
                                        if action(ui, if on { "Aan" } else { "Bypassed" }, on)
                                            .clicked()
                                        {
                                            let mut p = doc.project.clone();
                                            if let Some(t) = p.tracks.get_mut(&name)
                                                && let Some(fx) = t.fx.get_mut(i)
                                            {
                                                fx.bypass = !fx.bypass;
                                            }
                                            self.edit(doc, p);
                                        }
                                    }
                                    None => {
                                        if ui
                                            .add(
                                                Keycap::new(
                                                    strong(
                                                        format!("+ Zet {fx_kind} op '{name}'"),
                                                        12.0,
                                                    )
                                                    .color(GOLD),
                                                )
                                                .accent(GOLD),
                                            )
                                            .clicked()
                                        {
                                            let mut p = doc.project.clone();
                                            if let Some(t) = p.tracks.get_mut(&name) {
                                                let mut fx = device(&fx_kind, &p.sounds);
                                                fx.name = Some(format!("{fx_kind}_guide"));
                                                t.fx.push(fx);
                                            }
                                            self.edit(doc, p);
                                        }
                                    }
                                },
                            );
                        });
                        if let Some(i) = fx_idx
                            && let Some(sp) = spec(&fx_kind)
                        {
                            ui.add_space(8.0);
                            for param in sp.params.iter().take(level.max_knobs()) {
                                let cur = doc.project.tracks[&name].fx[i]
                                    .params
                                    .get(param.name)
                                    .and_then(|s| s.value(param).ok())
                                    .unwrap_or(param.default);
                                let val = cur;
                                ui.label(
                                    strong(knob_label_nl(&fx_kind, param.name), 12.0).color(BONE),
                                );
                                ui.label(
                                    RichText::new(explain_knob(&fx_kind, param.name))
                                        .size(10.8)
                                        .color(MUTED),
                                );
                                match param.control {
                                    Control::Choice(words) => {
                                        ui.horizontal_wrapped(|ui| {
                                            for (wi, &word) in words.iter().enumerate() {
                                                if action(ui, word, cur.round() as usize == wi)
                                                    .clicked()
                                                {
                                                    let mut p = doc.project.clone();
                                                    if let Some(t) = p.tracks.get_mut(&name)
                                                        && let Some(fx) = t.fx.get_mut(i)
                                                    {
                                                        fx.params.insert(
                                                            param.name.into(),
                                                            Setting::Choice(word.into()),
                                                        );
                                                    }
                                                    self.edit(doc, p);
                                                }
                                            }
                                        });
                                    }
                                    Control::Switch => {
                                        let on = cur != 0.0;
                                        if action(ui, if on { "Aan" } else { "Uit" }, on).clicked()
                                        {
                                            let mut p = doc.project.clone();
                                            if let Some(t) = p.tracks.get_mut(&name)
                                                && let Some(fx) = t.fx.get_mut(i)
                                            {
                                                fx.params.insert(
                                                    param.name.into(),
                                                    Setting::Switch(!on),
                                                );
                                            }
                                            self.edit(doc, p);
                                        }
                                    }
                                    _ => {
                                        let act = crate::field::live_slider(
                                            ui,
                                            Id::unique(("guide_fx_param", &name, i, param.name)),
                                            val,
                                            |v| {
                                                let mut slider =
                                                    egui::Slider::new(v, param.min..=param.max);
                                                if param.scale
                                                    == nada_core::devices::Scale::Logarithmic
                                                    && param.min > 0.0
                                                {
                                                    slider = slider.logarithmic(true);
                                                }
                                                slider
                                            },
                                        );
                                        let build = |next: f64| {
                                            let mut p = doc.project.clone();
                                            if let Some(t) = p.tracks.get_mut(&name)
                                                && let Some(fx) = t.fx.get_mut(i)
                                            {
                                                let rounded = if param.control == Control::Stepped {
                                                    next.round()
                                                } else {
                                                    (next * 1000.0).round() / 1000.0
                                                };
                                                fx.params.insert(
                                                    param.name.into(),
                                                    Setting::Number(rounded),
                                                );
                                            }
                                            p
                                        };
                                        match act {
                                            crate::field::SliderAct::Preview(v) => {
                                                self.preview(doc, || build(v));
                                            }
                                            crate::field::SliderAct::Commit(v) => {
                                                self.edit(doc, build(v));
                                            }
                                            crate::field::SliderAct::None => {}
                                        }
                                    }
                                }
                                ui.add_space(4.0);
                            }
                        }
                    });
            }
        }
    }

    fn guide_field_mini_card(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        Frame::new()
            .fill(PANEL)
            .stroke(Stroke::new(1.0, LINE))
            .corner_radius(10.0)
            .inner_margin(18.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    if doc.project.order.len() >= 2
                        && ui
                            .add(
                                Keycap::new(
                                    strong("Auto-Weave (STFT Sound + Kadans + Orbits)", 12.5)
                                        .color(GOLD),
                                )
                                .accent(GOLD),
                            )
                            .clicked()
                    {
                        let mut p = doc.project.clone();
                        if p.links.is_empty() {
                            p.links.push(WarpLink {
                                from: p.order[0].clone(),
                                to: p.order[1].clone(),
                                sound_warp: 0.62,
                                cadence_warp: 0.48,
                                bidirectional: true,
                            });
                        }
                        p.field_gravity = 0.58;
                        p.warp = p.warp.max(0.65);
                        for t in p.tracks.values_mut() {
                            t.field_orbit = 0.45;
                        }
                        self.edit(doc, p);
                        self.guide.last_applied = Some(
                            "Auto-Weave actief: sporen warpen nu live in elkaars timbre & kadans"
                                .into(),
                        );
                        self.reward_mentor_xp(2);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.keycap("Open 2D Field →").clicked() {
                            self.switch_main_mode(crate::MainMode::Studio);
                            self.view = View::Field;
                        }
                    });
                });

                ui.add_space(10.0);
                let wr = crate::field::live_slider(
                    ui,
                    Id::unique("guide_field_mini_warp"),
                    doc.project.warp,
                    |v| {
                        egui::Slider::new(v, 0.0..=1.0)
                            .text("Neural Structuur ↔ Chaos Warp")
                            .custom_formatter(|x, _| format!("{}%", (x * 100.0).round() as u32))
                    },
                );
                let gr = crate::field::live_slider(
                    ui,
                    Id::unique("guide_field_mini_grav"),
                    doc.project.field_gravity,
                    |v| {
                        egui::Slider::new(v, 0.0..=1.0)
                            .text("Field Gravity (nabijheids-magnetisme)")
                            .custom_formatter(|x, _| format!("{}%", (x * 100.0).round() as u32))
                    },
                );
                for (act, is_warp) in [(wr, true), (gr, false)] {
                    let build = |val: f64| {
                        let mut p = doc.project.clone();
                        let r = (val * 100.0).round() / 100.0;
                        if is_warp {
                            p.warp = r;
                        } else {
                            p.field_gravity = r;
                        }
                        p
                    };
                    match act {
                        crate::field::SliderAct::Preview(v) => self.preview(doc, || build(v)),
                        crate::field::SliderAct::Commit(v) => self.edit(doc, build(v)),
                        crate::field::SliderAct::None => {}
                    }
                }

                ui.add_space(10.0);
                let ft = self.position.field;
                ui.label(label("ZELF-LUISTERENDE 12-NEURONEN ECHO-STATE ATTRACTOR"));
                ui.horizontal(|ui| {
                    for (lbl, val, col) in [
                        ("Flux", ft.flux, GOLD),
                        ("Herhaling", ft.predictability, SAFFRON),
                        ("Chaos Pull", ft.chaos_pull, CYAN),
                    ] {
                        ui.label(small(lbl));
                        let (rect, _) = ui.allocate_exact_size(vec2(86.0, 10.0), Sense::hover());
                        let p = ui.painter();
                        p.rect_filled(rect, 3.0, FIELD);
                        p.rect_filled(
                            Rect::from_min_size(
                                rect.min,
                                vec2(rect.width() * val.clamp(0.0, 1.0), rect.height()),
                            ),
                            3.0,
                            col,
                        );
                        p.rect_stroke(rect, 3.0, Stroke::new(1.0, LINE), StrokeKind::Inside);
                    }
                });
            });
    }

    fn guide_arrangement_card(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        // Full-Song Arc & Living Automation builders (with live ▶ Proefluister!)
        self.render_choice_option(
            ui,
            doc,
            "Bouw hele 48-maten spanningsboog + ademende Volume- & Filter-automation",
            "Maakt Intro → Opbouw → Drempel → Climax → Uitloop, rekt loops netjes uit en schrijft per spoor echte bewegende gain_db- en filter-automation.",
            |p| {
                apply_whole_song_arc(p, false);
                "Hele 48-maten spanningsboog + ademende automation toegepast".into()
            },
        );
        self.render_choice_option(
            ui,
            doc,
            "Bouw hele 48-maten boog MÉT plotselinge Osho-drempel & Chaos-explosie",
            "Zelfde volledige spanningsboog + bewegende volumes, maar met een vlijmscherpe Tide-drempel op maat 20 en herkristallisatie in de climax.",
            |p| {
                apply_whole_song_arc(p, true);
                "48-maten boog + Osho-drempel & levende automation toegepast".into()
            },
        );

        Frame::new()
            .fill(PANEL)
            .stroke(Stroke::new(1.0, LINE))
            .corner_radius(10.0)
            .inner_margin(16.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(strong("Secties & Spoorbalans", 14.0).color(BONE));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.keycap("Open volledige tijdlijn →").clicked() {
                            self.switch_main_mode(crate::MainMode::Studio);
                            self.view = View::Arrangement;
                        }
                        if ui
                            .add_enabled(
                                !self.agent_nada.busy(),
                                Keycap::new(
                                    RichText::new("Laat AI brug & variaties componeren")
                                        .size(11.5)
                                        .color(GOLD),
                                ).accent(GOLD),
                            )
                            .clicked()
                        {
                            self.stop_all_auditions();
                            self.ask_agent_nada(
                                ui.ctx(),
                                "Bouw dit uit tot een compleet, spannend nummer van 48 tot 64 maten met een echte brug/variatie, levende volume- en filter-automation per spoor zodat er elke 4 tot 8 maten iets beweegt, en één sterk Wekker-drempelmoment. Leg kort in het Nederlands uit wat je deed.".into(),
                            );
                        }
                    });
                });

                if !doc.project.sections.is_empty() {
                    let bpb = doc.project.beats_per_bar().max(1.0);
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        let mut secs: Vec<_> = doc.project.sections.iter().collect();
                        secs.sort_by(|a, b| a.1.start_beats.total_cmp(&b.1.start_beats));
                        for (sname, sec) in secs {
                            let start_bar = (sec.start_beats / bpb).floor() as usize + 1;
                            let end_bar = (((sec.start_beats + sec.length_beats) / bpb).ceil()
                                as usize)
                                .max(start_bar);
                            if ui
                                .add(
                                    Keycap::new(
                                        RichText::new(format!("{sname} (m.{start_bar}–{end_bar})"))
                                            .size(11.5)
                                            .color(GOLD),
                                    ),
                                )
                                .on_hover_text("Auto-Spotlight: loop direct deze sectie")
                                .clicked()
                            {
                                self.stop_all_auditions();
                                self.loop_range =
                                    sec.start_beats..(sec.start_beats + sec.length_beats);
                                self.looping = true;
                                self.set_loop();
                                self.seek(sec.start_beats);
                                self.play(true);
                            }
                        }
                    });
                }

                ui.add_space(8.0);
                for name in &doc.project.order {
                    let Some(track) = doc.project.tracks.get(name) else {
                        continue;
                    };
                    let track_mute = track.mute;
                    let db = track.gain_db;
                    let kind = track
                        .instrument
                        .as_ref()
                        .map_or("audio", |d| d.kind.as_str());
                    let auto_count = track.automation.len();
                    Frame::new()
                        .fill(FIELD)
                        .stroke(Stroke::new(1.0, SOFT_LINE))
                        .corner_radius(6.0)
                        .inner_margin(8.0)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                if action(ui, if track_mute { "Uit" } else { "Aan" }, !track_mute)
                                    .clicked()
                                {
                                    let mut p = doc.project.clone();
                                    if let Some(t) = p.tracks.get_mut(name) {
                                        t.mute = !t.mute;
                                    }
                                    self.edit(doc, p);
                                }
                                ui.label(strong(name, 13.0).color(BONE));
                                ui.label(small(kind));
                                if auto_count > 0 {
                                    ui.label(
                                        RichText::new(format!("Auto ×{auto_count}"))
                                            .size(10.5)
                                            .color(CYAN),
                                    );
                                }
                                ui.spacing_mut().slider_width = 110.0;
                                let g_act = crate::field::live_slider(
                                    ui,
                                    Id::unique(("guide_track_gain", name)),
                                    db,
                                    |v| {
                                        egui::Slider::new(v, -36.0..=6.0)
                                            .custom_formatter(|x, _| format!("{x:+.1} dB"))
                                    },
                                );
                                let build_gain = |val: f64| {
                                    let mut p = doc.project.clone();
                                    if let Some(t) = p.tracks.get_mut(name) {
                                        t.gain_db = (val * 10.0).round() / 10.0;
                                    }
                                    p
                                };
                                match g_act {
                                    crate::field::SliderAct::Preview(v) => {
                                        self.preview(doc, || build_gain(v));
                                    }
                                    crate::field::SliderAct::Commit(v) => {
                                        self.edit(doc, build_gain(v));
                                    }
                                    crate::field::SliderAct::None => {}
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.keycap("Tweak →").clicked() {
                                        self.stop_all_auditions();
                                        self.select(Channel::Track(name.clone()), None);
                                        self.guide.detour = Some((
                                            format!("Tweak: {name} ({kind})"),
                                            "Gerichte zielknoppen & extra effecten voor dit spoor.".into(),
                                            FocusKind::SoulTweaker(TweakTarget::Track(Some(
                                                name.clone(),
                                            ))),
                                        ));
                                    }
                                });
                            });
                        });
                    ui.add_space(4.0);
                }
            });
    }

    /// Voice Hum / Recording → AI Instrument (`Sketch`: Lyria / Stability / Fal) / Neural Drone / Cadence.
    fn guide_voice_sketch_card(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        Frame::new()
            .fill(PANEL)
            .stroke(Stroke::new(1.0, LINE))
            .corner_radius(10.0)
            .inner_margin(18.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let recording = self.audio_capture.is_some();
                ui.label(strong("1. Spreek of neurie een idee in", 14.0).color(BONE));
                ui.label(small(
                    "Neem een melodie, ritme of gesproken zin op · daarna stuur je hem door naar een AI-instrument (Sketch), Neural Voice-Drone of Osho-pauzes.",
                ));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            Keycap::new(
                                strong(
                                    if recording {
                                        "▪ Stop microfoon-opname"
                                    } else {
                                        "● Start microfoon-opname"
                                    },
                                    13.0,
                                )
                                .color(if recording { CLIP } else { GOLD }),
                            ),
                        )
                        .clicked()
                    {
                        self.stop_all_auditions();
                        // Voice sketch records directly into a project sound (no unused track created).
                        self.record(true);
                    }
                    if recording {
                        meter(ui, self.position.input.unwrap_or_default(), vec2(74., 11.));
                        let elapsed = self
                            .capture_started
                            .map_or(0.0, |at| at.elapsed().as_secs_f64());
                        let mins = (elapsed / 60.0).floor() as u64;
                        let secs = elapsed - (mins as f64) * 60.0;
                        ui.label(
                            strong(format!("Opname · {mins}:{secs:04.1}"), 12.5).color(CLIP),
                        );
                    }
                });

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);
                ui.label(strong("2. Stuur jouw opname naar AI-instrument, Drone of Kadans", 14.0).color(BONE));
                ui.add_space(8.0);
                if doc.project.sounds.is_empty() {
                    ui.label(small(
                        "Zodra je een opname stopt (of een stem-WAV in het project sleept) verschijnt hij hier direct met knoppen voor AI Sketch, Neural Drone en Osho-pauzes.",
                    ));
                } else {
                    for name in doc.project.sounds.keys().cloned().collect::<Vec<_>>() {
                        Frame::new()
                            .fill(FIELD)
                            .stroke(Stroke::new(1.0, SOFT_LINE))
                            .corner_radius(6.0)
                            .inner_margin(8.0)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(strong(&name, 12.5).color(BONE));
                                    if ui
                                        .keycap("AI Instrument (Sketch)")
                                        .on_hover_text(
                                            "Opent de Voice Sketch generator (Lyria / Stability / Fal) met deze opname als schets",
                                        )
                                        .clicked()
                                    {
                                        self.switch_main_mode(crate::MainMode::Studio);
                                        self.sounds_open = true;
                                        self.alchemy(
                                            crate::panels::Mode::Sketch,
                                            [name.clone(), String::new()],
                                        );
                                        self.edit_sound_prompt();
                                    }
                                    if ui.keycap("Neural Voice-Drone").clicked() {
                                        let mut p = doc.project.clone();
                                        match nada_core::cadence::add_voice_neural_drone(&mut p, &name) {
                                            Ok(track) => {
                                                self.select(Channel::Track(track.clone()), None);
                                                self.edit(doc, p);
                                                self.guide.last_applied = Some(format!(
                                                    "Neural Voice-Drone '{track}' gemaakt uit '{name}'"
                                                ));
                                            }
                                            Err(e) => self.error(e),
                                        }
                                    }
                                    if ui.keycap("Pauzes → Tide").clicked()
                                        && let Some(frames) = doc.assets.sound_frames(&name)
                                    {
                                        let a = nada_core::cadence::analyse_audio(
                                            &frames,
                                            doc.project.tempo_bpm,
                                        );
                                        let mut p = doc.project.clone();
                                        nada_core::cadence::apply_pauses_to_tide(&mut p, &a, true);
                                        self.show_tide = true;
                                        self.edit(doc, p);
                                        self.guide.last_applied = Some(format!(
                                            "{} stiltes uit '{name}' op de Tide gezet",
                                            a.pauses.len()
                                        ));
                                    }
                                });
                            });
                        ui.add_space(4.0);
                    }
                }
            });
    }

    fn guide_master_card(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        Frame::new()
            .fill(PANEL)
            .stroke(Stroke::new(1.0, LINE))
            .corner_radius(10.0)
            .inner_margin(18.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(strong("Kies jouw AI Mastering-kleur", 14.5).color(BONE));
                ui.label(small(
                    "Analyseert loudness (LUFS), true peak, stereobreedte en balans en laat je direct Voor/Na luisteren.",
                ));
                ui.add_space(10.0);
                let mastering = self.master_job.is_some();
                ui.add_enabled_ui(!mastering, |ui| {
                    for style in MasterStyle::ALL {
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    Keycap::new(
                                        strong(
                                            format!("{} · {}", style.label(), style.subtitle()),
                                            13.0,
                                        )
                                        .color(GOLD),
                                    ).accent(GOLD),
                                )
                                .clicked()
                            {
                                self.stop_all_auditions();
                                self.run_ai_master(ui.ctx(), doc, style);
                            }
                        });
                        ui.add_space(4.0);
                    }
                });
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(6.0);
                if ui
                    .add(
                        Keycap::new(
                            strong("Exporteer nummer (WAV / MP3 / Stems)…", 13.0).color(BONE),
                        ),
                    )
                    .clicked()
                {
                    self.stop_all_auditions();
                    self.project_dialog(crate::panels::ProjectAction::Export);
                }
            });
    }

    /// Collapsible drawer exposing ALL Studio capabilities inside `Guide` without overwhelming the default screen.
    fn guide_all_tools_drawer(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        Frame::new()
            .fill(DARK)
            .stroke(Stroke::new(1.0, SOFT_LINE))
            .corner_radius(8.0)
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(label(
                    "ALLE STUDIO-INSTRUMENTEN & GEREEDSCHAPPEN (OPTIONEEL)",
                ));
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for (lbl, kind) in [
                        ("+ Guitar", "guitar"),
                        ("+ Bansuri", "bansuri"),
                        ("+ Chimera", "chimera"),
                        ("+ Kala", "kala"),
                        ("+ Drum Kit", "kit"),
                        ("+ Synth", "synth"),
                    ] {
                        if ui.small_keycap(lbl).clicked() {
                            self.stop_all_auditions();
                            let mut p = doc.project.clone();
                            let inst = device(kind, &p.sounds);
                            let name = add_track(&mut p, kind, Some(inst));
                            self.select(Channel::Track(name.clone()), None);
                            self.edit(doc, p);
                            self.guide.detour = Some((
                                format!("Tweak: {name} ({kind})"),
                                "Nieuw spoor toegevoegd vanuit het volledige Studio-palet.".into(),
                                FocusKind::SoulTweaker(TweakTarget::Track(Some(name))),
                            ));
                        }
                    }
                    if ui.small_keycap("Zielen Blender").clicked() {
                        self.stop_all_auditions();
                        self.guide.detour = Some((
                            "Zielen · 15 Artiesten & Stijlen Mengen".into(),
                            "Kies tot 3 neurale Zielen en meng precies de lagen die je wilt."
                                .into(),
                            FocusKind::SongKits,
                        ));
                    }
                    if ui.small_keycap("Indian Sacred Tabla & Kala").clicked() {
                        self.stop_all_auditions();
                        let mut p = doc.project.clone();
                        let (a, b) = nada_core::rigs::add_neural_percussion_ensemble(
                            &mut p,
                            nada_core::rigs::PercEnsembleStyle::IndianSacredEnsemble,
                        );
                        self.select(Channel::Track(a.clone()), None);
                        self.edit(doc, p);
                        self.guide.last_applied =
                            Some(format!("Indian Sacred Tabla & Kala ({a} ↔ {b}) toegevoegd"));
                    }
                    if ui.small_keycap("Neural Percussion Swarm").clicked() {
                        self.stop_all_auditions();
                        let mut p = doc.project.clone();
                        let (a, b) = nada_core::rigs::add_neural_percussion_ensemble(
                            &mut p,
                            nada_core::rigs::PercEnsembleStyle::TransformingNeuralSwarm,
                        );
                        self.select(Channel::Track(a.clone()), None);
                        self.edit(doc, p);
                        self.guide.last_applied =
                            Some(format!("Neural Percussion Swarm ({a} ↔ {b}) toegevoegd"));
                    }
                    if ui.small_keycap("Western Studio Kit").clicked() {
                        self.stop_all_auditions();
                        let mut p = doc.project.clone();
                        let (a, b) = nada_core::rigs::add_neural_percussion_ensemble(
                            &mut p,
                            nada_core::rigs::PercEnsembleStyle::WesternStudioKit,
                        );
                        self.select(Channel::Track(a.clone()), None);
                        self.edit(doc, p);
                        self.guide.last_applied =
                            Some(format!("Western Studio Kit ({a} ↔ {b}) toegevoegd"));
                    }
                    if ui.small_keycap("Alien Percussion Shots").clicked() {
                        self.stop_all_auditions();
                        let mut p = doc.project.clone();
                        let (a, b) = nada_core::rigs::add_neural_percussion_ensemble(
                            &mut p,
                            nada_core::rigs::PercEnsembleStyle::AlienShotEnsemble,
                        );
                        self.select(Channel::Track(a.clone()), None);
                        self.edit(doc, p);
                        self.guide.last_applied =
                            Some(format!("Alien Percussion Shots ({a} ↔ {b}) toegevoegd"));
                    }
                    if ui.small_keycap("Paint Canvas").clicked() {
                        self.switch_main_mode(crate::MainMode::Studio);
                        self.editor = Editor::Paint;
                    }
                    if ui.small_keycap("2D Field").clicked() {
                        self.switch_main_mode(crate::MainMode::Studio);
                        self.view = View::Field;
                    }
                    if ui.small_keycap("Mixer").clicked() {
                        self.switch_main_mode(crate::MainMode::Studio);
                        self.view = View::Mixer;
                    }
                });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_commands_route_and_whole_song_arc_automates_every_track() {
        assert_eq!(
            detect_level_command("dit is me echt te basic en te beginner").map(|x| x.0),
            Some(MentorLevel::Alchemist)
        );
        assert_eq!(
            detect_level_command("leg het even simpeler uit").map(|x| x.0),
            Some(MentorLevel::Verkenner)
        );

        let mut p = Project::default();
        let g = nada_core::rigs::add_emo_rig(&mut p, EmoRigStyle::MidwestEmoWall);
        let b = nada_core::cadence::add_organic_underlayer(&mut p, UnderlayerStyle::LivingBed);
        apply_whole_song_arc(&mut p, true);
        assert_eq!(p.sections.len(), 5);
        assert!(p.tracks[&g].automation.contains_key("gain_db"));
        assert!(p.tracks[&b].automation.contains_key("gain_db"));
        assert!(p.tide.iter().any(|t| t.snap));
        // Validate round-trip TOML integrity!
        let text = p.to_text().expect("valid automated song TOML");
        Project::parse(&text).expect("round-trip parse");

        // All Studio effects, voice sketch, and automation requests route cleanly
        assert_eq!(
            route_tweak_request("ik wil even symbiosis proberen", &p)
                .unwrap()
                .2,
            FocusKind::SoulTweaker(TweakTarget::EffectKind("symbiosis".into()))
        );
        assert_eq!(
            route_tweak_request("ik wil iets neuriën voor lyria", &p)
                .unwrap()
                .2,
            FocusKind::VoiceSketch
        );
        assert_eq!(
            route_tweak_request("help me de volumes automatiseren voor het hele nummer", &p)
                .unwrap()
                .2,
            FocusKind::SimpleArrangement
        );
    }

    #[test]
    fn whole_song_arc_renders_real_dynamic_audio_and_preserves_arrangement() {
        let mut p = Project {
            tempo_bpm: 132.0,
            key: "F Lydian".into(),
            ..Project::default()
        };
        let emo = nada_core::rigs::add_emo_rig(&mut p, EmoRigStyle::MidwestEmoWall);
        let bed = nada_core::cadence::add_organic_underlayer(&mut p, UnderlayerStyle::LivingBed);
        p.links.push(WarpLink {
            from: emo.clone(),
            to: bed.clone(),
            sound_warp: 0.55,
            cadence_warp: 0.45,
            bidirectional: false,
        });
        p.warp = 0.65;
        apply_whole_song_arc(&mut p, true);

        let before_toml = p.to_text().expect("valid project before mode switch");
        let parsed = Project::parse(&before_toml).expect("round-trip parse");
        assert_eq!(parsed.order, vec![emo, bed]);
        assert_eq!(parsed.sections.len(), 5);
        assert_eq!(parsed.links.len(), 1);

        // Prepare real DSP engine & verify Intro vs Climax volume automation moves audio audibly!
        let mut engine =
            nada_core::Engine::prepare(&parsed, std::path::Path::new("."), None).expect("engine");
        let intro_end = engine.frames_at(8.0);
        let climax_start = engine.frames_at(28.0 * 4.0);
        let climax_end = engine.frames_at(30.0 * 4.0);
        let mut buf = vec![[0.0f32; 2]; 4096];
        let mut intro_sq = 0.0f64;
        let mut intro_n = 0usize;
        let mut climax_sq = 0.0f64;
        let mut climax_n = 0usize;
        while engine.position() < climax_end {
            let pos = engine.position();
            let remain = (climax_end - pos) as usize;
            let n = remain.min(buf.len());
            engine.render(&mut buf[..n]);
            for (i, f) in buf[..n].iter().enumerate() {
                assert!(f[0].is_finite() && f[1].is_finite());
                let frame = pos + i as u64;
                let e = f64::from(f[0]) * f64::from(f[0]) + f64::from(f[1]) * f64::from(f[1]);
                if frame < intro_end {
                    intro_sq += e;
                    intro_n += 2;
                } else if frame >= climax_start {
                    climax_sq += e;
                    climax_n += 2;
                }
            }
        }
        let intro_rms = (intro_sq / intro_n.max(1) as f64).sqrt();
        let climax_rms = (climax_sq / climax_n.max(1) as f64).sqrt();
        assert!(intro_rms > 0.01, "expected audible intro, got {intro_rms}");
        assert!(
            climax_rms > intro_rms * 1.15,
            "expected living gain_db automation to lift climax above intro ({climax_rms:.4} vs {intro_rms:.4})"
        );
    }
}
