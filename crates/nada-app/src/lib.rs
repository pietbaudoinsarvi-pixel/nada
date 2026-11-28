//! Nada's native studio. The project worker owns file access and preparation.
mod audio;
mod cloud;
pub mod dialogs;
mod field;
pub mod mixer;
mod model;
mod paint;
mod panels;
mod piano;
mod pool;
mod project_io;
mod rack;
mod stillness;
mod theme;
mod timeline;
mod vibes;

use crate::{
    audio::{AudioCommand, Event as AudioEvent, Position},
    model::{Channel, bar_beats, note_text},
    panels::{Dialog, Preferences, SoundForm},
    project_io::{Command, Document, Event, LaunchMode},
    theme::*,
};
use eframe::egui::{self, Context, Key, Modifiers, Panel, Ui, Vec2, ViewportBuilder, vec2};
use nada_agent::{Boldness, Conversation, PendingChange};
use nada_core::{
    Project,
    project::{Clip, Note, NoteClip},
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
    let icon = image::load_from_memory(include_bytes!("../../../artwork/icon-3.png"))
        .map_err(|e| e.to_string())?
        .resize_exact(64, 64, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    let mark = image::load_from_memory(include_bytes!("../../../artwork/mark-3.png"))
        .map_err(|e| e.to_string())?
        .resize_exact(128, 128, image::imageops::FilterType::Lanczos3)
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
        "Nada Shesha",
        options,
        Box::new(move |creation| {
            let ctx = &creation.egui_ctx;
            install(ctx);
            let mark = ctx.load_texture(
                "Nada Shesha mark",
                egui::ColorImage::from_rgba_unmultiplied([128, 128], mark.as_raw()),
                egui::TextureOptions::LINEAR,
            );
            Ok(Box::new(Studio::new(ctx, mark)))
        }),
    )
    .map_err(|e| e.to_string())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Editor {
    Devices,
    Notes,
    Conversation,
    Paint,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Arrangement,
    Field,
    Mixer,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CaptureMode {
    Notes,
    Audio,
}

struct CaptureNotes {
    channel: String,
    start: f64,
    count: Option<CountIn>,
    held: BTreeMap<u8, (f64, f64)>,
    notes: Vec<Note>,
    clip: Option<usize>,
}

struct CountIn {
    remaining: u8,
    next: Instant,
    interval: Duration,
    click: Arc<[nada_core::Frame]>,
}

struct Message {
    prompt: String,
    thinking: String,
    answer: String,
    actions: Vec<String>,
    cost: String,
    result: String,
}

/// A staged generation in flight.
struct StageJob {
    reply: Receiver<cloud::Staging>,
    cancel: Arc<AtomicBool>,
    progress: Option<nada_gen::GenerationProgress>,
    /// The tempo the takes were fitted to, if they were.
    tempo: Option<f64>,
}

enum ExportReply {
    Progress(f32),
    Done(Result<String, String>),
}

struct Studio {
    doc: Option<Arc<Document>>,
    file: Sender<Command>,
    incoming: Receiver<Event>,
    audio: Sender<AudioCommand>,
    playback: Receiver<AudioEvent>,
    position: Position,
    running: bool,
    cue: f64,
    follow: bool,
    follow_suspended: bool,
    draw_tool: bool,
    pitch_constraint: bool,
    piano_focus: bool,
    text_owned_keys: bool,
    audition_note: Option<(u8, Instant)>,
    note_length: f64,
    looping: bool,
    loop_range: Range<f64>,
    snap: bool,
    zoom: f32,
    track_height: f32,
    timeline_scroll: Vec2,
    timeline_pivot: f32,
    ruler_zoom: Option<f32>,
    hand_pan: bool,
    timeline_box: Option<egui::Pos2>,
    clips_selected: BTreeSet<(String, usize)>,
    arrange_gesture: Option<timeline::Gesture>,
    section: Option<String>,
    rename: Option<Channel>,
    piano: piano::Piano,
    paint: paint::Paint,
    note_clipboard: Vec<Note>,
    track: Option<Channel>,
    clip: Option<usize>,
    editor: Editor,
    knob: Option<rack::KnobDrag>,
    rack_drag: Option<rack::RackDrag>,
    deep_open: BTreeSet<String>,
    automation: Vec<(Channel, String)>,
    show_tide: bool,
    tide_drag: Option<usize>,
    automation_drag: Option<timeline::AutomationDrag>,
    fade_drag: Option<timeline::FadeDrag>,
    track_drag: Option<Channel>,
    drop_zone: Option<timeline::DropZone>,
    sounds_open: bool,
    sound: SoundForm,
    stage_job: Option<StageJob>,
    staged: Vec<project_io::Staged>,
    audition: Option<(String, Instant)>,
    prefs: Preferences,
    devices: Option<nada_core::live::Devices>,
    input_channels: Option<Result<u16, String>>,
    midi_ports: Vec<String>,
    api_keys: Option<dialogs::ApiKeysPanelState>,
    settings: bool,
    export: Option<dialogs::ExportDialogState>,
    export_job: Option<Receiver<ExportReply>>,
    master_job: Option<Receiver<Result<(PendingChange, String), String>>>,
    pulse: bool,
    metronome: bool,
    sent_metronome: Option<Option<f64>>,
    monitoring: bool,
    view: View,
    field: field::FieldState,
    stillness: bool,
    stillness_state: stillness::StillnessState,
    meters: mixer::MixerMeterState,
    meter_clock: Instant,
    boldness: Boldness,
    pending_change: Option<Box<PendingChange>>,
    hear_after: bool,
    keep_conflict: Option<String>,
    chat_restored: bool,
    capture_started: Option<Instant>,
    /// An edit made while the previous one is still saving; saved as soon as that one lands.
    queued: bool,
    saved: Option<Arc<Document>>,
    dialog: Option<Dialog>,
    icon: egui::TextureHandle,
    prompt: String,
    vibe_seed: String,
    vibe_salt: u64,
    messages: Vec<Message>,
    conversation: Conversation,
    ask_job: Option<(Receiver<cloud::Reply>, Arc<AtomicBool>)>,
    held_keys: BTreeSet<u8>,
    take: Option<CaptureNotes>,
    armed: Option<String>,
    audio_progress: Option<(String, f64, f64)>,
    tap: Option<Instant>,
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
            cue: 0.,
            follow: false,
            follow_suspended: false,
            draw_tool: false,
            pitch_constraint: false,
            piano_focus: false,
            text_owned_keys: false,
            audition_note: None,
            note_length: 0.5,
            looping: false,
            loop_range: 0. ..16.,
            snap: false,
            zoom: 49.,
            track_height: 47.,
            timeline_scroll: Vec2::ZERO,
            timeline_pivot: 0.,
            ruler_zoom: None,
            hand_pan: false,
            timeline_box: None,
            clips_selected: BTreeSet::new(),
            arrange_gesture: None,
            section: None,
            rename: None,
            piano: piano::Piano::default(),
            paint: paint::Paint::default(),
            note_clipboard: Vec::new(),
            track: None,
            clip: None,
            editor: Editor::Devices,
            knob: None,
            rack_drag: None,
            deep_open: BTreeSet::new(),
            automation: Vec::new(),
            show_tide: false,
            tide_drag: None,
            automation_drag: None,
            fade_drag: None,
            track_drag: None,
            drop_zone: None,
            sounds_open: true,
            sound: SoundForm::default(),
            stage_job: None,
            staged: Vec::new(),
            audition: None,
            prefs: Preferences::default(),
            devices: None,
            input_channels: None,
            midi_ports: Vec::new(),
            api_keys: None,
            settings: false,
            export: None,
            export_job: None,
            master_job: None,
            pulse: false,
            metronome: false,
            sent_metronome: None,
            monitoring: false,
            view: View::Arrangement,
            field: field::FieldState::default(),
            stillness: false,
            stillness_state: stillness::StillnessState::default(),
            meters: mixer::MixerMeterState::default(),
            meter_clock: Instant::now(),
            boldness: Boldness::default(),
            pending_change: None,
            hear_after: true,
            keep_conflict: None,
            chat_restored: false,
            capture_started: None,
            queued: false,
            saved: None,
            dialog: None,
            icon,
            prompt: String::new(),
            vibe_seed: String::new(),
            vibe_salt: vibes::fresh_salt(),
            messages: Vec::new(),
            conversation: Conversation::default(),
            ask_job: None,
            held_keys: BTreeSet::new(),
            take: None,
            armed: None,
            audio_progress: None,
            tap: None,
            capture_mode: CaptureMode::Notes,
            audio_capture: None,
            status: String::new(),
            fault: false,
            pending: false,
            preview_at: None,
        }
    }

    fn loaded(&mut self, doc: Arc<Document>, reset: bool, mode: LaunchMode) {
        self.saved = Some(doc.clone());
        if reset {
            self.cancel_ask();
            self.cancel_stage();
            self.staged.clear();
            self.discard_change();
            self.queued = false;
            self.sound.error = None;
            self.messages.clear();
            self.conversation = Conversation::load(&doc.dir).unwrap_or_default();
            self.chat_restored = doc.dir.join(".nada").join("chat.json").is_file();
            self.export = None;
            self.held_keys.clear();
            self.take = None;
            self.armed = None;
            self.audio_progress = None;
            self.audio_capture = None;
            self.running = false;
            self.cue = 0.;
            self.follow_suspended = false;
            self.piano_focus = false;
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
            self.clips_selected.clear();
            self.automation.clear();
            self.deep_open.clear();
            self.view = View::Arrangement;
            self.piano = piano::Piano::default();
            self.editor = Editor::Devices;
            self.timeline_scroll = Vec2::ZERO;
            self.zoom = 49.;
            self.prefs.recent.retain(|path| path != &doc.dir);
            self.prefs.recent.insert(0, doc.dir.clone());
            self.prefs.recent.truncate(8);
            self.send(Command::SavePreferences(self.prefs.clone()));
            match mode {
                LaunchMode::Chimera => {
                    self.pulse = false;
                    self.snap = false;
                    self.editor = Editor::Devices;
                    self.notice(
                        "Summoned a Chimera · press Space to listen, drag the XY pad to morph",
                    );
                }
                LaunchMode::Paint => {
                    self.pulse = false;
                    self.snap = false;
                    self.editor = Editor::Paint;
                    self.paint.blank(8.);
                    self.notice("Paint with light, or load an image to hear it");
                }
                LaunchMode::Void => {
                    self.pulse = false;
                    self.snap = false;
                    self.editor = Editor::Devices;
                    self.notice("Opened an empty void");
                }
                LaunchMode::Normal => {
                    self.notice(format!("Opened {}", title(&doc)));
                }
            }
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
            self.rack_drag = None;
            self.piano.cancel();
            self.automation_drag = None;
            self.fade_drag = None;
        }
        self.clips_selected.retain(|(name, index)| {
            doc.project
                .tracks
                .get(name)
                .is_some_and(|t| *index < t.clips.len())
        });
        self.automation.retain(|(channel, _)| {
            channel.track(&doc.project).is_some() || channel.bus(&doc.project).is_some()
        });
        self.pending = false;
        // Edits made while the last one saved: save them on top of what just landed.
        let queued = std::mem::take(&mut self.queued)
            .then(|| self.doc.as_ref().map(|d| d.project.clone()))
            .flatten()
            .filter(|project| !reset && *project != doc.project);
        self.doc = Some(doc.clone());
        if let Some(project) = queued {
            self.edit(&doc, project.clone());
            self.doc = Some(Arc::new(doc.with_project(project)));
        }
        if self.pending_change.is_some() && self.hear_after {
            self.hear_change(true);
        }
        self.send_selected_track();
    }

    fn poll(&mut self) {
        while let Ok(event) = self.incoming.try_recv() {
            match event {
                Event::Loaded(doc, reset, mode) => self.loaded(doc, reset, mode),
                Event::Status(text) => {
                    self.notice(text);
                    self.pending = false;
                }
                Event::Failed(text) => {
                    self.error(text);
                    self.pending = false;
                    if std::mem::take(&mut self.queued) {
                        self.doc = self.saved.clone();
                    }
                }
                Event::Kept(path, name) => {
                    self.staged.retain(|take| take.path != path);
                    self.notice(format!("Kept {name} · drag it onto the timeline"));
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
                AudioEvent::Position(position) => self.position = position,
                AudioEvent::Note(channel, pitch, value, beat) => {
                    self.record_event(&channel, pitch, value, beat)
                }
                AudioEvent::Devices(devices, midi) => {
                    self.devices = Some(devices);
                    self.midi_ports = midi;
                }
                AudioEvent::InputChannels(device, channels) => {
                    if self.prefs.input == device {
                        self.input_channels = Some(channels);
                    }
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
                    self.capture_started = Some(Instant::now());
                    self.notice("Recording input");
                }
                AudioEvent::CaptureProgress(track, start, length) => {
                    self.audio_progress = Some((track, start, length));
                }
                AudioEvent::CaptureEnded => {
                    self.audio_capture = None;
                    self.audio_progress = None;
                    self.capture_started = None;
                }
                AudioEvent::Captured(take) => self.send(Command::Record(take)),
                AudioEvent::Remainder(frames) => {
                    if frames.is_empty() {
                        self.notice("Nothing audible in the last 4 seconds to capture");
                    } else if let Some(doc) = self.doc.clone() {
                        match dialogs::save_painted_wav_into_project(
                            &doc.dir,
                            &doc.project,
                            "remainder",
                            &frames,
                            Some("Captured live remainder (Shesha)"),
                        ) {
                            Ok(saved) => {
                                let name = saved.name.clone();
                                let mut project = doc.project.clone();
                                project.sounds.insert(saved.name, saved.sound);
                                self.edit(&doc, project);
                                self.sounds_open = true;
                                self.notice(format!(
                                    "Captured remainder as {name} — ready for Paint or Chimera"
                                ));
                            }
                            Err(error) => self.error(error),
                        }
                    }
                }
            }
        }
        self.poll_stage();
        self.poll_export();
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
                    let event = match event {
                        nada_agent::Update::Thinking(text) => {
                            message.thinking.push_str(&text);
                            continue;
                        }
                        nada_agent::Update::Event(event) => event,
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
                            self.chat_restored = false;
                            message.result = if outcome.committed {
                                "Saved as one undo step".into()
                            } else if outcome.pending.is_some() {
                                "Listen, then keep or discard".into()
                            } else {
                                "Conversation only".into()
                            };
                            if outcome.committed {
                                self.send(Command::Refresh);
                            }
                            if let Some(change) = outcome.pending {
                                self.discard_change();
                                self.pending_change = Some(change);
                                self.keep_conflict = None;
                                self.hear_change(true);
                            }
                        }
                        Err(error) => message.result = error,
                    }
                }
            }
        }
        if let Some(rx) = &self.master_job
            && let Ok(result) = rx.try_recv()
        {
            self.master_job = None;
            match result {
                Ok((change, summary)) => {
                    self.discard_change();
                    self.pending_change = Some(Box::new(change));
                    self.keep_conflict = None;
                    self.hear_change(true);
                    self.notice(summary);
                }
                Err(error) => self.error(error),
            }
        }
        if self
            .audition
            .as_ref()
            .is_some_and(|(_, until)| Instant::now() >= *until)
        {
            self.audition = None;
        }
    }

    fn run_ai_master(
        &mut self,
        ctx: &Context,
        doc: &Arc<Document>,
        style: nada_core::master::MasterStyle,
    ) {
        if self.master_job.is_some() {
            return;
        }
        let project = doc.project.clone();
        let dir = doc.dir.clone();
        let original_text = doc.text.clone();
        let repaint = ctx.clone();
        let (send, recv) = std::sync::mpsc::channel();
        self.master_job = Some(recv);
        self.notice(format!("Analyzing mix for AI Master ({})…", style.label()));
        std::thread::spawn(move || {
            let outcome = nada_core::master::auto_master(&project, &dir, style).and_then(
                |(mastered, report)| {
                    let proposed_text = mastered.to_text()?;
                    let diff = nada_agent::ProjectDiff::between(&original_text, &proposed_text);
                    let change = PendingChange {
                        dir,
                        original_text,
                        proposed_text,
                        generated_files: Vec::new(),
                        diff,
                    };
                    Ok((change, report.summary()))
                },
            );
            let _ = send.send(outcome);
            repaint.request_repaint();
        });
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
        let direction = nada_agent::Direction {
            provider: self.prefs.provider.parse().unwrap_or_default(),
            boldness: self.boldness,
            studio: self.studio_context(doc),
            preview_only: true,
        };
        let job = cloud::ask(
            ctx.clone(),
            doc.dir.clone(),
            self.conversation.clone(),
            prompt.clone(),
            self.prefs.clone(),
            direction,
            cancel.clone(),
        );
        self.messages.push(Message {
            prompt,
            thinking: String::new(),
            answer: String::new(),
            actions: Vec::new(),
            cost: String::new(),
            result: String::new(),
        });
        self.ask_job = Some((job, cancel));
        self.editor = Editor::Conversation;
        self.prompt.clear();
    }

    /// What the musician is looking at, in words the assistant can resolve "this" against.
    fn studio_context(&self, doc: &Document) -> nada_agent::StudioContext {
        let p = &doc.project;
        let beats = |b: f64| (b * 1000.).round() / 1000.;
        nada_agent::StudioContext {
            selected_track: self.track.as_ref().map(|t| t.name().to_owned()),
            selected_clips: self
                .clips_selected
                .iter()
                .filter_map(|(track, i)| {
                    let clip = p.tracks.get(track)?.clips.get(*i)?;
                    let (start, length) = model::clip_range(clip);
                    let what = match clip {
                        Clip::Audio(a) => format!("audio clip of sound {}", a.sound),
                        Clip::Notes(_) => "note clip".into(),
                    };
                    Some(format!(
                        "{track} clip {i}: {what}, beats {} to {}",
                        beats(start),
                        beats(start + length)
                    ))
                })
                .collect(),
            selected_section: self.section.clone(),
            loop_range: self
                .looping
                .then(|| (beats(self.loop_range.start), beats(self.loop_range.end))),
            playhead_beats: Some(beats(self.position.beat)),
            free_mode: !self.pulse,
            armed_track: self.armed.clone(),
        }
    }

    /// Hear the assistant's draft (`true`) or the project as it is (`false`).
    fn hear_change(&mut self, after: bool) {
        self.hear_after = after;
        match (&self.pending_change, after) {
            (Some(change), true) => self.send(Command::PreviewText(change.proposed_text.clone())),
            _ => self.send(Command::Restore),
        }
    }

    fn keep_change(&mut self, force: bool) {
        let Some(change) = self.pending_change.take() else {
            return;
        };
        let result = if force {
            change.force_commit()
        } else {
            change.commit()
        };
        match result {
            Ok(_) => {
                self.keep_conflict = None;
                self.send(Command::Restore);
                self.send(Command::Refresh);
                self.notice("Kept the assistant's change as one undo step");
            }
            Err(error) => {
                self.keep_conflict = Some(error.clone());
                self.pending_change = Some(change);
                self.error(error);
            }
        }
    }

    fn discard_change(&mut self) {
        if let Some(change) = self.pending_change.take() {
            change.discard();
            self.send(Command::Restore);
        }
        self.keep_conflict = None;
    }

    fn new_chat(&mut self) {
        self.cancel_ask();
        self.messages.clear();
        self.conversation = Conversation::default();
        self.chat_restored = false;
        if let Some(doc) = &self.doc
            && let Err(error) = self.conversation.save(&doc.dir)
        {
            self.error(error);
        }
    }

    fn cancel_stage(&mut self) {
        if let Some(job) = self.stage_job.take() {
            job.cancel.store(true, Ordering::Release);
        }
    }

    fn poll_stage(&mut self) {
        let mut done = None;
        if let Some(job) = &mut self.stage_job {
            while let Ok(reply) = job.reply.try_recv() {
                match reply {
                    cloud::Staging::Progress(p) => job.progress = Some(p),
                    cloud::Staging::Done(result) => done = Some(result),
                }
            }
        }
        let Some(result) = done else {
            return;
        };
        let job = self.stage_job.take().unwrap();
        match result {
            Ok(outcome) => {
                let count = outcome.sounds.len();
                for sound in outcome.sounds {
                    self.staged.push(panels::staged_take(sound, job.tempo));
                }
                let mut note = format!(
                    "{count} take{} to audition",
                    if count == 1 { "" } else { "s" }
                );
                if !outcome.failed_takes.is_empty() {
                    note.push_str(&format!(" · {} failed", outcome.failed_takes.len()));
                }
                self.notice(note);
            }
            Err(error) => {
                self.sound.error = Some(error.clone());
                self.error(error);
            }
        }
    }

    fn poll_export(&mut self) {
        while let Some(reply) = self.export_job.as_ref().and_then(|job| job.try_recv().ok()) {
            match reply {
                ExportReply::Progress(p) => {
                    if let Some(state) = &mut self.export {
                        state.progress = Some(p);
                    }
                }
                ExportReply::Done(result) => {
                    self.export_job = None;
                    match result {
                        Ok(text) => {
                            self.export = None;
                            self.notice(text);
                        }
                        Err(error) => {
                            if let Some(state) = &mut self.export {
                                state.progress = None;
                                state.error = Some(error.clone());
                            }
                            self.error(error);
                        }
                    }
                }
            }
        }
    }

    /// Move the console's meters on by the time since the last frame.
    fn feed_meters(&mut self) {
        let dt = self.meter_clock.elapsed().as_secs_f32().min(0.25);
        self.meter_clock = Instant::now();
        let position = &self.position;
        let rms = |i: usize| position.rms.get(i).copied().unwrap_or_default();
        self.meters.update("master", position.master, rms(0), dt);
        for (i, (name, peak)) in position
            .track_names
            .iter()
            .zip(&position.tracks)
            .enumerate()
        {
            let key = mixer::meter_key(&Channel::Track(name.clone()));
            self.meters.update(&key, *peak, rms(1 + i), dt);
        }
        let first = 1 + position.tracks.len();
        for (i, (name, peak)) in position
            .return_names
            .iter()
            .zip(&position.returns)
            .enumerate()
        {
            let key = mixer::meter_key(&Channel::Return(name.clone()));
            self.meters.update(&key, *peak, rms(first + i), dt);
        }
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
        if project == base.project {
            self.send(Command::Restore);
        } else if self.pending {
            // Show it now and save it once the edit in flight has landed.
            self.queued = true;
            self.doc = Some(Arc::new(base.with_project(project)));
        } else {
            self.pending = true;
            self.send(Command::Edit(base.clone(), Box::new(project)));
        }
        self.preview_at = None;
    }
    fn preview_due(&self) -> bool {
        !self.pending
            && self
                .preview_at
                .is_none_or(|at| at.elapsed() >= Duration::from_millis(70))
    }
    fn preview(&mut self, base: &Arc<Document>, project: impl FnOnce() -> Project) {
        if self.preview_due() {
            self.preview_at = Some(Instant::now());
            self.send(Command::Preview(base.clone(), Box::new(project())));
        }
    }
    fn select(&mut self, track: Channel, clip: Option<usize>) {
        self.clips_selected.clear();
        if let (Channel::Track(name), Some(index)) = (&track, clip) {
            self.clips_selected.insert((name.clone(), index));
        }
        if self.track.as_ref() != Some(&track) || self.clip != clip {
            if let Some(pitch) = self.piano.pressed_key() {
                self.audio(AudioCommand::Key(pitch, None));
            }
            self.piano.change_clip();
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
        let dynamics = self
            .doc
            .as_ref()
            .zip(self.track.as_ref())
            .map(|(doc, channel)| {
                channel
                    .fx(&doc.project)
                    .iter()
                    .filter(|d| matches!(d.kind.as_str(), "compressor" | "limiter"))
                    .map(|d| d.name.clone().unwrap_or_else(|| d.kind.clone()))
                    .collect::<Vec<_>>()
            });
        self.audio(AudioCommand::Watch(
            self.track.clone().filter(|_| dynamics.is_some()),
            dynamics.unwrap_or_default(),
        ));
    }
    fn play(&mut self, on: bool) {
        self.running = on;
        self.audio(AudioCommand::Play(on));
        if !on {
            if self.audio_capture.is_some() {
                self.audio(AudioCommand::FinishCapture);
            }
            self.finish_notes();
            self.seek(self.cue);
        } else {
            self.follow_suspended = false;
        }
    }
    fn locate(&mut self, beat: f64) {
        self.cue = beat.max(0.);
        self.seek(self.cue);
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
        if self.snap && self.pulse {
            (b * 4.).round() * 0.25
        } else {
            b
        }
    }
    fn grid_min(&self) -> f64 {
        if self.snap && self.pulse { 0.25 } else { 0.001 }
    }
    fn peak(&self, channel: &Channel) -> [f32; 2] {
        match channel {
            Channel::Master => Some(&self.position.master),
            Channel::Track(name) => self
                .position
                .track_names
                .iter()
                .position(|n| n == name)
                .and_then(|i| self.position.tracks.get(i)),
            Channel::Return(name) => self
                .position
                .return_names
                .iter()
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
            self.play(false);
            return;
        }
        let name = self
            .armed
            .clone()
            .filter(|name| doc.project.tracks.contains_key(name))
            .or_else(|| match &self.track {
                Some(Channel::Track(name)) => Some(name.clone()),
                _ => None,
            });
        if !sketch {
            self.armed = name.clone();
        }
        if sketch || self.capture_mode == CaptureMode::Audio {
            if !sketch && name.is_none() {
                self.error("Select an audio or instrument track before recording.");
                return;
            }
            let start = self.position.beat;
            if !sketch && self.running {
                self.play(false);
            }
            self.audio(AudioCommand::Capture(
                doc,
                if sketch { None } else { name },
                start,
            ));
            self.audio_capture = Some(sketch);
            self.notice(if self.prefs.count_in && !sketch {
                "Count-in"
            } else {
                "Opening input…"
            });
        } else if let Some(name) = name.filter(|name| doc.project.tracks[name].instrument.is_some())
        {
            let start = self.position.beat;
            let clip = (self.track == Some(Channel::Track(name.clone()))).then_some(self.clip).flatten()
                .filter(|i| matches!(doc.project.tracks[&name].clips.get(*i), Some(Clip::Notes(c)) if c.loop_beats.is_none() && c.start_beats <= start && start < c.start_beats + c.length_beats));
            let count = self.prefs.count_in.then(|| CountIn {
                remaining: doc.project.time_signature[0],
                next: Instant::now(),
                interval: audio::count_interval(&doc.project),
                click: audio::count_click(),
            });
            if self.running {
                self.play(false);
            }
            self.select(Channel::Track(name.clone()), clip);
            self.locate(start);
            if count.is_none() {
                self.play(true);
                self.notice("Recording notes");
            }
            self.take = Some(CaptureNotes {
                channel: name,
                start,
                count,
                held: BTreeMap::new(),
                notes: Vec::new(),
                clip,
            });
        } else {
            self.error("Select a track with an instrument to record notes.");
        }
    }

    fn record_event(&mut self, channel: &str, pitch: u8, value: Option<f64>, beat: f64) {
        let time = beat;
        let min = 0.001;
        let loop_range = self.looping.then(|| self.loop_range.clone());
        let Some(take) = self
            .take
            .as_mut()
            .filter(|take| take.channel == channel && take.count.is_none())
        else {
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
        let end = self.position.beat;
        let min = 0.001;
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
            let (mut notes, mut cents) = model::tuned_notes(&clip.notes);
            cents.resize(notes.len(), 0.);
            for mut note in take.notes {
                note.start_beats = (note.start_beats - clip.start_beats).max(0.);
                clip.length_beats = clip.length_beats.max(note.start_beats + note.length_beats);
                notes.push(note);
                cents.push(0.);
            }
            clip.notes = model::tuned_text(&notes, &cents);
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

    fn advance_count(&mut self, ctx: &Context) {
        let Some(count) = self.take.as_mut().and_then(|take| take.count.as_mut()) else {
            return;
        };
        let now = Instant::now();
        if now < count.next {
            ctx.request_repaint_after(count.next - now);
        } else if count.remaining > 0 {
            let click = count.click.clone();
            let remaining = count.remaining;
            count.remaining -= 1;
            count.next += count.interval;
            ctx.request_repaint_after(count.next.saturating_duration_since(now));
            self.audio(AudioCommand::Audition(Some(click)));
            self.notice(format!("Count-in · {remaining}"));
        } else {
            self.take.as_mut().unwrap().count = None;
            self.play(true);
            self.notice("Recording notes");
        }
    }

    fn editor_keys(&self, ctx: &Context) -> bool {
        !self.text_owned_keys
            && !ctx.text_edit_focused()
            && !ctx.any_popup_open()
            && !self.settings
            && self.dialog.is_none()
            && self.export.is_none()
    }

    /// Put `sound` into the selected Chimera track's first built-in archetype corner (or corner A),
    /// or summon a fresh Chimera track with `sound` in corner A if the active track isn't Chimera.
    pub(crate) fn assign_to_chimera(
        &mut self,
        doc: &Arc<Document>,
        mut project: Project,
        sound: &str,
    ) {
        use nada_core::devices::chimera::{Archetype, DEFAULT_CORNERS};
        use nada_core::project::Device;

        let active_chimera = match &self.track {
            Some(Channel::Track(track))
                if project
                    .tracks
                    .get(track)
                    .and_then(|t| t.instrument.as_ref())
                    .is_some_and(|d| d.kind == "chimera") =>
            {
                Some(track.clone())
            }
            _ => None,
        };
        let (track, corner_idx) = if let Some(track) = active_chimera {
            let device = project
                .tracks
                .get_mut(&track)
                .unwrap()
                .instrument
                .as_mut()
                .unwrap();
            let mut corners: Vec<String> = (0..4)
                .map(|i| {
                    device
                        .corners
                        .get(i)
                        .cloned()
                        .unwrap_or_else(|| DEFAULT_CORNERS[i].key().into())
                })
                .collect();
            let i = corners
                .iter()
                .position(|c| Archetype::from_key(c).is_some())
                .unwrap_or(0);
            corners[i] = sound.to_owned();
            device.corners = corners;
            (track, i)
        } else {
            let mut corners: Vec<String> = DEFAULT_CORNERS
                .into_iter()
                .map(|a| a.key().to_owned())
                .collect();
            corners[0] = sound.to_owned();
            let device = Device {
                kind: "chimera".into(),
                corners,
                ..Device::default()
            };
            let track = model::add_track(&mut project, "chimera", Some(device));
            (track, 0)
        };
        let letter = ["A", "B", "C", "D"][corner_idx];
        self.select(Channel::Track(track.clone()), None);
        self.editor = Editor::Devices;
        self.piano_focus = false;
        self.edit(doc, project);
        self.notice(format!(
            "Loaded {sound} into {track} Chimera corner {letter} · one undo step"
        ));
    }

    fn cancel_gestures(&mut self) {
        self.arrange_gesture = None;
        self.ruler_zoom = None;
        self.hand_pan = false;
        self.timeline_box = None;
        self.automation_drag = None;
        self.knob = None;
        self.rack_drag = None;
        self.fade_drag = None;
        self.track_drag = None;
        if let Some(pitch) = self.piano.dragged_pitch() {
            self.audio(AudioCommand::Key(pitch, None));
            self.audio(AudioCommand::Bend(0.));
        }
        self.piano.cancel();
        self.preview_at = None;
        self.send(Command::Restore);
        self.audio(AudioCommand::Audition(None));
        self.audition = None;
        if let Some((pitch, _)) = self.audition_note.take() {
            self.audio(AudioCommand::Key(pitch, None));
        }
    }

    fn zoom_at(&mut self, multiplier: f32, pivot: f32) {
        let before = self.zoom;
        self.zoom = (before * multiplier).clamp(6., 400.);
        self.timeline_scroll.x =
            ((self.timeline_scroll.x + pivot) * self.zoom / before - pivot).max(0.);
        self.follow_suspended = true;
    }

    fn hear_note(&mut self, pitch: u8) {
        if let Some((previous, _)) = self.audition_note.take() {
            self.audio(AudioCommand::Key(previous, None));
        }
        self.audio(AudioCommand::Key(pitch, Some(0.8)));
        self.audition_note = Some((pitch, Instant::now() + Duration::from_millis(140)));
    }

    fn shortcuts(&mut self, ctx: &Context) {
        let enabled = self.editor_keys(ctx);
        if enabled
            && !self.stillness
            && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Comma))
        {
            self.open_settings();
            return;
        }
        if enabled && self.doc.is_some() && !self.stillness {
            let pressed = |key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
            let combo = |mods, key| ctx.input_mut(|i| i.consume_key(mods, key));
            if pressed(Key::Space) {
                self.play(!self.running);
            }
            if pressed(Key::Home) {
                self.locate(0.);
                self.timeline_scroll.x = 0.;
            }
            // Move time indicator backward / forward with Left / Right arrows when not in Piano roll.
            if !(self.piano_focus && self.editor == Editor::Notes)
                && let Some(doc) = self.doc.clone()
            {
                let base_step = if self.pulse {
                    1.0
                } else {
                    doc.project.tempo_bpm / 60.0
                };
                let delta = if combo(Modifiers::SHIFT, Key::ArrowLeft) {
                    -4.0 * base_step
                } else if combo(Modifiers::SHIFT, Key::ArrowRight) {
                    4.0 * base_step
                } else if combo(Modifiers::COMMAND, Key::ArrowLeft) {
                    -0.25 * base_step
                } else if combo(Modifiers::COMMAND, Key::ArrowRight) {
                    0.25 * base_step
                } else if pressed(Key::ArrowLeft) {
                    -base_step
                } else if pressed(Key::ArrowRight) {
                    base_step
                } else {
                    0.0
                };
                if delta != 0.0 {
                    let cur = if self.running {
                        self.position.beat
                    } else {
                        self.cue
                    };
                    self.locate((cur + delta).max(0.0));
                }
            }
            if pressed(Key::G) || combo(Modifiers::COMMAND, Key::Num4) {
                self.snap = !self.snap;
            }
            if pressed(Key::M) {
                self.view = match self.view {
                    View::Arrangement => View::Field,
                    View::Field => View::Mixer,
                    View::Mixer => View::Arrangement,
                };
            }
            // Ableton Live: Shift+Tab flips between Device rack and Piano roll.
            if combo(Modifiers::SHIFT, Key::Tab) {
                self.editor = match self.editor {
                    Editor::Notes => {
                        self.piano_focus = false;
                        Editor::Devices
                    }
                    _ => {
                        self.piano_focus = true;
                        Editor::Notes
                    }
                };
            }
            if pressed(Key::L) {
                self.looping = !self.looping;
                self.set_loop();
            }
            // Ableton Live: Ctrl+Shift+L loops the selected clip.
            if combo(Modifiers::COMMAND | Modifiers::SHIFT, Key::L)
                && let Some(doc) = self.doc.clone()
                && let (Some(Channel::Track(name)), Some(index)) = (&self.track, self.clip)
                && let Some(clip) = doc
                    .project
                    .tracks
                    .get(name)
                    .and_then(|t| t.clips.get(index))
            {
                let (start, len) = crate::model::clip_range(clip);
                if len > 0. {
                    self.loop_range = start..start + len;
                    self.looping = true;
                    self.set_loop();
                }
            }
            if pressed(Key::R) || pressed(Key::F9) {
                self.record(false);
            }
            if pressed(Key::Num1) {
                self.draw_tool = false;
            }
            if pressed(Key::Num2) {
                self.draw_tool = true;
            }
            // Ableton Live: Ctrl+B toggles Draw mode (plain B plays G4 on QWERTY).
            if combo(Modifiers::COMMAND, Key::B) {
                self.draw_tool = !self.draw_tool;
            }
            // Ableton Live: Ctrl+Shift+F toggles Follow playhead.
            if combo(Modifiers::COMMAND | Modifiers::SHIFT, Key::F) {
                self.follow = !self.follow || self.follow_suspended;
                self.follow_suspended = false;
            }
            // Ableton Live: 0 mutes/deactivates the selected track or return.
            if pressed(Key::Num0)
                && let Some(doc) = self.doc.clone()
                && let Some(channel) = self.track.clone()
            {
                let mut project = doc.project.clone();
                let toggled = match &channel {
                    Channel::Track(name) => project.tracks.get_mut(name).map(|t| {
                        t.mute = !t.mute;
                    }),
                    Channel::Return(name) => project.returns.get_mut(name).map(|r| {
                        r.mute = !r.mute;
                    }),
                    Channel::Master => None,
                };
                if toggled.is_some() {
                    self.edit(&doc, project);
                }
            }
            // Ableton Live track creation: Ctrl+Shift+T (Instrument), Ctrl+T (Audio),
            // Ctrl+Alt+T (Return), plus Ctrl+Shift+K (Kala).
            if combo(Modifiers::COMMAND | Modifiers::SHIFT, Key::T)
                && let Some(doc) = self.doc.clone()
            {
                let mut project = doc.project.clone();
                let inst = crate::model::device("synth", &doc.project.sounds);
                let name = crate::model::add_track(&mut project, "keys", Some(inst));
                self.select(Channel::Track(name), None);
                self.edit(&doc, project);
            } else if combo(Modifiers::COMMAND | Modifiers::ALT, Key::T)
                && let Some(doc) = self.doc.clone()
            {
                let mut project = doc.project.clone();
                let name = crate::model::unique("return", |n| project.returns.contains_key(n));
                project
                    .returns
                    .insert(name.clone(), nada_core::project::Bus::default());
                if !project.return_order.is_empty() {
                    project.return_order.push(name.clone());
                }
                self.select(Channel::Return(name), None);
                self.edit(&doc, project);
            } else if combo(Modifiers::COMMAND, Key::T)
                && let Some(doc) = self.doc.clone()
            {
                let mut project = doc.project.clone();
                let name = crate::model::add_track(&mut project, "audio", None);
                self.select(Channel::Track(name), None);
                self.edit(&doc, project);
            } else if combo(Modifiers::COMMAND | Modifiers::SHIFT, Key::K)
                && let Some(doc) = self.doc.clone()
            {
                let mut project = doc.project.clone();
                let inst = crate::model::device("kala", &doc.project.sounds);
                let name = crate::model::add_track(&mut project, "kala", Some(inst));
                self.select(Channel::Track(name), None);
                self.edit(&doc, project);
            }
            // Ableton Live: Ctrl+Shift+R exports audio; Ctrl+S confirms auto-save.
            if combo(Modifiers::COMMAND | Modifiers::SHIFT, Key::R) {
                self.project_dialog(crate::panels::ProjectAction::Export);
            } else if combo(Modifiers::COMMAND, Key::S) {
                self.notice("Project is auto-saved");
            }
            // Ableton Live zoom: =/+ / Ctrl+= / Z zooms in; - / Ctrl+- / X zooms out; Ctrl+0 resets.
            let in_piano = self.piano_focus && self.editor == Editor::Notes;
            if combo(Modifiers::COMMAND, Key::Num0) {
                if in_piano {
                    self.piano.reset_zoom();
                } else {
                    self.zoom = 49.;
                    self.track_height = 47.;
                    self.timeline_scroll.x = 0.;
                    self.follow_suspended = false;
                }
            }
            let zoom = if pressed(Key::Equals)
                || pressed(Key::Plus)
                || pressed(Key::Z)
                || combo(Modifiers::COMMAND, Key::Equals)
                || combo(Modifiers::COMMAND, Key::Plus)
            {
                1.25
            } else if pressed(Key::Minus)
                || pressed(Key::X)
                || combo(Modifiers::COMMAND, Key::Minus)
            {
                0.8
            } else {
                1.
            };
            if zoom != 1. {
                if in_piano {
                    self.piano.zoom_by(zoom);
                } else {
                    self.zoom_at(zoom, self.timeline_pivot);
                }
            }
            let redo = combo(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
                || combo(Modifiers::COMMAND, Key::Y);
            let undo = combo(Modifiers::COMMAND, Key::Z);
            if redo || undo {
                self.cancel_gestures();
                self.history(redo);
            }
        }
        if self
            .audition_note
            .is_some_and(|(_, end)| Instant::now() >= end)
            && let Some((pitch, _)) = self.audition_note.take()
        {
            self.audio(AudioCommand::Key(pitch, None));
        }
        if let Some((_, end)) = self.audition_note {
            ctx.request_repaint_after(end.saturating_duration_since(Instant::now()));
        }
        let keyboard = [
            (Key::A, 60),
            (Key::W, 61),
            (Key::C, 62),
            (Key::E, 63),
            (Key::D, 64),
            (Key::F, 65),
            (Key::T, 66),
            (Key::B, 67),
            (Key::Y, 68),
            (Key::H, 69),
            (Key::U, 70),
            (Key::J, 71),
            (Key::K, 72),
        ];
        let down = ctx.input(|i| {
            keyboard
                .iter()
                .filter(|(key, _)| enabled && i.focused && !i.modifiers.any() && i.key_down(*key))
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
        self.paint_tick(&ctx);
        self.poll();
        self.advance_count(&ctx);
        self.text_owned_keys = ctx.text_edit_focused();
        if self.stillness_frame(ui) {
            return;
        }
        if self.editor_keys(&ctx) && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.cancel_gestures();
        }
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        Panel::top("transport")
            .exact_size(66.)
            .frame(frame(PANEL, 14, 0))
            .show(ui, |ui| self.transport(ui));
        Panel::bottom("prompt")
            .exact_size(if self.pending_change.is_some() {
                118.
            } else {
                76.
            })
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
            let max_editor = (ui.available_height() - 220.).max(192.);
            let h = (ui.available_height() * 0.43)
                .clamp(192., 390.)
                .min(max_editor);
            // Paint can take most of the window; it keeps its own panel size for that.
            let tall = self.editor == Editor::Paint && self.paint.expanded;
            let editor = Panel::bottom(if tall { "editor-tall" } else { "editor" })
                .resizable(true)
                .min_size(192.)
                .max_size(max_editor)
                .frame(frame(PANEL, 0, 0));
            if tall {
                editor.exact_size((ctx.content_rect().height() * 0.65).min(max_editor))
            } else {
                editor.default_size(h)
            }
            .show(ui, |ui| self.editor(ui, &doc));
            egui::CentralPanel::default()
                .frame(frame(INK, 0, 0))
                .show(ui, |ui| self.studio_view(ui, &doc));
            self.dropped_files(&ctx);
        } else {
            egui::CentralPanel::default()
                .frame(frame(INK, 0, 0))
                .show(ui, |ui| self.welcome(ui));
        }
        self.dialogs(&ctx);
        if self.editor_keys(&ctx)
            && self.doc.is_some()
            && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::L))
        {
            ctx.memory_mut(|m| m.request_focus(egui::Id::unique("nada_prompt")));
            self.text_owned_keys = true;
            ctx.request_repaint();
        }
        let paste_notes = self.piano.paste_shortcut(&ctx);
        if self.editor_keys(&ctx)
            && let Some(doc) = self.doc.clone()
        {
            if self.piano_focus && self.editor == Editor::Notes {
                self.piano_keys(&ctx, &doc, paste_notes);
            } else {
                self.arrangement_keys(&ctx, &doc);
            }
        }
        self.shortcuts(&ctx);
        let metronome = self
            .doc
            .as_ref()
            .filter(|_| self.pulse && self.metronome)
            .map(|doc| bar_beats(&doc.project));
        if self.sent_metronome != Some(metronome) {
            self.sent_metronome = Some(metronome);
            self.audio(AudioCommand::Metronome(metronome));
        }
        if let Some(count) = self.take.as_ref().and_then(|take| take.count.as_ref()) {
            ctx.request_repaint_after(count.next.saturating_duration_since(Instant::now()));
        }
        if self.ask_job.is_some()
            || self.stage_job.is_some()
            || self.export_job.is_some()
            || self.audio_capture.is_some()
            || self.audition.is_some()
            || self.monitoring
        {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }
}

impl Studio {
    /// WAV files dropped on the window join the project; over a track they become clips there.
    /// A dropped picture opens in Paint, to be heard.
    fn dropped_files(&mut self, ctx: &Context) {
        let (files, at) = ctx.input(|i| {
            (
                i.raw
                    .dropped_files
                    .iter()
                    .map(|f| f.path().to_path_buf())
                    .collect::<Vec<_>>(),
                i.pointer.latest_pos(),
            )
        });
        let (images, files): (Vec<_>, Vec<_>) = files
            .into_iter()
            .partition(|path| dialogs::is_supported_image(path));
        if let Some(image) = images.last() {
            self.paint_image(image.clone());
        }
        if files.is_empty() {
            return;
        }
        let (wavs, other): (Vec<_>, Vec<_>) = files.into_iter().partition(|path| {
            path.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
        });
        if !other.is_empty() {
            self.error("Nada Shesha takes WAV files, and PNG or JPEG pictures for Paint.");
        }
        if wavs.is_empty() {
            return;
        }
        let place = at
            .zip(self.drop_zone.as_ref())
            .and_then(|(at, zone)| zone.place(at))
            .map(|(track, beat)| (track, self.beat(beat).max(0.)));
        self.send(Command::Import(wavs, place));
    }
}

fn title(doc: &Document) -> String {
    doc.dir
        .file_name()
        .map_or_else(|| "Untitled".into(), |s| s.to_string_lossy().into_owned())
}
