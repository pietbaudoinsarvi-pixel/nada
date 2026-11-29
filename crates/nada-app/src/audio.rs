use crate::{
    model::Channel,
    panels::Preferences,
    project_io::{Capture, Document},
};
use eframe::egui::Context;
use nada_core::{
    Engine, Frame, SAMPLE_RATE,
    devices::kala::KalaSnapshot,
    live::{self, Input, Live},
};
use std::{
    collections::BTreeMap,
    ops::Range,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

pub enum AudioCommand {
    Engine(Box<Engine>, bool),
    Play(bool),
    Panic,
    Seek(f64),
    Loop(Option<Range<f64>>),
    Select(Option<String>),
    Key(u8, Option<f64>),
    Midi(u8, Option<f64>),
    Audition(Option<Arc<[Frame]>>),
    Inspect,
    InspectInput(Option<String>),
    Setup(Preferences),
    Capture(Arc<Document>, Option<String>, f64),
    FinishCapture,
    /// Pitch bend in semitones on the selected track: MIDI wheel or a note bent by hand.
    Bend(f64),
    Sustain(bool),
    /// Hear the input live through the output.
    Monitor(bool),
    /// Click on each beat while playing; the number is the beats in a bar, for the accent.
    Metronome(Option<f64>),
    /// Read gain reduction for these named effects on this channel.
    Watch(Option<Channel>, Vec<String>),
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
}

pub enum Event {
    Position(Position),
    Note(String, u8, Option<f64>, f64),
    Devices(live::Devices, Vec<String>),
    InputChannels(Option<String>, Result<u16, String>),
    Info(String),
    Error(String),
    Capturing,
    CaptureProgress(String, f64, f64),
    Captured(Capture),
    CaptureEnded,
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
            if last.elapsed() >= Duration::from_millis(16) {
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

#[derive(Default)]
struct Audio {
    live: Option<Live>,
    tracks: Arc<[String]>,
    returns: Arc<[String]>,
    tempo: f64,
    playing: bool,
    selected: Option<String>,
    held: BTreeMap<(bool, u8), String>,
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
                if reset && let Some(live) = &mut self.live {
                    for ((_, pitch), track) in &self.held {
                        let _ = live.note_off(track, *pitch);
                    }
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
                    let forced_null = std::env::var_os("NADA_OUTPUT").is_some_and(|x| x == "null");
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
                    self.take = None;
                    self.loop_range = None;
                    let live = self.live.as_mut().unwrap();
                    live.stop()?;
                    live.audition(None)?;
                    live.seek(0)?;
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
                self.connect_midi(midi);
                if input_changed && self.monitor {
                    self.restart_monitor(emit);
                }
            }
            AudioCommand::Bend(semitones) => {
                if let (Some(live), Some(track)) = (&mut self.live, &self.selected) {
                    let _ = live.pitch_bend(track, semitones.clamp(-24., 24.));
                }
            }
            AudioCommand::Sustain(down) => {
                if let (Some(live), Some(track)) = (&mut self.live, &self.selected) {
                    let _ = live.sustain(track, down);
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
            AudioCommand::Select(track) => self.selected = track,
            AudioCommand::Key(pitch, value) => self.key(false, pitch, value, emit),
            AudioCommand::Midi(pitch, value) => self.key(true, pitch, value, emit),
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
            AudioCommand::Panic => {
                if let Some(live) = &mut self.live {
                    live.panic()?;
                }
                self.playing = false;
                self.held.clear();
                self.monitor = false;
                self.monitor_input = None;
            }
            AudioCommand::Seek(beat) => {
                if let Some(live) = &mut self.live {
                    live.seek(frame_at(beat, self.tempo))?;
                }
            }
            AudioCommand::Audition(sound) => {
                if let Some(live) = &mut self.live {
                    live.audition(sound)?;
                }
            }
            AudioCommand::Capture(doc, track, beat) => {
                if let Err(error) = self.begin(doc, track, beat) {
                    emit(Event::CaptureEnded);
                    return Err(error);
                }
            }
            AudioCommand::FinishCapture => self.finish(emit)?,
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

    fn key(&mut self, midi: bool, pitch: u8, value: Option<f64>, emit: &impl Fn(Event)) {
        let beat = self.position();
        let Some(live) = &mut self.live else {
            return;
        };
        let key = (midi, pitch);
        if let Some(velocity) = value {
            let Some(track) = &self.selected else {
                return;
            };
            if live.note_on(track, pitch, velocity).is_ok() {
                self.held.insert(key, track.clone());
                emit(Event::Note(track.clone(), pitch, value, beat));
            }
        } else if let Some(track) = self.held.remove(&key) {
            let _ = live.note_off(&track, pitch);
            emit(Event::Note(track, pitch, None, beat));
        }
    }

    fn connect_midi(&mut self, midi: &Sender<AudioCommand>) {
        self.midi.clear();
        let Ok(input) = midir::MidiInput::new("Nada") else {
            return;
        };
        for port in input.ports() {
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
                        let command = match (status & 0xf0, *data, *value) {
                            (0x90, pitch, v) if v != 0 => {
                                AudioCommand::Midi(pitch, Some(f64::from(v) / 127.))
                            }
                            (0x80 | 0x90, pitch, _) => AudioCommand::Midi(pitch, None),
                            (0xB0, 64, v) => AudioCommand::Sustain(v >= 64),
                            (0xE0, lsb, msb) => {
                                let bend = (i32::from(msb) << 7 | i32::from(lsb)) - 8192;
                                AudioCommand::Bend(f64::from(bend) / 8192. * 2.)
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

    fn begin(
        &mut self,
        doc: Arc<Document>,
        track: Option<String>,
        beat: f64,
    ) -> Result<(), String> {
        let interval = count_interval(&doc.project);
        let count = u32::from(self.prefs.count_in && track.is_some())
            * u32::from(doc.project.time_signature[0]);
        let now = Instant::now();
        let click = count_click();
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
        Ok(())
    }

    fn finish(&mut self, emit: &impl Fn(Event)) -> Result<(), String> {
        let Some(mut take) = self.take.take() else {
            return Ok(());
        };
        emit(Event::CaptureEnded);
        if let Some(input) = take.input.take() {
            input.finish(&mut take.capture.frames)?;
            emit(Event::Captured(take.capture));
        }
        if self.monitor {
            self.restart_monitor(emit);
        }
        Ok(())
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
        let result = self.capture_tick(emit);
        if result.is_err() {
            self.take = None;
            emit(Event::CaptureEnded);
        }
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
        }
        result
    }

    fn capture_tick(&mut self, emit: &impl Fn(Event)) -> Result<(), String> {
        let Some(take) = &mut self.take else {
            return Ok(());
        };
        if let Some(input) = &mut take.input {
            input.drain(&mut take.capture.frames)?;
            if let Some(track) = &take.capture.track {
                emit(Event::CaptureProgress(
                    track.clone(),
                    take.capture.beat,
                    take.capture.frames.len() as f64 * self.tempo
                        / (60. * f64::from(input.sample_rate)),
                ));
            }
            if take.capture.frames.len() as u64 >= u64::from(input.sample_rate) * 600 {
                self.finish(emit)?;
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
            let monitor = match (&mut self.live, self.monitor) {
                (Some(live), true) => Some(live.attach_monitor()?),
                _ => None,
            };
            let input = Input::open_monitored(
                self.prefs.input.as_deref(),
                self.prefs.input_channels,
                monitor,
            )?;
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
