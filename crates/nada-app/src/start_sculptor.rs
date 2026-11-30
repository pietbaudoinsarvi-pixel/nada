use super::*;
use crate::{
    creative_preview::{SketchJob, audition_render},
    e8_constellation::Choice,
};
use egui::pos2;
use nada_core::rigs::{
    CraftHarmony, CraftMelody, CraftRhythm, CraftTimbre, OrganicLayer, crafted_tone_pads,
};
use nada_core::{
    e8_ontology::RootId,
    songkits::{SongKitId, profile, songkit_essence},
};
use std::sync::mpsc::TryRecvError;

const SKETCH_SETTLE: Duration = Duration::from_millis(160);
const WAVEFORM_BINS: usize = 96;
const HOVER_DWELL: Duration = Duration::from_millis(200);

pub(crate) struct BaseSound {
    pub timbre: CraftTimbre,
    pub name: &'static str,
    pub help: &'static str,
    family: usize,
    character: [f64; 4],
}

const FAMILIES: [&str; 5] = [
    "Alles (18)",
    "Snaren & Hout",
    "Adem & Stem",
    "Glas, Piano & Orgel",
    "Percussie & Vreemd",
];

impl BaseSound {
    const fn new(
        timbre: CraftTimbre,
        name: &'static str,
        help: &'static str,
        family: usize,
        character: [f64; 4],
    ) -> Self {
        Self {
            timbre,
            name,
            help,
            family,
            character,
        }
    }
}

pub(crate) const BASE_SOUNDS: [BaseSound; 18] = {
    use CraftTimbre::*;
    [
        BaseSound::new(
            WoodStrings,
            "Hout en snaren dichtbij",
            "Kies droog hout en hoor de snaar dicht bij de aanslag trillen.",
            1,
            [0.72, 0.12, 0.49, 0.26],
        ),
        BaseSound::new(
            WarmTubeGuitar,
            "Warme buizengitaar",
            "Kies een ronde gitaarklank en hoor zachte buizenvervorming op de hardere aanslagen.",
            1,
            [0.80, 0.26, 0.28, 0.38],
        ),
        BaseSound::new(
            DrivenStrings,
            "Rauwe snaar & drive",
            "Kies een felle snaar en hoor de versterker aan de rand van de toon schuren.",
            1,
            [0.48, 0.74, 0.24, 0.32],
        ),
        BaseSound::new(
            ShamisenPluck,
            "Shamisen · droge tik",
            "Kies een korte pluk en hoor de snaar ratelen tegen de houten brug.",
            1,
            [0.46, 0.28, 0.68, 0.18],
        ),
        BaseSound::new(
            WarmBass,
            "Diepe warme bas",
            "Kies een lager octaaf en hoor een ronde bas uit het hout opkomen.",
            1,
            [0.85, 0.12, 0.43, 0.20],
        ),
        BaseSound::new(
            BambooAir,
            "Bamboe met hoorbare adem",
            "Kies bamboe en hoor lucht langs de rand van elke toon.",
            2,
            [0.57, 0.34, 0.12, 0.45],
        ),
        BaseSound::new(
            OrganicVoice,
            "Fluisterende stem & nevel",
            "Kies een fluisterende klinker en hoor hoe die zacht om de toon beweegt.",
            2,
            [0.61, 0.29, 0.15, 0.68],
        ),
        BaseSound::new(
            ThroatChoir,
            "Keelzang & bronzen koor",
            "Kies een langzaam verschuivend koor en hoor bronzen boventonen boven de keelstem.",
            2,
            [0.69, 0.34, 0.18, 0.57],
        ),
        BaseSound::new(
            VaporBrass,
            "Zachte blazers in mist",
            "Kies een zachte blazersaanzet en hoor de heldere toon zacht uit de mist komen.",
            2,
            [0.76, 0.19, 0.10, 0.66],
        ),
        BaseSound::new(
            GlassBell,
            "Glas dat zacht oplicht",
            "Kies glas en hoor de heldere tik zacht en breed uitklinken.",
            3,
            [0.38, 0.16, 0.34, 0.57],
        ),
        BaseSound::new(
            FeltPiano,
            "Melancholische viltpiano",
            "Kies vilt en hoor een zachte hamertik met een gedempte uitklank.",
            3,
            [0.67, 0.10, 0.59, 0.44],
        ),
        BaseSound::new(
            ElectricBow,
            "Elektrische strijkboog",
            "Kies een gestreken toon en hoor het glas en de elektrische snaar samen zwellen.",
            3,
            [0.49, 0.40, 0.18, 0.55],
        ),
        BaseSound::new(
            AnalogBody,
            "Analoge warmte & zaagtand",
            "Kies een zaagtand en hoor de licht ontstemde golven om een lage toon bewegen.",
            3,
            [0.73, 0.33, 0.16, 0.36],
        ),
        BaseSound::new(
            SubOrgan,
            "Diep sub-orgel",
            "Kies een vaste lage luchtkolom en hoor de toon breed blijven hangen.",
            3,
            [0.82, 0.15, 0.13, 0.77],
        ),
        BaseSound::new(
            KalaTabla,
            "Tabla & kleipot",
            "Kies een tabla en hoor korte velklappen en ronde lage slagen om elkaar heen lopen.",
            4,
            [0.67, 0.31, 0.49, 0.29],
        ),
        BaseSound::new(
            KalaBronze,
            "Bronzen bellen & hout",
            "Kies brons en hoor metalen slagen in een houten ritme door elkaar weven.",
            4,
            [0.54, 0.27, 0.62, 0.48],
        ),
        BaseSound::new(
            KalaWaterIce,
            "IJskristal & waterdruppels",
            "Kies ijs en hoor korte kristallen stuiteren als druppels.",
            4,
            [0.24, 0.25, 0.21, 0.62],
        ),
        BaseSound::new(
            AlienShesha,
            "Klank uit een ander heelal",
            "Kies een onrustige mengvorm en hoor strijkglas, membraan en belkleur in elkaar schuiven.",
            4,
            [0.41, 0.52, 0.23, 0.76],
        ),
    ]
};

const MOTIONS: [(CraftRhythm, &str, &str); 6] = [
    (
        CraftRhythm::BreathingPulse,
        "Ademende pols",
        "Kies een pols die iets voor en achter de tel ademt.",
    ),
    (
        CraftRhythm::MathAsymmetric332,
        "3-3-2 tred",
        "Verdeel de telslagen in drie, drie en twee en hoor de laatste groep naar voren trekken.",
    ),
    (
        CraftRhythm::LooseHumanSwing,
        "Menselijke swing",
        "Kies swing en hoor sommige inzetten losjes achter de tel vallen.",
    ),
    (
        CraftRhythm::OshoStillnessPauses,
        "Osho-stiltes",
        "Laat stiltes vallen en hoor iedere inzet op zichzelf.",
    ),
    (
        CraftRhythm::FloatingDrone,
        "Lange drone",
        "Houd weinig tonen lang aan en hoor hun boventonen langzaam bewegen.",
    ),
    (
        CraftRhythm::ForwardDrive,
        "Voortstuwend",
        "Kies regelmatige ankers met korte tussennoten en hoor de frase vooruitgaan.",
    ),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Feeling {
    Hope,
    Memory,
    Question,
    Hypnosis,
    Bittersweet,
    Glide,
}

const FEELINGS: [(Feeling, &str, &str); 6] = [
    (
        Feeling::Hope,
        "Stijgende hoop",
        "Laat de melodie klimmen en hoor haar boven haar begin uitkomen.",
    ),
    (
        Feeling::Memory,
        "Warme herinnering",
        "Laat de melodie dalen en hoor haar zacht bij de grondtoon terugkomen.",
    ),
    (
        Feeling::Question,
        "Open vraag",
        "Laat tussen de tonen gaten vallen en hoor een frase die open eindigt.",
    ),
    (
        Feeling::Hypnosis,
        "Hypnotisch",
        "Kies een terugkerende toon en hoor de melodie eromheen draaien.",
    ),
    (
        Feeling::Bittersweet,
        "Bitterzoet",
        "Breng akkoordtonen dicht bij elkaar en hoor de spanning in de uitklank.",
    ),
    (
        Feeling::Glide,
        "Meend-glijders",
        "Bind de tonen aan elkaar en hoor de toonhoogte bij geschikte klanken glijden.",
    ),
];

const KEYS: [(&str, &str); 16] = [
    ("D major", "D groot"),
    ("D minor", "D klein"),
    ("D dorian", "D dorisch"),
    ("A minor", "A klein"),
    ("F# minor", "F# klein"),
    ("E phrygian", "E frygisch"),
    ("C minor", "C klein"),
    ("G major", "G groot"),
    ("F phrygian", "F frygisch"),
    ("G mixolydian", "G mixolydisch"),
    ("Bb minor", "Bes klein"),
    ("E minor", "E klein"),
    ("E major", "E groot"),
    ("D mixolydian", "D mixolydisch"),
    ("F minor", "F klein"),
    ("D phrygian", "D frygisch"),
];

const LAYERS: [(OrganicLayer, &str, &str); 3] = [
    (
        OrganicLayer::None,
        "Geen",
        "Kies de basis en hoor de klank zonder extra hout of nevel.",
    ),
    (
        OrganicLayer::WoodBridgeBody,
        "Houtlichaam",
        "Voeg een houten lichaam toe en hoor het meetrillen bij de aanslag.",
    ),
    (
        OrganicLayer::ChimeraFacesMist,
        "Chimera-mist",
        "Voeg een zacht tweede timbre toe en hoor het met je melodie meebewegen.",
    ),
];

pub(crate) fn key_name(key: &str) -> &str {
    KEYS.iter()
        .find(|(raw, _)| raw.eq_ignore_ascii_case(key))
        .map_or(key, |(_, name)| name)
}

struct SoulPatch {
    name: &'static str,
    timbre: CraftTimbre,
    character: [f64; 3],
    rhythm: CraftRhythm,
    feeling: Feeling,
    layer: OrganicLayer,
    effects: [bool; 4],
}

pub(crate) fn ziel_title(id: SongKitId) -> &'static str {
    soul_patch(id).name
}

fn soul_patch(id: SongKitId) -> SoulPatch {
    use CraftRhythm::*;
    use CraftTimbre::*;
    use Feeling::*;
    use OrganicLayer::{ChimeraFacesMist as Mist, None as Dry, WoodBridgeBody as Wood};
    use SongKitId::*;
    let (name, timbre, character, rhythm, feeling, layer, effects) = match id {
        CannonsHurricane => (
            "Cannons · Hurricane",
            AnalogBody,
            [0.79, 0.17, 0.64],
            BreathingPulse,
            Memory,
            Mist,
            [true, false, false, false],
        ),
        InfectedMushroom => (
            "Infected Mushroom",
            DrivenStrings,
            [0.38, 0.82, 0.30],
            ForwardDrive,
            Hypnosis,
            Dry,
            [false, true, true, true],
        ),
        ShpongleStarBanner => (
            "Shpongle · Star",
            BambooAir,
            [0.66, 0.28, 0.73],
            MathAsymmetric332,
            Glide,
            Mist,
            [true, false, false, true],
        ),
        ShpongleElation => (
            "Shpongle · Elation",
            ShamisenPluck,
            [0.52, 0.27, 0.61],
            LooseHumanSwing,
            Hope,
            Wood,
            [false, true, false, true],
        ),
        BernsteinAdagio => (
            "Bernstein · Adagio",
            ElectricBow,
            [0.85, 0.21, 0.84],
            FloatingDrone,
            Bittersweet,
            Mist,
            [true, false, false, false],
        ),
        HendrixLittleWing => (
            "Hendrix · Little Wing",
            WarmTubeGuitar,
            [0.78, 0.36, 0.52],
            LooseHumanSwing,
            Glide,
            Wood,
            [false, true, false, false],
        ),
        MilesDavisModal => (
            "Miles Davis · Modal",
            VaporBrass,
            [0.72, 0.26, 0.69],
            OshoStillnessPauses,
            Question,
            Dry,
            [true, false, false, false],
        ),
        SpringsteenFire => (
            "Springsteen · Fire",
            WoodStrings,
            [0.83, 0.18, 0.38],
            BreathingPulse,
            Hypnosis,
            Wood,
            [true, false, false, false],
        ),
        TearsForFears => (
            "Tears for Fears",
            AnalogBody,
            [0.70, 0.22, 0.76],
            LooseHumanSwing,
            Hope,
            Mist,
            [false, false, true, false],
        ),
        NirvanaKurt => (
            "Nirvana · Kurt",
            ThroatChoir,
            [0.48, 0.83, 0.40],
            BreathingPulse,
            Bittersweet,
            Wood,
            [false, true, true, false],
        ),
        AviciiHooks => (
            "Avicii · Hooks",
            FeltPiano,
            [0.56, 0.15, 0.58],
            MathAsymmetric332,
            Hope,
            Dry,
            [false, false, false, true],
        ),
        BryanAdamsRun => (
            "Bryan Adams · Run",
            DrivenStrings,
            [0.64, 0.71, 0.47],
            ForwardDrive,
            Question,
            Wood,
            [false, true, false, false],
        ),
        KlangkarussellGhostkeeper => (
            "Klangkarussell · Ghostkeeper",
            FeltPiano,
            [0.67, 0.29, 0.77],
            ForwardDrive,
            Hypnosis,
            Mist,
            [true, true, false, false],
        ),
        ThieveryLaFemme => (
            "Thievery · La Femme",
            OrganicVoice,
            [0.87, 0.12, 0.61],
            LooseHumanSwing,
            Memory,
            Mist,
            [true, false, false, true],
        ),
        ThieveryLebaneseBlonde => (
            "Thievery · Blonde",
            ShamisenPluck,
            [0.65, 0.41, 0.69],
            BreathingPulse,
            Glide,
            Wood,
            [false, false, true, true],
        ),
    };
    SoulPatch {
        name,
        timbre,
        character,
        rhythm,
        feeling,
        layer,
        effects,
    }
}

fn pad_note(pitch: u8, upper: bool) -> String {
    let name = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ][usize::from(pitch % 12)];
    if upper {
        format!("{name}↑")
    } else {
        name.into()
    }
}

fn sculpt_tile(ui: &mut Ui, name: &str, selected: bool, width: f32) -> egui::Response {
    ui.spacing_mut().button_padding.x = 5.;
    ui.add_sized(
        [width, 20.],
        Keycap::selectable(
            selected,
            strong(name, 11.5).color(if selected { GOLD } else { BONE }),
        )
        .led(if selected { GOLD } else { NEON_BRIGHT })
        .small()
        .left()
        .truncate(),
    )
}

#[derive(Clone, PartialEq)]
pub(super) struct Sculptor {
    pub(super) spec: SoundCraftSpec,
    pub(super) soul_mix: Vec<SongKitId>,
    pub(super) tempo: f64,
    pub(super) key: String,
    pub(super) agreed_key: bool,
    pub(super) agreed_tempo: bool,
    feeling: Feeling,
}

impl Default for Sculptor {
    fn default() -> Self {
        let mut sculptor = Self {
            spec: SoundCraftSpec::default(),
            soul_mix: Vec::new(),
            tempo: 92.,
            key: KEYS[0].0.into(),
            agreed_key: false,
            agreed_tempo: false,
            feeling: Feeling::Hope,
        };
        sculptor.select(BASE_SOUNDS[0].timbre);
        sculptor
    }
}

impl Sculptor {
    pub(super) fn select(&mut self, timbre: CraftTimbre) {
        self.spec.timbre = timbre;
        self.reset_character();
    }

    fn reset_character(&mut self) {
        [
            self.spec.warmth,
            self.spec.grit,
            self.spec.bridge_contact,
            self.spec.space,
        ] = self.starting_character();
    }

    fn starting_character(&self) -> [f64; 4] {
        if let Some(id) = self.spec.soul {
            let patch = soul_patch(id);
            if patch.timbre == self.spec.timbre {
                let [warmth, grit, space] = patch.character;
                return [warmth, grit, songkit_essence(id).bridge.contact, space];
            }
        }
        BASE_SOUNDS
            .iter()
            .find(|base| base.timbre == self.spec.timbre)
            .unwrap()
            .character
    }

    pub(super) fn telemetry(&self) -> String {
        let spec = &self.spec;
        let soul = spec.soul.map_or("Vrije klank", |id| soul_patch(id).name);
        let timbre = BASE_SOUNDS
            .iter()
            .find(|base| base.timbre == spec.timbre)
            .unwrap()
            .name;
        format!(
            "{soul} · {timbre} · {:.0} BPM · {}",
            self.tempo,
            key_name(&self.key)
        )
    }

    fn feel(&mut self, feeling: Feeling) {
        self.feeling = feeling;
        use CraftHarmony as H;
        use CraftMelody as M;
        (self.spec.melody, self.spec.harmony) = match feeling {
            Feeling::Hope => (M::RisingHope, H::FacgceMaj9),
            Feeling::Memory => (M::NostalgicFall, H::WarmMinor9),
            Feeling::Question => (M::QuestioningSparse, H::SuspendedTension),
            Feeling::Hypnosis => (M::CirclingHypnotic, H::OpenFifthDrone),
            Feeling::Bittersweet => (M::NostalgicFall, H::BittersweetCluster),
            Feeling::Glide => (M::MeendGlide, H::WarmMinor9),
        };
    }

    fn surprise(&mut self, rng: &mut crate::vibes::Rng) {
        let timbre = *rng.pick(&CraftTimbre::ALL);
        let timbre = if timbre == self.spec.timbre {
            // A surprise always changes the base sound, even if the draw repeats it.
            let i = CraftTimbre::ALL
                .iter()
                .position(|&item| item == timbre)
                .unwrap();
            CraftTimbre::ALL[(i + 1) % CraftTimbre::ALL.len()]
        } else {
            timbre
        };
        self.select(timbre);
        self.feel(rng.pick(&FEELINGS).0);
        self.spec.rhythm = rng.pick(&MOTIONS).0;
        if !self.agreed_key {
            self.key = rng.pick(&KEYS).0.into();
        }
        if !self.agreed_tempo {
            self.tempo = rng.range(68., 136.).round();
        }
        for value in [
            &mut self.spec.warmth,
            &mut self.spec.grit,
            &mut self.spec.bridge_contact,
            &mut self.spec.space,
            &mut self.spec.density,
            &mut self.spec.feel_release,
            &mut self.spec.tension,
            &mut self.spec.mutation,
        ] {
            *value = (*value + rng.range(-0.18, 0.18)).clamp(0., 1.);
        }
        self.spec.organic_layer = rng.pick(&LAYERS).0;
    }

    pub(super) fn agree_key(&mut self, key: String) {
        self.key = key;
        self.agreed_key = true;
    }

    pub(super) fn agree_tempo(&mut self, tempo: f64) {
        self.tempo = tempo;
        self.agreed_tempo = true;
    }

    fn select_soul(&mut self, id: SongKitId) {
        let patch = soul_patch(id);
        let profile = profile(id);
        let essence = songkit_essence(id);
        self.spec.soul = Some(id);
        self.soul_mix.retain(|other| *other != id);
        self.select(patch.timbre);
        self.feel(patch.feeling);
        if !self.agreed_key {
            self.key = profile.key.to_owned();
        }
        if !self.agreed_tempo {
            self.tempo = profile.tempo_bpm;
        }
        self.spec.rhythm = patch.rhythm;
        self.spec.organic_layer = patch.layer;
        self.spec.e8_root = Some(essence.home_root.get());
        [
            self.spec.fx_memory,
            self.spec.fx_erosion,
            self.spec.fx_mirror,
            self.spec.fx_gravity,
        ] = patch.effects;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sketch {
    Loop,
    Choice,
    Hover(CraftTimbre),
    Note(u8),
}

#[derive(Default)]
pub(super) struct StartPreview {
    looping: bool,
    waveform: Vec<f32>,
    sounding: Option<Sketch>,
    duration: f32,
    loop_frames: Option<Arc<[nada_core::Frame]>>,
    hover: Option<(CraftTimbre, Instant)>,
    peeked: bool,
    peek_active: bool,
    pending: Option<(Sketch, Instant)>,
    job: Option<(Sketch, SketchJob)>,
    superseded: bool,
}

impl StartPreview {
    fn set_waveform(&mut self, frames: &[nada_core::Frame]) {
        let len = frames.len();
        self.duration = len as f32 / nada_core::SAMPLE_RATE as f32;
        self.waveform.clear();
        self.waveform.extend((0..WAVEFORM_BINS).map(|bin| {
            frames[bin * len / WAVEFORM_BINS..(bin + 1) * len / WAVEFORM_BINS]
                .iter()
                .flatten()
                .map(|sample| sample.abs())
                .fold(0., f32::max)
        }));
    }

    pub(super) fn cancel(&mut self) {
        self.looping = false;
        self.loop_frames = None;
        self.peeked = true;
        self.peek_active = false;
        self.pending = None;
        self.superseded = true;
    }
}

impl Studio {
    pub(crate) fn apply_start_sound(&mut self, sound: &nada_agent::CockpitAction) {
        let sculptor = &mut self.obsidian.sculptor;
        let mut controls = sound.clone();
        controls.reply = None;
        if let Some(soul) = sound.soul.as_deref().and_then(SongKitId::parse) {
            sculptor.select_soul(soul);
        }
        if let Some(timbre) = sound
            .timbre
            .as_deref()
            .and_then(|name| CraftTimbre::ALL.into_iter().find(|t| t.slug() == name))
        {
            sculptor.select(timbre);
        }
        if let Some(key) = &sound.key {
            sculptor.agree_key(key.clone());
        }
        if let Some(tempo) = sound.tempo_bpm {
            sculptor.agree_tempo(tempo);
        }
        let spec = &mut sculptor.spec;
        if let Some(root) = sound.e8_root {
            spec.e8_root = Some(root);
        }
        for (value, update) in [
            (&mut spec.fx_memory, sound.fx_memory),
            (&mut spec.fx_erosion, sound.fx_erosion),
            (&mut spec.fx_mirror, sound.fx_mirror),
            (&mut spec.fx_gravity, sound.fx_gravity),
        ] {
            if let Some(update) = update {
                *value = update;
            }
        }
        for (value, update) in [
            (&mut spec.warmth, sound.warmth),
            (&mut spec.grit, sound.grit),
            (&mut spec.space, sound.space),
        ] {
            if let Some(update) = update {
                *value = update;
            }
        }
        if controls != nada_agent::CockpitAction::default() {
            self.obsidian.sculptor_used = true;
            self.hear_start_change();
        }
    }

    pub(super) fn sound_header(&mut self, ui: &mut Ui) {
        self.sound_story_anchor(ui);
        let spec = &self.obsidian.sculptor.spec;
        let soul = spec.soul.map_or("Vrije klank", |id| soul_patch(id).name);
        let timbre = BASE_SOUNDS
            .iter()
            .find(|base| base.timbre == spec.timbre)
            .unwrap()
            .name;
        let tempo = format!("{:.0} BPM", self.obsidian.sculptor.tempo);
        let key = key_name(&self.obsidian.sculptor.key).to_owned();
        let root = spec.e8_root.map(|root| format!("E8 #{root}"));
        let hud = cockpit_frame(false).show(ui, |ui| {
            paint_brushed_surface(ui, ui.max_rect(), 8., 0.78, true);
            ui.set_width(ui.available_width());
            let scope_width = (ui.available_width() * 0.34).clamp(105., 285.);
            ui.horizontal_top(|ui| {
                let controls = (ui.available_width() - scope_width - 12.).max(110.);
                ui.allocate_ui_with_layout(
                    vec2(controls, 0.),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(controls);
                        ui.set_max_width(controls);
                        ui.spacing_mut().item_spacing = vec2(7., 3.);
                        ui.label(strong("Bouw je eerste klank", 22.));
                        ui.horizontal_wrapped(|ui| {
                            for (value, accent) in [
                                (soul, NEON_BRIGHT),
                                (timbre, BONE),
                                (&tempo, GOLD),
                                (&key, BONE),
                            ]
                            .into_iter()
                            .chain(root.as_deref().map(|value| (value, CYAN)))
                            {
                                theme::frame(FIELD, 5, 1)
                                    .corner_radius(3)
                                    .stroke(Stroke::new(0.8, SOFT_LINE))
                                    .show(ui, |ui| ui.label(strong(value, 11.).color(accent)));
                            }
                        });
                        self.sketch_transport(ui);
                    },
                );
                self.sketch_scope(ui, scope_width);
            });
        });
        let playing = self.audition.is(&AuditionOwner::StartSketch);
        if playing {
            paint_neon_halo(ui.painter(), hud.response.rect, 8., true, false);
        }
    }

    pub(super) fn listen_start_sketch(&mut self, ui: &mut Ui, idle: &str) {
        let playing = self.audition.is(&AuditionOwner::StartSketch);
        let stop = playing || self.obsidian.preview.looping;
        let label = if stop { "Stop" } else { idle };
        let glyph = if stop { Glyph::Stop } else { Glyph::Play };
        let listen = ui
            .add_enabled_ui(stop || self.can_hear_start(), |ui| {
                glyphs::button(ui, glyph, label, stop, 0.)
            })
            .inner;
        self.note_hover(
            &listen,
            label,
            "Speel vier seconden in een lus. Tijdens het luisteren hoor je iedere wijziging.",
            None,
        );
        if listen.clicked() {
            if stop {
                self.release_audition(&AuditionOwner::StartSketch);
                self.obsidian.preview.cancel();
            } else {
                self.obsidian.sculptor_used = true;
                self.obsidian.preview.looping = true;
                self.queue_start_preview(Sketch::Loop, Duration::ZERO);
            }
        }
    }

    fn sketch_transport(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            self.listen_start_sketch(ui, "Luister schets");
            let surprise = ui
                .add_enabled_ui(self.can_hear_start(), |ui| {
                    cockpit_button(ui, "Verras me", false)
                })
                .inner;
            self.note_hover(
                &surprise,
                "Verras me",
                "Hoor een nieuwe combinatie van materiaal, beweging en gevoel.",
                None,
            );
            if surprise.clicked() {
                self.surprise_start();
            }
            let reset = cockpit_button(ui, "Herstel", false);
            self.note_hover(
                &reset,
                "Herstel",
                "Zet de vier klankknoppen terug naar het gekozen uitgangspunt.",
                None,
            );
            if reset.clicked() {
                self.obsidian.sculptor.reset_character();
                self.obsidian.sculptor_used = true;
                self.hear_start_change();
            }
            self.voice_mic_button(
                ui,
                VoiceTarget::StartSeed,
                "Stem-DNA",
                "Stem-DNA",
                "Neem melodie of ritme op. Je stem reist als bron mee met je eerste klank.",
            );
        });
    }

    pub(super) fn surprise_start(&mut self) {
        self.obsidian
            .sculptor
            .surprise(&mut crate::vibes::Rng::new(crate::vibes::fresh_salt()));
        self.obsidian.family = 0;
        self.obsidian.sculptor_used = true;
        if self.can_hear_start() {
            self.obsidian.preview.looping = true;
            self.queue_start_preview(Sketch::Loop, Duration::ZERO);
        }
    }

    fn sketch_scope(&self, ui: &mut Ui, width: f32) {
        let (rect, _) = ui.allocate_exact_size(vec2(width, 76.), Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 5., OBSIDIAN);
        let preview = &self.obsidian.preview;
        let elapsed = self
            .audition
            .is(&AuditionOwner::StartSketch)
            .then(|| self.audition.started())
            .flatten()
            .map(|started| started.elapsed().as_secs_f32());
        let pending = preview.pending.is_some() || (preview.job.is_some() && !preview.superseded);
        let waveform = &preview.waveform;
        let label = if pending {
            "Klank maken…".into()
        } else if elapsed.is_some() {
            match preview.sounding {
                Some(Sketch::Note(pitch)) => format!("Speelt · {}", pad_note(pitch, pitch >= 72)),
                Some(Sketch::Hover(timbre)) => format!(
                    "Speelt · {}",
                    BASE_SOUNDS
                        .iter()
                        .find(|sound| sound.timbre == timbre)
                        .unwrap()
                        .name
                ),
                _ => format!(
                    "Speelt · {}",
                    self.obsidian
                        .sculptor
                        .spec
                        .soul
                        .map_or("Jouw schets", ziel_title)
                ),
            }
        } else {
            "Golfvorm".into()
        };
        p.text(
            rect.left_top() + vec2(7., 4.),
            egui::Align2::LEFT_TOP,
            label,
            egui::FontId::proportional(10.),
            MUTED,
        );
        let graph = egui::Rect::from_min_max(rect.min + vec2(6., 19.), rect.max - vec2(6., 5.));
        let middle = graph.center().y;
        for i in 0..=8 {
            let x = egui::lerp(graph.x_range(), i as f32 / 8.);
            p.vline(x, graph.y_range(), Stroke::new(0.55, SOFT_LINE));
        }
        for i in 0..=4 {
            p.hline(
                graph.x_range(),
                egui::lerp(graph.y_range(), i as f32 / 4.),
                Stroke::new(0.55, SOFT_LINE),
            );
        }
        let playhead = elapsed.map(|t| {
            let len = preview.duration.max(0.01);
            if preview.looping && self.audition.deadline().is_none() {
                (t / len).fract()
            } else {
                (t / len).clamp(0., 1.)
            }
        });
        for i in 0..WAVEFORM_BINS {
            let phase = (i as f32 + 0.5) / WAVEFORM_BINS as f32;
            let x = egui::lerp(graph.x_range(), phase);
            let peak = waveform
                .get(i)
                .copied()
                .map_or_else(|| 0., |peak| (peak * 1.8).min(1.).sqrt());
            let y = (0.5 * graph.height() * peak).max(0.6);
            let accent = if playhead.is_some_and(|head| (phase - head).abs() < 0.042) {
                GOLD
            } else if waveform.is_empty() {
                NEON_SOFT
            } else {
                NEON_BRIGHT
            };
            p.vline(x, (middle - y)..=(middle + y), Stroke::new(2.4, NEON_GLOW));
            p.vline(x, (middle - y)..=(middle + y), Stroke::new(0.85, accent));
        }
        let live = elapsed.is_some();
        paint_neon_halo(ui.painter(), rect, 5., live, false);
        if live {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
    }

    pub(super) fn sound_step(&mut self, ui: &mut Ui) {
        let prior = self.obsidian.sculptor.clone();
        let mut command = None;
        let mut hover = None;
        if ui.available_width() >= 606. {
            ui.columns(2, |columns| {
                self.sound_catalog(&mut columns[0], &mut command, &mut hover);
                self.sound_instrument(&mut columns[1], &mut command);
            });
        } else {
            self.sound_catalog(ui, &mut command, &mut hover);
            ui.add_space(6.);
            self.sound_instrument(ui, &mut command);
        }

        let changed = prior != self.obsidian.sculptor;
        self.obsidian.sculptor_used |= changed;
        if let Some((kind, delay)) = command {
            self.queue_start_preview(kind, delay);
        } else if changed {
            self.queue_start_preview(self.start_change_kind(), SKETCH_SETTLE);
        }
        self.start_preview_tick(ui.ctx(), hover);
    }

    fn sound_catalog(
        &mut self,
        ui: &mut Ui,
        command: &mut Option<(Sketch, Duration)>,
        hover: &mut Option<CraftTimbre>,
    ) {
        cockpit_frame(false).show(ui, |ui| {
            paint_brushed_surface(ui, ui.max_rect(), 8., 0.68, false);
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(6., 5.);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        Keycap::selectable(!self.obsidian.sounds_tab, strong("15 Zielen", 13.))
                            .small()
                            .min_size(vec2(82., 22.)),
                    )
                    .clicked()
                {
                    self.obsidian.sounds_tab = false;
                }
                if ui
                    .add(
                        Keycap::selectable(self.obsidian.sounds_tab, strong("18 Klanken", 13.))
                            .small()
                            .min_size(vec2(82., 22.)),
                    )
                    .clicked()
                {
                    self.obsidian.sounds_tab = true;
                }
                if !self.obsidian.sounds_tab {
                    ui.keycap_toggle(&mut self.obsidian.mixing_souls, "Meng")
                        .on_hover_text(
                            "Kies tot drie Zielen in deze lijst. De eerste voert de hoofdklank.",
                        );
                }
            });
            if self.obsidian.sounds_tab {
                self.base_sound_grid(ui, command, hover);
            } else {
                self.soul_grid(ui, command);
            }
        });
    }

    fn soul_grid(&mut self, ui: &mut Ui, command: &mut Option<(Sketch, Duration)>) {
        let width = (ui.available_width() - 6.) * 0.5;
        egui::Grid::new("start_souls").num_columns(2).min_row_height(20.).spacing(vec2(6., 4.)).show(ui, |ui| {
            for (index, soul) in SongKitId::ALL.into_iter().map(Some).chain([None]).enumerate() {
                let name = soul.map_or("Vrij (geen ziel)", |id| soul_patch(id).name);
                let selected = self.obsidian.sculptor.spec.soul == soul || soul.is_some_and(|id| self.obsidian.sculptor.soul_mix.contains(&id));
                let tile = sculpt_tile(ui, name, selected, width);
                self.note_hover(&tile, name,
                    "Kies het speelgebaar en de klankkleur van deze Ziel. Shift-klik om maximaal drie Zielen te mengen.",
                    None);
                if tile.clicked() {
                    if let Some(id) = soul {
                        let sculptor = &mut self.obsidian.sculptor;
                        if (self.obsidian.mixing_souls || ui.input(|input| input.modifiers.shift)) && sculptor.spec.soul.is_some_and(|primary| primary != id) {
                            if let Some(index) = sculptor.soul_mix.iter().position(|soul| *soul == id) {
                                sculptor.soul_mix.remove(index);
                            } else if sculptor.soul_mix.len() < 2 {
                                sculptor.soul_mix.push(id);
                            }
                        } else {
                            sculptor.select_soul(id);
                        }
                    } else {
                        self.obsidian.sculptor.spec.soul = None;
                        self.obsidian.sculptor.soul_mix.clear();
                    }
                    self.start_pick(command);
                }
                if index % 2 == 1 {
                    ui.end_row();
                }
            }
        });
    }

    fn base_sound_grid(
        &mut self,
        ui: &mut Ui,
        command: &mut Option<(Sketch, Duration)>,
        hover: &mut Option<CraftTimbre>,
    ) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().button_padding.x = 4.;
            ui.spacing_mut().item_spacing = vec2(4., 4.);
            ui.spacing_mut().interact_size.y = 20.;
            for (index, label) in FAMILIES.into_iter().enumerate() {
                if self
                    .sculpt_pill(
                        ui,
                        label,
                        self.obsidian.family == index,
                        "Kies een familie om verwante klanken naast elkaar te beluisteren.",
                    )
                    .clicked()
                {
                    self.obsidian.family = index;
                }
            }
        });
        let family = self.obsidian.family;
        let width = (ui.available_width() - 6.) * 0.5;
        egui::Grid::new("start_base_sounds")
            .num_columns(2)
            .min_row_height(20.)
            .spacing(vec2(6., 4.))
            .show(ui, |ui| {
                for (index, base) in BASE_SOUNDS
                    .iter()
                    .filter(|base| family == 0 || family == base.family)
                    .enumerate()
                {
                    let selected = self.obsidian.sculptor.spec.timbre == base.timbre;
                    let tile = sculpt_tile(ui, base.name, selected, width);
                    self.note_hover(
                        &tile,
                        base.name,
                        base.help,
                        Some("Wijs aan om even te luisteren. Klik om deze klank te kiezen."),
                    );
                    if tile.hovered() && !selected {
                        *hover = Some(base.timbre);
                    }
                    if tile.clicked() {
                        self.obsidian.sculptor.select(base.timbre);
                        self.start_pick(command);
                    }
                    if index % 2 == 1 {
                        ui.end_row();
                    }
                }
            });
    }

    fn start_pick(&mut self, command: &mut Option<(Sketch, Duration)>) {
        self.obsidian.sculptor_used = true;
        let kind = self.start_change_kind();
        *command = Some((
            kind,
            if kind == Sketch::Loop {
                SKETCH_SETTLE
            } else {
                Duration::ZERO
            },
        ));
    }

    fn sound_instrument(&mut self, ui: &mut Ui, command: &mut Option<(Sketch, Duration)>) {
        cockpit_frame(false).show(ui, |ui| {
            paint_brushed_surface(ui, ui.max_rect(), 8., 0.68, false);
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(6., 6.);
            self.tone_pads(ui, command);
            ui.add_space(2.);
            ui.horizontal_wrapped(|ui| {
                for (index, label, help) in [
                    (
                        0,
                        "Morph & Knoppen",
                        "Sleep door warmte en ruwheid, of draai aan de vier klankknoppen.",
                    ),
                    (
                        1,
                        "E8 Sterrenkaart",
                        "Kies een van de 240 E8-wortels en luister naar de resonantie.",
                    ),
                    (
                        2,
                        "Beweging & FX",
                        "Vorm het ritme, de toonsoort, de laag en de vier effecten.",
                    ),
                ] {
                    if self
                        .sculpt_pill(ui, label, self.obsidian.sculpt_tab == index, help)
                        .clicked()
                    {
                        self.obsidian.sculpt_tab = index;
                    }
                }
            });
            let mut spec = self.obsidian.sculptor.spec.clone();
            match self.obsidian.sculpt_tab {
                0 => self.morph_controls(ui, &mut spec),
                1 => self.start_constellation(ui, &mut spec),
                _ => self.motion_controls(ui, &mut spec),
            }
            self.obsidian.sculptor.spec = spec;
        });
    }

    fn tone_pads(&mut self, ui: &mut Ui, command: &mut Option<(Sketch, Duration)>) {
        let keys = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
        ];
        let enabled = self.can_hear_start();
        let keyboard = enabled && self.editor_keys(ui.ctx());
        let pitches = crafted_tone_pads(&self.obsidian.sculptor.key);
        let gap = ui.spacing().item_spacing.x;
        let size = vec2((ui.available_width() - gap * 5.) / 6., 28.);
        ui.horizontal(|ui| {
            ui.spacing_mut().button_padding.x = 4.;
            for (index, (key, pitch)) in keys.into_iter().zip(pitches).enumerate() {
                let (held, hit) = ui.input(|i| {
                    if !keyboard || !i.focused || i.modifiers.any() {
                        return (false, false);
                    }
                    let hit = i.events.iter().any(|event| matches!(event,
                        egui::Event::Key { key: pressed_key, pressed: true, repeat: false, .. } if *pressed_key == key
                    ));
                    (i.key_down(key), hit)
                });
                let note = pad_note(pitch, index == 5);
                let playing = self.audition.is(&AuditionOwner::StartSketch)
                    && self.obsidian.preview.sounding == Some(Sketch::Note(pitch));
                let pad = ui.add_enabled(enabled, Keycap::new(strong(&note, 13.).color(GOLD))
                    .small().min_size(size).selected(held || playing).led(GOLD).keyboard(held, hit));
                ui.painter().text(
                    pad.rect.right_top() + vec2(-4., 3.),
                    egui::Align2::RIGHT_TOP,
                    (index + 1).to_string(),
                    egui::FontId::proportional(9.),
                    MUTED,
                );
                self.note_hover(&pad, &note, "Speel een toon met je huidige klank en effecten.", Some(&format!("Toets {}", index + 1)));
                if pad.clicked() || hit {
                    self.obsidian.sculptor_used = true;
                    *command = Some((Sketch::Note(pitch), Duration::ZERO));
                }
            }
        });
    }

    pub(super) fn sound_actions(&mut self, ui: &mut Ui) {
        ui.add_space(5.);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 12.;
            let next = action(ui, "Verder naar werkplek →", true);
            self.note_hover(&next, "Verder naar werkplek",
                "Neem je klank mee naar Guide, Kweek of Studio. Daar hoor je de partij zoals je die hier hebt gevormd.", None);
            if next.clicked() {
                self.obsidian.sculptor_used = true;
                self.go_to_start_step(StartStep::Workspace);
            }
            if ui.link(small("Vraag akkoorden of tips aan Agent Nada →").color(NEON_BRIGHT)).clicked() {
                self.open_agent_nada();
            }
        });
    }

    fn sculpt_pill(
        &mut self,
        ui: &mut Ui,
        label: &str,
        active: bool,
        help: &str,
    ) -> egui::Response {
        let response = ui.add(
            Keycap::selectable(active, strong(label, 11.5))
                .small()
                .min_size(vec2(0., 20.)),
        );
        self.note_hover(&response, label, help, None);
        response
    }

    fn sculpt_choices<T: Copy + PartialEq>(
        &mut self,
        ui: &mut Ui,
        selected: T,
        options: &[(T, &str, &str)],
    ) -> T {
        let mut chosen = selected;
        ui.horizontal_wrapped(|ui| {
            for &(value, label, help) in options {
                if self
                    .sculpt_pill(ui, label, selected == value, help)
                    .clicked()
                {
                    chosen = value;
                }
            }
        });
        chosen
    }

    fn morph_controls(&mut self, ui: &mut Ui, spec: &mut SoundCraftSpec) {
        self.morph_pad(ui, &mut spec.warmth, &mut spec.grit);
        let defaults = self.obsidian.sculptor.starting_character();
        ui.columns(4, |cols| {
            for ((col, (name, value, help)), default) in cols
                .iter_mut()
                .zip([
                    (
                        "Warmte",
                        &mut spec.warmth,
                        "Draai omhoog voor een rondere toon.",
                    ),
                    (
                        "Ruwheid",
                        &mut spec.grit,
                        "Voeg rafel, adem of aanslag toe.",
                    ),
                    (
                        "Hout & contact",
                        &mut spec.bridge_contact,
                        "Laat hout meetrillen bij aanslag en loslaten.",
                    ),
                    (
                        "Ruimte",
                        &mut spec.space,
                        "Verplaats de klank en verleng zijn galmstaart.",
                    ),
                ])
                .zip(defaults)
            {
                self.sculpt_knob(col, name, value, default, help);
            }
        });
    }

    fn morph_pad(&mut self, ui: &mut Ui, warmth: &mut f64, grit: &mut f64) {
        let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 108.));
        let response = ui
            .interact(
                rect,
                egui::Id::unique("start_morph_pad"),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(egui::CursorIcon::Crosshair);
        let graph = egui::Rect::from_min_max(rect.min + vec2(12., 18.), rect.max - vec2(12., 19.));
        if (response.clicked() || response.dragged())
            && let Some(point) = response.interact_pointer_pos()
        {
            *warmth = f64::from(((point.x - graph.left()) / graph.width()).clamp(0., 1.));
            *grit = f64::from(((graph.bottom() - point.y) / graph.height()).clamp(0., 1.));
        }
        let pos = pos2(
            egui::lerp(graph.x_range(), *warmth as f32),
            egui::lerp(graph.y_range(), 1. - *grit as f32),
        );
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 6., OBSIDIAN);
        for i in 0..=8 {
            p.vline(
                egui::lerp(graph.x_range(), i as f32 / 8.),
                graph.y_range(),
                Stroke::new(0.65, SOFT_LINE),
            );
        }
        for i in 0..=4 {
            p.hline(
                graph.x_range(),
                egui::lerp(graph.y_range(), i as f32 / 4.),
                Stroke::new(0.65, SOFT_LINE),
            );
        }
        for r in [13., 24., 34.] {
            p.circle_stroke(pos, r, Stroke::new(0.7, NEON_GLOW));
        }
        p.hline(graph.x_range(), pos.y, Stroke::new(1., NEON_SOFT));
        p.vline(pos.x, graph.y_range(), Stroke::new(1., NEON_SOFT));
        let live = response.dragged() || self.audition.is(&AuditionOwner::StartSketch);
        let glow = ui
            .ctx()
            .animate_bool_with_time(response.id.with("morph"), live, 0.16);
        if glow > 0. {
            let pulse = ui.input(|i| (i.time * 1.9).fract() as f32);
            p.circle_stroke(
                pos,
                9. + 19. * pulse,
                Stroke::new(1.2, NEON_BRIGHT.gamma_multiply(glow * (1. - pulse) * 0.62)),
            );
            if live {
                ui.ctx().request_repaint_after(Duration::from_millis(16));
            }
        }
        p.circle_filled(pos, 10., NEON_GLOW);
        p.circle_stroke(pos, 6.5, Stroke::new(1.3, NEON_BRIGHT));
        p.circle_filled(pos, 2.8, GOLD);
        let font = egui::FontId::proportional(10.5);
        p.text(
            rect.min + vec2(7., 3.),
            egui::Align2::LEFT_TOP,
            format!("Ruwheid ↑  {:.0}%", *grit * 100.),
            font.clone(),
            NEON_BRIGHT,
        );
        p.text(
            rect.max - vec2(7., 3.),
            egui::Align2::RIGHT_BOTTOM,
            format!("Warmte →  {:.0}%", *warmth * 100.),
            font,
            NEON_BRIGHT,
        );
        paint_neon_halo(
            ui.painter(),
            rect,
            6.,
            response.dragged(),
            response.hovered(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Slider, ui.is_enabled(), "Warmte en ruwheid")
        });
        self.note_hover(
            &response,
            "Warmte en ruwheid",
            "Sleep naar rechts voor meer warmte en omhoog voor meer ruwheid.",
            None,
        );
    }

    fn start_constellation(&mut self, ui: &mut Ui, spec: &mut SoundCraftSpec) {
        ui.horizontal_top(|ui| {
            if let Some(Choice::Root(root)) = self.constellation(
                ui,
                egui::Id::unique("start_e8_constellation"),
                spec.e8_root.and_then(RootId::new),
                205.,
                false,
            ) {
                spec.e8_root = Some(root.get());
            }
            ui.vertical(|ui| {
                ui.label(
                    strong(
                        spec.e8_root
                            .map_or_else(|| "E8 staat uit".into(), |r| format!("E8 #{r}")),
                        13.,
                    )
                    .color(NEON_BRIGHT),
                );
                if cockpit_led_button(ui, "E8 uit", spec.e8_root.is_none(), NEON_BRIGHT).clicked() {
                    spec.e8_root = None;
                }
                ui.label(small("Klik op een ster om haar resonantie te horen."));
            });
        });
    }

    fn motion_controls(&mut self, ui: &mut Ui, spec: &mut SoundCraftSpec) {
        ui.columns(2, |columns| {
            let [motion, color] = columns else {
                unreachable!()
            };
            for ui in [&mut *motion, &mut *color] {
                ui.spacing_mut().button_padding = vec2(5., 2.);
                ui.spacing_mut().item_spacing = vec2(4., 3.);
                ui.spacing_mut().interact_size.y = 18.;
                ui.spacing_mut().slider_width = (ui.available_width() - 125.).clamp(35., 68.);
            }
            let defaults = SoundCraftSpec::default();
            motion.label(label("Beweging"));
            spec.rhythm = self.sculpt_choices(motion, spec.rhythm, &MOTIONS);
            let default_tempo = self
                .obsidian
                .sculptor
                .spec
                .soul
                .map_or(92., |id| profile(id).tempo_bpm);
            let tempo = theme::cockpit_fader(
                motion,
                "Tempo",
                &mut self.obsidian.sculptor.tempo,
                20. ..=300.,
                default_tempo,
                "BPM",
            );
            if tempo.changed() {
                self.obsidian.sculptor.agreed_tempo = true;
            }
            self.note_hover(
                &tempo,
                "Tempo",
                "Schuif naar rechts om dichter op elkaar te spelen.",
                None,
            );
            self.sculpt_percent(
                motion,
                "Dichtheid",
                &mut spec.density,
                defaults.density,
                "Meer tussennoten en slagen.",
            );
            self.sculpt_percent(
                motion,
                "Loslaten",
                &mut spec.feel_release,
                defaults.feel_release,
                "Laat de toon langer doorklinken.",
            );
            motion.horizontal(|motion| {
                let caption = motion.label(label("Toonsoort"));
                let combo = egui::ComboBox::from_id_salt("start_craft_key")
                    .selected_text(key_name(&self.obsidian.sculptor.key))
                    .width(85.)
                    .show_ui(motion, |ui| {
                        for (key, label) in KEYS {
                            if ui
                                .select_keycap(self.obsidian.sculptor.key == key, label)
                                .clicked()
                            {
                                self.obsidian.sculptor.agree_key(key.into());
                                ui.close();
                            }
                        }
                    });
                self.note_hover(
                    &combo.response.labelled_by(caption.id),
                    "Toonsoort",
                    "Verander de grondtoon en toonladder van je schets en pads.",
                    None,
                );
            });
            self.sculpt_percent(
                motion,
                "Spanning",
                &mut spec.tension,
                defaults.tension,
                "Hoor meer akkoordtonen tegelijk.",
            );
            color.label(label("Gevoel"));
            let feeling = self.sculpt_choices(color, self.obsidian.sculptor.feeling, &FEELINGS);
            if feeling != self.obsidian.sculptor.feeling {
                self.obsidian.sculptor.feel(feeling);
                spec.melody = self.obsidian.sculptor.spec.melody;
                spec.harmony = self.obsidian.sculptor.spec.harmony;
            }
            color.label(label("Organische laag"));
            spec.organic_layer = self.sculpt_choices(color, spec.organic_layer, &LAYERS);
            self.sculpt_percent(
                color,
                "Mutatie",
                &mut spec.mutation,
                defaults.mutation,
                "Meer beweging in de klank en zijn organische laag.",
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().button_padding.x = 5.;
            ui.label(label("Levende effecten"));
            for (on, title, help) in [
                (
                    &mut spec.fx_memory,
                    "Memory",
                    "Laat een vervagende herinnering aan de vorige tonen meeklinken.",
                ),
                (
                    &mut spec.fx_erosion,
                    "Erosion",
                    "Laat roest en slijtage in de klank kruipen.",
                ),
                (
                    &mut spec.fx_mirror,
                    "Mirror",
                    "Vouw de klank terug op zichzelf.",
                ),
                (
                    &mut spec.fx_gravity,
                    "Gravity",
                    "Laat de klank rond een laag zwaartepunt bewegen.",
                ),
            ] {
                let toggle = ui.add(
                    Keycap::selectable(*on, strong(title, 11.5))
                        .led(NEON_BRIGHT)
                        .small()
                        .min_size(vec2(0., 20.)),
                );
                self.note_hover(&toggle, title, help, None);
                if toggle.clicked() {
                    *on = !*on;
                }
            }
        });
    }

    fn sculpt_knob(&mut self, ui: &mut Ui, label: &str, value: &mut f64, default: f64, help: &str) {
        let width = ui.available_width();
        ui.allocate_ui_with_layout(
            vec2(width, 64.),
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                let title = ui.label(small(label));
                let (dial, _) = ui.allocate_exact_size(vec2(44., 40.), Sense::hover());
                let response = ui
                    .interact(
                        dial,
                        egui::Id::unique(("start_knob", label)),
                        Sense::click_and_drag(),
                    )
                    .on_hover_cursor(egui::CursorIcon::ResizeVertical)
                    .labelled_by(title.id);
                if response.clicked() || response.drag_started() {
                    response.request_focus();
                }
                if response.double_clicked() {
                    *value = default;
                } else if response.dragged() {
                    let delta = response.drag_delta();
                    let range = ui.input(|i| if i.modifiers.shift { 1300. } else { 130. });
                    *value = (*value + f64::from(delta.x - delta.y) / range).clamp(0., 1.);
                }
                if response.has_focus() {
                    let delta = ui.input(|i| {
                        i.num_presses(Key::ArrowUp) as f64 + i.num_presses(Key::ArrowRight) as f64
                            - i.num_presses(Key::ArrowDown) as f64
                            - i.num_presses(Key::ArrowLeft) as f64
                    });
                    let step = ui.input(|i| if i.modifiers.shift { 0.001 } else { 0.01 });
                    *value = (*value + step * delta).clamp(0., 1.);
                }
                let mut percent = *value * 100.;
                let number = ui
                    .add(
                        egui::DragValue::new(&mut percent)
                            .range(0. ..=100.)
                            .suffix("%")
                            .max_decimals(0),
                    )
                    .labelled_by(title.id);
                if number.changed() {
                    *value = percent / 100.;
                }
                response.widget_info(|| {
                    egui::WidgetInfo::slider(ui.is_enabled(), *value * 100., label)
                });
                paint_rotary(ui, &response, dial.center(), 16., *value as f32);
                for control in [&title, &response, &number] {
                    self.note_hover(
                        control,
                        label,
                        help,
                        Some("Shift stelt fijner af. Dubbelklik voor de beginwaarde."),
                    );
                }
            },
        );
    }

    fn sculpt_percent(
        &mut self,
        ui: &mut Ui,
        label: &str,
        value: &mut f64,
        default: f64,
        help: &str,
    ) {
        let response = theme::cockpit_fader(ui, label, value, 0. ..=1., default, "%");
        self.note_hover(
            &response,
            label,
            help,
            Some("Shift stelt fijner af. Dubbelklik voor de beginwaarde."),
        );
    }

    fn can_hear_start(&self) -> bool {
        self.on_start() && !self.voice_mic.busy()
    }

    fn start_change_kind(&self) -> Sketch {
        if self.obsidian.preview.looping {
            Sketch::Loop
        } else {
            Sketch::Choice
        }
    }

    pub(super) fn hear_start_change(&mut self) {
        self.queue_start_preview(self.start_change_kind(), Duration::ZERO);
    }

    fn queue_start_preview(&mut self, kind: Sketch, delay: Duration) {
        if self.can_hear_start() {
            self.claim_audition(AuditionOwner::StartSketch);
            let preview = &mut self.obsidian.preview;
            if kind == Sketch::Loop {
                preview.loop_frames = None;
            }
            preview.peek_active = matches!(kind, Sketch::Hover(_));
            preview.pending = Some((kind, Instant::now() + delay));
            preview.superseded = true;
        }
    }

    fn update_start_hover(&mut self, ctx: &Context, hovered: Option<CraftTimbre>, now: Instant) {
        let owner = AuditionOwner::StartSketch;
        let preview = &mut self.obsidian.preview;
        if preview.hover.map(|(timbre, _)| timbre) != hovered {
            if preview.peek_active {
                if let Some(frames) = preview.loop_frames.clone() {
                    preview.peek_active = false;
                    preview.superseded = true;
                    preview.pending = None;
                    if self.audition.deadline().is_some() {
                        preview.set_waveform(&frames);
                        self.audition_loop(owner.clone(), frames);
                    }
                } else {
                    self.release_audition(&owner);
                }
            }
            self.obsidian.preview.hover = hovered.map(|timbre| (timbre, now));
            self.obsidian.preview.peeked = false;
        }
        let preview = &self.obsidian.preview;
        let quiet = self.audition.owner().is_none();
        let steady_loop = preview.loop_frames.is_some()
            && self.audition.is(&owner)
            && self.audition.deadline().is_none();
        if (quiet || steady_loop)
            && !preview.peeked
            && preview.pending.is_none()
            && (preview.job.is_none() || preview.superseded)
            && let Some((timbre, since)) = preview.hover
        {
            let due = since + HOVER_DWELL;
            if now < due {
                ctx.request_repaint_after(due - now);
            } else {
                self.queue_start_preview(Sketch::Hover(timbre), Duration::ZERO);
                self.obsidian.preview.peeked = true;
            }
        }
    }

    pub(super) fn start_preview_tick(&mut self, ctx: &Context, hovered: Option<CraftTimbre>) {
        if !self.can_hear_start() {
            return;
        }
        let now = Instant::now();
        self.update_start_hover(ctx, hovered, now);
        let preview = &self.obsidian.preview;
        if self.audition.owner().is_none()
            && (preview.pending.is_some() || (preview.job.is_some() && !preview.superseded))
        {
            self.claim_audition(AuditionOwner::StartSketch);
        }
        let preview = &mut self.obsidian.preview;
        if let Some((kind, receiver)) = &preview.job
            && let result @ (Ok(_) | Err(TryRecvError::Disconnected)) = receiver.try_recv()
        {
            let kind = *kind;
            preview.job = None;
            if !preview.superseded && self.audition.is(&AuditionOwner::StartSketch) {
                match result {
                    Ok(Ok(frames)) => {
                        self.obsidian.preview.sounding = Some(kind);
                        self.obsidian.preview.set_waveform(&frames);
                        if kind == Sketch::Loop {
                            self.obsidian.preview.loop_frames = Some(frames.clone());
                            self.audition_loop(AuditionOwner::StartSketch, frames);
                        } else {
                            self.audition_oneshot(AuditionOwner::StartSketch, frames);
                        }
                    }
                    Ok(Err(error)) => {
                        self.release_audition(&AuditionOwner::StartSketch);
                        self.notice(format!("Schets afspelen lukt niet. {error}"));
                    }
                    Err(_) => {
                        self.release_audition(&AuditionOwner::StartSketch);
                        self.notice("Schets afspelen lukt niet. Probeer opnieuw.");
                    }
                }
            }
            ctx.request_repaint();
        }

        let preview = &self.obsidian.preview;
        if preview.looping && self.audition.owner().is_none() {
            if let Some(frames) = preview.loop_frames.clone() {
                self.obsidian.preview.set_waveform(&frames);
                self.audition_loop(AuditionOwner::StartSketch, frames);
            } else {
                self.queue_start_preview(Sketch::Loop, Duration::ZERO);
            }
        }
        if let Some((kind, due)) = self.obsidian.preview.pending {
            if now < due {
                ctx.request_repaint_after(due - now);
            } else if self.obsidian.preview.job.is_none() {
                let mut sculptor = self.obsidian.sculptor.clone();
                if let Sketch::Hover(timbre) = kind {
                    sculptor.select(timbre);
                }
                let note = if let Sketch::Note(pitch) = kind {
                    Some(pitch)
                } else {
                    None
                };
                let draft = self.obsidian.build_project(&sculptor, true, note);
                let assets = self
                    .obsidian
                    .voice_seed
                    .as_ref()
                    .map(|seed| seed.assets.clone());
                let preview = &mut self.obsidian.preview;
                preview.job = Some((kind, audition_render(ctx, assets, draft, note.is_some())));
                preview.pending = None;
                preview.superseded = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_ui::{TestUi, text_rect};

    fn click(ui: &mut TestUi, label: &str) {
        let frame = ui.draw(vec![]);
        ui.click(text_rect(&frame, label).center());
    }

    fn assert_visible(frame: &egui::FullOutput, label: &str) {
        fn visible(shape: &egui::Shape, clip: egui::Rect, label: &str) -> bool {
            match shape {
                egui::Shape::Text(text) => {
                    text.galley.text() == label && clip.contains_rect(text.visual_bounding_rect())
                }
                egui::Shape::Vec(shapes) => shapes.iter().any(|shape| visible(shape, clip, label)),
                _ => false,
            }
        }
        assert!(
            frame
                .shapes
                .iter()
                .any(|shape| visible(&shape.shape, shape.clip_rect, label)),
            "{label} must be fully visible with the drawer and Info on"
        );
    }

    #[test]
    fn both_bays_fit_at_1280_with_the_agent_and_info_view_open() {
        let mut ui = TestUi::new();
        ui.size = vec2(1280., 760.);
        ui.studio.info_view = true;
        ui.studio.agent_nada.open = true;
        click(&mut ui, "2. Eerste klank");
        let frame = ui.draw(vec![]);
        let position = crate::test_ui::text_rect(&frame, "D↑").center().x;
        for soul in SongKitId::ALL {
            assert_visible(&frame, soul_patch(soul).name);
        }
        for label in [
            "Vrij (geen ziel)",
            "Warmte",
            "Ruwheid",
            "Hout & contact",
            "Ruimte",
            "D↑",
            "Verder naar werkplek →",
        ] {
            assert_visible(&frame, label);
        }
        click(&mut ui, "18 Klanken");
        let frame = ui.draw(vec![]);
        for base in &BASE_SOUNDS {
            assert_visible(&frame, base.name);
        }
        click(&mut ui, "Beweging & FX");
        let frame = ui.draw(vec![]);
        assert_eq!(crate::test_ui::text_rect(&frame, "D↑").center().x, position);
        for label in [
            "Toonsoort",
            "Spanning",
            "Mutatie",
            "Memory",
            "Erosion",
            "Mirror",
            "Gravity",
        ] {
            assert_visible(&frame, label);
        }
        click(&mut ui, "E8 Sterrenkaart");
        let frame = ui.draw(vec![]);
        assert_eq!(crate::test_ui::text_rect(&frame, "D↑").center().x, position);
        let id = egui::Id::unique("start_e8_constellation");
        let map = ui
            .ctx
            .read_response(egui::Id::unique((id, "stars")))
            .unwrap();
        assert!(map.interact_rect.contains_rect(map.rect));
    }

    #[test]
    fn soul_survives_an_engine_change_and_the_star_map_controls_its_resonance() {
        let mut ui = TestUi::new();
        ui.size = vec2(1280., 760.);
        ui.studio.apply_start_sound(&nada_agent::CockpitAction {
            soul: Some("cannons_hurricane".into()),
            key: Some("D minor".into()),
            tempo_bpm: Some(104.),
            ..Default::default()
        });
        click(&mut ui, "2. Eerste klank");
        let spec = &ui.studio.obsidian.sculptor.spec;
        assert_eq!(spec.soul, Some(SongKitId::CannonsHurricane));
        assert_eq!(spec.e8_root, Some(15));
        assert_eq!(ui.studio.obsidian.sculptor.tempo, 104.);
        assert_eq!(ui.studio.obsidian.sculptor.key, "D minor");
        click(&mut ui, "Hendrix · Little Wing");
        click(&mut ui, "Cannons · Hurricane");
        assert_eq!(ui.studio.obsidian.sculptor.tempo, 104.);
        assert_eq!(ui.studio.obsidian.sculptor.key, "D minor");

        click(&mut ui, "18 Klanken");
        click(&mut ui, "Hout en snaren dichtbij");
        let spec = &ui.studio.obsidian.sculptor.spec;
        assert_eq!(spec.timbre, CraftTimbre::WoodStrings);
        assert_eq!(spec.soul, Some(SongKitId::CannonsHurricane));
        assert!(spec.fx_memory);

        click(&mut ui, "E8 Sterrenkaart");
        let id = egui::Id::unique("start_e8_constellation");
        let map = ui
            .ctx
            .read_response(egui::Id::unique((id, "stars")))
            .unwrap();
        let root = RootId::new(128).unwrap();
        let [x, y] = nada_core::e8_ontology::coxeter_xy(root);
        ui.click(map.rect.center() + vec2(x, -y) * (map.rect.width() * 0.47));
        assert_eq!(ui.studio.obsidian.sculptor.spec.e8_root, Some(128));
        click(&mut ui, "E8 uit");
        assert_eq!(ui.studio.obsidian.sculptor.spec.e8_root, None);
        assert_eq!(
            ui.studio.obsidian.sculptor.spec.soul,
            Some(SongKitId::CannonsHurricane)
        );
    }
    #[test]
    fn keyboard_pad_fills_the_scope_with_actual_stereo_peaks() {
        let mut ui = TestUi::new();
        ui.size = vec2(1280., 760.);
        click(&mut ui, "2. Eerste klank");
        ui.draw(vec![egui::Event::Key {
            key: Key::Num6,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        assert!(ui.studio.audition.is(&AuditionOwner::StartSketch));
        let deadline = Instant::now() + Duration::from_secs(8);
        let frames = loop {
            ui.draw(vec![]);
            if let Some(frames) = ui.audio.try_iter().find_map(|command| match command {
                AudioCommand::Audition(Some(frames)) => Some(frames),
                _ => None,
            }) {
                break frames;
            }
            assert!(
                Instant::now() < deadline,
                "keyboard pad did not produce audio"
            );
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(frames.len(), (nada_core::SAMPLE_RATE * 5 / 4) as usize);
        let waveform = &ui.studio.obsidian.preview.waveform;
        assert_eq!(waveform.len(), 96);
        assert!(waveform.iter().all(|peak| peak.is_finite()));
        assert_eq!(
            waveform.iter().copied().fold(0., f32::max),
            frames
                .iter()
                .flatten()
                .map(|peak| peak.abs())
                .fold(0., f32::max),
        );
        assert!(waveform.iter().any(|&peak| peak > 0.01));
    }
}
