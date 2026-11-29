use super::*;
use crate::{
    glyphs::{self, Glyph},
    voice_mic::{START_SOUND, VoiceSeed, VoiceTarget, apply_start_voice, voice_sound},
};
use egui::{RichText, ScrollArea, Sense, Stroke, TextEdit};
use nada_core::rigs::{SoundCraftSpec, build_crafted_note, build_crafted_track};

#[path = "start_sculptor.rs"]
pub(crate) mod sculptor;
use sculptor::{Sculptor, StartPreview};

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
    sculptor: Sculptor,
    sculptor_used: bool,
    family: usize,
    sounds_tab: bool,
    sculpt_tab: usize,
    preview: StartPreview,
    pub pending_image: Option<PathBuf>,
    creating: bool,
    pub(crate) voice_seed: Option<VoiceSeed>,
}

impl ObsidianState {
    pub(crate) fn step_label(&self) -> &'static str {
        match self.step {
            StartStep::Story => "Verhaal",
            StartStep::Sound => "Eerste klank",
            StartStep::Workspace => "Werkplek",
        }
    }
    pub fn crafted_spec(&self, project: &Project) -> SoundCraftSpec {
        let mut spec = self.sculptor.spec.clone();
        if project.sounds.contains_key(START_SOUND)
            && let Some(seed) = &self.voice_seed
        {
            apply_start_voice(project.tempo_bpm, seed, &mut spec);
        }
        spec
    }

    pub(crate) fn project(&self) -> Project {
        self.build_project(&self.sculptor, false, None)
    }

    fn build_project(&self, sculptor: &Sculptor, with_voice: bool, note: Option<u8>) -> Project {
        let mut project = Project {
            story: Some(self.story.clone()),
            tempo_bpm: sculptor.tempo,
            key: sculptor.key.into(),
            ..Project::default()
        };
        let mut spec = sculptor.spec.clone();
        if with_voice && let Some(seed) = &self.voice_seed {
            project
                .sounds
                .insert(START_SOUND.into(), voice_sound(START_SOUND));
            apply_start_voice(project.tempo_bpm, seed, &mut spec);
        }
        if let Some(pitch) = note {
            build_crafted_note(&mut project, &spec, pitch);
        } else {
            build_crafted_track(&mut project, &spec);
        }
        project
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
        const FILE_ROW_HEIGHT: f32 = 36.;
        const INFO_HEIGHT: f32 = 132.;
        const SOUND_ACTIONS_HEIGHT: f32 = 34.;

        let bounds = ui.available_rect_before_wrap();
        let step = self.obsidian.step;
        let max_width = if step == StartStep::Sound { 860. } else { 610. };
        let width = (bounds.width() - 48.).clamp(0., max_width);
        let compact = bounds.height() < 600.;
        let info_height = if !self.info_view {
            0.
        } else if step == StartStep::Sound && !compact {
            92.
        } else {
            INFO_HEIGHT
        };
        let sound_actions_height = if step == StartStep::Sound {
            SOUND_ACTIONS_HEIGHT
        } else {
            0.
        };
        let mut info_band = ui
            .vertical_centered(|ui| {
                ui.allocate_ui_with_layout(
                    vec2(width, bounds.height()),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(width);
                        ui.add_space(if compact || step == StartStep::Sound {
                            12.
                        } else {
                            32.
                        });
                        ui.scope(|ui| {
                            ui.spacing_mut().item_spacing = vec2(10., 6.);
                            self.start_breadcrumb(ui, step);
                        });
                        ui.add_space(6.);
                        if step == StartStep::Sound {
                            ui.add_enabled_ui(!self.obsidian.creating, |ui| self.sound_header(ui));
                        }

                        let body_height = (ui.available_height()
                            - info_height
                            - FILE_ROW_HEIGHT
                            - sound_actions_height)
                            .max(0.);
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
                                ui.add_space(if step == StartStep::Sound { 3. } else { 12. });
                            });

                        if step == StartStep::Sound {
                            ui.add_enabled_ui(!self.obsidian.creating, |ui| self.sound_actions(ui));
                        }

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
                let control = ui.add(
                    Keycap::selectable(active, text)
                        .small()
                        .min_size(vec2(0., 22.)),
                );
                self.note_hover(
                    &control,
                    name,
                    match item {
                        StartStep::Story => {
                            "Ga naar je verhaal om woorden of een opname aan je klank mee te geven."
                        }
                        StartStep::Sound => {
                            "Ga naar je klank om hem te spelen en verder vorm te geven."
                        }
                        StartStep::Workspace => {
                            "Kies een werkplek en hoor je klank in het nieuwe stuk."
                        }
                    },
                    None,
                );
                if control.clicked() {
                    self.go_to_start_step(item);
                }
            }
        });
    }

    fn go_to_start_step(&mut self, step: StartStep) {
        if self.obsidian.step != step {
            self.release_audition(&AuditionOwner::StartSketch);
            self.release_audition(&AuditionOwner::StartVoice);
            self.obsidian.preview.cancel();
            if self.obsidian.step == StartStep::Story
                && step == StartStep::Sound
                && !self.obsidian.sculptor_used
            {
                self.obsidian.sculptor_used =
                    self.obsidian.sculptor.seed_from_story(&self.obsidian.story);
            }
            self.obsidian.step = step;
        }
    }

    fn story_box(&mut self, ui: &mut Ui) {
        let heading = ui.label(strong("Waar begint je stuk?", 25.));
        ui.add_space(4.);
        let story_id = egui::Id::unique("obsidian_story");
        let send_story = ui.memory(|m| m.has_focus(story_id))
            && ui.input_mut(|input| {
                input.consume_key(Modifiers::COMMAND, Key::Enter)
                    || input.consume_key(Modifiers::CTRL, Key::Enter)
            });
        let story = ui
            .add(
                TextEdit::multiline(&mut self.obsidian.story)
                    .id(story_id)
                    .desired_width(f32::INFINITY)
                    .desired_rows(4)
                    .margin(egui::Margin::same(10))
                    .hint_text("Een gevoel, een scène, een herinnering, iets dat wringt."),
            )
            .labelled_by(heading.id);
        self.note_hover(
            &story,
            "Verhaal",
            "Je verhaal reist mee met het stuk. Druk op Ctrl+Enter om het naar Agent Nada te sturen.",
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
            if cockpit_led_button(ui, strong("Vraag Agent Nada →", 12.), true, NEON_BRIGHT)
                .clicked()
                || send_story
            {
                self.open_agent_nada();
                self.ask_agent_nada(ui.ctx(), self.obsidian.story.clone());
            }
            if action(ui, "Verder naar eerste klank →", true).clicked() {
                self.go_to_start_step(StartStep::Sound);
            }
            if cockpit_button(ui, small("Sla over naar werkplek →"), false).clicked() {
                self.go_to_start_step(StartStep::Workspace);
            }
        });
        if cockpit_button(ui, small("Verras me met een klank"), false).clicked() {
            self.go_to_start_step(StartStep::Sound);
            self.surprise_start();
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
            ui.spacing_mut().item_spacing.x = 8.;
            let back = ui.link(small("← Terug naar verhaal"));
            self.note_hover(&back, "Terug naar verhaal", "Ga terug om je woorden of opname te wijzigen. Je klank blijft klaarstaan om verder te beluisteren.", None);
            if back.clicked() {
                self.go_to_start_step(StartStep::Story);
            }
            if let Some(excerpt) = preview {
                ui.label(small("·"));
                ui.label(small(excerpt).italics());
                ui.label(small("·"));
                let read = ui.link(small("Lees mijn verhaal"));
                self.note_hover(&read, "Lees mijn verhaal", "Vraag Agent Nada welke klanken bij de woorden van je verhaal kunnen passen.", None);
                if read.clicked() {
                    self.open_agent_nada();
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
        let Some(playback) = self
            .obsidian
            .voice_seed
            .as_ref()
            .map(|seed| seed.playback.clone())
        else {
            return;
        };
        let owner = AuditionOwner::StartVoice;
        let playing = self.audition.is(&owner);
        let label = if playing { small("Stop stem") } else { label };
        let listen = ui.add_enabled(!self.voice_mic.busy(), egui::Link::new(label));
        self.note_hover(
            &listen,
            "Stemopname",
            "Speel je opgenomen stem los af om de bron van je melodie of ritme te horen.",
            None,
        );
        if listen.clicked() {
            if playing {
                self.release_audition(&owner);
            } else {
                self.audition_oneshot(owner, playback);
            }
        }
    }

    fn workspace_step(&mut self, ui: &mut Ui) {
        ui.label(strong("Je begin staat klaar. Kies je werkplek", 25.));
        let mut summary = self.obsidian.sculptor.telemetry();
        if !self.obsidian.story.trim().is_empty() {
            summary.push_str(" · verhaal");
        }
        if self.obsidian.voice_seed.is_some() {
            summary.push_str(" · stemopname");
        }
        if !self.agent_nada.messages.is_empty() {
            summary.push_str(" · gesprek");
        }
        cockpit_frame(false).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(label("DIT NEEM JE MEE"));
            ui.label(small(summary));
        });
        ui.add_space(4.);
        ui.columns(3, |columns| {
            for (ui, (glyph, title, description, mode)) in columns.iter_mut().zip([
                (
                    Glyph::Guide,
                    "Guide",
                    "Bouw je nummer stap voor stap op.",
                    LaunchMode::StoryGuide,
                ),
                (
                    Glyph::Kweek,
                    "Kweek",
                    "Speel met klanken, ritmes en beelden.",
                    LaunchMode::StoryKweek,
                ),
                (
                    Glyph::Studio,
                    "Studio",
                    "Bewerk je sporen en maak de eindmix.",
                    LaunchMode::StoryStudio,
                ),
            ]) {
                cockpit_frame(false).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let button = ui
                        .add_enabled_ui(self.can_launch_story(), |ui| {
                            glyphs::button(ui, glyph, title, false, 0.)
                        })
                        .inner;
                    ui.label(small(description));
                    if button.clicked() {
                        self.launch_start_workspace(mode);
                    }
                });
            }
        });
        if ui.link(small("← Opnieuw kiezen")).clicked() {
            self.obsidian.sculptor = Sculptor::default();
            self.obsidian.preview = StartPreview::default();
            self.obsidian.sculptor_used = false;
            self.obsidian.family = 0;
            self.obsidian.sounds_tab = false;
            self.obsidian.sculpt_tab = 0;
            self.go_to_start_step(StartStep::Sound);
        }
    }

    fn launch_start_workspace(&mut self, mode: LaunchMode) {
        let seed = self.obsidian.voice_seed.as_ref();
        if mode == LaunchMode::StoryKweek
            && self.obsidian.story.trim().is_empty()
            && !self.obsidian.sculptor_used
            && seed.is_none()
        {
            self.switch_main_mode(MainMode::Kweek);
        } else {
            let project = self
                .obsidian
                .build_project(&self.obsidian.sculptor, true, None);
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

    pub(crate) fn cancel_start_sketch(&mut self) {
        self.obsidian.preview.cancel();
    }

    pub(crate) fn reset_start_audio(&mut self) {
        self.cancel_start_sketch();
    }

    pub(crate) fn start_create_failed(&mut self) {
        self.obsidian.creating = false;
    }

    fn start_project_links(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui.small_keycap("Open een project…").clicked() {
                self.project_dialog(crate::panels::ProjectAction::Open);
            }
            ui.separator();
            ui.keycap_menu(RichText::new("Recent").color(MUTED), |ui| {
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
            ui.keycap_menu(RichText::new("Voorbeelden").color(MUTED), |ui| {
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
    use crate::test_ui::{TestUi, text_rect, text_rects};
    use egui::pos2;
    use nada_core::rigs::{CraftRhythm, CraftTimbre, OrganicLayer};
    use sculptor::BASE_SOUNDS;

    fn click_text(ui: &mut TestUi, label: &str) {
        let frame = ui.draw(vec![]);
        ui.click(text_rect(&frame, label).center());
    }

    fn wait_for_audio(ui: &mut TestUi, looping: bool) -> Arc<[nada_core::Frame]> {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            ui.draw(vec![]);
            if let Some(frames) = ui.audio.try_iter().find_map(|command| match command {
                AudioCommand::AuditionLoop(frames) if looping => Some(frames),
                AudioCommand::Audition(Some(frames)) if !looping => Some(frames),
                _ => None,
            }) {
                return frames;
            }
            assert!(Instant::now() < deadline, "audition did not render");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn start_opens_on_story_with_only_its_controls() {
        let mut ui = TestUi::new();
        let frame = ui.draw(vec![]);
        for label in [
            "1. Verhaal",
            "2. Eerste klank",
            "3. Werkplek",
            "Waar begint je stuk?",
            "Neurie of spreek je begin",
            "Verder naar eerste klank →",
            "Sla over naar werkplek →",
        ] {
            text_rect(&frame, label);
        }
        for label in [
            "Bouw je eerste klank",
            "Pas toe →",
            "Guide",
            "Kweek",
            "Studio",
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
    fn hover_waits_for_voice_capture_and_leaves_the_selected_material_intact() {
        let mut ui = TestUi::new();
        click_text(&mut ui, "Neurie of spreek je begin");
        assert!(ui.studio.voice_mic.busy());
        click_text(&mut ui, "Verder naar eerste klank →");
        click_text(&mut ui, "18 Klanken");
        let frame = ui.draw(vec![]);
        let choice = text_rect(&frame, "Warme buizengitaar").center();
        ui.draw(vec![egui::Event::PointerMoved(choice)]);
        std::thread::sleep(Duration::from_millis(210));
        ui.draw(vec![]);
        assert!(!ui.studio.audition.is(&AuditionOwner::StartSketch));
        click_text(&mut ui, "Warme buizengitaar");
        assert_eq!(
            ui.studio.obsidian.sculptor.spec.timbre,
            CraftTimbre::WarmTubeGuitar
        );
        assert!(!ui.studio.audition.is(&AuditionOwner::StartSketch));

        ui.audio_events
            .send(AudioEvent::CaptureFailed("Test".into()))
            .unwrap();
        let frame = ui.draw(vec![]);
        assert!(!ui.studio.voice_mic.busy());
        // The first row is fully visible with Info View and the drawer at 1080×620.
        let choice = text_rect(&frame, "Hout en snaren dichtbij").center();
        ui.draw(vec![egui::Event::PointerMoved(choice)]);
        assert!(!ui.studio.audition.is(&AuditionOwner::StartSketch));
        let frames = wait_for_audio(&mut ui, false);
        assert_eq!(frames.len(), (4 * nada_core::SAMPLE_RATE) as usize);
        assert!(ui.studio.audition.is(&AuditionOwner::StartSketch));
        assert_eq!(
            ui.studio.obsidian.sculptor.spec.timbre,
            CraftTimbre::WarmTubeGuitar
        );
        ui.draw(vec![egui::Event::PointerMoved(pos2(5., 5.))]);
        assert!(!ui.studio.audition.is(&AuditionOwner::StartSketch));
    }

    #[test]
    fn catalog_controls_and_note_pads_play_the_current_sculpture() {
        let mut ui = TestUi::new();
        ui.size.y = 1440.;
        ui.ctx.all_styles_mut(|style| style.animation_time = 0.);
        click_text(&mut ui, "2. Eerste klank");
        click_text(&mut ui, "18 Klanken");
        let frame = ui.draw(vec![]);
        for base in &BASE_SOUNDS {
            text_rect(&frame, base.name);
        }
        for base in &BASE_SOUNDS {
            click_text(&mut ui, base.name);
            assert_eq!(ui.studio.obsidian.sculptor.spec.timbre, base.timbre);
            assert_eq!(ui.studio.obsidian.step, StartStep::Sound);
        }
        click_text(&mut ui, "Glas, Piano & Orgel");
        assert_eq!(
            text_rects(&ui.draw(vec![]), "Klank uit een ander heelal").len(),
            1,
            "the current timbre remains in the HUD after filtering out its tile"
        );
        click_text(&mut ui, "Melancholische viltpiano");
        let choice = wait_for_audio(&mut ui, false);
        assert_eq!(choice.len(), (4 * nada_core::SAMPLE_RATE) as usize);
        click_text(&mut ui, "Beweging & FX");
        let frame = ui.draw(vec![]);
        ui.click(text_rects(&frame, "D groot").last().unwrap().center());
        click_text(&mut ui, "E frygisch");
        click_text(&mut ui, "Chimera-mist");
        click_text(&mut ui, "Mirror");
        click_text(&mut ui, "Voortstuwend");
        assert_eq!(
            ui.studio.obsidian.sculptor.spec.organic_layer,
            OrganicLayer::ChimeraFacesMist
        );
        assert!(ui.studio.obsidian.sculptor.spec.fx_mirror);
        assert_eq!(
            ui.studio.obsidian.sculptor.spec.rhythm,
            CraftRhythm::ForwardDrive
        );
        let frame = ui.draw(vec![]);
        for pad in ["E", "F", "G", "B", "C", "E5"] {
            text_rect(&frame, pad);
        }
        click_text(&mut ui, "E5");
        assert!(ui.studio.audition.is(&AuditionOwner::StartSketch));
        let note = wait_for_audio(&mut ui, false);
        assert_eq!(note.len(), (nada_core::SAMPLE_RATE * 5 / 4) as usize);
        assert!(note.iter().flatten().any(|x| x.abs() > 0.01));
    }

    #[test]
    fn loop_replaces_its_render_after_the_last_knob_edit_and_surprise_plays() {
        let mut ui = TestUi::new();
        ui.size.y = 850.;
        click_text(&mut ui, "2. Eerste klank");
        click_text(&mut ui, "18 Klanken");
        click_text(&mut ui, "Snaren & Hout");
        click_text(&mut ui, "Luister schets");
        let before = wait_for_audio(&mut ui, true);
        assert_eq!(before.len(), (4 * nada_core::SAMPLE_RATE) as usize);
        assert!(ui.studio.audition.deadline().is_none());
        let id = egui::Id::unique(("start_knob", "Warmte"));
        let dial = ui.ctx.read_response(id).unwrap().rect.center();
        ui.click(dial);

        let arrow = |pressed| egui::Event::Key {
            key: Key::ArrowDown,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let old_warmth = ui.studio.obsidian.sculptor.spec.warmth;
        ui.draw(vec![arrow(true), arrow(false)]);
        ui.draw(vec![arrow(true), arrow(false)]);
        assert!(ui.studio.obsidian.sculptor.spec.warmth < old_warmth);
        assert!(
            !ui.audio
                .try_iter()
                .any(|cmd| matches!(cmd, AudioCommand::AuditionLoop(_)))
        );
        let after = wait_for_audio(&mut ui, true);
        assert!(before != after, "Warmte must change the rendered audio");

        let grit_id = egui::Id::unique(("start_knob", "Ruwheid"));
        let grit_dial = ui.ctx.read_response(grit_id).unwrap().rect.center();
        let dragged = grit_dial + vec2(0., -31.);
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let old_grit = ui.studio.obsidian.sculptor.spec.grit;
        ui.draw(vec![egui::Event::PointerMoved(grit_dial)]);
        ui.draw(vec![press(grit_dial, true)]);
        ui.draw(vec![egui::Event::PointerMoved(dragged)]);
        ui.draw(vec![press(dragged, false)]);
        assert!(ui.studio.obsidian.sculptor.spec.grit > old_grit);
        assert!(
            after != wait_for_audio(&mut ui, true),
            "Ruwheid must change the rendered audio"
        );

        click_text(&mut ui, "Herstel");
        assert_eq!(ui.studio.obsidian.sculptor.spec.warmth, old_warmth);
        assert_eq!(ui.studio.obsidian.sculptor.spec.grit, old_grit);
        assert!(
            wait_for_audio(&mut ui, true) == before,
            "Herstel must restore the starting sound"
        );

        let frame = ui.draw(vec![]);
        let hover = text_rect(&frame, "Warme buizengitaar").center();
        ui.draw(vec![egui::Event::PointerMoved(hover)]);
        let peek = wait_for_audio(&mut ui, false);
        assert!(
            before != peek,
            "the neighboring card must play a different sound"
        );
        ui.draw(vec![egui::Event::PointerMoved(pos2(5., 5.))]);
        assert!(
            wait_for_audio(&mut ui, true) == before,
            "leaving a hover must resume the chosen loop"
        );

        let timbre = ui.studio.obsidian.sculptor.spec.timbre;
        click_text(&mut ui, "Verras me");
        assert_ne!(ui.studio.obsidian.sculptor.spec.timbre, timbre);
        assert!(
            wait_for_audio(&mut ui, true) != before,
            "Verras me must play its new sound"
        );
        click_text(&mut ui, "Stop");
        assert!(ui.studio.audition.owner().is_none());
        assert!(
            ui.audio
                .try_iter()
                .any(|cmd| matches!(cmd, AudioCommand::Audition(None)))
        );
    }

    #[test]
    fn workspace_handoff_builds_the_exact_spec_for_each_sound_and_each_mode() {
        use crate::project_io::Document;
        use nada_core::Session;
        let story = "Wind tegen het raam, licht onder de deur.";
        for base in &BASE_SOUNDS {
            for (mode, main) in [
                (LaunchMode::StoryGuide, MainMode::Guide),
                (LaunchMode::StoryKweek, MainMode::Kweek),
                (LaunchMode::StoryStudio, MainMode::Studio),
            ] {
                let mut ui = TestUi::new();
                ui.studio.obsidian.story = story.into();
                let sculptor = &mut ui.studio.obsidian.sculptor;
                sculptor.select(base.timbre);
                sculptor.spec.warmth = 0.18;
                sculptor.spec.grit = 0.72;
                sculptor.tempo = 131.;
                sculptor.key = "F# minor";
                sculptor.spec.organic_layer = OrganicLayer::ChimeraFacesMist;
                sculptor.spec.e8_root = Some(63);
                let expected_spec = sculptor.spec.clone();
                let mut expected_project = Project {
                    story: Some(story.into()),
                    tempo_bpm: 131.,
                    key: "F# minor".into(),
                    ..Project::default()
                };
                build_crafted_track(&mut expected_project, &expected_spec);
                ui.studio.launch_start_workspace(mode);
                let Command::NewStory(project, actual_mode, None) = ui.commands.try_recv().unwrap()
                else {
                    panic!("Start must create a story project");
                };
                assert_eq!(actual_mode, mode);
                assert_eq!(*project, expected_project);
                assert_eq!(ui.studio.obsidian.crafted_spec(&project), expected_spec);
                let text = project.to_text().unwrap();
                let dir = std::env::temp_dir()
                    .join(format!("nada-sculptor-{}", crate::vibes::fresh_salt()));
                std::fs::create_dir(&dir).unwrap();
                let session = Session::for_studio(&dir, &text).unwrap();
                let doc = Arc::new(Document::new(dir.clone(), text, &session));
                ui.replies
                    .send(crate::project_io::Event::Loaded(doc, true, mode))
                    .unwrap();
                ui.studio.poll(&ui.ctx);
                std::fs::remove_dir_all(dir).unwrap();
                assert_eq!(ui.studio.main_mode, main);
                assert_eq!(ui.studio.guide.crafter.spec, expected_spec);
            }
        }
    }

    #[test]
    fn workspaces_are_one_group_and_back_and_reset_preserve_the_story() {
        let mut ui = TestUi::new();
        ui.size.y = 950.;
        ui.studio.obsidian.story = "Een licht in de verte.".into();
        click_text(&mut ui, "2. Eerste klank");
        text_rect(&ui.draw(vec![]), "Lees mijn verhaal");
        click_text(&mut ui, "18 Klanken");
        click_text(&mut ui, "Bamboe met hoorbare adem");
        click_text(&mut ui, "← Terug naar verhaal");
        assert_eq!(ui.studio.obsidian.step, StartStep::Story);
        assert!(!ui.studio.audition.is(&AuditionOwner::StartSketch));
        click_text(&mut ui, "2. Eerste klank");
        assert_eq!(
            ui.studio.obsidian.sculptor.spec.timbre,
            CraftTimbre::BambooAir
        );
        click_text(&mut ui, "Verder naar werkplek →");
        let frame = ui.draw(vec![]);
        let guide = text_rect(&frame, "Guide");
        let kweek = text_rect(&frame, "Kweek");
        let studio = text_rect(&frame, "Studio");
        assert!(guide.right() < kweek.left() && kweek.right() < studio.left());
        assert!((guide.top() - studio.top()).abs() < 3.);
        text_rect(&frame, "DIT NEEM JE MEE");
        assert!(text_rects(&frame, "Pas toe →").is_empty());
        click_text(&mut ui, "← Opnieuw kiezen");
        assert_eq!(ui.studio.obsidian.step, StartStep::Sound);
        assert_eq!(
            ui.studio.obsidian.sculptor.spec.timbre,
            CraftTimbre::WoodStrings
        );
        assert_eq!(ui.studio.obsidian.story, "Een licht in de verte.");
    }

    #[test]
    fn skipping_to_kweek_without_a_seed_does_not_create_a_project() {
        let mut ui = TestUi::new();
        click_text(&mut ui, "Sla over naar werkplek →");
        click_text(&mut ui, "Kweek");
        assert_eq!(ui.studio.main_mode, MainMode::Kweek);
        assert!(ui.studio.doc.is_none());
        assert!(ui.commands.try_recv().is_err());
    }

    #[test]
    fn a_story_or_a_single_sound_choice_is_enough_to_launch_kweek_with_a_project() {
        let story = "Een licht in de verte.";
        for (has_story, expected) in [(true, story), (false, "")] {
            let mut ui = TestUi::new();
            if has_story {
                ui.studio.obsidian.story = story.into();
            } else {
                click_text(&mut ui, "2. Eerste klank");
                click_text(&mut ui, "18 Klanken");
                click_text(&mut ui, "Warme buizengitaar");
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
}
