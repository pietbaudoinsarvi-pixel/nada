//! Nada's native studio. The project worker owns file access and preparation.
mod audio;
mod cloud;
mod model;
mod panels;
mod piano;
mod project_io;
mod rack;
mod theme;
mod timeline;

use crate::{
    audio::{AudioCommand, Event as AudioEvent, Position},
    model::{Channel, bar_beats, note_text},
    panels::{Dialog, Preferences, SoundForm},
    project_io::{Command, Document, Event},
    theme::*,
};
use eframe::egui::{self, Context, Key, Modifiers, Panel, Ui, Vec2, ViewportBuilder, vec2};
use nada_agent::{Conversation, ProjectSound};
use nada_core::{
    Project,
    project::{Clip, Note, NoteClip, parse_notes},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender},
    },
    time::{Duration, Instant},
};

pub fn launch() -> Result<(), String> {
    let icon = image::load_from_memory(include_bytes!("../../../artwork/icon-1.png"))
        .map_err(|e| e.to_string())?
        .resize_exact(64, 64, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    let window_icon = egui::IconData {
        width: 64,
        height: 64,
        rgba: icon.as_raw().clone(),
    };
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([1440., 900.])
            .with_min_inner_size([1080., 620.])
            .with_icon(window_icon),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "Nada",
        options,
        Box::new(move |creation| {
            let ctx = &creation.egui_ctx;
            install(ctx);
            let icon = ctx.load_texture(
                "Nada mark",
                egui::ColorImage::from_rgba_unmultiplied([64, 64], icon.as_raw()),
                egui::TextureOptions::LINEAR,
            );
            Ok(Box::new(Studio::new(ctx, icon)))
        }),
    )
    .map_err(|e| e.to_string())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Editor {
    Devices,
    Notes,
    Conversation,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CaptureMode {
    Notes,
    Audio,
}

struct CaptureNotes {
    channel: String,
    held: BTreeMap<u8, (f64, f64)>,
    notes: Vec<Note>,
    clip: Option<usize>,
}

struct Message {
    prompt: String,
    answer: String,
    actions: Vec<String>,
    cost: String,
    result: String,
}

struct Studio {
    doc: Option<Arc<Document>>,
    file: Sender<Command>,
    incoming: Receiver<Event>,
    audio: Sender<AudioCommand>,
    playback: Receiver<AudioEvent>,
    position: Position,
    running: bool,
    looping: bool,
    loop_range: Range<f64>,
    snap: bool,
    zoom: f32,
    timeline_scroll: Vec2,
    arrange_gesture: Option<timeline::Gesture>,
    section: Option<String>,
    rename: Option<Channel>,
    piano: piano::Piano,
    track: Option<Channel>,
    clip: Option<usize>,
    editor: Editor,
    knob: Option<rack::KnobDrag>,
    automation: Option<(Channel, String)>,
    automation_drag: Option<timeline::AutomationDrag>,
    sounds_open: bool,
    sound: SoundForm,
    sound_job: Option<Receiver<Result<Vec<ProjectSound>, String>>>,
    audition: Option<(String, Instant)>,
    prefs: Preferences,
    devices: Option<nada_core::live::Devices>,
    midi_ports: Vec<String>,
    keys: Option<Receiver<[bool; 3]>>,
    key_found: Option<[bool; 3]>,
    settings: bool,
    dialog: Option<Dialog>,
    icon: egui::TextureHandle,
    prompt: String,
    messages: Vec<Message>,
    conversation: Conversation,
    ask_job: Option<(Receiver<cloud::Reply>, Arc<AtomicBool>)>,
    held_keys: BTreeSet<u8>,
    take: Option<CaptureNotes>,
    capture_mode: CaptureMode,
    audio_capture: Option<bool>,
    status: String,
    fault: bool,
    pending: bool,
    preview_at: Option<Instant>,
}

impl Studio {
    fn new(ctx: &Context, icon: egui::TextureHandle) -> Self {
        let (audio, playback) = audio::spawn(ctx.clone());
        let (file, incoming) = project_io::spawn(ctx.clone(), audio.clone());
        Self {
            doc: None,
            file,
            incoming,
            audio,
            playback,
            position: Position::default(),
            running: false,
            looping: false,
            loop_range: 0. ..16.,
            snap: true,
            zoom: 49.,
            timeline_scroll: Vec2::ZERO,
            arrange_gesture: None,
            section: None,
            rename: None,
            piano: piano::Piano::default(),
            track: None,
            clip: None,
            editor: Editor::Devices,
            knob: None,
            automation: None,
            automation_drag: None,
            sounds_open: true,
            sound: SoundForm::default(),
            sound_job: None,
            audition: None,
            prefs: Preferences::default(),
            devices: None,
            midi_ports: Vec::new(),
            keys: None,
            key_found: None,
            settings: false,
            dialog: None,
            icon,
            prompt: String::new(),
            messages: Vec::new(),
            conversation: Conversation::default(),
            ask_job: None,
            held_keys: BTreeSet::new(),
            take: None,
            capture_mode: CaptureMode::Notes,
            audio_capture: None,
            status: String::new(),
            fault: false,
            pending: false,
            preview_at: None,
        }
    }

    fn loaded(&mut self, doc: Arc<Document>, reset: bool) {
        if reset {
            self.cancel_ask();
            self.sound_job = None;
            self.sound.error = None;
            self.messages.clear();
            self.conversation = Conversation::default();
            self.held_keys.clear();
            self.take = None;
            self.audio_capture = None;
            self.running = false;
            self.looping = false;
            self.position = Position::default();
            self.loop_range = 0. ..doc.end.max(bar_beats(&doc.project));
            self.track = doc.project.order.first().cloned().map(Channel::Track);
            self.clip = self
                .track
                .as_ref()
                .and_then(|track| track.track(&doc.project))
                .filter(|track| !track.clips.is_empty())
                .map(|_| 0);
            self.section = None;
            self.automation = None;
            self.piano = piano::Piano::default();
            self.editor = Editor::Devices;
            self.timeline_scroll = Vec2::ZERO;
            self.zoom = 49.;
            self.prefs.recent.retain(|path| path != &doc.dir);
            self.prefs.recent.insert(0, doc.dir.clone());
            self.prefs.recent.truncate(8);
            self.send(Command::SavePreferences(self.prefs.clone()));
            self.notice(format!("Opened {}", title(&doc)));
        } else if let Some(track) = &self.track {
            if track.track(&doc.project).is_none() && track.bus(&doc.project).is_none() {
                self.track = doc.project.order.first().cloned().map(Channel::Track);
                self.clip = None;
            } else if self.clip.is_some_and(|index| {
                track
                    .track(&doc.project)
                    .is_none_or(|t| index >= t.clips.len())
            }) {
                self.clip = None;
            }
        }
        if self
            .section
            .as_ref()
            .is_some_and(|name| !doc.project.sections.contains_key(name))
        {
            self.section = None;
        }
        if !self.pending {
            self.arrange_gesture = None;
            self.knob = None;
            self.piano.cancel();
            self.automation_drag = None;
        }
        self.doc = Some(doc);
        self.pending = false;
        self.send_selected_track();
    }

    fn poll(&mut self) {
        while let Ok(event) = self.incoming.try_recv() {
            match event {
                Event::Loaded(doc, reset) => self.loaded(doc, reset),
                Event::Status(text) => {
                    self.notice(text);
                    self.pending = false;
                }
                Event::Failed(text) => {
                    self.error(text);
                    self.pending = false;
                }
                Event::Sketch(name) => {
                    self.sound.sources[0] = name;
                    self.sound.mode = panels::Mode::Sketch;
                    self.sound.composer = true;
                }
                Event::Preferences(prefs) => {
                    self.audio(AudioCommand::Setup(prefs.clone()));
                    self.prefs = prefs;
                }
            }
        }
        while let Ok(event) = self.playback.try_recv() {
            match event {
                AudioEvent::Position(position) => {
                    let mut position = position;
                    let decay = 0.87;
                    for (value, before) in std::iter::once(&mut position.master)
                        .chain(&mut position.tracks)
                        .chain(&mut position.returns)
                        .zip(
                            std::iter::once(&self.position.master)
                                .chain(&self.position.tracks)
                                .chain(&self.position.returns),
                        )
                    {
                        for (value, before) in value.iter_mut().zip(before) {
                            *value = value.max(*before * decay);
                        }
                    }
                    self.position = position;
                }
                AudioEvent::Note(channel, pitch, value, beat) => {
                    self.record_event(&channel, pitch, value, beat)
                }
                AudioEvent::Devices(devices, midi) => {
                    self.devices = Some(devices);
                    self.midi_ports = midi;
                }
                AudioEvent::Info(text) => self.notice(text),
                AudioEvent::RetrySilent(text) => {
                    self.notice(format!("Audio output: {text}. Using null output."));
                    self.send(Command::RestartAudio);
                }
                AudioEvent::Error(text) => {
                    self.error(text);
                }
                AudioEvent::Capturing => {
                    if self.audio_capture == Some(false) {
                        self.running = true;
                    }
                    self.notice("Recording input");
                }
                AudioEvent::CaptureEnded => self.audio_capture = None,
                AudioEvent::Captured(take) => self.send(Command::Record(take)),
            }
        }
        if let Some(reply) = self.sound_job.as_ref().and_then(|job| job.try_recv().ok()) {
            self.sound_job = None;
            match reply {
                Ok(sounds) => {
                    self.send(Command::Refresh);
                    self.notice(format!(
                        "Made {}",
                        sounds
                            .iter()
                            .map(|s| s.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
                Err(error) => {
                    self.sound.error = Some(error.clone());
                    self.error(error);
                }
            }
        }
        while let Some(reply) = self
            .ask_job
            .as_ref()
            .and_then(|(job, _)| job.try_recv().ok())
        {
            match reply {
                cloud::Reply::Stream(event) => {
                    let Some(message) = self.messages.last_mut() else {
                        continue;
                    };
                    match event {
                        nada_agent::Event::Text(text) => message.answer.push_str(&text),
                        nada_agent::Event::ToolStarted(text) => message.actions.push(text),
                        nada_agent::Event::ToolFinished(text) => {
                            if let Some(line) = message.actions.last_mut() {
                                *line = text;
                            } else {
                                message.actions.push(text);
                            }
                        }
                        nada_agent::Event::Final(text) => message.answer = text,
                        nada_agent::Event::Usage(usage) => {
                            message.cost = usage.cost_usd.map_or_else(
                                || "Price unavailable".into(),
                                |cost| format!("US$ {cost:.6}"),
                            );
                        }
                    }
                }
                cloud::Reply::Done(reply) => {
                    self.ask_job = None;
                    let message = self.messages.last_mut().unwrap();
                    match reply {
                        Ok((conversation, outcome)) => {
                            self.conversation = conversation;
                            message.result = if outcome.committed {
                                "Saved as one undo step".into()
                            } else {
                                "Conversation only".into()
                            };
                            if outcome.committed {
                                self.send(Command::Refresh);
                            }
                        }
                        Err(error) => message.result = error,
                    }
                }
            }
        }
        if let Some(found) = self.keys.as_ref().and_then(|keys| keys.try_recv().ok()) {
            self.key_found = Some(found);
            self.keys = None;
        }
        if self
            .audition
            .as_ref()
            .is_some_and(|(_, until)| Instant::now() >= *until)
        {
            self.audition = None;
        }
    }

    fn launch_ask(&mut self, ctx: &Context) {
        let Some(doc) = &self.doc else {
            return;
        };
        let prompt = self.prompt.trim().to_owned();
        if prompt.is_empty() || self.ask_job.is_some() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let job = cloud::ask(
            ctx.clone(),
            doc.dir.clone(),
            self.conversation.clone(),
            prompt.clone(),
            self.prefs.clone(),
            cancel.clone(),
        );
        self.messages.push(Message {
            prompt,
            answer: String::new(),
            actions: Vec::new(),
            cost: String::new(),
            result: String::new(),
        });
        self.ask_job = Some((job, cancel));
        self.editor = Editor::Conversation;
        self.prompt.clear();
    }

    fn cancel_ask(&mut self) {
        if let Some((_, flag)) = self.ask_job.take() {
            flag.store(true, Ordering::Release);
            if let Some(message) = self.messages.last_mut() {
                message.result = "Stopped".into();
            }
        }
    }

    fn notice(&mut self, text: impl Into<String>) {
        self.status = text.into();
        self.fault = false;
    }
    fn error(&mut self, text: impl Into<String>) {
        self.status = text.into();
        self.fault = true;
    }
    fn audio(&self, command: AudioCommand) {
        let _ = self.audio.send(command);
    }
    fn send(&self, command: Command) {
        let _ = self.file.send(command);
    }
    fn edit(&mut self, base: &Arc<Document>, project: Project) {
        if !self.pending && project != base.project {
            self.pending = true;
            self.send(Command::Edit(base.clone(), Box::new(project)));
        } else {
            self.send(Command::Restore);
        }
        self.preview_at = None;
    }
    fn preview(&mut self, base: &Arc<Document>, project: impl FnOnce() -> Project) {
        if !self.pending
            && self
                .preview_at
                .is_none_or(|at| at.elapsed() >= Duration::from_millis(70))
        {
            self.preview_at = Some(Instant::now());
            self.send(Command::Preview(base.clone(), Box::new(project())));
        }
    }
    fn select(&mut self, track: Channel, clip: Option<usize>) {
        if self.track.as_ref() != Some(&track) || self.clip != clip {
            self.piano = piano::Piano::default();
        }
        self.track = Some(track);
        self.clip = clip;
        self.section = None;
        self.send_selected_track();
    }
    fn send_selected_track(&self) {
        self.audio(AudioCommand::Select(match &self.track {
            Some(Channel::Track(name)) => Some(name.clone()),
            _ => None,
        }));
    }
    fn play(&mut self, on: bool) {
        self.running = on;
        self.audio(AudioCommand::Play(on));
        if !on {
            if self.audio_capture.is_some() {
                self.audio(AudioCommand::FinishCapture);
            }
            self.finish_notes();
        }
    }
    fn seek(&mut self, beat: f64) {
        self.position.beat = beat.max(0.);
        self.audio(AudioCommand::Seek(self.position.beat));
    }
    fn set_loop(&self) {
        self.audio(AudioCommand::Loop(
            self.looping.then(|| self.loop_range.clone()),
        ));
    }
    fn beat(&self, b: f64) -> f64 {
        if self.snap {
            (b * 4.).round() * 0.25
        } else {
            b
        }
    }
    fn grid_min(&self) -> f64 {
        if self.snap { 0.25 } else { 0.001 }
    }
    fn peak(&self, channel: &Channel) -> [f32; 2] {
        let Some(doc) = &self.doc else {
            return [0.; 2];
        };
        match channel {
            Channel::Master => Some(&self.position.master),
            Channel::Track(name) => doc
                .project
                .order
                .iter()
                .position(|n| n == name)
                .and_then(|i| self.position.tracks.get(i)),
            Channel::Return(name) => doc
                .project
                .returns
                .keys()
                .position(|n| n == name)
                .and_then(|i| self.position.returns.get(i)),
        }
        .copied()
        .unwrap_or_default()
    }
    fn history(&mut self, redo: bool) {
        if self.doc.is_some() && !self.pending {
            self.send(Command::Undo(redo));
        }
    }

    fn record(&mut self, sketch: bool) {
        let Some(doc) = self.doc.clone() else {
            return;
        };
        if self.audio_capture.is_some() {
            self.audio(AudioCommand::FinishCapture);
            return;
        }
        if self.take.is_some() {
            self.finish_notes();
            return;
        }
        let name = match &self.track {
            Some(Channel::Track(name)) => Some(name.clone()),
            _ => None,
        };
        if sketch || self.capture_mode == CaptureMode::Audio {
            if !sketch && name.is_none() {
                self.error("Select an audio or instrument track before recording.");
                return;
            }
            if !sketch && self.running {
                self.play(false);
            }
            self.audio(AudioCommand::Capture(
                doc,
                if sketch { None } else { name },
                self.position.beat,
            ));
            self.audio_capture = Some(sketch);
            self.notice(if self.prefs.count_in && !sketch {
                "Count-in"
            } else {
                "Opening input…"
            });
        } else if let Some(name) = name.filter(|name| doc.project.tracks[name].instrument.is_some())
        {
            let clip = self.clip.filter(|i| matches!(doc.project.tracks[&name].clips.get(*i), Some(Clip::Notes(c)) if c.loop_beats.is_none() && c.start_beats <= self.position.beat && self.position.beat < c.start_beats + c.length_beats));
            self.take = Some(CaptureNotes {
                channel: name,
                held: BTreeMap::new(),
                notes: Vec::new(),
                clip,
            });
            self.play(true);
            self.notice("Recording notes");
        } else {
            self.error("Select a track with an instrument to record notes.");
        }
    }

    fn record_event(&mut self, channel: &str, pitch: u8, value: Option<f64>, beat: f64) {
        let time = self.beat(beat);
        let min = self.grid_min();
        let loop_range = self.looping.then(|| self.loop_range.clone());
        let Some(take) = self.take.as_mut().filter(|take| take.channel == channel) else {
            return;
        };
        if let Some(velocity) = value {
            take.held.insert(pitch, (time, velocity));
        } else if let Some((start, velocity)) = take.held.remove(&pitch) {
            let end = if time < start {
                loop_range.map_or(time, |r| r.end)
            } else {
                time
            };
            take.notes.push(Note {
                start_beats: start,
                pitch,
                length_beats: (end - start).max(min),
                velocity,
            });
        }
    }

    fn finish_notes(&mut self) {
        let Some(mut take) = self.take.take() else {
            return;
        };
        let Some(doc) = self.doc.clone() else {
            return;
        };
        let mut project = doc.project.clone();
        let Some(track) = project.tracks.get_mut(&take.channel) else {
            self.error("The recording track was removed.");
            return;
        };
        let end = self.beat(self.position.beat);
        let min = self.grid_min();
        for (pitch, (start, velocity)) in take.held {
            take.notes.push(Note {
                start_beats: start,
                pitch,
                length_beats: (end - start).max(min),
                velocity,
            });
        }
        if take.notes.is_empty() {
            self.notice("No notes recorded");
            return;
        }
        if let Some(device) = track.instrument.as_ref().filter(|d| d.kind == "drums") {
            take.notes
                .retain(|note| device.pads.contains_key(&note.pitch.to_string()));
        }
        if take.notes.is_empty() {
            self.notice("No mapped drum notes recorded");
            return;
        }
        if let Some(index) = take.clip
            && let Some(Clip::Notes(clip)) = track.clips.get_mut(index)
            && clip.loop_beats.is_none()
        {
            let mut notes = parse_notes(&clip.notes).unwrap_or_default();
            for mut note in take.notes {
                note.start_beats = (note.start_beats - clip.start_beats).max(0.);
                clip.length_beats = clip.length_beats.max(note.start_beats + note.length_beats);
                notes.push(note);
            }
            clip.notes = note_text(&notes);
        } else {
            let bar = bar_beats(&doc.project);
            let first = take
                .notes
                .iter()
                .map(|n| n.start_beats)
                .fold(f64::INFINITY, f64::min);
            let start = (first / bar).floor() * bar;
            let mut length: f64 = bar;
            for note in &mut take.notes {
                note.start_beats -= start;
                length = length.max(note.start_beats + note.length_beats);
            }
            let index = track.clips.len();
            track.clips.push(Clip::Notes(NoteClip {
                start_beats: start,
                length_beats: length,
                notes: note_text(&take.notes),
                ..Default::default()
            }));
            self.select(Channel::Track(take.channel), Some(index));
        }
        self.edit(&doc, project);
        self.notice("Saved note take");
    }

    fn shortcuts(&mut self, ctx: &Context) {
        let focus = ctx.text_edit_focused();
        let want_prompt = !self.settings
            && self.dialog.is_none()
            && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::L));
        if want_prompt {
            ctx.memory_mut(|m| m.request_focus(egui::Id::unique("nada_prompt")));
        }
        if !focus && !want_prompt && !self.settings && self.dialog.is_none() {
            let (play, undo, redo, escape) = ctx.input_mut(|i| {
                let redo = i.consume_key(
                    Modifiers {
                        shift: true,
                        ..Modifiers::COMMAND
                    },
                    Key::Z,
                ) || i.consume_key(Modifiers::COMMAND, Key::Y);
                let undo = i.consume_key(Modifiers::COMMAND, Key::Z);
                (
                    i.consume_key(Modifiers::NONE, Key::Space),
                    undo,
                    redo,
                    i.key_pressed(Key::Escape),
                )
            });
            if play && self.doc.is_some() {
                self.play(!self.running);
            }
            if undo {
                self.history(false);
            }
            if redo {
                self.history(true);
            }
            if escape {
                self.arrange_gesture = None;
                self.knob = None;
                self.send(Command::Restore);
                self.audio(AudioCommand::Audition(None));
                self.audition = None;
            }
        }
        let keyboard = [
            (Key::A, 60),
            (Key::W, 61),
            (Key::S, 62),
            (Key::E, 63),
            (Key::D, 64),
            (Key::F, 65),
            (Key::T, 66),
            (Key::G, 67),
            (Key::Y, 68),
            (Key::H, 69),
            (Key::U, 70),
            (Key::J, 71),
            (Key::K, 72),
        ];
        let down = ctx.input(|i| {
            keyboard
                .iter()
                .filter(|(key, _)| {
                    !focus
                        && !want_prompt
                        && !i.modifiers.any()
                        && i.key_down(*key)
                        && !self.settings
                        && self.dialog.is_none()
                })
                .map(|(_, note)| *note)
                .collect::<BTreeSet<_>>()
        });
        for pitch in down.difference(&self.held_keys) {
            self.audio(AudioCommand::Key(*pitch, Some(0.8)));
        }
        for pitch in self.held_keys.difference(&down) {
            self.audio(AudioCommand::Key(*pitch, None));
        }
        self.held_keys = down;
    }
}

impl Drop for Studio {
    fn drop(&mut self) {
        self.cancel_ask();
        self.audio(AudioCommand::Shutdown);
    }
}

impl eframe::App for Studio {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll();
        self.shortcuts(&ctx);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        Panel::top("transport")
            .exact_size(66.)
            .frame(frame(PANEL, 14, 0))
            .show(ui, |ui| self.transport(ui));
        Panel::bottom("prompt")
            .exact_size(76.)
            .frame(frame(PANEL, 16, 0))
            .show(ui, |ui| self.prompt_panel(ui));
        if let Some(doc) = self.doc.clone() {
            if self.sounds_open {
                let width = if ui.available_width() < 1050. {
                    241.
                } else {
                    288.
                };
                Panel::right("sounds")
                    .exact_size(width)
                    .frame(frame(PANEL, 0, 0))
                    .show(ui, |ui| self.sounds_panel(ui, &doc));
            }
            let h = (ui.available_height() * 0.41).clamp(232., 390.);
            Panel::bottom("editor")
                .resizable(true)
                .default_size(h)
                .min_size(192.)
                .frame(frame(PANEL, 0, 0))
                .show(ui, |ui| self.editor(ui, &doc));
            egui::CentralPanel::default()
                .frame(frame(INK, 0, 0))
                .show(ui, |ui| self.arrangement(ui, &doc));
        } else {
            egui::CentralPanel::default()
                .frame(frame(INK, 0, 0))
                .show(ui, |ui| self.welcome(ui));
        }
        self.dialogs(&ctx);
        if self.running
            || self.ask_job.is_some()
            || self.sound_job.is_some()
            || self.audio_capture.is_some()
            || self.audition.is_some()
        {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }
}

fn title(doc: &Document) -> String {
    doc.dir
        .file_name()
        .map_or_else(|| "Untitled".into(), |s| s.to_string_lossy().into_owned())
}
