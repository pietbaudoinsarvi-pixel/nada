//! Control calls enqueue bounded commands. Only prepared DSP and atomics cross the callback.
mod device;
mod input;
use crate::{Engine, Frame, SAMPLE_RATE};
use cpal::traits::StreamTrait;
pub use device::{DeviceInfo, Devices, devices};
pub use input::Input;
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
const FADE: usize = 480;
const COMMANDS: usize = 256;
type Meters = Arc<Vec<[AtomicU32; 2]>>;

struct Deck {
    previous_tracks: Vec<Option<usize>>,
    engine: Engine,
    meters: Meters,
}
impl Deck {
    fn new(engine: Engine) -> Box<Self> {
        let meters = Arc::new(
            (0..=engine.track_names().len() + engine.return_meters().0.len())
                .map(|_| Default::default())
                .collect(),
        );
        Box::new(Self {
            engine,
            meters,
            previous_tracks: Vec::new(),
        })
    }
    fn publish(&mut self, audible_master: Frame) {
        let (tracks, _) = self.engine.meter_peaks();
        for (pair, peak) in self.meters.iter().zip(
            tracks
                .iter()
                .chain(self.engine.return_meters().1)
                .chain([&audible_master]),
        ) {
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
    Audition(Option<Arc<[Frame]>>),
}
struct Player {
    current: Box<Deck>,
    old: Option<Box<Deck>>,
    remaining: usize,
    commands: Consumer<Command>,
    retired: Producer<Box<Deck>>,
    retired_sounds: Producer<Arc<[Frame]>>,
    audition: Option<(Arc<[Frame]>, usize)>,
    position: Arc<AtomicU64>,
    running: bool,
    range: Option<Range<u64>>,
}
impl Player {
    fn commands(&mut self) {
        if self.remaining == 0
            && !self.retired.is_full()
            && let Some(old) = self.old.take()
        {
            self.retired.push(old).expect("free retirement slot");
        }
        for _ in 0..self.commands.slots() {
            if self.old.is_some() && matches!(self.commands.peek(), Ok(Command::Swap(_))) {
                break;
            }
            if self.audition.is_some()
                && self.retired_sounds.is_full()
                && matches!(self.commands.peek(), Ok(Command::Audition(_)))
            {
                break;
            }
            match self.commands.pop().expect("peeked command") {
                Command::Running(on) => {
                    if !on {
                        self.current.engine.silence_sequence();
                    }
                    if on && !self.running {
                        let pos = self.current.engine.position();
                        self.current.engine.seek(pos);
                    }
                    self.running = on;
                }
                Command::Seek(pos) => {
                    self.current.engine.seek(pos);
                    if !self.running {
                        self.current.engine.silence_sequence();
                    }
                }
                Command::Loop(range) => self.range = range,
                Command::Note(i, p, v) => self.current.engine.note(i, p, v),
                Command::Audition(sound) => {
                    if let Some((previous, _)) = self.audition.take() {
                        self.retired_sounds.push(previous).expect("free sound slot");
                    }
                    self.audition = sound.map(|samples| (samples, 0));
                }
                Command::Swap(mut next) => {
                    let previous = &self.current.engine;
                    let ratio = previous.tempo_bpm() / next.engine.tempo_bpm();
                    let playhead = previous.position();
                    let target = (playhead as f64 * ratio).round() as u64;
                    if next.engine.position() < target
                        && target - next.engine.position() <= BLOCK as u64
                    {
                        advance(&mut next.engine, target);
                    } else if next.engine.position() != target {
                        next.engine.seek(target);
                    }
                    if !self.running {
                        next.engine.silence_sequence();
                    }
                    if let Some(range) = &mut self.range {
                        range.start = (range.start as f64 * ratio).round() as u64;
                        range.end =
                            ((range.end as f64 * ratio).round() as u64).max(range.start + 1);
                    }
                    next.engine.clear_peaks();
                    next.engine
                        .inherit_keyboard(previous, &next.previous_tracks);
                    self.old = Some(std::mem::replace(&mut self.current, next));
                    self.remaining = FADE;
                }
            }
        }
    }

    fn render(&mut self, mut frames: &mut [Frame]) {
        let mut old = [[0.; 2]; BLOCK];
        while !frames.is_empty() {
            self.commands();
            let mut n = frames.len().min(BLOCK);
            let engine = &mut self.current.engine;
            if self.running
                && let Some(range) = &self.range
            {
                if engine.position() >= range.end {
                    engine.seek(range.start);
                }
                n = n.min((range.end - engine.position()).min(BLOCK as u64) as usize);
            }
            if self.remaining > 0 {
                n = n.min(self.remaining);
            }
            let (block, rest) = frames.split_at_mut(n);
            engine.render_transport(block, self.running);
            if self.remaining > 0
                && let Some(previous) = &mut self.old
            {
                previous
                    .engine
                    .render_transport(&mut old[..n], self.running);
                for (frame, before) in block.iter_mut().zip(old) {
                    let t = 1. - self.remaining as f32 / FADE as f32;
                    *frame = std::array::from_fn(|c| before[c] + (frame[c] - before[c]) * t);
                    self.remaining -= 1;
                }
            }
            if let Some((samples, cursor)) = &mut self.audition {
                let n = block.len().min(samples.len() - *cursor);
                for (output, sample) in block.iter_mut().zip(&samples[*cursor..*cursor + n]) {
                    for (output, source) in output.iter_mut().zip(sample) {
                        *output += source * 0.5;
                    }
                }
                *cursor += n;
            }
            let master = block.iter().fold([0f32; 2], |p, x| {
                std::array::from_fn(|c| p[c].max(x[c].abs()))
            });
            self.current.publish(master);
            if self.running
                && let Some(range) = &self.range
                && self.current.engine.position() == range.end
            {
                self.current.engine.seek(range.start);
            }
            self.position.store(self.current.engine.position(), Relaxed);
            frames = rest;
        }
    }
}

fn advance(engine: &mut Engine, target: u64) {
    let mut scratch = [[0.; 2]; BLOCK];
    while engine.position() < target {
        let n = (target - engine.position()).min(BLOCK as u64) as usize;
        engine.render(&mut scratch[..n]);
    }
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
    tempo: f64,
    commands: Producer<Command>,
    retired: Consumer<Box<Deck>>,
    retired_sounds: Consumer<Arc<[Frame]>>,
    position: Arc<AtomicU64>,
    tracks: Vec<(String, bool)>,
    returns: Vec<String>,
    meters: Meters,
    failed: Arc<AtomicBool>,
    quit: Arc<AtomicBool>,
    stream: Option<cpal::Stream>,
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
        let (sound_tx, retired_sounds) = RingBuffer::new(COMMANDS);
        let live = Self {
            tempo: deck.engine.tempo_bpm(),
            commands,
            retired,
            retired_sounds,
            position: position.clone(),
            tracks,
            returns: deck.engine.return_meters().0.to_vec(),
            meters: deck.meters.clone(),
            failed: Default::default(),
            quit: Default::default(),
            stream: None,
            thread: None,
        };
        let player = Player {
            current: deck,
            old: None,
            remaining: 0,
            commands: rx,
            retired: tx,
            retired_sounds: sound_tx,
            audition: None,
            position,
            running: false,
            range: None,
        };
        (live, NullOutput(player))
    }

    /// None selects the system default. "null" runs the same callback against a clock.
    pub fn open(engine: Engine, device: Option<&str>) -> Result<Self, String> {
        Self::open_buffered(engine, device, None)
    }

    pub fn open_buffered(
        engine: Engine,
        device: Option<&str>,
        buffer: Option<u32>,
    ) -> Result<Self, String> {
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
            let stream = device::open_device(output.0, live.failed.clone(), device, buffer)?;
            stream.play().map_err(|e| e.to_string())?;
            live.stream = Some(stream);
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
    pub fn check(&mut self) -> Result<(), String> {
        while self.retired.pop().is_ok() {}
        while self.retired_sounds.pop().is_ok() {}
        if self.failed.load(Relaxed) || self.commands.is_abandoned() {
            Err("audio output stopped".into())
        } else {
            Ok(())
        }
    }
    pub fn play(&mut self) -> Result<(), String> {
        self.send(Command::Running(true))
    }
    pub fn stop(&mut self) -> Result<(), String> {
        self.send(Command::Running(false))
    }
    /// Play a sound at half amplitude without moving the transport.
    pub fn audition(&mut self, sound: Option<Arc<[Frame]>>) -> Result<(), String> {
        self.send(Command::Audition(sound))
    }
    pub fn seek(&mut self, frame: u64) -> Result<(), String> {
        if frame >= 1 << 53 {
            return Err("seek must be below frame 2^53".into());
        }
        self.send(Command::Seek(frame))
    }
    pub fn loop_range(&mut self, range: Option<Range<u64>>) -> Result<(), String> {
        if range
            .as_ref()
            .is_some_and(|r| r.start >= r.end || r.end >= 1 << 53)
        {
            return Err("loop needs start < end below frame 2^53".into());
        }
        self.send(Command::Loop(range))
    }
    /// For a file reload, reconstruct held notes and earlier echoes on the control
    /// thread. Interactive drags can use swap directly for an immediate preview.
    pub fn swap_with_history(&mut self, mut engine: Engine) -> Result<(), String> {
        // A second short pass catches movement during the first pre-roll.
        for _ in 0..2 {
            let target = (self.position() as f64 * self.tempo / engine.tempo_bpm()).round() as u64;
            if target < engine.position() || target > engine.duration() {
                break;
            }
            advance(&mut engine, target);
        }
        self.swap(engine)
    }

    /// Crossfade at the current beat. An unaligned engine chases sounding notes.
    pub fn swap(&mut self, engine: Engine) -> Result<(), String> {
        let tracks = Self::tracks(&engine);
        let tempo = engine.tempo_bpm();
        let returns = engine.return_meters().0.to_vec();
        let mut deck = Deck::new(engine);
        deck.previous_tracks = tracks
            .iter()
            .map(|(name, _)| self.tracks.iter().position(|(n, _)| n == name))
            .collect();
        let meters = deck.meters.clone();
        self.send(Command::Swap(deck))?;
        self.tempo = tempo;
        self.tracks = tracks;
        self.returns = returns;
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
            None => self.tracks.len() + self.returns.len(),
            Some(t) => self.tracks.iter().position(|(s, _)| s == t)?,
        };
        self.take_meter(i)
    }
    pub fn take_return_peak(&self, name: &str) -> Option<Frame> {
        let i = self.returns.iter().position(|track| track == name)?;
        self.take_meter(i + self.tracks.len())
    }
    fn take_meter(&self, i: usize) -> Option<Frame> {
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
