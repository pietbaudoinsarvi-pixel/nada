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
    live::{
        self, AUDIBLE_BRIDGE, AUDIBLE_E8, Input, ListenReceipt, Live, ProposalToken,
        VisualTelemetry,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

pub(crate) const NO_MIC: &str =
    "Geen microfoon gevonden · kies een invoerapparaat bij Instellingen.";
pub(crate) const NO_SOUND: &str =
    "Geen geluid opgenomen · controleer je microfoon bij Instellingen.";

pub enum PairAudio {
    Take(Arc<live::PreparedTake>),
    Pcm(Arc<[Frame]>),
}

pub enum AudioCommand {
    Journey(crate::journey_sound::Gesture),
    Engine(Box<Engine>, bool),
    PreviewEngine(Box<Engine>, Arc<ProposalToken>),
    Play(bool),
    Glimpse {
        channel: Channel,
        fx_index: usize,
        device: live::DeviceIdentity,
        token: u64,
        cue: Option<f64>,
    },
    HoldGlimpse(bool),
    CancelGlimpse,
    Panic(u64),
    ListenChange {
        engine: Box<Engine>,
        beat: f64,
        generation: u64,
        receipt: Option<ListenReceipt>,
        current: Arc<ProposalToken>,
        full_mix: Option<Box<Engine>>,
    },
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
    SetListenMode(nada_core::project::ListenMode),
    Audition(Option<Arc<[Frame]>>),
    AuditionBowl(nada_core::devices::sacred::SacredKind, Vec<f64>),
    Bowl(live::BowlEvent),
    AuditionPair(u64, PairAudio),
    CancelPair(u64),
    AuditionLoop(Arc<[Frame]>),
    GroundLoop(Arc<[Frame]>),
    JourneyGround(nada_core::journey::JourneyId),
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
    WatchProbe(u64, Option<(Channel, live::DeviceIdentity)>),
    Visuals(bool),
    WatchFieldLink(Option<(String, String)>),
    /// Capture the last few seconds of master output (Shesha remainder).
    CaptureRemainder(u64),
    /// Drop a stone into a Kala track's pool at x, y (0..1, y down) with a velocity.
    DropStone(String, f32, f32, f32),
    Shutdown,
}

#[derive(Clone, Default, PartialEq)]
pub struct Position {
    pub output_frame: u64,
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

impl Position {
    pub(crate) fn master_audible(&self, project: &nada_core::Project) -> bool {
        !project.master.mute && self.rms.first().is_some_and(|r| r[0].max(r[1]) > 0.0003)
    }

    pub(crate) fn track_rms(&self, name: &str) -> f32 {
        self.track_names
            .iter()
            .position(|n| n == name)
            .and_then(|i| self.rms.get(i + 1))
            .map_or(0., |r| r[0].max(r[1]))
    }
}

pub enum Event {
    JourneyHeard(crate::StepSnapshot, crate::StepGoal),
    JourneyGlass(crate::StepSnapshot),
    Position(Position),
    OriginalHeard(u64),
    GlimpseFinished(u64),
    GlimpseMissing {
        token: u64,
        channel: Channel,
        fx_index: usize,
        device: live::DeviceIdentity,
        heard: Box<nada_core::Project>,
    },
    Visual(Arc<Mutex<Option<VisualTelemetry>>>),
    ProbeArmed(u64, u64, Vec<(String, u64)>),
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
    Remainder(u64, Vec<Frame>),
    RetrySilent(String),
}

pub fn spawn(
    ctx: Context,
    file: Sender<crate::project_io::Command>,
) -> (Sender<AudioCommand>, Receiver<Event>) {
    let (send, recv) = mpsc::channel();
    let (events, replies) = mpsc::channel();
    let midi = send.clone();
    thread::spawn(move || {
        let emit = |event| {
            let _ = events.send(event);
            ctx.request_repaint();
        };
        let mut audio = Audio {
            file: Some(file),
            ..Default::default()
        };
        let mut last = Instant::now();
        let mut last_recovery = Instant::now();
        let mut recovery_error = None;
        loop {
            match recv.recv_timeout(Duration::from_millis(6)) {
                Ok(AudioCommand::Shutdown) => {
                    audio.poll_journey(&emit);
                    break;
                }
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

fn journey_tonic(bead: nada_core::journey::JourneyId) -> Arc<[Frame]> {
    use nada_core::{
        devices::tanpura::{AdharaShadjaEngine, TanpuraParams},
        nada_yoga::parse_tonic_pc,
    };
    let pitch = 48 + parse_tonic_pc(bead.key());
    let mut body = AdharaShadjaEngine::new();
    let profile = bead.ascent().profile();
    let params = TanpuraParams {
        autonomous: false,
        tuning: profile.tanpura,
        jawari: profile.jawari_openness,
        ..Default::default()
    };
    body.note_on(pitch, 0., 0.45);
    let len = nada_core::SAMPLE_RATE as usize * 2;
    (0..len)
        .map(|i| {
            let envelope = ((len - i) as f32 / len as f32).powi(2) * 0.55;
            body.sample(&params).map(|s| s * envelope)
        })
        .collect::<Vec<_>>()
        .into()
}

struct ActiveComparison {
    token: Arc<ProposalToken>,
    full_mix: Option<Box<Engine>>,
    starts_transport: bool,
}

#[derive(Default)]
struct Audio {
    file: Option<Sender<crate::project_io::Command>>,
    journey: crate::journey_sound::PerformanceAudio,
    journey_transition: bool,
    live: Option<Live>,
    tracks: Arc<[String]>,
    returns: Arc<[String]>,
    playing: bool,
    comparison: Option<ActiveComparison>,
    pair_active: Option<u64>,
    glimpse: Option<(usize, u64, bool)>,
    cancel_glimpse_pending: bool,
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
    last_output_clock: u64,
    monitor: bool,
    monitor_input: Option<Input>,
    metronome: Option<Metronome>,
    watch: Option<(Channel, Vec<String>)>,
    scratch: Vec<Frame>,
    visual_on: bool,
    field_link: Option<(String, String)>,
    // Control and UI threads only. One pending notification covers overwritten snapshots.
    visual_mailbox: Arc<Mutex<Option<VisualTelemetry>>>,
    probe_watch: Option<(Channel, live::DeviceIdentity)>,
    probe_request: u64,
    visual_previous: Option<VisualTelemetry>,
    visual_sent: Option<Instant>,
}

impl Audio {
    fn settle_revoked_comparison(&mut self) {
        if let Some(comparison) = &mut self.comparison
            && !comparison.token.is_current()
        {
            if comparison.starts_transport && !comparison.token.started() {
                self.playing = false;
            }
            comparison.starts_transport = false;
            // Until the committed graph arrives, Stilte still needs the full mix.
            if comparison.full_mix.is_none() {
                self.comparison = None;
            }
        }
    }

    fn cancel_glimpse(&mut self) -> Result<Option<u64>, String> {
        let Some((_, token, was_playing)) = self.glimpse else {
            return Ok(None);
        };
        self.cancel_glimpse_pending = true;
        if let Some(live) = &mut self.live {
            live.cancel_glimpse()?;
        }
        self.cancel_glimpse_pending = false;
        self.glimpse = None;
        self.playing = was_playing;
        Ok(Some(token))
    }

    fn command(
        &mut self,
        command: AudioCommand,
        midi: &Sender<AudioCommand>,
        emit: &impl Fn(Event),
    ) -> Result<(), String> {
        self.settle_revoked_comparison();
        match command {
            AudioCommand::Journey(gesture) => {
                if let Some(live) = &mut self.live {
                    let transition = matches!(gesture, crate::journey_sound::Gesture::LCut(_));
                    self.journey.command(live, gesture, emit)?;
                    self.journey_transition |= transition;
                }
            }
            command @ (AudioCommand::Engine(..)
            | AudioCommand::PreviewEngine(..)
            | AudioCommand::ListenChange { .. }) => {
                let (engine, reset, listen, token, full_mix) = match command {
                    AudioCommand::Engine(engine, reset) => (engine, reset, None, None, None),
                    AudioCommand::PreviewEngine(engine, current) => {
                        if !current.is_current() {
                            return Ok(());
                        }
                        (engine, false, None, Some(current), None)
                    }
                    AudioCommand::ListenChange {
                        engine,
                        beat,
                        generation,
                        receipt,
                        current,
                        full_mix,
                    } => {
                        if !current.is_current() {
                            return Ok(());
                        }
                        if generation < self.panic_generation {
                            (full_mix.unwrap_or(engine), false, None, Some(current), None)
                        } else {
                            (
                                engine,
                                false,
                                Some((beat, receipt)),
                                Some(current),
                                full_mix,
                            )
                        }
                    }
                    _ => unreachable!(),
                };
                if self.reopen {
                    self.poll_journey(emit);
                }
                if (reset || self.reopen)
                    && let Some(token) = self.cancel_glimpse()?
                {
                    emit(Event::GlimpseFinished(token));
                }
                if reset {
                    self.release_keys(|_| true, emit);
                }
                let tempo = engine.tempo_bpm();
                let listen = listen.map(|(beat, receipt)| (frame_at(beat, tempo), receipt));
                let tracks = Arc::from(engine.track_names());
                let returns = Arc::from(engine.return_names());
                let opening = self.live.is_none() || self.reopen;
                let mut pending = Some(engine);
                if opening {
                    let position = self.position();
                    // A revocable graph must pass through the same callback swap even
                    // on a fresh output. Start the new device on the saved arrangement.
                    let base = if token.is_none() {
                        pending.take().unwrap()
                    } else if let Some(doc) = &self.organism_project {
                        Box::new(Engine::with_assets(&doc.project, &doc.assets, None)?)
                    } else {
                        Box::new(Engine::prepare(
                            &nada_core::Project::default(),
                            std::path::Path::new("."),
                            None,
                        )?)
                    };
                    let cue = frame_at(position, base.tempo_bpm()).min(base.duration());
                    let output = if forced_null() || self.silent_fallback {
                        Some("null")
                    } else {
                        self.prefs.output.as_deref()
                    };
                    // Let go of the old device first: a card can have one owner.
                    self.live = None;
                    let opened = match Live::open_buffered(*base, output, self.prefs.buffer) {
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
                        live.seek(cue)?;
                        if self.playing {
                            live.play()?;
                        }
                    }
                }
                let live = self.live.as_mut().unwrap();
                if let Some(engine) = pending {
                    if let Some(token) = &token {
                        live.swap_proposal(*engine, listen, token.clone())?;
                    } else {
                        live.swap(*engine)?;
                    }
                }
                self.comparison = listen.zip(token).map(|(_, token)| ActiveComparison {
                    token,
                    full_mix,
                    starts_transport: !self.playing,
                });
                if reset || self.tracks != tracks || self.returns != returns {
                    self.published = Position {
                        output_frame: self.published.output_frame,
                        ..Position::default()
                    };
                }
                self.tracks = tracks;
                self.returns = returns;
                if reset {
                    self.playing = false;
                    self.pair_active = None;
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
                    if std::mem::take(&mut self.journey_transition) {
                        live.reset_project()?;
                    } else {
                        live.panic()?;
                    }
                    live.stop()?;
                    live.audition(None)?;
                    live.contact(None)?;
                    live.seek(0)?;
                }
                if reset {
                    self.field_link = None;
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
                emit(self.arm_probe());
                if let Some(live) = &self.live {
                    live.spectrum_enabled(self.visual_on);
                    live.watch_field_link(
                        self.field_link
                            .as_ref()
                            .map(|(a, b)| (a.as_str(), b.as_str())),
                    );
                }
                self.set_loop()?;
                if listen.is_some() {
                    self.playing = true;
                }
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
            AudioCommand::SetListenMode(mode) => {
                if let Some(live) = &mut self.live {
                    live.set_listen_mode(mode)?;
                }
            }
            AudioCommand::WatchProbe(request, target) => {
                self.probe_request = request;
                self.probe_watch = target;
                emit(self.arm_probe());
                self.visual_previous = None;
            }
            AudioCommand::WatchFieldLink(link) => {
                self.field_link = link;
                if let Some(live) = &self.live {
                    live.watch_field_link(
                        self.field_link
                            .as_ref()
                            .map(|(a, b)| (a.as_str(), b.as_str())),
                    );
                }
            }
            AudioCommand::Visuals(on) => {
                if let Some(live) = &self.live {
                    live.spectrum_enabled(on);
                }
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
            AudioCommand::Glimpse {
                channel,
                fx_index,
                device,
                token,
                cue,
            } => {
                let owner = self.probe_owner(&channel);
                if let Some(live) = &mut self.live {
                    let Some((owner, resolved)) = owner.and_then(|owner| {
                        live.resolve_device(owner, &device)
                            .flatten()
                            .map(|slot| (owner, slot))
                    }) else {
                        emit(Event::GlimpseMissing {
                            token,
                            channel,
                            fx_index,
                            device,
                            heard: Box::new(live.project().clone()),
                        });
                        return Ok(());
                    };
                    let result = (|| {
                        if let Some(beat) = cue {
                            live.seek_beat(beat)?;
                        }
                        live.glimpse(owner, resolved, live::GLIMPSE_FRAMES, false)
                    })();
                    match result {
                        Ok(ticket) => {
                            let was_playing = self.glimpse.map_or(self.playing, |ear| ear.2);
                            self.glimpse = Some((ticket, token, was_playing));
                            self.cancel_glimpse_pending = false;
                            self.playing = true;
                        }
                        Err(error) => {
                            emit(Event::GlimpseFinished(token));
                            return Err(error);
                        }
                    }
                } else {
                    emit(Event::GlimpseFinished(token));
                }
            }
            AudioCommand::HoldGlimpse(hold) => {
                if let Some(live) = &mut self.live {
                    live.hold_glimpse(hold)?;
                }
            }
            AudioCommand::CancelGlimpse => {
                if let Some(token) = self.cancel_glimpse()? {
                    emit(Event::GlimpseFinished(token));
                }
            }
            AudioCommand::Play(play) => {
                if let Some(live) = &mut self.live {
                    if play {
                        live.play()?;
                    } else {
                        live.stop()?;
                    }
                    self.playing = play;
                    if let Some(comparison) = &mut self.comparison {
                        comparison.starts_transport = false;
                    }
                    self.cancel_glimpse_pending = false;
                    if let Some((_, token, _)) = self.glimpse.take() {
                        emit(Event::GlimpseFinished(token));
                    }
                }
                if !play
                    && let Some(comparison) = self.comparison.take()
                    && let Some(full_mix) = comparison.full_mix
                {
                    self.command(
                        AudioCommand::PreviewEngine(full_mix, comparison.token),
                        midi,
                        emit,
                    )?;
                }
            }
            AudioCommand::CancelListen(generation) => {
                self.panic_generation = self.panic_generation.max(generation);
            }
            AudioCommand::Panic(generation) => {
                let full_mix = self.comparison.take().and_then(|c| c.full_mix);
                self.journey.cancel();
                self.glimpse = None;
                self.pair_active = None;
                self.cancel_glimpse_pending = false;
                self.panic_generation = self.panic_generation.max(generation);
                if let Some(live) = &mut self.live {
                    live.panic()?;
                    if let Some(engine) = full_mix {
                        let engine = match &self.organism_project {
                            Some(saved) if live.project() != &saved.project => {
                                // An After comparison can have a different arrangement.
                                Engine::with_assets(&saved.project, &saved.assets, None)?
                            }
                            _ => *engine,
                        };
                        self.tracks = Arc::from(engine.track_names());
                        self.returns = Arc::from(engine.return_names());
                        live.swap(engine)?;
                    }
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
                    live.seek_beat(beat)?;
                }
            }
            AudioCommand::CancelPair(tag) => {
                if self.pair_active == Some(tag) {
                    self.pair_active = None;
                }
                if let Some(live) = &self.live {
                    live.cancel_pair(tag);
                }
            }
            AudioCommand::Bowl(event) => {
                if let Some(live) = &mut self.live {
                    live.play_bowl(event)?;
                }
            }
            cmd @ (AudioCommand::Audition(_)
            | AudioCommand::AuditionBowl(..)
            | AudioCommand::AuditionPair(..)
            | AudioCommand::GroundLoop(_)
            | AudioCommand::JourneyGround(_)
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
                        AudioCommand::AuditionBowl(kind, values) => {
                            live.audition_bowl(kind, &values)?
                        }
                        AudioCommand::AuditionPair(tag, sound) => {
                            let result = match sound {
                                PairAudio::Take(take) => live.audition_pair(tag, take),
                                PairAudio::Pcm(pcm) => live.audition_pcm_pair(tag, pcm),
                            };
                            if let Err(e) = result {
                                self.pair_active = None;
                                emit(Event::GlimpseFinished(tag));
                                return Err(e);
                            }
                            self.pair_active = Some(tag);
                        }
                        AudioCommand::Audition(sound) => {
                            if sound.is_none() {
                                self.pair_active = None;
                            }
                            live.audition(sound)?;
                        }
                        AudioCommand::AuditionLoop(sound) => live.audition_loop(sound)?,
                        AudioCommand::JourneyGround(bead) => {
                            live.audition(Some(journey_tonic(bead)))?
                        }
                        AudioCommand::GroundLoop(sound) => live.audition_prepared_loop(sound)?,
                        AudioCommand::AuditionContact(sound) => live.contact(Some(sound))?,
                        _ => unreachable!(),
                    }
                } else if let AudioCommand::AuditionPair(tag, _) = cmd {
                    emit(Event::GlimpseFinished(tag));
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
            AudioCommand::CaptureRemainder(tag) => {
                let frames = self
                    .live
                    .as_ref()
                    .map(|live| live.capture_remainder(4.))
                    .unwrap_or_default();
                emit(Event::Remainder(tag, frames));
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

    fn probe_owner(&self, ch: &Channel) -> Option<live::ProbeOwner> {
        use live::ProbeOwner;
        match ch {
            Channel::Track(name) => self
                .tracks
                .iter()
                .position(|n| n == name)
                .map(ProbeOwner::Track),
            Channel::Return(name) => self
                .returns
                .iter()
                .position(|n| n == name)
                .map(ProbeOwner::Return),
            Channel::Master => Some(ProbeOwner::Master),
        }
    }

    fn arm_probe(&self) -> Event {
        let Some(live) = &self.live else {
            return Event::ProbeArmed(self.probe_request, 0, Vec::new());
        };
        let target = self.probe_watch.as_ref().and_then(|(ch, device)| {
            let owner = self.probe_owner(ch)?;
            Some((ch, owner, live.resolve_device(owner, device)?))
        });
        let tag = live.watch_probe(
            target.map(|(_, owner, _)| owner),
            target.and_then(|(_, _, slot)| slot),
        );
        let bridges = target.map_or_else(Vec::new, |(ch, owner, _)| {
            ch.fx(live.project())
                .iter()
                .enumerate()
                .filter(|(_, device)| device.kind == "bridge")
                .filter_map(|(slot, device)| {
                    Some((
                        device.name.clone()?,
                        live::probe_tag((tag >> 32) as u32, owner, Some(slot)),
                    ))
                })
                .collect()
        });
        Event::ProbeArmed(self.probe_request, tag, bridges)
    }

    fn position(&self) -> f64 {
        self.live.as_ref().map_or(0., Live::position_beats)
    }

    fn set_loop(&mut self) -> Result<(), String> {
        if let Some(live) = &mut self.live {
            let tempo = live.project().tempo_bpm;
            let range = self
                .loop_range
                .as_ref()
                .map(|r| frame_at(r.start, tempo)..frame_at(r.end, tempo));
            live.loop_range(range)?;
        }
        Ok(())
    }

    fn key(&mut self, source: u16, key: u8, value: Option<f64>, emit: &impl Fn(Event)) {
        let beat = self.position();
        let Some(live) = &mut self.live else { return };
        if self
            .journey
            .physical(live, self.selected.as_deref(), source, key, value, emit)
        {
            return;
        }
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
                        pitch.static_shruti_cents(&doc.project, part.effective_shruti_follow());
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
        let interrupted = take
            .input
            .take()
            .is_some_and(|input| input.finish(&mut take.capture.frames).is_err());
        Self::publish_capture(take.capture, interrupted, emit);
        if self.monitor {
            self.restart_monitor(emit);
        }
    }

    fn publish_capture(capture: Capture, interrupted: bool, emit: &impl Fn(Event)) {
        if capture.frames.is_empty() {
            emit(Event::CaptureFailed(NO_SOUND.into()));
            return;
        }
        emit(Event::CaptureEnded);
        emit(Event::Captured(capture));
        if interrupted {
            emit(Event::Info(
                "Je opname is onderbroken. Het opgenomen deel wordt bewaard.".into(),
            ));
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
        if !self.playing || self.glimpse.is_some() {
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

    fn poll_journey(&mut self, emit: &impl Fn(Event)) {
        if let (Some(live), Some(file)) = (&mut self.live, &self.file) {
            self.journey.poll(live, file, emit);
        }
    }

    fn tick(&mut self, emit: &impl Fn(Event)) -> Result<(), String> {
        self.settle_revoked_comparison();
        self.poll_journey(emit);
        if let Some(tag) = self.live.as_ref().and_then(Live::take_finished_pair) {
            if self.pair_active == Some(tag) {
                self.pair_active = None;
            }
            emit(Event::GlimpseFinished(tag));
        }
        if let Some(tag) = self.live.as_ref().and_then(Live::take_rendered_listen) {
            emit(Event::OriginalHeard(tag));
        }
        if let Some((ticket, token, was_playing)) = self.glimpse
            && self
                .live
                .as_ref()
                .is_some_and(|live| live.glimpse_finished(ticket))
        {
            self.glimpse = None;
            self.cancel_glimpse_pending = false;
            self.playing = was_playing;
            emit(Event::GlimpseFinished(token));
        }
        if self.cancel_glimpse_pending
            && let Ok(Some(token)) = self.cancel_glimpse()
        {
            emit(Event::GlimpseFinished(token));
        }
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
            if self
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
                        && ((self.visual_on && (active(&visual) || active(old)))
                            || visual.audition_energy != old.audition_energy
                            || visual.bowl_preview != old.bowl_preview
                            || visual.links != old.links
                            || visual.link_count != old.link_count
                            || visual.probe != old.probe
                            || visual.current_tide != old.current_tide
                            || visual.watch_generation != old.watch_generation
                            || visual.light_depth != old.light_depth
                            || visual.flags != old.flags)
                }) {
                    self.visual_previous = Some(visual);
                    self.visual_sent = Some(Instant::now());
                    let notify = self
                        .visual_mailbox
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .replace(visual)
                        .is_none();
                    if notify {
                        emit(Event::Visual(self.visual_mailbox.clone()));
                    }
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
            let elapsed = visual.frame.saturating_sub(self.last_output_clock);
            self.last_output_clock = visual.frame;
            let mut next = Position {
                output_frame: self.published.output_frame.saturating_add(
                    if self.playing || self.pair_active.is_some() {
                        elapsed
                    } else {
                        0
                    },
                ),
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
        let tempo = self.live.as_ref().map_or(0., Live::sounding_tempo_bpm);
        if let Some(input) = &mut take.input {
            if input.drain(&mut take.capture.frames).is_err() {
                self.finish(emit);
                return Ok(());
            }
            if let Some(track) = &take.capture.track {
                emit(Event::CaptureProgress(
                    track.clone(),
                    take.capture.beat,
                    take.capture.frames.len() as f64 * tempo / (60. * f64::from(input.sample_rate)),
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
                take.capture.beat = (start - self.prefs.latency_ms * tempo / 60_000.).max(0.);
                if let Some(live) = &mut self.live {
                    live.seek_beat(start)?;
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
    fn a_full_callback_queue_retains_the_glimpse_ticket_until_cancellation_is_accepted() {
        let project =
            nada_core::Project::parse("[[master.fx]]\nname='echo'\nkind='memory'").unwrap();
        let engine = Engine::prepare(&project, std::path::Path::new("."), None).unwrap();
        let (mut live, mut output) = Live::null(engine);
        let owner = live::ProbeOwner::Master;
        live.watch_probe(Some(owner), Some(0));
        let ticket = live.glimpse(owner, 0, live::GLIMPSE_FRAMES, true).unwrap();
        output.render(&mut [[0.; 2]; 256]);
        assert!(live.visual_telemetry().probe.ear_phase > 0.);
        while live.hold_glimpse(true).is_ok() {}

        let mut audio = Audio {
            live: Some(live),

            playing: true,
            glimpse: Some((ticket, 42, false)),
            ..Default::default()
        };
        let (commands, _) = mpsc::channel();
        assert!(
            audio
                .command(AudioCommand::CancelGlimpse, &commands, &|_| {})
                .is_err()
        );
        assert_eq!(audio.glimpse, Some((ticket, 42, false)));
        assert!(audio.playing);
        output.render(&mut [[0.; 2]; 256]);
        audio.tick(&|_| {}).unwrap();
        assert!(audio.glimpse.is_none());
        assert!(!audio.playing);
        output.render(&mut [[0.; 2]; 256]);
        let live = audio.live.as_ref().unwrap();
        assert!(live.glimpse_finished(ticket));
        assert_eq!(live.visual_telemetry().probe.ear_phase, 0.);
    }

    #[test]
    fn ear_selects_the_named_insert_on_a_reordered_proof_and_previews_a_missing_one() {
        let project = nada_core::Project::parse("[[master.fx]]\nname='heavy'\nkind='gravity'\n[[master.fx]]\nname='echo'\nkind='memory'").unwrap();
        let engine = Engine::prepare(&project, std::path::Path::new("."), None).unwrap();
        let (live, mut output) = Live::null(engine);
        let owner = live::ProbeOwner::Master;
        live.watch_probe(Some(owner), Some(1));
        let mut audio = Audio {
            live: Some(live),

            ..Default::default()
        };
        let (commands, _) = mpsc::channel();
        audio
            .command(
                AudioCommand::Glimpse {
                    channel: Channel::Master,
                    fx_index: 0,
                    device: live::DeviceIdentity::Effect {
                        name: "echo".into(),
                        kind: "memory".into(),
                    },
                    token: 1,
                    cue: Some(0.0),
                },
                &commands,
                &|_| {},
            )
            .unwrap();
        output.render(&mut [[0.0; 2]; 2048]);
        let probe = audio.live.as_ref().unwrap().visual_telemetry().probe;
        assert!(probe.ear_phase > 0.0);
        assert_eq!(probe.family, live::ProbeFamily::Memory as u8);
        audio
            .command(AudioCommand::CancelGlimpse, &commands, &|_| {})
            .unwrap();
        output.render(&mut [[0.; 2]; 256]);

        let mut ui = crate::test_ui::TestUi::new();
        drop(ui.open_empty_project());
        Arc::get_mut(ui.studio.doc.as_mut().unwrap())
            .unwrap()
            .project
            .master
            .fx
            .push(nada_core::project::Device {
                name: Some("heavy".into()),
                kind: "memory".into(),
                ..Default::default()
            });
        ui.studio
            .start_ear_glimpse(Channel::Master, 0, "Herinnering");
        let (events, rx) = mpsc::channel();
        audio
            .command(ui.audio.try_recv().unwrap(), &commands, &|e| {
                events.send(e).unwrap()
            })
            .unwrap();
        assert!(!audio.playing);
        let Event::GlimpseMissing {
            token,
            channel,
            fx_index,
            device,
            heard,
        } = rx.try_recv().unwrap()
        else {
            panic!("missing-effect fallback")
        };
        ui.studio
            .ear_missing(token, channel, fx_index, device, heard);
        let crate::Command::PrepareEar {
            reference: Some(reference),
            candidate: crate::project_io::EarCandidate::Project(candidate),
            ..
        } = ui.commands.try_recv().unwrap()
        else {
            panic!("no temporary comparison")
        };
        assert_eq!(*reference, project);
        assert_eq!(candidate.master.fx.len(), 3);
        assert_eq!(&candidate.master.fx[1..], project.master.fx.as_slice());
        assert_eq!(candidate.master.fx[0].kind, "memory");
        assert_ne!(candidate.master.fx[0].name, project.master.fx[0].name);
        assert!(!ui.studio.running);
    }

    #[test]
    fn inserted_ear_completion_reaches_the_studio_from_the_audio_clock() {
        let project = nada_core::Project::parse("[[master.fx]]\nname='tone'\nkind='eq'").unwrap();
        let engine = Engine::prepare(&project, std::path::Path::new("."), None).unwrap();
        let (live, mut output) = Live::null(engine);
        let mut audio = Audio {
            live: Some(live),

            ..Default::default()
        };
        let (commands, _) = mpsc::channel();
        audio
            .command(
                AudioCommand::Glimpse {
                    channel: Channel::Master,
                    fx_index: 0,
                    device: live::DeviceIdentity::Effect {
                        name: "tone".into(),
                        kind: "eq".into(),
                    },
                    token: 42,
                    cue: Some(4.0),
                },
                &commands,
                &|_| {},
            )
            .unwrap();
        assert!(audio.playing);
        let done = std::cell::Cell::new(false);
        let emit = |event| {
            if matches!(event, Event::GlimpseFinished(42)) {
                done.set(true)
            }
        };
        let mut frames = vec![[0.0; 2]; live::GLIMPSE_FRAMES as usize - 1];
        output.render(&mut frames);
        audio.tick(&emit).unwrap();
        assert!(!done.get());
        output.render(&mut frames[..1]);
        audio.tick(&emit).unwrap();
        assert!(done.get());
        assert!(!audio.playing);
        assert_eq!(audio.position(), 4.);
    }

    #[test]
    fn a_listen_command_already_in_flight_cannot_restart_after_panic() {
        let engine = |project: &nada_core::Project| {
            Engine::prepare(project, std::path::Path::new("."), None).unwrap()
        };
        let original = nada_core::Project::parse(
            r#"
order = ["lead"]
[tracks.lead.instrument]
kind = "synth"
[[tracks.lead.clips]]
kind = "notes"
start_beats = 0
length_beats = 2
notes = "0 D4 1 0.7"
"#,
        )
        .unwrap();
        let (live, mut output) = Live::null(engine(&nada_core::Project::default()));
        let mut audio = Audio {
            live: Some(live),

            ..Audio::default()
        };
        let listen = |generation| AudioCommand::ListenChange {
            engine: Box::new(engine(&original)),
            beat: 0.,
            generation,
            receipt: Some(ListenReceipt::Rendered(12)),
            current: Arc::new(ProposalToken::default()),
            full_mix: None,
        };
        let (commands, _) = mpsc::channel();
        for command in [AudioCommand::Panic(1), listen(0)] {
            audio.command(command, &commands, &|_| {}).unwrap();
        }
        assert!(!audio.playing);
        audio.command(listen(1), &commands, &|_| {}).unwrap();
        assert!(audio.playing);
        let (send, events) = mpsc::channel();
        let emit = |event| send.send(event).unwrap();
        audio.tick(&emit).unwrap();
        assert!(
            !events
                .try_iter()
                .any(|e| matches!(e, Event::OriginalHeard(_)))
        );
        let mut frames = [[0.; 2]; 256];
        output.render(&mut frames);
        assert!(frames.iter().flatten().any(|sample| sample.abs() > 0.01));
        audio
            .command(
                AudioCommand::ListenChange {
                    engine: Box::new(engine(&nada_core::Project::default())),
                    beat: 0.,
                    generation: 1,
                    receipt: None,
                    current: Arc::new(ProposalToken::default()),
                    full_mix: None,
                },
                &commands,
                &emit,
            )
            .unwrap();
        output.render(&mut frames);
        audio.tick(&emit).unwrap();
        assert!(
            events
                .try_iter()
                .any(|e| matches!(e, Event::OriginalHeard(12)))
        );
    }

    #[test]
    fn revoking_a_queued_ab_comparison_keeps_the_beat_before_the_file_restore() {
        let prepare = |project: &nada_core::Project| {
            Engine::prepare(project, std::path::Path::new("."), None).unwrap()
        };
        for after in [true, false] {
            let mut ui = crate::test_ui::TestUi::new();
            let base = ui.open_empty_project();
            let mut proposed = base.project.clone();
            proposed.tempo_bpm += 8.;
            ui.studio
                .stage_master_change(&base, proposed.clone(), 4.)
                .unwrap();
            ui.commands.try_iter().for_each(drop);
            ui.studio.hear_change(after);
            let crate::Command::ListenChange(_, beat, generation, receipt, current) =
                ui.commands.try_iter().last().unwrap()
            else {
                panic!("expected A/B listen");
            };
            let (mut live, mut output) = Live::null(prepare(&base.project));
            live.seek(1000).unwrap();
            let mut block = [[0.; 2]; 256];
            output.render(&mut block);
            let mut audio = Audio {
                live: Some(live),

                ..Default::default()
            };
            let (commands, _) = mpsc::channel();
            audio
                .command(
                    AudioCommand::ListenChange {
                        engine: Box::new(prepare(if after { &proposed } else { &base.project })),
                        beat,
                        generation,
                        receipt,
                        current,
                        full_mix: None,
                    },
                    &commands,
                    &|_| {},
                )
                .unwrap();
            // Discard wins before the callback and before the worker restores the project.
            ui.studio.discard_change();
            assert!(!ui.studio.running);
            audio.tick(&|_| {}).unwrap();
            assert!(!audio.playing);
            output.render(&mut block);
            let live = audio.live.as_ref().unwrap();
            assert_eq!(live.position(), 1000);
            assert_eq!(
                audio.position(),
                1000. * base.project.tempo_bpm / (60. * f64::from(SAMPLE_RATE))
            );
            assert_eq!(live.take_rendered_listen(), None);
        }
    }

    #[test]
    fn space_after_a_sounding_voice_comparison_resumes_the_backing_track() {
        voice_comparison_resumes_full_mix(false, false);
    }

    #[test]
    fn panic_during_voice_comparison_restores_the_full_mix_and_active_generation() {
        voice_comparison_resumes_full_mix(true, false);
        voice_comparison_resumes_full_mix(true, true);
    }

    fn voice_comparison_resumes_full_mix(panic: bool, staged: bool) {
        let project = nada_core::Project::parse(
            "order=['stem','bas']\n[tracks.stem]\npan=-1\n[tracks.stem.instrument]\nkind='synth'\n[[tracks.stem.clips]]\nkind='notes'\nstart_beats=0\nlength_beats=8\nnotes='0 C4 8 0.8'\n[tracks.bas]\npan=1\n[tracks.bas.instrument]\nkind='synth'\n[[tracks.bas.clips]]\nkind='notes'\nstart_beats=0\nlength_beats=8\nnotes='0 G2 8 0.8'",
        ).unwrap();
        let prepare =
            |project, track| Engine::prepare(project, std::path::Path::new("."), track).unwrap();
        let (live, mut output) = Live::null(prepare(&project, None));
        let mut audio = Audio {
            live: Some(live),
            ..Default::default()
        };
        let mut ui = crate::test_ui::TestUi::new();
        let blank = ui.open_empty_project();
        let base = Arc::new(blank.with_committed(project.to_text().unwrap(), project.clone()));
        ui.studio.doc = Some(base.clone());
        let mut candidate = project.clone();
        candidate.master.gain_db = 1.;
        if staged {
            audio.organism_project = Some(base.clone());
            candidate.tracks.get_mut("bas").unwrap().mute = true;
        }
        ui.studio
            .stage_master_change(&base, candidate.clone(), 0.)
            .unwrap();
        let crate::Command::ListenChange(_, beat, generation, _, current) =
            ui.commands.try_iter().last().unwrap()
        else {
            panic!("expected listen");
        };
        let (commands, _) = mpsc::channel();
        audio
            .command(
                AudioCommand::ListenChange {
                    engine: Box::new(prepare(&candidate, Some("stem"))),
                    beat,
                    generation,
                    receipt: Some(ListenReceipt::Rendered(9)),
                    current,
                    full_mix: Some(Box::new(prepare(&candidate, None))),
                },
                &commands,
                &|_| {},
            )
            .unwrap();
        let mut block = [[0.; 2]; 4096];
        output.render(&mut block);
        let peak = |block: &[[f32; 2]], channel: usize| {
            block.iter().map(|f| f[channel].abs()).fold(0., f32::max)
        };
        assert!(peak(&block[512..], 0) > 0.01);
        assert!(peak(&block[512..], 1) < 0.001);
        if panic {
            ui.studio.panic_silence();
            audio.settle_revoked_comparison();
            for command in ui.audio.try_iter() {
                audio.command(command, &commands, &|_| {}).unwrap();
            }
            output.render(&mut block);
            assert!(!audio.playing);
            assert!(peak(&block[512..], 0) < 0.001);
            assert!(peak(&block[512..], 1) < 0.001);
            assert!(
                ui.commands
                    .try_iter()
                    .any(|cmd| matches!(cmd, crate::Command::Restore))
            );
            let live = audio.live.as_mut().unwrap();
            live.seek_beat(2.).unwrap();
            live.note_on("bas", 55, 0.8).unwrap();
            output.render(&mut block);
            assert_eq!(live.position_beats(), 2.);
            assert!(peak(&block[512..], 1) > 0.01);
            live.note_off("bas", 55).unwrap();
        } else {
            ui.studio.play(false);
            for command in ui.audio.try_iter() {
                audio.command(command, &commands, &|_| {}).unwrap();
            }
            output.render(&mut block);
        }
        ui.studio.play(true);
        assert!(ui.studio.running);
        for command in ui.audio.try_iter() {
            audio.command(command, &commands, &|_| {}).unwrap();
        }
        output.render(&mut block);
        assert!(peak(&block[512..], 0) > 0.01);
        assert!(peak(&block[512..], 1) > 0.01);
    }

    #[test]
    fn reopening_the_device_checks_the_proposal_again_before_it_can_sound() {
        for preview in [false, true] {
            let mut ui = crate::test_ui::TestUi::new();
            let base = ui.open_empty_project();
            let prepare = |p| Engine::prepare(p, std::path::Path::new("."), None).unwrap();
            let (live, _out) = Live::null(prepare(&base.project));
            let mut audio = Audio {
                live: Some(live),
                reopen: true,
                organism_project: Some(base.clone()),
                glimpse: Some((1, 23, false)),
                ..Default::default()
            };
            audio.prefs.output = Some("null".into());
            let token = Arc::new(ProposalToken::default());
            let mut proposal = base.project.clone();
            proposal.tempo_bpm += 36.;
            let engine = Box::new(prepare(&proposal));
            let command = if preview {
                AudioCommand::PreviewEngine(engine, token.clone())
            } else {
                AudioCommand::ListenChange {
                    engine,
                    beat: 4.,
                    generation: 0,
                    receipt: Some(ListenReceipt::Rendered(7)),
                    current: token.clone(),
                    full_mix: None,
                }
            };
            let (commands, _) = mpsc::channel();
            audio
                .command(command, &commands, &|event| {
                    if matches!(event, Event::GlimpseFinished(23)) {
                        token.revoke();
                    }
                })
                .unwrap();
            let live = audio.live.as_ref().unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            while live.visual_telemetry().frame < live::VISUAL_HOP as u64 * 2 {
                assert!(Instant::now() < deadline);
                thread::sleep(Duration::from_millis(2));
            }
            assert!(!token.is_current() && !token.started());
            assert_eq!(live.sounding_tempo_bpm(), base.project.tempo_bpm);
            assert_eq!(audio.position(), 0.);
            assert_eq!(live.take_rendered_listen(), None);
            audio.tick(&|_| {}).unwrap();
            assert!(!audio.playing);
        }
    }

    #[test]
    fn paused_transport_installs_the_current_proposal_without_seeking_or_starting() {
        let prepare = |bpm| {
            Box::new(
                Engine::prepare(
                    &nada_core::Project {
                        tempo_bpm: bpm,
                        ..Default::default()
                    },
                    std::path::Path::new("."),
                    None,
                )
                .unwrap(),
            )
        };
        let (live, mut output) = Live::null(*prepare(120.));
        let mut audio = Audio {
            live: Some(live),

            ..Audio::default()
        };
        let (commands, _) = mpsc::channel();
        let emit = |_| {};
        let revoked = Arc::new(ProposalToken::default());
        revoked.revoke();
        audio
            .command(
                AudioCommand::PreviewEngine(prepare(126.), revoked.clone()),
                &commands,
                &emit,
            )
            .unwrap();
        assert_eq!(audio.live.as_ref().unwrap().sounding_tempo_bpm(), 120.);
        let mut ui = crate::test_ui::TestUi::new();
        let base = ui.open_empty_project();
        let mut proposed = base.project.clone();
        proposed.tempo_bpm += 8.;
        ui.studio.stage_master_change(&base, proposed, 4.).unwrap();
        ui.studio.cue = 1.25;
        for after in [true, false] {
            ui.studio.hear_change(after);
            let request = ui.commands.try_iter().last().unwrap();
            let crate::Command::ListenChange(draft, beat, generation, receipt, current) = request
            else {
                panic!("expected A/B listen");
            };
            assert_eq!(draft.is_some(), after);
            ui.studio.play(false);
            for command in ui.audio.try_iter() {
                audio.command(command, &commands, &emit).unwrap();
            }
            // The file worker finished after Space. A voice comparison can contain
            // just one track; the next Play must hear the full selected side.
            let expected = if after { 116. } else { 120. };
            audio
                .command(
                    AudioCommand::ListenChange {
                        engine: prepare(90.),
                        beat,
                        generation,
                        receipt,
                        current,
                        full_mix: Some(prepare(expected)),
                    },
                    &commands,
                    &emit,
                )
                .unwrap();
            output.render(&mut [[0.; 2]; 512]);
            assert!(!audio.playing);
            assert_eq!(audio.live.as_ref().unwrap().sounding_tempo_bpm(), expected);
            assert!((audio.position() - 1.25).abs() < 0.001);
            assert_eq!(audio.live.as_ref().unwrap().take_rendered_listen(), None);
        }

        audio
            .command(
                AudioCommand::ListenChange {
                    engine: prepare(128.),
                    beat: 4.,
                    generation: ui.studio.panic_generation,
                    receipt: None,
                    current: revoked,
                    full_mix: None,
                },
                &commands,
                &emit,
            )
            .unwrap();
        assert_eq!(audio.live.as_ref().unwrap().sounding_tempo_bpm(), 120.);
        assert!(!audio.playing);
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
    fn interrupted_voice_capture_delivers_every_buffered_frame_or_reports_an_empty_take() {
        for frames in [vec![[0.25; 2], [0.5; 2]], vec![]] {
            let capture = Capture {
                base: None,
                track: None,
                beat: 0.,
                rate: 44_100,
                channels: 1,
                frames: frames.clone(),
            };
            let (send, events) = mpsc::channel();
            Audio::publish_capture(capture, true, &|event| send.send(event).unwrap());
            let events: Vec<_> = events.try_iter().collect();
            if frames.is_empty() {
                assert!(
                    matches!(events.as_slice(), [Event::CaptureFailed(message)] if message == NO_SOUND)
                );
            } else {
                assert!(
                    matches!(events.as_slice(), [Event::CaptureEnded, Event::Captured(take), Event::Info(message)]
                    if take.frames == frames && take.rate == 44_100 && take.channels == 1 && message.contains("onderbroken"))
                );
            }
        }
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

#[cfg(test)]
mod probe_tests {
    use super::*;
    use live::{DeviceIdentity, ProbeOwner, probe_tag};

    #[test]
    fn probe_follows_named_insert_and_bridge_addresses_in_the_heard_draft() {
        let base = nada_core::Project::parse(
            "[[master.fx]]\nname='echo'\nkind='memory'\n[[master.fx]]\nname='body'\nkind='bridge'\n[[master.fx]]\nname='other'\nkind='memory'",
        ).unwrap();
        let prepare =
            |p: &nada_core::Project| Engine::prepare(p, std::path::Path::new("."), None).unwrap();
        let (live, mut callback) = Live::null(prepare(&base));
        let identity = DeviceIdentity::Effect {
            name: "echo".into(),
            kind: "memory".into(),
        };
        let mut audio = Audio {
            live: Some(live),
            probe_watch: Some((Channel::Master, identity)),
            probe_request: 17,
            ..Default::default()
        };
        assert!(
            matches!(audio.arm_probe(),Event::ProbeArmed(17,tag,_) if tag == probe_tag(1,ProbeOwner::Master,Some(0)))
        );
        let mut draft = base.clone();
        draft.master.fx.rotate_left(1);
        audio.live.as_mut().unwrap().swap(prepare(&draft)).unwrap();
        let Event::ProbeArmed(17, tag, bridges) = audio.arm_probe() else {
            panic!("no watch acknowledgment")
        };
        assert_eq!(tag, probe_tag(2, ProbeOwner::Master, Some(2)));
        assert_eq!(
            bridges,
            vec![("body".into(), probe_tag(2, ProbeOwner::Master, Some(0)))]
        );
        callback.render(&mut [[0.0; 2]; 256]);
        assert_eq!(
            audio.live.as_ref().unwrap().visual_telemetry().probe.tag,
            tag
        );
        draft.master.fx.pop();
        audio.live.as_mut().unwrap().swap(prepare(&draft)).unwrap();
        assert!(matches!(audio.arm_probe(), Event::ProbeArmed(17, 0, _)));
        callback.render(&mut [[0.0; 2]; 256]);
        assert_eq!(audio.live.as_ref().unwrap().visual_telemetry().probe.tag, 0);
    }
}
