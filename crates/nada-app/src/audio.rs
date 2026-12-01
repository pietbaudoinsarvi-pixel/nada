use crate::organism_keys::{self, KeySound, Pitch};
use crate::{
    model::Channel,
    preferences::Preferences,
    project_io::{Capture, Document},
};
use eframe::egui::Context;
use nada_core::{
    Engine, Frame, SAMPLE_RATE,
    devices::kala::KalaSnapshot,
    live::{self, AUDIBLE_BRIDGE, AUDIBLE_E8, Input, Live, VisualTelemetry},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

pub(crate) const NO_MIC: &str =
    "Geen microfoon gevonden · kies een invoerapparaat bij Instellingen.";
pub(crate) const NO_SOUND: &str =
    "Geen geluid opgenomen · controleer je microfoon bij Instellingen.";

pub enum AudioCommand {
    Engine(Box<Engine>, bool),
    Play(bool),
    Panic(u64),
    ListenChange(f64, u64),
    CancelListen(u64),
    Seek(f64),
    Loop(Option<Range<f64>>),
    Select(Option<String>),
    Key(u8, Option<f64>),
    Midi(u16, u8, Option<f64>),
    ComputerKey(u8, Option<f64>),
    RememberPad(Pitch),
    OrganismKeys(bool),
    OrganismProject(Option<Arc<Document>>),
    ModWheel(u8),
    ProjectLight(f64),
    Audition(Option<Arc<[Frame]>>),
    AuditionLoop(Arc<[Frame]>),
    AuditionContact(Arc<[Frame]>),
    Inspect,
    InspectInput(Option<String>),
    Setup(Preferences),
    Capture(Option<Arc<Document>>, Option<String>, f64),
    FinishCapture,
    /// Pitch bend in semitones on the selected track: MIDI wheel or a note bent by hand.
    Bend(f64),
    MidiBend(f64),
    Sustain(u16, bool),
    /// Hear the input live through the output.
    Monitor(bool),
    /// Click on each beat while playing; the number is the beats in a bar, for the accent.
    Metronome(Option<f64>),
    /// Read gain reduction for these named effects on this channel.
    Watch(Option<Channel>, Vec<String>),
    Visuals(bool),
    /// Capture the last few seconds of master output (Shesha remainder).
    CaptureRemainder(f32),
    /// Drop a stone into a Kala track's pool at x, y (0..1, y down) with a velocity.
    DropStone(String, f32, f32, f32),
    Shutdown,
}

#[derive(Clone, Default, PartialEq)]
pub struct Position {
    pub beat: f64,
    pub master: Frame,
    pub tracks: Vec<Frame>,
    pub returns: Vec<Frame>,
    pub track_names: Arc<[String]>,
    pub return_names: Arc<[String]>,
    /// RMS beside each peak above: master, then tracks, then returns.
    pub rms: Vec<Frame>,
    /// Gain reduction in dB (<= 0) of the watched channel's dynamics, by effect name.
    pub gr: Vec<(String, f32)>,
    /// Input level while recording or monitoring.
    pub input: Option<Frame>,
    pub dropouts: u64,
    /// The live pool of the selected track, when it is a Kala.
    pub kala: Option<Box<KalaSnapshot>>,
    /// Live neural attractor telemetry (`flux`, `predictability`, `pause_depth`, `chaos_pull`, `phase_x`, `phase_y`).
    pub field: nada_core::field_warp::FieldTelemetry,
    pub glyph_motion: [u8; 3],
}

pub enum Event {
    Position(Position),
    Visual(Box<VisualTelemetry>),
    Note(String, Pitch, Option<f64>, f64),
    LiveNote(Instant, Pitch, Option<f32>, u64),
    Light(std::path::PathBuf, f64),
    Devices(live::Devices, Vec<String>),
    InputChannels(Option<String>, Result<u16, String>),
    Info(String),
    Error(String),
    Capturing,
    CaptureProgress(String, f64, f64),
    Captured(Capture),
    CaptureEnded,
    CaptureFailed(String),
    Remainder(Vec<Frame>),
    RetrySilent(String),
}

pub fn spawn(ctx: Context) -> (Sender<AudioCommand>, Receiver<Event>) {
    let (send, recv) = mpsc::channel();
    let (events, replies) = mpsc::channel();
    let midi = send.clone();
    thread::spawn(move || {
        let emit = |event| {
            let _ = events.send(event);
            ctx.request_repaint();
        };
        let mut audio = Audio::default();
        let mut last = Instant::now();
        let mut last_recovery = Instant::now();
        let mut recovery_error = None;
        loop {
            match recv.recv_timeout(Duration::from_millis(6)) {
                Ok(AudioCommand::Shutdown) => break,
                Ok(command) => {
                    if let Err(e) = audio.command(command, &midi, &emit) {
                        emit(Event::Error(e));
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => (),
            }
            if last.elapsed() >= Duration::from_secs_f64(1.0 / 60.0) {
                if let Err(e) = audio.tick(&emit) {
                    emit(Event::Error(e));
                }
                last = Instant::now();
            }
            if last_recovery.elapsed() >= Duration::from_millis(250) {
                if let Some(live) = &mut audio.live {
                    let error = live.check().err();
                    if error != recovery_error {
                        if let Some(error) = &error {
                            emit(Event::Error(error.clone()));
                        } else {
                            emit(Event::Info("Audio output recovered.".into()));
                        }
                        recovery_error = error;
                    }
                }
                last_recovery = Instant::now();
            }
        }
    });
    (send, replies)
}

struct Metronome {
    bar: f64,
    last: Option<i64>,
    click: Arc<[Frame]>,
    accent: Arc<[Frame]>,
}

struct Take {
    capture: Capture,
    input: Option<Input>,
    start: Instant,
    click: Arc<[Frame]>,
    next_click: Instant,
    interval: Duration,
}

struct HeldNote {
    track: Option<String>,
    pitch: Pitch,
    clip_pitch: Pitch,
    started: Instant,
    note_id: u64,
    velocity: f64,
    overlap: bool,
    organism: bool,
}

#[derive(Default)]
struct Audio {
    live: Option<Live>,
    tracks: Arc<[String]>,
    returns: Arc<[String]>,
    tempo: f64,
    playing: bool,
    panic_generation: u64,
    selected: Option<String>,
    held: BTreeMap<(u16, u8), HeldNote>,
    next_note_id: u64,
    sustain: BTreeMap<u16, BTreeSet<String>>,
    organism: bool,
    organism_project: Option<Arc<Document>>,
    light_override: Option<f64>,
    prefs: Preferences,
    reopen: bool,
    silent_fallback: bool,
    loop_range: Option<Range<f64>>,
    midi: Vec<midir::MidiInputConnection<()>>,
    take: Option<Take>,
    published: Position,
    monitor: bool,
    monitor_input: Option<Input>,
    metronome: Option<Metronome>,
    watch: Option<(Channel, Vec<String>)>,
    scratch: Vec<Frame>,
    visual_on: bool,
    visual_previous: Option<VisualTelemetry>,
    visual_sent: Option<Instant>,
}

impl Audio {
    fn command(
        &mut self,
        command: AudioCommand,
        midi: &Sender<AudioCommand>,
        emit: &impl Fn(Event),
    ) -> Result<(), String> {
        match command {
            AudioCommand::Engine(engine, reset) => {
                if reset {
                    self.release_keys(|_| true, emit);
                }
                let tempo = engine.tempo_bpm();
                let tracks = Arc::from(engine.track_names());
                let returns = Arc::from(engine.return_names());
                if let Some(live) = self.live.as_mut().filter(|_| !self.reopen) {
                    live.swap(*engine)?;
                } else {
                    let position = self.position();
                    let fallback = engine.duration();
                    let output = self.prefs.output.as_deref();
                    let forced_null = forced_null();
                    // An explicit null output takes precedence throughout a test session.
                    let output = if forced_null || self.silent_fallback {
                        Some("null")
                    } else {
                        output
                    };
                    // Let go of the old device first: a card can have one owner.
                    self.live = None;
                    let opened = match Live::open_buffered(*engine, output, self.prefs.buffer) {
                        Ok(live) => live,
                        Err(error) if output != Some("null") => {
                            self.silent_fallback = true;
                            self.reopen = true;
                            emit(Event::RetrySilent(error));
                            return Ok(());
                        }
                        Err(error) => return Err(error),
                    };
                    self.live = Some(opened);
                    self.reopen = false;
                    if self.monitor {
                        self.restart_monitor(emit);
                    }
                    if !reset {
                        let live = self.live.as_mut().unwrap();
                        live.seek(frame_at(position, tempo).min(fallback))?;
                        if self.playing {
                            live.play()?;
                        }
                    }
                }
                if reset || self.tracks != tracks || self.returns != returns {
                    self.published = Position::default();
                }
                self.tempo = tempo;
                self.tracks = tracks;
                self.returns = returns;
                if reset {
                    self.playing = false;
                    self.held.clear();
                    if self
                        .take
                        .as_ref()
                        .is_some_and(|take| take.capture.base.is_some())
                    {
                        self.take = None;
                    }
                    self.loop_range = None;
                    let live = self.live.as_mut().unwrap();
                    live.stop()?;
                    live.audition(None)?;
                    live.contact(None)?;
                    live.seek(0)?;
                }
                if reset {
                    self.light_override = None;
                } else if let Some(light) = self.light_override {
                    self.live.as_mut().unwrap().set_light(light)?;
                }
                self.live
                    .as_ref()
                    .unwrap()
                    .watch_visual_track(self.selected.as_deref());
                if reset {
                    self.visual_previous = None;
                }
                self.set_loop()?;
            }
            AudioCommand::Setup(prefs) => {
                self.reopen |=
                    self.prefs.output != prefs.output || self.prefs.buffer != prefs.buffer;
                let input_changed = self.prefs.input != prefs.input
                    || self.prefs.input_channels != prefs.input_channels;
                self.silent_fallback = false;
                self.prefs = prefs;
                self.release_keys(|source| source >= 2, emit);
                self.connect_midi(midi);
                if input_changed && self.monitor {
                    self.restart_monitor(emit);
                }
            }
            AudioCommand::MidiBend(_) if self.organism => {}
            AudioCommand::Bend(semitones) | AudioCommand::MidiBend(semitones) => {
                if let (Some(live), Some(track)) = (&mut self.live, &self.selected) {
                    let _ = live.pitch_bend(track, semitones.clamp(-24., 24.));
                }
            }
            AudioCommand::Sustain(source, down) => {
                if down {
                    let destinations = self.sustain.entry(source).or_default();
                    if let (Some(live), Some(track)) = (&mut self.live, &self.selected)
                        && live.sustain(track, true).is_ok()
                    {
                        destinations.insert(track.clone());
                    }
                } else {
                    self.release_sustain(source);
                }
            }
            AudioCommand::Monitor(on) => {
                self.monitor = on;
                if on {
                    self.restart_monitor(emit);
                } else {
                    self.monitor_input = None;
                    if let Some(live) = &mut self.live {
                        live.set_monitor(false);
                        let _ = live.detach_monitor();
                    }
                }
            }
            AudioCommand::Metronome(bar) => {
                self.metronome = bar.map(|bar| Metronome {
                    bar,
                    last: None,
                    click: count_click(),
                    accent: click(1650., 0.36),
                });
            }
            AudioCommand::Watch(channel, names) => {
                self.watch = channel.map(|channel| (channel, names));
            }
            AudioCommand::Inspect => {
                let midi = midir::MidiInput::new("Nada")
                    .ok()
                    .map(|input| {
                        input
                            .ports()
                            .iter()
                            .filter_map(|port| input.port_name(port).ok())
                            .collect()
                    })
                    .unwrap_or_default();
                emit(Event::Devices(live::devices()?, midi));
            }
            AudioCommand::InspectInput(input) => {
                let channels = Input::channel_count(input.as_deref());
                emit(Event::InputChannels(input, channels));
            }
            AudioCommand::Select(track) => {
                self.selected = track;
                if let Some(live) = &self.live {
                    live.watch_visual_track(self.selected.as_deref());
                }
            }
            AudioCommand::Visuals(on) => {
                self.visual_on = on;
                self.visual_previous = None;
                self.visual_sent = None;
            }
            AudioCommand::Key(pitch, value) => self.key(0, pitch, value, emit),
            AudioCommand::ComputerKey(pitch, value) => self.key(1, pitch, value, emit),
            AudioCommand::Midi(source, pitch, value) => self.key(source, pitch, value, emit),
            // Pad hits share the event clock with live keys and MIDI. The pad is a one-shot.
            AudioCommand::RememberPad(pitch) => {
                self.next_note_id += 1;
                let at = Instant::now();
                emit(Event::LiveNote(at, pitch, Some(0.8), self.next_note_id));
                emit(Event::LiveNote(at, pitch, None, self.next_note_id));
            }
            AudioCommand::OrganismKeys(enabled) => {
                if self.organism != enabled {
                    self.release_keys(|source| source != 0, emit);
                    self.organism = enabled;
                    if enabled && let (Some(live), Some(track)) = (&mut self.live, &self.selected) {
                        let _ = live.pitch_bend(track, 0.);
                    }
                }
            }
            AudioCommand::OrganismProject(Some(doc)) => {
                if self
                    .organism_project
                    .as_ref()
                    .is_some_and(|previous| previous.dir != doc.dir)
                    && self.light_override.take().is_some()
                    && let Some(live) = &mut self.live
                {
                    live.set_light(doc.project.light)?;
                }
                if self.light_override == Some(doc.project.light) {
                    self.light_override = None;
                }
                self.organism_project = Some(doc);
            }
            AudioCommand::OrganismProject(None) => {
                self.organism_project = None;
                self.light_override = None;
            }
            AudioCommand::ProjectLight(light) => {
                self.light_override = None;
                if let Some(live) = &mut self.live {
                    live.set_light(light)?;
                }
            }
            AudioCommand::ModWheel(value) => {
                if self.organism
                    && let (Some(live), Some(doc)) = (&mut self.live, &self.organism_project)
                {
                    let light = organism_keys::wheel_light(value);
                    live.set_light(light)?;
                    self.light_override = Some(light);
                    emit(Event::Light(doc.dir.clone(), light));
                }
            }
            AudioCommand::Loop(range) => {
                self.loop_range = range;
                self.set_loop()?;
            }
            AudioCommand::Play(play) => {
                if let Some(live) = &mut self.live {
                    if play {
                        live.play()?;
                    } else {
                        live.stop()?;
                    }
                    self.playing = play;
                }
            }
            AudioCommand::ListenChange(beat, generation) => {
                if generation >= self.panic_generation
                    && let Some(live) = &mut self.live
                {
                    live.seek(frame_at(beat, self.tempo))?;
                    live.play()?;
                    self.playing = true;
                }
            }
            AudioCommand::CancelListen(generation) => {
                self.panic_generation = self.panic_generation.max(generation);
            }
            AudioCommand::Panic(generation) => {
                self.panic_generation = self.panic_generation.max(generation);
                if let Some(live) = &mut self.live {
                    live.panic()?;
                }
                let at = Instant::now();
                for note in self.held.values() {
                    emit(Event::LiveNote(at, note.pitch, None, note.note_id));
                }
                self.playing = false;
                self.held.clear();
                self.sustain.clear();
                self.monitor = false;
                self.monitor_input = None;
            }
            AudioCommand::Seek(beat) => {
                if let Some(live) = &mut self.live {
                    live.seek(frame_at(beat, self.tempo))?;
                }
            }
            cmd @ (AudioCommand::Audition(_)
            | AudioCommand::AuditionLoop(_)
            | AudioCommand::AuditionContact(_)) => {
                if !matches!(cmd, AudioCommand::Audition(None))
                    && self.organism_project.is_none()
                    && (self.live.is_none() || self.reopen)
                {
                    let engine = || {
                        Engine::prepare(
                            &nada_core::Project::default(),
                            std::path::Path::new("."),
                            None,
                        )
                        .map(|engine| AudioCommand::Engine(Box::new(engine), true))
                    };
                    self.command(engine()?, midi, emit)?;
                    if self.live.is_none() && self.silent_fallback {
                        self.command(engine()?, midi, emit)?;
                    }
                }
                if let Some(live) = &mut self.live {
                    match cmd {
                        AudioCommand::Audition(sound) => live.audition(sound)?,
                        AudioCommand::AuditionLoop(sound) => live.audition_loop(sound)?,
                        AudioCommand::AuditionContact(sound) => live.contact(Some(sound))?,
                        _ => unreachable!(),
                    }
                }
            }
            AudioCommand::Capture(doc, track, beat) => {
                if self.take.is_none() {
                    if forced_null() || self.prefs.output.as_deref() == Some("null") {
                        emit(Event::CaptureFailed(NO_MIC.into()));
                    } else {
                        self.begin(doc, track, beat);
                        self.check_capture(emit);
                    }
                }
            }
            AudioCommand::FinishCapture => self.finish(emit),
            AudioCommand::CaptureRemainder(seconds) => {
                let frames = self
                    .live
                    .as_ref()
                    .map(|live| live.capture_remainder(seconds))
                    .unwrap_or_default();
                emit(Event::Remainder(frames));
            }
            AudioCommand::DropStone(track, x, y, velocity) => {
                if let Some(live) = &mut self.live {
                    let _ = live.drop_stone(&track, x, y, velocity);
                }
            }
            AudioCommand::Shutdown => (),
        }
        Ok(())
    }

    fn position(&self) -> f64 {
        self.live.as_ref().map_or(0., |live| {
            live.position() as f64 * self.tempo / (60. * f64::from(SAMPLE_RATE))
        })
    }

    fn set_loop(&mut self) -> Result<(), String> {
        if let Some(live) = &mut self.live {
            let range = self
                .loop_range
                .as_ref()
                .map(|r| frame_at(r.start, self.tempo)..frame_at(r.end, self.tempo));
            live.loop_range(range)?;
        }
        Ok(())
    }

    fn key(&mut self, source: u16, key: u8, value: Option<f64>, emit: &impl Fn(Event)) {
        let beat = self.position();
        let Some(live) = &mut self.live else { return };
        let physical = (source, key);
        if let Some(velocity) = value {
            if self.held.contains_key(&physical) {
                return;
            }
            let organism = source != 0 && self.organism;
            let project = self.organism_project.as_ref();
            let resolved = project.filter(|_| organism);
            let sound = if let Some(doc) = resolved {
                organism_keys::key_sound(key, &organism_keys::piece_pitches(&doc.project, beat))
            } else {
                KeySound::Note(Pitch {
                    note: key,
                    cents: 0.,
                })
            };
            let (mut pitch, bridge) = match sound {
                KeySound::Note(pitch) => (pitch, false),
                KeySound::Bridge(left, right) => {
                    let pitch = if velocity < 0.5 { left } else { right };
                    (pitch, true)
                }
            };
            let track = if bridge {
                None
            } else if organism {
                let playable = |name: &str| {
                    self.organism_project.as_ref().is_some_and(|doc| {
                        doc.project
                            .tracks
                            .get(name)
                            .and_then(|track| track.instrument.as_ref())
                            .is_some_and(|device| !matches!(device.kind.as_str(), "drums" | "kit"))
                    })
                };
                self.selected
                    .as_ref()
                    .filter(|name| playable(name))
                    .or_else(|| {
                        self.organism_project
                            .as_ref()?
                            .project
                            .order
                            .iter()
                            .find(|name| playable(name))
                    })
            } else {
                self.selected.as_ref()
            };
            let played = track.filter(|track| {
                if resolved.is_some() {
                    live.note_on_exact(track, pitch.note, pitch.cents, velocity)
                } else {
                    live.note_on_tuned(track, pitch.note, pitch.cents, velocity)
                }
                .is_ok()
            });
            let mut clip_pitch = pitch;
            if let Some(track) = played {
                if let Some(destinations) = self.sustain.get_mut(&source)
                    && !destinations.contains(track)
                    && live.sustain(track, true).is_ok()
                {
                    destinations.insert(track.clone());
                }
                if let Some(doc) = project
                    && let Some(part) = doc.project.tracks.get(track)
                {
                    let cents =
                        pitch.static_shruti_cents(&doc.project, organism_keys::track_follow(part));
                    if resolved.is_some() {
                        clip_pitch.cents = (clip_pitch.cents - cents).clamp(-1200., 1200.);
                    } else {
                        pitch.cents += cents;
                    }
                }
                emit(Event::Note(track.clone(), clip_pitch, value, beat));
            } else if bridge {
                Self::contact(live, pitch, velocity, 0.035, true, false);
            } else if organism && track.is_none() {
                Self::contact(live, pitch, velocity, 0.09, false, false);
            } else if source == 0 {
                return;
            }
            let started = Instant::now();
            self.next_note_id += 1;
            let note_id = self.next_note_id;
            emit(Event::LiveNote(
                started,
                pitch,
                Some(velocity as f32),
                note_id,
            ));
            let organism = organism && !bridge && (played.is_some() || track.is_none());
            let mut overlap = false;
            if organism {
                for (&(_, previous), held) in &mut self.held {
                    if held.organism && organism_keys::seam_neighbors(previous, key) {
                        held.overlap = true;
                        overlap = true;
                    }
                }
            }
            self.held.insert(
                physical,
                HeldNote {
                    track: played.cloned(),
                    pitch,
                    clip_pitch,
                    started,
                    note_id,
                    velocity,
                    overlap,
                    organism,
                },
            );
        } else if let Some(note) = self.held.remove(&physical) {
            emit(Event::LiveNote(
                Instant::now(),
                note.pitch,
                None,
                note.note_id,
            ));
            if let Some(track) = note.track {
                let held_for_pitch = || {
                    self.held.values().filter(|other| {
                        other.track.as_ref() == Some(&track) && other.pitch.note == note.pitch.note
                    })
                };
                if held_for_pitch().next().is_none() {
                    let _ = live.note_off(&track, note.pitch.note);
                }
                if !held_for_pitch().any(|other| other.clip_pitch == note.clip_pitch) {
                    emit(Event::Note(track, note.clip_pitch, None, beat));
                }
            }
            if note.organism {
                let hold = note.started.elapsed().as_secs_f32();
                Self::contact(
                    live,
                    note.pitch,
                    note.velocity,
                    hold,
                    note.overlap || hold < 0.085,
                    true,
                );
            }
        }
    }

    fn contact(live: &mut Live, pitch: Pitch, velocity: f64, hold: f32, cut: bool, release: bool) {
        let hold = hold.clamp(0.025, 0.65);
        let mut frames = nada_core::devices::bridge::render_knock_release_preview(
            hold,
            cut,
            pitch.hz(),
            (0.16 + 0.42 * velocity) as f32,
        );
        if release {
            let edge = (hold * SAMPLE_RATE as f32).round() as usize;
            frames.drain(..edge.saturating_sub(300));
        }
        let gain = (velocity * 0.64) as f32;
        for frame in &mut frames {
            *frame = frame.map(|sample| sample * gain);
        }
        let _ = live.contact(Some(frames.into()));
    }

    fn release_sustain(&mut self, source: u16) {
        if let Some(destinations) = self.sustain.remove(&source)
            && let Some(live) = &mut self.live
        {
            for track in destinations {
                if !self.sustain.values().any(|other| other.contains(&track)) {
                    let _ = live.sustain(&track, false);
                }
            }
        }
    }

    fn release_keys(&mut self, matches: impl Fn(u16) -> bool, emit: &impl Fn(Event)) {
        let pedals: Vec<_> = self
            .sustain
            .keys()
            .copied()
            .filter(|source| matches(*source))
            .collect();
        for source in pedals {
            self.release_sustain(source);
        }
        let keys: Vec<_> = self
            .held
            .keys()
            .copied()
            .filter(|(source, _)| matches(*source))
            .collect();
        for (source, pitch) in keys {
            if let Some(note) = self.held.get_mut(&(source, pitch)) {
                note.organism = false;
            }
            self.key(source, pitch, None, emit);
        }
    }

    fn connect_midi(&mut self, midi: &Sender<AudioCommand>) {
        self.midi.clear();
        let Ok(input) = midir::MidiInput::new("Nada") else {
            return;
        };
        for (index, port) in input.ports().into_iter().enumerate() {
            let name = input.port_name(&port).unwrap_or_default();
            if self
                .prefs
                .midi
                .as_ref()
                .is_some_and(|selected| *selected != name)
            {
                continue;
            }
            let Ok(input) = midir::MidiInput::new("Nada") else {
                continue;
            };
            let midi = midi.clone();
            if let Ok(connection) = input.connect(
                &port,
                "Nada notes",
                move |_, bytes, _| {
                    if let [status, data, value] = bytes {
                        let source = 2 + (index.min(4094) as u16) * 16 + u16::from(status & 0x0f);
                        let command = match (status & 0xf0, *data, *value) {
                            (0x90, pitch, v) if v != 0 => {
                                AudioCommand::Midi(source, pitch, Some(f64::from(v) / 127.))
                            }
                            (0x80 | 0x90, pitch, _) => AudioCommand::Midi(source, pitch, None),
                            (0xB0, 1, v) => AudioCommand::ModWheel(v),
                            (0xB0, 64, v) => AudioCommand::Sustain(source, v >= 64),
                            (0xE0, lsb, msb) => {
                                let bend = (i32::from(msb) << 7 | i32::from(lsb)) - 8192;
                                AudioCommand::MidiBend(f64::from(bend) / 8192. * 2.)
                            }
                            _ => return,
                        };
                        let _ = midi.send(command);
                    }
                },
                (),
            ) {
                self.midi.push(connection);
            }
        }
    }

    fn begin(&mut self, doc: Option<Arc<Document>>, track: Option<String>, beat: f64) {
        let track = track.filter(|_| doc.is_some());
        let count_in = doc
            .as_ref()
            .filter(|_| self.prefs.count_in && track.is_some());
        let interval = count_in.map_or(Duration::ZERO, |doc| count_interval(&doc.project));
        let count = count_in.map_or(0, |doc| u32::from(doc.project.time_signature[0]));
        let now = Instant::now();
        let click = count_in.map_or_else(Arc::default, |_| count_click());
        self.take = Some(Take {
            capture: Capture {
                base: doc,
                track,
                beat,
                rate: 0,
                channels: 0,
                frames: Vec::new(),
            },
            input: None,
            start: now + interval * count,
            click,
            next_click: now,
            interval,
        });
    }

    fn finish(&mut self, emit: &impl Fn(Event)) {
        let Some(mut take) = self.take.take() else {
            return;
        };
        let failure = take.input.take().and_then(|input| {
            input
                .finish(&mut take.capture.frames)
                .err()
                .or_else(|| take.capture.frames.is_empty().then(|| NO_SOUND.into()))
        });
        let saved =
            !take.capture.frames.is_empty() && (failure.is_none() || take.capture.base.is_some());
        if saved {
            emit(Event::CaptureEnded);
            emit(Event::Captured(take.capture));
            if let Some(error) = failure {
                emit(Event::Info(format!("{error} Saving the recorded audio.")));
            }
        } else {
            emit(Event::CaptureFailed(
                if failure.is_some() && !take.capture.frames.is_empty() {
                    "De microfoonverbinding viel weg. Neem je stem opnieuw op.".into()
                } else {
                    NO_SOUND.into()
                },
            ));
        }
        if self.monitor {
            self.restart_monitor(emit);
        }
    }

    /// Open (or reopen) the monitored input. A take opens its own monitored input instead.
    fn restart_monitor(&mut self, emit: &impl Fn(Event)) {
        self.monitor_input = None;
        if self.take.as_ref().is_some_and(|take| take.input.is_some()) {
            return;
        }
        let Some(live) = &mut self.live else {
            return;
        };
        let opened = live.attach_monitor().and_then(|producer| {
            Input::open_monitored(
                self.prefs.input.as_deref(),
                self.prefs.input_channels,
                Some(producer),
            )
        });
        match opened {
            Ok(input) => {
                live.set_monitor(true);
                self.monitor_input = Some(input);
            }
            Err(error) => {
                live.set_monitor(false);
                emit(Event::Error(format!("Input monitoring: {error}")));
            }
        }
    }

    fn metronome_tick(&mut self) -> Result<(), String> {
        let beat = self.position();
        let (Some(live), Some(metronome)) = (&mut self.live, &mut self.metronome) else {
            return Ok(());
        };
        if !self.playing {
            metronome.last = None;
            return Ok(());
        }
        let index = beat.floor() as i64;
        if metronome.last != Some(index) {
            // Only a fresh beat clicks: a seek into the middle of one waits for the next.
            let fresh = beat.fract() < 0.12;
            if metronome.last.is_some() && fresh {
                let bar = metronome.bar.max(1.);
                let accent = (index as f64).rem_euclid(bar) < 0.5;
                live.audition(Some(if accent {
                    metronome.accent.clone()
                } else {
                    metronome.click.clone()
                }))?;
            }
            metronome.last = Some(index);
        }
        Ok(())
    }

    fn tick(&mut self, emit: &impl Fn(Event)) -> Result<(), String> {
        self.check_capture(emit);
        self.metronome_tick()?;
        if let Some(input) = &mut self.monitor_input {
            self.scratch.clear();
            if let Err(error) = input.drain(&mut self.scratch) {
                self.monitor_input = None;
                emit(Event::Error(format!("Input monitoring: {error}")));
            }
        }
        let input = self
            .take
            .as_ref()
            .and_then(|take| take.input.as_ref())
            .or(self.monitor_input.as_ref())
            .map(Input::input_peaks);
        if let Some(live) = &self.live {
            let visual = live.visual_telemetry();
            let rms = visual.rms_history[63];
            if self.visual_on
                && self
                    .visual_sent
                    .is_none_or(|t| t.elapsed().as_secs_f32() >= 1.0 / 60.0)
            {
                let active = |v: &VisualTelemetry| {
                    v.flags & (AUDIBLE_E8 | AUDIBLE_BRIDGE) != 0
                        || v.rms_history.iter().rev().take(4).any(|r| *r > 1e-4)
                        || v.master.iter().any(|band| band[0] > 1e-4)
                        || (v.release_frame != u64::MAX
                            && v.frame.saturating_sub(v.release_frame)
                                <= 4 * u64::from(SAMPLE_RATE))
                };
                if self.visual_previous.as_ref().is_none_or(|old| {
                    visual.frame != old.frame
                        && (active(&visual)
                            || active(old)
                            || visual.watch_generation != old.watch_generation
                            || visual.light_depth != old.light_depth
                            || visual.flags != old.flags)
                }) {
                    self.visual_previous = Some(visual);
                    self.visual_sent = Some(Instant::now());
                    emit(Event::Visual(Box::new(visual)));
                }
            }
            let quantize = |v: f32| (32.0 * v.clamp(0.0, 1.0)).round() as u8;
            let master = live.take_meter(None).unwrap_or_default();
            let tracks: Vec<_> = self
                .tracks
                .iter()
                .map(|t| live.take_meter(Some(t)).unwrap_or_default())
                .collect();
            let returns: Vec<_> = self
                .returns
                .iter()
                .map(|t| live.take_return_meter(t).unwrap_or_default())
                .collect();
            let gr = self
                .watch
                .as_ref()
                .map_or_else(Vec::new, |(channel, names)| {
                    names
                        .iter()
                        .filter_map(|name| {
                            let db = match channel {
                                Channel::Track(track) => live.take_effect_gr_db(Some(track), name),
                                Channel::Return(bus) => live.take_return_effect_gr_db(bus, name),
                                Channel::Master => live.take_effect_gr_db(None, name),
                            }?;
                            Some((name.clone(), db))
                        })
                        .collect()
                });
            let mut next = Position {
                beat: self.position(),
                master: master.peak,
                track_names: self.tracks.clone(),
                return_names: self.returns.clone(),
                tracks: tracks.iter().map(|m| m.peak).collect(),
                returns: returns.iter().map(|m| m.peak).collect(),
                rms: std::iter::once(master.rms)
                    .chain(tracks.iter().map(|m| m.rms))
                    .chain(returns.iter().map(|m| m.rms))
                    .collect(),
                gr,
                input,
                dropouts: live.output_status().dropouts,
                kala: self
                    .selected
                    .as_ref()
                    .and_then(|track| live.take_kala_snapshot(track))
                    .map(Box::new),
                field: live.field_telemetry(),
                glyph_motion: [
                    quantize(visual.slow.into_iter().fold(0.0, f32::max).sqrt()),
                    quantize(visual.body_energy.into_iter().sum::<f32>().sqrt()),
                    quantize(2.0 * rms),
                ],
            };
            let decay = |next: &mut Frame, before: Frame| {
                for (value, old) in next.iter_mut().zip(before) {
                    *value = value.max(old * 0.87);
                    if *value < 0.001 {
                        *value = 0.;
                    }
                }
            };
            decay(&mut next.master, self.published.master);
            for (next, before) in next
                .tracks
                .iter_mut()
                .chain(&mut next.returns)
                .zip(self.published.tracks.iter().chain(&self.published.returns))
            {
                decay(next, *before);
            }
            if next != self.published {
                self.published = next.clone();
                emit(Event::Position(next));
            }
        } else if input != self.published.input {
            self.published.input = input;
            emit(Event::Position(self.published.clone()));
        }
        Ok(())
    }

    fn check_capture(&mut self, emit: &impl Fn(Event)) {
        if let Err(error) = self.capture_tick(emit) {
            self.take = None;
            emit(Event::CaptureFailed(error));
            if self.monitor {
                self.restart_monitor(emit);
            }
        }
    }

    fn capture_tick(&mut self, emit: &impl Fn(Event)) -> Result<(), String> {
        let Some(take) = &mut self.take else {
            return Ok(());
        };
        if let Some(input) = &mut take.input {
            if input.drain(&mut take.capture.frames).is_err() {
                self.finish(emit);
                return Ok(());
            }
            if let Some(track) = &take.capture.track {
                emit(Event::CaptureProgress(
                    track.clone(),
                    take.capture.beat,
                    take.capture.frames.len() as f64 * self.tempo
                        / (60. * f64::from(input.sample_rate)),
                ));
            }
            if take.capture.frames.len() as u64 >= u64::from(input.sample_rate) * 600 {
                self.finish(emit);
                emit(Event::Info("Saved ten-minute recording.".into()));
            }
        } else {
            let now = Instant::now();
            if now < take.start {
                if now >= take.next_click {
                    if let Some(live) = &mut self.live {
                        live.audition(Some(take.click.clone()))?;
                    }
                    take.next_click += take.interval;
                }
                return Ok(());
            }
            // A take is monitored through its own input, so the device has one reader.
            self.monitor_input = None;
            let monitor = match (&mut self.live, self.monitor && take.capture.base.is_some()) {
                (Some(live), true) => Some(live.attach_monitor()?),
                _ => None,
            };
            let input = Input::open_monitored(
                self.prefs.input.as_deref(),
                self.prefs.input_channels,
                monitor,
            )
            .map_err(|_| NO_MIC.to_owned())?;
            take.capture.rate = input.sample_rate;
            take.capture.channels = input.channels;
            take.input = Some(input);
            if take.capture.track.is_some() {
                let start = take.capture.beat;
                take.capture.beat = (start - self.prefs.latency_ms * self.tempo / 60_000.).max(0.);
                if let Some(live) = &mut self.live {
                    live.seek(frame_at(start, self.tempo))?;
                    live.play()?;
                    self.playing = true;
                }
            }
            emit(Event::Capturing);
        }
        Ok(())
    }
}

fn forced_null() -> bool {
    std::env::var_os("NADA_OUTPUT").is_some_and(|output| output == "null")
}

fn frame_at(beat: f64, tempo: f64) -> u64 {
    (beat.max(0.) * 60. / tempo * f64::from(SAMPLE_RATE)).round() as u64
}

pub fn count_interval(project: &nada_core::Project) -> Duration {
    Duration::from_secs_f64(60. / project.tempo_bpm * 4. / f64::from(project.time_signature[1]))
}

pub fn count_click() -> Arc<[Frame]> {
    click(1150., 0.30)
}

fn click(hz: f64, level: f64) -> Arc<[Frame]> {
    (0..1800)
        .map(|i| {
            let t = f64::from(i) / f64::from(SAMPLE_RATE);
            [(level * (std::f64::consts::TAU * hz * t).sin() * (-150. * t).exp()) as f32; 2]
        })
        .collect::<Vec<_>>()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn organism_midi_sounds_the_resolved_third_once_and_records_an_offset() {
        let project = nada_core::Project::parse(
            r#"
key = "D minor"
tuning = "22_shruti"
raga = "yaman"
order = ["tone"]
[tracks.tone.instrument]
kind = "synth"
params = { wave_a = "sine", wave_b = "sine", osc_mix = 0, attack_ms = 0 }
"#,
        )
        .unwrap();
        let mut ui = crate::test_ui::TestUi::new();
        let base = ui.open_empty_project();
        let engine = Engine::prepare(&project, &base.dir, None).unwrap();
        let (live, mut output) = Live::null(engine);
        let mut audio = Audio {
            live: Some(live),
            organism: true,
            selected: Some("tone".into()),
            organism_project: Some(Arc::new(base.with_project(project))),
            ..Audio::default()
        };
        let (send, events) = mpsc::channel();
        let emit = |event| send.send(event).unwrap();
        audio.key(1, 64, Some(0.7), &emit);
        let mut frames = vec![[0.; 2]; (SAMPLE_RATE / 2) as usize];
        output.render(&mut frames);
        let crossings: Vec<_> = frames
            .windows(2)
            .enumerate()
            .skip(1024)
            .filter_map(|(i, pair)| {
                let [a, b] = [f64::from(pair[0][0]), f64::from(pair[1][0])];
                (a < 0. && b >= 0.).then(|| i as f64 - a / (b - a))
            })
            .collect();
        let hz = f64::from(SAMPLE_RATE) * (crossings.len() - 1) as f64
            / (crossings.last().unwrap() - crossings[0]);
        let d4 = 440. * 2.0_f64.powf(-7. / 12.);
        assert!((hz - d4 * 5. / 4.).abs() < 0.1, "{hz} Hz");

        audio.key(1, 64, None, &emit);
        let recorded: Vec<_> = events
            .try_iter()
            .filter_map(|event| match event {
                Event::Note(_, pitch, value, _) => Some((pitch.note, pitch.cents, value)),
                _ => None,
            })
            .collect();
        assert_eq!(recorded, [(66, 0., Some(0.7)), (66, 0., None)]);
    }

    #[test]
    fn sustain_release_reaches_each_track_used_before_selection_changed() {
        let project = nada_core::Project::parse(
            r#"
order = ["one", "two"]
[tracks.one.instrument]
kind = "synth"
params = { release_ms = 10 }
[tracks.two.instrument]
kind = "synth"
params = { release_ms = 10 }
"#,
        )
        .unwrap();
        let engine = Engine::prepare(&project, std::path::Path::new("."), None).unwrap();
        let (live, mut output) = Live::null(engine);
        let mut audio = Audio {
            live: Some(live),
            ..Audio::default()
        };
        let (commands, _) = mpsc::channel();
        for command in [
            AudioCommand::Select(Some("one".into())),
            AudioCommand::Sustain(2, true),
            AudioCommand::Midi(2, 60, Some(0.8)),
            AudioCommand::Select(Some("two".into())),
            AudioCommand::Midi(2, 60, None),
            AudioCommand::Midi(2, 64, Some(0.8)),
            AudioCommand::Midi(2, 64, None),
        ] {
            audio.command(command, &commands, &|_| {}).unwrap();
        }
        let mut frames = vec![[0.; 2]; 12_000];
        output.render(&mut frames);
        assert!(
            frames[10_000..]
                .iter()
                .flatten()
                .any(|sample| sample.abs() > 0.01)
        );
        audio
            .command(AudioCommand::Sustain(2, false), &commands, &|_| {})
            .unwrap();
        output.render(&mut frames);
        assert!(
            frames[10_000..]
                .iter()
                .flatten()
                .all(|sample| sample.abs() < 0.001)
        );
    }

    #[test]
    fn a_listen_command_already_in_flight_cannot_restart_after_panic() {
        let engine = Engine::prepare(
            &nada_core::Project::default(),
            std::path::Path::new("."),
            None,
        )
        .unwrap();
        let (live, _output) = Live::null(engine);
        let mut audio = Audio {
            live: Some(live),
            ..Audio::default()
        };
        let (commands, _) = mpsc::channel();
        for command in [AudioCommand::Panic(1), AudioCommand::ListenChange(0., 0)] {
            audio.command(command, &commands, &|_| {}).unwrap();
        }
        assert!(!audio.playing);
        audio
            .command(AudioCommand::ListenChange(0., 1), &commands, &|_| {})
            .unwrap();
        assert!(audio.playing);
    }

    #[test]
    fn live_memory_events_follow_computer_keys_midi_and_pads_without_a_take() {
        let mut ui = crate::test_ui::TestUi::new();
        let base = ui.open_empty_project();
        let project = nada_core::Project::parse(
            r#"
order = ["fluit"]
[tracks.fluit.instrument]
kind = "bansuri"
[[tracks.fluit.clips]]
kind = "notes"
start_beats = 0
length_beats = 4
notes = "0 66-13.686286c 1 0.8"
"#,
        )
        .unwrap();
        let engine = Engine::prepare(&project, &base.dir, None).unwrap();
        let (live, _output) = Live::null(engine);
        let mut audio = Audio {
            live: Some(live),
            selected: Some("fluit".into()),
            organism_project: Some(Arc::new(base.with_project(project))),
            ..Audio::default()
        };
        let (commands, _) = mpsc::channel();
        let (send, events) = mpsc::channel();
        let emit = |event| send.send(event).unwrap();
        let pad = Pitch {
            note: 69,
            cents: 1.955_000_9,
        };
        for command in [
            AudioCommand::ComputerKey(60, Some(0.8)),
            AudioCommand::ComputerKey(60, None),
            AudioCommand::OrganismKeys(true),
            AudioCommand::Midi(2, 60, Some(0.6)),
            AudioCommand::Midi(2, 60, None),
            AudioCommand::RememberPad(pad),
        ] {
            audio.command(command, &commands, &emit).unwrap();
        }
        assert!(audio.take.is_none());
        let events: Vec<_> = events
            .try_iter()
            .filter_map(|event| match event {
                Event::LiveNote(at, pitch, velocity, id) => Some((at, pitch, velocity, id)),
                _ => None,
            })
            .collect();
        assert!(events.windows(2).all(|pair| pair[0].0 <= pair[1].0));
        let plain = Pitch {
            note: 60,
            cents: 0.,
        };
        let organism = Pitch {
            note: 66,
            cents: -13.686_286,
        };
        assert_eq!(
            events
                .iter()
                .map(|&(_, pitch, velocity, _)| (pitch, velocity))
                .collect::<Vec<_>>(),
            [
                (plain, Some(0.8)),
                (plain, None),
                (organism, Some(0.6)),
                (organism, None),
                (pad, Some(0.8)),
                (pad, None),
            ]
        );
        assert_eq!(events[0].3, events[1].3);
        assert_eq!(events[2].3, events[3].3);
        assert_ne!(events[0].3, events[2].3);
        assert!(events[4].3 > events[3].3);
        assert_eq!((events[4].0, events[4].3), (events[5].0, events[5].3));
    }

    #[test]
    fn a_loop_audition_opens_audio_before_any_project_is_loaded() {
        let mut audio = Audio::default();
        audio.prefs.output = Some("null".into());
        let (midi, _) = mpsc::channel();
        audio
            .command(
                AudioCommand::AuditionLoop(Arc::from([[0.25; 2]; 48])),
                &midi,
                &|_| {},
            )
            .unwrap();
        assert!(audio.live.is_some());
        assert!(audio.organism_project.is_none());
    }

    #[test]
    fn null_output_rejects_a_standalone_capture_immediately() {
        let mut audio = Audio::default();
        audio.prefs.output = Some("null".into());
        let (midi, _) = mpsc::channel();
        let (send, events) = mpsc::channel();
        audio
            .command(AudioCommand::Capture(None, None, 0.), &midi, &|event| {
                send.send(event).unwrap()
            })
            .unwrap();
        assert!(audio.take.is_none());
        assert!(
            matches!(events.try_recv(), Ok(Event::CaptureFailed(message)) if message == NO_MIC)
        );
    }

    #[test]
    fn ending_capture_emits_the_buffered_take_and_ends_once() {
        let mut audio = Audio::default();
        audio.prefs.count_in = true;
        audio.begin(None, None, 0.0);
        assert_eq!(audio.take.as_ref().unwrap().interval, Duration::ZERO);
        let take = &mut audio.take.as_mut().unwrap().capture;
        take.rate = 44_100;
        take.channels = 1;
        take.frames = vec![[0.25; 2], [0.5; 2]];

        let (send, events) = mpsc::channel();
        let emit = |event| send.send(event).unwrap();
        audio.finish(&emit);
        audio.finish(&emit);
        let events: Vec<_> = events.try_iter().collect();
        assert!(matches!(
            events.as_slice(),
            [Event::CaptureEnded, Event::Captured(take)]
                if take.base.is_none() && take.rate == 44_100 && take.frames == [[0.25; 2], [0.5; 2]]
        ));
    }

    #[test]
    fn overlapping_white_keys_mark_both_sides_of_a_seam_and_clear_on_release() {
        let project = nada_core::Project::default();
        let engine = Engine::prepare(&project, std::path::Path::new("."), None).unwrap();
        let (live, _output) = Live::null(engine);
        let mut audio = Audio {
            live: Some(live),
            organism: true,
            ..Audio::default()
        };
        for (left, right) in [(64, 65), (71, 72)] {
            audio.key(1, left, Some(0.4), &|_| {});
            assert!(!audio.held[&(1, left)].overlap);
            audio.key(2, right, Some(0.9), &|_| {});
            assert!(audio.held[&(1, left)].overlap);
            assert!(audio.held[&(2, right)].overlap);
            audio.key(1, left, None, &|_| {});
            audio.key(2, right, None, &|_| {});
            assert!(audio.held.is_empty());
            audio.key(1, right, Some(0.5), &|_| {});
            assert!(!audio.held[&(1, right)].overlap);
            audio.key(1, right, None, &|_| {});
        }
    }
}
