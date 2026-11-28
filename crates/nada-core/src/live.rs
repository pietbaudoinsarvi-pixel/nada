//! Control calls enqueue bounded commands. Only prepared DSP and atomics cross the callback.
mod device;
use crate::{
    Engine, Frame, SAMPLE_RATE,
    dsp::{Declick, TRANSITION},
    engine::{Edit, EditLayout},
};
pub use device::{DeviceInfo, Devices, OutputStatus, devices};
use rtrb::{Consumer, Producer, RingBuffer};
use std::{
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};

const BLOCK: usize = 128;
const COMMANDS: usize = 256;
const MAX_FRAME: u64 = (1 << 53) - 1;
type Meters = Arc<Vec<[AtomicU32; 2]>>;

struct Deck {
    edit: Option<Edit>,
    engine: Engine,
    meters: Meters,
}
impl Deck {
    fn new(engine: Engine) -> Box<Self> {
        let meters = Arc::new(
            (0..=engine.track_names().len())
                .map(|_| Default::default())
                .collect(),
        );
        Box::new(Self {
            engine,
            meters,
            edit: None,
        })
    }
    fn publish(&mut self, audible_master: Frame) {
        let (tracks, _) = self.engine.meter_peaks();
        for (pair, peak) in self
            .meters
            .iter()
            .zip(tracks.iter().chain([&audible_master]))
        {
            for (cell, v) in pair.iter().zip(peak) {
                cell.fetch_max(v.to_bits(), Relaxed);
            }
        }
        self.engine.clear_peaks();
    }
}
enum Command {
    Running(bool),
    Seek(u64),
    Loop(Option<Range<u64>>),
    Note(usize, u8, Option<f64>),
    Swap(Box<Deck>),
}
struct Player {
    current: Box<Deck>,
    cut: Declick,
    commands: Consumer<Command>,
    retired: Producer<Box<Deck>>,
    position: Arc<AtomicU64>,
    running: bool,
    range: Option<Range<u64>>,
}
impl Player {
    fn commands(&mut self) {
        for _ in 0..self.commands.slots() {
            if self.retired.is_full() && matches!(self.commands.peek(), Ok(Command::Swap(_))) {
                break;
            }
            match self.commands.pop().expect("peeked command") {
                Command::Running(on) => {
                    if !on && self.running {
                        self.current.engine.silence_sequence();
                    }
                    if on && !self.running {
                        let pos = self.current.engine.position();
                        self.current.engine.seek(pos, true, TRANSITION);
                    }
                    self.running = on;
                }
                Command::Seek(pos) => self.current.engine.seek(pos, self.running, TRANSITION),
                Command::Loop(range) => self.range = range,
                Command::Note(i, p, v) => self.current.engine.note(i, p, v),
                Command::Swap(mut next) => {
                    let previous = &mut self.current.engine;
                    let ratio = previous.tempo_bpm() / next.engine.tempo_bpm();
                    let remap = |frame: u64| ((frame as f64 * ratio).round() as u64).min(MAX_FRAME);
                    let target = remap(previous.position());
                    if let Some(range) = &mut self.range {
                        range.start = remap(range.start).min(MAX_FRAME - 1);
                        range.end = remap(range.end).max(range.start + 1);
                    }
                    let edit = next.edit.as_ref().expect("prepared edit");
                    next.engine.apply_edit(previous, edit, target, self.running);
                    next.engine.clear_peaks();
                    if edit.discontinuity {
                        self.cut.start(TRANSITION);
                    }
                    let old = std::mem::replace(&mut self.current, next);
                    self.retired.push(old).expect("free retirement slot");
                }
            }
        }
    }

    fn render(&mut self, mut frames: &mut [Frame]) {
        while !frames.is_empty() {
            self.commands();
            let mut n = frames.len().min(BLOCK);
            let engine = &mut self.current.engine;
            if self.running
                && let Some(range) = &self.range
            {
                if engine.position() >= range.end {
                    engine.seek(range.start, true, TRANSITION);
                }
                n = n.min((range.end - engine.position()).min(BLOCK as u64) as usize);
            }
            let (block, rest) = frames.split_at_mut(n);
            engine.render_transport(block, self.running);
            for frame in &mut *block {
                *frame = safety(self.cut.process(*frame));
            }
            let master = block.iter().fold([0f32; 2], |p, x| {
                std::array::from_fn(|c| p[c].max(x[c].abs()))
            });
            self.current.publish(master);
            if self.running
                && let Some(range) = &self.range
                && self.current.engine.position() == range.end
            {
                let length = range.end - range.start;
                self.current.engine.seek(
                    range.start,
                    true,
                    if length > 1 {
                        length.min(TRANSITION)
                    } else {
                        0
                    },
                );
            }
            self.position.store(self.current.engine.position(), Relaxed);
            frames = rest;
        }
    }
}

// A stereo-linked soft knee leaves normal levels unchanged, with no added
// latency. The output converter still guards the integer endpoint.
fn safety(frame: Frame) -> Frame {
    if !frame.iter().all(|x| x.is_finite()) {
        return [0.; 2];
    }
    let peak = frame[0].abs().max(frame[1].abs());
    const KNEE: f32 = 0.95;
    if peak <= KNEE {
        return frame;
    }
    let limited = 1. - (1. - KNEE).powi(2) / (peak - KNEE + (1. - KNEE));
    frame.map(|x| x * (limited.min(1.0_f32.next_down()) / peak))
}

/// Manually clocked null device for deterministic hosts and callback tests.
pub struct NullOutput(Player);
impl NullOutput {
    pub fn render(&mut self, frames: &mut [Frame]) {
        self.0.render(frames);
    }
}

/// A device starts stopped. Positions and loop endpoints are 48 kHz project frames.
/// Commands take effect at the next block (up to 128 engine frames plus device latency).
pub struct Live {
    commands: Producer<Command>,
    retired: Consumer<Box<Deck>>,
    position: Arc<AtomicU64>,
    tracks: Vec<(String, bool)>,
    layout: Arc<EditLayout>,
    meters: Meters,
    counters: Arc<device::Counters>,
    quit: Arc<AtomicBool>,
    hardware: Option<device::Hardware>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Live {
    pub fn null(mut engine: Engine) -> (Self, NullOutput) {
        engine.silence_sequence();
        engine.clear_peaks();
        let deck = Deck::new(engine);
        let tracks = Self::tracks(&deck.engine);
        let position = Arc::new(AtomicU64::new(deck.engine.position()));
        let (commands, rx) = RingBuffer::new(COMMANDS);
        let (tx, retired) = RingBuffer::new(COMMANDS + 2);
        let live = Self {
            commands,
            retired,
            position: position.clone(),
            tracks,
            layout: deck.engine.layout(),
            meters: deck.meters.clone(),
            counters: Default::default(),
            quit: Default::default(),
            hardware: None,
            thread: None,
        };
        let player = Player {
            current: deck,
            cut: Default::default(),
            commands: rx,
            retired: tx,
            position,
            running: false,
            range: None,
        };
        (live, NullOutput(player))
    }

    /// None selects the system default. "null" runs the same callback against a clock.
    pub fn open(engine: Engine, device: Option<&str>) -> Result<Self, String> {
        let (mut live, mut output) = Self::null(engine);
        if device == Some("null") {
            let quit = live.quit.clone();
            live.thread = Some(thread::spawn(move || {
                let mut block = [[0.; 2]; BLOCK];
                let interval = Duration::from_secs_f64(BLOCK as f64 / SAMPLE_RATE as f64);
                let mut next = Instant::now();
                while !quit.load(Relaxed) {
                    output.render(&mut block);
                    next += interval;
                    thread::sleep(next.saturating_duration_since(Instant::now()));
                }
            }));
        } else {
            live.hardware = Some(device::Hardware::open(output.0, device, &live.counters)?);
        }
        Ok(live)
    }
    fn tracks(engine: &Engine) -> Vec<(String, bool)> {
        engine
            .track_names()
            .iter()
            .enumerate()
            .map(|(i, n)| (n.clone(), engine.playable(i)))
            .collect()
    }
    fn send(&mut self, c: Command) -> Result<(), String> {
        self.check()?;
        self.commands
            .push(c)
            .map_err(|_| "audio command queue is full".into())
    }
    /// Service device recovery and retire old projects on the control thread.
    pub fn check(&mut self) -> Result<(), String> {
        while self.retired.pop().is_ok() {}
        if let Some(hardware) = &mut self.hardware {
            hardware.check(&self.counters)?;
        }
        if self.commands.is_abandoned() {
            Err("audio output stopped".into())
        } else {
            Ok(())
        }
    }
    pub fn output_status(&self) -> OutputStatus {
        self.counters.status()
    }

    pub fn play(&mut self) -> Result<(), String> {
        self.send(Command::Running(true))
    }
    pub fn stop(&mut self) -> Result<(), String> {
        self.send(Command::Running(false))
    }
    pub fn seek(&mut self, frame: u64) -> Result<(), String> {
        if frame > MAX_FRAME {
            return Err("seek must be below frame 2^53".into());
        }
        self.send(Command::Seek(frame))
    }
    pub fn loop_range(&mut self, range: Option<Range<u64>>) -> Result<(), String> {
        if range
            .as_ref()
            .is_some_and(|r| r.start >= r.end || r.end > MAX_FRAME)
        {
            return Err("loop needs start < end below frame 2^53".into());
        }
        self.send(Command::Loop(range))
    }
    /// File reloads use the same state-preserving path as interactive edits.
    pub fn swap_with_history(&mut self, engine: Engine) -> Result<(), String> {
        self.swap(engine)
    }

    /// Apply a prepared project at the current beat, retaining compatible DSP.
    pub fn swap(&mut self, engine: Engine) -> Result<(), String> {
        let tracks = Self::tracks(&engine);
        let layout = engine.layout();
        let mut deck = Deck::new(engine);
        deck.edit = Some(layout.edit_from(&self.layout));
        let meters = deck.meters.clone();
        self.send(Command::Swap(deck))?;
        self.layout = layout;
        self.tracks = tracks;
        self.meters = meters;
        Ok(())
    }
    pub fn position(&self) -> u64 {
        self.position.load(Relaxed)
    }
    fn note(&mut self, track: &str, pitch: u8, velocity: Option<f64>) -> Result<(), String> {
        let i = self
            .tracks
            .iter()
            .position(|(s, _)| s == track)
            .ok_or_else(|| format!("no track named {track:?}"))?;
        if !self.tracks[i].1 || pitch > 127 || velocity.is_some_and(|v| !(0.0..=1.).contains(&v)) {
            return Err("note needs an instrument, MIDI 0..127 and velocity 0..1".into());
        }
        self.send(Command::Note(i, pitch, velocity))
    }
    pub fn note_on(&mut self, track: &str, pitch: u8, velocity: f64) -> Result<(), String> {
        self.note(track, pitch, Some(velocity))
    }
    pub fn note_off(&mut self, track: &str, pitch: u8) -> Result<(), String> {
        self.note(track, pitch, None)
    }
    /// Stereo peaks since the previous reading. None reads the master.
    pub fn take_peak(&self, track: Option<&str>) -> Option<Frame> {
        let i = match track {
            None => self.tracks.len(),
            Some(t) => self.tracks.iter().position(|(s, _)| s == t)?,
        };
        Some(std::array::from_fn(|c| {
            f32::from_bits(self.meters[i][c].swap(0, Relaxed))
        }))
    }
}
impl Drop for Live {
    fn drop(&mut self) {
        self.quit.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
