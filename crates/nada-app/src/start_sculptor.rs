use super::*;
use crate::creative_preview::{SketchJob, audition_render};
use nada_core::rigs::{
    CraftHarmony, CraftMelody, CraftRhythm, CraftTimbre, OrganicLayer, crafted_tone_pads,
};
use std::sync::mpsc::TryRecvError;

const SKETCH_SETTLE: Duration = Duration::from_millis(160);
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

const KEYS: [(&str, &str); 8] = [
    ("D major", "D groot"),
    ("D minor", "D klein"),
    ("D dorian", "D dorisch"),
    ("A minor", "A klein"),
    ("F# minor", "F# klein"),
    ("E phrygian", "E frygisch"),
    ("C minor", "C klein"),
    ("G major", "G groot"),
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

const E8_COLORS: [(Option<u8>, &str, &str); 4] = [
    (
        None,
        "Uit",
        "Laat de extra E8-kleur weg en hoor het karakter van de basisklank.",
    ),
    (
        Some(7),
        "Hout-bel",
        "Kies een lichte wortel en hoor korte houten en belachtige resonanties.",
    ),
    (
        Some(63),
        "Koor-nevel",
        "Kies een lage grondkleur en hoor resonanties als nevel om de toon.",
    ),
    (
        Some(128),
        "Spinor-droom",
        "Kies een Spinor-wortel en hoor een beweeglijke, vreemde glans.",
    ),
];

#[derive(Clone, PartialEq)]
pub(super) struct Sculptor {
    pub(super) spec: SoundCraftSpec,
    pub(super) tempo: f64,
    pub(super) key: &'static str,
    feeling: Feeling,
}

impl Default for Sculptor {
    fn default() -> Self {
        let mut sculptor = Self {
            spec: SoundCraftSpec::default(),
            tempo: 92.,
            key: KEYS[0].0,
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
        let base = BASE_SOUNDS
            .iter()
            .find(|base| base.timbre == self.spec.timbre)
            .unwrap();
        [
            self.spec.warmth,
            self.spec.grit,
            self.spec.bridge_contact,
            self.spec.space,
        ] = base.character;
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
        self.key = rng.pick(&KEYS).0;
        self.tempo = rng.range(68., 136.).round();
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
        self.spec.e8_root = None;
    }

    fn summary(&self) -> String {
        let sound = BASE_SOUNDS
            .iter()
            .find(|base| base.timbre == self.spec.timbre)
            .map_or("Eerste klank", |base| base.name);
        let motion = MOTIONS
            .iter()
            .find(|item| item.0 == self.spec.rhythm)
            .map_or("Ademende pols", |item| item.1);
        let key = KEYS
            .iter()
            .find(|item| item.0 == self.key)
            .map_or(self.key, |item| item.1);
        let mut line = format!("{sound} · {motion} · {:.0} BPM · {key}", self.tempo);
        if self.spec.organic_layer != OrganicLayer::None
            && let Some((_, layer, _)) =
                LAYERS.iter().find(|item| item.0 == self.spec.organic_layer)
        {
            line.push_str(" · ");
            line.push_str(layer);
        }
        if let Some((_, color, _)) = E8_COLORS
            .iter()
            .find(|item| item.0 == self.spec.e8_root && item.0.is_some())
        {
            line.push_str(" · ");
            line.push_str(color);
        }
        line
    }

    fn adjust(&mut self, words: &str) -> bool {
        let words = words.to_lowercase();
        let tokens: Vec<_> = words.split(|ch: char| !ch.is_alphanumeric()).collect();
        let has = |start: &str| tokens.iter().any(|word| word.starts_with(start));
        let timbre = [
            ("piano", CraftTimbre::FeltPiano),
            ("vilt", CraftTimbre::FeltPiano),
            ("bas", CraftTimbre::WarmBass),
            ("tabla", CraftTimbre::KalaTabla),
            ("brons", CraftTimbre::KalaBronze),
            ("ijs", CraftTimbre::KalaWaterIce),
            ("water", CraftTimbre::KalaWaterIce),
            ("koor", CraftTimbre::ThroatChoir),
            ("keel", CraftTimbre::ThroatChoir),
            ("stem", CraftTimbre::OrganicVoice),
            ("blazer", CraftTimbre::VaporBrass),
            ("koper", CraftTimbre::VaporBrass),
            ("orgel", CraftTimbre::SubOrgan),
            ("strijk", CraftTimbre::ElectricBow),
            ("glas", CraftTimbre::GlassBell),
            ("bel", CraftTimbre::GlassBell),
            ("shamisen", CraftTimbre::ShamisenPluck),
            ("analoog", CraftTimbre::AnalogBody),
            ("synth", CraftTimbre::AnalogBody),
            ("rauw", CraftTimbre::DrivenStrings),
            ("drive", CraftTimbre::DrivenStrings),
            ("gitaar", CraftTimbre::WarmTubeGuitar),
            ("snaar", CraftTimbre::WoodStrings),
            ("fluit", CraftTimbre::BambooAir),
            ("bamboe", CraftTimbre::BambooAir),
            ("vreemd", CraftTimbre::AlienShesha),
        ]
        .into_iter()
        .find(|(word, _)| has(word));
        if let Some((_, timbre)) = timbre
            && self.spec.timbre != timbre
        {
            self.select(timbre);
        }
        let mut understood = timbre.is_some();
        let mut turn = |value: &mut f64, keywords: &[(&str, f64)]| {
            for &(word, delta) in keywords {
                if has(word) {
                    *value = (*value + delta).clamp(0., 1.);
                    understood = true;
                }
            }
        };
        turn(
            &mut self.spec.warmth,
            &[
                ("warmer", 0.18),
                ("warm", 0.14),
                ("helder", -0.18),
                ("scherp", -0.16),
                ("donker", 0.18),
            ],
        );
        turn(
            &mut self.spec.grit,
            &[
                ("ruwer", 0.18),
                ("gruis", 0.16),
                ("zachter", -0.18),
                ("puur", -0.16),
            ],
        );
        turn(
            &mut self.spec.bridge_contact,
            &[("hout", 0.18), ("contact", 0.18)],
        );
        turn(
            &mut self.spec.space,
            &[
                ("ruimte", 0.18),
                ("galm", 0.18),
                ("droger", -0.18),
                ("droog", -0.16),
                ("dromer", 0.12),
            ],
        );
        turn(
            &mut self.spec.feel_release,
            &[("dromer", 0.16), ("langer", 0.16)],
        );
        for (word, delta) in [
            ("sneller", 12.),
            ("trager", -12.),
            ("langzamer", -12.),
            ("kalm", -10.),
            ("rustiger", -10.),
        ] {
            if has(word) {
                self.tempo = (self.tempo + delta).clamp(56., 160.);
                understood = true;
            }
        }
        if let Some((_, rhythm)) = [
            ("stilte", CraftRhythm::OshoStillnessPauses),
            ("swing", CraftRhythm::LooseHumanSwing),
            ("drone", CraftRhythm::FloatingDrone),
            ("voortstuw", CraftRhythm::ForwardDrive),
        ]
        .into_iter()
        .find(|(word, _)| has(word))
        {
            self.spec.rhythm = rhythm;
            understood = true;
        }
        if let Some((_, feeling)) = [
            ("hypnotisch", Feeling::Hypnosis),
            ("hoop", Feeling::Hope),
            ("bitter", Feeling::Bittersweet),
            ("glijd", Feeling::Glide),
            ("dromer", Feeling::Question),
            ("donker", Feeling::Memory),
        ]
        .into_iter()
        .find(|(word, _)| has(word))
        {
            self.feel(feeling);
            understood = true;
        }
        if has("mist") || has("nevel") {
            self.spec.organic_layer = OrganicLayer::ChimeraFacesMist;
            understood = true;
        }
        understood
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
    loop_frames: Option<Arc<[nada_core::Frame]>>,
    hover: Option<(CraftTimbre, Instant)>,
    peeked: bool,
    peek_active: bool,
    pending: Option<(Sketch, Instant)>,
    job: Option<(Sketch, SketchJob)>,
    superseded: bool,
}

impl StartPreview {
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
    pub(super) fn sound_header(&mut self, ui: &mut Ui) {
        self.sound_story_anchor(ui);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.;
            ui.label(strong("Bouw je eerste klank", 22.));
            ui.label(small("·"));
            ui.label(small(self.obsidian.sculptor.summary()).color(MUTED));
        });
        Frame::new()
            .fill(PANEL)
            .stroke(Stroke::new(1., SOFT_LINE))
            .inner_margin(7)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.;
                    let playing = self.audition.is(&AuditionOwner::StartSketch);
                    let label = if playing { "Stop" } else { "Luister schets" };
                    let glyph = if playing { Glyph::Stop } else { Glyph::Play };
                    let listen = ui
                        .add_enabled_ui(playing || self.can_hear_start(), |ui| {
                            glyphs::button(ui, glyph, label, playing, 0.0)
                        })
                        .inner;
                    self.note_hover(
                        &listen,
                        label,
                        "Speel vier seconden van je klank in een lus, of stop om stilte te horen. Tijdens het draaien hoor je iedere wijziging.",
                        None,
                    );
                    if listen.clicked() {
                        if playing {
                            self.release_audition(&AuditionOwner::StartSketch);
                        } else {
                            self.obsidian.sculptor_used = true;
                            self.obsidian.preview.looping = true;
                            self.queue_start_preview(Sketch::Loop, Duration::ZERO);
                        }
                    }
                    let surprise = ui
                        .add_enabled_ui(self.can_hear_start(), |ui| action(ui, "Verras me", false))
                        .inner;
                    self.note_hover(
                        &surprise,
                        "Verras me",
                        "Maak een nieuwe combinatie en hoor meteen hoe materiaal, beweging en gevoel samenkomen.",
                        None,
                    );
                    if surprise.clicked() {
                        self.obsidian
                            .sculptor
                            .surprise(&mut crate::vibes::Rng::new(crate::vibes::fresh_salt()));
                        self.obsidian.family = 0;
                        self.obsidian.sculptor_used = true;
                        self.obsidian.preview.looping = true;
                        self.queue_start_preview(Sketch::Loop, Duration::ZERO);
                    }
                    let reset = ui.link(small("Herstel"));
                    self.note_hover(
                        &reset,
                        "Herstel",
                        "Zet de vier klankknoppen terug naar het begin van dit materiaal en hoor zijn oorspronkelijke karakter.",
                        None,
                    );
                    if reset.clicked() {
                        self.obsidian.sculptor.reset_character();
                        self.obsidian.sculptor_used = true;
                        self.hear_start_change();
                    }
                    if self.obsidian.preview.pending.is_some()
                        || (playing && self.audition.started().is_none())
                    {
                        ui.label(small("Schets maken…"));
                    }
                });
            });
    }

    pub(super) fn sound_step(&mut self, ui: &mut Ui) {
        let prior = self.obsidian.sculptor.clone();
        let mut command = None;
        let mut hover = None;
        if ui.available_width() >= 620. {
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
        ui.horizontal_wrapped(|ui| {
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
        let spacing = 5.;
        let width = ((ui.available_width() - spacing) * 0.5).max(110.);
        egui::Grid::new("start_base_sounds")
            .num_columns(2)
            .spacing(vec2(spacing, 4.))
            .show(ui, |ui| {
                for (index, base) in BASE_SOUNDS
                    .iter()
                    .filter(|base| family == 0 || family == base.family)
                    .enumerate()
                {
                    let selected = self.obsidian.sculptor.spec.timbre == base.timbre;
                    let button = ui.add_sized(
                        [width, 23.],
                        egui::Button::selectable(
                            selected,
                            strong(base.name, 11.5).color(if selected { GOLD } else { BONE }),
                        )
                        .fill(if selected { RAISED } else { PANEL })
                        .stroke(Stroke::new(1., if selected { SAFFRON } else { SOFT_LINE })),
                    );
                    self.note_hover(
                        &button,
                        base.name,
                        base.help,
                        Some("Wijs aan om even te luisteren. Klik om deze klank te kiezen."),
                    );
                    if button.hovered() && !selected {
                        *hover = Some(base.timbre);
                    }
                    if button.clicked() {
                        self.obsidian.sculptor.select(base.timbre);
                        self.obsidian.sculptor_used = true;
                        let kind = self.start_change_kind();
                        let delay = if kind == Sketch::Loop {
                            SKETCH_SETTLE
                        } else {
                            Duration::ZERO
                        };
                        *command = Some((kind, delay));
                    }
                    if index % 2 == 1 {
                        ui.end_row();
                    }
                }
            });
    }

    fn sound_instrument(&mut self, ui: &mut Ui, command: &mut Option<(Sketch, Duration)>) {
        ui.horizontal_wrapped(|ui| {
            ui.label(strong("Speel je klank", 14.));
            ui.label(small("· klik of druk 1–6"));
        });
        let number_keys = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
        ];
        let pressed_pad = if self.can_hear_start() && self.editor_keys(ui.ctx()) {
            ui.input(|i| {
                if !i.focused || i.modifiers.any() {
                    return None;
                }
                i.events.iter().find_map(|event| {
                    let egui::Event::Key {
                        key,
                        pressed: true,
                        repeat: false,
                        ..
                    } = event
                    else {
                        return None;
                    };
                    number_keys.iter().position(|candidate| candidate == key)
                })
            })
        } else {
            None
        };
        ui.horizontal_wrapped(|ui| {
            let pitches = crafted_tone_pads(self.obsidian.sculptor.key);
            for (index, pitch) in pitches.into_iter().enumerate() {
                let name = [
                    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
                ][usize::from(pitch % 12)];
                let note_name = if index == 5 {
                    format!("{name}5")
                } else {
                    name.into()
                };
                let pad = ui.add_enabled(
                    self.can_hear_start(),
                    egui::Button::new(strong(&note_name, 13.).color(GOLD))
                        .fill(PANEL)
                        .stroke(Stroke::new(1., SOFT_LINE))
                        .min_size(vec2(48., 28.)),
                );
                self.note_hover(
                    &pad,
                    &note_name,
                    "Druk op een toon (of toets 1 t/m 6) om je huidige klank, ruimte en laag meteen te horen.",
                    Some(&format!("Toets {}", index + 1)),
                );
                if pad.clicked() || pressed_pad == Some(index) {
                    self.obsidian.sculptor_used = true;
                    *command = Some((Sketch::Note(pitch), Duration::ZERO));
                }
            }
        });
        self.sculpt_controls(ui);
    }

    pub(super) fn sound_actions(&mut self, ui: &mut Ui) {
        ui.separator();
        if self.sculpt_words(ui) {
            self.hear_start_change();
            ui.ctx().request_repaint();
        }
        let next = action(ui, "Verder naar werkplek →", true);
        self.note_hover(
            &next,
            "Verder naar werkplek",
            "Neem je klank mee naar Guide, Kweek of Studio. Daar hoor je de partij zoals je die hier hebt gevormd.",
            None,
        );
        if next.clicked() {
            self.obsidian.sculptor_used = true;
            self.go_to_start_step(StartStep::Workspace);
        }
    }

    fn sculpt_pill(
        &mut self,
        ui: &mut Ui,
        label: &str,
        active: bool,
        help: &str,
    ) -> egui::Response {
        let response = ui.add(egui::Button::selectable(
            active,
            small(label).color(if active { GOLD } else { BONE }),
        ));
        self.note_hover(&response, label, help, None);
        response
    }

    fn sculpt_choices<T: Copy + PartialEq>(
        &mut self,
        ui: &mut Ui,
        value: T,
        choices: &[(T, &str, &str)],
    ) -> T {
        let mut next = value;
        ui.horizontal_wrapped(|ui| {
            for &(choice, label, help) in choices {
                if self.sculpt_pill(ui, label, value == choice, help).clicked() {
                    next = choice;
                }
            }
        });
        next
    }

    fn sculpt_controls(&mut self, ui: &mut Ui) {
        let mut spec = self.obsidian.sculptor.spec.clone();
        ui.add_space(6.);
        ui.horizontal_wrapped(|ui| {
            for (index, label, help) in [
                (
                    0,
                    "Klank",
                    "Draai aan warmte, ruwheid, houtcontact en ruimte terwijl je luistert.",
                ),
                (
                    1,
                    "Beweging & tempo",
                    "Kies de snelheid, het ritme en het uitklinken van je schets.",
                ),
                (
                    2,
                    "Sfeer & laag",
                    "Kies toonbeweging, toonsoort, organische laag en E8-kleur.",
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
        let mut feeling = self.obsidian.sculptor.feeling;
        Frame::new()
            .fill(PANEL)
            .stroke(Stroke::new(1., SOFT_LINE))
            .inner_margin(8)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                match self.obsidian.sculpt_tab {
                    0 => {
                        ui.columns(4, |cols| {
                            self.sculpt_knob(
                                &mut cols[0],
                                "Warmte",
                                &mut spec.warmth,
                                "Draai naar rechts voor een rondere toon met minder scherpe boventonen.",
                            );
                            self.sculpt_knob(
                                &mut cols[1],
                                "Ruwheid",
                                &mut spec.grit,
                                "Draai naar rechts om meer rafel, adem of aanslag te horen.",
                            );
                            self.sculpt_knob(
                                &mut cols[2],
                                "Hout & contact",
                                &mut spec.bridge_contact,
                                "Draai naar rechts en hoor meer hout meetrillen bij aanslag en loslaten.",
                            );
                            self.sculpt_knob(
                                &mut cols[3],
                                "Ruimte",
                                &mut spec.space,
                                "Draai naar rechts voor meer afstand tussen de tonen en een hoorbare galmstaart.",
                            );
                        });
                    }
                    1 => {
                        spec.rhythm = self.sculpt_choices(ui, spec.rhythm, &MOTIONS);
                        let tempo = ui.add(
                            egui::Slider::new(&mut self.obsidian.sculptor.tempo, 56. ..=160.)
                                .step_by(1.)
                                .suffix(" BPM")
                                .text("Tempo"),
                        );
                        self.note_hover(
                            &tempo,
                            "Tempo",
                            "Schuif naar rechts en hoor de inzetten dichter op elkaar volgen.",
                            None,
                        );
                        self.sculpt_percent(
                            ui,
                            "Dichtheid",
                            &mut spec.density,
                            "Schuif naar rechts om meer tussennoten en slagen te horen.",
                        );
                        self.sculpt_percent(
                            ui,
                            "Loslaten",
                            &mut spec.feel_release,
                            "Schuif naar rechts en hoor de toon langer na de aanslag doorklinken.",
                        );
                    }
                    _ => {
                        feeling = self.sculpt_choices(ui, feeling, &FEELINGS);
                        ui.horizontal_wrapped(|ui| {
                            let caption = ui.label(small("Toonsoort"));
                            let key = self.obsidian.sculptor.key;
                            let selected = KEYS.iter().find(|item| item.0 == key).unwrap().1;
                            let combo = egui::ComboBox::from_id_salt("start_craft_key")
                                .selected_text(selected)
                                .show_ui(ui, |ui| {
                                    for (key, label) in KEYS {
                                        let button = ui.selectable_label(
                                            self.obsidian.sculptor.key == key,
                                            label,
                                        );
                                        self.note_hover(
                                            &button,
                                            label,
                                            "Kies de toonsoort om een andere grondtoon of toonladder te horen.",
                                            None,
                                        );
                                        if button.clicked() {
                                            self.obsidian.sculptor.key = key;
                                        }
                                    }
                                });
                            self.note_hover(
                                &combo.response.labelled_by(caption.id),
                                "Toonsoort",
                                "Kies een grondtoon en toonladder. Je hoort de schets en de toonknoppen van kleur veranderen.",
                                None,
                            );
                        });
                        self.sculpt_percent(
                            ui,
                            "Spanning",
                            &mut spec.tension,
                            "Schuif naar rechts en hoor meer akkoordtonen tegelijk en scherpere samenklanken.",
                        );
                        ui.label(small("Organische laag"));
                        spec.organic_layer = self.sculpt_choices(ui, spec.organic_layer, &LAYERS);
                        self.sculpt_percent(
                            ui,
                            "Mutatie",
                            &mut spec.mutation,
                            "Schuif naar rechts en hoor meer beweging in de korrel en in de organische laag.",
                        );
                        ui.label(small("E8 kleur"));
                        spec.e8_root = self.sculpt_choices(ui, spec.e8_root, &E8_COLORS);
                    }
                }
            });
        self.obsidian.sculptor.spec = spec;
        if feeling != self.obsidian.sculptor.feeling {
            self.obsidian.sculptor.feel(feeling);
        }
    }

    fn sculpt_knob(&mut self, ui: &mut Ui, label: &str, value: &mut f64, help: &str) {
        let width = ui.available_width().max(64.);
        ui.allocate_ui_with_layout(
            vec2(width, 64.),
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                let title = ui.label(small(label));
                let (dial, _) = ui.allocate_exact_size(vec2(36., 32.), Sense::hover());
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
                if response.dragged() {
                    let delta = response.drag_delta();
                    *value = (*value + f64::from(delta.x - delta.y) / 130.).clamp(0., 1.);
                }
                if response.has_focus() {
                    let delta = ui.input(|i| {
                        i.num_presses(Key::ArrowUp) as f64 + i.num_presses(Key::ArrowRight) as f64
                            - i.num_presses(Key::ArrowDown) as f64
                            - i.num_presses(Key::ArrowLeft) as f64
                    });
                    *value = (*value + 0.01 * delta).clamp(0., 1.);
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
                let center = dial.center();
                let color = if response.hovered() || response.has_focus() || response.dragged() {
                    GOLD
                } else {
                    SAFFRON
                };
                let route = |i: f32, radius: f32| {
                    let angle = std::f32::consts::TAU * (0.375 + 0.75 * i);
                    center + vec2(angle.cos(), angle.sin()) * radius
                };
                let painter = ui.painter();
                painter.circle_filled(center, 12., RAISED);
                painter.circle_stroke(center, 12., Stroke::new(1., SOFT_LINE));
                painter.add(egui::Shape::line(
                    (0..=24).map(|i| route(i as f32 / 24., 15.)).collect(),
                    Stroke::new(1., SOFT_LINE),
                ));
                painter.add(egui::Shape::line(
                    (0..=24)
                        .map(|i| route(i as f32 / 24. * *value as f32, 15.))
                        .collect(),
                    Stroke::new(1.5, color),
                ));
                painter.line_segment(
                    [route(*value as f32, 4.), route(*value as f32, 10.)],
                    Stroke::new(1.6, color),
                );
                for control in [&title, &response, &number] {
                    self.note_hover(
                        control,
                        label,
                        help,
                        Some("Sleep omhoog of naar rechts, gebruik de pijltjes of typ een percentage."),
                    );
                }
            },
        );
    }

    fn sculpt_percent(&mut self, ui: &mut Ui, label: &str, value: &mut f64, help: &str) {
        let mut percent = *value * 100.;
        let response = ui.add(
            egui::Slider::new(&mut percent, 0. ..=100.)
                .step_by(1.)
                .suffix("%")
                .text(label),
        );
        if response.changed() {
            *value = percent / 100.;
        }
        self.note_hover(&response, label, help, None);
    }

    fn sculpt_words(&mut self, ui: &mut Ui) -> bool {
        ui.horizontal(|ui| {
            let entry = ui.add(TextEdit::singleline(&mut self.obsidian.input)
                .id(egui::Id::unique("obsidian_answer"))
                .desired_width((ui.available_width() - 83.).max(0.))
                .hint_text("Beschrijf een aanpassing (bijv. warmer, dromeriger, sneller) of stel een vraag…"));
            self.note_hover(&entry, "Eigen woorden", "Schrijf bijvoorbeeld ‘warmer en sneller’ en hoor beide veranderingen. Een vraag opent Agent Nada.", None);
            let apply = ui.link("Pas toe →");
            self.note_hover(&apply, "Pas toe", "Voer je klankwens uit en luister naar de aangepaste schets, of stuur je vraag naar Agent Nada.", None);
            let applied = apply.clicked() || entry.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if !applied || self.obsidian.input.trim().is_empty() {
                return false;
            }
            let words = std::mem::take(&mut self.obsidian.input);
            if crate::agent_nada::looks_like_agent_intent(&words) {
                if !self.ask_agent_nada(ui.ctx(), words.clone()) {
                    self.obsidian.input = words;
                }
                false
            } else if self.obsidian.sculptor.adjust(&words) {
                self.obsidian.sculptor_used = true;
                true
            } else {
                self.obsidian.input = words;
                self.notice("Probeer bijvoorbeeld ‘warmer’, ‘meer ruimte’ of ‘speel met tabla’.");
                false
            }
        }).inner
    }

    fn can_hear_start(&self) -> bool {
        self.obsidian.step == StartStep::Sound && !self.voice_mic.busy() && !self.start_ink_held()
    }

    fn start_change_kind(&self) -> Sketch {
        if self.obsidian.preview.looping {
            Sketch::Loop
        } else {
            Sketch::Choice
        }
    }

    fn hear_start_change(&mut self) {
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

    fn start_preview_tick(&mut self, ctx: &Context, hovered: Option<CraftTimbre>) {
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
                    Ok(Ok(frames)) if kind == Sketch::Loop => {
                        self.obsidian.preview.loop_frames = Some(frames.clone());
                        self.audition_loop(AuditionOwner::StartSketch, frames);
                    }
                    Ok(Ok(frames)) => self.audition_oneshot(AuditionOwner::StartSketch, frames),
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
