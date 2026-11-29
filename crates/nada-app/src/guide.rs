//! `Guide` — Nada Shesha's alternative single-focus, AI-directed music-making & mentor interface.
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
    Align, Color32, Frame, Id, Layout, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind,
    TextEdit, UiBuilder, pos2,
};
use nada_core::{
    cadence::{CadenceTarget, SpeechProfile, UnderlayerStyle},
    devices::{Control, spec},
    master::MasterStyle,
    project::{Clip, Setting, WarpLink},
    rigs::EmoRigStyle,
};

const GUIDE_CYAN: Color32 = Color32::from_rgb(90, 212, 232);
const GUIDE_GOLD: Color32 = Color32::from_rgb(220, 172, 103);
// Warm obsidian-walnut surface harmonizing strictly with theme.rs (zero cold blue-slate split).
const GUIDE_CARD: Color32 = Color32::from_rgb(31, 27, 24);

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlueprintKind {
    MathRockChaos,
    LoversBansuri,
    ImagineThreshold,
    VoiceRitual,
    OrganicChimera,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChoiceStep {
    Foundation(BlueprintKind),
    Underlayer,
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

#[derive(Clone, Debug)]
pub struct BlueprintStep {
    pub short: String,
    pub title: String,
    pub doing_now: String,
    pub bigger_picture: String,
    pub lesson_basic: String,
    pub lesson_builder: String,
    pub lesson_alchemist: String,
    pub focus: FocusKind,
}

impl BlueprintStep {
    pub fn lesson(&self, level: MentorLevel) -> &str {
        match level {
            MentorLevel::Verkenner => &self.lesson_basic,
            MentorLevel::Bouwer => &self.lesson_builder,
            MentorLevel::Alchemist => &self.lesson_alchemist,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SongBlueprint {
    pub kind: BlueprintKind,
    pub vision: String,
    pub steps: Vec<BlueprintStep>,
}

pub struct GuideState {
    pub spark_input: String,
    pub coach_input: String,
    pub sketch_prompt: String,
    pub blueprint: Option<SongBlueprint>,
    pub step_index: usize,
    pub detour: Option<(String, String, FocusKind)>,
    pub advice: String,
    pub last_applied: Option<String>,
    /// Name of the currently live-auditioned (`Proefluister`) choice card, if any.
    pub auditioning_card: Option<String>,
    /// Whether `start_guide_audition` started transport playback so `stop_guide_audition` pauses it.
    pub audition_started_play: bool,
    /// Key of the currently dismissed Wekker whisper chip, if any.
    pub dismissed_whisper: Option<String>,
    pub show_all_studio_tools: bool,
    pub(crate) crafter: crafter::Crafter,
}

impl Default for GuideState {
    fn default() -> Self {
        Self {
            spark_input: String::new(),
            coach_input: String::new(),
            sketch_prompt: "Indiase bansuri solo met vloeiende meend".into(),
            blueprint: None,
            step_index: 0,
            detour: None,
            advice: "Vertel wat voor nummer je wilt maken — ik bouw een plan op maat en leer je stap voor stap muziek maken in Nada Shesha. Zeg het direct als iets te simpel of juist te diep gaat.".into(),
            last_applied: None,
            auditioning_card: None,
            audition_started_play: false,
            dismissed_whisper: None,
            show_all_studio_tools: false,
            crafter: crafter::Crafter::default(),
        }
    }
}

/// Construct a tailored 7-step Song Blueprint adapted to the musician's opening prompt.
pub fn build_blueprint(vision: &str) -> SongBlueprint {
    let lower = vision.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    let kind = if has(&[
        "math", "emo", "midwest", "gitaar", "guitar", "punk", "rock", "facgce", "akkoord",
    ]) {
        BlueprintKind::MathRockChaos
    } else if has(&[
        "osho",
        "sadhguru",
        "maharishi",
        "guru",
        "stem",
        "voice",
        "pauze",
        "ritueel",
        "drone",
    ]) {
        BlueprintKind::VoiceRitual
    } else if has(&[
        "imagine",
        "trance",
        "armin",
        "kick",
        "breakdown",
        "drop",
        "club",
        "techno",
        "house",
    ]) {
        BlueprintKind::ImagineThreshold
    } else if has(&[
        "lovers", "anna", "bansuri", "fluit", "flute", "droom", "dream", "pop", "zacht", "naruto",
    ]) {
        BlueprintKind::LoversBansuri
    } else {
        BlueprintKind::OrganicChimera
    };

    let clean_vision = if vision.trim().is_empty() {
        "Organisch Nada Shesha nummer".to_owned()
    } else {
        vision.trim().to_owned()
    };

    let step_spark = BlueprintStep {
        short: "Vonk".into(),
        title: "Vonk & Richting".into(),
        doing_now: "Je kiest de emotie, stijl of stem-schets van waaruit het hele nummer groeit.".into(),
        bigger_picture: "Jouw vertrekpunt bepaalt tempo, toonsoort en de exacte volgorde van instrumenten, automation en chaos.".into(),
        lesson_basic: "Een sterk nummer begint niet met 20 sporen, maar met één heldere spanning: bijv. iets warms tegenover iets vreemds.".into(),
        lesson_builder: "Kies eerst één harmonisch anker (toonsoort + tempo) en één contrasterende textuur; alle secties later leunen op dat contrast.".into(),
        lesson_alchemist: "Door tempo, modale toonsoort (Lydian/Dorian) en root `alive` direct te zetten, ademt elke herhaling vanaf maat 1 buiten de 12-TET/grid-autopiloot.".into(),
        focus: FocusKind::Spark,
    };

    let step_underlayer = BlueprintStep {
        short: "Onderlaag".into(),
        title: "Organische Onderlaag & Spraak-kadans".into(),
        doing_now: "Je legt een ademende Chimera/Moss-onderlaag, Ghost Kala of Osho/Sadhguru-kadans onder je hoofdstructuur.".into(),
        bigger_picture: "Zo voelen zelfs je strakste gestructureerde maten levend, uniek en nooit 'te normaal'.".into(),
        lesson_basic: "Gewone muziek klinkt snel vlak als alle lagen precies hetzelfde doen. Een fluisterzachte organische laag eronder geeft magie.".into(),
        lesson_builder: "Laat je voorgrond geaard (`chaos 15–25%`) en je onderlaag rond `chaos 58–65%` met `tide_follow 0.35`: zo blijft hij altijd uniek aanwezig zonder te botsen.".into(),
        lesson_alchemist: "Combineer `chimera` (`breath_voice`/`bowed_glass`) door `neural_amp` (`glass_resonator`) + `erosion` (`moss`) of een `mycelium` Kala met negatieve `tide_follow` voor counter-warp.".into(),
        focus: FocusKind::Choices(ChoiceStep::Underlayer),
    };

    let step_tweak = BlueprintStep {
        short: "Klank".into(),
        title: "Klank vormgeven".into(),
        doing_now: "Je draait live aan de belangrijkste zielknoppen van je spoor en verkent effecten (ook buiten het plan).".into(),
        bigger_picture: "In Nada Shesha sturen 4 tot 6 zielknoppen een diepe fysieke en neurale engine aan — klein gebaar, groots resultaat.".into(),
        lesson_basic: "Probeer eerst de 3 kompas-knoppen (Intiem / Rauw / Chaos) zodat je oren meteen het hele bereik van dit instrument voelen.".into(),
        lesson_builder: "Verbind één karakter-effect (bijv. Neural Amp of Memory) met ruimte (Reverb Shimmer) in plaats van vijf effecten tegelijk te stapelen.".into(),
        lesson_alchemist: "Let op pre-amp intermodulatie (`guitar.grit` → `neural_amp` parallel/series + `mutate`) en gebruik `mirror.antimatter` of `symbiosis` sidechain voor levende interactie.".into(),
        focus: FocusKind::Choices(ChoiceStep::SoundCraft),
    };

    let step_field = BlueprintStep {
        short: "Field".into(),
        title: "Sporen in Elkaar Warpen (Field & Neural Attractor)".into(),
        doing_now: "Je laat sporen elkaars klankkleur (STFT) en kadans/pauzes live aantrekken, gestuurd door de zelfluisterende Attractor.".into(),
        bigger_picture: "Hier versmelten structuur en chaos echt: instrumenten worden tijdelijk één hybride wezen en kristalliseren weer terug.".into(),
        lesson_basic: "Met één klik op Auto-Weave beginnen twee sporen naar elkaar te luisteren: de klankkleur en het ritme van de één kleuren de ander live in.".into(),
        lesson_builder: "Gebruik Sound-warp (goud) om timbre te delen en Cadence-warp (cyaan) om stiltes en accenten van spoor A op spoor B over te dragen.".into(),
        lesson_alchemist: "De 512-pt STFT scheidt cepstrale formanten van excitatie, terwijl de 12-neuronen Echo-State Attractor via autocorrelatie herhaling detecteert en `chaos_pull` verhoogt tot een Osho-pauze hem reset.".into(),
        focus: FocusKind::FieldMini,
    };

    let step_arrange = BlueprintStep {
        short: "Heel Nummer".into(),
        title: "Heel Nummer Componeren & Levende Automation".into(),
        doing_now: "Je bouwt de volledige spanningsboog (Intro → Opbouw → Drempel → Climax → Uitloop) en laat volumes & filters continu bewegen.".into(),
        bigger_picture: "Een goed loopje wordt pas een écht nummer als er elke 4–8 maten iets ademt, opkomt, wegvalt of verandert.".into(),
        lesson_basic: "Muziek leeft van contrast: laat het intro klein beginnen, trek in het midden even alles weg voor een drempel, en laat daarna alles samen openbreken.".into(),
        lesson_builder: "Gebruik volume-automation (`gain_db`) zodat onderlagen opkomen in de breakdown en netjes ruimte geven in de climax; voeg secties toe om op 1 klik elke fase te loopen.".into(),
        lesson_alchemist: "Combineer `[tracks.*.automation]` op `gain_db` + `instrument.cutoff_hz` + `fx.*.mix` met `[[tide]]` `snap = true` drempels op sectiegrenzen, en laat de AI brug-variaties schrijven.".into(),
        focus: FocusKind::SimpleArrangement,
    };

    let step_master = BlueprintStep {
        short: "Master".into(),
        title: "AI Master & Exporteren".into(),
        doing_now: "Je kiest de eindkleur (Streaming, Club, Vinyl of Cinema), vergelijkt Voor/Na en exporteert je nummer.".into(),
        bigger_picture: "De laatste polijstslag die loudness, dynamiek en stereobreedte professioneel laat klinken op koptelefoon en speakers.".into(),
        lesson_basic: "Luister op gelijk volume Voor/Na: een goede master klinkt niet alleen luider, maar opener, steviger en rustiger tegelijk.".into(),
        lesson_builder: "Streaming (-14 LUFS) is ideaal voor heldere dynamiek; Cinema bewaart fluisterstille Osho-pauzes; Club geeft extra sub-druk op de kick.".into(),
        lesson_alchemist: "Let op true-peak plafond (-1.0 dBTP), crest factor (> 9 dB voor Math Rock/Ambient adem) en dat mid-side breedte niet je sub-laag (< 120 Hz) uit fase trekt.".into(),
        focus: FocusKind::MasterExport,
    };

    let steps = match kind {
        BlueprintKind::MathRockChaos => vec![
            step_spark,
            BlueprintStep {
                short: "Akkoorden".into(),
                title: "Math Rock / Midwest Emo Voicings".into(),
                doing_now: "Je proefluistert en kiest je open-stemming gitaarstructuur (FACGCE maj9, schurende cluster_bite of analoge overtone-wall).".into(),
                bigger_picture: "Dit emotionele skelet geeft je nummer identiteit — de perfecte tegenpool voor chaos en stiltes.".into(),
                lesson_basic: "Open snaren die blijven doorklinken (zoals FACGCE) geven meteen dat nostalgische, emotionele Math Rock-gevoel — veel rijker dan gewone akkoorden.".into(),
                lesson_builder: "Juist wringende `maj7`- en `add9`-intervallen gaan door een buizen- of Neural Amp prachtig agressief schuren door onderlinge boventoon-intermodulatie.".into(),
                lesson_alchemist: "Asymmetrische 3+3+2 frasering op `cluster_bite` (`1-5-maj7-8-12`) met `strum_ms 18` en pre-amp `grit` voedt `neural_amp` (`tweed_grit` + `high_gain_wavenet`) zonder modder.".into(),
                focus: FocusKind::Choices(ChoiceStep::Foundation(kind)),
            },
            step_underlayer,
            step_tweak,
            step_field,
            step_arrange,
            step_master,
        ],
        BlueprintKind::VoiceRitual => vec![
            step_spark,
            BlueprintStep {
                short: "Kadans".into(),
                title: "Spraak-kadans & Osho-pauzes".into(),
                doing_now: "Je kiest of Osho-stiltes de Tide sturen, Sadhguru het Kala-ritme voedt of Maharishi de Bansuri laat glijden.".into(),
                bigger_picture: "Menselijke spraak en stilte worden het levende skelet van je hele compositie.".into(),
                lesson_basic: "Een echte stilte van een seconde maakt de toon die daarna komt tien keer krachtiger dan harder spelen ooit kan.".into(),
                lesson_builder: "Analyseer de pauzes (`>= 0.32 s`) als `snap = true` drempels op `[[tide]]` zodat het hele klankveld in één klap openbreekt op het moment van stilte.".into(),
                lesson_alchemist: "Combineer stem-DNA in `chimera` + `glass_resonator` met live `cadence_warp` in `Field`, zodat de spreker letterlijk het volume, micro-rubato en ademhalen van andere sporen stuurt.".into(),
                focus: FocusKind::Choices(ChoiceStep::CadenceAndPauses),
            },
            step_underlayer,
            step_tweak,
            step_field,
            step_arrange,
            step_master,
        ],
        _ => vec![
            step_spark,
            BlueprintStep {
                short: "Fundament".into(),
                title: "Hoofdlaag & Structuur".into(),
                doing_now: "Je proefluistert en kiest het muzikale hart van je nummer.".into(),
                bigger_picture: "Eén sterk harmonisch of melodisch fundament maakt elke volgende laag en automatisering tien keer makkelijker.".into(),
                lesson_basic: "Begin met één spoor dat je nu al raakt als je op Spatie drukt. De rest bouwen we er omheen.".into(),
                lesson_builder: "Houd ruimte in het middengebied (500–2000 Hz): als je hoofdlaag ademt, hebben onderlagen en fluit/stem straks plek zonder modder.".into(),
                lesson_alchemist: "Stel direct `chaos` en `tide_follow` per rol in (voorgrond laag `0.15–0.28`, bed hoog `0.55–0.65`) zodat de hele mix op één globale golf beweegt.".into(),
                focus: FocusKind::Choices(ChoiceStep::Foundation(kind)),
            },
            step_underlayer,
            step_tweak,
            step_field,
            step_arrange,
            step_master,
        ],
    };

    SongBlueprint {
        kind,
        vision: clean_vision,
        steps,
    }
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
            "Opent of sluit de helderheid — ideaal voor automatische opbouw-sweeps."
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
            "Duidelijk — ik schroef het niveau direct op naar Alchemist! Je krijgt nu diepere DSP-uitleg, extra knoppen en scherpere mix/automation-tips.",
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
            "Helemaal goed — terug naar Verkenner: maximaal 4 kernknoppen en heldere uitleg zonder jargon.",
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

    // 0. Songkits artist/style neural blender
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
            "Songkits — 15 Artiesten & Stijlen Mengen".into(),
            "Kies 1 tot 3 Songkits, vink per artiest de gewenste lagen aan en meng ze direct met live Field Cross-Warp en Arya/Lyria sample-recepten.".into(),
            FocusKind::SongKits,
            "Kies links tot 3 Songkits of laad rechts met één klik een Curated Multi-Kit Combo, pas de 6 laag-knoppen aan en klik 'Meng in Project →'.".into(),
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
            "Beweeg de helderheid met Low-Pass, Band-Pass of High-Pass — supersterk om te automatiseren tijdens een opbouw.",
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
            "Bouw een volledige 48-maten spanningsboog met ademende volume- & filter-automation — altijd met live Proefluister.".into(),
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
        self.stop_guide_audition();
        self.stop_kweek_audition();
        if self.doc.is_none() {
            self.reset_start_audio();
        }
        self.main_mode = mode;
        if mode == crate::MainMode::Guide
            && self.guide.blueprint.is_none()
            && let Some(doc) = self.doc.clone()
            && !doc.project.order.is_empty()
        {
            self.adopt_existing_project_in_guide(&doc);
        }
    }

    /// Build a matching blueprint immediately when opening an existing non-empty project in Guide mode.
    pub(crate) fn adopt_existing_project_in_guide(&mut self, doc: &Arc<Document>) {
        let p = &doc.project;
        let name = title(doc);
        let kinds: Vec<&str> = p
            .order
            .iter()
            .filter_map(|n| {
                p.tracks
                    .get(n)?
                    .instrument
                    .as_ref()
                    .map(|d| d.kind.as_str())
            })
            .collect();
        let hint = if kinds.contains(&"guitar") {
            format!("{name} (midwest emo gitaar)")
        } else if kinds.contains(&"bansuri") {
            format!("{name} (bansuri droom)")
        } else if kinds.contains(&"kit") {
            format!("{name} (trance opbouw)")
        } else {
            name.clone()
        };
        let mut bp = build_blueprint(&hint);
        bp.vision = name.clone();
        // Jump straight to Klank (step 3) if multiple tracks exist, or Onderlaag (step 2) if 1 track.
        let target_step =
            if p.order.len() >= 2 { 3 } else { 2 }.min(bp.steps.len().saturating_sub(1));
        self.guide.blueprint = Some(bp);
        self.guide.step_index = target_step;
        self.guide.detour = None;
        self.guide.last_applied = None;
        self.guide.advice = format!(
            "Project '{name}' staat open met {} sporen ({}). Ik heb een passend bouwplan klaargezet — draai direct aan de zielknoppen, proefluister een extra laag of typ onderaan wat je wilt aanpassen.",
            p.order.len(),
            p.order.join(", "),
        );
    }

    /// Build and launch a tailored Guide Song Blueprint from a creative vision prompt.
    /// When a preview draft is open, apply the blueprint onto `pending_change.proposed_text`
    /// (preserving any explicit tempo/key/alive edits already made in the draft) so Keep never conflicts!
    pub(crate) fn start_blueprint_from_vision(&mut self, doc: &Arc<Document>, vision: String) {
        if let Some(mut draft_proj) = self
            .pending_change
            .as_ref()
            .and_then(|c| Project::parse(&c.proposed_text).ok())
        {
            let base_proj = self
                .pending_change
                .as_ref()
                .and_then(|c| Project::parse(&c.original_text).ok())
                .unwrap_or_default();
            let draft_tempo = (draft_proj.tempo_bpm.to_bits() != base_proj.tempo_bpm.to_bits())
                .then_some(draft_proj.tempo_bpm);
            let draft_key = (draft_proj.key != base_proj.key && !draft_proj.key.is_empty())
                .then(|| draft_proj.key.clone());
            let draft_alive = (draft_proj.alive.to_bits() != base_proj.alive.to_bits())
                .then_some(draft_proj.alive);
            if self.apply_blueprint_to_project(&mut draft_proj, vision) {
                if let Some(t) = draft_tempo {
                    draft_proj.tempo_bpm = t;
                }
                if let Some(k) = draft_key {
                    draft_proj.key = k;
                }
                if let Some(a) = draft_alive {
                    draft_proj.alive = a;
                }
                if let Ok(text) = draft_proj.to_text()
                    && let Some(change) = &mut self.pending_change
                {
                    change.diff = nada_agent::ProjectDiff::between(&change.original_text, &text);
                    change.proposed_text = text;
                }
                self.hear_change(true);
            }
            return;
        }
        let mut p = doc.project.clone();
        if self.apply_blueprint_to_project(&mut p, vision) {
            self.edit(doc, p);
        }
    }

    pub(crate) fn apply_blueprint_to_project(&mut self, p: &mut Project, vision: String) -> bool {
        self.stop_guide_audition();
        self.guide.spark_input = vision.clone();
        let bp = build_blueprint(&vision);
        let mut mutated = false;
        if p.order.is_empty() {
            match bp.kind {
                BlueprintKind::MathRockChaos => {
                    p.tempo_bpm = 132.0;
                    p.key = "F Lydian".into();
                    p.alive = 0.28;
                }
                BlueprintKind::LoversBansuri => {
                    p.tempo_bpm = 96.0;
                    p.key = "D Dorian".into();
                    p.alive = 0.34;
                }
                BlueprintKind::ImagineThreshold => {
                    p.tempo_bpm = 128.0;
                    p.key = "A minor".into();
                    p.alive = 0.22;
                }
                BlueprintKind::VoiceRitual => {
                    p.tempo_bpm = 78.0;
                    p.key = "D Dorian".into();
                    p.alive = 0.40;
                }
                BlueprintKind::OrganicChimera => {
                    p.tempo_bpm = 104.0;
                    p.key = "F Lydian".into();
                    p.alive = 0.35;
                }
            }
            mutated = true;
        }
        self.guide.advice = format!(
            "Bouwplan klaar ({} stappen) voor \"{}\". Proefluister elke optie eerst voordat je hem vastzet!",
            bp.steps.len(),
            bp.vision,
        );
        self.guide.blueprint = Some(bp);
        self.guide.step_index = 1;
        self.guide.detour = None;
        self.guide.last_applied = None;
        self.reward_mentor_xp(2);
        mutated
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
            return Some(format!("Tweak: {title}"));
        }
        self.guide.blueprint.as_ref().map(|bp| {
            let idx = self.guide.step_index.min(bp.steps.len().saturating_sub(1));
            format!("{}/{} {}", idx + 1, bp.steps.len(), bp.steps[idx].title)
        })
    }

    pub(crate) fn guide_focus_from_name(&mut self, focus: &str, doc: &Arc<Document>) {
        let low = focus.trim().to_ascii_lowercase();
        self.stop_guide_audition();
        match low.as_str() {
            "blueprint" | "back" => {
                self.guide.detour = None;
            }
            "spark" => {
                self.guide.blueprint = None;
                self.guide.detour = None;
                self.guide.step_index = 0;
            }
            "next" => {
                self.guide.detour = None;
                if let Some(bp) = &self.guide.blueprint {
                    self.guide.step_index =
                        (self.guide.step_index + 1).min(bp.steps.len().saturating_sub(1));
                }
            }
            "prev" | "previous" => {
                self.guide.detour = None;
                self.guide.step_index = self.guide.step_index.saturating_sub(1);
            }
            _ => {
                if let Some((title, body, kind, advice)) = route_tweak_request(&low, &doc.project) {
                    self.guide.detour = Some((title, body, kind));
                    self.guide.advice = advice;
                } else {
                    self.guide.detour = None;
                }
            }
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

    fn start_guide_audition(&mut self, doc: &Arc<Document>, card_id: &str, candidate: Project) {
        self.stop_craft_preview();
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
        if self.guide.auditioning_card.is_none() {
            self.guide.audition_started_play = !self.running;
        }
        self.guide.auditioning_card = Some(card_id.to_owned());
        // Bypass the 70ms preview throttle so rapid A/B/C audition clicks always swap cleanly.
        self.preview_at = None;
        self.send(Command::Preview(doc.clone(), Box::new(candidate)));
        if self.position.beat >= candidate_end {
            self.seek(0.0);
        }
        if !self.running {
            self.play(true);
        }
    }

    pub(crate) fn stop_guide_audition(&mut self) {
        self.stop_craft_preview();
        if self.guide.auditioning_card.take().is_some() {
            if self.pending_change.is_some() {
                self.hear_change(self.hear_after);
            } else {
                self.send(Command::Restore);
            }
            if std::mem::take(&mut self.guide.audition_started_play) && self.running {
                self.play(false);
            }
        }
    }

    fn draw_mini_arc(&self, ui: &mut Ui, doc: &Arc<Document>, rect: Rect, active_frac: f32) {
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 4.0, Color32::from_rgb(16, 18, 25));
        let total = doc.end.max(32.0);
        let steps = 40usize;
        let mut prev: Option<Pos2> = None;
        for s in 0..=steps {
            let u = s as f32 / steps as f32;
            let beat = f64::from(u) * total;
            let val = if doc.project.has_tide_or_warp() {
                doc.project.tide_at_beat(beat) as f32
            } else {
                // Gentle indicative song arc when no Tide is drawn yet
                0.22 + 0.56 * (std::f32::consts::PI * u).sin()
            };
            let x = rect.left() + 4.0 + u * (rect.width() - 8.0);
            let y = rect.bottom() - 4.0 - val.clamp(0.0, 1.0) * (rect.height() - 8.0);
            let pt = pos2(x, y);
            if let Some(a) = prev {
                let col = if (u - active_frac).abs() < 0.14 {
                    GUIDE_GOLD
                } else {
                    Color32::from_rgba_unmultiplied(
                        GUIDE_CYAN.r(),
                        GUIDE_CYAN.g(),
                        GUIDE_CYAN.b(),
                        155,
                    )
                };
                p.line_segment([a, pt], Stroke::new(1.8, col));
            }
            prev = Some(pt);
        }
        // Highlight current phase marker
        let mx = rect.left() + 4.0 + active_frac.clamp(0.0, 1.0) * (rect.width() - 8.0);
        p.vline(
            mx,
            rect.y_range(),
            Stroke::new(1.2, Color32::from_rgba_unmultiplied(235, 190, 88, 160)),
        );
        p.rect_stroke(rect, 4.0, Stroke::new(1.0, SOFT_LINE), StrokeKind::Inside);
    }

    /// Full single-focus `Guide` creation sanctuary.
    pub(crate) fn guide_view(&mut self, ui: &mut Ui, doc: &Arc<Document>) -> f32 {
        if self.running
            || self.ask_job.is_some()
            || self.master_job.is_some()
            || self.audio_capture.is_some()
        {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
        let full = ui.available_rect_before_wrap();
        ui.painter().rect_filled(full, 0.0, DARK);

        let ribbon_h = 56.0;
        let bottom_h = if self.pending_change.is_some() {
            174.0
        } else {
            124.0
        };
        let ribbon = Rect::from_min_max(full.min, pos2(full.right(), full.top() + ribbon_h));
        let coach_bar = Rect::from_min_max(pos2(full.left(), full.bottom() - bottom_h), full.max);
        let stage_area = Rect::from_min_max(
            pos2(full.left(), ribbon.bottom()),
            pos2(full.right(), coach_bar.top()),
        );

        let level = self.mentor_level();
        let compact_steps = ribbon.width() < 1260.0;

        // --- 1. Top Journey Ribbon + Live Mini Energy/Chaos Arc + Adaptive Mentor Badge ---
        ui.painter().rect_filled(ribbon, 0.0, PANEL);
        ui.painter()
            .hline(ribbon.x_range(), ribbon.bottom(), Stroke::new(1.0, LINE));
        let mut clicked_step: Option<usize> = None;
        let mut clear_detour = false;
        let mut cycle_mentor = false;
        let mut open_voice_sketch = false;
        ui.scope_builder(
            UiBuilder::new()
                .id_salt("guide_ribbon")
                .max_rect(ribbon.shrink2(vec2(16.0, 8.0))),
            |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = if compact_steps { 5.0 } else { 7.0 };
                    ui.label(strong("GUIDE", 12.5).color(GUIDE_GOLD));
                    use crate::glyphs::{self, Glyph};
                    if glyphs::icon_button(ui, Glyph::Play, self.running, "Afspelen · Spatie", 0.0).clicked() {
                        self.play(true);
                    }
                    if glyphs::icon_button(ui, Glyph::Stop, false, "Stop", 0.0).clicked() {
                        self.transport_stop();
                    }
                    let silence = glyphs::button(ui, Glyph::Stilte, "Stilte", false, 0.0);
                    self.note_hover(&silence, "Stilte", "Dempt vastgehouden noten, live invoer en effectstaarten in één gebaar.", Some("Esc"));
                    if silence.clicked() {
                        self.panic_silence();
                    }
                    ui.separator();

                    // Adaptive mentor level pill (clickable to cycle OR changed by text command!)
                    let lvl_col = match level {
                        MentorLevel::Verkenner => SAFFRON,
                        MentorLevel::Bouwer => GUIDE_GOLD,
                        MentorLevel::Alchemist => GUIDE_CYAN,
                    };
                    let mentor = ui
                        .add(
                            egui::Button::new(
                                RichText::new(level.label()).size(10.5).color(lvl_col),
                            )
                            .fill(FIELD)
                            .stroke(Stroke::new(1.0, LINE)),
                        )
                        ;
                    self.note_hover(&mentor, "Mentorniveau", "Kies hoeveel muzikale uitleg en detail Agent Nada bij elke stap geeft.", Some("Klik om het niveau te wijzigen, of typ ‘simpeler’ in Guide."));
                    if mentor.clicked() {
                        cycle_mentor = true;
                    }

                    ui.separator();

                    let active_frac = if let Some(bp) = &self.guide.blueprint {
                        let current_idx =
                            self.guide.step_index.min(bp.steps.len().saturating_sub(1));
                        for (i, step) in bp.steps.iter().enumerate() {
                            let active = self.guide.detour.is_none() && i == current_idx;
                            let done = i < current_idx;
                            let text = if compact_steps && !active {
                                format!("{}", i + 1)
                            } else {
                                format!("{}. {}", i + 1, step.short)
                            };
                            let col = if active {
                                BONE
                            } else if done {
                                GUIDE_GOLD
                            } else {
                                MUTED
                            };
                            let btn = ui
                                .add(
                                    egui::Button::new(RichText::new(text).size(11.0).color(col))
                                        .fill(if active {
                                            Color32::from_rgb(56, 48, 30)
                                        } else {
                                            FIELD
                                        })
                                        .stroke(Stroke::new(
                                            1.0,
                                            if active { GUIDE_GOLD } else { LINE },
                                        )),
                                )
                                .on_hover_text(format!("{}. {}", i + 1, step.title));
                            if btn.clicked() {
                                clicked_step = Some(i);
                            }
                        }
                        if self.guide.detour.is_some()
                            && ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("← Bouwplan")
                                            .size(11.0)
                                            .color(GUIDE_CYAN),
                                    )
                                    .fill(RAISED)
                                    .stroke(Stroke::new(1.0, GUIDE_CYAN)),
                                )
                                .clicked()
                        {
                            clear_detour = true;
                        }
                        current_idx as f32 / (bp.steps.len().saturating_sub(1).max(1)) as f32
                    } else {
                        ui.label(small("Stap 1 · Beschrijf jouw nummer"));
                        if self.guide.detour.is_some()
                            && ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("← Terug").size(11.0).color(GUIDE_CYAN),
                                    )
                                    .fill(RAISED)
                                    .stroke(Stroke::new(1.0, GUIDE_CYAN)),
                                )
                                .clicked()
                        {
                            clear_detour = true;
                        }
                        0.0
                    };

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Neurie").size(11.0).color(GUIDE_CYAN),
                                )
                                .fill(FIELD)
                                .stroke(Stroke::new(1.0, LINE)),
                            )
                            .on_hover_text("Spreek of neurie een idee in → AI Instrument (Sketch) of Voice-Drone")
                            .clicked()
                        {
                            open_voice_sketch = true;
                        }
                        // Mini live tension / chaos arc of the entire song!
                        if ui.available_width() > 140.0 {
                            let (arc_rect, _) =
                                ui.allocate_exact_size(vec2(124.0, 26.0), Sense::hover());
                            self.draw_mini_arc(ui, doc, arc_rect, active_frac);
                        }
                    });
                });
            },
        );
        if cycle_mentor {
            self.set_mentor_level(level.next());
        }
        if let Some(i) = clicked_step {
            self.stop_guide_audition();
            self.guide.step_index = i;
            self.guide.detour = None;
        }
        if clear_detour {
            self.stop_guide_audition();
            self.guide.detour = None;
        }
        if open_voice_sketch {
            self.stop_guide_audition();
            self.guide.detour = Some((
                "Voice Sketch → AI Instrument / Drone".into(),
                "Neem je geneurie of spraak op en laat AI er een volledige instrumentpartij, solo of drone van maken.".into(),
                FocusKind::VoiceSketch,
            ));
        }

        // --- 2. Resolve the SINGLE active focus element + context + skill-adapted lesson ---
        let (step_badge, title, doing_now, bigger_picture, lesson, focus) = if let Some((
            dt,
            db,
            df,
        )) =
            self.guide.detour.clone()
        {
            (
                    "VRIJE TWEAK".to_owned(),
                    dt,
                    "Je werkt gericht aan jouw gekozen onderdeel — alles is live hoorbaar zonder je bouwplan kwijt te raken.".to_owned(),
                    db,
                    String::new(),
                    df,
                )
        } else if let Some(bp) = &self.guide.blueprint {
            let idx = self.guide.step_index.min(bp.steps.len().saturating_sub(1));
            let s = &bp.steps[idx];
            (
                format!("STAP {} VAN {}  ·  {}", idx + 1, bp.steps.len(), bp.vision),
                s.title.clone(),
                s.doing_now.clone(),
                s.bigger_picture.clone(),
                s.lesson(level).to_owned(),
                s.focus.clone(),
            )
        } else {
            (
                    "STAP 1 · START".to_owned(),
                    "Wat voor nummer wil je maken?".to_owned(),
                    "Geef in je eigen woorden aan welke sfeer, stijl of combinatie je zoekt — ik bouw een op maat gemaakt stappenplan en neem je stap voor stap mee.".to_owned(),
                    "Elke stap laat telkens maar één overzichtelijk element zien en leert je gaandeweg hoe Nada Shesha werkt.".to_owned(),
                    "Tip: begin klein en specifiek — één emotie + één contrast (bijv. Math Rock + Osho stilte) levert de sterkste nummers op.".to_owned(),
                    FocusKind::Spark,
                )
        };

        // --- 3. Centered Single-Element Focus Sanctuary ---
        let content_w = (stage_area.width() - 64.0).clamp(480.0, 880.0);
        let centered = Rect::from_min_size(
            pos2(
                stage_area.center().x - content_w * 0.5,
                stage_area.top() + 14.0,
            ),
            vec2(content_w, (stage_area.height() - 24.0).max(120.0)),
        );
        ui.scope_builder(
            UiBuilder::new().id_salt("guide_stage").max_rect(centered),
            |ui| {
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
                        ui.label(RichText::new(step_badge).size(11.0).color(GUIDE_GOLD));
                        if !matches!(&focus, FocusKind::Choices(ChoiceStep::Foundation(_) | ChoiceStep::Underlayer | ChoiceStep::SoundCraft)) {
                        ui.label(strong(&title, 25.0).color(BONE));

                        // Context + Skill-Adapted Musical Mentor Box
                        Frame::new()
                            .fill(Color32::from_rgb(18, 21, 29))
                            .stroke(Stroke::new(1.0, SOFT_LINE))
                            .corner_radius(8.0)
                            .inner_margin(13.0)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(RichText::new(format!("Nu: {doing_now}")).size(12.8).color(BONE));
                                ui.add_space(3.0);
                                ui.label(
                                    RichText::new(format!("Grotere plaatje: {bigger_picture}"))
                                        .size(11.8)
                                        .color(MUTED),
                                );
                                if !lesson.is_empty() {
                                    ui.add_space(5.0);
                                    ui.label(
                                        RichText::new(format!(
                                            "Mentor ({}): {lesson}",
                                            level.label()
                                        ))
                                        .size(11.8)
                                        .color(GUIDE_CYAN),
                                    );
                                }
                            });

                        }

                        // Proactive Wekker Whisper Chip (audio- & project-aware, unobtrusive!)
                        self.guide_wekker_whisper(ui, doc, &focus);

                        if let Some(card) = self.guide.auditioning_card.clone() {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("● Proefluisteren: {card}"))
                                        .size(12.0)
                                        .color(GUIDE_GOLD),
                                );
                                if ui.small_button("▪ Stop proefluister").clicked() {
                                    self.stop_guide_audition();
                                }
                            });
                        } else if let Some(msg) = &self.guide.last_applied {
                            ui.label(
                                RichText::new(format!(
                                    "● {msg}  ·  Druk op Spatie om live te luisteren"
                                ))
                                .size(12.0)
                                .color(GUIDE_CYAN),
                            );
                        }

                        // Strictly ONE active focus element
                        match focus {
                            FocusKind::Spark => self.guide_spark_card(ui, doc),
                            FocusKind::Choices(ChoiceStep::SoundCraft) => {
                                self.craft_card(ui, doc);
                                ui.collapsing("Zielknoppen & Effect-palet", |ui| {
                                    self.guide_tweaker_card(ui, doc, TweakTarget::Track(None), level);
                                });
                            }
                            FocusKind::Choices(step @ (ChoiceStep::Foundation(_) | ChoiceStep::Underlayer)) => {
                                self.craft_card(ui, doc);
                                ui.collapsing("Of kies direct een kant-en-klaar startpunt", |ui| {
                                    self.guide_choices_card(ui, doc, step);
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

                        // Calm Step Navigation Footer + optional All-Studio Drawer
                        let next_step_short = self
                            .guide
                            .blueprint
                            .as_ref()
                            .filter(|_| self.guide.detour.is_none() && self.guide.step_index > 0)
                            .map(|bp| {
                                bp.steps
                                    .get(self.guide.step_index + 1)
                                    .map(|s| s.short.clone())
                            });
                        if let Some(next_title) = next_step_short {
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                if ui.button("← Vorige stap").clicked() {
                                    self.stop_guide_audition();
                                    self.guide.step_index =
                                        self.guide.step_index.saturating_sub(1);
                                }
                                if ui
                                    .button(if self.guide.show_all_studio_tools {
                                        "Verberg extra Studio-opties ↑"
                                    } else {
                                        "Alle Studio-opties verkennen ↓"
                                    })
                                    .on_hover_text("Elk instrument, effect en hulpmiddel uit de volledige Studio is ook vanuit de Guide bereikbaar")
                                    .clicked()
                                {
                                    self.guide.show_all_studio_tools =
                                        !self.guide.show_all_studio_tools;
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if let Some(next_title) = &next_title
                                        && ui
                                            .add(
                                                egui::Button::new(
                                                    strong(
                                                        format!("Volgende: {next_title} →"),
                                                        12.5,
                                                    )
                                                    .color(GUIDE_GOLD),
                                                )
                                                .fill(RAISED)
                                                .stroke(Stroke::new(1.0, SAFFRON)),
                                            )
                                            .clicked()
                                    {
                                        self.stop_guide_audition();
                                        self.guide.step_index += 1;
                                        self.guide.last_applied = None;
                                        self.reward_mentor_xp(2);
                                    }
                                });
                            });
                            if self.guide.show_all_studio_tools {
                                self.guide_all_tools_drawer(ui, doc);
                            }
                        }
                    });
            },
        );

        // --- 4. Bottom Comprehensive Guidance & Tweak Bar ---
        ui.painter().rect_filled(coach_bar, 0.0, PANEL);
        ui.painter()
            .hline(coach_bar.x_range(), coach_bar.top(), Stroke::new(1.0, LINE));
        ui.scope_builder(
            UiBuilder::new()
                .id_salt("guide_coach_bar")
                .max_rect(coach_bar.shrink2(vec2(18.0, 8.0))),
            |ui| {
                if self.pending_change.is_some() {
                    self.preview_bar(ui);
                    ui.add_space(4.0);
                }
                let shown_advice = if self.ask_job.is_some() {
                    self.messages
                        .last()
                        .map(|m| m.answer.trim())
                        .filter(|s| !s.is_empty())
                        .unwrap_or("AI-mentor denkt en bouwt mee…")
                } else {
                    self.guide.advice.as_str()
                };
                ScrollArea::vertical()
                    .id_salt("guide_advice_scroll")
                    .max_height(46.0)
                    .show(ui, |ui| {
                        ui.label(RichText::new(shown_advice).size(12.0).color(MUTED));
                    });
                ui.add_space(6.0);
                let mut submit_guide = false;
                let mut submit_ai = false;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let box_w = (ui.available_width() - 265.0).max(180.0);
                    let resp = ui.add(
                        TextEdit::singleline(&mut self.guide.coach_input)
                            .id(Id::unique("nada_prompt"))
                            .desired_width(box_w)
                            .margin(vec2(10.0, 7.0))
                            .hint_text(
                                "Vraag de AI ALLES in de DAW (effecten, automation, export, master, of 'zet me om naar studio mode')…",
                            ),
                    );
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        let trimmed = self.guide.coach_input.trim();
                        if trimmed.split_whitespace().count() <= 3
                            && detect_level_command(trimmed).is_some()
                        {
                            submit_guide = true;
                        } else {
                            submit_ai = true;
                        }
                    }
                    if ui
                        .add(
                            egui::Button::new(strong("Tweak-paneel", 12.0).color(GUIDE_CYAN))
                                .fill(RAISED)
                                .stroke(Stroke::new(1.0, GUIDE_CYAN)),
                        )
                        .on_hover_text("Open direct het lokale bedieningspaneel voor een effect, instrument of tool")
                        .clicked()
                    {
                        submit_guide = true;
                    }
                    if self.ask_job.is_some() {
                        if action(ui, "▪ Stop", true)
                            .on_hover_text("Stop het lopende AI-verzoek")
                            .clicked()
                        {
                            self.cancel_ask();
                        }
                    } else if ui
                        .add(
                            egui::Button::new(strong("Vraag Agent Nada", 12.0).color(GUIDE_GOLD))
                                .fill(RAISED)
                                .stroke(Stroke::new(1.0, SAFFRON)),
                        )
                        .on_hover_text(
                            "Laat de AI-agent alles in het nummer én de DAW aanpassen (inclusief effecten, automation, export, master of switch naar Studio)",
                        )
                        .clicked()
                    {
                        submit_ai = true;
                    }
                });
                let text = self.guide.coach_input.trim().to_owned();
                if submit_guide && !text.is_empty() {
                    if let Some((new_lvl, reply)) = detect_level_command(&text) {
                        self.set_mentor_level(new_lvl);
                        self.guide.advice = reply.into();
                        self.guide.coach_input.clear();
                    } else if let Some((dt, db, df, advice)) =
                        route_tweak_request(&text, &doc.project)
                    {
                        self.stop_guide_audition();
                        self.guide.detour = Some((dt, db, df));
                        self.guide.advice = advice;
                        self.guide.coach_input.clear();
                        self.reward_mentor_xp(1);
                    } else {
                        submit_ai = true;
                    }
                }
                if submit_ai && !text.is_empty() {
                    if self.ask_job.is_some() {
                        self.guide.advice =
                            "Even geduld — de AI-mentor rondt eerst het huidige verzoek af (of klik ▪ Stop)."
                                .into();
                    } else {
                        self.stop_guide_audition();
                        let lvl_name = self.mentor_level().label();
                        let context_prefix = self.guide.blueprint.as_ref().map_or_else(
                            || format!("[Guide Mode | Mentor level: {lvl_name}. Answer in clear Dutch, teach why, and propose/apply concrete Nada Shesha changes when requested.]\n\n"),
                            |bp| {
                                let step = &bp.steps[self.guide.step_index.min(bp.steps.len() - 1)];
                                format!(
                                    "[Guided Song Blueprint: {} | Step: {} — {} | Mentor level: {lvl_name}]\n\
                                     Respond in clear Dutch adapted to mentor level {lvl_name}, explain musical choices/effects, mention optional DSPs outside the plan when helpful, and edit project.toml cleanly (including full-song sections and volume/filter automation when asked).\n\n",
                                    bp.vision, step.title, step.doing_now
                                )
                            },
                        );
                        self.guide.advice = format!("Verzoek aan AI-mentor gestuurd: \"{text}\"");
                        self.guide.coach_input.clear();
                        self.send_guided_ai(ui.ctx(), doc, format!("{context_prefix}{text}"));
                    }
                }
            },
        );
        coach_bar.top()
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
                "Wekker merkt sterke herhaling (autopiloot) — breek hem open met Warp of een Osho-pauze?",
                "Open Warp →",
                FocusKind::SoulTweaker(TweakTarget::GlobalWarp),
            ))
        } else if doc.project.order.len() >= 2
            && !doc.project.has_field_warp()
            && !matches!(focus, FocusKind::FieldMini | FocusKind::Spark)
        {
            Some((
                "field_warp",
                "Tip buiten het plan: je hebt losse sporen — proefluister hoe ze versmelten in het Field.",
                "Open Field →",
                FocusKind::FieldMini,
            ))
        } else if !doc.project.order.is_empty()
            && !has_auto
            && !matches!(focus, FocusKind::SimpleArrangement | FocusKind::Spark)
        {
            Some((
                "whole_song_auto",
                "Tip voor een heel nummer: je volumes staan nog stil — bouw een ademende 48-maten opbouw.",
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
                .fill(Color32::from_rgb(35, 31, 27))
                .stroke(Stroke::new(
                    1.0,
                    Color32::from_rgba_unmultiplied(90, 212, 232, 85),
                ))
                .corner_radius(6.0)
                .inner_margin(8.0)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(format!("• {msg}"))
                            .size(11.5)
                            .color(GUIDE_CYAN),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .small_button("×")
                                .on_hover_text("Verberg deze suggestie")
                                .clicked()
                            {
                                self.guide.dismissed_whisper = Some(key.to_owned());
                            }
                            if ui.small_button(btn).clicked() {
                                self.stop_guide_audition();
                                self.guide.detour =
                                    Some(("Wekker Suggestie".into(), msg.into(), next_focus));
                            }
                        });
                    });
                });
        }
    }

    fn send_guided_ai(&mut self, ctx: &Context, doc: &Arc<Document>, prompt: String) {
        if prompt.is_empty() || self.ask_job.is_some() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let direction = nada_agent::Direction {
            provider: self.prefs.provider.parse().unwrap_or_default(),
            boldness: self.boldness,
            studio: self.studio_context(doc),
            preview_only: true,
        };
        let job = cloud::ask(
            ctx.clone(),
            doc.dir.clone(),
            self.conversation.clone(),
            prompt.clone(),
            self.prefs.clone(),
            direction,
            cancel.clone(),
        );
        let display_prompt = prompt
            .rsplit("\n\n")
            .next()
            .unwrap_or(&prompt)
            .trim()
            .to_owned();
        self.messages.push(Message {
            prompt: display_prompt,
            thinking: String::new(),
            answer: String::new(),
            actions: Vec::new(),
            cost: String::new(),
            result: String::new(),
        });
        self.ask_job = Some((job, cancel));
    }

    fn guide_spark_card(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        Frame::new()
            .fill(GUIDE_CARD)
            .stroke(Stroke::new(1.0, LINE))
            .corner_radius(10.0)
            .inner_margin(18.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(strong("Beschrijf het nummer dat je wilt maken", 14.5).color(BONE));
                ui.add_space(6.0);
                let mut start_plan = false;
                let resp = ui.add(
                    TextEdit::multiline(&mut self.guide.spark_input)
                        .desired_rows(2)
                        .desired_width(ui.available_width())
                        .hint_text("Bijv. 'Math rock / Midwest emo gitaarstructuur die continu in organische chaos en Osho-pauzes warpt'"),
                );
                if resp.has_focus()
                    && ui.input(|i| i.key_pressed(Key::Enter) && (i.modifiers.ctrl || i.modifiers.command))
                {
                    start_plan = true;
                }
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                strong("Maak mijn bouwplan & start →", 13.0).color(GUIDE_GOLD),
                            )
                            .fill(RAISED)
                            .stroke(Stroke::new(1.2, SAFFRON)),
                        )
                        .clicked()
                    {
                        start_plan = true;
                    }
                    if ui
                        .button("Start met geneurie / stem-opname")
                        .on_hover_text("Neem je stem of neuriën op en zet het via Lyria/Stability/Fal om in een instrumentpartij")
                        .clicked()
                    {
                        self.stop_guide_audition();
                        self.guide.detour = Some((
                            "Voice Sketch → AI Instrument / Drone".into(),
                            "Begin het nummer vanuit je eigen stem of geneurie.".into(),
                            FocusKind::VoiceSketch,
                        ));
                    }
                    if ui
                        .button("Start vanuit Songkits (15 artiesten mengen)")
                        .on_hover_text("Meng tot 3 neurale artiest- & stijl-Songkits met modulaire lagen en Arya/Lyria sample-recepten")
                        .clicked()
                    {
                        self.stop_guide_audition();
                        self.guide.detour = Some((
                            "Songkits — 15 Artiesten & Stijlen Mengen".into(),
                            "Kies tot 3 Songkits en meng precies de lagen die je wilt in je nummer.".into(),
                            FocusKind::SongKits,
                        ));
                    }
                    if ui
                        .button("Start vanuit beeld (Paint)")
                        .on_hover_text("Laad een foto of schilder licht direct om naar klank")
                        .clicked()
                    {
                        self.stop_guide_audition();
                        self.main_mode = crate::MainMode::Studio;
                        self.editor = Editor::Paint;
                    }
                });
                ui.add_space(10.0);
                ui.label(label("OF KIES EEN VERTREKPUNT"));
                ui.add_space(4.0);
                for (title, desc, seed_prompt) in [
                    (
                        "Math Rock / Midwest Emo × Osho Stilte",
                        "Open FACGCE-voicings door Neural Amp, organische onderlaag, Osho-pauzes op de Tide en hele 48-maten automation-boog.",
                        "Math rock midwest emo gitaarstructuur met organische onderlaag, Osho pauzes en continue structuur-chaos warp",
                    ),
                    (
                        "Lovers Droom × Indiase Bansuri & Stem-Drone",
                        "Warme emotionele pads, vloeiende legato Bansuri-meend, neural stem-drone en langzame orbits in het Field.",
                        "Lovers dromerige sfeer met Indiase bansuri fluit, warme pads en dronende stem-onderlaag",
                    ),
                    (
                        "Imagine Trance × Chaos Drempel",
                        "Stevige harmonische opbouw, emotionele breakdown, plotselinge drempel naar chaos en krachtige AI Master.",
                        "Imagine trance opbouw met volle harmonische breakdown en plotselinge chaos drempels",
                    ),
                    (
                        "Osho / Sadhguru Ritueel & Kadans",
                        "Spreekritmes en diepe pauzes als fundament voor Kala, Bansuri en een ademende Chimera-drone.",
                        "Osho pauzes en Sadhguru kadans met neurale stem-drone en organisch Kala ritme",
                    ),
                ] {
                    Frame::new()
                        .fill(FIELD)
                        .stroke(Stroke::new(1.0, SOFT_LINE))
                        .corner_radius(8.0)
                        .inner_margin(10.0)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(strong(title, 13.0).color(GUIDE_GOLD));
                            ui.add_space(2.0);
                            ui.label(small(desc));
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.button("Kies →").clicked() {
                                        self.guide.spark_input = seed_prompt.into();
                                        start_plan = true;
                                    }
                                });
                            });
                        });
                    ui.add_space(4.0);
                }
                if start_plan {
                    let vision = self.guide.spark_input.clone();
                    self.start_blueprint_from_vision(doc, vision);
                }
            });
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
        let is_auditioning = self.guide.auditioning_card.as_deref() == Some(title);
        Frame::new()
            .fill(GUIDE_CARD)
            .stroke(Stroke::new(
                1.0,
                if is_auditioning { GUIDE_GOLD } else { LINE },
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
                                egui::Button::new(strong("Kies deze", 12.0).color(GUIDE_GOLD))
                                    .fill(RAISED)
                                    .stroke(Stroke::new(1.0, SAFFRON)),
                            )
                            .clicked()
                        {
                            self.stop_craft_preview();
                            self.guide.auditioning_card = None;
                            self.guide.audition_started_play = false;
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
                                self.stop_guide_audition();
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
            ChoiceStep::Foundation(BlueprintKind::MathRockChaos) => {
                self.render_choice_option(
                    ui,
                    doc,
                    "A · Math Rock / Midwest Emo Cluster Wall → Neural Amp",
                    "Agressieve open-stemming maj7/min2-clusters op Emo Drive gitaar door Tweed Grit + WaveNet Neural Amp.",
                    |p| {
                        let name = nada_core::rigs::add_emo_rig(p, EmoRigStyle::MidwestEmoWall);
                        format!("Emo Cluster Wall '{name}' toegevoegd")
                    },
                );
                self.render_choice_option(
                    ui,
                    doc,
                    "B · FACGCE Twinkle Maj9 Akkoorden → Tube Amp + Memory",
                    "Sprankelende open-FACGCE maj9 voicings met 26 ms plectrum-strum en Memory-mist.",
                    |p| {
                        let name = nada_core::rigs::add_emo_rig(p, EmoRigStyle::FacgceTwinkle);
                        format!("FACGCE Twinkle '{name}' toegevoegd")
                    },
                );
                self.render_choice_option(
                    ui,
                    doc,
                    "C · Analoge Boven- & Ondertonen Stack → Neural Amp + Mirror",
                    "Dikke analoge saw+pulse+sub voicings (Fmaj9 / Am11 / Cadd9) recht een hete Neural Amp + Mirror in.",
                    |p| {
                        let name =
                            nada_core::rigs::add_emo_rig(p, EmoRigStyle::AnalogOvertoneNeural);
                        format!("Analoge Overtone Wall '{name}' toegevoegd")
                    },
                );
            }
            ChoiceStep::Foundation(BlueprintKind::LoversBansuri) => {
                self.render_choice_option(
                    ui,
                    doc,
                    "A · Indiase Bansuri / Shakuhachi Legato Melodie",
                    "Vloeiende bamboefluit met echte legato meend-glijtonen en zachte adem-chiff.",
                    move |p| {
                        let a = nada_core::cadence::from_profile(SpeechProfile::Maharishi, 8, bpb);
                        let name = nada_core::cadence::add_cadence_track(
                            p,
                            &a,
                            CadenceTarget::Bansuri,
                            "bansuri",
                        );
                        format!("Bansuri '{name}' toegevoegd")
                    },
                );
                self.render_choice_option(
                    ui,
                    doc,
                    "B · Dromerige FACGCE Twinkle Akkoorden → Tube Amp + Memory",
                    "Zachte, nostalgische open-FACGCE maj9 voicings die als warm bed onder de fluit zweven.",
                    |p| {
                        let name = nada_core::rigs::add_emo_rig(p, EmoRigStyle::FacgceTwinkle);
                        format!("FACGCE Twinkle '{name}' toegevoegd")
                    },
                );
                self.render_choice_option(
                    ui,
                    doc,
                    "C · Living Chimera Droom-Pad (Breath Voice + Moss)",
                    "Warme hybride koor- en glas-onderlaag die langzaam door de vier spectrale hoeken ademt.",
                    |p| {
                        let name = nada_core::cadence::add_organic_underlayer(
                            p,
                            UnderlayerStyle::LivingBed,
                        );
                        format!("Living Chimera Pad '{name}' toegevoegd")
                    },
                );
            }
            ChoiceStep::Foundation(BlueprintKind::ImagineThreshold) => {
                self.render_choice_option(
                    ui,
                    doc,
                    "A · Analoge Boven- & Ondertonen Stack → Neural Amp + Mirror",
                    "Volle supersaw/sub harmonische muur die klaarstaat voor grote breakdowns en trance-opbouw.",
                    |p| {
                        let name =
                            nada_core::rigs::add_emo_rig(p, EmoRigStyle::AnalogOvertoneNeural);
                        format!("Analoge Overtone Stack '{name}' toegevoegd")
                    },
                );
                self.render_choice_option(
                    ui,
                    doc,
                    "B · Imagine Drum Kit Puls (Kick, Snare & Hi-Hat Groove)",
                    "Stevige vier-op-de-vloer Imagine-puls als hartslag voor je opbouw en plotselinge drempels.",
                    move |p| {
                        let mut kit = device("kit", &p.sounds);
                        kit.params
                            .insert("style".into(), Setting::Choice("imagine_lovers".into()));
                        let name = add_track(p, "pulse_kit", Some(kit));
                        if let Some(t) = p.tracks.get_mut(&name) {
                            t.clips.push(Clip::Notes(NoteClip {
                                start_beats: 0.0,
                                length_beats: bpb * 4.0,
                                loop_beats: Some(bpb * 4.0),
                                notes: "0 C2 0.25 0.92\n0.5 F#2 0.15 0.55\n1 C2 0.25 0.88\n1 D2 0.25 0.80\n1.5 F#2 0.15 0.60\n2 C2 0.25 0.90\n2.5 F#2 0.15 0.55\n3 C2 0.25 0.88\n3 D2 0.25 0.82\n3.5 F#2 0.15 0.65".into(),
                            }));
                        }
                        format!("Imagine Puls '{name}' toegevoegd")
                    },
                );
                self.render_choice_option(
                    ui,
                    doc,
                    "C · Living Organic Bed (Chimera + Glass Resonator)",
                    "Atmospherisch tegenwicht zodat de breakdown na een drempel meteen magisch openvalt.",
                    |p| {
                        let name = nada_core::cadence::add_organic_underlayer(
                            p,
                            UnderlayerStyle::LivingBed,
                        );
                        format!("Organic Bed '{name}' toegevoegd")
                    },
                );
            }
            ChoiceStep::Foundation(BlueprintKind::VoiceRitual) => {
                self.render_choice_option(
                    ui,
                    doc,
                    "A · Osho Pauzes → Tide Drempels",
                    "Dramatische, hangende stiltes die het hele klankveld ineens openbreken.",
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
                    "Geaarde bariton-spreekkadans vertaald naar een levend hout- en huid-ritme.",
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
                    "Zangerige spreekmelodie omgezet naar vloeiende bamboefluit-glijtonen.",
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
            ChoiceStep::Foundation(BlueprintKind::OrganicChimera) => {
                self.render_choice_option(
                    ui,
                    doc,
                    "A · Living Organic Chimera Bed (Breath Voice + Glass + Moss)",
                    "Ademende hybride klankwereld die langzaam tussen vier spectrale DNA-hoeken morpht.",
                    |p| {
                        let name = nada_core::cadence::add_organic_underlayer(
                            p,
                            UnderlayerStyle::LivingBed,
                        );
                        format!("Living Chimera Bed '{name}' toegevoegd")
                    },
                );
                self.render_choice_option(
                    ui,
                    doc,
                    "B · Ghost Kala (Levend Mycelium / Zwerm-ritme)",
                    "Organische percussie-ader van hout, huid en brons die zelfstandig met het tempo ademt.",
                    |p| {
                        let name = nada_core::cadence::add_organic_underlayer(
                            p,
                            UnderlayerStyle::GhostKala,
                        );
                        format!("Ghost Kala '{name}' toegevoegd")
                    },
                );
                self.render_choice_option(
                    ui,
                    doc,
                    "C · FACGCE Twinkle Maj9 Akkoorden → Tube Amp + Memory",
                    "Heldere emotionele gitaar-akkoorden als menselijk anker in je organische klanklandschap.",
                    |p| {
                        let name = nada_core::rigs::add_emo_rig(p, EmoRigStyle::FacgceTwinkle);
                        format!("FACGCE Twinkle '{name}' toegevoegd")
                    },
                );
            }
            ChoiceStep::Underlayer => {
                self.render_choice_option(
                    ui,
                    doc,
                    "A · Living Organic Bed (Chimera + Glass Resonator + Moss)",
                    "Subtiele ademende onderlaag (chaos 60%) zodat gestructureerde delen levend en uniek blijven.",
                    |p| {
                        let name = nada_core::cadence::add_organic_underlayer(
                            p,
                            UnderlayerStyle::LivingBed,
                        );
                        format!("Organic Bed '{name}' toegevoegd")
                    },
                );
                self.render_choice_option(
                    ui,
                    doc,
                    "B · Ghost Kala (Levend Mycelium / Zwerm-ritme)",
                    "Fluisterzachte organische percussie-ader van hout en brons onder je hoofdgroove.",
                    |p| {
                        let name = nada_core::cadence::add_organic_underlayer(
                            p,
                            UnderlayerStyle::GhostKala,
                        );
                        format!("Ghost Kala '{name}' toegevoegd")
                    },
                );
                self.render_choice_option(
                    ui,
                    doc,
                    "C · Osho Pauzes op de Globale Tide-golf",
                    "Legt Osho's kenmerkende hangende stiltes als scherpe drempels op je Order ↔ Chaos golf.",
                    move |p| {
                        let a = nada_core::cadence::from_profile(SpeechProfile::Osho, 16, bpb);
                        nada_core::cadence::apply_pauses_to_tide(p, &a, true);
                        "Osho-pauzes op de globale Tide gezet".into()
                    },
                );
            }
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
                    .fill(GUIDE_CARD)
                    .stroke(Stroke::new(1.0, LINE))
                    .corner_radius(10.0)
                    .inner_margin(18.0)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(strong("Structuur ↔ Chaos Warp (Echo-State Attractor)", 14.0).color(GUIDE_CYAN));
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
                    .fill(GUIDE_CARD)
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
                                    .add(
                                        egui::Button::new(
                                            RichText::new(lbl).size(11.5).color(GUIDE_GOLD),
                                        )
                                        .fill(FIELD)
                                        .stroke(Stroke::new(1.0, SOFT_LINE)),
                                    )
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
                                    self.stop_guide_audition();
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
                    .fill(GUIDE_CARD)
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
                            ui.label(
                                strong(format!("{fx_kind} op '{name}'"), 14.5).color(GUIDE_CYAN),
                            );
                            ui.with_layout(
                                Layout::right_to_left(Align::Center),
                                |ui| match fx_idx {
                                    Some(i) => {
                                        if ui
                                            .small_button("Verwijder")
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
                                                egui::Button::new(
                                                    strong(
                                                        format!("+ Zet {fx_kind} op '{name}'"),
                                                        12.0,
                                                    )
                                                    .color(GUIDE_GOLD),
                                                )
                                                .fill(RAISED)
                                                .stroke(Stroke::new(1.0, SAFFRON)),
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
            .fill(GUIDE_CARD)
            .stroke(Stroke::new(1.0, LINE))
            .corner_radius(10.0)
            .inner_margin(18.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    if doc.project.order.len() >= 2
                        && ui
                            .add(
                                egui::Button::new(
                                    strong("Auto-Weave (STFT Sound + Kadans + Orbits)", 12.5)
                                        .color(GUIDE_GOLD),
                                )
                                .fill(RAISED)
                                .stroke(Stroke::new(1.0, SAFFRON)),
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
                        if ui.button("Open 2D Field →").clicked() {
                            self.stop_guide_audition();
                            self.main_mode = crate::MainMode::Studio;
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
                        ("Flux", ft.flux, GUIDE_GOLD),
                        ("Herhaling", ft.predictability, SAFFRON),
                        ("Chaos Pull", ft.chaos_pull, GUIDE_CYAN),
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
            .fill(GUIDE_CARD)
            .stroke(Stroke::new(1.0, LINE))
            .corner_radius(10.0)
            .inner_margin(16.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(strong("Secties & Spoorbalans", 14.0).color(BONE));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Open volledige tijdlijn →").clicked() {
                            self.stop_guide_audition();
                            self.main_mode = crate::MainMode::Studio;
                            self.view = View::Arrangement;
                        }
                        if ui
                            .add_enabled(
                                self.ask_job.is_none(),
                                egui::Button::new(
                                    RichText::new("Laat AI brug & variaties componeren")
                                        .size(11.5)
                                        .color(GUIDE_GOLD),
                                )
                                .fill(RAISED)
                                .stroke(Stroke::new(1.0, SAFFRON)),
                            )
                            .clicked()
                        {
                            self.stop_guide_audition();
                            self.send_guided_ai(
                                ui.ctx(),
                                doc,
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
                                    egui::Button::new(
                                        RichText::new(format!("{sname} (m.{start_bar}–{end_bar})"))
                                            .size(11.5)
                                            .color(GUIDE_GOLD),
                                    )
                                    .fill(FIELD)
                                    .stroke(Stroke::new(1.0, SOFT_LINE)),
                                )
                                .on_hover_text("Auto-Spotlight: loop direct deze sectie")
                                .clicked()
                            {
                                self.stop_guide_audition();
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
                                            .color(GUIDE_CYAN),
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
                                    if ui.button("Tweak →").clicked() {
                                        self.stop_guide_audition();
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
            .fill(GUIDE_CARD)
            .stroke(Stroke::new(1.0, LINE))
            .corner_radius(10.0)
            .inner_margin(18.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let recording = self.audio_capture.is_some();
                ui.label(strong("1. Spreek of neurie een idee in", 14.0).color(BONE));
                ui.label(small(
                    "Neem een melodie, ritme of gesproken zin op — daarna stuur je hem door naar een AI-instrument (Sketch), Neural Voice-Drone of Osho-pauzes.",
                ));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                strong(
                                    if recording {
                                        "▪ Stop microfoon-opname"
                                    } else {
                                        "● Start microfoon-opname"
                                    },
                                    13.0,
                                )
                                .color(if recording { CLIP } else { GUIDE_GOLD }),
                            )
                            .fill(RAISED)
                            .stroke(Stroke::new(1.2, if recording { CLIP } else { SAFFRON })),
                        )
                        .clicked()
                    {
                        self.stop_guide_audition();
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
                ui.horizontal(|ui| {
                    ui.label(small("Gewenst instrument / solo:"));
                    ui.add(
                        TextEdit::singleline(&mut self.guide.sketch_prompt)
                            .desired_width((ui.available_width() - 8.0).clamp(180.0, 360.0))
                            .hint_text("Bijv. 'Math rock gitaarsolo', 'Indiase bansuri', 'warme cello'"),
                    );
                });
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
                                        .button("AI Instrument (Sketch)")
                                        .on_hover_text(
                                            "Opent de Voice Sketch generator (Lyria / Stability / Fal) met deze opname als schets",
                                        )
                                        .clicked()
                                    {
                                        self.stop_guide_audition();
                                        self.main_mode = crate::MainMode::Studio;
                                        self.sounds_open = true;
                                        self.alchemy(
                                            crate::panels::Mode::Sketch,
                                            [name.clone(), String::new()],
                                        );
                                        self.sound.prompt = self.guide.sketch_prompt.clone();
                                    }
                                    if ui.button("Neural Voice-Drone").clicked() {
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
                                    if ui.button("Pauzes → Tide").clicked()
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
            .fill(GUIDE_CARD)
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
                                    egui::Button::new(
                                        strong(
                                            format!("{} — {}", style.label(), style.subtitle()),
                                            13.0,
                                        )
                                        .color(GUIDE_GOLD),
                                    )
                                    .fill(RAISED)
                                    .stroke(Stroke::new(1.0, SAFFRON)),
                                )
                                .clicked()
                            {
                                self.stop_guide_audition();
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
                        egui::Button::new(
                            strong("Exporteer nummer (WAV / MP3 / Stems)…", 13.0).color(BONE),
                        )
                        .fill(RAISED)
                        .stroke(Stroke::new(1.0, GUIDE_CYAN)),
                    )
                    .clicked()
                {
                    self.stop_guide_audition();
                    self.project_dialog(crate::panels::ProjectAction::Export);
                }
            });
    }

    /// Collapsible drawer exposing ALL Studio capabilities inside `Guide` without overwhelming the default screen.
    fn guide_all_tools_drawer(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        Frame::new()
            .fill(Color32::from_rgb(17, 19, 26))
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
                        if ui.small_button(lbl).clicked() {
                            self.stop_guide_audition();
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
                    if ui.small_button("Songkits Blender").clicked() {
                        self.stop_guide_audition();
                        self.guide.detour = Some((
                            "Songkits — 15 Artiesten & Stijlen Mengen".into(),
                            "Kies tot 3 neurale Songkits en meng precies de lagen die je wilt."
                                .into(),
                            FocusKind::SongKits,
                        ));
                    }
                    if ui.small_button("Indian Sacred Tabla & Kala").clicked() {
                        self.stop_guide_audition();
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
                    if ui.small_button("Neural Percussion Swarm").clicked() {
                        self.stop_guide_audition();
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
                    if ui.small_button("Western Studio Kit").clicked() {
                        self.stop_guide_audition();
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
                    if ui.small_button("Alien Percussion Shots").clicked() {
                        self.stop_guide_audition();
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
                    if ui.small_button("Paint Canvas").clicked() {
                        self.stop_guide_audition();
                        self.main_mode = crate::MainMode::Studio;
                        self.editor = Editor::Paint;
                    }
                    if ui.small_button("2D Field").clicked() {
                        self.stop_guide_audition();
                        self.main_mode = crate::MainMode::Studio;
                        self.view = View::Field;
                    }
                    if ui.small_button("Mixer").clicked() {
                        self.stop_guide_audition();
                        self.main_mode = crate::MainMode::Studio;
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
    fn stopping_a_card_audition_returns_to_the_selected_draft_preview() {
        for after in [false, true] {
            let mut ui = crate::test_ui::TestUi::new();
            let doc = ui.open_empty_project();
            let proposed = "tempo_bpm = 123";
            ui.studio.pending_change = Some(Box::new(crate::PendingChange {
                dir: doc.dir.clone(),
                original_text: doc.text.clone(),
                proposed_text: proposed.into(),
                generated_files: vec![],
                diff: nada_agent::ProjectDiff::between(&doc.text, proposed),
                wrote_full_project: false,
            }));
            ui.studio.hear_after = after;
            ui.studio.guide.auditioning_card = Some("card".into());
            ui.studio.stop_guide_audition();
            let command = ui.commands.try_recv().unwrap();
            if after {
                assert!(matches!(command, Command::PreviewText(text) if text == proposed));
            } else {
                assert!(matches!(command, Command::Restore));
            }
            assert_eq!(ui.studio.hear_after, after);
        }
    }

    #[test]
    fn blueprint_adapts_skill_commands_route_and_whole_song_arc_automates_every_track() {
        let emo = build_blueprint("math rock midwest emo met osho pauzes");
        assert_eq!(emo.kind, BlueprintKind::MathRockChaos);
        assert_eq!(emo.steps[1].short, "Akkoorden");
        assert_ne!(
            emo.steps[1].lesson(MentorLevel::Verkenner),
            emo.steps[1].lesson(MentorLevel::Alchemist)
        );

        let ritual = build_blueprint("osho pauzes en sadhguru stem drone");
        assert_eq!(ritual.kind, BlueprintKind::VoiceRitual);
        assert_eq!(ritual.steps[1].short, "Kadans");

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
