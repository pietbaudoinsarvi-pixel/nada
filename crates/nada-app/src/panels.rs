use super::*;
use eframe::egui::{
    Align, ComboBox, Frame, Id, Layout, Rect, RichText, ScrollArea, Sense, Stroke, TextEdit,
    UiBuilder, pos2,
};
use nada_agent::{Provider, SoundMode, SoundRequest};
use nada_core::live::InputChannels;
use serde::{Deserialize, Serialize};
use std::{fs, num::NonZeroU8, path::PathBuf, sync::mpsc, thread};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub output: Option<String>,
    pub input: Option<String>,
    pub input_channels: Option<InputChannels>,
    pub midi: Option<String>,
    pub buffer: Option<u32>,
    pub latency_ms: f64,
    pub count_in: bool,
    pub model: String,
    pub effort: String,
    pub recent: Vec<PathBuf>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            output: None,
            input: None,
            input_channels: None,
            midi: None,
            buffer: None,
            latency_ms: 0.,
            count_in: true,
            model: String::new(),
            effort: String::new(),
            recent: Vec::new(),
        }
    }
}
impl Preferences {
    pub fn folder() -> PathBuf {
        nada_gen::config_path()
            .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
            .unwrap_or_else(|| std::env::temp_dir().join("nada"))
    }
    pub fn load() -> Self {
        fs::read(Self::folder().join("studio.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }
    pub fn save(&self) -> Result<(), String> {
        let folder = Self::folder();
        fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        let temp = folder.join(format!(".studio-{}.tmp", std::process::id()));
        fs::write(&temp, bytes)
            .and_then(|()| fs::rename(&temp, folder.join("studio.json")))
            .map_err(|e| e.to_string())
    }
}

#[derive(Clone, Copy)]
pub enum ProjectAction {
    New,
    Open,
    SaveAs,
    Export,
}

pub struct Dialog {
    action: ProjectAction,
    path: String,
}

#[derive(Clone)]
pub struct SoundDrag(pub String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Text,
    Transform,
    Blend,
    Sketch,
    Variations,
}
impl Mode {
    fn title(self) -> &'static str {
        match self {
            Self::Text => "Text prompt",
            Self::Transform => "Transform",
            Self::Blend => "Blend",
            Self::Sketch => "Voice sketch",
            Self::Variations => "Variations",
        }
    }
}
pub struct SoundForm {
    pub mode: Mode,
    pub sources: [String; 2],
    pub composer: bool,
    name: String,
    prompt: String,
    seconds: f64,
    strength: f32,
    count: u8,
    provider: Provider,
    fit_tempo: bool,
    fit_key: bool,
    loop_audio: bool,
    pub error: Option<String>,
}
impl Default for SoundForm {
    fn default() -> Self {
        Self {
            mode: Mode::Text,
            sources: Default::default(),
            composer: true,
            name: String::new(),
            prompt: String::new(),
            seconds: 4.,
            strength: 0.5,
            count: 3,
            provider: Provider::Auto,
            fit_tempo: true,
            fit_key: true,
            loop_audio: false,
            error: None,
        }
    }
}

impl Studio {
    pub fn transport(&mut self, ui: &mut Ui) {
        let height = ui.available_height();
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), height),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing = vec2(6., 0.);
                ui.image((self.icon.id(), vec2(42., 42.)));
                ui.allocate_ui_with_layout(vec2(86., 43.), Layout::top_down(Align::Min), |ui| {
                    ui.label(strong("NADA", 23.).color(BONE));
                    ui.label(label("MUSIC STUDIO"));
                });
                ui.add_space(10.);
                ui.menu_button(strong("Project", 13.), |ui| {
                    for (name, operation, enabled) in [
                        ("New project…", ProjectAction::New, true),
                        ("Open folder…", ProjectAction::Open, true),
                        ("Save as folder…", ProjectAction::SaveAs, self.doc.is_some()),
                        (
                            "Export mix to WAV…",
                            ProjectAction::Export,
                            self.doc.is_some(),
                        ),
                    ] {
                        if ui
                            .add_enabled(enabled, egui::Button::new(name).frame(false))
                            .clicked()
                        {
                            self.project_dialog(operation);
                            ui.close();
                        }
                    }
                    if ui.button("Open First Light").clicked() {
                        self.send(Command::Example);
                        ui.close();
                    }
                    if !self.prefs.recent.is_empty() {
                        ui.separator();
                        ui.label(label("RECENT"));
                        for path in &self.prefs.recent {
                            if ui
                                .button(path.file_name().unwrap_or_default().to_string_lossy())
                                .on_hover_text(path.display().to_string())
                                .clicked()
                            {
                                self.send(Command::Open(path.clone()));
                                ui.close();
                            }
                        }
                    }
                });
                let Some(doc) = self.doc.clone() else {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Settings").clicked() {
                            self.open_settings(ui.ctx());
                        }
                    });
                    return;
                };
                ui.separator();
                if glyph_button(ui, Glyph::Play, self.running, "Play · Space").clicked() {
                    self.play(!self.running);
                }
                if glyph_button(ui, Glyph::Stop, false, "Stop").clicked() {
                    self.play(false);
                }
                let recording = self.take.is_some() || self.audio_capture == Some(false);
                if glyph_button(
                    ui,
                    Glyph::Record,
                    recording,
                    match self.capture_mode {
                        CaptureMode::Notes => "Record notes · R",
                        CaptureMode::Audio => "Record audio · R",
                    },
                )
                .clicked()
                {
                    self.record(false);
                }
                ui.menu_button("Input", |ui| {
                    ui.selectable_value(&mut self.capture_mode, CaptureMode::Notes, "Record notes");
                    ui.selectable_value(&mut self.capture_mode, CaptureMode::Audio, "Record audio");
                })
                .response
                .on_hover_text("Recording mode");
                if action(ui, "Loop", self.looping).clicked() {
                    self.looping = !self.looping;
                    self.set_loop();
                }
                ui.add_space(5.);
                let bar = bar_beats(&doc.project);
                let beat_unit = 4. / f64::from(doc.project.time_signature[1]);
                let beat = self.position.beat;
                ui.allocate_ui_with_layout(vec2(91., 44.), Layout::top_down(Align::Min), |ui| {
                    ui.label(label("POSITION"));
                    ui.label(
                        strong(
                            format!(
                                "{:02}.{:02}.{:02}",
                                (beat / bar).floor() as u64 + 1,
                                (beat.rem_euclid(bar) / beat_unit).floor() as u64 + 1,
                                ((beat / beat_unit).fract() * 100.).floor() as u64
                            ),
                            19.,
                        )
                        .color(GOLD),
                    );
                });
                ui.add_space(7.);
                ui.separator();
                let compact = ui.ctx().content_rect().width() < 1090.;
                self.transport_fields(ui, &doc, compact);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Settings").clicked() {
                        self.open_settings(ui.ctx());
                    }
                    if action(ui, "Sounds", self.sounds_open).clicked() {
                        self.sounds_open = !self.sounds_open;
                    }
                    let meter_width = if compact { 45. } else { 76. };
                    ui.add_space(6.);
                    ui.allocate_ui_with_layout(
                        vec2(meter_width + 2., 32.),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.label(label("MASTER"));
                            ui.add_space(4.);
                            meter(ui, self.position.master, vec2(meter_width, 11.));
                        },
                    );
                    ui.add_space(6.);
                    if ui
                        .button("Redo")
                        .on_hover_text("Redo · Ctrl+Shift+Z")
                        .clicked()
                    {
                        self.history(true);
                    }
                    if ui.button("Undo").on_hover_text("Undo · Ctrl+Z").clicked() {
                        self.history(false);
                    }
                });
            },
        );
    }

    fn transport_fields(&mut self, ui: &mut Ui, doc: &Arc<Document>, compact: bool) {
        let p = &doc.project;
        let mut changed = None;
        for (label_text, value, size) in [
            ("TEMPO · BPM", p.tempo_bpm.to_string(), 48.0_f32),
            (
                "METER",
                format!("{}/{}", p.time_signature[0], p.time_signature[1]),
                34.,
            ),
            ("KEY", p.key.clone(), if compact { 55. } else { 94. }),
        ] {
            ui.allocate_ui_with_layout(
                vec2(size.max(57.) + 12., 43.),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.label(label(label_text));
                    ui.add_space(3.);
                    if let Some(text) = text_field(ui, Id::unique(label_text), &value, size, "—")
                    {
                        changed = Some((label_text, text));
                    }
                },
            );
        }
        if ui
            .small_button("Tap")
            .on_hover_text("Tap a tempo")
            .clicked()
        {
            let now = Instant::now();
            if let Some(last) = self.tap.replace(now) {
                let bpm = 60. / now.duration_since(last).as_secs_f64();
                if (20. ..=400.).contains(&bpm) {
                    let mut p = doc.project.clone();
                    p.tempo_bpm = bpm.round();
                    self.edit(doc, p);
                }
            }
        }
        if let Some((field, text)) = changed {
            let mut p = p.clone();
            match field {
                "TEMPO · BPM" => {
                    let Ok(value) = text.trim().parse() else {
                        self.error("Enter a tempo in BPM.");
                        return;
                    };
                    p.tempo_bpm = value;
                }
                "METER" => {
                    let Some((a, b)) = text
                        .split_once('/')
                        .and_then(|(a, b)| Some((a.trim().parse().ok()?, b.trim().parse().ok()?)))
                    else {
                        self.error("Enter a time signature such as 4/4.");
                        return;
                    };
                    p.time_signature = [a, b];
                }
                _ => p.key = text.trim().to_owned(),
            }
            self.edit(doc, p);
        }
    }

    pub fn welcome(&mut self, ui: &mut Ui) {
        let area = ui.available_rect_before_wrap();
        let center = pos2(area.center().x + area.width() * 0.16, area.center().y + 5.);
        let max = (area.width() * 0.27).min(area.height() * 0.58);
        for index in 1..=6 {
            let r = max * index as f32 / 6.;
            let points = (0..=50)
                .map(|i| {
                    let t: f32 = -1.10 + 2.2 * i as f32 / 50.;
                    center + vec2(r * t.cos(), r * t.sin())
                })
                .collect();
            ui.painter().add(egui::Shape::line(
                points,
                Stroke::new(1.0_f32, BONE.gamma_multiply(0.4 - index as f32 * 0.036)),
            ));
        }
        ui.painter().circle_filled(center, 4., SAFFRON);
        let at = pos2(
            area.left() + (area.width() * 0.105).max(32.),
            area.center().y - 127.,
        );
        ui.scope_builder(
            UiBuilder::new().max_rect(Rect::from_min_size(at, vec2(area.width() * 0.49, 286.))),
            |ui| {
                ui.spacing_mut().item_spacing = vec2(8., 9.);
                ui.label(strong("Make the first sound.", 46.).color(BONE));
                ui.label(small(
                    "Make a sound, play it, then shape the piece by hand or with the assistant.",
                ));
                ui.add_space(18.);
                ui.horizontal(|ui| {
                    if action(ui, "Open First Light", true).clicked() {
                        self.send(Command::Example);
                    }
                    if ui.button("New project").clicked() {
                        self.project_dialog(ProjectAction::New);
                    }
                    if ui.button("Open folder").clicked() {
                        self.project_dialog(ProjectAction::Open);
                    }
                });
                if let Some(path) = self.prefs.recent.first()
                    && ui
                        .link(format!(
                            "Reopen {}",
                            path.file_name().unwrap_or_default().to_string_lossy()
                        ))
                        .clicked()
                {
                    self.send(Command::Open(path.clone()));
                }
            },
        );
    }

    pub fn prompt_panel(&mut self, ui: &mut Ui) {
        ui.painter().hline(
            ui.max_rect().x_range(),
            ui.max_rect().top(),
            Stroke::new(1.0_f32, LINE),
        );
        ui.add_space(11.);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.;
            let (mark, _) = ui.allocate_exact_size(vec2(22., 26.), Sense::hover());
            paint_glyph(ui, mark.center(), Glyph::Prompt, SAFFRON);
            ui.vertical(|ui| {
                ui.label(strong("Assistant", 14.).color(BONE));
                ui.label(label("CTRL + L"));
            });
            ui.add_space(5.);
            let enabled = self.doc.is_some();
            let busy = self.ask_job.is_some();
            let width = (ui.available_width() - 88.).max(50.);
            let answer = ui.add_enabled(
                enabled && !busy,
                TextEdit::singleline(&mut self.prompt)
                    .id(Id::unique("nada_prompt"))
                    .desired_width(width)
                    .margin(vec2(11., 9.))
                    .hint_text(if enabled {
                        "Ask for an idea or describe a change…"
                    } else {
                        "Open a project to ask the assistant…"
                    }),
            );
            let enter = answer.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if busy {
                if action(ui, "Stop", true).clicked() {
                    self.cancel_ask();
                }
            } else {
                let send = ui.add_enabled(
                    enabled,
                    egui::Button::new(strong("Ask", 13.).color(INK))
                        .fill(SAFFRON)
                        .min_size(vec2(65., 37.)),
                );
                if send.clicked() || enter {
                    self.launch_ask(ui.ctx());
                }
            }
        });
        ui.add_space(5.);
        ui.horizontal(|ui| {
            let text = self.status.lines().next().unwrap_or_default();
            ui.label(
                RichText::new(text)
                    .size(11.)
                    .color(if self.fault { GOLD } else { FAINT }),
            )
            .on_hover_text(&self.status);
            if self.pending {
                ui.label(small("Saving…"));
            }
        });
    }

    pub fn editor(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        ui.painter().hline(
            ui.max_rect().x_range(),
            ui.max_rect().top(),
            Stroke::new(1.0_f32, LINE),
        );
        frame(PANEL, 13, 6).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                for (text, editor) in [
                    ("Devices", Editor::Devices),
                    ("Piano roll", Editor::Notes),
                    ("Conversation", Editor::Conversation),
                ] {
                    if tab(ui, text, self.editor == editor).clicked() {
                        if self.editor == Editor::Notes
                            && editor != Editor::Notes
                            && let Some(pitch) = self.piano.pressed_key()
                        {
                            self.audio(AudioCommand::Key(pitch, None));
                            self.piano = piano::Piano::default();
                        }
                        self.editor = editor;
                        self.piano_focus = editor == Editor::Notes;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.editor != Editor::Conversation
                        && let Some(track) = &self.track
                    {
                        ui.label(label(track.name().to_uppercase()));
                    } else if self.ask_job.is_some() {
                        ui.spinner();
                        ui.label(small("Working"));
                    }
                });
            });
        });
        let line = ui.next_widget_position();
        ui.painter()
            .hline(ui.max_rect().x_range(), line.y, Stroke::new(1.0_f32, LINE));
        match self.editor {
            Editor::Devices => self.devices_panel(ui, doc),
            Editor::Notes => self.piano_panel(ui, doc),
            Editor::Conversation => self.conversation_panel(ui),
        }
    }

    fn conversation_panel(&mut self, ui: &mut Ui) {
        frame(INK, 18, 8).show(ui, |ui| {
            ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
                ui.set_max_width(740.);
                if self.messages.is_empty() {
                    ui.add_space(12.);
                    ui.label(strong("Talk about the piece", 18.));
                    ui.add_space(4.);
                    ui.label(small("Ask where the arrangement could go next, or ask for a change you can undo."));
                }
                for message in &self.messages {
                    ui.add_space(10.);
                    ui.label(label("YOU"));
                    ui.label(strong(&message.prompt, 15.));
                    ui.add_space(9.);
                    ui.label(label("NADA"));
                    for line in &message.actions { ui.label(small(format!("•  {line}"))); }
                    if !message.answer.is_empty() { ui.label(RichText::new(&message.answer).size(15.)); }
                    ui.add_space(6.);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.;
                        if !message.result.is_empty() { ui.label(small(&message.result)); }
                        if !message.cost.is_empty() { ui.label(label(&message.cost)); }
                    });
                    ui.add_space(9.);
                    ui.separator();
                }
            });
        });
    }

    pub fn sounds_panel(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        ui.painter().vline(
            ui.max_rect().left(),
            ui.max_rect().y_range(),
            Stroke::new(1.0_f32, LINE),
        );
        frame(PANEL, 15, 13).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(strong("Sounds", 21.));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action(ui, if self.sound.composer { "−" } else { "+ Make" }, false)
                        .on_hover_text("Show or hide sound maker")
                        .clicked()
                    {
                        self.sound.composer = !self.sound.composer;
                    }
                });
            });
            ui.add_space(4.);
            ui.label(small(if doc.project.sounds.is_empty() {
                "Make or record your first sound."
            } else {
                "Drag to the timeline or a track header."
            }));
            ui.add_space(10.);
            let available = ui.available_height();
            let list_height = if self.sound.composer {
                (available * 0.47).max(86.)
            } else {
                available
            };
            ScrollArea::vertical()
                .id_salt("sound_bank")
                .max_height(list_height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for (name, sound) in &doc.project.sounds {
                        let playing = self.audition.as_ref().is_some_and(|(key, _)| key == name);
                        let seconds = doc.assets.waveform(name).map_or(0., |w| {
                            w.frames() as f64 / f64::from(nada_core::SAMPLE_RATE)
                        });
                        let missing = doc.assets.media_error(name);
                        let mut data = vec![missing.map_or_else(
                            || format!("{seconds:.2} s"),
                            |_| format!("Missing · {}", sound.file),
                        )];
                        if let Some(bpm) = sound.source_tempo_bpm {
                            data.push(format!("{bpm:.0} BPM"));
                        }
                        if let Some(key) = &sound.key {
                            data.push(key.clone());
                        }
                        if let Some(root) = sound.root_note {
                            data.push(model::pitch_name(root));
                        }
                        let card = Frame::new()
                            .fill(RAISED)
                            .corner_radius(6)
                            .stroke(Stroke::new(1.0_f32, LINE))
                            .inner_margin(egui::Margin::symmetric(8, 6));
                        card.show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 7.;
                                if glyph_button(
                                    ui,
                                    if playing { Glyph::Stop } else { Glyph::Play },
                                    playing,
                                    &format!("Audition {name}"),
                                )
                                .clicked()
                                {
                                    let audio = if playing {
                                        None
                                    } else {
                                        doc.assets.sound_frames(name)
                                    };
                                    self.audition = audio.as_ref().map(|_| {
                                        (
                                            name.clone(),
                                            Instant::now() + Duration::from_secs_f64(seconds),
                                        )
                                    });
                                    self.audio(AudioCommand::Audition(audio));
                                }
                                let payload = SoundDrag(name.clone());
                                let drag =
                                    ui.dnd_drag_source(ui.scope_id().with(name), payload, |ui| {
                                        ui.vertical(|ui| {
                                            ui.label(strong(name, 14.));
                                            ui.label(small(data.join("  ·  ")));
                                        });
                                    });
                                if let Some(hint) = missing.or(sound.prompt.as_deref()) {
                                    drag.response.on_hover_text(hint);
                                }
                            });
                            if let Some(prompt) = &sound.prompt {
                                ui.add_space(4.);
                                ui.add(
                                    egui::Label::new(RichText::new(prompt).size(11.).color(MUTED))
                                        .truncate(),
                                )
                                .on_hover_text(prompt);
                            }
                        });
                        ui.add_space(5.);
                    }
                });
            if self.sound.composer {
                ui.add_space(8.);
                ui.separator();
                ui.add_space(10.);
                ScrollArea::vertical()
                    .id_salt("sound_maker")
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.sound_maker(ui, doc));
            }
        });
    }

    fn sound_maker(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        ui.spacing_mut().item_spacing = vec2(6., 6.);
        ui.label(strong("Make a sound", 18.));
        let busy = self.sound_job.is_some();
        ui.add_enabled_ui(!busy, |ui| {
            ComboBox::from_id_salt("sound_mode")
                .selected_text(self.sound.mode.title())
                .width(ui.available_width() - 5.)
                .show_ui(ui, |ui| {
                    for mode in [
                        Mode::Text,
                        Mode::Transform,
                        Mode::Blend,
                        Mode::Sketch,
                        Mode::Variations,
                    ] {
                        ui.selectable_value(&mut self.sound.mode, mode, mode.title());
                    }
                });
            let width = ui.available_width() - 8.;
            ui.add(
                TextEdit::singleline(&mut self.sound.name)
                    .desired_width(width)
                    .hint_text("Sound name"),
            );
            ui.add(
                TextEdit::multiline(&mut self.sound.prompt)
                    .desired_width(width)
                    .desired_rows(2)
                    .hint_text("A soft mallet on a ceramic bowl…"),
            );
            let mode = self.sound.mode;
            let count = match mode {
                Mode::Text => 0,
                Mode::Blend => 2,
                _ => 1,
            };
            for (i, source) in self.sound.sources.iter_mut().enumerate().take(count) {
                let text = if source.is_empty() {
                    if mode == Mode::Variations {
                        "Source (optional)"
                    } else {
                        "Choose a source sound"
                    }
                } else {
                    source.as_str()
                };
                ComboBox::from_id_salt(("sound_source", i))
                    .selected_text(text)
                    .width(width)
                    .show_ui(ui, |ui| {
                        if mode == Mode::Variations {
                            ui.selectable_value(source, String::new(), "No source");
                        }
                        for name in doc.project.sounds.keys() {
                            ui.selectable_value(source, name.clone(), name);
                        }
                    });
            }
            if mode == Mode::Sketch {
                if ui
                    .button(if self.audio_capture == Some(true) {
                        "Stop sketch"
                    } else {
                        "Record a hum"
                    })
                    .clicked()
                {
                    self.record(true);
                }
                ui.label(small("A sketch is saved to this project's sounds."));
            }
            ui.horizontal(|ui| {
                ui.label(small("Length"));
                ui.add(
                    egui::DragValue::new(&mut self.sound.seconds)
                        .range(0.5..=380.)
                        .speed(0.1)
                        .suffix(" s"),
                );
                if mode == Mode::Variations {
                    ui.add(
                        egui::DragValue::new(&mut self.sound.count)
                            .range(2..=8)
                            .suffix(" takes"),
                    );
                }
            });
            if matches!(mode, Mode::Transform | Mode::Blend) {
                ui.horizontal(|ui| {
                    ui.label(small("Strength"));
                    ui.add(egui::Slider::new(&mut self.sound.strength, 0.0..=1.).show_value(true));
                });
            }
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.sound.fit_tempo, "Fit tempo");
                ui.checkbox(&mut self.sound.fit_key, "Fit key");
            });
            ui.collapsing("More settings", |ui| {
                ui.add_enabled_ui(self.sound.fit_tempo, |ui| {
                    ui.checkbox(&mut self.sound.loop_audio, "Cut to bars");
                });
                ComboBox::from_id_salt("sound_provider")
                    .selected_text(provider_text(self.sound.provider))
                    .show_ui(ui, |ui| {
                        for provider in [Provider::Auto, Provider::Stability, Provider::ElevenLabs]
                        {
                            ui.selectable_value(
                                &mut self.sound.provider,
                                provider,
                                provider_text(provider),
                            );
                        }
                    });
            });
            let titled = !self.sound.name.trim().is_empty();
            let prompt = !self.sound.prompt.trim().is_empty();
            let ready = mode == Mode::Text
                || mode == Mode::Variations
                || (0..count).all(|i| doc.project.sounds.contains_key(&self.sound.sources[i]));
            if ui
                .add_enabled(
                    titled && prompt && ready,
                    egui::Button::new(strong("Make sound", 13.).color(INK)).fill(SAFFRON),
                )
                .clicked()
            {
                let key = doc.project.key_at(self.position.beat).to_owned();
                self.sound_job = Some(cloud::sound(
                    ui.ctx().clone(),
                    doc.dir.clone(),
                    SoundRequest {
                        mode: match mode {
                            Mode::Text => SoundMode::Text,
                            Mode::Transform => SoundMode::Transform,
                            Mode::Blend => SoundMode::Blend,
                            Mode::Sketch => SoundMode::Sketch,
                            Mode::Variations => SoundMode::Variations,
                        },
                        name: self.sound.name.trim().into(),
                        prompt: self.sound.prompt.trim().into(),
                        seconds: Some(self.sound.seconds),
                        loop_audio: self.sound.fit_tempo && self.sound.loop_audio,
                        sources: self
                            .sound
                            .sources
                            .iter()
                            .take(count)
                            .filter(|source| !source.is_empty())
                            .cloned()
                            .collect(),
                        strength: matches!(mode, Mode::Transform | Mode::Blend)
                            .then_some(self.sound.strength),
                        count: (mode == Mode::Variations)
                            .then(|| NonZeroU8::new(self.sound.count).unwrap()),
                        provider: self.sound.provider,
                        seed: None,
                    },
                    self.sound.fit_tempo,
                    self.sound.fit_key,
                    Some(key),
                ));
                self.sound.error = None;
                self.notice("Making sound…");
            }
        });
        if let Some(error) = &self.sound.error {
            ui.add_space(4.);
            ui.label(RichText::new(error).size(12.).color(GOLD));
        }
        if busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(small("Generating and analysing…"));
            });
        }
    }

    fn project_dialog(&mut self, action: ProjectAction) {
        let path = if matches!(action, ProjectAction::Export) {
            self.doc
                .as_ref()
                .map(|doc| doc.dir.join("mix.wav").display().to_string())
                .unwrap_or_default()
        } else {
            String::new()
        };
        self.dialog = Some(Dialog { action, path });
    }

    fn open_settings(&mut self, ctx: &Context) {
        self.settings = true;
        self.audio(AudioCommand::Inspect);
        self.inspect_input();
        if self.keys.is_none() {
            let (send, recv) = mpsc::channel();
            self.keys = Some(recv);
            let ctx = ctx.clone();
            thread::spawn(move || {
                let _ = send.send(cloud::keys());
                ctx.request_repaint();
            });
        }
    }

    fn inspect_input(&mut self) {
        self.input_channels = None;
        self.audio(AudioCommand::InspectInput(self.prefs.input.clone()));
    }

    pub fn dialogs(&mut self, ctx: &Context) {
        if let Some(mut dialog) = self.dialog.take() {
            let mut open = true;
            let mut submit = false;
            let title = match dialog.action {
                ProjectAction::New => "New project",
                ProjectAction::Open => "Open project",
                ProjectAction::SaveAs => "Save as folder",
                ProjectAction::Export => "Export mix",
            };
            egui::Window::new(title)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .collapsible(false)
                .resizable(false)
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.set_width(410.);
                    ui.label(small(match dialog.action {
                        ProjectAction::Open => "Enter a project folder or its project.toml path.",
                        ProjectAction::New | ProjectAction::SaveAs => {
                            "Choose a folder for the project and its sounds."
                        }
                        ProjectAction::Export => "Choose a new WAV file for the stereo mix.",
                    }));
                    let path = ui.add(
                        TextEdit::singleline(&mut dialog.path)
                            .desired_width(f32::INFINITY)
                            .id(Id::unique("folder_path"))
                            .hint_text(if matches!(dialog.action, ProjectAction::Export) {
                                "Path to WAV"
                            } else {
                                "Folder path"
                            }),
                    );
                    if !ui.memory(|m| m.has_focus(path.id))
                        && !ui.input(|i| i.pointer.any_pressed())
                        && !path.lost_focus()
                    {
                        path.request_focus();
                    }
                    submit = !dialog.path.trim().is_empty()
                        && (action(ui, title, true).clicked()
                            || path.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
                });
            if submit {
                let path = PathBuf::from(dialog.path.trim());
                self.send(match dialog.action {
                    ProjectAction::New => Command::New(path),
                    ProjectAction::Open => Command::Open(path),
                    ProjectAction::SaveAs => Command::SaveAs(path),
                    ProjectAction::Export => Command::Export(path),
                });
            } else if open && !ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.dialog = Some(dialog);
            }
        }
        if self.settings {
            let mut open = true;
            let mut save = false;
            egui::Window::new("Studio settings")
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.set_width(460.);
                    ui.label(label("AUDIO AND MIDI"));
                    let outputs = self
                        .devices
                        .as_ref()
                        .map(|d| d.outputs.as_slice())
                        .unwrap_or_default();
                    let inputs = self
                        .devices
                        .as_ref()
                        .map(|d| d.inputs.as_slice())
                        .unwrap_or_default();
                    let default = if std::env::var_os("NADA_OUTPUT").is_some_and(|x| x == "null") {
                        "null (test session)"
                    } else {
                        "System default"
                    };
                    device_select(ui, "Output", default, &mut self.prefs.output, outputs);
                    let previous = self.prefs.input.clone();
                    device_select(ui, "Input", "System default", &mut self.prefs.input, inputs);
                    if self.prefs.input != previous {
                        self.prefs.input_channels = None;
                        self.inspect_input();
                    }
                    record_from(
                        ui,
                        &mut self.prefs.input_channels,
                        self.input_channels.as_ref(),
                        self.prefs.input.is_none(),
                    );
                    ComboBox::from_label("MIDI input")
                        .selected_text(self.prefs.midi.as_deref().unwrap_or("All connected ports"))
                        .width(215.)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.prefs.midi, None, "All connected ports");
                            for port in &self.midi_ports {
                                ui.selectable_value(&mut self.prefs.midi, Some(port.clone()), port);
                            }
                        });
                    ComboBox::from_label("Buffer")
                        .selected_text(
                            self.prefs
                                .buffer
                                .map_or_else(|| "System default".into(), |v| format!("{v} frames")),
                        )
                        .width(215.)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.prefs.buffer, None, "System default");
                            for size in [64, 128, 256, 512, 1024, 2048] {
                                ui.selectable_value(
                                    &mut self.prefs.buffer,
                                    Some(size),
                                    format!("{size} frames"),
                                );
                            }
                        });
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::DragValue::new(&mut self.prefs.latency_ms)
                                .range(-500.0..=500.)
                                .suffix(" ms")
                                .speed(1.),
                        );
                        ui.label("Input latency offset");
                    });
                    ui.checkbox(
                        &mut self.prefs.count_in,
                        "One-bar count-in before recording",
                    );
                    ui.separator();
                    ui.label(label("ASSISTANT"));
                    ui.horizontal(|ui| {
                        ui.add(
                            TextEdit::singleline(&mut self.prefs.model)
                                .desired_width(206.)
                                .hint_text("From configuration"),
                        );
                        ui.label("Model");
                    });
                    ComboBox::from_label("Effort")
                        .selected_text(if self.prefs.effort.is_empty() {
                            "From configuration"
                        } else {
                            &self.prefs.effort
                        })
                        .width(215.)
                        .show_ui(ui, |ui| {
                            for (value, title) in [
                                ("", "From configuration"),
                                ("low", "Low"),
                                ("medium", "Medium"),
                                ("high", "High"),
                                ("xhigh", "Extra high"),
                                ("max", "Max"),
                            ] {
                                ui.selectable_value(&mut self.prefs.effort, value.into(), title);
                            }
                        });
                    ui.separator();
                    ui.label(label("API KEYS"));
                    for (i, name) in [
                        "ANTHROPIC_API_KEY",
                        "STABILITY_API_KEY",
                        "ELEVENLABS_API_KEY",
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        ui.horizontal(|ui| {
                            ui.label(small(name));
                            ui.label(small(match self.key_found {
                                None => "Checking…",
                                Some(found) if found[i] => "Found",
                                _ => "Missing",
                            }));
                        });
                    }
                    let path = nada_gen::config_path()
                        .map_or_else(|| "keys.toml".into(), |p| p.display().to_string());
                    ui.label(small(format!(
                        "Set missing keys in the environment or {path}"
                    )));
                    ui.add_space(9.);
                    save = action(ui, "Apply settings", true).clicked();
                });
            if save {
                self.audio(AudioCommand::Setup(self.prefs.clone()));
                self.send(Command::SavePreferences(self.prefs.clone()));
                self.send(Command::RestartAudio);
                self.notice("Settings applied");
            }
            self.settings = open && !save && !ctx.input(|i| i.key_pressed(Key::Escape));
        }
    }
}

fn device_select(
    ui: &mut Ui,
    label: &str,
    default: &str,
    selected: &mut Option<String>,
    devices: &[nada_core::live::DeviceInfo],
) {
    let current = selected
        .as_deref()
        .map(|id| {
            devices
                .iter()
                .find(|d| d.id == id)
                .map_or(id, |d| d.name.as_str())
        })
        .unwrap_or(default);
    ComboBox::from_label(label)
        .selected_text(current)
        .width(215.)
        .show_ui(ui, |ui| {
            ui.selectable_value(selected, None, default);
            for d in devices {
                ui.selectable_value(selected, Some(d.id.clone()), &d.name);
            }
        });
}

fn record_from(
    ui: &mut Ui,
    selected: &mut Option<InputChannels>,
    channels: Option<&Result<u16, String>>,
    system_default: bool,
) {
    let available = channels.and_then(|result| result.as_ref().ok()).copied();
    let text = |choice| match choice {
        InputChannels::Mono(n) => format!("Input {n} (mono)"),
        InputChannels::Stereo(left, right) => format!("Inputs {left} + {right} (stereo)"),
    };
    let active = selected.or_else(|| available.map(InputChannels::first));
    let current = match (available, channels) {
        (Some(n), _) => {
            let choice = active.unwrap_or_else(|| InputChannels::first(n));
            if choice.fits(n) {
                text(choice)
            } else {
                format!("{} unavailable", text(choice))
            }
        }
        (None, Some(_)) => "Input unavailable".into(),
        (None, None) => "Checking input…".into(),
    };
    ui.horizontal(|ui| {
        let response = ui
            .add_enabled_ui(available.is_some(), |ui| {
                ComboBox::from_label("Record from")
                    .selected_text(current)
                    .width(215.)
                    .show_ui(ui, |ui| {
                        let n = available.unwrap_or_default();
                        let mut option = |ui: &mut Ui, choice| {
                            if ui
                                .selectable_label(active == Some(choice), text(choice))
                                .clicked()
                            {
                                *selected = Some(choice);
                            }
                        };
                        for left in 1..=n {
                            option(ui, InputChannels::Mono(left));
                        }
                        if n > 1 {
                            ui.separator();
                        }
                        for left in (1..n).step_by(2) {
                            option(ui, InputChannels::Stereo(left, left + 1));
                        }
                    })
                    .response
            })
            .inner;
        if let Some(Err(error)) = channels {
            response.on_disabled_hover_text(error);
        } else if let Some(n) = available {
            let kind = if system_default { "stream " } else { "" };
            let suffix = if n == 1 { "" } else { "s" };
            let label = ui.label(small(format!("{n} {kind}channel{suffix}")));
            if system_default {
                label.on_hover_text("System stream channels may be mixed by the sound server.");
            }
        }
    });
}

fn provider_text(provider: Provider) -> &'static str {
    match provider {
        Provider::Auto => "Automatic provider",
        Provider::Stability => "Stability",
        Provider::ElevenLabs => "ElevenLabs",
        Provider::Fal => "fal.ai",
        Provider::Lyria => "Lyria RealTime",
    }
}
