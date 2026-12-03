use super::*;
use crate::live_glow::{GlowTarget, TransportControl};
use crate::{
    dialogs,
    glyphs::{self, Glyph as Mark},
    project_io::Staged,
};
use eframe::egui::{
    Align, Color32, ComboBox, Frame, Id, Layout, Rect, RichText, ScrollArea, Sense, Stroke,
    TextEdit, pos2,
};
use nada_agent::{AssistantProvider, SoundProvider};
use nada_core::live::InputChannels;
use nada_gen::{GeneratedSound, GenerationRequest, Shape};
use std::{fs, num::NonZeroU8, path::PathBuf, sync::mpsc, thread};

#[derive(Clone, Copy)]
pub enum ProjectAction {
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
            Self::Text => "Van tekst naar klank",
            Self::Transform => "Vorm een klank om",
            Self::Blend => "Meng twee klanken",
            Self::Sketch => "Werk vanuit je stem",
            Self::Variations => "Maak variaties",
        }
    }
}
pub struct SoundForm {
    pub mode: Mode,
    pub sources: [String; 2],
    pub composer: bool,
    pub(crate) name: String,
    pub(crate) prompt: String,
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
            share_microphone: false,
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
    let mut chips: Vec<_> = diff
        .summary_lines
        .iter()
        .filter(|line| {
            ["Stemming:", "Resonantie:", "Grondtoon:"]
                .iter()
                .any(|prefix| line.starts_with(prefix))
        })
        .cloned()
        .collect();
    if !diff.tracks_added.is_empty() {
        chips.push(format!("+{}", diff.tracks_added.join(", +")));
    }
    if !diff.tracks_removed.is_empty() {
        chips.push(format!("−{}", diff.tracks_removed.join(", −")));
    }
    if !diff.tracks_modified.is_empty() {
        chips.push(format!("Bewerkt · {}", diff.tracks_modified.join(", ")));
    }
    if !diff.sounds_added.is_empty() {
        let count = diff.sounds_added.len();
        chips.push(format!(
            "+{count} {}",
            if count == 1 { "klank" } else { "klanken" }
        ));
    }
    if let Some((before, after)) = diff.tempo_change {
        chips.push(format!("{before:.0} → {after:.0} BPM"));
    }
    if chips.is_empty() && !diff.summary_lines.is_empty() {
        chips.push("Bewerking van je stuk".into());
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
    pub(crate) fn moments_strip(&mut self, ui: &mut Ui) {
        let enabled = self.can_start_local_proef() && !self.is_recording_any();
        let unavailable = if self.is_recording_any() {
            "Stop eerst de opname"
        } else if self.pending_change.is_some() || self.master_job.is_some() {
            "Rond eerst je proef af"
        } else {
            "Wacht tot je stuk is opgeslagen"
        };
        titanium_key_strip(ui, |ui| {
            ui.label(strong("Momenten", 11.).color(MUTED))
                .on_hover_text("Versies van je stuk");
            ui.add_space(3.);
            for slot in MomentSlot::ALL {
                let entry = self.moments.get(slot);
                let filled = entry.is_some();
                let (title, help) = match entry {
                    Some(entry) => (
                        display_nl::moment_label_nl(entry),
                        "Klik om direct live te laden · Shift+klik om te overschrijven",
                    ),
                    None => (
                        format!("Moment {} (leeg)", slot.label()),
                        "Klik om je hele stuk zoals het nu is vast te leggen.",
                    ),
                };
                let key = ui
                    .add_enabled(
                        enabled,
                        Keycap::selectable(
                            self.moments.active == Some(slot),
                            strong(slot.label(), 11.),
                        )
                        .small()
                        .min_size(vec2(24., 22.))
                        .corner_radius(3)
                        .accent(NEON)
                        .corner_light(filled.then_some(GOLD)),
                    )
                    .on_disabled_hover_text(unavailable);
                if enabled && self.moments.active != Some(slot) {
                    if slot == MomentSlot::A {
                        spotlight(ui, SpotlightTarget::MomentA, key.rect);
                    }
                    if slot == MomentSlot::B {
                        spotlight(ui, SpotlightTarget::MomentB, key.rect);
                    }
                }

                self.note_hover(&key, &title, if enabled { help } else { unavailable }, None);
                if filled && enabled {
                    key.context_menu(|ui| {
                        if ui.add(Keycap::new("Overschrijf moment").left()).clicked() {
                            self.capture_moment(slot);
                            ui.close();
                        }
                        if ui.add(Keycap::new("Wis moment").left()).clicked() {
                            self.clear_moment(slot);
                            ui.close();
                        }
                    });
                }
                if key.clicked() {
                    if filled && !ui.input(|i| i.modifiers.shift) {
                        self.recall_moment(slot);
                    } else {
                        self.capture_moment(slot);
                    }
                }
                if !self.info_view {
                    key.on_hover_text(format!("{title} · {help}"));
                }
            }
        });
    }

    pub(crate) fn mix_breath_keycap(&mut self, ui: &mut Ui, label: &str) {
        const EXPLANATION: &str = "Maakt subtiel ruimte in het warme laag en zet dubbele begeleiding licht uit elkaar, met veilige piekruimte. Vergelijk je eigen stuk met het voorstel in PROEF.";
        let enabled = self.live_agent_draft.is_none()
            && self.pending_change.is_none()
            && !self.pending
            && !self.queued
            && !self.voice_mic.busy();
        let auditioning_balance = self
            .proef_summary()
            .is_some_and(|summary| summary.title == "Klankbalans");
        let key = ui.add_enabled(
            enabled,
            Keycap::selectable(auditioning_balance, label).small(),
        );
        if enabled {
            spotlight(ui, SpotlightTarget::Klankbalans, key.rect);
        }
        self.note_hover(&key, label, EXPLANATION, None);
        let clicked = key.clicked();
        if !self.info_view {
            key.on_hover_text(EXPLANATION);
        }
        if clicked {
            let action = nada_agent::StudioAction {
                mix_breath: Some(true),
                ..Default::default()
            };
            self.apply_studio_actions_inner(ui.ctx(), &[action], None);
        }
    }

    pub(super) fn heard_listen_mode(&self, doc: &Document) -> nada_core::ListenMode {
        if let Some(live) = &self.live_agent_draft {
            return live.doc.project.listen_mode;
        }
        self.pending_change
            .as_ref()
            .filter(|_| self.hear_after)
            .map_or(doc.project.listen_mode, |draft| {
                draft.diff.proposed_listen_mode
            })
    }

    pub(super) fn set_proef_monitor(
        &mut self,
        mode: nada_core::ListenMode,
        saved: bool,
    ) -> Result<(), String> {
        let Some(draft) = &mut self.pending_change else {
            return Ok(());
        };
        let with_mode = |source: &str| -> Result<String, String> {
            let before = Project::parse(source)?;
            if before.listen_mode == mode {
                return Ok(source.to_owned());
            }
            let mut project = before.clone();
            project.listen_mode = mode;
            project_io::edited_project_text(source, &before, &project)
        };
        let original = with_mode(&draft.original_text)?;
        let proposed = with_mode(&draft.proposed_text)?;
        if let Some(proof) = self
            .guide
            .proef
            .as_mut()
            .filter(|p| p.text == draft.proposed_text)
        {
            proof.text.clone_from(&proposed);
        }
        draft.diff = nada_agent::ProjectDiff::between(&original, &proposed);
        draft.proposed_text = proposed;
        // Keep still merges against the actual disk baseline while the worker is saving.
        if saved {
            draft.original_text = original;
        }
        Ok(())
    }

    fn toggle_listen_mode(&mut self, doc: &Arc<Document>) -> Result<(), String> {
        if self.live_agent_draft.is_some() {
            return Err("Stop Agent Nada om van luisterstand te wisselen.".into());
        }
        let mode = crate::spatial_ui::other_mode(self.heard_listen_mode(doc));
        let saved = self.saved.as_ref().unwrap_or(doc).project.listen_mode == mode;
        self.set_proef_monitor(mode, saved)?;
        self.audio(AudioCommand::SetListenMode(mode));
        if doc.project.listen_mode != mode {
            let mut project = doc.project.clone();
            project.listen_mode = mode;
            self.edit(doc, project);
        }
        Ok(())
    }

    pub(crate) fn status_bar(&mut self, ui: &mut Ui) {
        let mut left = ui.available_rect_before_wrap();
        if let Some(doc) = self.doc.clone() {
            let rect =
                egui::Rect::from_center_size(left.right_center() - vec2(30., 0.), vec2(60., 22.));
            if crate::spatial_ui::listen_rocker(ui, rect, self.heard_listen_mode(&doc)).clicked()
                && let Err(error) = self.toggle_listen_mode(&doc)
            {
                self.error(error);
            }
            left.max.x = rect.left() - 6.;
        }
        let mut content = ui.new_child(egui::UiBuilder::new().max_rect(left));
        content.set_clip_rect(left.intersect(ui.clip_rect()));
        content.horizontal_centered(|ui| {
            let info = glyphs::button(ui, Mark::Info, "Info", self.info_view, 0.0);
            spotlight(ui, SpotlightTarget::Info, info.rect);
            if info.clicked() {
                self.toggle_info_view();
            }
            self.note_hover(
                &info,
                "Uitleg bij bediening",
                "Lees wat een bediening muzikaal doet terwijl je die aanwijst.",
                None,
            );
            info.on_hover_text("Toon uitleg bij de bediening die je aanwijst");
            let atlas = ui.add(Keycap::new("?").small().min_size(vec2(24., 18.)));
            if atlas.clicked() {
                self.set_shortcuts_open(ui.ctx(), !self.shortcuts_open);
            }
            self.note_hover(
                &atlas,
                "Sneltoetsen (?)",
                "Toont alle speel- en studio-sneltoetsen op één rustige kaart.",
                None,
            );
            if !self.info_view {
                atlas.on_hover_text("Sneltoetsen (?)");
            }
            if !self.on_start() && self.main_mode != MainMode::Guide {
                ui.separator();
                let activity = if self.agent_nada.busy() {
                    crate::agent_nada::agent_pulse(ui.ctx())
                } else {
                    0.
                };
                let agent = glyphs::button(
                    ui,
                    Mark::AgentNada,
                    "Agent Nada",
                    self.agent_drawer_visible() || self.agent_nada.busy(),
                    activity,
                );
                spotlight(ui, SpotlightTarget::AgentNada, agent.rect);
                self.note_hover(
                    &agent,
                    "Agent Nada",
                    "Vraag om advies of laat een bewerkbaar voorstel maken.",
                    Some("Ctrl+L"),
                );
                if agent.clicked() {
                    self.toggle_agent_nada(ui.ctx());
                }
            }
            self.voice_stop_button(ui);
            self.listening_whisper(ui);
            let message = if self.closing.is_some() {
                "Opname en wijzigingen worden veilig bewaard..."
            } else {
                &self.status
            };
            let status = message.lines().next().unwrap_or_default();
            if !status.is_empty() {
                ui.separator();
                ui.add(
                    egui::Label::new(
                        RichText::new(status)
                            .color(if self.fault && self.closing.is_none() {
                                GOLD
                            } else {
                                FAINT
                            })
                            .size(11.),
                    )
                    .truncate(),
                )
                .on_hover_text(message);
            }
            if self.pending && self.closing.is_none() {
                ui.label(small("Opslaan…"));
            }
        });
    }

    fn listening_whisper(&mut self, ui: &mut Ui) {
        use nada_core::listening_compass::{WhisperTarget, contextual_whisper};
        if !self.running
            || self.main_mode != MainMode::Studio
            || self.stillness
            || self.is_recording_any()
            || self.pending
            || self.pending_change.is_some()
            || self.audition.owner().is_some()
            || self.knob.is_some()
            || self.rack_drag.is_some()
            || ui.ctx().dragged_id().is_some()
            || !self.held_keys.is_empty()
            || self.live_memory.is_performing(self.live_memory_now())
            || self.dialog.is_some()
            || self.settings
            || self.export.is_some()
            || self.shortcuts_open
        {
            return;
        }
        let Some(doc) = self.doc.clone() else { return };
        let Some(Channel::Track(name)) = &self.track else {
            return;
        };
        let field = self.position.field;
        if !self.position.master_audible(&doc.project) || self.position.track_rms(name) <= 0.0003 {
            return;
        }
        let clip = (self.editor == Editor::Notes)
            .then_some(self.clip)
            .flatten();
        let Some(whisper) = contextual_whisper(&doc.project, name, clip, field) else {
            return;
        };
        let id = ui.make_persistent_id("luistermoment");
        let previous = ui.ctx().data(|d| d.get_temp::<egui::Rect>(id));
        let approaching = previous
            .zip(ui.ctx().pointer_hover_pos())
            .is_some_and(|(r, p)| r.contains(p));
        if !approaching
            && ui.input(|i| {
                i.pointer.any_down()
                    || i.pointer.time_since_last_click() < 0.8
                    || i.pointer.time_since_last_movement() < 0.35
            })
        {
            return;
        }
        let key = ui
            .push_id(id, |ui| {
                ui.add(Keycap::new(whisper.label).small().led(GOLD))
            })
            .inner;
        ui.ctx().data_mut(|d| d.insert_temp(id, key.rect));
        if key.on_hover_text(whisper.help).clicked() {
            match whisper.target {
                WhisperTarget::Lens(kind) => self.open_family_lens(kind),
                WhisperTarget::Proef(action) => self.offer_compass(ui.ctx(), &doc, action),
            }
        }
    }

    pub(super) fn atlas_shortcuts(&mut self, ctx: &Context) {
        let accept_shortcuts = !ctx.text_edit_focused();
        let (mut close, mut toggle, mut f1) = (false, false, false);
        ctx.input_mut(|input| {
            let question_key = input.key_pressed(Key::Questionmark);
            input.events.retain(|event| match event {
                egui::Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    ..
                } => match key {
                    Key::Escape => {
                        close |= self.shortcuts_open;
                        // Holding the Atlas exit key must not reach the audio panic on the next frame.
                        !self.shortcuts_open && !repeat
                    }
                    Key::F1 if accept_shortcuts => {
                        f1 |= !repeat;
                        false
                    }
                    Key::Questionmark if accept_shortcuts => {
                        toggle |= !repeat;
                        false
                    }
                    _ => true,
                },
                egui::Event::Text(text) if accept_shortcuts && text == "?" => {
                    toggle |= !question_key;
                    false
                }
                _ => true,
            });
        });
        if f1 && !self.lens_f1(ctx) {
            toggle = true;
        }
        if close {
            self.set_shortcuts_open(ctx, false);
        } else if toggle {
            self.set_shortcuts_open(ctx, !self.shortcuts_open);
        }
    }

    fn set_shortcuts_open(&mut self, ctx: &Context, open: bool) {
        self.shortcuts_open = open;
        if open {
            ctx.memory_mut(|memory| {
                if let Some(focus) = memory.focused() {
                    self.shortcuts_focus.get_or_insert(focus);
                    memory.surrender_focus(focus);
                }
            });
        }
        ctx.request_repaint();
    }

    pub(super) fn shortcuts_overlay(&mut self, ctx: &Context) {
        if !self.shortcuts_open {
            if let Some(focus) = self.shortcuts_focus.take() {
                // The previous modal layer still blocks widgets during this frame's workspace draw.
                ctx.memory_mut(|memory| memory.request_focus(focus));
            }
            return;
        }
        if ctx.output(|output| output.cursor_icon == egui::CursorIcon::None) {
            ctx.set_cursor_icon(egui::CursorIcon::Default);
        }
        const GROUPS: [(&str, &[(&str, &str)]); 4] = [
            (
                "Spelen & luisteren",
                &[
                    ("Spatie", "Speel of pauzeer"),
                    ("Esc", "Sluit de kaart, daarna stilte"),
                    ("1–6", "Speel klankpads (Klanklab)"),
                    ("Ctrl+L", "Open of sluit Agent Nada"),
                ],
            ),
            (
                "Vastleggen",
                &[
                    ("Shift+R", "Bewaar gespeelde noten"),
                    ("R", "Vang het restant in Luisterstilte"),
                    ("H", "Houd vast en laat los (Kweek)"),
                    ("T", "Tik je ritme mee"),
                ],
            ),
            (
                "Ruimte & stilte",
                &[
                    ("Tab", "Luisterstilte aan of uit"),
                    ("D", "Grondtoon aan of uit (in Luisterstilte)"),
                    ("B", "Ademritme aan of uit (in Luisterstilte)"),
                ],
            ),
            (
                "Verfijnen",
                &[
                    ("Shift+klik", "Overschrijf Moment (A B C D)"),
                    ("Alt+sleep", "Buig noot fijn (Noten)"),
                    ("Ctrl+Z", "Ongedaan maken"),
                    ("Ctrl+Shift+Z", "Opnieuw"),
                    ("?/F1", "Open of sluit sneltoetsen"),
                ],
            ),
        ];
        let face = cockpit_frame(false)
            .corner_radius(12)
            .inner_margin(22)
            .shadow(egui::Shadow {
                offset: [0, 9],
                blur: 30,
                spread: 5,
                color: Color32::from_black_alpha(170),
            });
        let atlas = egui::Modal::new(Id::unique("shortcuts_atlas"))
            .backdrop_color(OBSIDIAN.gamma_multiply(0.82))
            .frame(Frame::new())
            .show(ctx, |ui| {
                let panel = brushed_frame(ui, face, 0.76, false, |ui| {
                    ui.set_width(724.);
                    ui.spacing_mut().item_spacing = vec2(14., 12.);
                    let mut close = false;
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 3.;
                            ui.heading(strong("Sneltoetsen", 27.).color(BONE));
                            ui.label(
                                RichText::new("Veelgebruikte sneltoetsen")
                                    .size(14.)
                                    .color(MUTED),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                            close = ui.keycap("Sluiten (Esc)").clicked();
                            if ui.keycap("Leer Nada · 7 kralen").clicked() {
                                close = true;
                                self.open_tutorial_selector();
                            }
                        });
                    });
                    ui.columns(2, |columns| {
                        for (column, groups) in columns.iter_mut().zip([[0, 2], [1, 3]]) {
                            for index in groups {
                                let (title, rows) = GROUPS[index];
                                shortcut_group(column, title, rows);
                            }
                        }
                    });
                    close
                });
                let top = panel.response.rect.top() + 3.;
                let center = panel.response.rect.center().x;
                ui.painter().line_segment(
                    [pos2(center - 75., top), pos2(center + 75., top)],
                    Stroke::new(1., NEON.gamma_multiply(0.64)),
                );
                panel.inner
            });
        if atlas.inner || atlas.backdrop_response.clicked() {
            self.set_shortcuts_open(ctx, false);
        }
    }

    pub(crate) fn main_navigation(&mut self, ui: &mut Ui) {
        use crate::MainMode;
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 15.;
            if ui
                .add_enabled(!self.pending, Keycap::new("Start"))
                .on_hover_text("Ga naar Start. Je project staat bij Recent.")
                .clicked()
            {
                let ctx = ui.ctx().clone();
                self.return_to_start(&ctx);
            }
            for (mode, mark, label, help) in [
                (
                    MainMode::Guide,
                    Mark::Guide,
                    "Guide",
                    "Bouw je stuk stap voor stap op.",
                ),
                (
                    MainMode::Kweek,
                    Mark::Kweek,
                    "Kweek",
                    "Speel met ritmes en melodieën en kruis je favoriete lijnen.",
                ),
                (
                    MainMode::Studio,
                    Mark::Studio,
                    "Studio",
                    "Open de volledige studio met tijdlijn, mixer en effecten.",
                ),
            ] {
                let tab = ui
                    .add_enabled_ui(self.doc.is_some() || mode == MainMode::Kweek, |ui| {
                        glyphs::button(ui, mark, label, mode == self.main_mode, 0.0)
                    })
                    .inner;
                match mode {
                    MainMode::Studio => spotlight(ui, SpotlightTarget::Studio, tab.rect),
                    MainMode::Kweek => spotlight(ui, SpotlightTarget::Kweek, tab.rect),
                    MainMode::Guide => {}
                }
                self.note_hover(&tab, label, help, None);
                if tab.clicked() {
                    self.switch_main_mode(mode);
                }
            }
            ui.separator();
            if ui.add(Keycap::new("7 kralen").small()).on_hover_text("Leer Nada · 7 kralen").clicked() {
                self.open_tutorial_selector();
            }
            self.visuals_toggle(ui);
            if let Some(doc) = self.studio_document() {
                let keys = glyphs::button(ui, Mark::OrganismKeys, "Levende toetsen", self.organism_keys, self.glyph_motion(Mark::OrganismKeys));
                spotlight(ui,SpotlightTarget::LiveKeys,keys.rect);
                self.note_hover(&keys, "Levende toetsen", "Witte toetsen spelen de tonen en fijne ontstemming van het stuk. Zwarte toetsen raken het brug-hout. E–F en B–C grijpen in elkaar als je ze overlapt.", Some("MIDI-aanslag geeft kracht. Modwiel laat het licht zakken."));
                if keys.clicked() {
                    self.organism_keys = !self.organism_keys;
                    self.prefs.organism_keys = self.organism_keys;
                    self.audio(AudioCommand::OrganismKeys(self.organism_keys));
                    self.send(Command::SavePreferences(self.prefs.clone()));
                }
                self.light_controls(ui, &doc);
                if matches!(
                    self.main_mode,
                    MainMode::Studio | MainMode::Guide | MainMode::Kweek
                ) {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        self.moments_strip(ui);
                    });
                }
            }
        });
    }

    pub fn transport(&mut self, ui: &mut Ui) {
        let height = ui.available_height();
        let viewport_w = ui.ctx().content_rect().width();
        let narrow = viewport_w < 1320.;
        let tight = viewport_w < 1290.;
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
                if self.on_start() {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.keycap("Instellingen").clicked() {
                            self.open_settings();
                        }
                    });
                    return;
                }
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
                                RichText::new("Klanken uit een ander heelal")
                                    .size(if narrow { 7.8 } else { 9.0 })
                                    .color(FAINT),
                            );
                        }
                    },
                );
                ui.add_space(if narrow { 4. } else { 8. });
                let projects = ui.keycap_menu(strong("Project", 13.), |ui| {
                    if ui.add_enabled(!self.pending, Keycap::new("Nieuw")).clicked() {
                        let ctx = ui.ctx().clone();
                        self.return_to_start(&ctx);
                        ui.close();
                    }
                    for (name, operation, enabled) in [
                        ("Open een project…", ProjectAction::Open, true),
                        ("Opslaan als…", ProjectAction::SaveAs, self.doc.is_some()),
                        ("Exporteren…  Ctrl+Shift+R", ProjectAction::Export, self.doc.is_some()),
                    ] {
                        let key = ui.add_enabled(enabled, Keycap::new(name));
                        if matches!(operation, ProjectAction::Export) {
                            spotlight(ui, SpotlightTarget::ProjectExport, key.rect);
                        }
                        if key.clicked() {
                            self.project_dialog(operation);
                            ui.close();
                        }
                    }
                    ui.separator();
                    if ui.keycap("Nieuw Paint-canvas").clicked() {
                        self.replace_document(Command::NewPaint);
                        ui.close();
                    }
                    if ui.keycap("Open First Light").clicked() {
                        self.replace_document(Command::Example);
                        ui.close();
                    }
                    if ui.keycap("Roep een kruisklank op").clicked() {
                        self.replace_document(Command::SeedChimera(None));
                        ui.close();
                    }
                    if !self.prefs.recent.is_empty() {
                        ui.separator();
                        ui.label(label("RECENT GEOPEND"));
                        for path in &self.prefs.recent {
                            if ui
                                .keycap(path.file_name().unwrap_or_default().to_string_lossy())
                                .on_hover_text(path.display().to_string())
                                .clicked()
                            {
                                self.open_document(path.clone());
                                ui.close();
                                break;
                            }
                        }
                    }
                });
                if projects.inner.is_none() { spotlight(ui, SpotlightTarget::ProjectExport, projects.response.rect); }
                if self.main_mode == crate::MainMode::Kweek {
                    if self.doc.is_some() {
                        ui.separator();
                        let is_proof = (self.pending_change.is_some() && self.hear_after) || self.audition.guide_card().is_some();
                let play = glyphs::button(ui, Mark::Play, if is_proof { "Luister" } else { "Stuk" }, self.running, 0.0);
                        spotlight(ui, SpotlightTarget::Play, play.rect);
                self.note_hover(&play, "Afspelen", "Luister naar het stuk terwijl je in Kweek werkt.", Some("Spatie"));
                        if play.clicked() {
                            self.play(!self.running);
                        }
                        let stop = glyphs::icon_button(ui, Mark::Stop, false, "Stop", 0.0);
                        if stop.clicked() {
                            self.transport_stop();
                        }
                        let silence = glyphs::button(ui, Mark::Stilte, "Stilte", false, 0.0);
                        self.note_hover(&silence, "Stilte", "Dempt vastgehouden noten, invoer en effectstaarten.", Some("Esc"));
                        if silence.clicked() {
                            self.panic_silence();
                        }
                        if ui.keycap("Ongedaan").clicked() {
                            self.history(false);
                        }
                        if ui.keycap("Opnieuw").clicked() {
                            self.history(true);
                        }
                        let stillness = crate::stillness::moon_button(ui, true);
                        spotlight(ui, SpotlightTarget::Luisterstilte, stillness.rect);
                        self.note_hover(&stillness, "Luisterstilte", "Luister naar je stuk en vang de laatste vier seconden geluid.", Some("Tab"));
                        if stillness.clicked() {
                            self.enter_stillness();
                        }
                    }
                    if self.doc.is_none() && self.audition.is(&AuditionOwner::Kweek) && glyphs::button(ui, Mark::Stop, "Stop luisteren", false, 0.0).clicked() {
                        self.release_audition(&AuditionOwner::Kweek);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.keycap("Instellingen").clicked() {
                            self.open_settings();
                        }
                        if ui.add(Keycap::selectable(self.sounds_open, "Klanken").accent(NEON)).clicked() {
                            self.toggle_sounds_drawer();
                        }
                        self.bewaar_spel(ui);
                    });
                    return;
                }
                let Some(doc) = self.studio_document() else {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.keycap("Instellingen").clicked() {
                            self.open_settings();
                        }
                    });
                    return;
                };
                ui.separator();
                let is_proof = (self.pending_change.is_some() && self.hear_after) || self.audition.guide_card().is_some();
                let play = glyphs::button(ui, Mark::Play, if is_proof { "Luister" } else { "Stuk" }, self.running, 0.0);
                spotlight(ui, SpotlightTarget::Play, play.rect);
                self.note_hover(&play, "Afspelen", "Luister vanaf de huidige positie naar alle hoorbare sporen.", Some("Spatie"));
                if play.clicked() {
                    self.play(!self.running);
                }
                let stop = glyphs::icon_button(ui, Mark::Stop, false, "Stop", 0.0);
                self.note_hover(&stop, "Stop", "Pauzeer het arrangement en keer terug naar het startpunt. Druk nog eens om alle staarten te dempen en naar het begin te gaan.", None);
                if stop.clicked() {
                    self.transport_stop();
                }
                let panic = glyphs::button(ui, Mark::Stilte, "Stilte", false, 0.0);
                self.note_hover(&panic, "Stilte", "Dempt vastgehouden noten, microfoon en effectstaarten.", Some("Esc of druk tweemaal op Stop."));
                if panic.clicked() {
                    self.panic_silence();
                }
                let recording = self.take.is_some() || self.audio_capture == Some(false);
                let record = glyph_button(ui, Glyph::Record, recording, "Opnemen · R");
                spotlight(ui, SpotlightTarget::Voice, record.rect);
                if record.clicked()
                {
                    self.record(false);
                }
                ui.keycap_menu("Invoer", |ui| {
                    ui.select_keycap_value(&mut self.capture_mode, CaptureMode::Notes, "Noten opnemen");
                    ui.select_keycap_value(&mut self.capture_mode, CaptureMode::Audio, "Audio opnemen");
                })
                .response
                .on_hover_text("Kies wat je opneemt");
                let looping = action(ui, "Loop", self.looping);
                self.note_hover(&looping, "Loop", "Herhaal het gekozen tijdsbereik en luister hoe de overgang terug naar het begin aanvoelt.", Some("L"));
                if looping.clicked() {
                    self.looping = !self.looping;
                    self.set_loop();
                }
                ui.add_space(if narrow { 2. } else { 5. });
                let beat = self.position.beat;
                ui.allocate_ui_with_layout(
                    vec2(if narrow { 76. } else { 91. }, 44.),
                    Layout::top_down(Align::Min),
                    |ui| {
                        let has_key = !doc.project.key.is_empty();
                        if has_key {
                            ui.spacing_mut().item_spacing.y = 0.;
                        }
                        ui.label(label("POSITIE"));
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
                        let size = match (has_key, narrow) {
                            (true, true) => 15.5,
                            (true, false) => 17.5,
                            (false, true) => 16.5,
                            (false, false) => 19.,
                        };
                        ui.label(strong(text, size).color(GOLD));
                        if has_key {
                            ui.add_space(2.);
                            let key = ui.add(egui::Label::new(small(display_nl::key_label_nl(&doc.project.key)).color(GOLD)).truncate())
                                .on_hover_text("Toonsoort van je stuk");
                            self.paint_transport_glow(ui, key.rect.expand2(vec2(3., 1.5)), TransportControl::Key);
                        }
                    },
                );
                ui.add_space(if narrow { 3. } else { 7. });
                ui.separator();
                for (text, pulse, help) in [
                    ("Vrij", false, "Vrije tijd in seconden, zonder raster"),
                    ("Puls", true, "Werk met tempo, tellen en een raster"),
                ] {
                    let mode = action(ui, text, self.pulse == pulse).on_hover_text(help);
                    if mode.clicked()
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
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), 60.),
                    Layout::top_down(Align::Max),
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 0.;
                        ui.spacing_mut().interact_size.y = 20.;
                        ui.allocate_ui_with_layout(vec2(ui.available_width(), 29.), Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .keycap("Instellingen")
                                .on_hover_text("Studio-instellingen · Ctrl+,")
                                .clicked()
                            {
                                self.open_settings();
                            }
                            if ui.add(Keycap::selectable(self.sounds_open, "Klanken").accent(NEON)).clicked() {
                                self.toggle_sounds_drawer();
                            }
                            let meter_width: f32 = if tight {
                                36.
                            } else if narrow {
                                48.
                            } else {
                                70.
                            };
                            ui.add_space(if narrow { 3. } else { 6. });
                            ui.allocate_ui_with_layout(
                                vec2(meter_width.max(93.), 32.),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(label("MASTER"));
                                        let peak = self.position.master[0].max(self.position.master[1]);
                                        ui.label(small(if peak > 0. { format!("{:.1} dB", 20. * peak.log10()) } else { "-∞ dB".into() }).color(GOLD));
                                    });
                                    ui.add_space(4.);
                                    meter(ui, self.position.master, vec2(meter_width, 11.));
                                },
                            );
                            ui.add_space(if narrow { 3. } else { 6. });
                            if ui
                                .keycap("Opnieuw")
                                .on_hover_text("Opnieuw · Ctrl+Shift+Z of Ctrl+Y")
                                .clicked()
                            {
                                self.history(true);
                            }
                            if ui.keycap("Ongedaan").on_hover_text("Ongedaan · Ctrl+Z").clicked() {
                                self.history(false);
                            }
                        });
                        ui.allocate_ui_with_layout(vec2(ui.available_width(), 25.), Layout::right_to_left(Align::Center), |ui| {
                            if self.position.dropouts > 0 {
                                ui.label(
                                    RichText::new(format!("Xrun {}", self.position.dropouts))
                                        .size(11.)
                                        .color(CLIP),
                                )
                                .on_hover_text(
                                    "Aantal haperingen sinds de uitvoer is geopend. Een grotere buffer in Instellingen helpt.",
                                );
                            }
                            let listening = self.monitoring || self.audio_capture.is_some();
                            if listening {
                                meter(ui, self.position.input.unwrap_or_default(), vec2(36., 9.))
                                    .on_hover_text("Invoerniveau");
                            }
                            if action(ui, if viewport_w < 1150. { "Hoor in" } else { "Invoer horen" }, self.monitoring)
                                .on_hover_text("Hoor je invoer direct.")
                                .clicked()
                            {
                                self.monitoring = !self.monitoring;
                                self.audio(AudioCommand::Monitor(self.monitoring));
                            }
                            if ui
                                .add_enabled(
                                    self.doc.is_some(),
                                    Keycap::new(if viewport_w < 1150. { "Vang" } else { "Vang klank" }),
                                )
                                .on_hover_text(
                                    "Bewaar de laatste vier seconden als nieuwe klank.",
                                )
                                .clicked()
                            {
                                self.capture_remainder();
                            }
                            self.bewaar_spel(ui);
                            let stillness = crate::stillness::moon_button(ui, self.doc.is_some());
                            spotlight(ui, SpotlightTarget::Luisterstilte, stillness.rect);
                        self.note_hover(&stillness, "Luisterstilte", "Luister met alleen de beweging van het geluid en raak de klank rechtstreeks aan.", Some("Tab"));
                            if stillness.clicked() {
                                self.enter_stillness();
                            }
                        });
                    },
                );
            },
        );
    }

    fn bewaar_spel(&mut self, ui: &mut Ui) {
        let now_s = self.live_memory_now();
        if !self.can_harvest_live_memory(now_s) {
            return;
        }
        ui.ctx().request_repaint_after(Duration::from_millis(250));
        let button = ui.add(
            Keycap::new(strong("Bewaar spel", 12.).color(GOLD))
                .primary()
                .led(GOLD),
        );
        self.note_hover(
            &button,
            "Bewaar gespeelde noten",
            "Zet je laatst gespeelde noten op je spoor, ook als je niet opnam.",
            Some("Shift+R"),
        );
        if button
            .on_hover_text("Bewaar gespeelde noten · Shift+R")
            .clicked()
        {
            self.harvest_live_memory(now_s);
        }
    }

    pub(super) fn paint_transport_glow(&self, ui: &Ui, rect: Rect, control: TransportControl) {
        changed_frame(
            ui.painter(),
            rect.expand(1.),
            4.,
            self.control_lights()
                .level(|| GlowTarget::Transport(control)),
        );
    }

    fn light_controls(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        let light = self
            .wheel_light
            .map_or(doc.project.light, |(light, _)| light);
        let day = light >= 0.5;
        let response = glyphs::button(
            ui,
            Mark::DayNight,
            if day { "Dag" } else { "Nacht" },
            !day,
            (1.0 - light) as f32,
        );
        self.paint_transport_glow(ui, response.rect, TransportControl::Light);
        self.note_hover(
            &response,
            "Dag en nacht",
            "In de nacht klinken sporen aan de oppervlakte zachter. Diepe sporen blijven goed hoorbaar.",
            Some("Modulatiewiel op je MIDI-klavier"),
        );
        if response.clicked() && self.live_agent_draft.is_none() {
            let light = if day { 0. } else { 1. };
            self.wheel_light = None;
            self.audio(AudioCommand::ProjectLight(light));
            let mut project = doc.project.clone();
            project.light = light;
            self.edit(doc, project);
        }
        if let Some(Channel::Track(name)) = self.track.clone()
            && let Some(track) = doc.project.tracks.get(&name)
        {
            let depth_button = glyphs::button(ui, Mark::Depth, "Diepte", false, 0.0);
            let light = self
                .control_lights()
                .level(|| GlowTarget::Field(name.clone()));
            changed_frame(ui.painter(), depth_button.rect, 4., light);
            egui::Popup::menu(&depth_button).show(|ui| {
                for (label, depth) in [
                    ("Oppervlak", 0.),
                    ("Ondiep", 0.22),
                    ("Anker", 0.45),
                    ("Diep", 0.75),
                ] {
                    if ui
                        .select_keycap(track.depth.unwrap_or_default() == depth, label)
                        .clicked()
                    {
                        let mut project = doc.project.clone();
                        project.tracks.get_mut(&name).unwrap().depth = Some(depth);
                        self.edit(doc, project);
                        ui.close();
                    }
                }
            });
            self.note_hover(&depth_button, "Diepte", "Plaats dit spoor verder van het oppervlak. Met meer diepte klinkt het zachter en donkerder en blijft het beter hoorbaar in de nacht.", None);
        }
    }

    fn pulse_fields(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        ui.allocate_ui_with_layout(vec2(56., 43.), Layout::top_down(Align::Min), |ui| {
            ui.label(label("BPM"));
            ui.add_space(3.);
            let (edited, field) = theme::text_field_response(
                ui,
                Id::unique("transport_bpm"),
                &doc.project.tempo_bpm.to_string(),
                44.,
                "·",
            );
            self.paint_transport_glow(ui, field.rect, TransportControl::Tempo);
            if let Some(text) = edited {
                match text.trim().parse::<f64>() {
                    Ok(bpm) if (20. ..=400.).contains(&bpm) => {
                        let mut p = doc.project.clone();
                        p.tempo_bpm = bpm;
                        self.edit(doc, p);
                    }
                    _ => self.error("Kies een tempo tussen 20 en 400 BPM."),
                }
            }
        });

        if ui
            .small_keycap("Tap")
            .on_hover_text("Tik het tempo aan")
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
        if action(ui, "Raster", self.snap)
            .on_hover_text("Laat noten en clips op het raster vallen · G")
            .clicked()
        {
            self.snap = !self.snap;
        }
        let click_label = if ui.ctx().content_rect().width() <= 1320. {
            "Telklik"
        } else {
            "Metronoom"
        };
        if action(ui, click_label, self.metronome)
            .on_hover_text("Metronoom tijdens het afspelen")
            .clicked()
        {
            self.metronome = !self.metronome;
        }
    }

    pub(crate) fn proef_summary(&self) -> Option<&crate::guide::ProefSummary> {
        let (change, proof) = self
            .pending_change
            .as_ref()
            .zip(self.guide.proef.as_ref())?;
        (proof.text == change.proposed_text)
            .then_some(proof.summary.as_ref())
            .flatten()
    }

    pub(crate) fn preview_bar_height(&self) -> f32 {
        if self.proef_summary().is_some() {
            76.
        } else {
            58.
        }
    }

    /// Before and After of the assistant's draft, heard live, kept or discarded in one click.
    pub(crate) fn preview_bar(&mut self, ui: &mut Ui) {
        let Some(change) = &self.pending_change else {
            return;
        };
        // A pointer press belongs to the revision painted on that frame.
        let revision = Id::unique((&change.dir, &change.proposed_text));
        let live = self.live_agent_draft.is_some();
        let saving = self.pending || self.queued;
        let needs_before = !self.can_keep_proef();
        let can_keep = !live && !saving && !needs_before;
        let disabled_reason = if live {
            "Stop Agent Nada om dit voorstel te kiezen"
        } else if saving {
            "Je bewerking wordt opgeslagen…"
        } else {
            "Luister eerst naar je huidige stuk"
        };
        let chips = diff_chips(&change.diff);
        let explanation = self.proef_summary().map(|summary| summary.text.as_str());
        let mut hear = None;
        let mut keep = None;
        let mut discard = false;
        let strip = Frame::new()
            .fill(OBSIDIAN)
            .corner_radius(6)
            .inner_margin(egui::Margin::symmetric(6, 4))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.push_id(revision, |ui| ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.;
                    ui.label(theme::preview_badge());
                    let lesson=self.tutorial_goal().is_some();
                    for (text, after) in [(if lesson{"Voor"}else{"Mijn stuk"}, false), (if lesson{"Na"}else{"Voorstel"}, true)] {
                        let key = Keycap::selectable(self.hear_after == after, text);
                        let key = if !after && !live && !saving && needs_before { key.corner_light(GOLD.into()) } else { key };
                        if ui.add_enabled(!live, key)
                            .on_hover_text(if after { "Hoor het voorstel" } else { "Hoor je huidige stuk" })
                            .clicked()
                        {
                            hear = Some(after);
                        }
                    }
                    if ui.add_enabled(can_keep, Keycap::new(strong(if lesson{"Behoud"}else{"Zet in mijn stuk"}, 13.).color(GOLD)).accent(GOLD).selected(can_keep))
                        .on_hover_text("Bewaar als één stap die je ongedaan kunt maken")
                        .on_disabled_hover_text(disabled_reason)
                        .clicked()
                    {
                        keep = Some(false);
                    }
                    discard = ui
                        .add_enabled(!live, Keycap::new(if lesson {"Verwerp"} else if self.main_mode == crate::MainMode::Guide {
                            "Laat vallen"
                        } else {
                            "Weggooien"
                        }))
                        .on_disabled_hover_text(disabled_reason)
                        .clicked();
                    if !live && !can_keep {
                        ui.label(small(disabled_reason).color(GOLD));
                    }
                    if self.keep_conflict.is_some()
                        && ui.add_enabled(!live && !saving, Keycap::new("Bewaar AI-versie"))
                            .on_hover_text("Bewaar het hele voorstel. Je eigen bewerking blijft in de geschiedenis.")
                            .clicked()
                    {
                        keep = Some(true);
                    }
                }));
                if let Some(explanation) = explanation {
                    ui.label(small(explanation)).on_hover_text(change.diff.summary_lines.join("\n"));
                } else if let Some(chip) = chips.first() {
                    let extra = chips.len().saturating_sub(1);
                    let label = if extra == 0 { chip.clone() } else { format!("{chip}  +{extra}") };
                    ui.add(egui::Label::new(small(label)).truncate()).on_hover_text(chips.join("\n"));
                }
            });
        theme::paint_preview_strip(ui.painter(), strip.response.rect);
        if let Some(after) = hear {
            self.hear_change(after);
        }
        if let Some(force) = keep {
            self.keep_change(force);
        }
        if discard {
            self.discard_change();
            self.notice("Voorstel weggegooid");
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
            if self.editor == Editor::Devices
                && let Some(track) = &self.track
            {
                let phrase = self.clip.and_then(|index| {
                    let clip = track.track(&doc.project)?.clips.get(index)?;
                    Some(match clip {
                        Clip::Audio(audio) => audio.sound.clone(),
                        Clip::Notes(_) => format!("Frase {}", index + 1),
                    })
                });
                let track_label = display_nl::human_label(track.name());
                let heading = phrase.map_or_else(
                    || track_label.to_string(),
                    |phrase| format!("{track_label} · {phrase}"),
                );
                let name = match track {
                    Channel::Track(name) => Some(name.clone()),
                    _ => None,
                };
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.;
                    ui.set_max_width((ui.available_width() - 3.).max(1.));
                    ui.add(egui::Label::new(strong(heading, 13.).color(GOLD)).truncate());
                    if let Some(name) = name {
                        self.studio_sound_lab_button(ui, doc, &name);
                    }
                });
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                for (text, editor) in [
                    ("Rack", Editor::Devices),
                    ("Noten", Editor::Notes),
                    ("Paint", Editor::Paint),
                ] {
                    let key = tab(ui, text, self.editor == editor);
                    match editor {
                        Editor::Devices => spotlight(ui, SpotlightTarget::Rack, key.rect),
                        Editor::Notes => spotlight(ui, SpotlightTarget::Noten, key.rect),
                        Editor::Paint => spotlight(ui, SpotlightTarget::Paint, key.rect),
                    }
                    if key.clicked() {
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
            });
        });
        let line = ui.next_widget_position();
        ui.painter()
            .hline(ui.max_rect().x_range(), line.y, Stroke::new(1.0_f32, LINE));
        match self.editor {
            Editor::Devices => self.devices_panel(ui, doc),
            Editor::Notes => self.piano_panel(ui, doc),
            Editor::Paint => self.paint_panel(ui, doc),
        }
    }

    pub fn sounds_panel(&mut self, ui: &mut Ui) {
        use crate::library_ui::SoundsDrawerTab;
        let doc = self.doc.clone();
        ui.painter().vline(
            ui.max_rect().left(),
            ui.max_rect().y_range(),
            Stroke::new(1., LINE),
        );
        paint_brushed_surface(ui, ui.max_rect(), 0., 0.62, false);
        frame(PANEL.gamma_multiply(0.82), 10, 9).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(5., 5.);
            let mut close = false;
            ui.horizontal(|ui| {
                if doc.is_some() {
                    for (tab, text) in [
                        (SoundsDrawerTab::ThisPiece, "Dit stuk"),
                        (SoundsDrawerTab::Library, "Bibliotheek"),
                    ] {
                        if ui
                            .add(Keycap::selectable(self.library.tab == tab, text).small())
                            .clicked()
                            && self.library.tab != tab
                        {
                            self.release_audition(&AuditionOwner::SoundLibrary);
                            self.library.tab = tab;
                        }
                    }
                } else {
                    self.library.tab = SoundsDrawerTab::Library;
                    ui.label(strong("Bibliotheek", 17.));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = ui
                        .small_keycap("×")
                        .on_hover_text("Sluit Klanken")
                        .clicked();
                });
            });
            if close {
                self.set_sounds_drawer(false);
            } else if let Some(doc) = doc.filter(|_| self.library.tab == SoundsDrawerTab::ThisPiece)
            {
                self.project_sounds(ui, &doc);
            } else {
                self.library_drawer_contents(ui);
            }
        });
    }

    fn project_sounds(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.label(strong("Klanken", 21.));
                self.voice_mic_button(
                    ui, crate::voice_mic::VoiceTarget::Sounds, "Neem stem op", "Stem in Klanken",
                    "Zing, spreek of beatbox. Je opname staat direct klaar om te beluisteren of naar een spoor te slepen.",
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action(ui, if self.sound.composer { "−" } else { "+ Maak" }, false)
                        .on_hover_text("Toon of verberg de klankmaker")
                        .clicked()
                    {
                        self.sound.composer = !self.sound.composer;
                    }
                });
            });
            ui.add_space(4.);
            ui.label(small(if doc.project.sounds.is_empty() {
                "Maak of neem een klank op, of sleep een WAV hierheen."
            } else {
                "Sleep naar de tijdlijn of een spoor."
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
                        let playing = self.audition.sound_name() == Some(name);
                        let seconds = doc.assets.waveform(name).map_or(0., |w| {
                            w.frames() as f64 / f64::from(nada_core::SAMPLE_RATE)
                        });
                        let missing = doc.assets.media_error(name);
                        let mut data = vec![missing.map_or_else(
                            || format!("{seconds:.2} s"),
                            |_| format!("Ontbreekt · {}", sound.file),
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
                                if glyphs::icon_button(
                                    ui,
                                    if playing { Mark::Stop } else { Mark::Play },
                                    playing,
                                    &format!("Beluister {name}"),
                                    0.0,
                                )
                                .clicked()
                                {
                                    if playing {
                                        self.release_audition(&AuditionOwner::SoundLibrary);
                                    } else if let Some(frames) = doc.assets.sound_frames(name) {
                                        self.audition_library(name, frames);
                                    }
                                }
                                if missing.is_none() && glyphs::library_star(ui, true, "Bewaar opname in Bibliotheek").clicked() {
                                    self.save_library_sample(doc, name);
                                }
                                let payload = SoundDrag(name.clone());
                                let drag =
                                    ui.dnd_drag_source(ui.scope_id().with(name), payload, |ui| {
                                        ui.vertical(|ui| {
                                            ui.add(egui::Label::new(strong(name, 14.)).truncate());
                                            ui.label(small(data.join("  ·  ")));
                                        });
                                    });
                                if let Some(hint) = missing.or(sound.prompt.as_deref()) {
                                    drag.response.on_hover_text(hint);
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if !used.contains(name.as_str())
                                        && ui
                                            .small_keycap("×")
                                            .on_hover_text("Verwijder deze ongebruikte klank")
                                            .clicked()
                                    {
                                        remove = Some(name.clone());
                                    }
                                    ui.keycap_menu(small("Vorm om ↓"), |ui| {
                                        if ui.keycap("Maak een speelbare kruisklank").clicked() {
                                            chimera = Some(name.clone());
                                            ui.close();
                                        }
                                        if ui.keycap("Maak een liggende toon van je stem").clicked()
                                        {
                                            neural_drone = Some(name.clone());
                                            ui.close();
                                        }
                                        if ui
                                            .keycap("Knip in stukjes en speel akkoorden")
                                            .clicked()
                                        {
                                            chop_sampler = Some((name.clone(), seconds));
                                            ui.close();
                                        }
                                        if all_sound_names.len() >= 2 {
                                            ui.keycap_menu(
                                                "Vervorm samen met…",
                                                |ui| {
                                                    for other in &all_sound_names {
                                                        if other == name {
                                                            continue;
                                                        }
                                                        if ui
                                                            .keycap(format!("{name} ↔ {other}"))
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
                                        if ui.keycap("Spraakpauzes → Stijgboog").clicked() {
                                            speech_pauses = Some(name.clone());
                                            ui.close();
                                        }
                                        if ui.keycap("Spraakritme → slagwerk").clicked() {
                                            speech_kala = Some(name.clone());
                                            ui.close();
                                        }
                                        if ui.keycap("Spraakmelodie → fluit").clicked() {
                                            speech_bansuri = Some(name.clone());
                                            ui.close();
                                        }
                                    });
                                    if ui
                                        .small_keycap(small("Paint"))
                                        .on_hover_text("Bewerk in Paint")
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
                            if ui.keycap("Paint").clicked() {
                                paint = Some(name.clone());
                                ui.close();
                            }
                            if ui.keycap("Vervorm in Kruisklank").clicked() {
                                chimera = Some(name.clone());
                                ui.close();
                            }
                            if ui.keycap("Maak een liggende toon van je stem").clicked() {
                                neural_drone = Some(name.clone());
                                ui.close();
                            }
                            if ui.keycap("Spraakpauzes → Stijgboog").clicked() {
                                speech_pauses = Some(name.clone());
                                ui.close();
                            }
                            if ui.keycap("Spraakritme → slagwerk").clicked() {
                                speech_kala = Some(name.clone());
                                ui.close();
                            }
                            if ui.keycap("Spraakmelodie → fluit").clicked() {
                                speech_bansuri = Some(name.clone());
                                ui.close();
                            }
                            ui.separator();
                            if ui.keycap("Vorm klank om…").clicked() {
                                alchemy = Some((Mode::Transform, name.clone()));
                                ui.close();
                            }
                            if ui.keycap("Variaties maken").clicked() {
                                alchemy = Some((Mode::Variations, name.clone()));
                                ui.close();
                            }
                            if !used.contains(name.as_str()) {
                                ui.separator();
                                if ui.keycap("Verwijder").clicked() {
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
                self.notice(format!("{name} verwijderd · Ongedaan zet de klank terug"));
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
                            "{name} klinkt als een liggende toon op {track}"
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
                            "{name} opgeknipt voor akkoorden op {track}"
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
                            "{a} ↔ {b} omgevormd tot {} via {}",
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
                    "{} spraakpauzes uit {name} omgezet naar Stijgboog",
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
                    "{} lettergrepen uit {name} vertaald naar ritme op {track}",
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
                    "De bamboefluit speelt nu de melodie uit {name} op {}", display_nl::human_label(&track)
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
                    ui.label(label("KLAAR OM TE BELUISTEREN"));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !self.staged.is_empty() && ui.small_keycap("Alles weggooien").clicked() {
                            discard_all = true;
                        }
                    });
                });
                if let Some(job) = &self.stage_job {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        let text = job.progress.as_ref().map_or_else(
                            || "Starten…".to_owned(),
                            |p| {
                                format!(
                                    "Take {} van {} · {}",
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
                    let owner = AuditionOwner::staging(&take.path);
                    let playing = self.audition.is(&owner);
                    let seconds = take.frames.len() as f64 / f64::from(nada_core::SAMPLE_RATE);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.;
                        if glyphs::icon_button(
                            ui,
                            if playing { Mark::Stop } else { Mark::Play },
                            playing,
                            &format!("Beluister {}", take.name),
                            0.0,
                        )
                        .clicked()
                        {
                            hear = Some((owner, (!playing).then(|| take.frames.clone())));
                        }
                        ui.label(strong(&take.name, 13.))
                            .on_hover_text(take.sound.prompt.as_deref().unwrap_or_default());
                        ui.label(small(format!("{seconds:.1} s")));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_keycap("×").on_hover_text("Weggooien").clicked() {
                                discard = Some(i);
                            }
                            if action(ui, "Bewaar", true)
                                .on_hover_text("Voeg toe aan de klanken van je stuk")
                                .clicked()
                            {
                                keep = Some(i);
                            }
                        });
                    });
                }
            });
        if let Some((owner, frames)) = hear {
            if let Some(frames) = frames {
                self.audition_oneshot(owner, frames);
            } else {
                self.release_audition(&owner);
            }
        }
        if let Some(i) = keep {
            self.send(Command::Keep(self.staged[i].clone()));
        }
        if let Some(i) = discard {
            let take = self.staged.remove(i);
            self.release_audition(&AuditionOwner::staging(&take.path));
            let _ = fs::remove_file(&take.path);
        }
        if discard_all {
            for take in std::mem::take(&mut self.staged) {
                self.release_audition(&AuditionOwner::staging(&take.path));
                let _ = fs::remove_file(&take.path);
            }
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
        self.return_to_agent_chat();
        self.sound.error = None;
        self.sound.hint = None;
        self.library_for_project_sounds();
    }

    pub(crate) fn sound_maker(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        ui.spacing_mut().item_spacing = vec2(6., 6.);
        ui.label(strong("Maak een klank", 18.));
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
                        ui.select_keycap_value(&mut self.sound.mode, mode, mode.title());
                    }
                });
            let width = ui.available_width() - 8.;
            ui.add(
                TextEdit::singleline(&mut self.sound.name)
                    .desired_width(width)
                    .hint_text("Naam van de klank"),
            );
            if !self.sound.prompt.is_empty() {
                ui.label(small(&self.sound.prompt));
            }
            if cockpit_button(ui, "Beschrijf de klank aan Agent Nada →", false).clicked() {
                self.edit_sound_prompt();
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
                        "Bron (optioneel)"
                    } else {
                        "Kies een bronklank"
                    }
                } else {
                    source.as_str()
                };
                ComboBox::from_id_salt(("sound_source", i))
                    .selected_text(text)
                    .width(width)
                    .show_ui(ui, |ui| {
                        if mode == Mode::Variations {
                            ui.select_keycap_value(source, String::new(), "Geen bron");
                        }
                        for name in doc.project.sounds.keys() {
                            ui.select_keycap_value(source, name.clone(), name);
                        }
                    });
            }
            if mode == Mode::Blend {
                ui.horizontal(|ui| {
                    ui.label(small("A"));
                    ui.add(
                        egui::Slider::new(&mut self.sound.blend_ratio, 0.0..=1.).show_value(false),
                    )
                    .on_hover_text("Geef de eerste of de tweede klank meer gewicht");
                    ui.label(small("B"));
                });
            }
            if mode == Mode::Sketch {
                let recording = self.audio_capture == Some(true);
                ui.horizontal(|ui| {
                    if ui
                        .keycap(if recording {
                            "Stop de opname"
                        } else {
                            "Neem een neurie op"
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
                    "Neurie, zing of beatbox. De schets komt bij de klanken van dit stuk.",
                ));
            }
            ui.horizontal(|ui| {
                ui.label(small("Duur"));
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
                    ui.label(small("Sterkte"));
                    ui.add(egui::Slider::new(&mut self.sound.strength, 0.0..=1.).show_value(true))
                        .on_hover_text("Hoe sterk de klank mag afwijken van de bron");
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
                        ui.select_keycap_value(
                            &mut self.sound.provider,
                            provider,
                            provider_text(provider),
                        );
                    }
                });
            if self.sound.provider == SoundProvider::Lyria {
                for (text, value) in [
                    ("Dichtheid", &mut self.sound.density),
                    ("Helderheid", &mut self.sound.brightness),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(small(text));
                        ui.add(egui::Slider::new(value, 0.0..=1.).show_value(false));
                    });
                }
            }
            ui.horizontal(|ui| {
                ui.keycap_toggle(&mut self.sound.fit_tempo, "Pas tempo aan")
                    .on_hover_text("Rek de klank uit naar het tempo van je stuk");
                ui.keycap_toggle(&mut self.sound.fit_key, "Stem klank af")
                    .on_hover_text("Stem af op de toonsoort bij de afspeelkop");
                if self.sound.fit_tempo {
                    ui.keycap_toggle(&mut self.sound.loop_audio, "Knip op hele maten");
                }
            });
            let shares_recording = self.sound.sources[..count].iter().any(|name| {
                doc.project.sounds.get(name).is_some_and(|source| {
                    doc.project
                        .sounds
                        .values()
                        .any(|sound| sound.file == source.file && sound.is_microphone_source())
                })
            });
            let (make, hint) = if shares_recording {
                (
                    "Deel opname en maak takes",
                    "Stuurt je opname naar de gekozen dienst om takes te maken",
                )
            } else {
                (
                    "Maak takes",
                    "Beluister de takes hierboven en bewaar wat je wilt gebruiken",
                )
            };
            let titled = !self.sound.name.trim().is_empty();
            let described = !self.sound.prompt.trim().is_empty() || mode != Mode::Text;
            let ready = mode == Mode::Text
                || mode == Mode::Variations
                || (0..count).all(|i| doc.project.sounds.contains_key(&self.sound.sources[i]));
            if ui
                .add_enabled(
                    titled && described && ready,
                    Keycap::new(strong(make, 13.).color(GOLD))
                        .accent(GOLD)
                        .selected(true),
                )
                .on_hover_text(hint)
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
                        self.notice("Maakt takes…");
                    }
                    Err(error) => self.sound.error = Some(error),
                }
            }
        });
        if busy && ui.keycap("Annuleren").clicked() {
            self.cancel_stage();
            self.notice("Maken van takes gestopt");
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
        self.start_export_with_range_from(ctx, settings, range, true, self.tutorial_entry());
    }

    pub(crate) fn start_export_with_range_from(
        &mut self,
        ctx: &Context,
        mut settings: dialogs::ExportSettings,
        range: Option<std::ops::Range<f64>>,
        from_dialog: bool,
        lesson: Option<StepSnapshot>,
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
                    .retain(|queued| !queued.from_dialog);
            }
            let waiting_master = self.master_job.is_some();
            self.pending_exports_after_master.push_back(QueuedExport {
                settings,
                range,
                from_dialog,
                lesson,
            });
            self.notice(if waiting_master {
                "Export start automatisch zodra je mix klaar is…"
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
            let _ = send.send(ExportReply::Done(result, lesson));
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
                        .retain(|queued| !queued.from_dialog);
                    if self.export_job.is_some() {
                        self.notice("The export finishes in the background");
                    }
                }
                dialogs::ExportDialogAction::None => {
                    if ctx.input(|i| i.key_pressed(Key::Escape)) && state.progress.is_none() {
                        self.pending_exports_after_master
                            .retain(|queued| !queued.from_dialog);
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
                ProjectAction::Open => "Open een project",
                ProjectAction::SaveAs | ProjectAction::Export => "Save as folder",
            };
            let mut close_journey_dialog = false;
            egui::Window::new(title)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .collapsible(false)
                .resizable(false)
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.set_width(430.);
                    ui.label(small(match dialog.action {
                        ProjectAction::Open => "Kies de map van je stuk.",
                        _ => "Choose a folder for the project and its sounds.",
                    }));
                    let mut path = None;
                    let mut open_clicked = false;
                    ui.horizontal(|ui| {
                        path = Some(
                            ui.add(
                                TextEdit::singleline(&mut dialog.path)
                                    .desired_width(ui.available_width() - 170.)
                                    .id(Id::unique("folder_path"))
                                    .hint_text("Pad naar projectmap"),
                            ),
                        );
                        if ui
                            .add_enabled(dialog.browse.is_none(), Keycap::new("Bladeren…"))
                            .clicked()
                        {
                            let start = (!dialog.path.trim().is_empty())
                                .then(|| PathBuf::from(dialog.path.trim()));
                            match dialogs::pick_folder(ctx, title, start.as_deref()) {
                                Ok(job) => dialog.browse = Some(job),
                                Err(_) => {
                                    dialog.note = Some("Typ het pad naar je projectmap.".into());
                                }
                            }
                        }
                        if matches!(dialog.action, ProjectAction::Open) {
                            open_clicked = ui
                                .add_enabled(
                                    !dialog.path.trim().is_empty(),
                                    Keycap::selectable(true, strong("Openen", 13.).color(GOLD))
                                        .accent(GOLD),
                                )
                                .clicked();
                        }
                    });
                    if self.tutorial_active() {
                        close_journey_dialog = ui.small_keycap("Sluiten").clicked();
                    }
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
                        && (open_clicked
                            || (!matches!(dialog.action, ProjectAction::Open)
                                && action(ui, title, true).clicked())
                            || path.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
                });
            if close_journey_dialog {
                open = false;
                submit = false;
            }
            if submit {
                let path = PathBuf::from(dialog.path.trim());
                match dialog.action {
                    ProjectAction::Open => self.open_document(path),
                    ProjectAction::SaveAs | ProjectAction::Export => {
                        self.replace_document(Command::SaveAs(path));
                    }
                }
            } else if open && !ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.dialog = Some(dialog);
            }
        }
        if self.settings {
            let mut open = true;
            let mut save = false;
            let mut close_journey_settings = false;
            egui::Window::new("Instellingen")
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .vscroll(true)
                .min_height((ctx.content_rect().height() - 200.).clamp(300., 640.))
                .show(ctx, |ui| {
                    ui.set_width(480.);
                    ui.label(label("AUDIO EN MIDI"));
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
                        "Stil (testsessie)"
                    } else {
                        "Systeemstandaard"
                    };
                    device_select(ui, "Uitvoer", default, &mut self.prefs.output, outputs);
                    let previous = self.prefs.input.clone();
                    device_select(
                        ui,
                        "Invoer",
                        "Systeemstandaard",
                        &mut self.prefs.input,
                        inputs,
                    );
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
                    ComboBox::from_label("MIDI-invoer")
                        .selected_text(
                            self.prefs
                                .midi
                                .as_deref()
                                .unwrap_or("Alle aangesloten poorten"),
                        )
                        .width(215.)
                        .show_ui(ui, |ui| {
                            ui.select_keycap_value(
                                &mut self.prefs.midi,
                                None,
                                "Alle aangesloten poorten",
                            );
                            for port in &self.midi_ports {
                                ui.select_keycap_value(
                                    &mut self.prefs.midi,
                                    Some(port.clone()),
                                    port,
                                );
                            }
                        });
                    let auto_buffer_label = if cfg!(target_os = "linux") {
                        "Auto (PulseAudio / 1024)"
                    } else {
                        "Systeemstandaard"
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
                            ui.select_keycap_value(&mut self.prefs.buffer, None, auto_buffer_label);
                            for size in [64, 128, 256, 512, 1024, 2048, 4096] {
                                ui.select_keycap_value(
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
                        ui.label("Correctie invoervertraging");
                    });
                    ui.keycap_toggle(&mut self.prefs.count_in, "Tel één maat af voor de opname");
                    ui.keycap_toggle(&mut self.prefs.reduced_motion, "Minder beweging");
                    ui.separator();
                    ui.label(label("AGENT NADA"));
                    let provider: AssistantProvider =
                        self.prefs.provider.parse().unwrap_or_default();
                    ComboBox::from_label("Aanbieder")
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
                                    .select_keycap(provider == choice, provider_name(choice))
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
                            (_, true) => "Standaard van aanbieder",
                            (Some((_, name)), _) => name,
                            (None, false) => "Custom",
                        })
                        .width(215.)
                        .show_ui(ui, |ui| {
                            ui.select_keycap_value(
                                &mut self.prefs.model,
                                String::new(),
                                "Standaard van aanbieder",
                            );
                            for (id, name) in models {
                                ui.select_keycap_value(
                                    &mut self.prefs.model,
                                    (*id).to_owned(),
                                    *name,
                                );
                            }
                        });
                    ui.horizontal(|ui| {
                        ui.add(
                            TextEdit::singleline(&mut self.prefs.model)
                                .desired_width(206.)
                                .hint_text("Of typ een modelnaam"),
                        );
                        ui.label(small("Eigen model"));
                    });
                    ComboBox::from_label("Denkdiepte")
                        .selected_text(if self.prefs.effort.is_empty() {
                            "Uit instellingen"
                        } else {
                            &self.prefs.effort
                        })
                        .width(215.)
                        .show_ui(ui, |ui| {
                            for (value, title) in [
                                ("", "Uit instellingen"),
                                ("low", "Low"),
                                ("medium", "Medium"),
                                ("high", "High"),
                                ("xhigh", "Extra high"),
                                ("max", "Max"),
                            ] {
                                ui.select_keycap_value(&mut self.prefs.effort, value.into(), title);
                            }
                        });
                    ui.separator();
                    ui.label(label("API-SLEUTELS"));
                    if let Some(keys) = &mut self.api_keys
                        && dialogs::draw_api_keys_section(ui, keys)
                    {
                        keys.refresh();
                    }
                    ui.add_space(9.);
                    save = action(ui, "Toepassen", true).clicked();
                    if self.tutorial_active() {
                        close_journey_settings = ui.small_keycap("Sluiten").clicked();
                    }
                });
            if save {
                ctx.global_style_mut(|s| {
                    s.animation_time = theme::animation_time(self.prefs.reduced_motion)
                });
                self.audio(AudioCommand::Setup(self.prefs.clone()));
                self.send(Command::SavePreferences(self.prefs.clone()));
                self.send(Command::RestartAudio);
                self.notice("Instellingen toegepast");
            }
            self.settings = open
                && !save
                && !close_journey_settings
                && !ctx.input(|i| i.key_pressed(Key::Escape));
            if !self.settings {
                self.sync_agent_provider();
            }
        }
    }
}

fn shortcut_group(ui: &mut Ui, title: &str, rows: &[(&str, &str)]) {
    let frame = cockpit_frame(false)
        .fill(INK)
        .inner_margin(egui::Margin::symmetric(13, 10));
    brushed_frame(ui, frame, 0.53, false, |ui| {
        ui.set_min_size(vec2(ui.available_width(), 148.));
        ui.spacing_mut().item_spacing = vec2(11., 6.);
        ui.heading(strong(title, 15.).color(BONE));
        let key_slot = vec2(82., 22.);
        for &(key, meaning) in rows {
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(key_slot, Layout::left_to_right(Align::Center), |ui| {
                    ui.set_min_size(key_slot);
                    keycap_legend(ui, key);
                });
                ui.label(RichText::new(meaning).size(13.5).color(MUTED));
            });
        }
    });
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
            ui.select_keycap_value(selected, None, default);
            for d in devices {
                ui.select_keycap_value(selected, Some(d.id.clone()), &d.name);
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
        InputChannels::Mono(n) => format!("Ingang {n} (mono)"),
        InputChannels::Stereo(left, right) => format!("Ingangen {left} + {right} (stereo)"),
    };
    let active = selected.or_else(|| available.map(InputChannels::first));
    let current = match (available, channels) {
        (Some(n), _) => {
            let choice = active.unwrap_or_else(|| InputChannels::first(n));
            if choice.fits(n) {
                text(choice)
            } else {
                format!("{} niet beschikbaar", text(choice))
            }
        }
        (None, Some(_)) => "Invoer niet beschikbaar".into(),
        (None, None) => "Invoer zoeken…".into(),
    };
    ui.horizontal(|ui| {
        let response = ui
            .add_enabled_ui(available.is_some(), |ui| {
                ComboBox::from_label("Opnamebron")
                    .selected_text(current)
                    .width(215.)
                    .show_ui(ui, |ui| {
                        let n = available.unwrap_or_default();
                        let mut option = |ui: &mut Ui, choice| {
                            if ui
                                .select_keycap(active == Some(choice), text(choice))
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
            let unit = if n == 1 { "kanaal" } else { "kanalen" };
            let label = ui.label(small(format!("{n} {unit}")));
            if system_default {
                label.on_hover_text("Het systeem kan invoerkanalen samenvoegen.");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_ui::{TestUi, text_rect, text_rects};

    #[test]
    fn arrangement_toolbar_fits_when_klanken_replaces_the_agent_drawer() {
        let mut ui = TestUi::new();
        ui.size = vec2(1280., 760.);
        ui.open_empty_project();
        ui.studio.agent_nada.open = true;
        let frame = ui.draw(vec![]);
        assert!(!ui.studio.sounds_open);
        ui.click(text_rect(&frame, "Klanken").center());
        assert!(ui.studio.sounds_open);
        assert!(!ui.studio.agent_drawer_visible());
        let frame = ui.draw(vec![]);
        let drawer = crate::test_ui::text_rects(&frame, "Dit stuk")
            .into_iter()
            .find(|rect| rect.center().x > 992.)
            .unwrap();
        let labels = [
            "Tijdlijn",
            "Klankveld",
            "Mixer",
            "Zielen",
            "Zoom",
            "Levend",
            "Stijgboog",
            "Warp",
            "Volg",
            "+ Spoor",
        ];
        let mut placed = Vec::new();
        for label in labels {
            let rect = text_rect(&frame, label);
            assert!(
                rect.right() < drawer.left(),
                "{label} overlaps the sound drawer"
            );
            for (other, occupied) in &placed {
                assert!(
                    !rect.expand(2.).intersects(*occupied),
                    "{label} overlaps {other}"
                );
            }
            placed.push((label, rect));
        }
        assert!(text_rect(&frame, "Zoom").top() > text_rect(&frame, "Tijdlijn").bottom());
    }

    #[test]
    fn transport_fits_at_1280_with_monitoring_and_pulse() {
        let mut ui = TestUi::new();
        ui.size = vec2(1280., 760.);
        ui.open_empty_project();
        ui.studio.monitoring = true;
        ui.studio.position.dropouts = 3;
        for (capture_ready, pulse) in [(false, false), (false, true), (true, false), (true, true)] {
            if capture_ready && !pulse {
                let now = ui.studio.live_memory_now();
                ui.studio.live_memory.record_on(now - 0.4, 62, 0., 0.8);
                ui.studio.live_memory.record_off(now - 0.2, 62);
                ui.studio.live_memory.record_on(now - 0.15, 66, -13.7, 0.8);
            }
            ui.studio.pulse = pulse;
            let frame = ui.draw(vec![]);
            assert_eq!(
                text_rects(&frame, "Bewaar spel").len(),
                usize::from(capture_ready)
            );
            let navigation = text_rect(&frame, "Klankbeeld");
            for name in ["Levende toetsen", "Dag"] {
                let rect = text_rect(&frame, name);
                assert!(
                    rect.left() > navigation.right()
                        && rect.y_range().intersects(navigation.y_range())
                );
                assert!(rect.top() > 66.);
            }
            let mut placed = Vec::new();
            for name in [
                "Project",
                "Stilte",
                "Invoer",
                "Loop",
                "POSITIE",
                "Vrij",
                "Puls",
                "Vang klank",
                "Invoer horen",
                "Xrun 3",
                "Ongedaan",
                "Opnieuw",
                "MASTER",
                "Klanken",
                "Instellingen",
            ]
            .into_iter()
            .chain(pulse.then_some("BPM"))
            .chain(capture_ready.then_some("Bewaar spel"))
            {
                let rect = text_rect(&frame, name);
                assert!(
                    rect.left() > 0. && rect.right() < ui.size.x && rect.bottom() <= 66.,
                    "{name} {rect:?}"
                );
                for (other, occupied) in &placed {
                    assert!(
                        !rect.expand(2.).intersects(*occupied),
                        "{name} overlaps {other} (Pulse={pulse})"
                    );
                }
                placed.push((name, rect));
            }
        }
    }

    #[test]
    fn transport_sounds_and_paint_show_dutch_controls() {
        let mut ui = TestUi::new();
        ui.size = vec2(1280., 760.);
        ui.studio.agent_nada.open = false;
        let doc = ui.open_empty_project();
        let mut project = doc.project.clone();
        project
            .sounds
            .insert("glas".into(), crate::voice_mic::voice_sound("glas"));
        ui.studio.doc = Some(Arc::new(doc.with_project(project)));
        ui.studio.sounds_open = true;
        ui.studio.sound.composer = true;
        ui.studio.editor = Editor::Paint;
        let frame = ui.draw(vec![]);
        for label in [
            "Invoer",
            "Ongedaan",
            "Opnieuw",
            "Sleep naar de tijdlijn of een spoor.",
            "Maak een klank",
            "Schilder een klank",
            "Laad beeld…",
        ] {
            text_rect(&frame, label);
        }
        ui.studio.paint.blank(6.);
        let frame = ui.draw(vec![]);
        for label in ["Boventonen", "Schittering", "Wis"] {
            text_rect(&frame, label);
        }
    }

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
                            let play = ui.keycap("Play");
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
                        let _ = ui.keycap("Paint");
                        let _ = ui.keycap("Vervorm in Kruisklank");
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
