use super::*;
use crate::{
    creative_preview::{SketchJob, sketch},
    glyphs::{self, Glyph},
    voice_mic::{START_SOUND, VoiceSeed, VoiceTarget, apply_start_voice, voice_sound},
};
use egui::{Frame, RichText, ScrollArea, Sense, Stroke, TextEdit, pos2};
use nada_core::{
    devices::bridge::render_knock_release_preview,
    rigs::{
        CraftHarmony, CraftMelody, CraftRhythm, CraftTimbre, SoundCraftSpec, build_crafted_track,
    },
};
use std::sync::mpsc::TryRecvError;

const QUESTIONS: [&str; 3] = [
    "Welke klank zou als eerste uit je verhaal naar boven komen?",
    "Hoe mag die klank bewegen?",
    "Welk gevoel mag er blijven hangen als de laatste toon verdwijnt?",
];
const SUGGESTIONS: [[&str; 3]; 3] = [
    [
        "Hout en snaren, dichtbij",
        "Bamboe, met hoorbare adem",
        "Glas dat zacht oplicht",
    ],
    [
        "Een pols die vrij ademt",
        "Een ongelijke tred, drie-drie-twee",
        "Een lange toon met ruimte eromheen",
    ],
    [
        "Hoop die langzaam stijgt",
        "Een warme, dalende herinnering",
        "Een vraag die open blijft",
    ],
];

#[derive(Default)]
pub(crate) struct StartConversation {
    answers: Vec<(usize, String)>,
}

impl StartConversation {
    fn turn(&self) -> usize {
        self.answers.len()
    }

    fn question(&self) -> usize {
        self.turn().min(QUESTIONS.len() - 1)
    }

    fn adopt(&mut self, choice: usize, words: String) {
        if !words.trim().is_empty() {
            // Revisiting a completed first sound lets the musician revise its last answer.
            self.answers.truncate(self.question());
            self.answers.push((choice, words.trim().to_owned()));
        }
    }

    fn choice(&self, turn: usize, next: Option<usize>) -> usize {
        next.filter(|_| turn == self.question())
            .or_else(|| self.answers.get(turn).map(|(i, _)| *i))
            .unwrap_or(0)
    }

    fn spec(&self, next: Option<usize>) -> SoundCraftSpec {
        let choice = |turn| self.choice(turn, next);
        let timbre = [
            CraftTimbre::WoodStrings,
            CraftTimbre::BambooAir,
            CraftTimbre::GlassBell,
        ][choice(0)];
        let rhythm = [
            CraftRhythm::BreathingPulse,
            CraftRhythm::MathAsymmetric332,
            CraftRhythm::FloatingDrone,
        ][choice(1)];
        let feeling = choice(2);
        SoundCraftSpec {
            timbre,
            rhythm,
            warmth: [0.72, 0.57, 0.38][choice(0)],
            density: [0.52, 0.77, 0.26][choice(1)],
            feel_release: [0.54, 0.32, 0.80][choice(1)],
            melody: [
                CraftMelody::RisingHope,
                CraftMelody::NostalgicFall,
                CraftMelody::QuestioningSparse,
            ][feeling],
            harmony: [
                CraftHarmony::FacgceMaj9,
                CraftHarmony::WarmMinor9,
                CraftHarmony::SuspendedTension,
            ][feeling],
            space: [0.32, 0.49, 0.78][feeling],
            ..SoundCraftSpec::default()
        }
    }

    fn project(&self, story: &str, next: Option<usize>) -> Project {
        self.project_with_voice(story, next, None)
    }

    fn project_with_voice(
        &self,
        story: &str,
        next: Option<usize>,
        voice: Option<&VoiceSeed>,
    ) -> Project {
        let motion = self.choice(1, next);
        let feeling = self.choice(2, next);
        let mut project = Project {
            story: Some(if story.trim().is_empty() {
                self.answers
                    .iter()
                    .map(|(_, words)| words.as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            } else {
                story.to_owned()
            }),
            tempo_bpm: [92., 119., 68.][motion],
            key: ["D major", "D minor", "D dorian"][feeling].into(),
            ..Project::default()
        };
        let mut spec = self.spec(next);
        if let Some(seed) = voice {
            project
                .sounds
                .insert(START_SOUND.into(), voice_sound(START_SOUND));
            apply_start_voice(project.tempo_bpm, seed, &mut spec);
        }
        build_crafted_track(&mut project, &spec);
        project
    }
}

fn free_choice(turn: usize, text: &str) -> usize {
    const WORDS: [[&[&str]; 3]; 3] = [
        [
            &["hout", "snaar", "gitaar", "warm"],
            &["adem", "fluit", "wind", "bamboe"],
            &["glas", "klok", "licht", "helder"],
        ],
        [
            &["pols", "hart", "stap", "wiegen"],
            &["rock", "hoek", "onregelmatig", "dans"],
            &["stil", "zweef", "traag", "drone"],
        ],
        [
            &["hoop", "omhoog", "open", "licht"],
            &["heimwee", "donker", "warm", "herinner"],
            &["vraag", "spanning", "twijfel", "ruimte"],
        ],
    ];
    let text = text.to_lowercase();
    WORDS[turn]
        .iter()
        .enumerate()
        .map(|(index, words)| {
            (
                words.iter().filter(|word| text.contains(**word)).count(),
                2 - index,
            )
        })
        .max()
        .map_or(0, |(_, index)| 2 - index)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum StartStep {
    #[default]
    Story,
    Sound,
    Workspace,
}

#[derive(Default)]
pub(crate) struct ObsidianState {
    step: StartStep,
    pub(crate) story: String,
    input: String,
    conversation: StartConversation,
    pub pending_image: Option<PathBuf>,
    ink: Option<(Instant, bool)>,
    ink_down: bool,
    last_lift: Option<Instant>,
    hover: Option<(usize, Instant)>,
    requested: Option<usize>,
    sketch: Option<(usize, SketchJob)>,
    creating: bool,
    pub(crate) voice_seed: Option<VoiceSeed>,
}

impl ObsidianState {
    pub fn crafted_spec(&self, project: &Project) -> SoundCraftSpec {
        let mut spec = self.conversation.spec(None);
        if project.sounds.contains_key(START_SOUND)
            && let Some(seed) = &self.voice_seed
        {
            apply_start_voice(project.tempo_bpm, seed, &mut spec);
        }
        spec
    }

    pub(crate) fn project(&self) -> Project {
        self.conversation.project(&self.story, None)
    }
}

impl Studio {
    pub(crate) fn obsidian_page(&mut self, ui: &mut Ui) -> Option<egui::Rect> {
        if let Some(path) = ui.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .rev()
                .map(|file| file.path())
                .find(|path| crate::dialogs::is_supported_image(path))
                .map(std::path::Path::to_path_buf)
        }) {
            self.obsidian.pending_image = Some(path);
        }
        const FILE_ROW_HEIGHT: f32 = 44.;
        const INFO_HEIGHT: f32 = 132.;

        let bounds = ui.available_rect_before_wrap();
        let width = (bounds.width() - 48.).clamp(0., 560.);
        let compact = bounds.height() < 600.;
        let info_height = if self.info_view { INFO_HEIGHT } else { 0. };
        let step = self.obsidian.step;
        let mut info_band = ui
            .vertical_centered(|ui| {
                ui.allocate_ui_with_layout(
                    vec2(width, bounds.height()),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(width);
                        ui.add_space(if compact { 18. } else { 32. });
                        ui.scope(|ui| {
                            ui.spacing_mut().item_spacing = vec2(10., 6.);
                            self.ink_stroke(ui);
                            ui.add_space(4.);
                            self.start_breadcrumb(ui, step);
                        });
                        ui.add_space(8.);

                        let body_height =
                            (ui.available_height() - info_height - FILE_ROW_HEIGHT).max(0.);
                        ScrollArea::vertical()
                            .id_salt(step)
                            .max_height(body_height)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.spacing_mut().item_spacing = vec2(10., 6.);
                                ui.add_enabled_ui(!self.obsidian.creating, |ui| match step {
                                    StartStep::Story => self.story_box(ui),
                                    StartStep::Sound => self.sound_step(ui),
                                    StartStep::Workspace => self.workspace_step(ui),
                                });
                                ui.add_space(12.);
                            });

                        // The Info View never shares space with the scrolling controls.
                        let reserve_info = |ui: &mut Ui| {
                            ui.allocate_space(vec2(ui.available_width(), info_height)).1
                        };
                        let above_links = compact.then(|| reserve_info(ui));
                        ui.allocate_ui_with_layout(
                            vec2(width, FILE_ROW_HEIGHT),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.spacing_mut().item_spacing = vec2(9., 5.);
                                ui.separator();
                                self.start_project_links(ui);
                            },
                        );
                        above_links.unwrap_or_else(|| reserve_info(ui))
                    },
                )
                .inner
            })
            .inner;
        info_band.min.x = bounds.left();
        info_band.max.x = bounds.right();
        (self.info_view && !ui.ctx().any_popup_open()).then_some(info_band)
    }

    fn start_breadcrumb(&mut self, ui: &mut Ui, step: StartStep) {
        ui.horizontal_wrapped(|ui| {
            for (item, name) in [
                (StartStep::Story, "1. Verhaal"),
                (StartStep::Sound, "2. Eerste klank"),
                (StartStep::Workspace, "3. Werkplek"),
            ] {
                if item != StartStep::Story {
                    ui.label(small("·"));
                }
                let active = item == step;
                let text = if active {
                    strong(name, 12.).color(GOLD)
                } else {
                    small(name)
                };
                if ui
                    .add(egui::Button::selectable(active, text).frame(false))
                    .clicked()
                {
                    self.go_to_start_step(item);
                }
            }
        });
    }

    fn go_to_start_step(&mut self, step: StartStep) {
        if self.obsidian.step != step {
            self.release_audition(&AuditionOwner::StartSketch);
            self.release_audition(&AuditionOwner::StartVoice);
            self.clear_start_hover();
            self.obsidian.sketch = None;
            self.obsidian.step = step;
        }
    }

    fn ink_stroke(&mut self, ui: &mut Ui) {
        let (_, rect) = ui.allocate_space(vec2(ui.available_width().min(252.), 36.));
        let response = ui.interact(rect, egui::Id::unique("start_ink"), Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Inktstreek"));
        let pointer = response.is_pointer_button_down_on();
        let ink_has_keyboard = ui
            .ctx()
            .memory(|m| m.focused().is_none_or(|id| id == response.id));
        let holding = self.obsidian.ink_down;
        let keyboard = ink_has_keyboard
            && self.editor_keys(ui.ctx())
            && ui.input(|i| {
                let touch = |key| {
                    if holding {
                        i.key_down(key)
                    } else {
                        // egui includes key repeats in key_pressed.
                        i.key_pressed(key) && i.events.iter().any(|event| {
                        matches!(
                            event,
                            egui::Event::Key { key: event_key, pressed: true, repeat: false, .. }
                                if *event_key == key
                        )
                    })
                    }
                };
                i.focused && !i.modifiers.any() && (touch(Key::Space) || touch(Key::Enter))
            });
        let now = Instant::now();
        let down = (pointer || keyboard) && !self.voice_mic.busy();
        let was_down = std::mem::replace(&mut self.obsidian.ink_down, down);
        if down && !was_down {
            let overlap = self.audition.is(&AuditionOwner::StartSketch)
                || self
                    .obsidian
                    .last_lift
                    .is_some_and(|lift| now.duration_since(lift) < Duration::from_millis(165));
            self.claim_audition(AuditionOwner::StartInk);
            self.obsidian.ink = Some((now, overlap));
            let mut touch = render_knock_release_preview(0.025, true, 174.61, 0.27);
            touch.truncate(2400);
            self.audition_oneshot(AuditionOwner::StartInk, touch.into());
        } else if !down && let Some((start, overlap)) = self.obsidian.ink.take() {
            self.obsidian.last_lift = Some(now);
            if ui.input(|i| i.focused) {
                let hold = now.duration_since(start).as_secs_f32().clamp(0.025, 4.);
                let frames =
                    render_knock_release_preview(hold, overlap || hold < 0.12, 174.61, 0.27);
                // Contact was heard at the moment of touch. Start again at the release edge.
                let edge = (hold * nada_core::SAMPLE_RATE as f32).round() as usize;
                self.audition_oneshot(
                    AuditionOwner::StartInk,
                    Arc::from(&frames[edge.saturating_sub(300)..]),
                );
            }
        }
        if response.clicked_by(egui::PointerButton::Primary)
            && !down
            && !was_down
            && self.obsidian.last_lift != Some(now)
        {
            self.obsidian.last_lift = Some(now);
            let frames = render_knock_release_preview(0.025, true, 174.61, 0.27);
            self.audition_oneshot(AuditionOwner::StartInk, frames.into());
        }
        let color = if down {
            GOLD
        } else if response.hovered() || response.has_focus() {
            BONE
        } else {
            MUTED
        };
        let points = |start: usize, end: usize| {
            (start..=end)
                .map(|i| {
                    let t = i as f32 / 60.;
                    pos2(
                        rect.left() + 3. + t * (rect.width() - 6.),
                        rect.center().y + (t * 7.1).sin() * (7. + 3. * t) - t * 3.,
                    )
                })
                .collect()
        };
        for (start, end, width) in [(0, 9, 1.4), (9, 46, 3.2), (46, 60, 1.4)] {
            ui.painter().add(egui::Shape::line(
                points(start, end),
                Stroke::new(width, color),
            ));
        }
        let label = ui.label(
            RichText::new("Houd ingedrukt en laat los — zo klinkt je eerste toon.")
                .color(MUTED)
                .italics(),
        );
        for response in [&response, &label] {
            self.note_hover(response, "Inktstreek", "Raak hout aan en laat het los. Laat je het rustig los, dan opent de klank zich. Een snelle aanraking dempt de resonantie.", Some("Houd de muis, Spatie of Enter ingedrukt en laat los."));
        }
    }

    fn story_box(&mut self, ui: &mut Ui) {
        let heading = ui.label(strong("Waar begint je stuk?", 25.));
        ui.add_space(4.);
        let story = ui
            .add(
                TextEdit::multiline(&mut self.obsidian.story)
                    .id(egui::Id::unique("obsidian_story"))
                    .desired_width(f32::INFINITY)
                    .desired_rows(4)
                    .margin(egui::Margin::same(10))
                    .hint_text("Een gevoel, een scène, een herinnering, iets dat wringt."),
            )
            .labelled_by(heading.id);
        self.note_hover(
            &story,
            "Verhaal",
            "Je eigen woorden reizen mee met het stuk. Agent Nada kan er vragen over stellen.",
            None,
        );
        self.voice_mic_button(
            ui,
            VoiceTarget::StartSeed,
            "Neurie of spreek je begin",
            "Je eerste stem",
            "Neem een gedachte of melodie op en hoor hoe die de eerste partij van je stuk vormt.",
        );
        if let Some(seed) = &self.obsidian.voice_seed {
            let seconds = seed.seconds;
            ui.horizontal_wrapped(|ui| {
                ui.label(small(format!("Stem · {seconds:.1}s")));
                self.start_voice_preview(ui, RichText::new("Luister naar je stem"));
                if ui.link("Wis stem").clicked() {
                    self.release_audition(&AuditionOwner::StartVoice);
                    self.obsidian.voice_seed = None;
                }
            });
        }
        if let Some(path) = &self.obsidian.pending_image {
            let name = format!(
                "Beeld voor Painting Walk · {}",
                path.file_name().unwrap_or_default().to_string_lossy()
            );
            ui.horizontal_wrapped(|ui| {
                ui.label(small(name));
                if ui.link("Verwijder beeld").clicked() {
                    self.obsidian.pending_image = None;
                }
            });
        }
        ui.add_space(6.);
        ui.horizontal_wrapped(|ui| {
            if action(ui, "Verder naar eerste klank →", true).clicked() {
                self.go_to_start_step(StartStep::Sound);
            }
            if ui.link(small("Sla over naar werkplek →")).clicked() {
                self.go_to_start_step(StartStep::Workspace);
            }
        });
    }

    fn sound_step(&mut self, ui: &mut Ui) {
        self.sound_story_anchor(ui);
        let turn = self.obsidian.conversation.question();
        let heading = ui.label(strong(
            format!("Eerste klank · vraag {} van {}", turn + 1, QUESTIONS.len()),
            25.,
        ));
        self.note_hover(&heading, "Eerste klank", "Kies drie klankrichtingen of antwoord in je eigen woorden. Je krijgt een speelbaar begin voor je stuk.", Some("Wijs een voorstel aan om vier seconden te luisteren."));
        ui.add_space(4.);
        ui.label(RichText::new(QUESTIONS[turn]).size(17.));
        let mut hovered = None;
        let mut selected = None;
        let prior = self
            .obsidian
            .conversation
            .answers
            .get(turn)
            .map(|(index, _)| *index);
        for (index, label) in SUGGESTIONS[turn].iter().copied().enumerate() {
            let choice = if prior == Some(index) {
                RichText::new(label).strong().color(GOLD)
            } else {
                RichText::new(label)
            };
            let link = ui.link(choice);
            self.note_hover(
                &link,
                label,
                "Je hoort een korte speelbare schets. Kies de richting die past bij je verhaal.",
                None,
            );
            if link.hovered() {
                hovered = Some(index);
            }
            if link.clicked() {
                selected = Some((index, label.to_owned()));
            }
        }
        if self.obsidian.step == StartStep::Sound
            && self.obsidian.ink.is_none()
            && !self.voice_mic.busy()
        {
            self.start_hover_sketch(ui.ctx(), hovered);
        }
        ui.add_space(4.);
        ui.horizontal(|ui| {
            let answer = ui.add(TextEdit::singleline(&mut self.obsidian.input)
                .id(egui::Id::unique("obsidian_answer"))
                .desired_width((ui.available_width() - 70.).max(0.))
                .hint_text("Of antwoord in je eigen woorden…"));
            self.note_hover(&answer, "Eigen antwoord", "Noem bijvoorbeeld een materiaal, beweging of gevoel. Je woorden helpen het stuk vorm te geven.", None);
            if (ui.link("Kies →").clicked() || answer.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)))
                && !self.obsidian.input.trim().is_empty()
            {
                let words = std::mem::take(&mut self.obsidian.input);
                if crate::agent_nada::looks_like_agent_intent(&words) {
                    if !self.ask_agent_nada(ui.ctx(), words.clone()) {
                        self.obsidian.input = words;
                    }
                } else {
                    selected = Some((free_choice(turn, &words), words));
                }
            }
        });
        if let Some((choice, words)) = selected {
            self.release_audition(&AuditionOwner::StartSketch);
            self.clear_start_hover();
            self.obsidian.conversation.adopt(choice, words);
            self.obsidian.sketch = None;
            self.obsidian.input.clear();
            if self.obsidian.conversation.turn() == QUESTIONS.len() {
                self.go_to_start_step(StartStep::Workspace);
            }
        }
    }

    fn sound_story_anchor(&mut self, ui: &mut Ui) {
        let story = self.obsidian.story.trim();
        let preview = story.lines().next().map(|line| {
            let mut chars = line.chars();
            let mut excerpt: String = chars.by_ref().take(38).collect();
            if chars.next().is_some() || line.len() < story.len() {
                excerpt.push('…');
            }
            excerpt
        });
        ui.horizontal_wrapped(|ui| {
            if ui.link(small("← Terug naar verhaal")).clicked() {
                self.go_to_start_step(StartStep::Story);
            }
            if let Some(excerpt) = preview {
                ui.label(small(excerpt).italics());
                if ui.link(small("Lees mijn verhaal")).clicked() {
                    self.ask_agent_nada(ui.ctx(), "Wat zou goed klinken bij mijn verhaal?".into());
                }
            }
            if let Some(seed) = &self.obsidian.voice_seed {
                let label = small(format!("Stem · {:.1}s", seed.seconds));
                self.start_voice_preview(ui, label);
            }
        });
    }

    fn start_voice_preview(&mut self, ui: &mut Ui, label: RichText) {
        let Some(seed) = &self.obsidian.voice_seed else {
            return;
        };
        let owner = AuditionOwner::StartVoice;
        let playing = self.audition.is(&owner);
        let label = if playing { small("Stop stem") } else { label };
        if ui
            .add_enabled(
                !self.voice_mic.busy() && !self.start_ink_held(),
                egui::Link::new(label),
            )
            .clicked()
        {
            if playing {
                self.release_audition(&owner);
            } else {
                self.audition_oneshot(owner, seed.playback.clone());
            }
        }
    }

    fn workspace_step(&mut self, ui: &mut Ui) {
        ui.label(strong("Je begin staat klaar. Kies je werkplek", 25.));
        ui.add_space(4.);
        Frame::new()
            .fill(PANEL)
            .stroke(Stroke::new(1., SOFT_LINE))
            .inner_margin(10)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                for (glyph, title, description, mode) in [
                    (
                        Glyph::Guide,
                        "Guide",
                        "Stap voor stap opbouwen, van eerste idee tot compleet nummer.",
                        LaunchMode::StoryGuide,
                    ),
                    (
                        Glyph::Kweek,
                        "Kweek",
                        "Spelen en kruisen met ritmes, klanken en beelden.",
                        LaunchMode::StoryKweek,
                    ),
                    (
                        Glyph::Studio,
                        "Studio",
                        "Volledige DAW met tracks, mixer, devices en automatisering.",
                        LaunchMode::StoryStudio,
                    ),
                ] {
                    if mode != LaunchMode::StoryGuide {
                        ui.separator();
                    }
                    let button = ui
                        .add_enabled_ui(self.can_launch_story(), |ui| {
                            glyphs::button(ui, glyph, title, false, 0.)
                        })
                        .inner;
                    ui.label(small(description));
                    if button.clicked() {
                        self.launch_start_workspace(mode);
                    }
                }
            });
        if ui.link(small("← Opnieuw kiezen")).clicked() {
            self.obsidian.conversation = StartConversation::default();
            self.obsidian.input.clear();
            self.go_to_start_step(StartStep::Sound);
        }
    }

    fn launch_start_workspace(&mut self, mode: LaunchMode) {
        let seed = self.obsidian.voice_seed.as_ref();
        if mode == LaunchMode::StoryKweek
            && self.obsidian.story.trim().is_empty()
            && self.obsidian.conversation.turn() == 0
            && seed.is_none()
        {
            self.switch_main_mode(MainMode::Kweek);
        } else {
            let project =
                self.obsidian
                    .conversation
                    .project_with_voice(&self.obsidian.story, None, seed);
            self.launch_story(Box::new(project), mode, seed.map(|seed| seed.wav.clone()));
        }
    }

    pub(crate) fn can_launch_story(&self) -> bool {
        !self.obsidian.creating && !self.voice_mic.busy()
    }

    pub(crate) fn launch_story(
        &mut self,
        project: Box<Project>,
        mode: LaunchMode,
        voice: Option<Arc<[u8]>>,
    ) {
        self.stop_all_auditions();
        self.obsidian.creating = true;
        self.send(Command::NewStory(project, mode, voice));
    }

    fn start_hover_sketch(&mut self, ctx: &Context, hovered: Option<usize>) {
        if hovered != self.obsidian.hover.map(|(index, _)| index) {
            self.release_audition(&AuditionOwner::StartSketch);
            self.clear_start_hover();
            self.obsidian.hover = hovered.map(|index| (index, Instant::now()));
        }
        let Some((index, since)) = self.obsidian.hover else {
            return;
        };
        let delay = Duration::from_millis(180);
        if since.elapsed() < delay {
            ctx.request_repaint_after(delay.saturating_sub(since.elapsed()));
        } else if self.obsidian.requested != Some(index) && self.obsidian.sketch.is_none() {
            let draft = self
                .obsidian
                .conversation
                .project(&self.obsidian.story, Some(index));
            self.claim_audition(AuditionOwner::StartSketch);
            self.obsidian.requested = Some(index);
            self.obsidian.sketch = Some((index, sketch(ctx, None, draft)));
        }
        if let Some((requested, job)) = &self.obsidian.sketch
            && let result @ (Ok(_) | Err(TryRecvError::Disconnected)) = job.try_recv()
        {
            if *requested == index
                && self.obsidian.requested == Some(index)
                && self.audition.is(&AuditionOwner::StartSketch)
            {
                if let Ok(Ok(frames)) = result {
                    self.audition_oneshot(AuditionOwner::StartSketch, frames);
                } else {
                    self.release_audition(&AuditionOwner::StartSketch);
                }
            }
            self.obsidian.sketch = None;
            ctx.request_repaint();
        }
    }

    pub(crate) fn clear_start_hover(&mut self) {
        self.obsidian.hover = None;
        self.obsidian.requested = None;
    }

    /// A stopped hover preview can be retriggered once the pointer enters a choice again.
    pub(crate) fn cancel_start_sketch(&mut self) {
        self.obsidian.requested = self.obsidian.hover.map(|(index, _)| index);
    }

    pub(crate) fn start_ink_held(&self) -> bool {
        self.obsidian.ink.is_some()
    }

    pub(crate) fn cancel_start_ink(&mut self) {
        self.obsidian.ink = None;
    }

    pub(crate) fn reset_start_audio(&mut self) {
        self.clear_start_hover();
        self.cancel_start_ink();
        self.obsidian.ink_down = false;
        self.obsidian.sketch = None;
    }

    pub(crate) fn start_create_failed(&mut self) {
        self.obsidian.creating = false;
    }

    fn start_project_links(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui.link("Open een project…").clicked() {
                self.project_dialog(crate::panels::ProjectAction::Open);
            }
            ui.separator();
            ui.menu_button(RichText::new("Recent").color(MUTED), |ui| {
                if self.prefs.recent.is_empty() {
                    ui.label(small("Nog geen projecten"));
                }
                for path in &self.prefs.recent {
                    if ui
                        .link(path.file_name().unwrap_or_default().to_string_lossy())
                        .clicked()
                    {
                        self.open_document(path.clone());
                        ui.close();
                        break;
                    }
                }
            });
            ui.separator();
            ui.menu_button(RichText::new("Voorbeelden").color(MUTED), |ui| {
                for (label, command) in [
                    ("First Light", Command::Example),
                    ("Chimera", Command::SeedChimera(None)),
                ] {
                    if ui.link(label).clicked() {
                        self.send(command);
                        ui.close();
                    }
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_opens_on_story_with_only_its_controls() {
        use crate::test_ui::{TestUi, text_rect, text_rects};
        let mut ui = TestUi::new();
        let frame = ui.draw(vec![]);
        for label in [
            "Waar begint je stuk?",
            "Neurie of spreek je begin",
            "Verder naar eerste klank →",
            "Sla over naar werkplek →",
        ] {
            text_rect(&frame, label);
        }
        for label in [
            QUESTIONS[0],
            "Kies →",
            "Guide",
            "Kweek",
            "Studio",
            "Naar Kweek",
        ] {
            assert!(text_rects(&frame, label).is_empty(), "{label}");
        }
        assert!(
            ui.ctx
                .read_response(egui::Id::unique("obsidian_story"))
                .is_some()
        );
        assert!(
            ui.ctx
                .read_response(egui::Id::unique("obsidian_answer"))
                .is_none()
        );
    }

    #[test]
    fn submitting_the_start_answer_does_not_start_ink_while_enter_is_held() {
        let mut ui = crate::test_ui::TestUi::new();
        let enter = |pressed, repeat| egui::Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed,
            repeat,
            modifiers: Modifiers::NONE,
        };
        click_text(&mut ui, "Verder naar eerste klank →");
        ui.studio.obsidian.input = "Wind".into();
        ui.draw(vec![]);
        ui.ctx
            .memory_mut(|m| m.request_focus(egui::Id::unique("obsidian_answer")));
        ui.draw(vec![enter(true, false)]);
        assert_eq!(ui.studio.obsidian.conversation.turn(), 1);

        ui.draw(vec![]);
        assert!(ui.studio.obsidian.ink.is_none());
        ui.draw(vec![enter(true, true)]);
        assert!(ui.studio.obsidian.ink.is_none());

        ui.draw(vec![enter(false, false)]);
        ui.draw(vec![enter(true, false)]);
        assert!(ui.studio.obsidian.ink.is_some());
        ui.draw(vec![]);
        assert!(ui.studio.obsidian.ink.is_some());
        ui.draw(vec![enter(false, false)]);
        assert!(ui.studio.obsidian.ink.is_none());
    }

    #[test]
    fn passing_over_start_choices_during_voice_capture_never_starts_a_preview() {
        use crate::test_ui::{TestUi, text_rect};
        let mut ui = TestUi::new();
        let frame = ui.draw(vec![]);
        ui.click(text_rect(&frame, "Neurie of spreek je begin").center());
        assert!(ui.studio.voice_mic.busy());
        click_text(&mut ui, "Verder naar eerste klank →");
        let frame = ui.draw(vec![]);
        let choice = text_rect(&frame, SUGGESTIONS[0][0]).center();
        ui.draw(vec![egui::Event::PointerMoved(choice)]);
        ui.studio.obsidian.hover = Some((0, Instant::now() - Duration::from_secs(1)));
        ui.draw(vec![]);
        assert!(ui.studio.obsidian.sketch.is_none());
        assert!(!ui.studio.audition.is(&AuditionOwner::StartSketch));

        ui.audio_events
            .send(crate::AudioEvent::CaptureFailed("Test".into()))
            .unwrap();
        ui.draw(vec![]);
        assert!(ui.studio.audition.is(&AuditionOwner::StartSketch));
    }

    #[test]
    fn start_page_clicks_reach_guide_with_the_entered_story_and_three_choices() {
        use crate::test_ui::{TestUi, text_rect, text_rects};
        let mut ui = TestUi::new();
        ui.draw(vec![]);
        let ink = ui.ctx.read_response(egui::Id::unique("start_ink")).unwrap();
        ui.click(ink.rect.center());
        assert!(
            ui.audio
                .try_iter()
                .any(|command| matches!(command, AudioCommand::Audition(Some(_))))
        );

        let story = "Wind tegen het raam, licht onder de deur.";
        let field = ui
            .ctx
            .read_response(egui::Id::unique("obsidian_story"))
            .unwrap();
        ui.click(field.rect.center());
        ui.draw(vec![egui::Event::Text(story.into())]);
        click_text(&mut ui, "Verder naar eerste klank →");

        for (turn, question) in QUESTIONS.iter().enumerate() {
            let frame = ui.draw(vec![]);
            text_rect(&frame, &format!("Eerste klank · vraag {} van 3", turn + 1));
            text_rect(&frame, question);
            text_rect(&frame, "Lees mijn verhaal");
            assert!(text_rects(&frame, "Neurie of spreek je begin").is_empty());
            assert!(text_rects(&frame, "Guide").is_empty());
            for other in QUESTIONS.iter().filter(|other| *other != question) {
                assert!(text_rects(&frame, other).is_empty(), "{other}");
            }
            ui.click(text_rect(&frame, SUGGESTIONS[turn][1]).center());
        }

        let frame = ui.draw(vec![]);
        let guide = text_rect(&frame, "Guide");
        let kweek = text_rect(&frame, "Kweek");
        let studio = text_rect(&frame, "Studio");
        assert!((guide.left() - kweek.left()).abs() < 3.);
        assert!((kweek.left() - studio.left()).abs() < 3.);
        assert!(guide.bottom() < kweek.top() && kweek.bottom() < studio.top());
        assert!(text_rects(&frame, "Kies →").is_empty());
        assert!(text_rects(&frame, "Naar Kweek").is_empty());
        ui.click(guide.center());
        let Command::NewStory(project, LaunchMode::StoryGuide, None) =
            ui.commands.try_recv().unwrap()
        else {
            panic!("Guide must create a story project");
        };
        assert_eq!(project.story.as_deref(), Some(story));
        assert_eq!(project.tempo_bpm, 119.);
        project.validate().unwrap();
    }

    #[test]
    fn breadcrumb_and_reset_keep_the_story_and_let_the_musician_jump_between_steps() {
        let mut ui = crate::test_ui::TestUi::new();
        ui.studio.obsidian.story = "Een licht in de verte.".into();
        click_text(&mut ui, "2. Eerste klank");
        click_text(&mut ui, SUGGESTIONS[0][1]);
        click_text(&mut ui, "← Terug naar verhaal");
        assert_eq!(ui.studio.obsidian.step, StartStep::Story);
        click_text(&mut ui, "3. Werkplek");
        click_text(&mut ui, "2. Eerste klank");
        assert_eq!(ui.studio.obsidian.conversation.turn(), 1);
        click_text(&mut ui, SUGGESTIONS[1][1]);
        click_text(&mut ui, SUGGESTIONS[2][1]);

        click_text(&mut ui, "2. Eerste klank");
        click_text(&mut ui, SUGGESTIONS[2][2]);
        assert_eq!(ui.studio.obsidian.step, StartStep::Workspace);
        assert_eq!(ui.studio.obsidian.conversation.turn(), 3);
        assert_eq!(ui.studio.obsidian.conversation.choice(2, None), 2);
        click_text(&mut ui, "← Opnieuw kiezen");
        assert_eq!(ui.studio.obsidian.step, StartStep::Sound);
        assert_eq!(ui.studio.obsidian.conversation.turn(), 0);
        click_text(&mut ui, "1. Verhaal");
        assert_eq!(ui.studio.obsidian.step, StartStep::Story);
        assert_eq!(ui.studio.obsidian.story, "Een licht in de verte.");
    }

    #[test]
    fn skipping_to_kweek_without_a_seed_does_not_create_a_project() {
        let mut ui = crate::test_ui::TestUi::new();
        click_text(&mut ui, "Sla over naar werkplek →");
        click_text(&mut ui, "Kweek");
        assert_eq!(ui.studio.main_mode, MainMode::Kweek);
        assert!(ui.studio.doc.is_none());
        assert!(ui.commands.try_recv().is_err());
    }

    #[test]
    fn a_story_or_a_single_sound_choice_is_enough_to_launch_kweek_with_a_project() {
        let story = "Een licht in de verte.";
        for (has_story, expected) in [(true, story), (false, SUGGESTIONS[0][1])] {
            let mut ui = crate::test_ui::TestUi::new();
            if has_story {
                ui.studio.obsidian.story = story.into();
            } else {
                click_text(&mut ui, "2. Eerste klank");
                click_text(&mut ui, SUGGESTIONS[0][1]);
            }
            click_text(&mut ui, "3. Werkplek");
            click_text(&mut ui, "Kweek");
            let Command::NewStory(project, LaunchMode::StoryKweek, None) =
                ui.commands.try_recv().unwrap()
            else {
                panic!("Kweek must create a project from a Start seed");
            };
            assert_eq!(project.story.as_deref(), Some(expected));
            assert!(!project.order.is_empty());
        }
    }

    #[test]
    fn the_start_file_row_opens_recent_projects_and_lists_both_examples() {
        use crate::test_ui::{TestUi, text_rect};
        let mut ui = TestUi::new();
        let recent = PathBuf::from("/tmp").join("Laatste stuk");
        ui.studio.prefs.recent.push(recent.clone());
        click_text(&mut ui, "Recent");
        click_text(&mut ui, "Laatste stuk");
        assert!(matches!(ui.commands.try_recv(), Ok(Command::Open(path)) if path == recent));
        click_text(&mut ui, "Voorbeelden");
        let frame = ui.draw(vec![]);
        text_rect(&frame, "First Light");
        text_rect(&frame, "Chimera");
    }

    fn click_text(ui: &mut crate::test_ui::TestUi, label: &str) {
        let frame = ui.draw(vec![]);
        ui.click(crate::test_ui::text_rect(&frame, label).center());
    }

    #[test]
    fn sound_answers_make_a_playable_project_with_story() {
        let mut conversation = StartConversation::default();
        for (turn, (choice, words)) in [
            (1, "Adem innig"),
            (0, "Onregelmatige dans"),
            (2, "Een open vraag"),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(conversation.turn(), turn);
            conversation.adopt(choice, words.into());
        }
        assert_eq!(conversation.turn(), 3);
        assert_eq!(free_choice(0, "glas"), 2);
        let project = conversation.project("Spoken in de mist.\nIets warms aan de rand.", None);
        let parsed = Project::parse(&project.to_text().unwrap()).unwrap();
        assert_eq!(
            parsed.story.as_deref(),
            Some("Spoken in de mist.\nIets warms aan de rand.")
        );
        assert_eq!(
            parsed.tracks[&parsed.order[0]]
                .instrument
                .as_ref()
                .unwrap()
                .kind,
            "bansuri"
        );
        assert!(nada_core::Engine::prepare(&parsed, std::path::Path::new("."), None).is_ok());
        assert!(
            conversation
                .project("", None)
                .story
                .unwrap()
                .contains("Een open vraag")
        );
    }
}
