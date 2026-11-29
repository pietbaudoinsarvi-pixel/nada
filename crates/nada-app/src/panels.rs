use super::*;
use crate::{dialogs, project_io::Staged};
use eframe::egui::{
    Align, Color32, ComboBox, Frame, Id, Layout, Rect, RichText, ScrollArea, Sense, Stroke,
    TextEdit, UiBuilder, pos2,
};
use nada_agent::{AssistantProvider, SoundProvider};
use nada_core::live::InputChannels;
use nada_gen::{GeneratedSound, GenerationRequest, Shape};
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
    /// The assistant's provider: auto, anthropic, gemini or openai.
    pub provider: String,
    pub model: String,
    pub effort: String,
    pub recent: Vec<PathBuf>,
    /// Adaptive Guide mentor level (`0` = Verkenner, `1` = Bouwer, `2` = Alchemist).
    pub mentor_level: u8,
    /// Cumulative Guide actions so mentor depth grows gently over time.
    pub mentor_xp: u32,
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
            provider: "auto".into(),
            model: String::new(),
            effort: String::new(),
            recent: Vec::new(),
            mentor_level: 0,
            mentor_xp: 0,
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
    browse: Option<dialogs::FileDialogJob>,
    note: Option<String>,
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
            Self::Variations => "Variations / Family",
        }
    }
}
pub struct SoundForm {
    pub mode: Mode,
    pub sources: [String; 2],
    pub composer: bool,
    pub(crate) name: String,
    pub(crate) prompt: String,
    focus_prompt: bool,
    seconds: f64,
    strength: f32,
    blend_ratio: f32,
    density: f32,
    brightness: f32,
    count: u8,
    provider: SoundProvider,
    fit_tempo: bool,
    fit_key: bool,
    loop_audio: bool,
    pub error: Option<String>,
    /// What the prompt box suggests when it is empty, if not the usual.
    pub hint: Option<String>,
}
impl Default for SoundForm {
    fn default() -> Self {
        Self {
            mode: Mode::Text,
            sources: Default::default(),
            composer: true,
            name: String::new(),
            prompt: String::new(),
            focus_prompt: false,
            seconds: 4.,
            strength: 0.5,
            blend_ratio: 0.5,
            density: 0.5,
            brightness: 0.5,
            count: 3,
            provider: SoundProvider::Auto,
            // Free by default: generated sounds keep their own pitch and timing.
            fit_tempo: false,
            fit_key: false,
            loop_audio: false,
            error: None,
            hint: None,
        }
    }
}

/// A generated take in the tray, with what the project should remember of it if kept.
pub fn staged_take(sound: GeneratedSound, tempo: Option<f64>) -> Staged {
    let frames = nada_gen::Audio::read(&sound.path)
        .map(|audio| audio.frames().to_vec())
        .unwrap_or_default()
        .into();
    let name = sound
        .path
        .file_stem()
        .map_or_else(|| "sound".into(), |s| s.to_string_lossy().into_owned());
    let provenance = &sound.provenance;
    let bpm = if sound.processing.source_bpm.is_some() {
        tempo
    } else {
        sound.analysis.tempo.first().map(|c| c.bpm)
    };
    Staged {
        name,
        sound: nada_core::project::Sound {
            file: String::new(),
            prompt: Some(provenance.prompt.clone()),
            provider: Some(provenance.provider.as_str().into()),
            model: Some(provenance.effective_model().into()),
            date: Some(provenance.generated_at_utc.clone()),
            root_note: sound.analysis.root_note.map(|r| r.midi),
            source_tempo_bpm: bpm,
            key: sound.analysis.keys.first().map(|k| k.key.to_string()),
        },
        path: sound.path,
        frames,
    }
}

fn seconds_text(seconds: f64) -> String {
    let minutes = (seconds / 60.).floor();
    format!("{minutes}:{:05.2}", seconds - minutes * 60.)
}

/// Every sound a clip, instrument or pad plays.
fn used_sounds(project: &Project) -> BTreeSet<&str> {
    fn devices(t: &nada_core::project::Track) -> impl Iterator<Item = &str> {
        t.instrument.iter().chain(&t.fx).flat_map(|d| {
            d.sound
                .iter()
                .map(String::as_str)
                .chain(d.pads.values().map(|p| p.sound.as_str()))
                .chain(d.corners.iter().map(String::as_str))
        })
    }
    project
        .tracks
        .values()
        .flat_map(|t| {
            t.clips
                .iter()
                .filter_map(|c| match c {
                    Clip::Audio(a) => Some(a.sound.as_str()),
                    Clip::Notes(_) => None,
                })
                .chain(devices(t))
        })
        .chain(
            project
                .returns
                .values()
                .chain([&project.master])
                .flat_map(|b| &b.fx)
                .filter_map(|d| d.sound.as_deref()),
        )
        .collect()
}

fn diff_chips(diff: &nada_agent::ProjectDiff) -> Vec<String> {
    let mut chips = Vec::new();
    let plural = |n: usize, word: &str| format!("{n} {word}{}", if n == 1 { "" } else { "s" });
    if !diff.tracks_added.is_empty() {
        chips.push(format!("+{}", diff.tracks_added.join(", +")));
    }
    if !diff.tracks_removed.is_empty() {
        chips.push(format!("−{}", diff.tracks_removed.join(", −")));
    }
    if !diff.tracks_modified.is_empty() {
        chips.push(format!("Modified: {}", diff.tracks_modified.join(", ")));
    }
    if !diff.sounds_added.is_empty() {
        chips.push(format!("+{}", plural(diff.sounds_added.len(), "sound")));
    }
    if let Some((before, after)) = diff.tempo_change {
        chips.push(format!("{before:.0} → {after:.0} BPM"));
    }
    if chips.is_empty() {
        chips.extend(diff.summary_lines.iter().take(2).cloned());
    }
    chips
}

fn provider_name(provider: AssistantProvider) -> &'static str {
    match provider {
        AssistantProvider::Auto => "Auto",
        AssistantProvider::Anthropic => "Anthropic",
        AssistantProvider::Gemini => "Gemini",
        AssistantProvider::OpenAI => "OpenAI",
        AssistantProvider::Agy => "AGY CLI (Neon)",
    }
}

fn provider_text(provider: SoundProvider) -> &'static str {
    match provider {
        SoundProvider::Auto => "Auto",
        SoundProvider::Stability => "Stability",
        SoundProvider::ElevenLabs => "ElevenLabs",
        SoundProvider::Lyria => "Google Lyria",
        SoundProvider::Fal => "fal.ai",
    }
}

impl Studio {
    pub fn transport(&mut self, ui: &mut Ui) {
        let height = ui.available_height();
        let viewport_w = ui.ctx().content_rect().width();
        let narrow = viewport_w < 1260.;
        let tight = viewport_w < 1150.;
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), height),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing = vec2(if narrow { 4. } else { 6. }, 0.);
                if tight {
                    ui.spacing_mut().button_padding.x = 6.;
                }
                let mark_size = if narrow { 36. } else { 42. };
                let (mark_rect, _) =
                    ui.allocate_exact_size(vec2(mark_size, mark_size), Sense::hover());
                let peak = self.position.master[0]
                    .max(self.position.master[1])
                    .clamp(0., 1.);
                let energy = peak.sqrt();
                let breath = if energy > 0.01 {
                    0.5 + 0.5 * (ui.input(|i| i.time) as f32 * 3.2).sin()
                } else {
                    0.0
                };
                let center = mark_rect.center();
                let radius = mark_size * 0.48;
                let painter = ui.painter();
                painter.circle_filled(
                    center,
                    radius + 4. + energy * 4.5 + breath * energy * 1.5,
                    GOLD.gamma_multiply(0.05 + energy * 0.14),
                );
                painter.circle_stroke(
                    center,
                    radius + 1.2 + energy * 2.0,
                    Stroke::new(
                        1.1 + energy * 0.8,
                        SAFFRON.gamma_multiply(0.24 + energy * 0.56),
                    ),
                );
                if energy > 0.04 {
                    painter.circle_stroke(
                        center,
                        radius + 3.8 + energy * 3.5,
                        Stroke::new(0.8, GOLD.gamma_multiply(energy * 0.32)),
                    );
                }
                painter.image(
                    self.icon.id(),
                    mark_rect,
                    Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                    Color32::WHITE,
                );
                let compact_lockup = viewport_w < 1200. && self.pulse;
                let lockup_w = if compact_lockup {
                    112.
                } else if narrow {
                    138.
                } else {
                    164.
                };
                ui.allocate_ui_with_layout(
                    vec2(lockup_w, 40.),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 1.;
                        ui.label(
                            strong(
                                "NADA SHESHA",
                                if compact_lockup {
                                    13.5
                                } else if narrow {
                                    15.5
                                } else {
                                    18.5
                                },
                            )
                            .color(BONE),
                        );
                        if !compact_lockup {
                            ui.label(
                                RichText::new("SOUNDS FROM ANOTHER UNIVERSE")
                                    .size(if narrow { 7.8 } else { 9.0 })
                                    .color(FAINT),
                            );
                        }
                    },
                );
                ui.add_space(if narrow { 4. } else { 8. });
                ui.menu_button(strong("Project", 13.), |ui| {
                    for (name, operation, enabled) in [
                        ("New project…", ProjectAction::New, true),
                        ("Open folder…", ProjectAction::Open, true),
                        ("Save as folder…", ProjectAction::SaveAs, self.doc.is_some()),
                        ("Export…  Ctrl+Shift+R", ProjectAction::Export, self.doc.is_some()),
                    ] {
                        if ui
                            .add_enabled(enabled, egui::Button::new(name).frame(false))
                            .clicked()
                        {
                            self.project_dialog(operation);
                            ui.close();
                        }
                    }
                    ui.separator();
                    if ui.button("Open First Light").clicked() {
                        self.send(Command::Example);
                        ui.close();
                    }
                    if ui.button("Summon a Chimera").clicked() {
                        let vibe = (!self.vibe_seed.trim().is_empty())
                            .then(|| self.vibe_seed.trim().to_owned());
                        self.send(Command::SeedChimera(vibe));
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
                            self.open_settings();
                        }
                    });
                    return;
                };
                ui.separator();
                if glyph_button(ui, Glyph::Play, self.running, "Play · Space").clicked() {
                    self.play(!self.running);
                }
                if glyph_button(
                    ui,
                    Glyph::Stop,
                    false,
                    "Stop · press again to return to 0:00",
                )
                .clicked()
                {
                    if self.running {
                        self.play(false);
                    } else {
                        self.locate(0.);
                        self.timeline_scroll.x = 0.;
                    }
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
                ui.add_space(if narrow { 2. } else { 5. });
                let beat = self.position.beat;
                ui.allocate_ui_with_layout(
                    vec2(if narrow { 76. } else { 91. }, 44.),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.label(label("POSITION"));
                        let text = if self.pulse {
                            let bar = bar_beats(&doc.project);
                            let beat_unit = 4. / f64::from(doc.project.time_signature[1]);
                            format!(
                                "{:02}.{:02}.{:02}",
                                (beat / bar).floor() as u64 + 1,
                                (beat.rem_euclid(bar) / beat_unit).floor() as u64 + 1,
                                ((beat / beat_unit).fract() * 100.).floor() as u64
                            )
                        } else {
                            seconds_text(beat * 60. / doc.project.tempo_bpm)
                        };
                        ui.label(strong(text, if narrow { 16.5 } else { 19. }).color(GOLD));
                    },
                );
                ui.add_space(if narrow { 3. } else { 7. });
                ui.separator();
                for (text, pulse, help) in [
                    ("Free", false, "Free time: seconds, no grid"),
                    ("Pulse", true, "Pulse: a tempo, beats and a grid"),
                ] {
                    if action(ui, text, self.pulse == pulse)
                        .on_hover_text(help)
                        .clicked()
                        && self.pulse != pulse
                    {
                        self.pulse = pulse;
                        self.snap = pulse;
                    }
                }
                if self.pulse {
                    ui.add_space(if narrow { 2. } else { 4. });
                    self.pulse_fields(ui, &doc);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .button("Settings")
                        .on_hover_text("Studio settings · Ctrl+,")
                        .clicked()
                    {
                        self.open_settings();
                    }
                    if !self.guided_mode && action(ui, "Sounds", self.sounds_open).clicked() {
                        self.sounds_open = !self.sounds_open;
                    }
                    let meter_width = if tight {
                        36.
                    } else if narrow {
                        48.
                    } else {
                        70.
                    };
                    ui.add_space(if narrow { 3. } else { 6. });
                    ui.allocate_ui_with_layout(
                        vec2(meter_width + 2., 32.),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.add(egui::Label::new(label("MASTER")).extend());
                            ui.add_space(4.);
                            meter(ui, self.position.master, vec2(meter_width, 11.));
                        },
                    );
                    ui.add_space(if narrow { 3. } else { 6. });
                    if ui
                        .button("Redo")
                        .on_hover_text("Redo · Ctrl+Shift+Z or Ctrl+Y")
                        .clicked()
                    {
                        self.history(true);
                    }
                    if ui.button("Undo").on_hover_text("Undo · Ctrl+Z").clicked() {
                        self.history(false);
                    }
                    ui.add_space(if narrow { 2. } else { 6. });
                    if self.position.dropouts > 0 {
                        ui.label(
                            RichText::new(format!("Xrun {}", self.position.dropouts))
                                .size(11.)
                                .color(CLIP),
                        )
                        .on_hover_text(
                            "Audio dropouts since the output opened. A larger buffer in Studio settings helps.",
                        );
                    }
                    let listening = self.monitoring || self.audio_capture.is_some();
                    if listening {
                        meter(ui, self.position.input.unwrap_or_default(), vec2(36., 9.))
                            .on_hover_text("Input level");
                    }
                    if action(ui, if tight { "Mon" } else { "Monitor" }, self.monitoring)
                        .on_hover_text("Monitor · hear the input live")
                        .clicked()
                    {
                        self.monitoring = !self.monitoring;
                        self.audio(AudioCommand::Monitor(self.monitoring));
                    }
                    if ui
                        .add_enabled(
                            self.doc.is_some(),
                            egui::Button::new(if tight { "Rem" } else { "Remainder" }),
                        )
                        .on_hover_text(
                            "Capture Remainder (Shesha) · freeze the last 4 s of sounding audio into a new sound",
                        )
                        .clicked()
                    {
                        self.audio(AudioCommand::CaptureRemainder(4.0));
                    }
                    if crate::stillness::moon_button(ui, self.doc.is_some()).clicked() {
                        self.enter_stillness();
                    }
                });
            },
        );
    }

    fn pulse_fields(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        ui.allocate_ui_with_layout(vec2(56., 43.), Layout::top_down(Align::Min), |ui| {
            ui.label(label("BPM"));
            ui.add_space(3.);
            if let Some(text) = text_field(
                ui,
                Id::unique("transport_bpm"),
                &doc.project.tempo_bpm.to_string(),
                44.,
                "—",
            ) {
                match text.trim().parse::<f64>() {
                    Ok(bpm) if (20. ..=400.).contains(&bpm) => {
                        let mut p = doc.project.clone();
                        p.tempo_bpm = bpm;
                        self.edit(doc, p);
                    }
                    _ => self.error("Enter a tempo between 20 and 400 BPM."),
                }
            }
        });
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
        if action(ui, "Snap", self.snap)
            .on_hover_text("Snap to the quarter-beat grid · G")
            .clicked()
        {
            self.snap = !self.snap;
        }
        if action(ui, "Click", self.metronome)
            .on_hover_text("Metronome while playing")
            .clicked()
        {
            self.metronome = !self.metronome;
        }
    }

    pub fn prompt_panel(&mut self, ui: &mut Ui) {
        ui.painter().hline(
            ui.max_rect().x_range(),
            ui.max_rect().top(),
            Stroke::new(1.0_f32, LINE),
        );
        ui.add_space(9.);
        if self.pending_change.is_some() {
            self.preview_bar(ui);
            ui.add_space(6.);
        } else {
            ui.add_space(2.);
        }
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
            let width = (ui.available_width() - 88. - 196.).max(50.);
            let answer = ui.add_enabled(
                enabled && !busy,
                TextEdit::singleline(&mut self.prompt)
                    .id(Id::unique("nada_prompt"))
                    .desired_width(width)
                    .margin(vec2(11., 9.))
                    .hint_text(if enabled {
                        "Ask the AI to change anything in the music or DAW — alternating effects, automation, Guide mode, Field, Master, Export…"
                    } else {
                        "Open a project to ask the assistant…"
                    }),
            );
            let enter = answer.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            ui.spacing_mut().item_spacing.x = 2.;
            for (text, boldness, help) in [
                ("Subtle", Boldness::Subtle, "Stay close to what is there"),
                ("Bold", Boldness::Bold, "The assistant's own measure"),
                ("Strange", Boldness::Strange, "Go further than asked"),
            ] {
                if action(ui, text, self.boldness == boldness)
                    .on_hover_text(help)
                    .clicked()
                {
                    self.boldness = boldness;
                }
            }
            ui.spacing_mut().item_spacing.x = 10.;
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
            // Whisper-quiet vibe word-soup chips when the prompt bar is ready for a spark.
            if self.doc.is_some()
                && self.ask_job.is_none()
                && self.pending_change.is_none()
                && self.prompt.trim().is_empty()
            {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 5.;
                    if ui
                        .add(
                            egui::Button::new(RichText::new("shuffle").size(10.5).color(FAINT))
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::new(0.8, SOFT_LINE)),
                        )
                        .on_hover_text("Deal fresh vibe sparks")
                        .clicked()
                    {
                        self.vibe_salt = crate::vibes::fresh_salt();
                    }
                    let sparks = crate::vibes::awaken_vibe_chips(self.vibe_salt, 3);
                    for spark in sparks {
                        if ui
                            .add(
                                egui::Button::new(RichText::new(&spark).size(10.5).color(MUTED))
                                    .fill(DARK)
                                    .stroke(Stroke::new(0.8, SOFT_LINE)),
                            )
                            .on_hover_text("Click to seed the assistant with this vibe")
                            .clicked()
                        {
                            self.prompt = spark;
                            ui.ctx()
                                .memory_mut(|m| m.request_focus(egui::Id::unique("nada_prompt")));
                        }
                    }
                });
            }
        });
    }

    /// Before and After of the assistant's draft, heard live, kept or discarded in one click.
    pub(crate) fn preview_bar(&mut self, ui: &mut Ui) {
        let Some(change) = &self.pending_change else {
            return;
        };
        let chips = diff_chips(&change.diff);
        let summary = change.diff.summary_lines.join("\n");
        let mut hear = None;
        let mut keep = None;
        let mut discard = false;
        let nl = self.guided_mode;
        let max_chips = if ui.available_width() < 780. {
            1
        } else if ui.available_width() < 1040. {
            2
        } else {
            chips.len()
        };
        Frame::new()
            .fill(SAFFRON.gamma_multiply(0.16))
            .stroke(Stroke::new(1.0_f32, SAFFRON))
            .corner_radius(6)
            .inner_margin(egui::Margin::symmetric(10, 5))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.;
                    ui.label(label(if nl { "VOORBEELD" } else { "PREVIEW" }));
                    let pairs = if nl {
                        [("Voor", false), ("Na", true)]
                    } else {
                        [("Before", false), ("After", true)]
                    };
                    for (text, after) in pairs {
                        if action(ui, text, self.hear_after == after)
                            .on_hover_text(if after {
                                "Hear the assistant's draft"
                            } else {
                                "Hear the piece as it is"
                            })
                            .clicked()
                        {
                            hear = Some(after);
                        }
                    }
                    ui.add_space(6.);
                    for chip in chips.iter().take(max_chips) {
                        Frame::new()
                            .fill(RAISED)
                            .corner_radius(9)
                            .inner_margin(egui::Margin::symmetric(8, 2))
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(RichText::new(chip).size(11.).color(BONE))
                                        .truncate(),
                                );
                            })
                            .response
                            .on_hover_text(&summary);
                    }
                    if chips.len() > max_chips {
                        ui.label(small(format!("+{}", chips.len() - max_chips)))
                            .on_hover_text(&summary);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button(if nl { "Verwerp" } else { "Discard" }).clicked() {
                            discard = true;
                        }
                        if self.keep_conflict.is_some()
                            && ui
                                .button(if nl {
                                    "Behoud AI-versie"
                                } else {
                                    "Keep AI version"
                                })
                                .on_hover_text(
                                    "Keep the draft exactly. Your edit stays in the history.",
                                )
                                .clicked()
                        {
                            keep = Some(true);
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    strong(if nl { "Behoud" } else { "Keep" }, 13.).color(INK),
                                )
                                .fill(SAFFRON)
                                .min_size(vec2(58., 24.)),
                            )
                            .on_hover_text("Keep as one undo step")
                            .clicked()
                        {
                            keep = Some(false);
                        }
                    });
                });
            });
        if let Some(after) = hear {
            self.hear_change(after);
        }
        if let Some(force) = keep {
            self.keep_change(force);
        }
        if discard {
            self.discard_change();
            self.notice("Discarded the assistant's change");
        }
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
                    ("Paint", Editor::Paint),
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
                    if self.editor == Editor::Conversation {
                        if ui
                            .add_enabled(self.ask_job.is_none(), egui::Button::new("New chat"))
                            .on_hover_text("Start over; the piece stays as it is")
                            .clicked()
                        {
                            self.new_chat();
                        }
                        if self.ask_job.is_some() {
                            ui.spinner();
                            ui.label(small("Working"));
                        }
                    } else if self.editor == Editor::Paint {
                    } else if let Some(track) = &self.track {
                        ui.label(label(track.name().to_uppercase()));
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
            Editor::Paint => self.paint_panel(ui, doc),
        }
    }

    fn conversation_panel(&mut self, ui: &mut Ui) {
        let busy = self.ask_job.is_some();
        let last = self.messages.len().saturating_sub(1);
        frame(INK, 18, 8).show(ui, |ui| {
            ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
                ui.set_max_width(740.);
                if self.messages.is_empty() {
                    ui.add_space(12.);
                    ui.label(strong("Talk about the piece", 18.));
                    ui.add_space(4.);
                    ui.label(small(if self.chat_restored {
                        "This project's conversation continues where it left off. New chat starts over."
                    } else {
                        "Ask where the arrangement could go next. Every change comes back as a preview to keep or discard."
                    }));
                }
                for (i, message) in self.messages.iter().enumerate() {
                    ui.add_space(10.);
                    ui.label(label("YOU"));
                    ui.label(strong(&message.prompt, 15.));
                    ui.add_space(9.);
                    ui.label(label("NADA"));
                    let streaming = busy && i == last;
                    if !message.thinking.is_empty() || streaming && message.answer.is_empty() {
                        Frame::new()
                            .fill(PANEL)
                            .corner_radius(6)
                            .inner_margin(egui::Margin::symmetric(10, 4))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                let title = if streaming && message.answer.is_empty() {
                                    "Thinking…"
                                } else {
                                    "Thought"
                                };
                                egui::CollapsingHeader::new(small(title))
                                    .id_salt(("thinking", i))
                                    .default_open(streaming)
                                    .show(ui, |ui| {
                                        if message.thinking.is_empty() {
                                            ui.spinner();
                                        } else {
                                            ui.label(RichText::new(&message.thinking).size(12.).color(MUTED));
                                        }
                                    });
                            });
                        ui.add_space(4.);
                    }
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
    pub fn welcome(&mut self, ui: &mut Ui) {
        let area = ui.available_rect_before_wrap();
        let center = pos2(area.center().x + area.width() * 0.20, area.center().y + 4.);
        let max = (area.width() * 0.25).min(area.height() * 0.56);
        let painter = ui.painter();
        for index in 1..=6 {
            let r = max * index as f32 / 6.;
            let points = (0..=56)
                .map(|i| {
                    let t: f32 = -1.25 + 2.5 * i as f32 / 56.;
                    center + vec2(r * t.cos(), r * t.sin())
                })
                .collect();
            let color = if index == 4 {
                GOLD.gamma_multiply(0.32)
            } else {
                BONE.gamma_multiply(0.34 - index as f32 * 0.035)
            };
            painter.add(egui::Shape::line(points, Stroke::new(1.0_f32, color)));
        }
        // A quiet golden serpentine wave echoing Nada Shesha's cosmic mark.
        let wave: Vec<_> = (0..=72)
            .map(|i| {
                let u = i as f32 / 72.;
                let x = center.x - max * 0.85 + u * max * 1.7;
                let env = (u * std::f32::consts::PI).sin();
                let y = center.y + (u * std::f32::consts::TAU * 1.5).sin() * max * 0.16 * env;
                pos2(x, y)
            })
            .collect();
        painter.add(egui::Shape::line(
            wave,
            Stroke::new(1.6_f32, SAFFRON.gamma_multiply(0.65)),
        ));
        painter.circle_filled(center, 11., GOLD.gamma_multiply(0.10));
        painter.circle_filled(center, 4., SAFFRON);
        let box_w = (area.width() * 0.78)
            .clamp(640., 960.)
            .min(area.width() - 48.);
        let box_h = (area.height() - 32.).max(320.);
        let card_min_h = (area.height() - 210.).clamp(230., 310.);
        let at = pos2(area.center().x - box_w * 0.5, area.top() + 16.);
        ui.scope_builder(
            UiBuilder::new().max_rect(Rect::from_min_size(at, vec2(box_w, box_h))),
            |ui| {
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                let pad_top = ((box_h - (card_min_h + 185.)) * 0.35).clamp(0., 56.);
                if pad_top > 1. {
                    ui.add_space(pad_top);
                }
                ui.spacing_mut().item_spacing = vec2(8., 8.);
                ui.label(strong("Nada Shesha", 42.).color(BONE));
                ui.label(strong("Sounds from another universe.", 16.5).color(GOLD));
                ui.label(small(
                    "Kies je werkmodus — je kunt halverwege een nummer altijd schakelen tussen Guide en Studio zonder iets van je arrangement te verliezen.",
                ));
                ui.add_space(10.);

                let guide_cyan = Color32::from_rgb(90, 212, 232);
                let mut summon_now = false;
                ui.columns(2, |cols| {
                    // --- Left Card: Guide Modus (AI Muziek-Mentor) ---
                    Frame::new()
                        .fill(Color32::from_rgb(31, 27, 24))
                        .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(90, 212, 232, 135)))
                        .corner_radius(12.)
                        .inner_margin(18.)
                        .show(&mut cols[0], |ui| {
                            ui.set_width(ui.available_width());
                            ui.set_min_height(card_min_h);
                            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            ui.label(strong("Guide Modus", 20.).color(guide_cyan));
                            ui.label(
                                RichText::new("AI Muziek-Mentor · Één rustig scherm tegelijk")
                                    .size(12.)
                                    .color(GOLD),
                            );
                            ui.add_space(6.);
                            ui.label(small(
                                "Vertel wat voor nummer je wilt maken. De Gids maakt een bouwplan op maat, laat je opties live proefluisteren, leert je Nada Shesha op jouw tempo en helpt je hele nummers + levende automation bouwen.",
                            ));
                            ui.add_space(10.);
                            let mut start_guide_now = false;
                            let gbox = ui.add(
                                TextEdit::singleline(&mut self.guide.spark_input)
                                    .desired_width(ui.available_width())
                                    .margin(vec2(9., 7.))
                                    .hint_text("Bijv. Math rock × Osho pauzes, of Lovers × Bansuri…"),
                            );
                            if gbox.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                                start_guide_now = true;
                            }
                            ui.add_space(10.);
                            if ui
                                .add(
                                    egui::Button::new(
                                        strong("Start nieuw nummer in Guide →", 13.)
                                            .color(guide_cyan),
                                    )
                                    .fill(RAISED)
                                    .stroke(Stroke::new(1.2, guide_cyan)),
                                )
                                .clicked()
                                || start_guide_now
                            {
                                let seed = self.guide.spark_input.trim().to_owned();
                                self.guided_mode = true;
                                self.guide = crate::guide::GuideState::default();
                                self.pending_guide_vision = (!seed.is_empty()).then_some(seed);
                                self.send(Command::NewVoid);
                            }
                            ui.add_space(6.);
                            ui.horizontal_wrapped(|ui| {
                                if ui.button("Open First Light in Guide").clicked() {
                                    self.guided_mode = true;
                                    self.guide = crate::guide::GuideState::default();
                                    self.pending_guide_vision = None;
                                    self.send(Command::Example);
                                }
                                if ui.button("Open project in Guide…").clicked() {
                                    self.guided_mode = true;
                                    self.guide = crate::guide::GuideState::default();
                                    self.pending_guide_vision = None;
                                    self.project_dialog(ProjectAction::Open);
                                }
                            });
                            });
                        });

                    // --- Right Card: Studio Modus (Volledige DAW) ---
                    Frame::new()
                        .fill(Color32::from_rgb(31, 27, 24))
                        .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(220, 172, 103, 130)))
                        .corner_radius(12.)
                        .inner_margin(18.)
                        .show(&mut cols[1], |ui| {
                            ui.set_width(ui.available_width());
                            ui.set_min_height(card_min_h);
                            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            ui.label(strong("Studio Modus", 20.).color(GOLD));
                            ui.label(
                                RichText::new("Volledige DAW · Canvas · 2D Field · Paint · Mixer")
                                    .size(12.)
                                    .color(MUTED),
                            );
                            ui.add_space(6.);
                            ui.label(small(
                                "Direct werken op de traditionele tijdlijn (Canvas), het 2D Field Cross-Warp krachtenveld, Paint Canvas, Piano Roll en Mixer.",
                            ));
                            ui.add_space(8.);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.;
                                let vibe_box = ui.add(
                                    TextEdit::singleline(&mut self.vibe_seed)
                                        .desired_width((ui.available_width() - 68.).max(140.))
                                        .margin(vec2(9., 6.))
                                        .hint_text("Optionele vibe… (bijv. thawing obsidian)"),
                                );
                                if vibe_box.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                                    summon_now = true;
                                }
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Shuffle").size(11.).color(MUTED),
                                        )
                                        .fill(RAISED)
                                        .stroke(Stroke::new(0.8, LINE)),
                                    )
                                    .on_hover_text("Stir fresh word-soup vibes")
                                    .clicked()
                                {
                                    self.vibe_salt = crate::vibes::fresh_salt();
                                }
                            });
                            ui.add_space(4.);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(5., 4.);
                                for chip in crate::vibes::world_vibe_chips(self.vibe_salt, 4) {
                                    let chosen = self.vibe_seed.eq_ignore_ascii_case(&chip);
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(&chip)
                                                    .size(11.)
                                                    .color(if chosen { GOLD } else { MUTED }),
                                            )
                                            .fill(if chosen { RAISED } else { DARK })
                                            .stroke(Stroke::new(
                                                0.9,
                                                if chosen { SAFFRON } else { SOFT_LINE },
                                            )),
                                        )
                                        .clicked()
                                    {
                                        self.vibe_seed = chip;
                                        summon_now = true;
                                    }
                                }
                            });
                            ui.add_space(8.);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(6., 6.);
                                if ui
                                    .add(
                                        egui::Button::new(strong("Summon a Chimera", 12.5).color(GOLD))
                                            .fill(RAISED)
                                            .stroke(Stroke::new(1.0_f32, SAFFRON)),
                                    )
                                    .clicked()
                                    || summon_now
                                {
                                    self.guided_mode = false;
                                    let vibe = (!self.vibe_seed.trim().is_empty())
                                        .then(|| self.vibe_seed.trim().to_owned());
                                    self.send(Command::SeedChimera(vibe));
                                }
                                if action(ui, "Open First Light", true).clicked() {
                                    self.guided_mode = false;
                                    self.send(Command::Example);
                                }
                                if action(ui, "Paint a Sound", false).clicked() {
                                    self.guided_mode = false;
                                    self.send(Command::NewPaint);
                                }
                                if ui.button("New Void").clicked() {
                                    self.guided_mode = false;
                                    self.send(Command::NewVoid);
                                }
                                if ui.button("Open folder…").clicked() {
                                    self.guided_mode = false;
                                    self.project_dialog(ProjectAction::Open);
                                }
                            });
                            });
                        });
                });

                if let Some(path) = self.prefs.recent.first().cloned() {
                    let fname = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    ui.add_space(8.);
                    ui.horizontal(|ui| {
                        ui.label(small("Laatst geopend:"));
                        if ui.link(format!("{fname} (Guide)")).clicked() {
                            self.guided_mode = true;
                            self.guide = crate::guide::GuideState::default();
                            self.pending_guide_vision = None;
                            self.send(Command::Open(path.clone()));
                        }
                        ui.label(small("·"));
                        if ui.link(format!("{fname} (Studio)")).clicked() {
                            self.guided_mode = false;
                            self.send(Command::Open(path));
                        }
                    });
                }
                });
            },
        );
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
                "Make, record or drop a WAV for your first sound."
            } else {
                "Drag to the timeline or a track header."
            }));
            ui.add_space(8.);
            if !self.staged.is_empty() || self.stage_job.is_some() {
                self.staging_tray(ui);
                ui.add_space(8.);
            }
            let available = ui.available_height();
            let list_height = if self.sound.composer {
                (available * 0.42).max(86.)
            } else {
                available
            };
            let used = used_sounds(&doc.project);
            let mut remove = None;
            let mut alchemy = None;
            let mut paint = None;
            let mut chimera = None;
            let mut neural_drone = None;
            let mut speech_pauses = None;
            let mut speech_kala = None;
            let mut speech_bansuri = None;
            let mut chop_sampler: Option<(String, f64)> = None;
            let mut latent_morph: Option<(String, String)> = None;
            let all_sound_names: Vec<String> = doc.project.sounds.keys().cloned().collect();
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
                        let shown = card.show(ui, |ui| {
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
                                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                                    if !used.contains(name.as_str())
                                        && ui
                                            .small_button("×")
                                            .on_hover_text("Remove this unused sound")
                                            .clicked()
                                    {
                                        remove = Some(name.clone());
                                    }
                                    ui.menu_button(small("Morph ↓"), |ui| {
                                        if ui.button("Distill → Playable Chimera").clicked() {
                                            chimera = Some(name.clone());
                                            ui.close();
                                        }
                                        if ui.button("Voice → Neural Drone Underlayer").clicked()
                                        {
                                            neural_drone = Some(name.clone());
                                            ui.close();
                                        }
                                        if ui
                                            .button("Chop / Slice → Neural Chord Sampler")
                                            .clicked()
                                        {
                                            chop_sampler = Some((name.clone(), seconds));
                                            ui.close();
                                        }
                                        if all_sound_names.len() >= 2 {
                                            ui.menu_button(
                                                "Latent Morph with… (RAVE / STFT)",
                                                |ui| {
                                                    for other in &all_sound_names {
                                                        if other == name {
                                                            continue;
                                                        }
                                                        if ui
                                                            .button(format!("{name} ↔ {other}"))
                                                            .clicked()
                                                        {
                                                            latent_morph =
                                                                Some((name.clone(), other.clone()));
                                                            ui.close();
                                                        }
                                                    }
                                                },
                                            );
                                        }
                                        ui.separator();
                                        if ui.button("Speech Pauses → Tide Wave").clicked() {
                                            speech_pauses = Some(name.clone());
                                            ui.close();
                                        }
                                        if ui.button("Speech Cadence → Kala Rhythm").clicked() {
                                            speech_kala = Some(name.clone());
                                            ui.close();
                                        }
                                        if ui.button("Speech Melody → Bansuri").clicked() {
                                            speech_bansuri = Some(name.clone());
                                            ui.close();
                                        }
                                    });
                                    if ui
                                        .small_button(small("Paint"))
                                        .on_hover_text("Edit in Paint")
                                        .clicked()
                                    {
                                        paint = Some(name.clone());
                                    }
                                });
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
                        shown.response.container_context_menu(|ui| {
                            if ui.button("Paint").clicked() {
                                paint = Some(name.clone());
                                ui.close();
                            }
                            if ui.button("Morph in Chimera").clicked() {
                                chimera = Some(name.clone());
                                ui.close();
                            }
                            if ui.button("Voice → Neural Drone Underlayer").clicked() {
                                neural_drone = Some(name.clone());
                                ui.close();
                            }
                            if ui.button("Speech Pauses → Tide Wave").clicked() {
                                speech_pauses = Some(name.clone());
                                ui.close();
                            }
                            if ui.button("Speech Cadence → Kala Rhythm").clicked() {
                                speech_kala = Some(name.clone());
                                ui.close();
                            }
                            if ui.button("Speech Melody → Bansuri").clicked() {
                                speech_bansuri = Some(name.clone());
                                ui.close();
                            }
                            ui.separator();
                            if ui.button("Transform sound…").clicked() {
                                alchemy = Some((Mode::Transform, name.clone()));
                                ui.close();
                            }
                            if ui.button("Variations / Family").clicked() {
                                alchemy = Some((Mode::Variations, name.clone()));
                                ui.close();
                            }
                            if !used.contains(name.as_str()) {
                                ui.separator();
                                if ui.button("Delete").clicked() {
                                    remove = Some(name.clone());
                                    ui.close();
                                }
                            }
                        });
                        ui.add_space(5.);
                    }
                });
            if let Some(name) = remove {
                let mut project = doc.project.clone();
                project.sounds.remove(&name);
                self.edit(doc, project);
                self.notice(format!("Removed {name} · Undo brings it back"));
            }
            if let Some((mode, name)) = alchemy {
                self.alchemy(mode, [name, String::new()]);
            }
            if let Some(name) = paint {
                self.paint_sound(doc, &name);
            }
            if let Some(name) = chimera {
                self.assign_to_chimera(doc, doc.project.clone(), &name);
            }
            if let Some(name) = neural_drone {
                let mut project = doc.project.clone();
                match nada_core::cadence::add_voice_neural_drone(&mut project, &name) {
                    Ok(track) => {
                        self.select(Channel::Track(track.clone()), None);
                        self.edit(doc, project);
                        self.notice(format!(
                            "Created neural drone underlayer {track} from {name}"
                        ));
                    }
                    Err(e) => self.error(e),
                }
            }
            if let Some((name, dur)) = chop_sampler {
                let mut project = doc.project.clone();
                match nada_core::rigs::add_chopped_chord_sampler(&mut project, &name, dur) {
                    Ok(track) => {
                        self.select(Channel::Track(track.clone()), None);
                        self.edit(doc, project);
                        self.notice(format!(
                            "Sliced {name} into chopped Neural Chord Sampler {track}"
                        ));
                    }
                    Err(e) => self.error(e),
                }
            }
            if let Some((a, b)) = latent_morph {
                let mut project = doc.project.clone();
                match nada_core::neural_latent::morph_project_sounds(
                    &doc.dir,
                    &mut project,
                    &a,
                    &b,
                    0.55,
                    true,
                    None,
                ) {
                    Ok(res) => {
                        self.edit(doc, project);
                        self.notice(format!(
                            "Morphed {a} ↔ {b} into {} via {}",
                            res.sound_name, res.backend
                        ));
                    }
                    Err(e) => self.error(e),
                }
            }
            if let Some(name) = speech_pauses
                && let Some(frames) = doc.assets.sound_frames(&name)
            {
                let analysis = nada_core::cadence::analyse_audio(&frames, doc.project.tempo_bpm);
                let mut project = doc.project.clone();
                nada_core::cadence::apply_pauses_to_tide(&mut project, &analysis, true);
                self.show_tide = true;
                self.edit(doc, project);
                self.notice(format!(
                    "Mapped {} speech pauses from {name} onto the Tide wave",
                    analysis.pauses.len()
                ));
            }
            if let Some(name) = speech_kala
                && let Some(frames) = doc.assets.sound_frames(&name)
            {
                let analysis = nada_core::cadence::analyse_audio(&frames, doc.project.tempo_bpm);
                let mut project = doc.project.clone();
                let track = nada_core::cadence::add_cadence_track(
                    &mut project,
                    &analysis,
                    nada_core::cadence::CadenceTarget::Kala,
                    &name,
                );
                self.select(Channel::Track(track.clone()), None);
                self.edit(doc, project);
                self.notice(format!(
                    "Extracted {} syllable beats from {name} into {track}",
                    analysis.onsets.len()
                ));
            }
            if let Some(name) = speech_bansuri
                && let Some(frames) = doc.assets.sound_frames(&name)
            {
                let analysis = nada_core::cadence::analyse_audio(&frames, doc.project.tempo_bpm);
                let mut project = doc.project.clone();
                let track = nada_core::cadence::add_cadence_track(
                    &mut project,
                    &analysis,
                    nada_core::cadence::CadenceTarget::Bansuri,
                    &name,
                );
                self.select(Channel::Track(track.clone()), None);
                self.edit(doc, project);
                self.notice(format!(
                    "Extracted speech melody from {name} into Bansuri track {track}"
                ));
            }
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

    /// Takes waiting to be heard. Nothing reaches the project until one is kept.
    fn staging_tray(&mut self, ui: &mut Ui) {
        let mut keep = None;
        let mut discard = None;
        let mut discard_all = false;
        let mut hear = None;
        Frame::new()
            .fill(SAFFRON.gamma_multiply(0.12))
            .stroke(Stroke::new(1.0_f32, SAFFRON.gamma_multiply(0.7)))
            .corner_radius(6)
            .inner_margin(egui::Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(label("TO AUDITION"));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !self.staged.is_empty() && ui.small_button("Discard all").clicked() {
                            discard_all = true;
                        }
                    });
                });
                if let Some(job) = &self.stage_job {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        let text = job.progress.as_ref().map_or_else(
                            || "Starting…".to_owned(),
                            |p| {
                                format!(
                                    "Take {} of {} · {}",
                                    p.take_index + 1,
                                    p.take_count.max(1),
                                    p.stage
                                )
                            },
                        );
                        ui.label(small(text));
                    });
                    if let Some(fraction) = job.progress.as_ref().and_then(|p| p.fraction) {
                        ui.add(egui::ProgressBar::new(fraction).desired_height(4.));
                    }
                }
                for (i, take) in self.staged.iter().enumerate() {
                    let key = format!("staged:{}", take.path.display());
                    let playing = self.audition.as_ref().is_some_and(|(k, _)| *k == key);
                    let seconds = take.frames.len() as f64 / f64::from(nada_core::SAMPLE_RATE);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.;
                        if glyph_button(
                            ui,
                            if playing { Glyph::Stop } else { Glyph::Play },
                            playing,
                            &format!("Audition {}", take.name),
                        )
                        .clicked()
                        {
                            hear = Some(
                                (!playing).then(|| (key.clone(), seconds, take.frames.clone())),
                            );
                        }
                        ui.label(strong(&take.name, 13.))
                            .on_hover_text(take.sound.prompt.as_deref().unwrap_or_default());
                        ui.label(small(format!("{seconds:.1} s")));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("×").on_hover_text("Discard").clicked() {
                                discard = Some(i);
                            }
                            if action(ui, "Keep", true)
                                .on_hover_text("Add to the project's sounds")
                                .clicked()
                            {
                                keep = Some(i);
                            }
                        });
                    });
                }
            });
        match hear {
            Some(Some((key, seconds, frames))) => {
                self.audition = Some((key, Instant::now() + Duration::from_secs_f64(seconds)));
                self.audio(AudioCommand::Audition(Some(frames)));
            }
            Some(None) => {
                self.audition = None;
                self.audio(AudioCommand::Audition(None));
            }
            None => {}
        }
        if let Some(i) = keep {
            self.send(Command::Keep(self.staged[i].clone()));
        }
        if let Some(i) = discard {
            let take = self.staged.remove(i);
            let _ = fs::remove_file(&take.path);
        }
        if discard_all {
            for take in self.staged.drain(..) {
                let _ = fs::remove_file(&take.path);
            }
            self.audio(AudioCommand::Audition(None));
            self.audition = None;
        }
    }

    /// Open the sound maker on a sound already in the piece.
    pub fn alchemy(&mut self, mode: Mode, sources: [String; 2]) {
        let suffix = match mode {
            Mode::Transform => "changed",
            Mode::Blend => "blend",
            Mode::Variations => "family",
            Mode::Text | Mode::Sketch => "new",
        };
        self.sound.name = format!("{}-{suffix}", sources[0]);
        self.sound.mode = mode;
        self.sound.sources = sources;
        self.sound.composer = true;
        self.sound.focus_prompt = true;
        self.sound.error = None;
        self.sound.hint = None;
        self.sounds_open = true;
    }

    fn sound_maker(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        ui.spacing_mut().item_spacing = vec2(6., 6.);
        ui.label(strong("Make a sound", 18.));
        let busy = self.stage_job.is_some();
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
            let prompt = ui.add(
                TextEdit::multiline(&mut self.sound.prompt)
                    .id(Id::unique("sound_prompt"))
                    .desired_width(width)
                    .desired_rows(2)
                    .hint_text(
                        self.sound
                            .hint
                            .as_deref()
                            .unwrap_or("A soft mallet on a ceramic bowl…"),
                    ),
            );
            if std::mem::take(&mut self.sound.focus_prompt) {
                prompt.request_focus();
            }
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
            if mode == Mode::Blend {
                ui.horizontal(|ui| {
                    ui.label(small("A"));
                    ui.add(
                        egui::Slider::new(&mut self.sound.blend_ratio, 0.0..=1.).show_value(false),
                    )
                    .on_hover_text("Lean towards the first or the second sound");
                    ui.label(small("B"));
                });
            }
            if mode == Mode::Sketch {
                let recording = self.audio_capture == Some(true);
                ui.horizontal(|ui| {
                    if ui
                        .button(if recording {
                            "Stop sketch"
                        } else {
                            "Record a hum"
                        })
                        .clicked()
                    {
                        self.record(true);
                    }
                    if recording {
                        meter(ui, self.position.input.unwrap_or_default(), vec2(60., 10.));
                        let elapsed = self
                            .capture_started
                            .map_or(0., |at| at.elapsed().as_secs_f64());
                        ui.label(strong(seconds_text(elapsed), 13.).color(GOLD));
                    }
                });
                ui.label(small(
                    "Hum, sing or beatbox. The sketch is saved to this project's sounds.",
                ));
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
            if mode != Mode::Text {
                ui.horizontal(|ui| {
                    ui.label(small("Strength"));
                    ui.add(egui::Slider::new(&mut self.sound.strength, 0.0..=1.).show_value(true))
                        .on_hover_text("How far the result may move from the source");
                });
            }
            ComboBox::from_id_salt("sound_provider")
                .selected_text(provider_text(self.sound.provider))
                .width(width)
                .show_ui(ui, |ui| {
                    for provider in [
                        SoundProvider::Auto,
                        SoundProvider::Stability,
                        SoundProvider::ElevenLabs,
                        SoundProvider::Lyria,
                        SoundProvider::Fal,
                    ] {
                        ui.selectable_value(
                            &mut self.sound.provider,
                            provider,
                            provider_text(provider),
                        );
                    }
                });
            if self.sound.provider == SoundProvider::Lyria {
                for (text, value) in [
                    ("Density", &mut self.sound.density),
                    ("Brightness", &mut self.sound.brightness),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(small(text));
                        ui.add(egui::Slider::new(value, 0.0..=1.).show_value(false));
                    });
                }
            }
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.sound.fit_tempo, "Fit tempo")
                    .on_hover_text("Stretch to the project tempo");
                ui.checkbox(&mut self.sound.fit_key, "Fit key")
                    .on_hover_text("Tune into the key at the playhead");
                if self.sound.fit_tempo {
                    ui.checkbox(&mut self.sound.loop_audio, "Cut to bars");
                }
            });
            let titled = !self.sound.name.trim().is_empty();
            let described = !self.sound.prompt.trim().is_empty() || mode != Mode::Text;
            let ready = mode == Mode::Text
                || mode == Mode::Variations
                || (0..count).all(|i| doc.project.sounds.contains_key(&self.sound.sources[i]));
            if ui
                .add_enabled(
                    titled && described && ready,
                    egui::Button::new(strong("Make takes", 13.).color(INK)).fill(SAFFRON),
                )
                .on_hover_text("Takes wait above to be heard; keep the ones you like")
                .clicked()
            {
                match self.generation_request(doc) {
                    Ok(request) => {
                        let cancel = Arc::new(AtomicBool::new(false));
                        let tempo = request.hints.bpm;
                        let reply = cloud::stage(
                            ui.ctx().clone(),
                            request,
                            doc.dir.join(".nada").join("staging"),
                            cancel.clone(),
                        );
                        self.stage_job = Some(StageJob {
                            reply,
                            cancel,
                            progress: None,
                            tempo,
                        });
                        self.sound.error = None;
                        self.notice("Making takes…");
                    }
                    Err(error) => self.sound.error = Some(error),
                }
            }
        });
        if busy && ui.button("Cancel").clicked() {
            self.cancel_stage();
            self.notice("Stopped making takes");
        }
        if let Some(error) = &self.sound.error {
            ui.add_space(4.);
            ui.label(RichText::new(error).size(12.).color(GOLD));
        }
    }

    fn generation_request(&self, doc: &Document) -> Result<GenerationRequest, String> {
        let form = &self.sound;
        let source = |i: usize| -> Result<PathBuf, String> {
            let name = &form.sources[i];
            let sound = doc
                .project
                .sounds
                .get(name)
                .ok_or_else(|| format!("Choose a source sound for {}.", form.mode.title()))?;
            Ok(doc.dir.join(&sound.file))
        };
        let strength = form.strength;
        let shape = match form.mode {
            Mode::Text => Shape::Text,
            Mode::Transform => Shape::Transform {
                source: source(0)?,
                strength,
            },
            Mode::Blend => Shape::Blend {
                first: source(0)?,
                second: source(1)?,
                strength,
            },
            Mode::Sketch => Shape::Sketch { voice: source(0)? },
            Mode::Variations => Shape::Variations {
                source: (!form.sources[0].is_empty())
                    .then(|| source(0))
                    .transpose()?,
                count: NonZeroU8::new(form.count).unwrap_or(NonZeroU8::MIN),
            },
        };
        let mut request = GenerationRequest::new(
            form.name.trim().into(),
            form.prompt.trim().into(),
            shape,
            doc.dir.join(".nada").join("staging"),
        );
        request.provider = form.provider;
        let lyria = form.provider == SoundProvider::Lyria;
        request.options.seconds = Some(form.seconds);
        request.options.loop_audio = form.fit_tempo && form.loop_audio;
        request.options.strength = (matches!(form.mode, Mode::Sketch)
            || matches!(form.mode, Mode::Variations) && !form.sources[0].is_empty())
        .then_some(strength);
        request.options.blend_ratio = (form.mode == Mode::Blend).then_some(form.blend_ratio);
        request.options.density = lyria.then_some(form.density);
        request.options.brightness = lyria.then_some(form.brightness);
        if form.fit_tempo {
            request.hints.bpm = Some(doc.project.tempo_bpm);
            request.beats_per_bar = Some(bar_beats(&doc.project));
        }
        let key = doc.project.key_at(self.position.beat).trim().to_owned();
        if form.fit_key && !key.is_empty() {
            request.hints.key = cloud::analysis_key(&key).and_then(|k| k.parse().ok());
            request.fit_key = true;
            request.target_scale = Some(key);
        }
        Ok(request)
    }

    pub(super) fn project_dialog(&mut self, action: ProjectAction) {
        if matches!(action, ProjectAction::Export) {
            if let Some(doc) = &self.doc {
                self.export = Some(dialogs::ExportDialogState::new(&doc.dir));
            }
            return;
        }
        self.dialog = Some(Dialog {
            action,
            path: String::new(),
            browse: None,
            note: None,
        });
    }

    pub(super) fn open_settings(&mut self) {
        self.settings = true;
        self.audio(AudioCommand::Inspect);
        self.inspect_input();
        self.api_keys = Some(dialogs::ApiKeysPanelState::load());
    }

    fn inspect_input(&mut self) {
        self.input_channels = None;
        self.audio(AudioCommand::InspectInput(self.prefs.input.clone()));
    }

    pub(crate) fn start_export(&mut self, ctx: &Context, settings: dialogs::ExportSettings) {
        let range =
            (settings.scope == dialogs::ExportScope::Range).then(|| self.loop_range.clone());
        self.start_export_with_range_from(ctx, settings, range, true);
    }

    pub(crate) fn start_export_with_range(
        &mut self,
        ctx: &Context,
        settings: dialogs::ExportSettings,
        range: Option<std::ops::Range<f64>>,
    ) {
        self.start_export_with_range_from(ctx, settings, range, false);
    }

    pub(crate) fn start_export_with_range_from(
        &mut self,
        ctx: &Context,
        mut settings: dialogs::ExportSettings,
        range: Option<std::ops::Range<f64>>,
        from_dialog: bool,
    ) {
        let Some(doc) = &self.doc else {
            return;
        };
        if settings.path.as_os_str().is_empty() {
            if let Some(state) = &mut self.export {
                state.error = Some("Choose where to save the export.".into());
            }
            return;
        }
        if settings.format == dialogs::ExportFormat::Mp3 && settings.sample_rate > 48_000 {
            settings.sample_rate = 48_000;
        }
        if self.master_job.is_some() || self.export_job.is_some() {
            if from_dialog {
                self.pending_exports_after_master
                    .retain(|(_, _, dlg)| !*dlg);
            }
            let waiting_master = self.master_job.is_some();
            self.pending_exports_after_master
                .push_back((settings, range, from_dialog));
            self.notice(if waiting_master {
                "Export wacht op AI Master en start automatisch zodra de master klaar is…"
            } else {
                "Export in wachtrij geplaatst en start zodra de huidige export klaar is…"
            });
            return;
        }
        let dir = doc.dir.clone();
        let mut extra_protected: Vec<std::path::PathBuf> = doc
            .project
            .sounds
            .values()
            .map(|s| doc.dir.join(&s.file))
            .collect();
        if let Some(change) = &self.pending_change {
            extra_protected.extend(change.generated_files.iter().cloned());
            if let Ok(draft_proj) = Project::parse(&change.proposed_text) {
                extra_protected.extend(draft_proj.sounds.values().map(|s| doc.dir.join(&s.file)));
            }
        }
        let snapshot_text = if let Some(change) = &self.pending_change
            && self.hear_after
        {
            Ok(change.proposed_text.clone())
        } else {
            doc.project.to_text()
        };
        // Pre-open the Session (decoding all referenced WAVs, including unkept draft WAVs, into
        // Arc<[Frame]> in memory) BEFORE spawning the worker so a subsequent Discard cannot delete
        // audio out from under an active export!
        let preloaded = snapshot_text.and_then(|text| nada_core::Session::from_text(&dir, &text));
        let session = match preloaded {
            Ok(s) => s,
            Err(error) => {
                if let Some(state) = &mut self.export {
                    state.progress = None;
                    state.error = Some(error.clone());
                }
                self.error(error);
                return;
            }
        };
        let (send, recv) = mpsc::channel();
        self.export_job = Some(recv);
        if let Some(state) = &mut self.export {
            state.progress = Some(0.);
            state.error = None;
        }
        let ctx = ctx.clone();
        thread::spawn(move || {
            let result = (|| {
                let probe = if settings.scope == dialogs::ExportScope::Stems {
                    settings.path.join("__stem_probe__.wav")
                } else {
                    settings.path.clone()
                };
                nada_core::export::ensure_safe_export_target_with_extra(
                    &session,
                    &probe,
                    &extra_protected,
                )?;
                let is_mp3 = settings.format == dialogs::ExportFormat::Mp3;
                let options = nada_core::ExportOptions {
                    bit_depth: match settings.format {
                        dialogs::ExportFormat::Float32 | dialogs::ExportFormat::Mp3 => {
                            nada_core::BitDepth::Float32
                        }
                        dialogs::ExportFormat::Pcm24 => nada_core::BitDepth::Int24,
                        dialogs::ExportFormat::Pcm16 => nada_core::BitDepth::Int16,
                    },
                    sample_rate: settings.sample_rate,
                    start_beats: range.as_ref().map(|r| r.start),
                    end_beats: range.as_ref().map(|r| r.end),
                    tail_mode: settings
                        .tail_seconds
                        .map_or(nada_core::TailMode::Auto, nada_core::TailMode::Fixed),
                    normalize_peak_db: settings.normalize_dbtp,
                    track: None,
                };

                let encode_mp3_staged = |tmp_wav: &std::path::Path,
                                         stage_dir: &std::path::Path|
                 -> Result<std::path::PathBuf, String> {
                    let mp3_rate = settings.sample_rate.clamp(32_000, 48_000).to_string();
                    let staged_mp3 = stage_dir.join("encoded.mp3");
                    let output = std::process::Command::new("ffmpeg")
                        .arg("-y")
                        .arg("-i")
                        .arg(tmp_wav)
                        .args(["-ar", &mp3_rate, "-codec:a", "libmp3lame", "-b:a", "320k"])
                        .arg(&staged_mp3)
                        .output();
                    let _ = fs::remove_file(tmp_wav);
                    match output {
                        Ok(out) if out.status.success() => Ok(staged_mp3),
                        Ok(out) => {
                            let _ = fs::remove_file(&staged_mp3);
                            let stderr = String::from_utf8_lossy(&out.stderr);
                            let last = stderr
                                .lines()
                                .rev()
                                .find(|l| !l.trim().is_empty())
                                .unwrap_or("ffmpeg exited with an error");
                            Err(format!("MP3 encoding failed ({last})."))
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                            let _ = fs::remove_file(&staged_mp3);
                            Err(
                                "MP3 export requires 'ffmpeg' (with libmp3lame) installed on PATH. Install ffmpeg or choose a WAV format.".into(),
                            )
                        }
                        Err(e) => {
                            let _ = fs::remove_file(&staged_mp3);
                            Err(format!("Could not run ffmpeg for MP3 export: {e}"))
                        }
                    }
                };
                let encode_mp3 = |tmp_wav: &std::path::Path,
                                  stage_dir: &std::path::Path,
                                  out_mp3: &std::path::Path|
                 -> Result<(), String> {
                    if let Err(e) = nada_core::export::ensure_safe_export_target_with_extra(
                        &session,
                        out_mp3,
                        &extra_protected,
                    ) {
                        let _ = fs::remove_file(tmp_wav);
                        return Err(e);
                    }
                    if let Some(parent) = out_mp3.parent()
                        && !parent.as_os_str().is_empty()
                    {
                        fs::create_dir_all(parent)
                            .map_err(|e| format!("{}: {e}", parent.display()))?;
                    }
                    let staged_mp3 = encode_mp3_staged(tmp_wav, stage_dir)?;
                    if let Err(e) = nada_core::export::ensure_safe_export_target_with_extra(
                        &session,
                        out_mp3,
                        &extra_protected,
                    ) {
                        let _ = fs::remove_file(&staged_mp3);
                        return Err(e);
                    }
                    if let Err(e) = fs::rename(&staged_mp3, out_mp3) {
                        let _ = fs::remove_file(&staged_mp3);
                        return Err(format!("{}: {e}", out_mp3.display()));
                    }
                    Ok(())
                };
                let mut progress = |p: f32| {
                    let scaled = if is_mp3 { p * 0.9 } else { p };
                    let _ = send.send(ExportReply::Progress(scaled));
                    ctx.request_repaint();
                };
                let path = &settings.path;
                if settings.scope == dialogs::ExportScope::Stems {
                    let (out_dir, reserved_fresh) = match &settings.unnamed_default {
                        Some((def_dir, def_name)) => (
                            nada_core::export::create_unique_export_dir(
                                &session,
                                def_dir,
                                def_name,
                                &extra_protected,
                            )?,
                            true,
                        ),
                        None => (path.clone(), false),
                    };
                    if is_mp3 {
                        let tmp_dir = match nada_core::export::create_exclusive_staging_dir(
                            &out_dir,
                            "nada-mp3-stems-tmp",
                        ) {
                            Ok(d) => d,
                            Err(e) => {
                                if reserved_fresh {
                                    let _ = fs::remove_dir(&out_dir);
                                }
                                return Err(e);
                            }
                        };
                        let encode_res = (|| -> Result<usize, String> {
                            let stems = nada_core::export::export_all_stems_with_extra(
                                &session,
                                &tmp_dir,
                                &options,
                                Some(&mut progress),
                                &extra_protected,
                            )?;
                            for (idx, stem) in stems.iter().enumerate() {
                                let stem_name = stem
                                    .path
                                    .file_stem()
                                    .ok_or_else(|| "invalid stem filename".to_string())?;
                                let mp3_path = out_dir.join(stem_name).with_extension("mp3");
                                encode_mp3(&stem.path, &tmp_dir, &mp3_path)?;
                                let _ = send.send(ExportReply::Progress(
                                    0.9 + 0.1 * ((idx + 1) as f32 / stems.len().max(1) as f32),
                                ));
                                ctx.request_repaint();
                            }
                            Ok(stems.len())
                        })();
                        let _ = fs::remove_dir_all(&tmp_dir);
                        let count = match encode_res {
                            Ok(c) => c,
                            Err(e) => {
                                if reserved_fresh {
                                    let _ = fs::remove_dir(&out_dir);
                                }
                                return Err(e);
                            }
                        };
                        Ok(format!(
                            "Exported {count} MP3 stems (320 kbps) · {}",
                            out_dir.display()
                        ))
                    } else {
                        let stems = match nada_core::export::export_all_stems_with_extra(
                            &session,
                            &out_dir,
                            &options,
                            Some(&mut progress),
                            &extra_protected,
                        ) {
                            Ok(s) => s,
                            Err(e) => {
                                if reserved_fresh {
                                    let _ = fs::remove_dir(&out_dir);
                                }
                                return Err(e);
                            }
                        };
                        Ok(format!(
                            "Exported {} stems · {}",
                            stems.len(),
                            out_dir.display()
                        ))
                    }
                } else if is_mp3 {
                    let parent = settings
                        .unnamed_default
                        .as_ref()
                        .map(|(d, _)| d.as_path())
                        .or_else(|| path.parent().filter(|p| !p.as_os_str().is_empty()))
                        .unwrap_or_else(|| std::path::Path::new("."));
                    let stage_dir =
                        nada_core::export::create_exclusive_staging_dir(parent, "nada-mp3-tmp")?;
                    let tmp_wav = stage_dir.join("render.wav");
                    let mp3_res =
                        (|| -> Result<(std::path::PathBuf, nada_core::ExportResult), String> {
                            let done = nada_core::export::export_wav_with_extra(
                                &session,
                                &tmp_wav,
                                &options,
                                Some(&mut progress),
                                &extra_protected,
                            )?;
                            if let Some((def_dir, def_name)) = &settings.unnamed_default {
                                let staged_mp3 = encode_mp3_staged(&tmp_wav, &stage_dir)?;
                                let final_p = nada_core::export::publish_unique_export_file(
                                    &session,
                                    &staged_mp3,
                                    def_dir,
                                    def_name,
                                    &extra_protected,
                                )?;
                                Ok((final_p, done))
                            } else {
                                encode_mp3(&tmp_wav, &stage_dir, path)?;
                                Ok((path.clone(), done))
                            }
                        })();
                    let _ = fs::remove_dir_all(&stage_dir);
                    let (final_p, done) = mp3_res?;
                    let _ = send.send(ExportReply::Progress(1.0));
                    ctx.request_repaint();
                    Ok(format!(
                        "Exported {} (320 kbps MP3) · peak {:.1} dBFS",
                        final_p.file_name().unwrap_or_default().to_string_lossy(),
                        done.peak_dbfs
                    ))
                } else if let Some((def_dir, def_name)) = &settings.unnamed_default {
                    let stage_dir =
                        nada_core::export::create_exclusive_staging_dir(def_dir, "nada-wav-tmp")?;
                    let staged_wav = stage_dir.join("render.wav");
                    let wav_res =
                        (|| -> Result<(std::path::PathBuf, nada_core::ExportResult), String> {
                            let done = nada_core::export::export_wav_with_extra(
                                &session,
                                &staged_wav,
                                &options,
                                Some(&mut progress),
                                &extra_protected,
                            )?;
                            let final_p = nada_core::export::publish_unique_export_file(
                                &session,
                                &staged_wav,
                                def_dir,
                                def_name,
                                &extra_protected,
                            )?;
                            Ok((final_p, done))
                        })();
                    let _ = fs::remove_dir_all(&stage_dir);
                    let (final_p, done) = wav_res?;
                    Ok(format!(
                        "Exported {} · peak {:.1} dBFS",
                        final_p.file_name().unwrap_or_default().to_string_lossy(),
                        done.peak_dbfs
                    ))
                } else {
                    let done = nada_core::export::export_wav_with_extra(
                        &session,
                        path,
                        &options,
                        Some(&mut progress),
                        &extra_protected,
                    )?;
                    Ok(format!(
                        "Exported {} · peak {:.1} dBFS",
                        path.file_name().unwrap_or_default().to_string_lossy(),
                        done.peak_dbfs
                    ))
                }
            })();
            let _ = send.send(ExportReply::Done(result));
            ctx.request_repaint();
        });
    }

    pub fn dialogs(&mut self, ctx: &Context) {
        if let Some(mut state) = self.export.take() {
            match dialogs::draw_export_dialog(ctx, &mut state, self.looping) {
                dialogs::ExportDialogAction::Export(settings) => {
                    self.export = Some(state);
                    self.start_export(ctx, settings);
                }
                dialogs::ExportDialogAction::Cancel => {
                    self.pending_exports_after_master
                        .retain(|(_, _, dlg)| !*dlg);
                    if self.export_job.is_some() {
                        self.notice("The export finishes in the background");
                    }
                }
                dialogs::ExportDialogAction::None => {
                    if ctx.input(|i| i.key_pressed(Key::Escape)) && state.progress.is_none() {
                        self.pending_exports_after_master
                            .retain(|(_, _, dlg)| !*dlg);
                    } else {
                        self.export = Some(state);
                    }
                }
            }
        }
        if let Some(mut dialog) = self.dialog.take() {
            let mut open = true;
            let mut submit = false;
            if let Some(choice) = dialog
                .browse
                .as_ref()
                .and_then(dialogs::FileDialogJob::poll)
            {
                dialog.browse = None;
                if let Some(path) = choice {
                    dialog.path = path.display().to_string();
                }
            }
            let title = match dialog.action {
                ProjectAction::New => "New project",
                ProjectAction::Open => "Open project",
                ProjectAction::SaveAs | ProjectAction::Export => "Save as folder",
            };
            egui::Window::new(title)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .collapsible(false)
                .resizable(false)
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.set_width(430.);
                    ui.label(small(match dialog.action {
                        ProjectAction::Open => {
                            "Choose a project folder, or type it or its project.toml path."
                        }
                        _ => "Choose a folder for the project and its sounds.",
                    }));
                    let mut path = None;
                    ui.horizontal(|ui| {
                        path = Some(
                            ui.add(
                                TextEdit::singleline(&mut dialog.path)
                                    .desired_width(ui.available_width() - 80.)
                                    .id(Id::unique("folder_path"))
                                    .hint_text("Folder path"),
                            ),
                        );
                        if ui
                            .add_enabled(dialog.browse.is_none(), egui::Button::new("Browse…"))
                            .clicked()
                        {
                            let start = (!dialog.path.trim().is_empty())
                                .then(|| PathBuf::from(dialog.path.trim()));
                            match dialogs::pick_folder(ctx, title, start.as_deref()) {
                                Ok(job) => dialog.browse = Some(job),
                                Err(_) => {
                                    dialog.note =
                                        Some("No file chooser here. Type the path.".into());
                                }
                            }
                        }
                    });
                    let path = path.unwrap();
                    if let Some(note) = &dialog.note {
                        ui.label(small(note));
                    }
                    if dialog.browse.is_none()
                        && !ui.memory(|m| m.has_focus(path.id))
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
                    ProjectAction::SaveAs | ProjectAction::Export => Command::SaveAs(path),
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
                .vscroll(true)
                .min_height((ctx.content_rect().height() - 200.).clamp(300., 640.))
                .show(ctx, |ui| {
                    ui.set_width(480.);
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
                    let auto_buffer_label = if cfg!(target_os = "linux") {
                        "Auto (PulseAudio / 1024)"
                    } else {
                        "System default"
                    };
                    ComboBox::from_label("Buffer")
                        .selected_text(
                            self.prefs.buffer.map_or_else(
                                || auto_buffer_label.into(),
                                |v| format!("{v} frames"),
                            ),
                        )
                        .width(215.)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.prefs.buffer, None, auto_buffer_label);
                            for size in [64, 128, 256, 512, 1024, 2048, 4096] {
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
                    let provider: AssistantProvider =
                        self.prefs.provider.parse().unwrap_or_default();
                    ComboBox::from_label("Provider")
                        .selected_text(provider_name(provider))
                        .width(215.)
                        .show_ui(ui, |ui| {
                            for choice in [
                                AssistantProvider::Auto,
                                AssistantProvider::Anthropic,
                                AssistantProvider::Gemini,
                                AssistantProvider::OpenAI,
                                AssistantProvider::Agy,
                            ] {
                                if ui
                                    .selectable_label(provider == choice, provider_name(choice))
                                    .clicked()
                                {
                                    self.prefs.provider = choice.id().into();
                                    self.prefs.model.clear();
                                }
                            }
                        });
                    let models = nada_agent::available_models(provider);
                    let known = models.iter().find(|(id, _)| *id == self.prefs.model);
                    ComboBox::from_label("Model")
                        .selected_text(match (known, self.prefs.model.is_empty()) {
                            (_, true) => "Provider default",
                            (Some((_, name)), _) => name,
                            (None, false) => "Custom",
                        })
                        .width(215.)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.prefs.model,
                                String::new(),
                                "Provider default",
                            );
                            for (id, name) in models {
                                ui.selectable_value(&mut self.prefs.model, (*id).to_owned(), *name);
                            }
                        });
                    ui.horizontal(|ui| {
                        ui.add(
                            TextEdit::singleline(&mut self.prefs.model)
                                .desired_width(206.)
                                .hint_text("Or type a model id"),
                        );
                        ui.label(small("Custom model"));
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
                    if let Some(keys) = &mut self.api_keys
                        && dialogs::draw_api_keys_section(ui, keys)
                    {
                        keys.refresh();
                    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_card_right_click_opens_container_context_menu() {
        let ctx = egui::Context::default();
        let run_frame = |events: Vec<egui::Event>| {
            let mut saw_menu = false;
            let mut play_clicked = false;
            let mut play_center = pos2(24., 24.);
            let mut drag_center = pos2(90., 24.);
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(320., 240.))),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let card = Frame::new()
                        .fill(RAISED)
                        .corner_radius(6)
                        .inner_margin(egui::Margin::symmetric(8, 6));
                    let shown = card.show(ui, |ui| {
                        ui.set_min_width(240.);
                        ui.horizontal(|ui| {
                            let play = ui.button("Play");
                            play_center = play.rect.center();
                            if play.clicked() {
                                play_clicked = true;
                            }
                            let drag = ui.dnd_drag_source(
                                ui.scope_id().with("glass"),
                                SoundDrag("glass".into()),
                                |ui| {
                                    ui.label("glass");
                                },
                            );
                            drag_center = drag.response.rect.center();
                        });
                    });
                    shown.response.container_context_menu(|ui| {
                        saw_menu = true;
                        let _ = ui.button("Paint");
                        let _ = ui.button("Morph in Chimera");
                    });
                });
            });
            output.textures_delta.clear();
            (play_center, drag_center, play_clicked, saw_menu)
        };
        let (play_center, drag_center, _, _) = run_frame(vec![]);
        run_frame(vec![egui::Event::PointerMoved(play_center)]);
        run_frame(vec![egui::Event::PointerButton {
            pos: play_center,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }]);
        let (_, _, play_clicked, _) = run_frame(vec![egui::Event::PointerButton {
            pos: play_center,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert!(play_clicked, "left-clicking Play must still work");

        run_frame(vec![egui::Event::PointerMoved(drag_center)]);
        run_frame(vec![egui::Event::PointerButton {
            pos: drag_center,
            button: egui::PointerButton::Secondary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }]);
        let (_, _, _, menu_on_release) = run_frame(vec![egui::Event::PointerButton {
            pos: drag_center,
            button: egui::PointerButton::Secondary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        let (_, _, _, menu_next_frame) = run_frame(vec![]);
        assert!(
            menu_on_release || menu_next_frame,
            "right-clicking a sound card must open its context menu"
        );
    }
}
