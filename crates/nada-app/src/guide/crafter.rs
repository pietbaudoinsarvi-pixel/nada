use super::*;
use crate::creative_preview::{SketchJob, preview_project, sketch};
use nada_core::rigs::{
    CraftHarmony, CraftMelody, CraftRhythm, CraftTimbre, OrganicLayer, SoundCraftSpec,
    build_crafted_track,
};
use std::sync::mpsc::TryRecvError;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Substep {
    #[default]
    Timbre,
    Rhythm,
    Melody,
    Harmony,
    Layer,
}

impl Substep {
    const ORDER: [Self; 5] = [
        Self::Timbre,
        Self::Rhythm,
        Self::Melody,
        Self::Harmony,
        Self::Layer,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Timbre => "Klankkleur & Materiaal",
            Self::Rhythm => "Ritme & Adem",
            Self::Melody => "Melodie & Frasering",
            Self::Harmony => "Harmonie & Gevoel",
            Self::Layer => "Neuraal Layeren & Organisch Muteren",
        }
    }

    fn help(self) -> &'static str {
        match self {
            Self::Timbre => {
                "Kies wat je wilt aanraken. Hout, adem, glas en stem reageren elk anders op dezelfde melodie."
            }
            Self::Rhythm => "Geef de frase een tred. Luister naar de ruimte tussen twee inzetten.",
            Self::Melody => {
                "Kies hoe de toonhoogte beweegt en hoeveel ruimte de lijn tussen noten laat."
            }
            Self::Harmony => {
                "Bepaal hoe de tonen elkaar dragen. Laat een interval oplossen of juist hangen."
            }
            Self::Layer => {
                "Geef de partij een tweede huid van fysiek hout of een echte opname. De laag volgt de beweging van de partij."
            }
        }
    }

    fn next(self) -> Option<Self> {
        let at = Self::ORDER.iter().position(|step| *step == self)?;
        Self::ORDER.get(at + 1).copied()
    }
}

#[derive(Default)]
pub(crate) struct Crafter {
    step: Substep,
    resonance_open: bool,
    pub spec: SoundCraftSpec,
    listening: bool,
    dirty_at: Option<Instant>,
    requested: Option<SoundCraftSpec>,
    job: Option<SketchJob>,
    playing: bool,
    heard_root: Option<u8>,
    browse: Option<dialogs::FileDialogJob>,
    generator: bool,
    pub recording: bool,
    pub keep: Option<PathBuf>,
}

impl Crafter {
    pub fn attach(&mut self, name: String) {
        self.spec.sample_name = Some(name);
        self.spec.organic_layer = OrganicLayer::NeuralSampleWeave;
    }
}

impl Studio {
    pub(crate) fn stop_craft_preview(&mut self) {
        let state = &mut self.guide.crafter;
        state.listening = false;
        state.requested = None;
        state.dirty_at = None;
        state.heard_root = None;
        // Keep an in-flight job until it finishes to keep rendering bounded.
        if std::mem::take(&mut state.playing) {
            self.audio(AudioCommand::Audition(None));
        }
    }

    pub(super) fn craft_card(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        if let Some(path) = self
            .guide
            .crafter
            .browse
            .as_ref()
            .and_then(|job| job.poll())
        {
            self.guide.crafter.browse = None;
            if let Some(path) = path {
                self.send(Command::ImportCraft(path));
            }
        }
        ui.horizontal_wrapped(|ui| {
            let titles = [
                "Klankkleur",
                "Ritme",
                "Melodie",
                "Harmonie",
                "Neuraal Layeren",
            ];
            for (index, (step, title)) in Substep::ORDER.into_iter().zip(titles).enumerate() {
                if index != 0 {
                    ui.label(small("·"));
                }
                let active = self.guide.crafter.step == step;
                let label = RichText::new(format!("{}. {title}", index + 1)).color(if active {
                    GOLD
                } else {
                    MUTED
                });
                let entry = ui.link(if active {
                    label.strong().underline()
                } else {
                    label
                });
                self.note_hover(&entry, step.title(), step.help(), None);
                if entry.clicked() {
                    self.guide.crafter.step = step;
                }
            }
        });
        ui.add_space(6.);
        let step = self.guide.crafter.step;
        let title = ui.label(strong(step.title(), 21.));
        self.note_hover(&title, step.title(), step.help(), None);
        ui.label(RichText::new(step.help()).color(MUTED));

        let mut spec = self.guide.crafter.spec.clone();
        if spec
            .sample_name
            .as_ref()
            .is_some_and(|name| doc.assets.sound_frames(name).is_none())
        {
            spec.sample_name = None;
        }

        match step {
            Substep::Timbre => {
                self.craft_choices(
                    ui,
                    &mut spec.timbre,
                    &[
                        (
                            CraftTimbre::WoodStrings,
                            "Hout & Snaren",
                            "Hoor de aanzet van een snaar en het hout dat terugspreekt.",
                        ),
                        (
                            CraftTimbre::WarmTubeGuitar,
                            "Warme Buizengitaar",
                            "Ronde aanslag met buizencompressie en boventonen.",
                        ),
                        (
                            CraftTimbre::BambooAir,
                            "Bamboe & Adem",
                            "Lucht in de aanzet en een toon die geleidelijk opengaat.",
                        ),
                        (
                            CraftTimbre::GlassBell,
                            "Glas & Klok",
                            "Een heldere tik met glasachtige resonanties.",
                        ),
                        (
                            CraftTimbre::AnalogBody,
                            "Analoog Lichaam",
                            "Een zachte ondertoon en brede, licht ontstemde oscillatoren.",
                        ),
                        (
                            CraftTimbre::OrganicVoice,
                            "Organische Stem",
                            "Adem en klinkers vormen samen een bewegende toon.",
                        ),
                    ],
                );
                self.craft_slider(
                    ui,
                    "Warmte",
                    &mut spec.warmth,
                    "Maak de boventonen ronder en haal het lichaam van de klank naar voren.",
                );
                self.craft_slider(
                    ui,
                    "Grit",
                    &mut spec.grit,
                    "Voeg aanzet, ademruis of korrel toe, afhankelijk van het materiaal.",
                );
                self.craft_slider(
                    ui,
                    "Bridge-contact",
                    &mut spec.bridge_contact,
                    "Laat de brug meetrillen bij aanslag en loslaten.",
                );
                self.craft_slider(ui, "Diepte", &mut spec.depth, "Plaats deze partij verder naar achteren. Diepe partijen blijven hoorbaar als het licht daalt.");
            }
            Substep::Rhythm => {
                self.craft_choices(
                    ui,
                    &mut spec.rhythm,
                    &[
                        (
                            CraftRhythm::BreathingPulse,
                            "Ademende Puls",
                            "Een herkenbaar ritme met kleine verschuivingen rond de tel.",
                        ),
                        (
                            CraftRhythm::MathAsymmetric332,
                            "Math 3+3+2",
                            "De laatste groep is korter en trekt de volgende frase naar zich toe.",
                        ),
                        (
                            CraftRhythm::LooseHumanSwing,
                            "Losse Menselijke Swing",
                            "Geef de tweede inzet van een paar wat extra tijd.",
                        ),
                        (
                            CraftRhythm::OshoStillnessPauses,
                            "Osho Stiltes",
                            "Laat klanken uitdoven voordat de volgende inzet komt.",
                        ),
                        (
                            CraftRhythm::FloatingDrone,
                            "Zwevende Drone",
                            "Lange, spaarzame inzetten zonder nadrukkelijke tel.",
                        ),
                    ],
                );
                self.craft_slider(
                    ui,
                    "Dichtheid",
                    &mut spec.density,
                    "Laat meer tussennoten toe of houd de frase bij haar ankers.",
                );
                self.craft_slider(
                    ui,
                    "Loslaat-gevoel (Release)",
                    &mut spec.feel_release,
                    "Laat een toon langer naklinken of dichter op de aanslag eindigen.",
                );
            }
            Substep::Melody => {
                self.craft_choices(
                    ui,
                    &mut spec.melody,
                    &[
                        (
                            CraftMelody::RisingHope,
                            "Stijgende Hoop",
                            "De frase klimt en opent boven haar beginpunt.",
                        ),
                        (
                            CraftMelody::NostalgicFall,
                            "Nostalgisch Dalend",
                            "De motieven zakken terug naar hun anker.",
                        ),
                        (
                            CraftMelody::CirclingHypnotic,
                            "Hypnotisch Cirkelend",
                            "De lijn keert telkens terug naar een herkenbare toon.",
                        ),
                        (
                            CraftMelody::QuestioningSparse,
                            "Vragend & Ruim",
                            "Losse intervallen laten het antwoord in de stilte.",
                        ),
                        (
                            CraftMelody::MeendGlide,
                            "Meend Glijtonen",
                            "De toonhoogte glijdt geleidelijk naar de volgende toon.",
                        ),
                    ],
                );
                self.craft_slider(
                    ui,
                    "Ruimte",
                    &mut spec.space,
                    "Vergroot de hoorbare afstand tussen gebaren in de melodie.",
                );
            }
            Substep::Harmony => {
                self.craft_choices(
                    ui,
                    &mut spec.harmony,
                    &[
                        (
                            CraftHarmony::FacgceMaj9,
                            "FACGCE Maj9",
                            "Open ligging met een heldere grote septiem en none.",
                        ),
                        (
                            CraftHarmony::WarmMinor9,
                            "Warm Mineur 9",
                            "Een zachte none geeft lucht aan de mineurterts.",
                        ),
                        (
                            CraftHarmony::BittersweetCluster,
                            "Schurend Bittersweet",
                            "Nabije tonen laten een lichte wrijving achter.",
                        ),
                        (
                            CraftHarmony::OpenFifthDrone,
                            "Open Kwint Drone",
                            "Kwinten en octaven laten het majeur- of mineurgevoel open.",
                        ),
                        (
                            CraftHarmony::SuspendedTension,
                            "Zwevende Spanning",
                            "De kwart houdt de oplossing nog even tegen.",
                        ),
                    ],
                );
                self.craft_slider(ui, "Spanning", &mut spec.tension, "Laat rijkere intervallen vaker opduiken en hoor hoe de frase van kleur verandert.");
            }
            Substep::Layer => {
                self.craft_choices(ui, &mut spec.organic_layer, &[
                    (OrganicLayer::None, "Geen extra laag", "Hoor de gevormde partij op zichzelf."),
                    (OrganicLayer::WoodBridgeBody, "Hout & Bridge Body", "De aanslag voedt een fysieke houtresonantie in dezelfde partij."),
                    (OrganicLayer::ChimeraFacesMist, "Chimera Faces Mist", "Een zachte tweede stem volgt de partij met eigen timbre en adem."),
                    (OrganicLayer::NeuralSampleWeave, "Neurale Sample-Weef", "Weef de boventonen van een gekozen opname door de begeleidende partij."),
                ]);
                self.craft_slider(
                    ui,
                    "Organische mutatie",
                    &mut spec.mutation,
                    "Voeg kleine verschillen in toonhoogte en kleur toe aan opeenvolgende gebaren.",
                );
                self.craft_sample_tools(ui, doc, &mut spec);
            }
        }
        if matches!(step, Substep::Timbre | Substep::Layer) {
            use crate::e8_constellation::{Choice, star_root};
            use crate::glyphs::{self, Glyph};
            let map = glyphs::button(
                ui,
                Glyph::E8,
                "E8 Resonantie-kaart",
                self.guide.crafter.resonance_open,
                self.glyph_motion(Glyph::E8),
            );
            self.note_hover(
                &map,
                "E8 Resonantie-kaart",
                "Geef de klank een eigen E8-wereld.",
                None,
            );
            if map.clicked() {
                self.guide.crafter.resonance_open = !self.guide.crafter.resonance_open;
            }
            let selected = match self.track.clone() {
                Some(Channel::Track(name)) if doc.project.tracks.contains_key(&name) => Some(name),
                _ => None,
            };
            if self.guide.crafter.resonance_open {
                match self.constellation(
                    ui,
                    egui::Id::unique("guide_e8_constellation"),
                    spec.e8_root.map(star_root),
                    215.,
                    selected.is_some() && !self.pending,
                ) {
                    Some(Choice::Root(root)) => spec.e8_root = Some(root.get()),
                    Some(Choice::Rhythm(root)) => {
                        if let Some(track) = selected {
                            self.constellation_rhythm(doc, &track, root);
                        }
                    }
                    None => {}
                }
            }
        }
        self.guide.crafter.spec = spec;
        ui.add_space(8.);
        ui.horizontal_wrapped(|ui| {
            let listening = self.guide.crafter.listening;
            let preview = ui.add_enabled_ui(
                !self.running && self.audio_capture != Some(false),
                |ui| ui.toggle_value(&mut self.guide.crafter.listening, "Proefluister"),
            ).inner;
            self.note_hover(&preview, "Proefluister", "Hoor de partij los van je arrangement. Keuzes en knoppen klinken door zodra ze tot rust komen.", Some("Stilte · Esc"));
            if preview.changed() {
                if listening {
                    self.stop_craft_preview();
                } else {
                    self.stop_guide_audition();
                    self.guide.crafter.listening = true;
                }
            }
            if ui.add_enabled(!self.pending, egui::Button::new("Zet in mijn stuk")).clicked() {
                self.stop_guide_audition();
                let mut project = doc.project.clone();
                let track = build_crafted_track(&mut project, &self.guide.crafter.spec);
                self.edit(doc, project);
                self.select(Channel::Track(track.clone()), Some(0));
                self.guide.last_applied = Some(format!("{track} toegevoegd"));
                self.reward_mentor_xp(2);
            }
            if let Some(next) = step.next() && ui.link("Volgende →").clicked() {
                self.guide.crafter.step = next;
            }
        });
        self.craft_preview_tick(ui, doc);
    }

    fn craft_choices<T: Copy + PartialEq>(
        &mut self,
        ui: &mut Ui,
        value: &mut T,
        choices: &[(T, &str, &str)],
    ) {
        ui.horizontal_wrapped(|ui| {
            for &(choice, label, help) in choices {
                let label_text =
                    RichText::new(label).color(if *value == choice { GOLD } else { MUTED });
                let response = ui.link(if *value == choice {
                    label_text.underline().strong()
                } else {
                    label_text
                });
                self.note_hover(&response, label, help, None);
                if response.clicked() {
                    *value = choice;
                }
            }
        });
    }

    fn craft_slider(&mut self, ui: &mut Ui, label: &str, value: &mut f64, help: &str) {
        let response = ui.add(
            egui::Slider::new(value, 0.0..=1.0)
                .fixed_decimals(2)
                .text(label),
        );
        self.note_hover(
            &response,
            label,
            help,
            Some("Sleep of gebruik de pijltjestoetsen."),
        );
    }

    fn craft_sample_tools(&mut self, ui: &mut Ui, doc: &Arc<Document>, spec: &mut SoundCraftSpec) {
        ui.horizontal_wrapped(|ui| {
            let attached = spec
                .sample_name
                .clone()
                .unwrap_or_else(|| "Kies projectgeluid".into());
            let menu = ui.menu_button(attached, |ui| {
                for name in doc
                    .project
                    .sounds
                    .keys()
                    .filter(|name| doc.assets.sound_frames(name).is_some())
                {
                    if ui.link(name).clicked() {
                        spec.sample_name = Some(name.clone());
                        spec.organic_layer = OrganicLayer::NeuralSampleWeave;
                        ui.close();
                    }
                }
                if spec.sample_name.is_some() && ui.link("Maak bron los").clicked() {
                    spec.sample_name = None;
                    ui.close();
                }
                if doc.project.sounds.is_empty() {
                    ui.label(small("Voeg een WAV of opname toe."));
                }
            });
            self.note_hover(
                &menu.response,
                "Projectgeluid",
                "Gebruik een bestaande echte opname als bron voor de organische laag.",
                None,
            );
            let wav = ui.add_enabled(
                self.guide.crafter.browse.is_none(),
                egui::Link::new("+ Echte WAV-sample"),
            );
            self.note_hover(
                &wav,
                "Echte WAV-sample",
                "Importeer een mono- of stereo-WAV en verbind die met de neurale laag.",
                None,
            );
            if wav.clicked() {
                match dialogs::pick_wav_file(
                    ui.ctx(),
                    "WAV voor de organische laag",
                    Some(&doc.dir),
                ) {
                    Ok(job) => self.guide.crafter.browse = Some(job),
                    Err(error) => self.error(error),
                }
            }
            let recording = self.guide.crafter.recording && self.audio_capture == Some(true);
            let mic = ui.add_enabled(
                self.audio_capture.is_none() || recording,
                egui::Link::new(if recording {
                    "Stop opname"
                } else {
                    "+ Neem op"
                }),
            );
            self.note_hover(
                &mic,
                "Neem op",
                "Neem een geluid op en gebruik het als klankbron voor deze laag.",
                None,
            );
            if mic.clicked() {
                self.stop_guide_audition();
                self.record(true);
                self.guide.crafter.recording = true;
            }
            let ai = ui.link("+ AI Sample");
            self.note_hover(
                &ai,
                "AI Sample",
                "Beschrijf een geluid, genereer een WAV en kies welke versie de laag vormt.",
                None,
            );
            if ai.clicked() {
                self.guide.crafter.generator = !self.guide.crafter.generator;
            }
        });
        if self.guide.crafter.generator {
            self.sound_maker(ui, doc);
            if self.stage_job.is_some() {
                ui.label(small("Sample wordt gemaakt…"));
            }
            let takes = self.staged.clone();
            for take in takes {
                ui.horizontal_wrapped(|ui| {
                    ui.label(small(&take.name));
                    if ui.link("Luister").clicked() {
                        self.stop_guide_audition();
                        self.audio(AudioCommand::Audition(Some(take.frames.clone())));
                    }
                    if ui
                        .add_enabled(
                            self.guide.crafter.keep.is_none(),
                            egui::Link::new("Gebruik in laag"),
                        )
                        .clicked()
                    {
                        self.guide.crafter.keep = Some(take.path.clone());
                        self.send(Command::Keep(take));
                    }
                });
            }
        }
    }

    fn craft_preview_tick(&mut self, ui: &Ui, doc: &Arc<Document>) {
        const SETTLE: Duration = Duration::from_millis(170);
        let state = &mut self.guide.crafter;
        if state.listening && state.requested.as_ref() != Some(&state.spec) {
            state.dirty_at = Some(Instant::now());
            state.requested = Some(state.spec.clone());
        }
        let mut play = None;
        if let Some(job) = &state.job
            && let result @ (Ok(_) | Err(TryRecvError::Disconnected)) = job.try_recv()
        {
            state.job = None;
            if state.listening && state.dirty_at.is_none() {
                match result {
                    Ok(Ok(frames)) => play = Some(frames),
                    Ok(Err(error)) => {
                        self.stop_craft_preview();
                        self.error(error);
                        return;
                    }
                    _ => {}
                }
            }
        }
        if !state.listening {
            return;
        }
        if let Some(at) = state.dirty_at {
            if at.elapsed() < SETTLE {
                ui.ctx()
                    .request_repaint_after(SETTLE.saturating_sub(at.elapsed()));
            } else if state.job.is_none() {
                let mut project = preview_project(&doc.project, &state.spec);
                if let Some(root) = state.heard_root.map(crate::e8_constellation::star_root)
                    && let Some(track) = project.order.first().cloned()
                {
                    crate::e8_constellation::morph_audition(&mut project, &track, root);
                }
                state.job = Some(sketch(ui.ctx(), Some(doc.clone()), project));
                state.dirty_at = None;
            }
        }
        if let Some(frames) = play {
            state.playing = true;
            state.heard_root = state.spec.e8_root;
            self.audio(AudioCommand::AuditionLoop(frames));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starting_transport_stops_crafter_preview_before_play() {
        let mut ui = crate::test_ui::TestUi::new();
        ui.studio.main_mode = MainMode::Guide;
        let state = &mut ui.studio.guide.crafter;
        state.playing = true;
        state.listening = true;
        state.requested = Some(state.spec.clone());
        state.dirty_at = Some(Instant::now());

        ui.studio.play(true);

        let state = &ui.studio.guide.crafter;
        assert!(!state.playing);
        assert!(!state.listening);
        assert!(state.requested.is_none());
        assert!(state.dirty_at.is_none());
        assert!(matches!(
            ui.audio.try_recv().unwrap(),
            AudioCommand::Audition(None)
        ));
        assert!(matches!(
            ui.audio.try_recv().unwrap(),
            AudioCommand::Play(true)
        ));
    }

    #[test]
    fn five_substeps_preserve_previous_controls_and_build_a_real_preview() {
        let mut craft = Crafter::default();
        assert_eq!(craft.step, Substep::Timbre);
        craft.spec.timbre = CraftTimbre::BambooAir;
        craft.spec.bridge_contact = 0.78;
        craft.step = craft.step.next().unwrap();
        assert_eq!(craft.step, Substep::Rhythm);
        craft.spec.rhythm = CraftRhythm::MathAsymmetric332;
        craft.step = craft.step.next().unwrap();
        assert_eq!(craft.step, Substep::Melody);
        craft.spec.melody = CraftMelody::MeendGlide;
        craft.step = craft.step.next().unwrap();
        assert_eq!(craft.step, Substep::Harmony);
        craft.spec.harmony = CraftHarmony::WarmMinor9;
        craft.step = craft.step.next().unwrap();
        assert_eq!(craft.step, Substep::Layer);
        assert!(craft.step.next().is_none());
        craft.spec.organic_layer = OrganicLayer::ChimeraFacesMist;
        let source = Project {
            key: "A minor".into(),
            tempo_bpm: 90.,
            ..Project::default()
        };
        let project = preview_project(&source, &craft.spec);
        assert_eq!(project.key, source.key);
        assert_eq!(project.tempo_bpm, 90.);
        assert_eq!(project.order.len(), 2);
        let base = &project.tracks[&project.order[0]];
        assert_eq!(base.instrument.as_ref().unwrap().kind, "bansuri");
        assert!(base.fx.iter().any(|device| device.kind == "bridge"));
        let engine = nada_core::Engine::prepare(&project, std::path::Path::new("."), None).unwrap();
        let frames = crate::creative_preview::render_sketch(engine);
        assert_eq!(frames.len(), 4 * nada_core::SAMPLE_RATE as usize);
        assert!(frames.iter().any(|frame| frame[0].abs() > 0.01));
        assert_eq!(frames.last().unwrap(), &[0.; 2]);
    }
}
