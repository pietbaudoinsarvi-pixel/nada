use super::*;
use crate::creative_preview::{SketchJob, audition_render};
use nada_core::rigs::{CraftHarmony, CraftMelody, CraftRhythm, CraftTimbre, OrganicLayer};
use nada_core::songkits::{SongKitId, profile, songkit_essence};
use std::sync::mpsc::TryRecvError;

pub(super) const FELT_STATES: [(AscentLevel, &str, &str); 4] = [
    (
        AscentLevel::VasteGrond,
        "Stil en geaard",
        "Diepe grondtoon, alle tijd",
    ),
    (
        AscentLevel::VrijeStroming,
        "Zacht ontwaken",
        "Rustige adem, langzaam open",
    ),
    (
        AscentLevel::WarmHart,
        "Warme beweging",
        "Lichte pols, warme hartslag",
    ),
    (
        AscentLevel::HelderZicht,
        "Heldere focus",
        "Luchtig, ruim en helder",
    ),
];

pub(crate) fn seed_felt_state(project: &mut Project, state: Option<AscentLevel>) {
    if let Some(level) = state {
        if project.key.is_empty() {
            project.key = "D minor".into();
        }
        set_project_ascent(project, level);
        project.tuning = Some(TuningSystem::Shruti22.slug().into());
    }
}

pub(crate) struct BaseSound {
    pub timbre: CraftTimbre,
    pub name: &'static str,
    pub help: &'static str,
    character: [f64; 4],
}

impl BaseSound {
    const fn new(
        timbre: CraftTimbre,
        name: &'static str,
        help: &'static str,
        character: [f64; 4],
    ) -> Self {
        Self {
            timbre,
            name,
            help,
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
            [0.72, 0.12, 0.49, 0.26],
        ),
        BaseSound::new(
            WarmTubeGuitar,
            "Warme buizengitaar",
            "Kies een ronde gitaarklank en hoor zachte buizenvervorming op de hardere aanslagen.",
            [0.80, 0.26, 0.28, 0.38],
        ),
        BaseSound::new(
            DrivenStrings,
            "Rauwe snaar & drive",
            "Kies een felle snaar en hoor de versterker aan de rand van de toon schuren.",
            [0.48, 0.74, 0.24, 0.32],
        ),
        BaseSound::new(
            ShamisenPluck,
            "Shamisen · droge tik",
            "Kies een korte pluk en hoor de snaar ratelen tegen de houten brug.",
            [0.46, 0.28, 0.68, 0.18],
        ),
        BaseSound::new(
            WarmBass,
            "Diepe warme bas",
            "Kies een lager octaaf en hoor een ronde bas uit het hout opkomen.",
            [0.85, 0.12, 0.43, 0.20],
        ),
        BaseSound::new(
            BambooAir,
            "Bamboe met hoorbare adem",
            "Kies bamboe en hoor lucht langs de rand van elke toon.",
            [0.57, 0.34, 0.12, 0.45],
        ),
        BaseSound::new(
            OrganicVoice,
            "Fluisterende stem & nevel",
            "Kies een fluisterende klinker en hoor hoe die zacht om de toon beweegt.",
            [0.61, 0.29, 0.15, 0.68],
        ),
        BaseSound::new(
            ThroatChoir,
            "Keelzang & bronzen koor",
            "Kies een langzaam verschuivend koor en hoor bronzen boventonen boven de keelstem.",
            [0.69, 0.34, 0.18, 0.57],
        ),
        BaseSound::new(
            VaporBrass,
            "Zachte blazers in mist",
            "Kies een zachte blazersaanzet en hoor de heldere toon zacht uit de mist komen.",
            [0.76, 0.19, 0.10, 0.66],
        ),
        BaseSound::new(
            GlassBell,
            "Glas dat zacht oplicht",
            "Kies glas en hoor de heldere tik zacht en breed uitklinken.",
            [0.38, 0.16, 0.34, 0.57],
        ),
        BaseSound::new(
            FeltPiano,
            "Melancholische viltpiano",
            "Kies vilt en hoor een zachte hamertik met een gedempte uitklank.",
            [0.67, 0.10, 0.59, 0.44],
        ),
        BaseSound::new(
            ElectricBow,
            "Elektrische strijkboog",
            "Kies een gestreken toon en hoor het glas en de elektrische snaar samen zwellen.",
            [0.49, 0.40, 0.18, 0.55],
        ),
        BaseSound::new(
            AnalogBody,
            "Analoge warmte & zaagtand",
            "Kies een zaagtand en hoor de licht ontstemde golven om een lage toon bewegen.",
            [0.73, 0.33, 0.16, 0.36],
        ),
        BaseSound::new(
            SubOrgan,
            "Diep sub-orgel",
            "Kies een vaste lage luchtkolom en hoor de toon breed blijven hangen.",
            [0.82, 0.15, 0.13, 0.77],
        ),
        BaseSound::new(
            KalaTabla,
            "Tabla & kleipot",
            "Kies een tabla en hoor korte velklappen en ronde lage slagen om elkaar heen lopen.",
            [0.67, 0.31, 0.49, 0.29],
        ),
        BaseSound::new(
            KalaBronze,
            "Bronzen bellen & hout",
            "Kies brons en hoor metalen slagen in een houten ritme door elkaar weven.",
            [0.54, 0.27, 0.62, 0.48],
        ),
        BaseSound::new(
            KalaWaterIce,
            "IJskristal & waterdruppels",
            "Kies ijs en hoor korte kristallen stuiteren als druppels.",
            [0.24, 0.25, 0.21, 0.62],
        ),
        BaseSound::new(
            AlienShesha,
            "Klank uit een ander heelal",
            "Kies een onrustige mengvorm en hoor strijkglas, membraan en belkleur in elkaar schuiven.",
            [0.41, 0.52, 0.23, 0.76],
        ),
    ]
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Feeling {
    Hope,
    Memory,
    Question,
    Hypnosis,
    Bittersweet,
    Glide,
}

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
        KingCrimsonDiscipline => (
            "King Crimson · Discipline",
            WarmTubeGuitar,
            [0.59, 0.32, 0.47],
            MathAsymmetric332,
            Hypnosis,
            Wood,
            [false, false, true, true],
        ),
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

pub(super) struct Sculptor {
    pub(super) spec: SoundCraftSpec,
    pub(super) tempo: f64,
    pub(super) key: String,
    pub(super) agreed_key: bool,
    pub(super) agreed_tempo: bool,
}

impl Default for Sculptor {
    fn default() -> Self {
        let mut sculptor = Self {
            spec: SoundCraftSpec::default(),
            tempo: 92.,
            key: KEYS[0].0.into(),
            agreed_key: false,
            agreed_tempo: false,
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

    fn feel(&mut self, feeling: Feeling) {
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

#[derive(Default)]
pub(super) struct StartPreview {
    pending: bool,
    job: Option<SketchJob>,
}

impl StartPreview {
    pub(super) fn cancel(&mut self) {
        *self = Self::default();
    }
}

impl Studio {
    pub(super) fn surprise_start(&mut self, level: AscentLevel) {
        let sculptor = &mut self.obsidian.sculptor;
        let (timbre, rhythm, feeling) = match level {
            AscentLevel::VasteGrond => (
                CraftTimbre::WarmBass,
                CraftRhythm::OshoStillnessPauses,
                Feeling::Hypnosis,
            ),
            AscentLevel::VrijeStroming => (
                CraftTimbre::BambooAir,
                CraftRhythm::BreathingPulse,
                Feeling::Glide,
            ),
            AscentLevel::WarmHart => (
                CraftTimbre::FeltPiano,
                CraftRhythm::LooseHumanSwing,
                Feeling::Memory,
            ),
            _ => (
                CraftTimbre::OrganicVoice,
                CraftRhythm::BreathingPulse,
                Feeling::Hope,
            ),
        };
        sculptor.spec.soul = None;
        sculptor.select(timbre);
        sculptor.spec.rhythm = rhythm;
        sculptor.feel(feeling);
        self.obsidian.felt_state = Some(level);
        self.claim_audition(AuditionOwner::StartSketch);
        self.obsidian.preview.pending = true;
    }

    pub(crate) fn apply_start_sound(&mut self, sound: &nada_agent::CockpitAction) {
        let sculptor = &mut self.obsidian.sculptor;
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
        let mut controls = sound.clone();
        controls.reply = None;
        if controls != nada_agent::CockpitAction::default()
            && self.on_start()
            && !self.voice_mic.busy()
        {
            self.claim_audition(AuditionOwner::StartSketch);
            self.obsidian.preview.pending = true;
        }
    }

    pub(super) fn start_preview_tick(&mut self, ctx: &Context) {
        let owner = AuditionOwner::StartSketch;
        if !self.audition.is(&owner) || self.voice_mic.busy() {
            return;
        }
        if std::mem::take(&mut self.obsidian.preview.pending) {
            let draft = self.obsidian.project();
            self.obsidian.preview.job = Some(audition_render(ctx, None, draft, false));
        }
        if let Some(job) = &self.obsidian.preview.job {
            match job.try_recv() {
                Ok(Ok(frames)) => {
                    self.obsidian.preview.job = None;
                    self.audition_oneshot(owner, frames);
                }
                Ok(Err(error)) => {
                    self.release_audition(&owner);
                    self.notice(format!("Schets afspelen lukt niet. {error}"));
                }
                Err(TryRecvError::Disconnected) => {
                    self.release_audition(&owner);
                    self.notice("Schets afspelen lukt niet. Probeer opnieuw.");
                }
                Err(TryRecvError::Empty) => {}
            }
        }
    }
}
