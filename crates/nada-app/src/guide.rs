//! Guide keeps the Agent Nada conversation and one musical workform in focus.

mod bandstand;
mod conversation;
mod crafter;
mod instruments;

use super::*;
use crate::model::device;
use eframe::egui::{
    Align, Color32, Frame, Id, Layout, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind,
};
use nada_core::{
    arranger::VormBoog,
    cadence::{CadenceTarget, SpeechProfile},
    devices::{Control, spec},
    human_feel::{FeelPreset, humanize_project_melodies},
    master::MasterStyle,
    project::{Setting, WarpLink},
};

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
    pub(crate) active_module: Option<nada_agent::GuideModule>,
    pub(crate) completed_modules: Vec<nada_agent::GuideModule>,
    module_opened: bool,
    lab_needs_open: bool,
    module_completed: bool,
    module_editor: conversation::ModuleEditor,
    compass_open: bool,
    pub(crate) voice_sound: Option<String>,
    pub(crate) proef: Option<GuideProef>,
    vormboog: VormBoog,
    master_style: MasterStyle,
    herkleur: instruments::Herkleur,
    duet: instruments::Duet,
    pub detour: Option<(String, String, FocusKind)>,
    pub last_applied: Option<String>,
    pub(crate) crafter: crafter::Crafter,
}

pub(crate) struct GuideProef {
    pub(crate) text: String,
    pub(crate) beat: f64,
    pub(crate) heard_before: bool,
    pub(crate) module: Option<nada_agent::GuideModule>,
    pub(crate) summary: Option<ProefSummary>,
}

pub(crate) struct ProefSummary {
    pub(crate) title: &'static str,
    pub(crate) text: String,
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
        ("bansuri", "meend_ms") => Some("Glijtijd (ms)"),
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
        ("tanpura", "tuning") => Some("Meeklinkende snaar"),
        ("tanpura", "jawari") => Some("Snaarglans"),
        ("tanpura", "cycle_s") => Some("Tijd tussen rondes"),
        ("tanpura", "breath") => Some("Adembeweging"),
        ("tanpura", "warmth") => Some("Houtwarmte"),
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
            "Laat elke noot uitwaaieren in een open akkoord of dicht op elkaar liggende tonen."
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
        ("bansuri", "meend_ms") => "Lengte van vloeiende glijtonen bij overlappende noten.",
        ("bansuri", "vibrato_depth") => "Hoe diep de aangehouden toon organisch wiegt.",
        ("tanpura", "tuning") => "Kies het interval dat meeklinkt boven je grondtoon.",
        ("tanpura", "jawari") => "Laat de boventonen hoger oplichten na een aanslag.",
        ("tanpura", "cycle_s") => "Bepaal hoe lang de vier snaren over één plukronde doen.",
        ("tanpura", "breath") => "Laat de snaren in tien seconden aanzwellen en weer zakken.",
        ("tanpura", "warmth") => "Breng de lage gloed van de klankkast naar voren.",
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
            "Kies een ronde of verweven ritme, stuiterende stenen, een zwerm of een vertakkend netwerk."
        }
        ("kala", "matter") => "Materiaal: huid, hout, brons, obsidiaan, water of ijs.",
        ("kala", "cohesion") => {
            "Hoe strak de zes ritmeknopen samen op één puls blijven (laag = zwevende zwerm)."
        }
        ("kala", "tension") => {
            "Verhoogt de ritmische spanning: drievoudige landingen of fellere ritmes door elkaar."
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
        "crimson",
        "fripp",
        "discipline",
        "starless",
        "bruford",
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
            format!("Zielen · {} Artiesten & Stijlen Mengen", nada_core::songkits::SongKitId::ALL.len()),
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
            "Klik op 'Start microfoon-opname', neurie of spreek je idee in, en kies daarna of je er met AI een instrument/solo van laat maken (Sketch), een Neural Voice-Drone van bouwt of diepe stiltes uit haalt.".into(),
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
    if has(&[
        "warp",
        "chaos",
        "tide",
        "stijgboog",
        "fluctu",
        "alive",
        "attractor",
    ]) {
        return Some((
            "Tweak: Structuur ↔ Chaos & Neural Warp".into(),
            "Stuur de zelfluisterende 12-neuronen Echo-State Attractor, de globale Warp-diepte en Alive.".into(),
            FocusKind::SoulTweaker(TweakTarget::GlobalWarp),
            "Zet 'Warp' omhoog zodat de Echo-State Attractor live meeluistert: herhaling trekt het stuk de chaos in, stiltes brengen het ritme weer bij elkaar.".into(),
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
            "Spraakritme en diepe stiltes".into(),
            "Laat spreekritme terugkomen in je Stijgboog, percussie of bamboefluit.".into(),
            FocusKind::Choices(ChoiceStep::CadenceAndPauses),
            "Proefluister diepe stiltes, een geaarde hartslag of een golvende adem in je eigen stuk.".into(),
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
        self.compass_job = None;
        self.finish_voice_mic();
        self.stop_all_auditions();
        if self.doc.is_none() {
            self.reset_start_audio();
        }
        self.close_sound_lab();
        self.main_mode = mode;
        self.songkits_open = false;
        if mode == MainMode::Guide && self.doc.is_some() {
            self.guide.module_opened = true;
            self.guide.lab_needs_open = true;
            self.open_agent_nada();
        }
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
        if self.main_mode != MainMode::Guide {
            return None;
        }
        if let Some((title, _, _)) = &self.guide.detour {
            return Some(format!("Uitstapje · {title}"));
        }
        self.doc
            .as_ref()
            .and_then(|doc| self.guide_plan_step(&doc.project))
            .filter(|_| self.guide.selected_step.is_some() || self.guide.active_module.is_none())
            .map(|step| step.title.clone())
            .or_else(|| {
                self.guide
                    .active_module
                    .as_ref()
                    .map(|module| conversation::module_label(module.workform).to_owned())
            })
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
                self.open_guide_step(step);
                return;
            }
        }
        if let Some(workform) = conversation::module_from_label(&low) {
            self.open_guide_module(nada_agent::GuideModule {
                workform,
                role: None,
                offer: None,
            });
            return;
        }
        if let Some((title, body, kind, advice)) = route_tweak_request(&low, &doc.project) {
            use nada_core::PlanWorkform;
            let workform = match &kind {
                FocusKind::Choices(_) => Some(PlanWorkform::Groove),
                FocusKind::SimpleArrangement | FocusKind::MasterExport => {
                    Some(PlanWorkform::Master)
                }
                FocusKind::VoiceSketch => Some(PlanWorkform::Voice),
                FocusKind::FieldMini => Some(PlanWorkform::Field),
                _ => None,
            };
            if let Some(workform) = workform {
                self.open_guide_module(nada_agent::GuideModule {
                    workform,
                    role: None,
                    offer: Some(body),
                });
            } else {
                self.close_guide_module();
                self.guide.detour = Some((title, body, kind));
                self.guide.module_opened = true;
            }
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

    fn guide_levend_spel(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        let id = ui.scope_id().with(("guide_levend_spel", &doc.dir));
        let mut selected = ui.data(|data| data.get_temp::<FeelPreset>(id).unwrap_or_default());
        let enabled = self.can_start_local_proef();
        let try_feel = theme::titanium_strip(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(strong("Levend spel · Melodie adem geven", 13.));
                for preset in FeelPreset::ALL {
                    let response = ui.add_enabled(
                        enabled,
                        Keycap::selectable(selected == preset, preset.label_nl())
                            .small()
                            .led(NEON_BRIGHT),
                    );
                    self.note_hover(&response, preset.label_nl(), preset.help_nl(), None);
                    if response.clicked() {
                        selected = preset;
                        ui.data_mut(|data| data.insert_temp(id, preset));
                    }
                    if !self.info_view {
                        response.on_hover_text(preset.help_nl());
                    }
                }
                ui.add_enabled(
                    enabled,
                    Keycap::new("Geef melodie adem")
                        .small()
                        .primary()
                        .accent(GOLD),
                )
                .on_hover_text("Vergelijk de aanslag en timing van je melodie in PROEF.")
                .clicked()
            })
            .inner
        })
        .inner;
        if try_feel {
            let mut candidate = doc.project.clone();
            let staged = humanize_project_melodies(&mut candidate, selected).and_then(|report| {
                self.stage_project_proef(
                    doc,
                    candidate,
                    0.,
                    None,
                    Some(ProefSummary {
                        title: "Levend spel",
                        text: report.summary_nl,
                    }),
                )
            });
            match staged {
                Ok(()) if self.pending_change.is_some() => {
                    self.notice("Levend spel staat klaar in PROEF.")
                }
                Ok(()) => self.notice("Je melodie heeft deze frase-boog al."),
                Err(error) => self.error(error),
            }
        }
    }

    fn guide_choices_card(&mut self, ui: &mut Ui, doc: &Arc<Document>, step: ChoiceStep) {
        let bpb = doc.project.beats_per_bar();
        match step {
            ChoiceStep::CadenceAndPauses => {
                self.render_choice_option(
                    ui,
                    doc,
                    "Diepe stiltes",
                    "Dramatische, hangende stiltes die de hele ruimte ineens laten stilstaan en openbreken.",
                    move |p| {
                        let a = nada_core::cadence::from_profile(SpeechProfile::Osho, 16, bpb);
                        nada_core::cadence::apply_pauses_to_tide(p, &a, true);
                        "Diepe stiltes op de Stijgboog gezet".into()
                    },
                );
                self.render_choice_option(
                    ui,
                    doc,
                    "Geaarde hartslag",
                    "Geaarde, resonante bariton-spreekkadans vertaald naar een levend Kala-ritmespoor.",
                    move |p| {
                        let a = nada_core::cadence::from_profile(SpeechProfile::Sadhguru, 16, bpb);
                        let name = nada_core::cadence::add_cadence_track(
                            p,
                            &a,
                            CadenceTarget::Kala,
                            "hartslag",
                        );
                        format!("Geaarde hartslag '{name}' toegevoegd")
                    },
                );
                self.render_choice_option(
                    ui,
                    doc,
                    "Golvende adem",
                    "Een zangerig spreekritme wordt een vloeiende lijn op bamboefluit.",
                    move |p| {
                        let a = nada_core::cadence::from_profile(SpeechProfile::Maharishi, 16, bpb);
                        let name = nada_core::cadence::add_cadence_track(
                            p,
                            &a,
                            CadenceTarget::Bansuri,
                            "golvende_adem",
                        );
                        format!("Golvende adem '{name}' toegevoegd")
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
                        ui.label(small("Luistert live naar herhaling en stiltes: herhaling trekt het stuk de chaos in, stiltes brengen het ritme weer bij elkaar."));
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
                                "tanpura" => &["tuning", "jawari", "cycle_s", "breath", "warmth"],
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
                                                let label = if inst_kind == "tanpura"
                                                    || word == "facgce_maj9"
                                                {
                                                    crate::rack::pretty(word)
                                                } else {
                                                    word.into()
                                                };
                                                if action(ui, &label, cur.round() as usize == wi)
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
            "Bouw hele 48-maten boog MÉT plotselinge drempel & Chaos-explosie",
            "Zelfde volledige spanningsboog + bewegende volumes, maar met een vlijmscherpe drempel in de Stijgboog op maat 20 en herkristallisatie in de climax.",
            |p| {
                apply_whole_song_arc(p, true);
                "48-maten boog + drempel & levende automation toegepast".into()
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

    fn guide_voice_sketch_card(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        use crate::voice_mic::VoiceTarget;

        ui.horizontal_wrapped(|ui| {
            self.voice_mic_button(
                ui,
                VoiceTarget::GuideStem,
                "Neem stem op",
                "Stemopname",
                "Neurie een melodie of spreek een ritme in. Beluister je opname in PROEF.",
            );
            if ui
                .add(Keycap::selectable(self.voice_mic.ground_tone(), "Houd grondtoon aan").small())
                .on_hover_text("Zacht houvast in je koptelefoon tijdens het opnemen")
                .clicked()
            {
                self.toggle_voice_ground();
            }
            if self.voice_mic.busy() {
                meter(ui, self.position.input.unwrap_or_default(), vec2(88., 10.));
            }
        });
        self.guide_duet(ui, doc);
        let mut heard = false;
        for name in doc.project.sounds.keys() {
            let Some(frames) = doc.assets.sound_frames(name) else {
                continue;
            };
            heard = true;
            conversation::surface(ui, PANEL, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(strong(name, 13.));
                    let playing = self.audition.sound_name() == Some(name);
                    if ui
                        .add_enabled(
                            !self.voice_mic.busy(),
                            Keycap::selectable(
                                playing,
                                if playing { "Stop" } else { "Hoor opname" },
                            )
                            .small()
                            .led(GOLD),
                        )
                        .clicked()
                    {
                        if playing {
                            self.stop_all_auditions();
                        } else {
                            self.guide.voice_sound = Some(name.clone());
                            self.audition_library(name, frames.clone());
                        }
                    }
                    if ui.keycap("Maak een stemdrone").clicked() {
                        let mut candidate = doc.project.clone();
                        match nada_core::cadence::add_voice_neural_drone(&mut candidate, name) {
                            Ok(track) => {
                                self.mark_guide_step(&mut candidate, "Stemdrone gemaakt");
                                self.offer_master_change(
                                    doc,
                                    candidate,
                                    0.,
                                    &format!("{track} staat klaar in PROEF."),
                                );
                            }
                            Err(error) => self.error(error),
                        }
                    }
                    if ui.keycap("Zet pauzes om in ruimte").clicked() {
                        let analysis =
                            nada_core::cadence::analyse_audio(&frames, doc.project.tempo_bpm);
                        if analysis.pauses.is_empty() {
                            self.notice("Ik vond geen duidelijke pauzes in deze opname.");
                        } else {
                            let mut candidate = doc.project.clone();
                            nada_core::cadence::apply_pauses_to_tide(
                                &mut candidate,
                                &analysis,
                                true,
                            );
                            self.mark_guide_step(
                                &mut candidate,
                                "Stempauzes in de Stijgboog gezet",
                            );
                            self.offer_master_change(
                                doc,
                                candidate,
                                0.,
                                "Je stempauzes staan klaar in PROEF.",
                            );
                        }
                    }
                    if ui.keycap("Vorm met AI").clicked() {
                        self.switch_main_mode(MainMode::Studio);
                        self.library_for_project_sounds();
                        self.alchemy(crate::panels::Mode::Sketch, [name.clone(), String::new()]);
                        self.edit_sound_prompt();
                    }
                });
            });
        }
        if !heard {
            ui.label(small("Neurie een lijn of tik een ritme met je stem. Zodra je stopt kun je hier terugluisteren."));
        }
        ui.collapsing("Speel de opname met een instrument", |ui| {
            self.craft_card(ui, doc)
        });
    }

    fn guide_vormgever_card(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        theme::titanium_panel(ui, |ui| {
            ui.label(strong("Vormgever · Maak er een heel stuk van", 15.).color(BONE));
            ui.horizontal_wrapped(|ui| {
                for shape in VormBoog::ALL {
                    if ui
                        .add(
                            Keycap::selectable(self.guide.vormboog == shape, shape.label_nl())
                                .led(NEON),
                        )
                        .clicked()
                    {
                        self.guide.vormboog = shape;
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                let shape = self.guide.vormboog;
                ui.label(small(shape.help_nl()));
                if ui
                    .add_enabled(
                        self.can_offer_vormgever(doc),
                        Keycap::new(strong("Zet vorm in mijn stuk", 12.).color(GOLD)).accent(GOLD),
                    )
                    .on_disabled_hover_text(
                        "Voeg een hoorbare partij toe of rond je huidige proef af.",
                    )
                    .clicked()
                {
                    self.offer_vormgever(ui.ctx(), shape);
                }
            });
        });
    }

    fn guide_master_card(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        theme::titanium_panel(ui, |ui| {
            let mastering = self.master_job.is_some();
            ui.horizontal_wrapped(|ui| {
                ui.label(strong("AI Master", 15.).color(BONE));
                if ui
                    .add_enabled(
                        !mastering && !self.voice_mic.busy(),
                        Keycap::new(strong("Klaar om te delen", 12.5).color(GOLD))
                            .primary()
                            .led(GOLD),
                    )
                    .on_hover_text("Proef Klankbalans en AI Master samen.")
                    .clicked()
                {
                    self.apply_studio_actions_inner(
                        ui.ctx(),
                        &[nada_agent::StudioAction {
                            finish_mix: Some(
                                match self.guide.master_style {
                                    MasterStyle::Streaming => "streaming",
                                    MasterStyle::Club => "club",
                                    MasterStyle::Vinyl => "vinyl",
                                    MasterStyle::Cinema => "cinema",
                                }
                                .into(),
                            ),
                            ..Default::default()
                        }],
                        None,
                    );
                }
                if action(ui, "Exporteer WAV, MP3 of stems…", false).clicked() {
                    self.stop_all_auditions();
                    self.project_dialog(crate::panels::ProjectAction::Export);
                }
            });
            ui.add_enabled_ui(!mastering, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for style in MasterStyle::ALL {
                        if ui
                            .add(
                                Keycap::selectable(self.guide.master_style == style, style.label())
                                    .small()
                                    .led(GOLD),
                            )
                            .on_hover_text(style.subtitle())
                            .clicked()
                        {
                            self.guide.master_style = style;
                        }
                    }
                    if ui
                        .add(Keycap::new("Proef AI Master").small())
                        .on_hover_text("Vergelijk de eindmix op gelijk luistervolume.")
                        .clicked()
                    {
                        self.stop_all_auditions();
                        self.run_ai_master(ui.ctx(), doc, self.guide.master_style);
                    }
                });
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nada_core::{cadence::UnderlayerStyle, rigs::EmoRigStyle};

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
