use crate::{Session, render_blocks};
use cpal::{
    Device, ErrorKind, FromSample, SampleFormat, SizedSample, Stream, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use nada_core::{Engine, PROJECT_FILE, SAMPLE_RATE};
use rtrb::{Consumer, Producer, RingBuffer};
use std::{
    fs,
    io::{self, Read},
    mem,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

const BLOCK: usize = 128;
const FADE: usize = 480; // 10 ms, linear so that identical signals stay at unity.
const LOOKAHEAD: u64 = 2400;

struct Swap {
    at: u64,
    engine: Box<Engine>,
}

// Only the control thread allocates, prepares, or disposes of engines.
struct Player {
    active: Box<Engine>,
    fading: Option<Box<Engine>>,
    fade_left: usize,
    scheduled: Consumer<Swap>,
    retired: Producer<Box<Engine>>,
    clock: Arc<AtomicU64>,
    frame: u64,
}

impl Player {
    fn render(&mut self, mut frames: &mut [[f32; 2]]) {
        let mut old = [[0.0; 2]; BLOCK];
        while !frames.is_empty() {
            if self.fade_left == 0
                && !self.retired.is_full()
                && let Some(retired) = self.fading.take()
            {
                // This is a single-producer queue; the consumer can only create more space.
                self.retired.push(retired).expect("free retirement slot");
            }
            let mut count = frames.len().min(BLOCK);
            if self.fading.is_none()
                && let Ok(swap) = self.scheduled.peek()
            {
                if swap.at <= self.frame {
                    let swap = self.scheduled.pop().expect("peeked swap");
                    self.fading = Some(mem::replace(&mut self.active, swap.engine));
                    self.fade_left = FADE;
                } else {
                    count = (count as u64).min(swap.at - self.frame) as usize;
                }
            }
            if self.fade_left != 0 {
                count = count.min(self.fade_left);
            }
            let (block, rest) = frames.split_at_mut(count);
            self.active.render(block);
            if self.fade_left != 0
                && let Some(previous) = self.fading.as_mut()
            {
                previous.render(&mut old[..count]);
                for (now, before) in block.iter_mut().zip(&old) {
                    let t = (FADE - self.fade_left) as f32 / FADE as f32;
                    for ch in 0..2 {
                        now[ch] = before[ch] + t * (now[ch] - before[ch]);
                    }
                    self.fade_left -= 1;
                }
            }
            self.frame += count as u64;
            frames = rest;
        }
        self.clock.store(self.frame, Relaxed);
    }
}

// Prefer a native 48 kHz device stream. Some shared-mode devices expose only their
// system mix rate. Interpolate that last hop without changing the engine transport.
struct Output {
    player: Player,
    cache: [[f32; 2]; BLOCK],
    cursor: usize,
    a: [f32; 2],
    b: [f32; 2],
    phase: f64,
    step: f64,
}

impl Output {
    fn frame(&mut self) -> [f32; 2] {
        if self.cursor == self.cache.len() {
            self.player.render(&mut self.cache);
            self.cursor = 0;
        }
        let result = self.cache[self.cursor];
        self.cursor += 1;
        result
    }

    fn sample(&mut self) -> [f32; 2] {
        if self.step == 1.0 {
            return self.frame();
        }
        while self.phase >= 1.0 {
            self.a = self.b;
            self.b = self.frame();
            self.phase -= 1.0;
        }
        let sample =
            std::array::from_fn(|ch| self.a[ch] + (self.b[ch] - self.a[ch]) * self.phase as f32);
        self.phase += self.step;
        sample
    }
}

fn stream<T: SizedSample + FromSample<f32>>(
    device: &Device,
    config: StreamConfig,
    player: Player,
    failed: Arc<AtomicBool>,
) -> Result<Stream, String> {
    let channels = config.channels as usize;
    let mut output = Output {
        player,
        cache: [[0.0; 2]; BLOCK],
        cursor: BLOCK,
        a: [0.0; 2],
        b: [0.0; 2],
        phase: 2.0,
        step: SAMPLE_RATE as f64 / config.sample_rate as f64,
    };
    device
        .build_output_stream(
            config,
            move |samples: &mut [T], _| {
                for frame in samples.chunks_exact_mut(channels) {
                    let [l, r] = output.sample();
                    if channels == 1 {
                        frame[0] = T::from_sample(((l + r) * 0.5).clamp(-1.0, 1.0_f32.next_down()));
                    } else {
                        frame[0] = T::from_sample(l.clamp(-1.0, 1.0_f32.next_down()));
                        frame[1] = T::from_sample(r.clamp(-1.0, 1.0_f32.next_down()));
                        frame[2..].fill(T::EQUILIBRIUM);
                    }
                }
            },
            move |err| match err.kind() {
                ErrorKind::Xrun | ErrorKind::RealtimeDenied | ErrorKind::DeviceChanged => {}
                _ => failed.store(true, Relaxed),
            },
            None,
        )
        .map_err(|e| e.to_string())
}

fn open_device(player: Player, failed: Arc<AtomicBool>) -> Result<Stream, String> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("no default audio output device")?;
    let native = device
        .supported_output_configs()
        .map_err(|e| e.to_string())?
        .filter(|c| {
            c.min_sample_rate() <= SAMPLE_RATE
                && SAMPLE_RATE <= c.max_sample_rate()
                && !c.sample_format().is_dsd()
        })
        .max_by(|a, b| a.cmp_default_heuristics(b))
        .map(|c| c.with_sample_rate(SAMPLE_RATE));
    let config = match native {
        Some(config) => config,
        None => device.default_output_config().map_err(|e| e.to_string())?,
    };
    eprintln!(
        "Output: {} Hz, {} channels, {}.",
        config.sample_rate(),
        config.channels(),
        config.sample_format()
    );
    let format = config.sample_format();
    let config = config.into();
    match format {
        SampleFormat::F32 => stream::<f32>(&device, config, player, failed),
        SampleFormat::F64 => stream::<f64>(&device, config, player, failed),
        SampleFormat::I8 => stream::<i8>(&device, config, player, failed),
        SampleFormat::I16 => stream::<i16>(&device, config, player, failed),
        SampleFormat::I24 => stream::<cpal::I24>(&device, config, player, failed),
        SampleFormat::I32 => stream::<i32>(&device, config, player, failed),
        SampleFormat::I64 => stream::<i64>(&device, config, player, failed),
        SampleFormat::U8 => stream::<u8>(&device, config, player, failed),
        SampleFormat::U16 => stream::<u16>(&device, config, player, failed),
        SampleFormat::U24 => stream::<cpal::U24>(&device, config, player, failed),
        SampleFormat::U32 => stream::<u32>(&device, config, player, failed),
        SampleFormat::U64 => stream::<u64>(&device, config, player, failed),
        _ => Err(format!("unsupported audio output format {format}")),
    }
}

#[derive(Clone, Copy)]
struct Timeline {
    // At this absolute output frame, the current engine started at this local frame.
    at: u64,
    local: u64,
    duration: u64,
}

impl Timeline {
    fn end(&self) -> u64 {
        self.at + self.duration.saturating_sub(self.local)
    }

    fn phase(&self, at: u64) -> u64 {
        if self.duration == 0 {
            0
        } else {
            (self.local + at.saturating_sub(self.at)) % self.duration
        }
    }
}

struct Edit {
    next: Session,
    engine: Box<Engine>,
    restart: Box<Engine>,
}

impl Edit {
    fn prepare(
        dir: &Path,
        text: &str,
        previous: Timeline,
        tempo: f64,
        clock: &AtomicU64,
    ) -> Result<Self, String> {
        let next = Session::from_text(dir, text)?;
        let engine = Box::new(next.engine(None)?);
        let restart = Box::new(next.engine(None)?);
        let mut edit = Self {
            next,
            engine,
            restart,
        };
        // Reconstruct automation, held notes and effect history while the control
        // thread continues to schedule loop restarts for the current project.
        edit.align(previous, tempo, clock.load(Relaxed) + LOOKAHEAD)?;
        Ok(edit)
    }

    fn align(&mut self, previous: Timeline, tempo: f64, at: u64) -> Result<(), String> {
        let beat = previous.phase(at) as f64 * tempo / (60.0 * SAMPLE_RATE as f64);
        let local = self
            .engine
            .frames_at(beat)
            .checked_rem(self.engine.duration())
            .unwrap_or(0);
        if local < self.engine.position() {
            *self.engine = self.next.engine(None)?;
        }
        render_blocks(&mut self.engine, local, |_| Ok(()))
    }
}

struct Control {
    session: Session,
    restart: Option<Box<Engine>>,
    timeline: Timeline,
    clock: Arc<AtomicU64>,
    scheduled: Producer<Swap>,
}

impl Control {
    fn schedule(&mut self, at: u64, engine: Box<Engine>) -> Result<(), String> {
        let timeline = Timeline {
            at,
            local: engine.position(),
            duration: engine.duration(),
        };
        self.scheduled
            .push(Swap { at, engine })
            .map_err(|_| "audio handoff queue is full")?;
        self.timeline = timeline;
        Ok(())
    }

    fn schedule_loop_until(&mut self, horizon: u64) -> Result<(), String> {
        // If a callback or the OS was late, anchor the new timeline to a future
        // frame. Never queue several already-expired laps to catch up.
        let end = self.timeline.end().max(self.timeline.at + FADE as u64);
        if self.timeline.duration != 0
            && end <= horizon
            && let Some(restart) = self.restart.take()
        {
            self.schedule(end.max(self.clock.load(Relaxed)), restart)?;
            self.restart = Some(Box::new(self.session.engine(None)?));
        }
        Ok(())
    }

    fn align_edit(&mut self, edit: &mut Edit) -> Result<u64, String> {
        let horizon = self.clock.load(Relaxed) + LOOKAHEAD;
        self.schedule_loop_until(horizon)?;
        let at = horizon.max(self.timeline.at + FADE as u64);
        edit.align(self.timeline, self.session.project.tempo_bpm, at)?;
        Ok(at)
    }

    fn install(&mut self, mut edit: Edit) -> Result<(), String> {
        // The read and pre-roll can span a loop. Schedule any intervening restart
        // first and catch up here if the initial lookahead was spent on pre-roll.
        let mut at = self.align_edit(&mut edit)?;
        if self.clock.load(Relaxed) >= at {
            at = self.align_edit(&mut edit)?;
        }
        self.schedule(at, edit.engine)?;
        self.session = edit.next;
        self.restart = Some(edit.restart);
        Ok(())
    }
}

#[derive(PartialEq)]
struct Snapshot {
    text: String,
    modified: Option<SystemTime>,
}

impl Snapshot {
    fn read(path: &Path) -> io::Result<Self> {
        // Read the time and text from the same opened file when an editor uses rename.
        let mut file = fs::File::open(path)?;
        let modified = file.metadata()?.modified().ok();
        let mut text = String::new();
        file.read_to_string(&mut text)?;
        Ok(Self { text, modified })
    }
}

pub(super) fn play(dir: &Path) -> Result<(), String> {
    let path = dir.join(PROJECT_FILE);
    let initial = Snapshot::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let session = Session::from_text(dir, &initial.text)?;
    let mut seen = Some(initial);
    let active = Box::new(session.engine(None)?);
    let restart = Some(Box::new(session.engine(None)?));
    let duration = active.duration();
    let clock = Arc::new(AtomicU64::new(0));
    let failed = Arc::new(AtomicBool::new(false));
    let (schedule_tx, schedule_rx) = RingBuffer::new(8);
    let (retire_tx, mut retire_rx) = RingBuffer::new(8);
    let player = Player {
        active,
        fading: None,
        fade_left: 0,
        scheduled: schedule_rx,
        retired: retire_tx,
        clock: clock.clone(),
        frame: 0,
    };
    let stream = open_device(player, failed.clone())?;
    stream.play().map_err(|e| e.to_string())?;
    eprintln!(
        "Looping. Watching {}. Press Ctrl+C to stop.",
        path.display()
    );
    let mut control = Control {
        session,
        restart,
        timeline: Timeline {
            at: 0,
            local: 0,
            duration,
        },
        clock,
        scheduled: schedule_tx,
    };
    let mut poll = Instant::now();
    let mut file_error = None;
    let mut revision = 0u64;
    let mut pending = false;
    let mut settled = false;
    let mut worker: Option<(u64, thread::JoinHandle<Result<Edit, String>>)> = None;
    loop {
        if failed.load(Relaxed) || control.scheduled.is_abandoned() {
            return Err("audio output stream stopped".into());
        }
        while retire_rx.pop().is_ok() {}
        control.schedule_loop_until(control.clock.load(Relaxed) + LOOKAHEAD)?;
        if poll.elapsed() >= Duration::from_millis(40) {
            poll = Instant::now();
            match Snapshot::read(&path) {
                Ok(snapshot) => {
                    file_error = None;
                    // A truncate followed by a write briefly looks like a valid empty project.
                    // Require two identical observations before preparing the replacement.
                    settled = seen.as_ref() == Some(&snapshot);
                    if !settled {
                        seen = Some(snapshot);
                        revision += 1;
                        pending = true;
                    }
                }
                Err(e) => {
                    if seen.take().is_some() {
                        revision += 1;
                        pending = false;
                        settled = false;
                    }
                    if file_error != Some(e.kind()) {
                        file_error = Some(e.kind());
                        eprintln!("{}: {e}", path.display());
                    }
                }
            }
        }
        if worker.as_ref().is_some_and(|(_, job)| job.is_finished()) {
            let (prepared_revision, job) = worker.take().expect("finished worker");
            let result = job.join().map_err(|_| "edit preparation thread stopped")?;
            if prepared_revision == revision {
                match result.and_then(|edit| control.install(edit)) {
                    Ok(()) => eprintln!("Playing updated project."),
                    Err(e) => eprintln!("Edit rejected; continuing previous project.\n{e}"),
                }
            }
        }
        if pending && settled && worker.is_none() {
            pending = false;
            let dir = dir.to_owned();
            let text = seen.as_ref().expect("confirmed snapshot").text.clone();
            let timeline = control.timeline;
            let tempo = control.session.project.tempo_bpm;
            let clock = control.clock.clone();
            worker = Some((
                revision,
                thread::spawn(move || Edit::prepare(&dir, &text, timeline, tempo, &clock)),
            ));
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synth(gain_db: i32) -> Session {
        let text = format!(
            r#"order = ["lead"]
[tracks.lead]
gain_db = {gain_db}
[tracks.lead.instrument]
kind = "synth"
[[tracks.lead.clips]]
kind = "notes"
start_beats = 0
length_beats = 1
notes = "0 C4 1 0.8"
"#
        );
        Session::from_text(Path::new("."), &text).unwrap()
    }

    #[test]
    fn edit_across_loop_restarts_in_order_and_preserves_beat_after_tempo_change() {
        let old = synth(0);
        let duration = old.engine(None).unwrap().duration();
        let clock = Arc::new(AtomicU64::new(duration - 200));
        let restart = Some(Box::new(old.engine(None).unwrap()));
        let (scheduled, mut rx) = RingBuffer::new(2);
        let mut control = Control {
            session: old,
            restart,
            timeline: Timeline {
                at: 0,
                local: 0,
                duration,
            },
            clock: clock.clone(),
            scheduled,
        };
        let mut next = synth(-3);
        next.project.tempo_bpm *= 2.0;
        let mut prepared = Edit {
            engine: Box::new(next.engine(None).unwrap()),
            restart: Box::new(next.engine(None).unwrap()),
            next,
        };
        render_blocks(&mut prepared.engine, duration / 2, |_| Ok(())).unwrap();
        control.install(prepared).unwrap();
        let loop_swap = rx.pop().unwrap();
        let edit_swap = rx.pop().unwrap();
        assert_eq!(loop_swap.at, duration);
        assert_eq!(loop_swap.engine.position(), 0);
        assert_eq!(edit_swap.at, clock.load(Relaxed) + LOOKAHEAD);
        assert_eq!(edit_swap.engine.position(), (edit_swap.at - duration) / 2);
    }

    #[test]
    fn live_swap_preserves_transport_and_crossfades_on_the_scheduled_frame() {
        let old = synth(0);
        let next = synth(-18);
        let mut before = [[0.0; 2]; 2048];
        let mut after = before;
        old.engine(None).unwrap().render(&mut before);
        next.engine(None).unwrap().render(&mut after);

        let cut = 325;
        let mut change = Box::new(next.engine(None).unwrap());
        render_blocks(&mut change, cut, |_| Ok(())).unwrap();
        let (mut tx, rx) = RingBuffer::new(1);
        tx.push(Swap {
            at: cut,
            engine: change,
        })
        .unwrap();
        let (retire, mut retired) = RingBuffer::new(1);
        let mut player = Player {
            active: Box::new(old.engine(None).unwrap()),
            fading: None,
            fade_left: 0,
            scheduled: rx,
            retired: retire,
            frame: 0,
            clock: Arc::new(AtomicU64::new(0)),
        };
        let mut result = [[0.0; 2]; 2048];
        for block in result.chunks_mut(113) {
            player.render(block);
        }
        assert!(before.iter().any(|s| s[0].abs() > 0.001));
        for (n, frame) in result.iter().enumerate() {
            let t = (n.saturating_sub(cut as usize) as f32 / FADE as f32).min(1.);
            for ch in 0..2 {
                let expected = before[n][ch] * (1.0 - t) + after[n][ch] * t;
                assert!((frame[ch] - expected).abs() < 1e-6, "frame {n}");
            }
        }
        assert_eq!(retired.pop().unwrap().position(), cut + FADE as u64);
        assert_eq!(player.clock.load(Relaxed), result.len() as u64);
    }
}
