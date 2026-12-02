use super::*;
use crate::creative_preview::{SketchJob, audition_render};
use nada_core::rigs::{CraftHarmony, CraftMelody, CraftRhythm, CraftTimbre, OrganicLayer};
use nada_core::songkits::{SongKitId, profile, songkit_essence};
use std::sync::mpsc::TryRecvError;

use nada_core::{Engine, Frame, SAMPLE_RATE, nada_yoga::add_tanpura_track, project::TanpuraConfig};
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) struct StartMood {
    pub level: AscentLevel,
    pub name: &'static str,
    pub detail: &'static str,
    pub key: &'static str,
    pub key_nl: &'static str,
    pub bpm: u8,
    pub sound: &'static str,
    timbre: CraftTimbre,
    ground_db: f64,
    voice_db: f64,
    phrase: &'static str,
}

pub(super) const FELT_STATES: [StartMood; 4] = [
    StartMood {
        level: AscentLevel::VasteGrond,
        name: "Stil en geaard",
        detail: "Diepe grondtoon, alle tijd",
        key: "C",
        key_nl: "C",
        bpm: 68,
        sound: "Warme bas",
        timbre: CraftTimbre::WarmBass,
        ground_db: 0.,
        voice_db: -5.,
        phrase: "0 C2 2.8 0.55\n3.2 G2 0.85 0.36\n5.5 C3 1.5 0.42",
    },
    StartMood {
        level: AscentLevel::VrijeStroming,
        name: "Zacht ontwaken",
        detail: "Rustige adem, langzaam open",
        key: "D minor",
        key_nl: "D mineur",
        bpm: 78,
        sound: "Bamboefluit",
        timbre: CraftTimbre::BambooAir,
        ground_db: -2.,
        voice_db: -4.,
        phrase: "0.35 D4 1.65 0.48\n2.25 F4 0.85 0.38\n3.18 G4 2.5 0.52\n6.15 D4 1.6 0.38",
    },
    StartMood {
        level: AscentLevel::WarmHart,
        name: "Warme beweging",
        detail: "Lichte pols, warme hartslag",
        key: "F",
        key_nl: "F",
        bpm: 86,
        sound: "Viltpiano",
        timbre: CraftTimbre::FeltPiano,
        ground_db: 3.,
        voice_db: -1.,
        phrase: "0 F3 2.4 0.48\n0.75 C4 1.7 0.39\n2.85 G4 1.8 0.46\n4.55 A4 1.5 0.38\n6.1 F4 1.75 0.42",
    },
    StartMood {
        level: AscentLevel::HelderZicht,
        name: "Heldere focus",
        detail: "Luchtig, ruim en helder",
        key: "A",
        key_nl: "A",
        bpm: 96,
        sound: "Fluisterende stem",
        timbre: CraftTimbre::OrganicVoice,
        ground_db: 3.,
        voice_db: -1.,
        phrase: "0.25 G#4 2.4 0.43\n3 D#5 1.5 0.32\n5 C#5 1.35 0.40\n6.55 A4 1.4 0.33",
    },
];

pub(super) fn start_mood(state: Option<AscentLevel>) -> Option<&'static StartMood> {
    FELT_STATES.iter().find(|mood| Some(mood.level) == state)
}

pub(crate) fn seed_felt_state(project: &mut Project, state: Option<AscentLevel>) {
    if let Some(mood) = start_mood(state) {
        project.key = mood.key.into();
        project.tempo_bpm = mood.bpm.into();
        set_project_ascent(project, mood.level);
        project.tuning = Some(TuningSystem::Shruti22.slug().into());
        let profile = mood.level.profile();
        project.tanpura = Some(TanpuraConfig {
            enabled: true,
            string: Some(profile.tanpura.slug().into()),
            jawari: Some(profile.jawari_openness.into()),
            level_db: Some(mood.ground_db),
        });
    }
}

impl StartMood {
    fn configure(&self, sculptor: &mut Sculptor) {
        sculptor.spec = SoundCraftSpec::default();
        sculptor.select(self.timbre);
        sculptor.spec.role_name = Some(self.sound.into());
        sculptor.agree_key(self.key.into());
        sculptor.agree_tempo(self.bpm.into());
    }

    fn arrangement(&self) -> Project {
        let mut project = Project::default();
        seed_felt_state(&mut project, Some(self.level));
        let mut sculptor = Sculptor::default();
        self.configure(&mut sculptor);
        self.add_voice(&mut project, &sculptor.spec);
        project
    }

    pub(super) fn add_voice(&self, project: &mut Project, spec: &SoundCraftSpec) {
        let name = build_crafted_track(project, spec);
        if let Some(track) = project.tracks.get_mut(&name) {
            track.shruti_follow = Some(1.);
            track.gain_db = self.voice_db;
            track.clips = vec![Clip::Notes(NoteClip {
                length_beats: 16.,
                loop_beats: Some(8.),
                notes: self.phrase.into(),
                ..Default::default()
            })];
        }
        add_tanpura_track(project);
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
            "Handtrom en kleipot",
            "Hoor korte tikken op het vel tussen ronde lage slagen op aardewerk.",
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
            key: "D major".into(),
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
    requested_bed: Option<usize>,
    prefetch_stopped: bool,
    bed_generation: Arc<AtomicU64>,
    bed_job: Option<(usize, u64, SketchJob)>,
    bed_cache: [Option<Arc<[Frame]>>; FELT_STATES.len()],
}

impl StartPreview {
    pub(super) fn cancel(&mut self) {
        self.bed_generation.fetch_add(1, Ordering::Relaxed);
        self.requested_bed = None;
        self.prefetch_stopped = true;
        self.pending = false;
        self.job = None;
        // Keep the worker slot occupied until the interrupted render exits.
    }
}

impl Drop for StartPreview {
    fn drop(&mut self) {
        self.bed_generation.fetch_add(1, Ordering::Relaxed);
    }
}

fn render_bed(
    project: Project,
    generation: &AtomicU64,
    ticket: u64,
) -> Result<Arc<[Frame]>, String> {
    let mut engine = Engine::prepare(&project, std::path::Path::new("."), None)?;
    let len = SAMPLE_RATE as usize * 52 / 10;
    let seam = SAMPLE_RATE as usize / 2;
    let mut frames = vec![[0.; 2]; len + seam];
    for block in frames.chunks_mut(1024) {
        if generation.load(Ordering::Relaxed) != ticket {
            return Err("Beluisteren onderbroken.".into());
        }
        engine.render(block);
    }
    // The sample following the loop's final sample becomes its first sample.
    // The overlapping half-second lets the opening gesture rejoin naturally.
    for i in 0..seam {
        let t = i as f32 / seam as f32;
        let mix = t * t * (3. - 2. * t);
        frames[i] = std::array::from_fn(|c| frames[len + i][c] * (1. - mix) + frames[i][c] * mix);
    }
    frames.truncate(len);
    Ok(frames.into())
}

impl Studio {
    pub(super) fn surprise_start(&mut self, level: AscentLevel) {
        let Some(index) = FELT_STATES.iter().position(|mood| mood.level == level) else {
            return;
        };
        FELT_STATES[index].configure(&mut self.obsidian.sculptor);
        if self.obsidian.felt_state != Some(level) {
            self.obsidian.previous_mood = self.obsidian.felt_state;
        }
        self.obsidian.felt_state = Some(level);
        self.obsidian.has_sketch = true;
        self.claim_audition(AuditionOwner::StartBed);
        let preview = &mut self.obsidian.preview;
        preview.prefetch_stopped = false;
        preview.requested_bed = Some(index);
        if preview
            .bed_job
            .as_ref()
            .is_some_and(|(working, _, _)| *working != index && preview.bed_cache[index].is_none())
        {
            preview.bed_generation.fetch_add(1, Ordering::Relaxed);
        }
        if let Some(frames) = preview.bed_cache[index].clone() {
            preview.requested_bed = None;
            self.audition_loop(AuditionOwner::StartBed, frames);
        }
    }

    fn start_bed_tick(&mut self, ctx: &Context) {
        let preview = &mut self.obsidian.preview;
        if let Some((index, ticket, job)) = &preview.bed_job {
            let result = match job.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Disconnected) => Err("Klank kon niet worden voorbereid.".into()),
                Err(TryRecvError::Empty) => return,
            };
            let current = *ticket == preview.bed_generation.load(Ordering::Relaxed);
            let index = *index;
            preview.bed_job = None;
            if current {
                let requested = preview.requested_bed == Some(index);
                if requested {
                    preview.requested_bed = None;
                }
                match result {
                    Ok(frames) => {
                        preview.bed_cache[index] = Some(frames.clone());
                        if requested && self.audition.is(&AuditionOwner::StartBed) {
                            self.audition_loop(AuditionOwner::StartBed, frames);
                        }
                    }
                    Err(error) if requested => {
                        self.release_audition(&AuditionOwner::StartBed);
                        self.notice(error);
                    }
                    Err(_) => preview.prefetch_stopped = true,
                }
            }
        }
        let preview = &mut self.obsidian.preview;
        let next = preview.requested_bed.or_else(|| {
            (!preview.prefetch_stopped)
                .then(|| preview.bed_cache.iter().position(Option::is_none))
                .flatten()
        });
        if let Some(index) = next {
            let generation = preview.bed_generation.clone();
            let ticket = generation.load(Ordering::Relaxed);
            let ctx = ctx.clone();
            let (send, receive) = std::sync::mpsc::sync_channel(1);
            std::thread::spawn(move || {
                let project = FELT_STATES[index].arrangement();
                let _ = send.send(render_bed(project, &generation, ticket));
                ctx.request_repaint();
            });
            preview.bed_job = Some((index, ticket, receive));
        }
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
            && !self.obsidian.creating
            && !self.voice_mic.busy()
        {
            self.obsidian.felt_state = None;
            self.obsidian.previous_mood = None;
            self.obsidian.has_sketch = true;
            self.claim_audition(AuditionOwner::StartSketch);
            self.obsidian.preview.pending = true;
        }
    }

    pub(super) fn start_preview_tick(&mut self, ctx: &Context) {
        if (self.audition.owner().is_none() || self.audition.is(&AuditionOwner::StartBed))
            && !self.voice_mic.busy()
            && !self.obsidian.creating
        {
            self.start_bed_tick(ctx);
            return;
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_ui::TestUi;

    #[test]
    fn four_moods_have_their_own_tuned_instrument_and_playable_ground() {
        let mut ui = TestUi::new();
        for (mood, (kind, string)) in FELT_STATES.iter().zip([
            ("guitar", "sa_pa"),
            ("bansuri", "sa_ma"),
            ("chimera", "sa_pa"),
            ("chimera", "sa_ni"),
        ]) {
            ui.studio.surprise_start(mood.level);
            let project = ui.studio.start_seed_project();
            project.validate().unwrap();
            let voice = &project.tracks[&project.order[0]];
            assert_eq!(voice.shruti_follow, Some(1.));
            assert_eq!(voice.instrument.as_ref().unwrap().kind, kind);
            assert_eq!(
                project.tanpura.as_ref().unwrap().string.as_deref(),
                Some(string)
            );
            let frames = render_bed(project, &AtomicU64::new(0), 0).unwrap();
            let mut energy = 0.;
            for &sample in frames.iter().flatten() {
                assert!(sample.is_finite() && sample.abs() < 0.9);
                energy += f64::from(sample).powi(2);
            }
            assert!(
                (energy / (2 * frames.len()) as f64).sqrt() > 0.01,
                "{}",
                mood.name
            );
        }
    }

    #[test]
    fn old_bed_generation_cannot_restart_after_a_mode_change_capture_or_silence() {
        for leave in [
            (|ui: &mut TestUi| ui.studio.panic_silence()) as fn(&mut TestUi),
            |ui| ui.studio.switch_main_mode(MainMode::Kweek),
            |ui| {
                ui.open_empty_project();
                ui.studio.record(true);
            },
        ] {
            let mut ui = TestUi::new();
            ui.studio.surprise_start(AscentLevel::VrijeStroming);
            let preview = &mut ui.studio.obsidian.preview;
            let old = preview.bed_generation.load(Ordering::Relaxed);
            let (send, receive) = std::sync::mpsc::channel();
            preview.bed_job = Some((1, old, receive));

            leave(&mut ui);
            assert!(!ui.studio.audition.is(&AuditionOwner::StartBed));
            assert_ne!(
                ui.studio
                    .obsidian
                    .preview
                    .bed_generation
                    .load(Ordering::Relaxed),
                old
            );
            send.send(Ok(vec![[0.7; 2]; 20].into())).unwrap();
            ui.studio.start_preview_tick(&ui.ctx);
            assert!(
                !ui.audio
                    .try_iter()
                    .any(|command| matches!(command, AudioCommand::GroundLoop(_)))
            );
        }
    }
}
