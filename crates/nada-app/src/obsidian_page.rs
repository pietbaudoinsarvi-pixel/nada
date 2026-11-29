use super::*;
use crate::creative_preview::{SketchJob, sketch};
use egui::{Color32, Frame, RichText, ScrollArea, Sense, Stroke, TextEdit, pos2};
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

    fn adopt(&mut self, choice: usize, words: String) {
        if self.turn() < QUESTIONS.len() && !words.trim().is_empty() {
            self.answers.push((choice, words.trim().to_owned()));
        }
    }

    fn choice(&self, turn: usize, next: Option<usize>) -> usize {
        self.answers
            .get(turn)
            .map(|(i, _)| *i)
            .or(next.filter(|_| turn == self.turn()))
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
        build_crafted_track(&mut project, &self.spec(next));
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

struct AdviceJob {
    result: Receiver<Result<String, String>>,
    cancel: Arc<AtomicBool>,
    margin: bool,
}

#[derive(Default)]
pub(crate) struct ObsidianState {
    story: String,
    input: String,
    conversation: StartConversation,
    cloud_lines: Option<[String; 4]>,
    advice: Option<AdviceJob>,
    pub agent_reply: Option<String>,
    pub pending_image: Option<PathBuf>,
    ink: Option<(Instant, bool)>,
    last_lift: Option<Instant>,
    hover: Option<(usize, Instant)>,
    requested: Option<usize>,
    sketch: Option<(usize, SketchJob)>,
    sketch_playing: bool,
    creating: bool,
}

impl ObsidianState {
    pub fn crafted_spec(&self) -> SoundCraftSpec {
        self.conversation.spec(None)
    }

    pub fn agent_busy(&self) -> bool {
        self.advice.as_ref().is_some_and(|job| !job.margin)
    }

    pub fn cancel_agent(&mut self) {
        if let Some(job) = self.advice.take() {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }
}

fn advice_lines(answer: &str) -> Option<[String; 4]> {
    let lines: Vec<_> = answer
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if lines.len() != 4
        || lines[0].chars().count() > 152
        || lines[1..].iter().any(|line| line.chars().count() > 84)
    {
        return None;
    }
    Some(std::array::from_fn(|i| {
        lines[i].trim_start_matches(['-', '*', '#', ' ']).to_owned()
    }))
}

impl Studio {
    pub(crate) fn obsidian_page(&mut self, ui: &mut Ui) -> f32 {
        self.poll_start_advice();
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
        let width = (ui.available_width() - 96.).clamp(400., 1050.);
        let mut links_top = ui.clip_rect().bottom();
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(38.);
                    ui.allocate_ui_with_layout(
                        vec2(width, 0.),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.spacing_mut().item_spacing = vec2(12., 12.);
                            self.ink_stroke(ui);
                            ui.add_space(28.);
                            if width >= 750. {
                                ui.columns(2, |columns| {
                                    self.story_box(&mut columns[0]);
                                    self.socratic_margin(&mut columns[1]);
                                });
                            } else {
                                self.story_box(ui);
                                ui.add_space(18.);
                                self.socratic_margin(ui);
                            }
                            ui.add_space(36.);
                            let links = self.start_project_links(ui);
                            if links.intersects(ui.clip_rect()) {
                                links_top = links.top().max(ui.clip_rect().top());
                            }
                        },
                    );
                    ui.add_space(28.);
                });
            });
        links_top
    }

    fn ink_stroke(&mut self, ui: &mut Ui) {
        let (rect, response) = ui.allocate_exact_size(vec2(300., 52.), Sense::click_and_drag());
        let pointer = response.is_pointer_button_down_on();
        let enter_on_ink = ui
            .ctx()
            .memory(|m| m.focused().is_none_or(|id| id == response.id));
        let holding = self.obsidian.ink.is_some();
        let keyboard = self.editor_keys(ui.ctx())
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
                i.focused
                    && !i.modifiers.any()
                    && (touch(Key::Space) || touch(Key::Enter) && enter_on_ink)
            })
            && !self.agent_open;
        let now = Instant::now();
        let down = pointer || keyboard;
        if down && self.obsidian.ink.is_none() {
            let overlap = self.obsidian.sketch_playing
                || self
                    .obsidian
                    .last_lift
                    .is_some_and(|lift| now.duration_since(lift) < Duration::from_millis(165));
            self.stop_start_sketch();
            self.obsidian.ink = Some((now, overlap));
            let mut touch = render_knock_release_preview(0.025, true, 174.61, 0.27);
            touch.truncate(2400);
            self.audio(AudioCommand::Audition(Some(touch.into())));
        } else if !down && let Some((start, overlap)) = self.obsidian.ink.take() {
            self.obsidian.last_lift = Some(now);
            if ui.input(|i| i.focused) {
                let hold = now.duration_since(start).as_secs_f32().clamp(0.025, 4.);
                let frames =
                    render_knock_release_preview(hold, overlap || hold < 0.12, 174.61, 0.27);
                // Contact was heard at the moment of touch. Start again at the release edge.
                let edge = (hold * nada_core::SAMPLE_RATE as f32).round() as usize;
                self.audio(AudioCommand::Audition(Some(Arc::from(
                    &frames[edge.saturating_sub(300)..],
                ))));
            }
        }
        if response.clicked_by(egui::PointerButton::Primary)
            && !down
            && self.obsidian.last_lift != Some(now)
        {
            self.stop_start_sketch();
            self.obsidian.last_lift = Some(now);
            let frames = render_knock_release_preview(0.025, true, 174.61, 0.27);
            self.audio(AudioCommand::Audition(Some(frames.into())));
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
            RichText::new("Lift when you want it to sing")
                .color(MUTED)
                .italics(),
        );
        for response in [&response, &label] {
            self.note_hover(response, "Inktstreek", "Raak hout aan en laat het los. Laat je het rustig los, dan opent de klank zich. Een snelle aanraking dempt de resonantie.", Some("Houd de muis, Spatie of Enter ingedrukt en laat los."));
        }
    }

    fn story_box(&mut self, ui: &mut Ui) {
        ui.label(strong("Verhaal", 27.));
        Frame::new().fill(Color32::from_rgb(28, 25, 24)).stroke(Stroke::new(1., SOFT_LINE))
            .inner_margin(14).show(ui, |ui| {
                let story = ui.add(TextEdit::multiline(&mut self.obsidian.story)
                    .id(egui::Id::unique("obsidian_story"))
                    .frame(Frame::NONE).desired_width(f32::INFINITY).desired_rows(9)
                    .hint_text("Een gevoel, een scène, een herinnering, iets dat wringt. Schrijf zo kort of zo lang als je wilt."));
                self.note_hover(&story, "Verhaal", "Je eigen woorden reizen mee met het stuk. Agent Nada kan er vragen over stellen.", None);
            });
        if let Some(path) = &self.obsidian.pending_image {
            ui.label(small(format!(
                "Beeld voor Painting Walk · {}",
                path.file_name().unwrap_or_default().to_string_lossy()
            )));
            if ui.link("Verwijder beeld").clicked() {
                self.obsidian.pending_image = None;
            }
        }
    }

    fn socratic_margin(&mut self, ui: &mut Ui) {
        let heading = ui.label(strong("Agent Nada", 21.));
        self.note_hover(&heading, "Agent Nada", "Kies drie klankrichtingen of antwoord in je eigen woorden. Je krijgt een speelbaar begin voor je stuk.", Some("Wijs een voorstel aan om vier seconden te luisteren."));
        let turn = self.obsidian.conversation.turn();
        if turn == QUESTIONS.len() {
            ui.label(
                RichText::new("Je eerste klank staat klaar. Waar wil je verder?").color(MUTED),
            );
            ui.horizontal_wrapped(|ui| {
                for (label, mode) in [
                    ("Naar Guide →", LaunchMode::StoryGuide),
                    ("Naar Studio →", LaunchMode::StoryStudio),
                ] {
                    if ui
                        .add_enabled(!self.obsidian.creating, egui::Link::new(label))
                        .clicked()
                    {
                        self.stop_start_sketch();
                        self.obsidian.cancel_agent();
                        self.obsidian.creating = true;
                        let project = self
                            .obsidian
                            .conversation
                            .project(&self.obsidian.story, None);
                        self.send(Command::NewStory(Box::new(project), mode));
                    }
                }
            });
            if ui.link("Opnieuw kiezen").clicked() {
                self.obsidian.conversation = StartConversation::default();
            }
            return;
        }
        let lines = self.obsidian.cloud_lines.clone();
        ui.label(
            RichText::new(
                lines
                    .as_ref()
                    .map_or(QUESTIONS[turn], |lines| lines[0].as_str()),
            )
            .size(17.),
        );
        let mut hovered = None;
        let mut selected = None;
        for (index, fallback) in SUGGESTIONS[turn].iter().enumerate() {
            let label = lines
                .as_ref()
                .map_or(*fallback, |lines| lines[index + 1].as_str());
            let link = ui.link(label);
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
        if self.obsidian.ink.is_none() {
            self.start_hover_sketch(ui.ctx(), hovered);
        }
        ui.horizontal(|ui| {
            let answer = ui.add(TextEdit::singleline(&mut self.obsidian.input)
                .id(egui::Id::unique("obsidian_answer"))
                .desired_width((ui.available_width() - 70.).max(100.))
                .hint_text("Of antwoord in je eigen woorden…"));
            self.note_hover(&answer, "Eigen antwoord", "Noem bijvoorbeeld een materiaal, beweging of gevoel. Je woorden helpen het stuk vorm te geven.", None);
            if (ui.link("Kies →").clicked() || answer.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)))
                && !self.obsidian.input.trim().is_empty()
            {
                let words = std::mem::take(&mut self.obsidian.input);
                selected = Some((free_choice(turn, &words), words));
            }
        });
        if let Some((choice, words)) = selected {
            self.stop_start_sketch();
            self.obsidian.conversation.adopt(choice, words);
            self.obsidian.sketch = None;
            self.obsidian.input.clear();
            self.obsidian.cloud_lines = None;
            self.obsidian.cancel_agent();
            self.request_margin(ui.ctx());
        } else if turn == 0
            && !self.obsidian.story.trim().is_empty()
            && self.obsidian.advice.is_none()
            && ui.link("Lees mijn verhaal").clicked()
        {
            self.request_margin(ui.ctx());
        }
    }

    fn request_margin(&mut self, ctx: &Context) {
        let turn = self.obsidian.conversation.turn();
        if turn >= QUESTIONS.len() {
            return;
        }
        let [a, b, c] = SUGGESTIONS[turn];
        let question = QUESTIONS[turn];
        let answers = self
            .obsidian
            .conversation
            .answers
            .iter()
            .map(|(_, words)| words.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let prompt = format!(
            "Je bent Agent Nada in de marge van een muziekstuk. Geef alleen vier korte Nederlandse regels zonder nummering, opmaak of persoonsnamen. Stel eerst één warme, concrete vraag met dezelfde bedoeling als: {question} Geef vervolgens precies drie speelbare voorstellen, in deze volgorde en muzikaal trouw aan de drie ankers: {a}; {b}; {c}. Schrijf alleen advies, wijzig het project niet.\nEerdere antwoorden:\n{answers}"
        );
        self.start_advice(ctx, prompt, true);
    }

    pub(crate) fn ask_from_obsidian(&mut self, ctx: &Context) {
        let prompt = std::mem::take(&mut self.prompt);
        self.obsidian.agent_reply = self
            .last_hover_info
            .as_ref()
            .filter(|info| prompt.contains(&info.title))
            .map(|info| info.body.clone())
            .or_else(|| {
                QUESTIONS
                    .get(self.obsidian.conversation.turn())
                    .map(|text| (*text).to_owned())
            })
            .or_else(|| {
                Some(
                    "Luister naar de eerste frase. Welke toon zou je langer willen vasthouden?"
                        .into(),
                )
            });
        self.start_advice(ctx, format!("Antwoord als Agent Nada in eenvoudig Nederlands en geef één concreet luisterexperiment. Geef alleen advies, wijzig niets.\n{prompt}"), false);
    }

    fn start_advice(&mut self, ctx: &Context, prompt: String, margin: bool) {
        let Ok(provider) = self.prefs.provider.parse::<nada_agent::Provider>() else {
            return;
        };
        self.obsidian.cancel_agent();
        let cancel = Arc::new(AtomicBool::new(false));
        let project = self
            .obsidian
            .conversation
            .project(&self.obsidian.story, None);
        let result = crate::cloud::start_advice(
            ctx.clone(),
            project,
            prompt,
            provider,
            self.prefs.clone(),
            cancel.clone(),
        );
        self.obsidian.advice = Some(AdviceJob {
            result,
            cancel,
            margin,
        });
    }

    pub(crate) fn poll_start_advice(&mut self) {
        let Some(job) = &self.obsidian.advice else {
            return;
        };
        if let result @ (Ok(_) | Err(TryRecvError::Disconnected)) = job.result.try_recv() {
            let margin = job.margin;
            self.obsidian.advice = None;
            if let Ok(Ok(answer)) = result
                && !answer.trim().is_empty()
            {
                if margin {
                    self.obsidian.cloud_lines = advice_lines(&answer);
                } else {
                    self.obsidian.agent_reply = Some(answer);
                }
            }
        }
    }

    fn start_hover_sketch(&mut self, ctx: &Context, hovered: Option<usize>) {
        if hovered != self.obsidian.hover.map(|(index, _)| index) {
            self.stop_start_sketch();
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
            self.obsidian.requested = Some(index);
            self.obsidian.sketch = Some((index, sketch(ctx, None, draft)));
        }
        if let Some((requested, job)) = &self.obsidian.sketch
            && let result @ (Ok(_) | Err(TryRecvError::Disconnected)) = job.try_recv()
        {
            if *requested == index
                && self.obsidian.requested == Some(index)
                && let Ok(Ok(frames)) = result
            {
                self.audio(AudioCommand::Audition(Some(frames)));
                self.obsidian.sketch_playing = true;
            }
            self.obsidian.sketch = None;
            ctx.request_repaint();
        }
    }

    pub(crate) fn stop_start_sketch(&mut self) {
        self.obsidian.hover = None;
        self.obsidian.requested = None;
        if std::mem::take(&mut self.obsidian.sketch_playing) {
            self.audio(AudioCommand::Audition(None));
        }
    }

    pub(crate) fn reset_start_audio(&mut self) {
        self.stop_start_sketch();
        self.obsidian.ink = None;
        self.obsidian.sketch = None;
    }

    pub(crate) fn start_create_failed(&mut self) {
        self.obsidian.creating = false;
    }

    fn start_project_links(&mut self, ui: &mut Ui) -> egui::Rect {
        ui.horizontal_wrapped(|ui| {
            let kweek =
                crate::glyphs::button(ui, crate::glyphs::Glyph::Kweek, "Naar Kweek", false, 0.0);
            self.note_hover(
                &kweek,
                "Kweek",
                "Kruis muzikale lijnen of wandel door een beeld om een bewerkbare schets te maken.",
                None,
            );
            if kweek.clicked() {
                self.switch_main_mode(crate::MainMode::Kweek);
            }
            ui.separator();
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
                        self.send(Command::Open(path.clone()));
                        ui.close();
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
        })
        .response
        .rect
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn start_page_clicks_reach_the_guide_with_the_entered_story() {
        use egui::{Event as UiEvent, PointerButton, RawInput, Rect, Shape};
        use std::{collections::BTreeMap, sync::mpsc};

        fn text_positions(shape: &Shape, positions: &mut BTreeMap<String, egui::Pos2>) {
            match shape {
                Shape::Text(text) => {
                    // A hovered suggestion may also be the title of the floating Info View.
                    positions
                        .entry(text.galley.text().to_owned())
                        .or_insert_with(|| text.visual_bounding_rect().center());
                }
                Shape::Vec(shapes) => {
                    for shape in shapes {
                        text_positions(shape, positions);
                    }
                }
                _ => {}
            }
        }

        let ctx = Context::default();
        crate::theme::install(&ctx);
        let icon = ctx.load_texture(
            "test mark",
            egui::ColorImage::filled([1, 1], Color32::WHITE),
            egui::TextureOptions::NEAREST,
        );
        let (send, commands) = mpsc::channel();
        let (audio, audio_commands) = mpsc::channel();
        let mut studio =
            Studio::with_workers(icon, send, mpsc::channel().1, audio, mpsc::channel().1);
        studio.prefs.provider.clear();
        let mut frame = eframe::Frame::_new_kittest();
        let mut render = |studio: &mut Studio, events: Vec<UiEvent>| {
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1080., 620.))),
                    events,
                    ..Default::default()
                },
                |ui| eframe::App::ui(studio, ui, &mut frame),
            );
            let mut positions = BTreeMap::new();
            for shape in &output.shapes {
                text_positions(&shape.shape, &mut positions);
            }
            output.textures_delta.clear();
            positions
        };
        let button = |pos, pressed| UiEvent::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let at = pos2(205., 125.);
        render(&mut studio, vec![]);
        render(&mut studio, vec![UiEvent::PointerMoved(at)]);
        render(&mut studio, vec![button(at, true)]);
        render(&mut studio, vec![button(at, false)]);
        assert!(
            audio_commands
                .try_iter()
                .any(|command| matches!(command, AudioCommand::Audition(Some(_))))
        );

        let story = "Wind tegen het raam, licht onder de deur.";
        // Click the editorial hint to focus the actual multiline field.
        let positions = render(&mut studio, vec![]);
        let at = *positions
            .iter()
            .find(|(text, _)| text.starts_with("Een gevoel"))
            .unwrap()
            .1;
        render(&mut studio, vec![UiEvent::PointerMoved(at)]);
        render(&mut studio, vec![button(at, true)]);
        render(
            &mut studio,
            vec![button(at, false), UiEvent::Text(story.into())],
        );

        for suggestions in SUGGESTIONS {
            let positions = render(&mut studio, vec![]);
            let at = *positions.get(suggestions[1]).unwrap_or_else(|| {
                panic!(
                    "Expected {suggestions:?} at turn {}. Visible text: {:?}",
                    studio.obsidian.conversation.turn(),
                    positions.keys().collect::<Vec<_>>(),
                )
            });
            render(&mut studio, vec![UiEvent::PointerMoved(at)]);
            render(&mut studio, vec![button(at, true)]);
            render(&mut studio, vec![button(at, false)]);
        }
        let positions = render(&mut studio, vec![]);
        let at = positions["Naar Guide →"];
        render(&mut studio, vec![UiEvent::PointerMoved(at)]);
        render(&mut studio, vec![button(at, true)]);
        render(&mut studio, vec![button(at, false)]);
        let project = commands
            .try_iter()
            .find_map(|command| match command {
                Command::NewStory(project, LaunchMode::StoryGuide) => Some(project),
                _ => None,
            })
            .expect("the Guide link must create a project");
        assert_eq!(project.story.as_deref(), Some(story));
        assert_eq!(project.tempo_bpm, 119.);
        assert!(project.validate().is_ok());
    }

    #[test]
    fn offline_margin_turns_make_a_playable_project_with_story() {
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

    #[test]
    fn cloud_margin_requires_one_question_and_three_short_choices() {
        assert!(advice_lines("Luister.\nHout\nBamboe\nGlas").is_some());
        assert!(advice_lines("Luister.\nHout\nGlas").is_none());
    }
}
