use crate::{
    panels::Preferences,
    project_io::{Capture, Document},
};
use eframe::egui::Context;
use nada_core::{
    Engine, Frame, SAMPLE_RATE,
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
                self.silent_fallback = false;
                self.prefs = prefs;
                self.connect_midi(midi);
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
                    if let [status, pitch, velocity] = bytes {
                        let value = match (status & 0xf0, *velocity) {
                            (0x90, v) if v != 0 => Some(f64::from(v) / 127.),
                            (0x80 | 0x90, _) => None,
                            _ => return,
                        };
                        let _ = midi.send(AudioCommand::Midi(*pitch, value));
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
        Ok(())
    }

    fn tick(&mut self, emit: &impl Fn(Event)) -> Result<(), String> {
        let result = self.capture_tick(emit);
        if result.is_err() {
            self.take = None;
            emit(Event::CaptureEnded);
        }
        if let Some(live) = &self.live {
            let mut next = Position {
                beat: self.position(),
                master: live.take_peak(None).unwrap_or_default(),
                track_names: self.tracks.clone(),
                return_names: self.returns.clone(),
                tracks: self
                    .tracks
                    .iter()
                    .map(|t| live.take_peak(Some(t)).unwrap_or_default())
                    .collect(),
                returns: self
                    .returns
                    .iter()
                    .map(|t| live.take_return_peak(t).unwrap_or_default())
                    .collect(),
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
            let input = Input::open(self.prefs.input.as_deref(), self.prefs.input_channels)?;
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
    (0..1800)
        .map(|i| {
            let t = f64::from(i) / f64::from(SAMPLE_RATE);
            [(0.30 * (std::f64::consts::TAU * 1150. * t).sin() * (-150. * t).exp()) as f32; 2]
        })
        .collect::<Vec<_>>()
        .into()
}
