//! Control calls enqueue bounded commands. Only prepared DSP and atomics cross the callback.
mod device;
mod input;
mod visuals;
pub use crate::engine::FxOwner as ProbeOwner;
use crate::{
    Engine, Frame, SAMPLE_RATE,
    devices::{
        kala::KalaSnapshot,
        sacred::{SacredEngine, SacredKind},
    },
    dsp::{Declick, EDGE, TRANSITION, fade},
    engine::{ChannelMeter, Edit, EditLayout, FxOwner, LiveNoteTuning, LoopPlan},
    field_warp::FieldTelemetry,
};
pub use device::{DeviceInfo, Devices, OutputStatus, devices};
pub use input::{Input, InputChannels};
use rtrb::{Consumer, Producer, RingBuffer};
use std::{
    ops::Range,
    sync::{
        Arc,
        atomic::{
            AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize,
            Ordering::{AcqRel, Acquire, Relaxed, Release},
            fence,
        },
    },
    thread,
    time::{Duration, Instant},
};
pub(crate) use visuals::decode_probe;
pub use visuals::{
    AUDIBLE_BRIDGE, AUDIBLE_E8, CausalProbe, LINK_CAPACITY, LinkTransferRecord, PROBE_SIGNAL,
    ProbeFamily, VISUAL_HOP, VISUAL_RUNNING, VisualTelemetry, probe_tag,
};
use visuals::{VisualReader, VisualWriter, visual_buffer};

/// Full comparison, including the return to the musician's bypass setting.
pub const GLIMPSE_FRAMES: u32 = SAMPLE_RATE * 3 / 2;
// A separate probe-tag kind carries the spatial tap, leaving every insert slot addressable.
pub(crate) const SPATIAL_SLOT: usize = usize::MAX;

/// Control-thread device identity. A draft can move a named effect to another slot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DeviceIdentity {
    Spatial,
    Effect { name: String, kind: String },
    Instrument { kind: String },
}

impl DeviceIdentity {
    pub fn matches(&self, device: &crate::project::Device) -> bool {
        match self {
            Self::Effect { name, kind } => {
                device.name.as_ref() == Some(name) && device.kind == *kind
            }
            Self::Instrument { kind } => device.kind == *kind,
            Self::Spatial => false,
        }
    }
}

const BLOCK: usize = 128;
const COMMANDS: usize = 256;
const MONITOR_CAPACITY: usize = 8192;
const MONITOR_MAX_LAG: usize = 2048;
const MAX_FRAME: u64 = (1 << 53) - 1;

fn remap_frame(frame: u64, ratio: f64) -> u64 {
    ((frame as f64 * ratio).round() as u64).min(MAX_FRAME)
}
/// Duration of the lock-free master remainder ring buffer in seconds (*Shesha*).
pub const REMAINDER_SECONDS: usize = 4;
/// Fixed capacity of the master remainder ring buffer in stereo 48 kHz frames.
pub const REMAINDER_CAPACITY: usize = REMAINDER_SECONDS * SAMPLE_RATE as usize;
const REMAINDER_FADE_FRAMES: usize = (SAMPLE_RATE as usize * 15) / 1000;
const REMAINDER_SILENCE: f32 = 1e-5;

/// Pre-allocated, wait-free stereo master tail ring buffer (*Shesha*).
///
/// The audio callback writes every master output frame using atomic stores with
/// zero heap allocation and zero mutexes. The control thread can snapshot the
/// most recent tail at any moment via [`Live::capture_remainder`].
struct RemainderTape {
    samples: Box<[[AtomicU32; 2]]>,
    written: AtomicU64,
}

impl RemainderTape {
    fn new() -> Self {
        let samples = (0..REMAINDER_CAPACITY)
            .map(|_| [AtomicU32::new(0), AtomicU32::new(0)])
            .collect::<Vec<_>>()
            .into_boxed_slice();
        Self {
            samples,
            written: AtomicU64::new(0),
        }
    }

    #[inline]
    fn push(&self, frame: Frame) {
        let seq = self.written.load(Relaxed);
        let slot = (seq as usize) % REMAINDER_CAPACITY;
        self.samples[slot][0].store(frame[0].to_bits(), Relaxed);
        self.samples[slot][1].store(frame[1].to_bits(), Relaxed);
        self.written.store(seq + 1, Release);
    }

    fn capture(&self, max_seconds: f32) -> Vec<Frame> {
        if !max_seconds.is_finite() || max_seconds <= 0.0 {
            return Vec::new();
        }
        let secs = max_seconds.clamp(0.0, REMAINDER_SECONDS as f32);
        let wanted = ((secs * SAMPLE_RATE as f32).round() as usize).min(REMAINDER_CAPACITY);
        if wanted == 0 {
            return Vec::new();
        }
        let end = self.written.load(Acquire);
        let available = end.min(REMAINDER_CAPACITY as u64) as usize;
        let count = wanted.min(available);
        if count == 0 {
            return Vec::new();
        }
        let start = end - count as u64;
        let mut frames = Vec::with_capacity(count);
        for seq in start..end {
            let slot = (seq as usize) % REMAINDER_CAPACITY;
            let l = f32::from_bits(self.samples[slot][0].load(Relaxed));
            let r = f32::from_bits(self.samples[slot][1].load(Relaxed));
            frames.push([
                if l.is_finite() { l } else { 0.0 },
                if r.is_finite() { r } else { 0.0 },
            ]);
        }
        // If the live callback lapped the oldest slots while copying, drop the torn prefix.
        let after = self.written.load(Acquire);
        let span = after.saturating_sub(start);
        if span > REMAINDER_CAPACITY as u64 {
            let lapped = (span - REMAINDER_CAPACITY as u64) as usize;
            frames.drain(..lapped.min(frames.len()));
        }

        let peak = frames.iter().flatten().fold(0.0f32, |m, &x| m.max(x.abs()));
        if peak < REMAINDER_SILENCE {
            return Vec::new();
        }
        if let Some(first) = frames
            .iter()
            .position(|f| f[0].abs().max(f[1].abs()) >= REMAINDER_SILENCE)
            && first > 0
        {
            frames.drain(..first);
        }
        let len = frames.len();
        let fade_len = REMAINDER_FADE_FRAMES.min(len / 2);
        for i in 0..fade_len {
            let gain = fade(i as f64, fade_len as f64);
            frames[i][0] *= gain;
            frames[i][1] *= gain;
            let tail = len - 1 - i;
            frames[tail][0] *= gain;
            frames[tail][1] *= gain;
        }
        frames
    }
}

/// A Kala snapshot packed as floats behind a sequence lock. The audio thread
/// writes the watched track once per block; readers retry a torn copy next frame.
struct KalaSlot {
    seq: AtomicU64,
    /// Track index plus one being watched; zero watches nothing.
    watch: AtomicU32,
    /// `(generation << 32) | (track_index + 1)` of the stored snapshot; zero is empty.
    tag: AtomicU64,
    floats: [AtomicU32; KALA_FLOATS],
}
const KALA_FLOATS: usize = 12 + 6 + 8 * 5 + 3;

#[inline]
fn kala_tag(generation: u32, track_slot: u32) -> u64 {
    (u64::from(generation) << 32) | u64::from(track_slot)
}

impl KalaSlot {
    fn new() -> Self {
        Self {
            seq: AtomicU64::new(0),
            watch: AtomicU32::new(0),
            tag: AtomicU64::new(0),
            floats: std::array::from_fn(|_| AtomicU32::new(0)),
        }
    }
    fn clear(&self) {
        if self.tag.load(Relaxed) == 0 {
            return;
        }
        let seq = self.seq.load(Relaxed);
        self.seq.store(seq + 1, Relaxed);
        fence(Release);
        self.tag.store(0, Relaxed);
        self.seq.store(seq + 2, Release);
    }
    fn write(&self, tag: u64, s: &KalaSnapshot) {
        let seq = self.seq.load(Relaxed);
        self.seq.store(seq + 1, Relaxed);
        fence(Release);
        self.tag.store(tag, Relaxed);
        let ripples = s
            .ripples
            .iter()
            .flat_map(|r| [r.x, r.y, r.age, r.strength, r.pitch_norm]);
        let values = s
            .nodes
            .iter()
            .flatten()
            .chain(&s.node_glow)
            .copied()
            .chain(ripples)
            .chain([s.time_dilation, s.sam_flash, s.cycle_phase]);
        for (cell, x) in self.floats.iter().zip(values) {
            cell.store(x.to_bits(), Relaxed);
        }
        self.seq.store(seq + 2, Release);
    }
    fn read(&self, tag: u64) -> Option<KalaSnapshot> {
        let before = self.seq.load(Acquire);
        if before % 2 == 1 || before == 0 || self.tag.load(Relaxed) != tag {
            return None;
        }
        let f: [f32; KALA_FLOATS] =
            std::array::from_fn(|i| f32::from_bits(self.floats[i].load(Relaxed)));
        fence(Acquire);
        if self.seq.load(Relaxed) != before || !f.iter().all(|x| x.is_finite()) {
            return None;
        }
        let mut s = KalaSnapshot::default();
        for (i, node) in s.nodes.iter_mut().enumerate() {
            *node = [f[2 * i], f[2 * i + 1]];
        }
        s.node_glow.copy_from_slice(&f[12..18]);
        for (i, ripple) in s.ripples.iter_mut().enumerate() {
            let r = &f[18 + 5 * i..23 + 5 * i];
            *ripple = crate::devices::kala::KalaRipple {
                x: r[0],
                y: r[1],
                age: r[2],
                strength: r[3],
                pitch_norm: r[4],
            };
        }
        [s.time_dilation, s.sam_flash, s.cycle_phase] = [f[58], f[59], f[60]];
        Some(s)
    }
}

#[derive(Default)]
struct AtomicChannelMeter {
    peak: [AtomicU32; 2],
    rms: [AtomicU32; 2],
    /// Stored as positive magnitude `-gr_db >= 0.0` so `fetch_max` tracks peak gain reduction.
    gr_pos: AtomicU32,
}

type Meters = Arc<Vec<AtomicChannelMeter>>;
type FxGrMeters = Arc<Vec<AtomicU32>>;

/// A preview can be revoked while the file worker, device or output callback is busy.
/// The callback claims the transport start atomically with respect to revocation.
#[derive(Default)]
pub struct ProposalToken(AtomicU8);

impl ProposalToken {
    const STARTED: u8 = 1;
    const REVOKED: u8 = 2;

    pub fn is_current(&self) -> bool {
        self.0.load(Acquire) & Self::REVOKED == 0
    }

    pub fn started(&self) -> bool {
        self.0.load(Acquire) & Self::STARTED != 0
    }

    /// Withdraw this proposal and report whether it already started the transport.
    pub fn revoke(&self) -> bool {
        self.0.fetch_or(Self::REVOKED, AcqRel) & Self::STARTED != 0
    }

    fn claim_start(&self) -> bool {
        matches!(
            self.0.compare_exchange(0, Self::STARTED, AcqRel, Acquire),
            Ok(_) | Err(Self::STARTED)
        )
    }
}

enum SwapGuard {
    Flag(Arc<AtomicBool>),
    Proposal(Arc<ProposalToken>),
}

impl SwapGuard {
    fn accepts(&self, mode: SwapMode) -> bool {
        match self {
            Self::Flag(current) => current.load(Acquire),
            Self::Proposal(token) if matches!(mode, SwapMode::Comparison { .. }) => {
                token.claim_start()
            }
            Self::Proposal(token) => token.is_current(),
        }
    }
}

struct Deck {
    edit: Option<(u64, Edit)>,
    current: Option<SwapGuard>,
    loop_plan: Option<Box<LoopPlan>>,
    engine: Engine,
    meters: Meters,
    fx_gr: FxGrMeters,
    kala_gen: u32,
    generation: u64,
}
impl Deck {
    fn new(engine: Engine, kala_gen: u32, generation: u64) -> Box<Self> {
        let meters = Arc::new(
            (0..=engine.track_names().len() + engine.return_meters().0.len())
                .map(|_| AtomicChannelMeter::default())
                .collect(),
        );
        let fx_gr = Arc::new(
            (0..engine.fx_gr_descriptors().len())
                .map(|_| AtomicU32::new(0))
                .collect(),
        );
        Box::new(Self {
            engine,
            meters,
            fx_gr,
            edit: None,
            current: None,
            loop_plan: None,
            kala_gen,
            generation,
        })
    }
    fn publish(&mut self, audible_master: Frame, master_rms_sq: [f64; 2], block_frames: usize) {
        let (tracks, _) = self.engine.meter_peaks();
        let (_, returns) = self.engine.return_meters();
        let n = self.engine.meter_rms_frames().max(1) as f64;
        let master_n = block_frames.max(1) as f64;
        let (track_gr, return_gr, master_gr) = self.engine.strip_gr_db();

        let track_count = tracks.len();
        let return_count = returns.len();
        for (i, peak) in tracks.iter().enumerate() {
            let slot = &self.meters[i];
            for (c, &p) in peak.iter().enumerate() {
                slot.peak[c].fetch_max(p.to_bits(), Relaxed);
                let rms = (self.engine.track_rms_sq()[i][c] / n).sqrt() as f32;
                slot.rms[c].store(rms.to_bits(), Relaxed);
            }
            slot.gr_pos
                .fetch_max((-track_gr[i]).max(0.0).to_bits(), Relaxed);
        }
        for (i, peak) in returns.iter().enumerate() {
            let slot = &self.meters[track_count + i];
            for (c, &p) in peak.iter().enumerate() {
                slot.peak[c].fetch_max(p.to_bits(), Relaxed);
                let rms = (self.engine.return_rms_sq()[i][c] / n).sqrt() as f32;
                slot.rms[c].store(rms.to_bits(), Relaxed);
            }
            slot.gr_pos
                .fetch_max((-return_gr[i]).max(0.0).to_bits(), Relaxed);
        }
        let master_slot = &self.meters[track_count + return_count];
        for c in 0..2 {
            master_slot.peak[c].fetch_max(audible_master[c].to_bits(), Relaxed);
            let rms = (master_rms_sq[c] / master_n).sqrt() as f32;
            master_slot.rms[c].store(rms.to_bits(), Relaxed);
        }
        master_slot
            .gr_pos
            .fetch_max((-master_gr).max(0.0).to_bits(), Relaxed);

        for (cell, &gr) in self.fx_gr.iter().zip(self.engine.fx_gr_values()) {
            cell.fetch_max((-gr).max(0.0).to_bits(), Relaxed);
        }
        self.engine.clear_peaks();
    }
}

/// An offline-rendered monitor take. Silent blocks keep their exact length on
/// the sample clock without consuming PCM storage.
#[derive(Default)]
pub struct PreparedTake {
    pcm: Vec<Frame>,
    spans: Vec<(std::ops::Range<usize>, usize)>,
    len: usize,
}

impl PreparedTake {
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn append(&mut self, frames: &[Frame]) -> Result<(), String> {
        let start = self.len;
        let end = start
            .checked_add(frames.len())
            .ok_or("De luisterproef past niet in het geheugen.")?;
        if frames.iter().any(|f| f[0] != 0. || f[1] != 0.) {
            self.pcm
                .try_reserve(frames.len())
                .map_err(|e| e.to_string())?;
            if let Some((span, _)) = self.spans.last_mut().filter(|(r, _)| r.end == start) {
                span.end = end;
            } else {
                self.spans.try_reserve(1).map_err(|e| e.to_string())?;
                self.spans.push((start..end, self.pcm.len()));
            }
            self.pcm.extend_from_slice(frames);
        }
        self.len = end;
        Ok(())
    }

    pub fn apply_gain(&mut self, range: std::ops::Range<usize>, gain: f32) {
        for (span, offset) in &self.spans {
            let from = range.start.max(span.start);
            let until = range.end.min(span.end);
            if from < until {
                for f in &mut self.pcm[offset + (from - span.start)..offset + (until - span.start)]
                {
                    *f = f.map(|x| x * gain);
                }
            }
        }
    }

    fn sample(&self, index: usize, span_index: &mut usize) -> Frame {
        if self
            .spans
            .get(*span_index)
            .is_some_and(|(span, _)| index >= span.end)
        {
            *span_index += 1;
        }
        self.spans
            .get(*span_index)
            .filter(|(span, _)| span.contains(&index))
            .and_then(|(span, offset)| self.pcm.get(offset + (index - span.start)))
            .copied()
            .unwrap_or_default()
    }

    pub fn samples(&self) -> impl Iterator<Item = Frame> + '_ {
        let mut span = 0;
        (0..self.len).map(move |i| self.sample(i, &mut span))
    }
}

/// Copy-only gestures for the instrument currently on the preview bus.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BowlEvent {
    /// Retrigger and interpolate at audio rate; acknowledge only audible arrival.
    Glide {
        from: crate::e8_ontology::RootId,
        to: crate::e8_ontology::RootId,
        mirror: bool,
        retrigger: bool,
        pitch: u8,
        ticket: u64,
    },
    /// Acknowledge this contact when its sound reaches the output.
    HearRelease {
        after_frames: u32,
        ticket: u64,
    },
    OpenVowel,
    Parameter {
        slot: usize,
        value: f64,
    },
    Strike {
        contact: BowlContact,
        pitch: u8,
        cents: f32,
        velocity: f32,
    },
    Lift(BowlContact),
}

pub use crate::devices::sacred::BowlContact;

struct BowlVoice {
    glide: u32,
    release_wait: u32,
    vowel_ramp: u32,
    ticket: u64,
    arrival: Arc<AtomicU64>,
    instrument: SacredEngine,
    params: Box<[f64]>,
    spec: &'static crate::devices::Spec,
}
impl BowlVoice {
    fn gesture(&mut self, event: BowlEvent) {
        match event {
            BowlEvent::HearRelease {
                after_frames,
                ticket,
            } => {
                self.release_wait = after_frames;
                self.ticket = ticket;
            }
            BowlEvent::OpenVowel if self.spec.name == "mondzijde" => {
                self.params[0] = 0.;
                self.vowel_ramp = SAMPLE_RATE / 3;
            }
            BowlEvent::Glide {
                from,
                to,
                mirror,
                retrigger,
                pitch,
                ticket,
            } => {
                if self.spec.name != "kantelglas" {
                    return;
                }
                use crate::devices::knobs::kantelglas::Slot;
                self.params[Slot::root as usize] = f64::from(from.get());
                self.params[Slot::target_root as usize] = f64::from(to.get());
                self.params[Slot::morph as usize] = 0.;
                self.params[Slot::mirror as usize] = f64::from(mirror);
                self.glide = STAR_GLIDE;
                self.ticket = ticket;
                if retrigger {
                    self.instrument
                        .contact_on(BowlContact::Surface, pitch, 0., 0.84, &self.params);
                }
            }
            BowlEvent::Parameter { slot, value } => {
                if self.spec.params.get(slot).is_some_and(|p| p.accepts(value))
                    && let Some(knob) = self.params.get_mut(slot)
                {
                    *knob = value;
                    if slot == 0 {
                        self.vowel_ramp = 0;
                    }
                }
            }
            BowlEvent::Strike {
                contact,
                pitch,
                cents,
                velocity,
            } if pitch < 128 && cents.is_finite() && velocity.is_finite() => {
                self.instrument.contact_on(
                    contact,
                    pitch,
                    cents.clamp(-1200., 1200.),
                    velocity.clamp(0., 1.),
                    &self.params,
                );
            }
            BowlEvent::Lift(contact) => self.instrument.contact_off(contact),
            _ => {}
        }
    }
}

const STAR_GLIDE: u32 = SAMPLE_RATE * 55 / 100;

impl BowlVoice {
    fn sample(&mut self) -> Frame {
        if self.glide > 0 {
            self.glide -= 1;
            self.params[crate::devices::knobs::kantelglas::Slot::morph as usize] =
                f64::from(STAR_GLIDE - self.glide) / f64::from(STAR_GLIDE);
        }
        let sample = self.instrument.sample(&self.params);
        self.release_wait = self.release_wait.saturating_sub(1);
        if self.vowel_ramp > 0 {
            self.vowel_ramp -= 1;
            self.params[0] = 0.54 * (1. - f64::from(self.vowel_ramp) / f64::from(SAMPLE_RATE / 3));
        }
        if self.glide == 0 && self.release_wait == 0 && self.ticket != 0 && audible(sample) {
            self.arrival
                .store(std::mem::take(&mut self.ticket), Release);
        }
        sample
    }
}

fn audible(frame: Frame) -> bool {
    frame[0].abs().max(frame[1].abs()) > 0.0003
}

enum AuditionSound {
    Bowl(Box<BowlVoice>),
    Wave(Arc<[Frame]>),
    Strike(Arc<[Frame]>, u64, bool),
    Take(Arc<PreparedTake>),
    Seamless(Arc<[Frame]>),
}

impl AuditionSound {
    fn len(&self) -> usize {
        match self {
            Self::Wave(w) | Self::Seamless(w) | Self::Strike(w, ..) => w.len(),
            Self::Take(t) => t.len(),
            Self::Bowl(_) => usize::MAX,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ListenReceipt {
    Rendered(u64),
    Audible(u64),
    Voice(u64),
}

impl ListenReceipt {
    pub fn tag(self) -> u64 {
        match self {
            Self::Rendered(tag) | Self::Audible(tag) | Self::Voice(tag) => tag,
        }
    }
}

#[derive(Clone, Copy)]
enum SwapMode {
    Edit,
    Detach,
    Comparison {
        frame: u64,
        receipt: Option<ListenReceipt>,
    },
}

enum SeekTarget {
    Frame(u64),
    Beat(f64),
}

enum Command {
    Bowl(BowlEvent),
    SetListenMode(crate::ListenMode),
    Glimpse {
        owner: FxOwner,
        fx_index: usize,
        duration_frames: u32,
        hold: bool,
    },
    HoldGlimpse(bool),
    CancelGlimpse,
    Running {
        on: bool,
        listen: Option<(u64, Option<ListenReceipt>)>,
    },
    Panic,
    Seek(u64, SeekTarget),
    Loop(u64, Option<Box<LoopPlan>>),
    Note(u64, usize, u8, LiveNoteTuning, Option<f64>),
    Light(f64),
    Sustain {
        generation: u64,
        track: usize,
        down: bool,
    },
    PitchBend {
        generation: u64,
        track: usize,
        semitones: f64,
    },
    Stone {
        generation: u64,
        track: usize,
        x: f32,
        y: f32,
        velocity: f32,
    },
    Swap(Box<Deck>, SwapMode),
    JourneyEcho(Option<AuditionSound>, u64),
    DetachBed,
    ResetProject,
    Audition {
        lane: usize,
        sound: Option<AuditionSound>,
        repeat: bool,
        fade_in: u32,
        pair_tag: u64,
    },
    Monitor(Option<Consumer<Frame>>),
}

#[derive(Default)]
struct AuditionVoice {
    sound: Option<AuditionSound>,
    cursor: usize,
    repeat: bool,
    fade_in: u32,
    fade_age: u32,
    span: usize,
    pair_tag: u64,
    cut: Declick,
}

impl AuditionVoice {
    fn next(&mut self) -> Frame {
        let sample = self.sound.as_mut().map_or([0.; 2], |frames| {
            if self.cursor >= frames.len() {
                return [0.; 2];
            }
            let sample = match frames {
                AuditionSound::Wave(w) | AuditionSound::Seamless(w) => {
                    w.get(self.cursor).copied().unwrap_or_default()
                }
                AuditionSound::Strike(w, _, _) => w[self.cursor],
                AuditionSound::Bowl(b) => b.sample(),
                AuditionSound::Take(t) => t.sample(self.cursor, &mut self.span),
            };
            let edge = if matches!(frames, AuditionSound::Seamless(_)) {
                1.
            } else {
                fade((frames.len() - self.cursor) as f64, EDGE as f64)
            };
            let gain = if self.pair_tag == 0 { 0.5 } else { 1.0 } * edge;
            let gain = if self.fade_age < self.fade_in {
                let attack = fade(f64::from(self.fade_age), f64::from(self.fade_in));
                self.fade_age += 1;
                gain * attack
            } else {
                gain
            };
            self.cursor += 1;
            if self.repeat && self.cursor == frames.len() {
                self.cursor = 0;
            }
            sample.map(|x| x * gain)
        });
        self.cut.process(sample)
    }
}

const PREVIEW_LANE: usize = 0;
const CONTACT_LANE: usize = 1;
const BED_CROSSFADE: u32 = SAMPLE_RATE / 5;

#[derive(Default)]
struct BedTransition {
    outgoing: AuditionVoice,
    remaining: u32,
    cut: Declick,
}

impl BedTransition {
    fn next(&mut self, incoming: Frame) -> Frame {
        let mixed = if self.remaining > 0 {
            let from = fade(f64::from(self.remaining), f64::from(BED_CROSSFADE));
            self.remaining -= 1;
            let old = self.outgoing.next();
            std::array::from_fn(|c| old[c] * from + incoming[c] * (1. - from))
        } else {
            incoming
        };
        self.cut.process(mixed)
    }

    fn interrupt(&mut self) {
        if self.remaining > 0 {
            self.cut.start(EDGE);
            self.remaining = 0;
        }
    }
}

struct PlayingGlimpse {
    owner: FxOwner,
    ticket: usize,
    return_to: Option<u64>,
}

const JOURNEY_RELEASE: u32 = SAMPLE_RATE * 18 / 10;

#[derive(Default)]
struct JourneyEcho {
    voice: AuditionVoice,
    started: bool,
    quiet: u32,
    ticket: u64,
}

impl JourneyEcho {
    fn mix(&mut self, frame: &mut Frame, heard: &AtomicU64) {
        if self.ticket == 0 {
            return;
        }
        if !self.started {
            self.quiet = if audible(*frame) { 0 } else { self.quiet + 1 };
            if self.quiet < SAMPLE_RATE / 3 {
                return;
            }
            self.started = true;
            self.quiet = 0;
        }
        let echo = self.voice.next();
        for c in 0..2 {
            frame[c] += 0.54 * echo[c];
        }
        if self
            .voice
            .sound
            .as_ref()
            .is_some_and(|s| self.voice.cursor >= s.len())
        {
            self.quiet = if audible(*frame) { 0 } else { self.quiet + 1 };
            if self.quiet >= SAMPLE_RATE * 3 {
                heard.store(std::mem::take(&mut self.ticket), Release);
            }
        }
    }
}

struct TransportClock {
    frame: AtomicU64,
    tempo: AtomicU64,
    revision: AtomicU64,
}

impl TransportClock {
    fn new(engine: &Engine) -> Self {
        Self {
            frame: AtomicU64::new(engine.position()),
            tempo: AtomicU64::new(engine.tempo_bpm().to_bits()),
            revision: AtomicU64::new(0),
        }
    }

    fn install(&self, engine: &Engine) {
        let version = self.revision.load(Relaxed);
        self.revision.store(version.wrapping_add(1), Relaxed);
        fence(Release);
        self.frame.store(engine.position(), Relaxed);
        self.tempo.store(engine.tempo_bpm().to_bits(), Relaxed);
        self.revision.store(version.wrapping_add(2), Release);
    }

    fn beat(&self) -> f64 {
        loop {
            let version = self.revision.load(Acquire);
            let frame = self.frame.load(Relaxed);
            let tempo = f64::from_bits(self.tempo.load(Relaxed));
            fence(Acquire);
            if version.is_multiple_of(2) && version == self.revision.load(Relaxed) {
                return frame as f64 * tempo / (60. * f64::from(SAMPLE_RATE));
            }
        }
    }
}

struct Player {
    echo: JourneyEcho,
    journey_arrival: Arc<AtomicU64>,
    played_strike: Producer<Arc<[Frame]>>,
    journey_bed: AuditionVoice,
    journey_blend: BedTransition,
    journey_graph_cut: Declick,
    journey_cut: Declick,
    journey_deck: Option<Box<Deck>>,
    journey_remaining: u32,
    glimpse: Option<PlayingGlimpse>,
    glimpse_done: Arc<AtomicUsize>,
    pair_done: Arc<AtomicU64>,
    requested_pair: Arc<AtomicU64>,
    listen_receipt: Option<ListenReceipt>,
    rendered_listen: Arc<AtomicU64>,
    current: Box<Deck>,
    cut: Declick,
    fade_engine_resume: bool,
    commands: Consumer<Command>,
    panic_pending: Arc<AtomicBool>,
    panic_through: Arc<AtomicUsize>,
    processed: usize,
    panic_boundary: Option<usize>,
    retired: Producer<Box<Deck>>,
    retired_loops: Producer<Box<LoopPlan>>,
    retired_sounds: Producer<AuditionSound>,
    retired_monitors: Producer<Consumer<Frame>>,
    auditions: [AuditionVoice; 2],
    bed_transition: BedTransition,
    monitor_rx: Option<Consumer<Frame>>,
    monitor_enabled: Arc<AtomicBool>,
    monitor_gain: Arc<AtomicU32>,
    remainder: Arc<RemainderTape>,
    kala: Arc<KalaSlot>,
    field_telemetry: Arc<[AtomicU32; 6]>,
    clock: Arc<TransportClock>,
    running: bool,
    visuals: VisualWriter,
}
impl Player {
    fn finish_glimpse(&mut self) {
        if let Some(ear) = self.glimpse.take() {
            self.current.engine.clear_ear(ear.owner);
            if let Some(cue) = ear.return_to {
                self.running = false;
                self.current.engine.silence_sequence();
                self.current.engine.seek(cue, false, TRANSITION);
            }
            self.glimpse_done.store(ear.ticket, Release);
        }
    }

    fn panic(&mut self) {
        self.journey_cut.start(EDGE);
        self.journey_remaining = 0;
        self.reset_project();
    }

    fn reset_project(&mut self) {
        if self.echo.ticket != 0 {
            self.journey_cut.start(EDGE);
        }
        self.echo.ticket = 0;
        self.listen_receipt = None;
        self.finish_glimpse();
        self.running = false;
        self.visuals.clear();
        self.current.engine.panic_silence();
        self.bed_transition.interrupt();
        self.cut = Declick::default();
        for voice in &mut self.auditions {
            voice.cut.start(EDGE);
            voice.cursor = usize::MAX;
            voice.pair_tag = 0;
        }
        self.monitor_enabled.store(false, Relaxed);
    }

    fn start_transport(&mut self) {
        let preview = &mut self.auditions[PREVIEW_LANE];
        self.bed_transition.interrupt();
        if preview.repeat {
            preview.cut.start(EDGE);
            preview.cursor = usize::MAX;
        }
        self.running = true;
    }

    fn commands(&mut self) {
        if self.panic_pending.swap(false, AcqRel) {
            let boundary = self.panic_through.load(Relaxed);
            let remaining = boundary.wrapping_sub(self.processed);
            // If the boundary passed, the queue nudge already applied Panic.
            if remaining <= COMMANDS {
                self.panic();
                self.panic_boundary = (remaining != 0).then_some(boundary);
            }
        }
        if self.journey_remaining == 0 {
            if !self.retired.is_full()
                && let Some(deck) = self.journey_deck.take()
            {
                let _ = self.retired.push(deck);
            }
            for sound in [
                &mut self.journey_bed.sound,
                &mut self.journey_blend.outgoing.sound,
            ] {
                if !self.retired_sounds.is_full()
                    && let Some(sound) = sound.take()
                {
                    let _ = self.retired_sounds.push(sound);
                }
            }
        }
        if self.echo.ticket == 0
            && !self.retired_sounds.is_full()
            && let Some(sound) = self.echo.voice.sound.take()
        {
            let _ = self.retired_sounds.push(sound);
        }
        let start = self.processed;
        for _ in 0..self.commands.slots() {
            // This callback is the sole retirement producer. Once a free slot
            // has been observed, the control thread can only make more room.
            if self.retired.is_full() && matches!(self.commands.peek(), Ok(Command::Swap(..))) {
                break;
            }
            if self.retired_loops.is_full()
                && let Ok(Command::Loop(generation, plan)) = self.commands.peek()
            {
                let retiring = if *generation == self.current.generation {
                    self.current.loop_plan.is_some()
                } else {
                    plan.is_some()
                };
                if retiring {
                    break;
                }
            }
            if self.retired_sounds.is_full()
                && matches!(self.commands.peek(),
                Ok(Command::Audition { lane, .. }) if self.auditions[*lane].sound.is_some())
            {
                break;
            }
            if self.echo.voice.sound.is_some()
                && self.retired_sounds.is_full()
                && matches!(self.commands.peek(), Ok(Command::JourneyEcho(..)))
            {
                break;
            }
            if self.monitor_rx.is_some()
                && self.retired_monitors.is_full()
                && matches!(self.commands.peek(), Ok(Command::Monitor(_)))
            {
                break;
            }
            let Ok(command) = self.commands.pop() else {
                break;
            };
            match command {
                Command::Glimpse {
                    owner,
                    fx_index,
                    duration_frames,
                    hold,
                } => {
                    self.listen_receipt = None;
                    if self.glimpse.is_some() {
                        self.cut.start(TRANSITION);
                    }
                    self.finish_glimpse();
                    let ticket = self.processed.wrapping_add(1);
                    if self
                        .current
                        .engine
                        .begin_ear(owner, fx_index, duration_frames, hold)
                    {
                        self.bed_transition.interrupt();
                        for voice in &mut self.auditions {
                            voice.cut.start(EDGE);
                            voice.cursor = usize::MAX;
                            voice.pair_tag = 0;
                        }
                        let return_to = (!self.running).then(|| self.current.engine.position());
                        if let Some(cue) = return_to {
                            self.current.engine.seek(cue, true, TRANSITION);
                            self.cut.start(TRANSITION);
                            self.running = true;
                        }
                        self.glimpse = Some(PlayingGlimpse {
                            owner,
                            ticket,
                            return_to,
                        });
                    } else {
                        self.glimpse_done.store(ticket, Release);
                    }
                }
                Command::HoldGlimpse(hold) => {
                    if let Some(ear) = &self.glimpse {
                        self.current.engine.hold_ear(ear.owner, hold);
                    }
                }
                Command::CancelGlimpse => {
                    if self.glimpse.is_some() {
                        self.cut.start(TRANSITION);
                        self.finish_glimpse();
                    }
                }
                Command::Panic => {
                    // A request can arrive after the block's flag check.
                    if self.panic_pending.load(Relaxed) {
                        self.panic();
                    }
                }
                Command::Running { on, listen } => {
                    self.finish_glimpse();
                    self.listen_receipt = listen.and_then(|(_, receipt)| receipt);
                    if matches!(
                        self.listen_receipt,
                        Some(ListenReceipt::Audible(_) | ListenReceipt::Voice(_))
                    ) {
                        self.current.engine.panic_silence();
                    }
                    if !on && self.running {
                        self.current.engine.silence_sequence();
                    }
                    if on && (!self.running || listen.is_some()) {
                        let pos =
                            listen.map_or_else(|| self.current.engine.position(), |(pos, _)| pos);
                        self.current.engine.seek(pos, true, TRANSITION);
                        self.start_transport();
                    }
                    self.running = on;
                }
                // A revoked swap invalidates track indices, but releases still
                // belong to voices on the sounding deck.
                Command::Note(generation, _, pitch, tuning, velocity)
                    if generation != self.current.generation
                        && velocity.is_none_or(|v| v <= 0.) =>
                {
                    let engine = &mut self.current.engine;
                    for track in 0..engine.track_names().len() {
                        engine.note(track, pitch, tuning, None);
                    }
                }
                Command::Sustain {
                    generation,
                    down: false,
                    ..
                } if generation != self.current.generation => {
                    let engine = &mut self.current.engine;
                    for track in 0..engine.track_names().len() {
                        engine.sustain(track, false);
                    }
                }
                Command::Seek(generation, _)
                | Command::Note(generation, ..)
                | Command::Sustain { generation, .. }
                | Command::PitchBend { generation, .. }
                | Command::Stone { generation, .. }
                    if generation != self.current.generation => {}
                Command::Seek(_, target) => {
                    let pos = match target {
                        SeekTarget::Frame(frame) => frame,
                        SeekTarget::Beat(beat) => {
                            let tempo = f64::from_bits(self.clock.tempo.load(Relaxed));
                            crate::engine::frame_at(beat, tempo).min(MAX_FRAME)
                        }
                    };
                    self.listen_receipt = None;
                    if let Some(ear) = &mut self.glimpse
                        && ear.return_to.is_some()
                    {
                        ear.return_to = Some(pos);
                    }
                    self.current.engine.seek(pos, self.running, TRANSITION);
                }
                Command::Loop(generation, plan) if generation != self.current.generation => {
                    if let Some(plan) = plan {
                        let _ = self.retired_loops.push(plan);
                    }
                }
                Command::Loop(_, plan) => {
                    let end = plan.as_ref().map_or(u64::MAX, |plan| plan.range.end);
                    self.current.engine.restore_loop_events(end);
                    if let Some(old) = std::mem::replace(&mut self.current.loop_plan, plan) {
                        let _ = self.retired_loops.push(old);
                    }
                }
                Command::Bowl(event) => {
                    let voice = &mut self.auditions[PREVIEW_LANE];
                    if voice.cursor != usize::MAX
                        && let Some(AuditionSound::Bowl(b)) = &mut voice.sound
                    {
                        b.gesture(event);
                    }
                }
                Command::Note(_, i, p, c, v) => self.current.engine.note(i, p, c, v),
                Command::SetListenMode(mode) => self.current.engine.listen_mode = mode,
                Command::Light(light) => self.current.engine.light(light),
                Command::Sustain { track, down, .. } => self.current.engine.sustain(track, down),
                Command::PitchBend {
                    track, semitones, ..
                } => self.current.engine.pitch_bend(track, semitones),
                Command::Stone {
                    track,
                    x,
                    y,
                    velocity,
                    ..
                } => self.current.engine.drop_stone(track, x, y, velocity),
                Command::Audition {
                    lane,
                    sound,
                    repeat,
                    fade_in,
                    pair_tag,
                } => {
                    if sound.is_some() && self.glimpse.is_some() {
                        self.cut.start(TRANSITION);
                        self.finish_glimpse();
                    }
                    if pair_tag != 0 && matches!(sound, Some(AuditionSound::Wave(_))) {
                        self.journey_remaining = 0;
                        self.echo.ticket = 0;
                        let contact = &mut self.auditions[CONTACT_LANE];
                        contact.cursor = usize::MAX;
                        contact.cut.start(EDGE);
                    }
                    let voice = &mut self.auditions[lane];
                    if voice.pair_tag != 0 || pair_tag != 0 {
                        self.cut.start(EDGE);
                    }
                    let crossfade = matches!(sound, Some(AuditionSound::Seamless(_)))
                        && matches!(&voice.sound, Some(AuditionSound::Seamless(w)) if voice.cursor < w.len());
                    if lane == PREVIEW_LANE {
                        self.bed_transition.interrupt();
                    }
                    if crossfade {
                        // Reuse two fixed voices. The displaced tail retires on the control thread.
                        std::mem::swap(voice, &mut self.bed_transition.outgoing);
                        self.bed_transition.remaining = BED_CROSSFADE;
                    }
                    voice.pair_tag = pair_tag;
                    if let Some(previous) = std::mem::replace(&mut voice.sound, sound) {
                        let _ = self.retired_sounds.push(previous);
                    }
                    voice.cut.start(EDGE);
                    voice.cursor = if repeat && self.running {
                        usize::MAX
                    } else {
                        0
                    };
                    voice.repeat = repeat;
                    voice.fade_in = if crossfade { 0 } else { fade_in };
                    voice.fade_age = 0;
                    voice.span = 0;
                }
                Command::Monitor(rx) => {
                    if let Some(previous) = self.monitor_rx.take() {
                        let _ = self.retired_monitors.push(previous);
                    }
                    self.monitor_rx = rx;
                }
                Command::JourneyEcho(sound, ticket) => {
                    if let Some(old) = self.echo.voice.sound.take() {
                        let _ = self.retired_sounds.push(old);
                    }
                    self.echo = JourneyEcho {
                        ticket,
                        voice: AuditionVoice {
                            sound,
                            ..Default::default()
                        },
                        ..Default::default()
                    };
                }
                Command::DetachBed => {
                    let voice = &mut self.auditions[PREVIEW_LANE];
                    if voice.sound.is_some()
                        && self.journey_bed.sound.is_none()
                        && self.journey_blend.outgoing.sound.is_none()
                    {
                        self.fade_engine_resume = true;
                        self.journey_bed = std::mem::take(voice);
                        self.journey_blend = std::mem::take(&mut self.bed_transition);
                        self.journey_remaining = JOURNEY_RELEASE;
                    }
                }
                Command::ResetProject => self.reset_project(),
                Command::Swap(next, mode)
                    if next
                        .current
                        .as_ref()
                        .is_some_and(|current| !current.accepts(mode)) =>
                {
                    // Retire the graph with its validity flag, even if it is the last owner.
                    let _ = self.retired.push(next);
                }
                Command::Swap(mut next, mode) => {
                    let handoff = matches!(mode, SwapMode::Detach)
                        && self.running
                        && self.journey_deck.is_none();
                    self.listen_receipt = None;
                    let prepositioned = matches!(
                        mode,
                        SwapMode::Comparison {
                            receipt: Some(_),
                            ..
                        }
                    );
                    if prepositioned {
                        self.finish_glimpse();
                    }
                    let previous = &mut self.current.engine;
                    let ratio = previous.tempo_bpm() / next.engine.tempo_bpm();
                    let remap = |frame| remap_frame(frame, ratio);
                    let target = remap(previous.position());
                    if let Some((_, edit)) = next
                        .edit
                        .as_ref()
                        .filter(|(generation, _)| *generation == self.current.generation)
                    {
                        next.engine.apply_edit(previous, edit, target, self.running);
                        if edit.discontinuity {
                            self.cut.start(TRANSITION);
                        }
                    } else {
                        if !prepositioned {
                            next.engine.seek(target, self.running, TRANSITION);
                        }
                        if !handoff {
                            self.cut.start(TRANSITION);
                        }
                    }
                    next.engine.clear_peaks();
                    let old_gen = self.current.kala_gen;
                    let new_gen = next.kala_gen;
                    let old = std::mem::replace(&mut self.current, next);
                    if new_gen != old_gen {
                        self.kala.clear();
                    }
                    if let Some(ear) = &mut self.glimpse {
                        ear.return_to = ear.return_to.map(remap);
                        if let Some(owner) = self.current.engine.inherited_ear_owner() {
                            ear.owner = owner;
                        } else {
                            self.finish_glimpse();
                        }
                    }
                    if let SwapMode::Comparison { frame, receipt } = mode {
                        if receipt.is_none() {
                            self.finish_glimpse();
                            self.current.engine.seek(frame, true, TRANSITION);
                        }
                        self.listen_receipt = receipt;
                        self.start_transport();
                    }
                    self.clock.install(&self.current.engine);
                    if handoff {
                        self.journey_graph_cut = std::mem::take(&mut self.cut);
                        self.journey_deck = Some(old);
                        self.journey_remaining = JOURNEY_RELEASE;
                        self.running = false;
                    } else {
                        let _ = self.retired.push(old);
                    }
                }
            }
            self.processed = self.processed.wrapping_add(1);
            if self.panic_boundary == Some(self.processed) {
                self.panic_boundary = None;
                self.panic();
            }
        }
        let voice = &mut self.auditions[PREVIEW_LANE];
        if voice.pair_tag != 0 && voice.pair_tag != self.requested_pair.load(Acquire) {
            voice.cursor = usize::MAX;
            voice.pair_tag = 0;
            voice.cut.start(EDGE);
            self.cut.start(EDGE);
        }
        // A blocked retirement can leave older commands queued for another
        // block. Keep them from restarting voices before the panic boundary.
        if self.panic_boundary.is_some() && self.processed != start {
            self.panic();
        }
        let preview = &mut self.auditions[PREVIEW_LANE];
        // The cut retains the final sample. Retry retirement on the next block if full.
        if preview.cursor == usize::MAX
            && matches!(preview.sound, Some(AuditionSound::Bowl(_)))
            && !self.retired_sounds.is_full()
            && let Some(sound) = preview.sound.take()
        {
            let _ = self.retired_sounds.push(sound);
        }
    }

    fn render(&mut self, mut frames: &mut [Frame]) {
        while !frames.is_empty() {
            self.commands();
            let mut n = frames.len().min(BLOCK).min(self.visuals.until_publish());
            let engine = &mut self.current.engine;
            if let Some(ear) = &self.glimpse {
                n = n.min(engine.ear_remaining(ear.owner).max(1) as usize);
            }
            if self.running
                && let Some(plan) = &self.current.loop_plan
            {
                if engine.position() >= plan.range.end {
                    engine.wrap_loop(plan);
                }
                n = n.min((plan.range.end - engine.position()).min(BLOCK as u64) as usize);
            }
            let preview = &self.auditions[PREVIEW_LANE];
            let arrangement_audible = preview.pair_tag == 0;
            let exclusive_pcm =
                !arrangement_audible && matches!(preview.sound, Some(AuditionSound::Wave(_)));
            let (block, rest) = frames.split_at_mut(n);
            self.visuals.arm(engine, self.current.generation as u32);
            if exclusive_pcm {
                self.fade_engine_resume = true;
                block.fill([0.; 2]);
            } else {
                if std::mem::take(&mut self.fade_engine_resume) {
                    self.cut.start(EDGE);
                }
                engine.render_transport(block, self.running);
            }
            let mut heard_listen = false;
            let needs_audible = matches!(
                self.listen_receipt,
                Some(ListenReceipt::Audible(_) | ListenReceipt::Voice(_))
            );
            let mon_on =
                !exclusive_pcm && self.echo.ticket == 0 && self.monitor_enabled.load(Relaxed);
            let mon_gain = f32::from_bits(self.monitor_gain.load(Relaxed));
            if let Some(rx) = &mut self.monitor_rx {
                if !mon_on {
                    // Drain silently so enabling monitor later hears live audio, not stale samples.
                    let avail = rx.slots();
                    if avail > 0
                        && let Ok(chunk) = rx.read_chunk(avail)
                    {
                        chunk.commit_all();
                    }
                } else {
                    // Bound monitor latency if input clock slightly outpaces output.
                    let excess = rx.slots().saturating_sub(MONITOR_MAX_LAG);
                    if excess > 0
                        && let Ok(chunk) = rx.read_chunk(excess)
                    {
                        chunk.commit_all();
                    }
                }
            }
            let mut master = [0f32; 2];
            let mut master_rms_sq = [0f64; 2];
            let mut tail = [[0.; 2]; BLOCK];
            let tail_len = n.min(self.journey_remaining as usize);
            if tail_len > 0
                && let Some(deck) = &mut self.journey_deck
            {
                deck.engine.render_transport(&mut tail[..tail_len], true);
            }
            for (frame, old) in block.iter_mut().zip(tail) {
                let pair = self.auditions[PREVIEW_LANE].pair_tag;
                let [preview, contact] = self.auditions.each_mut().map(AuditionVoice::next);
                let preview = self.bed_transition.next(preview);
                let mon = if mon_on {
                    self.monitor_rx
                        .as_mut()
                        .and_then(|rx| rx.pop().ok())
                        .map_or([0.; 2], |f| [f[0] * mon_gain, f[1] * mon_gain])
                } else {
                    [0.; 2]
                };
                let arrangement = *frame;
                let signal = self
                    .cut
                    .process(if pair != 0 { [0.; 2] } else { arrangement });
                if pair != 0 {
                    let voice = &mut self.auditions[PREVIEW_LANE];
                    if voice.sound.as_ref().is_none_or(|s| voice.cursor >= s.len()) {
                        self.pair_done.store(pair, Release);
                        voice.pair_tag = 0;
                        if !exclusive_pcm {
                            self.cut.start(EDGE);
                        }
                    }
                }
                let mut mixed: Frame =
                    std::array::from_fn(|c| signal[c] + preview[c] + contact[c] + mon[c]);
                let mut journey_tail = [0.; 2];
                if self.journey_remaining > 0 {
                    let gain = fade(
                        f64::from(self.journey_remaining),
                        f64::from(JOURNEY_RELEASE),
                    );
                    self.journey_remaining -= 1;
                    let bed = self.journey_blend.next(self.journey_bed.next());
                    let old = self.journey_graph_cut.process(old);
                    for c in 0..2 {
                        journey_tail[c] += (old[c] + bed[c]) * gain;
                    }
                }
                let echo_before = [mixed[0] + journey_tail[0], mixed[1] + journey_tail[1]];
                let mut echo_frame = echo_before;
                self.echo.mix(&mut echo_frame, &self.journey_arrival);
                for c in 0..2 {
                    journey_tail[c] += echo_frame[c] - echo_before[c];
                }
                let journey_tail = self.journey_cut.process(journey_tail);
                for c in 0..2 {
                    mixed[c] += journey_tail[c];
                }
                for c in 0..2 {
                    master[c] = master[c].max(mixed[c].abs());
                    master_rms_sq[c] += f64::from(mixed[c]) * f64::from(mixed[c]);
                }
                let out = safety(mixed);
                *frame = out;
                heard_listen |= needs_audible
                    && pair == 0
                    && audible(arrangement)
                    && audible(signal)
                    && audible(out);
                let voice = &mut self.auditions[PREVIEW_LANE];
                if let Some(AuditionSound::Strike(pcm, tag, capture)) = &mut voice.sound
                    && *tag != 0
                    && pcm
                        .get(voice.cursor.saturating_sub(1))
                        .copied()
                        .is_some_and(audible)
                    && audible(preview)
                    && audible(out)
                {
                    if *capture && !self.played_strike.is_full() {
                        // The sole producer moves a ref into the preallocated handoff.
                        let _ = self.played_strike.push(pcm.clone());
                    }
                    self.journey_arrival.store(std::mem::take(tag), Release);
                }
                self.remainder.push(out);
                self.visuals.observe(out, preview, contact);
            }
            self.visuals.publish_if_due(
                &mut self.current.engine,
                self.current.generation as u32,
                self.running,
                arrangement_audible,
                |state| {
                    let preview = &self.auditions[PREVIEW_LANE];
                    if preview.cursor != usize::MAX
                        && let Some(AuditionSound::Bowl(b)) = &preview.sound
                    {
                        b.instrument.probe(state);
                    }
                },
            );
            self.current.publish(master, master_rms_sq, block.len());
            let ft = self.current.engine.field_telemetry();
            let vals = [
                ft.flux,
                ft.predictability,
                ft.pause_depth,
                ft.chaos_pull,
                ft.phase_x,
                ft.phase_y,
            ];
            for (slot, v) in self.field_telemetry.iter().zip(vals) {
                slot.store(v.to_bits(), Relaxed);
            }
            let watch = self.kala.watch.load(Relaxed);
            if let Some(snapshot) = watch
                .checked_sub(1)
                .and_then(|i| self.current.engine.kala_snapshot(i as usize))
            {
                self.kala
                    .write(kala_tag(self.current.kala_gen, watch), &snapshot);
            } else {
                self.kala.clear();
            }
            if self.running
                && let Some(plan) = &self.current.loop_plan
                && self.current.engine.position() == plan.range.end
            {
                self.current.engine.wrap_loop(plan);
            }
            if self
                .glimpse
                .as_ref()
                .is_some_and(|ear| self.current.engine.ear_remaining(ear.owner) == 0)
            {
                self.finish_glimpse();
            }
            self.clock
                .frame
                .store(self.current.engine.position(), Relaxed);
            if let Some(receipt) = self.listen_receipt
                && (!needs_audible || heard_listen)
            {
                self.listen_receipt = None;
                self.rendered_listen.store(receipt.tag(), Release);
            }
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
    played_strike: Consumer<Arc<[Frame]>>,
    journey_arrival: Arc<AtomicU64>,
    glimpse_done: Arc<AtomicUsize>,
    pair_done: Arc<AtomicU64>,
    requested_pair: Arc<AtomicU64>,
    rendered_listen: Arc<AtomicU64>,
    commands: Producer<Command>,
    panic_pending: Arc<AtomicBool>,
    panic_through: Arc<AtomicUsize>,
    submitted: usize,
    retired: Consumer<Box<Deck>>,
    retired_loops: Consumer<Box<LoopPlan>>,
    retired_sounds: Consumer<AuditionSound>,
    retired_monitors: Consumer<Consumer<Frame>>,
    clock: Arc<TransportClock>,
    tracks: Vec<(String, bool, bool)>,
    visuals: VisualReader,
    generation: u64,
    kala_gen: u32,
    returns: Vec<String>,
    layout: Arc<EditLayout>,
    range: Option<Range<u64>>,
    meters: Meters,
    fx_gr: FxGrMeters,
    fx_gr_map: Vec<(FxOwner, String)>,
    monitor_enabled: Arc<AtomicBool>,
    monitor_gain: Arc<AtomicU32>,
    remainder: Arc<RemainderTape>,
    kala: Arc<KalaSlot>,
    field_telemetry: Arc<[AtomicU32; 6]>,
    counters: Arc<device::Counters>,
    quit: Arc<AtomicBool>,
    hardware: Option<device::Hardware>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Live {
    /// The project installed by the latest prepared swap, including an auditioned proposal.
    pub fn project(&self) -> &crate::Project {
        self.layout.project()
    }

    pub fn null(mut engine: Engine) -> (Self, NullOutput) {
        engine.silence_sequence();
        engine.clear_peaks();
        let fx_gr_map: Vec<_> = engine
            .fx_gr_descriptors()
            .iter()
            .map(|(o, n, _)| (*o, n.clone()))
            .collect();
        let deck = Deck::new(engine, 1, 1);
        let (visuals, visual_writer) = visual_buffer();
        let tracks = Self::tracks(&deck.engine);
        let clock = Arc::new(TransportClock::new(&deck.engine));
        let (commands, rx) = RingBuffer::new(COMMANDS);
        let panic_pending = Arc::new(AtomicBool::new(false));
        let panic_through = Arc::new(AtomicUsize::new(0));
        let (tx, retired) = RingBuffer::new(COMMANDS + 2);
        let (loop_tx, retired_loops) = RingBuffer::new(COMMANDS);
        let (sound_tx, retired_sounds) = RingBuffer::new(COMMANDS);
        let (mon_tx, retired_monitors) = RingBuffer::new(COMMANDS);
        let monitor_enabled = Arc::new(AtomicBool::new(false));
        let monitor_gain = Arc::new(AtomicU32::new(1.0f32.to_bits()));
        let remainder = Arc::new(RemainderTape::new());
        let kala = Arc::new(KalaSlot::new());
        let field_telemetry: Arc<[AtomicU32; 6]> =
            Arc::new(std::array::from_fn(|_| AtomicU32::new(0)));
        let requested_pair = Arc::new(AtomicU64::new(0));
        let pair_done = Arc::new(AtomicU64::new(0));
        let glimpse_done = Arc::new(AtomicUsize::new(0));
        let rendered_listen = Arc::new(AtomicU64::new(0));
        let journey_arrival = Arc::new(AtomicU64::new(0));
        let (strike_tx, played_strike) = RingBuffer::new(1);
        let live = Self {
            played_strike,
            journey_arrival: journey_arrival.clone(),
            glimpse_done: glimpse_done.clone(),
            pair_done: pair_done.clone(),
            requested_pair: requested_pair.clone(),
            rendered_listen: rendered_listen.clone(),
            commands,
            panic_pending: panic_pending.clone(),
            panic_through: panic_through.clone(),
            submitted: 0,
            retired,
            retired_loops,
            retired_sounds,
            retired_monitors,
            clock: clock.clone(),
            tracks,
            kala_gen: 1,
            visuals,
            generation: 1,
            returns: deck.engine.return_meters().0.to_vec(),
            layout: deck.engine.layout(),
            range: None,
            meters: deck.meters.clone(),
            fx_gr: deck.fx_gr.clone(),
            fx_gr_map,
            monitor_enabled: monitor_enabled.clone(),
            monitor_gain: monitor_gain.clone(),
            remainder: remainder.clone(),
            kala: kala.clone(),
            field_telemetry: field_telemetry.clone(),
            counters: Default::default(),
            quit: Default::default(),
            hardware: None,
            thread: None,
        };
        let player = Player {
            journey_arrival,
            played_strike: strike_tx,
            echo: Default::default(),
            journey_bed: Default::default(),
            journey_blend: Default::default(),
            journey_graph_cut: Default::default(),
            journey_cut: Default::default(),
            journey_remaining: 0,
            journey_deck: None,
            glimpse_done,
            pair_done,
            requested_pair,
            rendered_listen,
            listen_receipt: None,
            glimpse: None,
            current: deck,
            cut: Default::default(),
            fade_engine_resume: false,
            commands: rx,
            panic_pending,
            panic_through,
            processed: 0,
            panic_boundary: None,
            retired: tx,
            retired_loops: loop_tx,
            retired_sounds: sound_tx,
            retired_monitors: mon_tx,
            auditions: Default::default(),
            bed_transition: Default::default(),
            monitor_rx: None,
            monitor_enabled,
            monitor_gain,
            remainder,
            kala,
            field_telemetry,
            clock,
            running: false,
            visuals: visual_writer,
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
        Self::open_buffered_inner(engine, device, buffer, None)
    }

    /// Open a fresh engine and start a comparison at its cue.
    pub fn open_buffered_listen(
        engine: Engine,
        device: Option<&str>,
        buffer: Option<u32>,
        frame: u64,
        receipt: ListenReceipt,
    ) -> Result<Self, String> {
        Self::open_buffered_inner(engine, device, buffer, Some((frame, receipt)))
    }

    fn open_buffered_inner(
        engine: Engine,
        device: Option<&str>,
        buffer: Option<u32>,
        listen: Option<(u64, ListenReceipt)>,
    ) -> Result<Self, String> {
        let (mut live, mut output) = Self::null(engine);
        if let Some((frame, receipt)) = listen {
            Self::check_listen_frame(frame)?;
            output.0.current.engine.seek(frame, true, TRANSITION);
            output.0.listen_receipt = Some(receipt);
            output.0.start_transport();
        }
        if device == Some("null") {
            let quit = live.quit.clone();
            live.thread = Some(thread::spawn(move || {
                device::enable_ftz_daz();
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
            live.hardware = Some(device::Hardware::open(
                output.0,
                device,
                buffer,
                &live.counters,
            )?);
        }
        Ok(live)
    }
    fn tracks(engine: &Engine) -> Vec<(String, bool, bool)> {
        engine
            .track_names()
            .iter()
            .enumerate()
            .map(|(i, n)| (n.clone(), engine.playable(i), engine.is_kala(i)))
            .collect()
    }
    fn send(&mut self, c: Command) -> Result<(), String> {
        self.check()?;
        self.enqueue(c)
            .then_some(())
            .ok_or_else(|| "audio command queue is full".into())
    }
    fn enqueue(&mut self, command: Command) -> bool {
        if self.commands.push(command).is_ok() {
            self.submitted = self.submitted.wrapping_add(1);
            true
        } else {
            false
        }
    }
    /// Service device recovery and retire old projects on the control thread.
    pub fn check(&mut self) -> Result<(), String> {
        while self.retired.pop().is_ok() {}
        while self.retired_loops.pop().is_ok() {}
        while self.retired_sounds.pop().is_ok() {}
        while self.retired_monitors.pop().is_ok() {}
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

    /// Create a lock-free stereo input monitoring ring buffer wired into the live callback.
    /// Pass the returned producer to `Input::open_monitored`.
    pub fn attach_monitor(&mut self) -> Result<Producer<Frame>, String> {
        let (tx, rx) = RingBuffer::new(MONITOR_CAPACITY);
        self.send(Command::Monitor(Some(rx)))?;
        Ok(tx)
    }

    /// Disconnect live input monitoring passthrough.
    pub fn detach_monitor(&mut self) -> Result<(), String> {
        self.send(Command::Monitor(None))
    }

    pub fn set_monitor(&self, enabled: bool) {
        self.monitor_enabled.store(enabled, Relaxed);
    }

    pub fn monitor_enabled(&self) -> bool {
        self.monitor_enabled.load(Relaxed)
    }

    pub fn set_monitor_gain(&self, gain: f32) {
        let g = if gain.is_finite() {
            gain.clamp(0.0, 4.0)
        } else {
            1.0
        };
        self.monitor_gain.store(g.to_bits(), Relaxed);
    }

    pub fn monitor_gain(&self) -> f32 {
        f32::from_bits(self.monitor_gain.load(Relaxed))
    }

    /// Compare a warm insert against its latency-matched dry path. If stopped,
    /// temporarily run the arrangement and return to the cue on the audio clock.
    pub fn glimpse(
        &mut self,
        owner: ProbeOwner,
        fx_index: usize,
        duration_frames: u32,
        hold: bool,
    ) -> Result<usize, String> {
        self.send(Command::Glimpse {
            owner,
            fx_index,
            duration_frames,
            hold,
        })?;
        Ok(self.submitted)
    }

    pub fn hold_glimpse(&mut self, held: bool) -> Result<(), String> {
        self.send(Command::HoldGlimpse(held))
    }

    pub fn cancel_glimpse(&mut self) -> Result<(), String> {
        self.send(Command::CancelGlimpse)
    }

    pub fn glimpse_finished(&self, ticket: usize) -> bool {
        self.glimpse_done.load(Acquire) == ticket
    }

    pub fn play(&mut self) -> Result<(), String> {
        self.send(Command::Running {
            on: true,
            listen: None,
        })
    }
    pub fn stop(&mut self) -> Result<(), String> {
        self.send(Command::Running {
            on: false,
            listen: None,
        })
    }

    /// Start at the cue and acknowledge the requested evidence from the output callback.
    pub fn listen_from(
        &mut self,
        frame: u64,
        receipt: Option<ListenReceipt>,
    ) -> Result<(), String> {
        Self::check_listen_frame(frame)?;
        self.send(Command::Running {
            on: true,
            listen: Some((frame, receipt)),
        })
    }

    /// Install a fresh worker-prepared engine and start its tagged comparison atomically.
    pub fn swap_and_listen(
        &mut self,
        engine: Engine,
        frame: u64,
        receipt: ListenReceipt,
    ) -> Result<(), String> {
        self.swap_comparison(engine, frame, Some(receipt), None)
    }

    /// Swap and start a comparison only while its sender still wants to hear it.
    pub fn swap_and_listen_if_current(
        &mut self,
        engine: Engine,
        frame: u64,
        receipt: Option<ListenReceipt>,
        current: Arc<AtomicBool>,
    ) -> Result<(), String> {
        self.swap_comparison(engine, frame, receipt, Some(SwapGuard::Flag(current)))
    }

    /// Queue a revocable preview and, optionally, start its comparison from a cue.
    pub fn swap_proposal(
        &mut self,
        engine: Engine,
        listen: Option<(u64, Option<ListenReceipt>)>,
        token: Arc<ProposalToken>,
    ) -> Result<(), String> {
        let guard = Some(SwapGuard::Proposal(token));
        if let Some((frame, receipt)) = listen {
            self.swap_comparison(engine, frame, receipt, guard)
        } else {
            self.swap_inner(engine, SwapMode::Edit, guard)
        }
    }

    fn swap_comparison(
        &mut self,
        mut engine: Engine,
        frame: u64,
        receipt: Option<ListenReceipt>,
        current: Option<SwapGuard>,
    ) -> Result<(), String> {
        Self::check_listen_frame(frame)?;
        if receipt.is_some() {
            engine.seek(frame, true, TRANSITION);
        }
        self.swap_inner(engine, SwapMode::Comparison { frame, receipt }, current)
    }

    fn check_listen_frame(frame: u64) -> Result<(), String> {
        if frame > MAX_FRAME {
            return Err("seek must be below frame 2^53".into());
        }
        Ok(())
    }

    pub fn take_rendered_listen(&self) -> Option<u64> {
        let tag = self.rendered_listen.swap(0, AcqRel);
        (tag != 0).then_some(tag)
    }
    /// Stop transport, release every voice and discard all effect tails.
    pub fn panic(&mut self) -> Result<(), String> {
        self.panic_through.store(self.submitted, Relaxed);
        self.panic_pending.store(true, Release);
        self.check()?;
        self.enqueue(Command::Panic);
        Ok(())
    }
    /// Play a pre-matched structural comparison exclusively on the monitor while
    /// the transport retains its clock. Completion is acknowledged on its final sample.
    pub fn audition_pair(&mut self, tag: u64, frames: Arc<PreparedTake>) -> Result<(), String> {
        self.start_pair(tag, AuditionSound::Take(frames))
    }

    /// Play prerendered stereo PCM at full level while suspending the project DSP.
    pub fn audition_pcm_pair(&mut self, tag: u64, pcm: Arc<[Frame]>) -> Result<(), String> {
        self.start_pair(tag, AuditionSound::Wave(pcm))
    }

    fn start_pair(&mut self, tag: u64, sound: AuditionSound) -> Result<(), String> {
        self.requested_pair.store(tag, Release);
        self.send(Command::Audition {
            lane: PREVIEW_LANE,
            sound: Some(sound),
            repeat: false,
            fade_in: 0,
            pair_tag: tag,
        })
    }

    /// Revoke this worker result even if the command queue is full.
    pub fn cancel_pair(&self, tag: u64) {
        let _ = self
            .requested_pair
            .compare_exchange(tag, 0, AcqRel, Acquire);
    }

    pub fn take_finished_pair(&self) -> Option<u64> {
        let tag = self.pair_done.swap(0, AcqRel);
        (tag != 0).then_some(tag)
    }

    /// Play a sound at half amplitude without moving the transport.
    pub fn audition(&mut self, sound: Option<Arc<[Frame]>>) -> Result<(), String> {
        self.send(Command::Audition {
            lane: PREVIEW_LANE,
            pair_tag: 0,
            sound: sound.map(AuditionSound::Wave),
            repeat: false,
            fade_in: 0,
        })
    }

    /// Prepare a playable bowl on the control thread. The preview lane keeps its
    /// oscillator states across subsequent strikes, lifts and parameter changes.
    pub fn audition_bowl(&mut self, kind: SacredKind, values: &[f64]) -> Result<(), String> {
        let spec = crate::devices::spec(kind.id()).ok_or("Unknown bowl instrument")?;
        if values.len() != spec.params.len()
            || !values.iter().zip(spec.params).all(|(&v, p)| p.accepts(v))
        {
            return Err("Invalid bowl parameter block".into());
        }
        let voice = Box::new(BowlVoice {
            glide: 0,
            release_wait: 0,
            vowel_ramp: 0,
            ticket: 0,
            arrival: self.journey_arrival.clone(),
            instrument: SacredEngine::new(kind),
            params: values.into(),
            spec,
        });
        self.send(Command::Audition {
            lane: PREVIEW_LANE,
            pair_tag: 0,
            sound: Some(AuditionSound::Bowl(voice)),
            repeat: false,
            fade_in: 0,
        })
    }

    /// Play exactly the PCM kept for a struck bowl; the receipt is sample-clocked.
    pub fn journey_strike(
        &mut self,
        pcm: Arc<[Frame]>,
        ticket: u64,
        capture: bool,
    ) -> Result<(), String> {
        self.send(Command::Audition {
            lane: PREVIEW_LANE,
            repeat: false,
            fade_in: 0,
            pair_tag: 0,
            sound: Some(AuditionSound::Strike(pcm, ticket, capture)),
        })
    }

    pub fn take_played_journey_strike(&mut self) -> Option<Arc<[Frame]>> {
        self.played_strike.pop().ok()
    }

    pub fn take_journey_arrival(&self) -> Option<u64> {
        let ticket = self.journey_arrival.swap(0, AcqRel);
        (ticket != 0).then_some(ticket)
    }

    /// The callback listens for the previous release, plays the decoded wave once,
    /// and acknowledges three continuous seconds of actual output silence.
    pub fn journey_echo(&mut self, sound: Option<Arc<[Frame]>>, ticket: u64) -> Result<(), String> {
        self.send(Command::JourneyEcho(sound.map(AuditionSound::Wave), ticket))
    }

    pub fn play_bowl(&mut self, event: BowlEvent) -> Result<(), String> {
        self.send(Command::Bowl(event))
    }

    /// Repeat a preview at half amplitude while the transport is stopped.
    pub fn audition_loop(&mut self, sound: Arc<[Frame]>) -> Result<(), String> {
        self.audition_loop_with_attack(sound, 0)
    }

    /// The attack belongs to the voice and runs only once, across loop boundaries.
    pub fn audition_loop_with_attack(
        &mut self,
        sound: Arc<[Frame]>,
        fade_in: u32,
    ) -> Result<(), String> {
        self.send(Command::Audition {
            lane: PREVIEW_LANE,
            pair_tag: 0,
            sound: Some(AuditionSound::Wave(sound)),
            repeat: true,
            fade_in,
        })
    }

    /// Play a worker-prepared seamless bed. Its first entrance blooms for 1.5 s;
    /// changing beds crossfades the two moving waveforms for 200 ms.
    pub fn audition_prepared_loop(&mut self, sound: Arc<[Frame]>) -> Result<(), String> {
        self.send(Command::Audition {
            lane: PREVIEW_LANE,
            pair_tag: 0,
            sound: Some(AuditionSound::Seamless(sound)),
            repeat: true,
            fade_in: SAMPLE_RATE * 3 / 2,
        })
    }

    /// Add a short contact gesture without cutting the current audition.
    pub fn contact(&mut self, sound: Option<Arc<[Frame]>>) -> Result<(), String> {
        self.send(Command::Audition {
            lane: CONTACT_LANE,
            pair_tag: 0,
            sound: sound.map(AuditionSound::Wave),
            repeat: false,
            fade_in: 0,
        })
    }

    pub fn seek(&mut self, frame: u64) -> Result<(), String> {
        if frame > MAX_FRAME {
            return Err("seek must be below frame 2^53".into());
        }
        self.send(Command::Seek(self.generation, SeekTarget::Frame(frame)))
    }
    /// Resolve a musical cue against the sounding tempo after preceding swaps.
    pub fn seek_beat(&mut self, beat: f64) -> Result<(), String> {
        if !beat.is_finite() {
            return Err("seek beat must be finite".into());
        }
        self.send(Command::Seek(
            self.generation,
            SeekTarget::Beat(beat.max(0.)),
        ))
    }

    pub fn loop_range(&mut self, range: Option<Range<u64>>) -> Result<(), String> {
        if range
            .as_ref()
            .is_some_and(|r| r.start >= r.end || r.end > MAX_FRAME)
        {
            return Err("loop needs start < end below frame 2^53".into());
        }
        let plan = range.clone().map(|range| self.layout.prepare_loop(range));
        self.send(Command::Loop(self.generation, plan))?;
        self.range = range;
        Ok(())
    }
    /// File reloads use the same state-preserving path as interactive edits.
    pub fn swap_with_history(&mut self, engine: Engine) -> Result<(), String> {
        self.swap(engine)
    }

    /// Apply a prepared project at the current beat, retaining compatible DSP.
    pub fn swap(&mut self, engine: Engine) -> Result<(), String> {
        self.swap_inner(engine, SwapMode::Edit, None)
    }

    /// Install a paused comparison's full mix only while it is still selected.
    pub fn swap_if_current(
        &mut self,
        engine: Engine,
        current: Arc<AtomicBool>,
    ) -> Result<(), String> {
        self.swap_inner(engine, SwapMode::Edit, Some(SwapGuard::Flag(current)))
    }

    /// Detach the sounding preview at its exact sample position before the journey switch.
    pub fn journey_l_cut(&mut self, arrangement: bool) -> Result<(), String> {
        if arrangement {
            let blank =
                Engine::prepare(&crate::Project::default(), std::path::Path::new("."), None)?;
            self.swap_inner(blank, SwapMode::Detach, None)
        } else {
            self.send(Command::DetachBed)
        }
    }

    /// Reset the new project's voices, preserving a detached journey transition.
    pub fn reset_project(&mut self) -> Result<(), String> {
        self.send(Command::ResetProject)
    }

    fn swap_inner(
        &mut self,
        engine: Engine,
        mode: SwapMode,
        current: Option<SwapGuard>,
    ) -> Result<(), String> {
        let tracks = Self::tracks(&engine);
        let returns = engine.return_meters().0.to_vec();
        let layout = engine.layout();
        let fx_gr_map: Vec<_> = engine
            .fx_gr_descriptors()
            .iter()
            .map(|(o, n, _)| (*o, n.clone()))
            .collect();
        let kala_layout_changed = tracks.len() != self.tracks.len()
            || tracks
                .iter()
                .zip(&self.tracks)
                .any(|((n1, _, k1), (n2, _, k2))| n1 != n2 || k1 != k2);
        let next_gen = if kala_layout_changed {
            let g = self.kala_gen.wrapping_add(1);
            if g == 0 { 1 } else { g }
        } else {
            self.kala_gen
        };
        let generation = self.generation.wrapping_add(1);
        let mut deck = Deck::new(engine, next_gen, generation);
        deck.current = current;
        if matches!(
            mode,
            SwapMode::Edit | SwapMode::Comparison { receipt: None, .. }
        ) {
            // An edit prepared after a revoked comparison may target a graph the callback skipped.
            deck.edit = Some((self.generation, layout.edit_from(&self.layout)));
        }
        let range = self.range.as_ref().map(|range| {
            let ratio = self.layout.project().tempo_bpm / layout.project().tempo_bpm;
            let start = remap_frame(range.start, ratio).min(MAX_FRAME - 1);
            start..remap_frame(range.end, ratio).max(start + 1)
        });
        deck.loop_plan = range.clone().map(|range| layout.prepare_loop(range));
        let meters = deck.meters.clone();
        let fx_gr = deck.fx_gr.clone();
        self.send(Command::Swap(deck, mode))?;
        let old_slot = self.visuals.watched_slot();
        let watched = old_slot
            .checked_sub(1)
            .and_then(|i| self.tracks.get(i as usize))
            .and_then(|(name, _, _)| tracks.iter().position(|(n, _, _)| n == name));
        self.layout = layout;
        self.range = range;
        self.generation = generation;
        self.tracks = tracks;
        self.visuals.watch(visuals::watch_tag(
            generation as u32,
            watched.map_or(0, |i| i as u32 + 1),
        ));
        self.kala_gen = next_gen;
        self.returns = returns;
        self.meters = meters;
        self.fx_gr = fx_gr;
        self.fx_gr_map = fx_gr_map;
        Ok(())
    }
    /// Tempo of the engine installed by the output callback.
    pub fn sounding_tempo_bpm(&self) -> f64 {
        f64::from_bits(self.clock.tempo.load(Acquire))
    }

    /// Read a position and tempo from the same sounding deck.
    pub fn position_beats(&self) -> f64 {
        self.clock.beat()
    }

    pub fn position(&self) -> u64 {
        self.clock.frame.load(Relaxed)
    }
    fn playable_track(&self, track: &str) -> Result<usize, String> {
        let i = self
            .tracks
            .iter()
            .position(|(s, _, _)| s == track)
            .ok_or_else(|| format!("no track named {track:?}"))?;
        if !self.tracks[i].1 {
            return Err(format!("track {track:?} has no instrument"));
        }
        Ok(i)
    }
    fn note(
        &mut self,
        track: &str,
        pitch: u8,
        tuning: LiveNoteTuning,
        velocity: Option<f64>,
    ) -> Result<(), String> {
        let (LiveNoteTuning::Offset(cents) | LiveNoteTuning::Exact(cents)) = tuning;
        if !(-1200.0..=1200.0).contains(&cents) {
            return Err("note tuning must be in -1200..=1200 cents".into());
        }
        if pitch > 127 || velocity.is_some_and(|v| !(0.0..=1.).contains(&v)) {
            return Err("note needs an instrument, MIDI 0..127 and velocity 0..1".into());
        }
        let target = self.playable_track(track);
        // A release may name a track that only exists on the deck still sounding.
        let i = if velocity.is_none_or(|v| v <= 0.) {
            target.unwrap_or(usize::MAX)
        } else {
            target?
        };
        self.send(Command::Note(self.generation, i, pitch, tuning, velocity))
    }
    pub fn note_on(&mut self, track: &str, pitch: u8, velocity: f64) -> Result<(), String> {
        self.note_on_tuned(track, pitch, 0.0, velocity)
    }

    /// Play a note with a cent offset added to the track's active tuning.
    pub fn note_on_tuned(
        &mut self,
        track: &str,
        pitch: u8,
        cents: f32,
        velocity: f64,
    ) -> Result<(), String> {
        self.note(track, pitch, LiveNoteTuning::Offset(cents), Some(velocity))
    }

    /// Play a resolved pitch in cents from MIDI, bypassing track tuning for this note.
    pub fn note_on_exact(
        &mut self,
        track: &str,
        pitch: u8,
        cents: f32,
        velocity: f64,
    ) -> Result<(), String> {
        self.note(track, pitch, LiveNoteTuning::Exact(cents), Some(velocity))
    }

    /// Switch both warm monitoring paths on the next output block.
    pub fn set_listen_mode(&mut self, mode: crate::ListenMode) -> Result<(), String> {
        self.send(Command::SetListenMode(mode))
    }

    /// Move the surface-to-depth balance without replacing the running engine.
    pub fn set_light(&mut self, light: f64) -> Result<(), String> {
        if !(0.0..=1.0).contains(&light) {
            return Err("light must be in 0..=1".into());
        }
        self.send(Command::Light(light))
    }

    pub fn note_off(&mut self, track: &str, pitch: u8) -> Result<(), String> {
        self.note(track, pitch, LiveNoteTuning::Offset(0.0), None)
    }
    /// MIDI sustain pedal (CC64) on a playable instrument track.
    pub fn sustain(&mut self, track: &str, down: bool) -> Result<(), String> {
        let target = self.playable_track(track);
        let i = if down {
            target?
        } else {
            target.unwrap_or(usize::MAX)
        };
        self.send(Command::Sustain {
            generation: self.generation,
            track: i,
            down,
        })
    }
    /// MIDI pitch bend in semitones (`-24..=24`) on a playable instrument track.
    pub fn pitch_bend(&mut self, track: &str, semitones: f64) -> Result<(), String> {
        let i = self.playable_track(track)?;
        if !semitones.is_finite() || !(-24.0..=24.0).contains(&semitones) {
            return Err("pitch bend must be finite in -24..=24 semitones".into());
        }
        self.send(Command::PitchBend {
            generation: self.generation,
            track: i,
            semitones,
        })
    }
    /// Drop a stone into a Kala track's pool. `x` runs left to right and `y` top
    /// to bottom in the pool, both `0..=1`; other instruments ignore it.
    pub fn drop_stone(&mut self, track: &str, x: f32, y: f32, velocity: f32) -> Result<(), String> {
        let i = self.playable_track(track)?;
        if ![x, y, velocity].iter().all(|v| (0.0..=1.).contains(v)) {
            return Err("a stone needs x, y and velocity in 0..1".into());
        }
        self.send(Command::Stone {
            generation: self.generation,
            track: i,
            x,
            y,
            velocity,
        })
    }
    /// The latest pool of a Kala track. Asking watches the track, so the first
    /// call after switching tracks returns None until the next audio block.
    pub fn take_kala_snapshot(&self, track: &str) -> Option<KalaSnapshot> {
        let i = self.tracks.iter().position(|(s, _, _)| s == track)?;
        if !self.tracks[i].2 {
            self.kala.watch.store(0, Relaxed);
            return None;
        }
        let slot = i as u32 + 1;
        self.kala.watch.store(slot, Relaxed);
        self.kala.read(kala_tag(self.kala_gen, slot))
    }
    /// Wait-free snapshot of the live Echo-State neural attractor telemetry.
    /// Follow a named track. With no track selected, prefer audible physics inserts.
    pub fn watch_visual_track(&self, track: Option<&str>) {
        let slot = track
            .and_then(|name| self.tracks.iter().position(|(n, _, _)| n == name))
            .map_or(0, |i| i as u32 + 1);
        self.visuals
            .watch(visuals::watch_tag(self.generation as u32, slot));
    }

    /// Reserve the first telemetry record for this directed connection, even in a dense field.
    pub fn watch_field_link(&self, link: Option<(&str, &str)>) {
        let slot = |name| {
            self.tracks
                .iter()
                .position(|(n, _, _)| n == name)
                .and_then(|i| u16::try_from(i).ok())
        };
        let tag = link
            .and_then(|(a, b)| Some((slot(a)?, slot(b)?)))
            .map_or(0, |(a, b)| {
                (self.generation << 32) | (u64::from(a) << 16) | u64::from(b)
            });
        self.visuals.watch_link(tag);
    }

    /// Match against the prepared layout actually installed on the output control.
    /// Pass the returned inner slot directly to `watch_probe`. It addresses an
    /// instrument, insert, or the track's spatial output. The outer None means
    /// the device is absent from the current deck.
    pub fn resolve_device(
        &self,
        owner: ProbeOwner,
        device: &DeviceIdentity,
    ) -> Option<Option<usize>> {
        let project = self.project();
        let (instrument, effects) = match owner {
            ProbeOwner::Track(i) => {
                let t = project.tracks.get(&self.tracks.get(i)?.0)?;
                if matches!(device, DeviceIdentity::Spatial) {
                    return t.space.map(|_| Some(SPATIAL_SLOT));
                }
                (t.instrument.as_ref(), &t.fx)
            }
            ProbeOwner::Return(i) => (None, &project.returns.get(self.returns.get(i)?)?.fx),
            ProbeOwner::Master => (None, &project.master.fx),
        };
        match device {
            DeviceIdentity::Spatial => None,
            DeviceIdentity::Instrument { .. } => {
                instrument.filter(|d| device.matches(d)).map(|_| None)
            }
            DeviceIdentity::Effect { .. } => {
                effects.iter().position(|d| device.matches(d)).map(Some)
            }
        }
    }

    /// Arm a resolved probe on the current deck. Echoed tags identify stale frames.
    pub fn watch_probe(&self, owner: Option<ProbeOwner>, fx_index: Option<usize>) -> u64 {
        let tag = owner.map_or(0, |owner| {
            probe_tag(self.generation as u32, owner, fx_index)
        });
        self.visuals.watch_probe(tag);
        tag
    }

    pub fn spectrum_enabled(&self, enabled: bool) {
        self.visuals.spectrum_on(enabled);
    }

    /// Latest complete callback snapshot. Read on the control thread.
    pub fn visual_telemetry(&self) -> VisualTelemetry {
        self.visuals.read()
    }

    pub fn field_telemetry(&self) -> FieldTelemetry {
        let get = |i: usize| f32::from_bits(self.field_telemetry[i].load(Relaxed));
        FieldTelemetry {
            flux: get(0),
            predictability: get(1),
            pause_depth: get(2),
            chaos_pull: get(3),
            phase_x: get(4),
            phase_y: get(5),
        }
    }
    /// Stereo peaks since the previous reading. None reads the master.
    pub fn take_peak(&self, track: Option<&str>) -> Option<Frame> {
        let i = match track {
            None => self.tracks.len() + self.returns.len(),
            Some(t) => self.tracks.iter().position(|(s, _, _)| s == t)?,
        };
        Some(std::array::from_fn(|c| {
            f32::from_bits(self.meters[i].peak[c].swap(0, Relaxed))
        }))
    }
    pub fn take_return_peak(&self, name: &str) -> Option<Frame> {
        let i = self.returns.iter().position(|track| track == name)?;
        let slot = &self.meters[i + self.tracks.len()];
        Some(std::array::from_fn(|c| {
            f32::from_bits(slot.peak[c].swap(0, Relaxed))
        }))
    }
    /// Stereo peak, RMS and peak dynamics gain reduction dB (`<= 0.0`) since the previous reading.
    /// `None` reads the master bus.
    pub fn take_meter(&self, track: Option<&str>) -> Option<ChannelMeter> {
        let i = match track {
            None => self.tracks.len() + self.returns.len(),
            Some(t) => self.tracks.iter().position(|(s, _, _)| s == t)?,
        };
        Some(self.read_channel_meter(i))
    }
    /// Stereo peak, RMS and peak dynamics gain reduction dB (`<= 0.0`) for a return bus.
    pub fn take_return_meter(&self, name: &str) -> Option<ChannelMeter> {
        let i = self.returns.iter().position(|track| track == name)?;
        Some(self.read_channel_meter(i + self.tracks.len()))
    }
    fn read_channel_meter(&self, i: usize) -> ChannelMeter {
        let slot = &self.meters[i];
        let peak = std::array::from_fn(|c| f32::from_bits(slot.peak[c].swap(0, Relaxed)));
        let rms = std::array::from_fn(|c| f32::from_bits(slot.rms[c].load(Relaxed)));
        let gr_pos = f32::from_bits(slot.gr_pos.swap(0, Relaxed));
        ChannelMeter {
            peak,
            rms,
            gr_db: if gr_pos > 0.0 { -gr_pos } else { 0.0 },
        }
    }
    /// Peak gain reduction in dB (`<= 0.0`) since the last reading for a named dynamics effect
    /// (compressor/limiter) on a track (`Some(track)`) or master (`None`).
    pub fn take_effect_gr_db(&self, track: Option<&str>, effect_name: &str) -> Option<f32> {
        let owner = match track {
            None => FxOwner::Master,
            Some(name) => FxOwner::Track(self.tracks.iter().position(|(s, _, _)| s == name)?),
        };
        let slot = self
            .fx_gr_map
            .iter()
            .position(|(o, n)| *o == owner && n == effect_name)?;
        let gr_pos = f32::from_bits(self.fx_gr[slot].swap(0, Relaxed));
        Some(if gr_pos > 0.0 { -gr_pos } else { 0.0 })
    }
    /// Peak gain reduction in dB (`<= 0.0`) since the last reading for a named dynamics effect
    /// on a return bus.
    pub fn take_return_effect_gr_db(&self, return_name: &str, effect_name: &str) -> Option<f32> {
        let idx = self.returns.iter().position(|s| s == return_name)?;
        let owner = FxOwner::Return(idx);
        let slot = self
            .fx_gr_map
            .iter()
            .position(|(o, n)| *o == owner && n == effect_name)?;
        let gr_pos = f32::from_bits(self.fx_gr[slot].swap(0, Relaxed));
        Some(if gr_pos > 0.0 { -gr_pos } else { 0.0 })
    }

    /// Capture the most recent `min(max_seconds, 4.0)` seconds of stereo master output
    /// from the lock-free remainder ring buffer (*Shesha*) in chronological order.
    ///
    /// Leading silence (`< 1e-5`) is trimmed and gentle 15 ms edge fades are applied.
    /// Returns an empty `Vec` if the captured span contains only silence (peak `< 1e-5`).
    pub fn capture_remainder(&self, max_seconds: f32) -> Vec<Frame> {
        self.remainder.capture(max_seconds)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Project;
    use std::path::Path;

    #[test]
    fn live_light_dims_surface_and_preserves_deep_anchors() {
        let project = Project::parse(
            "order = ['surface', 'anchor']
[tracks.surface]
depth = 0.0
[tracks.surface.instrument]
kind = 'synth'
[tracks.anchor]
depth = 0.65
[tracks.anchor.instrument]
kind = 'synth'
",
        )
        .unwrap();
        let engine = Engine::prepare(&project, Path::new("."), None).unwrap();
        let (mut live, mut output) = Live::null(engine);
        live.note_on_tuned("surface", 60, 33., 0.7).unwrap();
        live.note_on_tuned("anchor", 60, 33., 0.7).unwrap();
        let mut block = [[0.; 2]; 8192];
        output.render(&mut block);
        live.take_peak(Some("surface"));
        live.take_peak(Some("anchor"));
        output.render(&mut block);
        let day_surface = live.take_peak(Some("surface")).unwrap()[0];
        let day_anchor = live.take_peak(Some("anchor")).unwrap()[0];
        live.set_light(0.).unwrap();
        output.render(&mut block);
        live.take_peak(Some("surface"));
        live.take_peak(Some("anchor"));
        output.render(&mut block);
        let night_surface = live.take_peak(Some("surface")).unwrap()[0];
        let night_anchor = live.take_peak(Some("anchor")).unwrap()[0];
        assert!(night_surface > 0.);
        assert!(night_surface / day_surface < 0.2);
        assert!((night_anchor / day_anchor - 1.).abs() < 0.05);
    }

    #[test]
    fn repeated_sketch_and_contact_share_output_and_panic_quiets_both() {
        let engine = Engine::prepare(&Project::default(), Path::new("."), None).unwrap();
        let (mut live, mut output) = Live::null(engine);
        let mut block = [[0.; 2]; 960];
        live.audition_loop(vec![[0.24; 2]; 512].into()).unwrap();
        output.render(&mut block);
        assert!(block[860][0] > 0.10);
        live.contact(Some(vec![[0.40; 2]; 512].into())).unwrap();
        output.render(&mut block);
        assert!(block.iter().any(|frame| frame[0] > 0.24));
        live.panic().unwrap();
        output.render(&mut block);
        assert!(block[480..].iter().all(|frame| *frame == [0.; 2]));
    }

    #[test]
    fn panic_cuts_live_audio_and_audition_while_playing_or_stopped() {
        let project = Project::parse(
            "order=['lead']
[tracks.lead.instrument]
kind='synth'
",
        )
        .unwrap();
        let engine = Engine::prepare(&project, Path::new("."), None).unwrap();
        let (mut live, mut output) = Live::null(engine);
        let mut block = [[0.0; 2]; 1024];
        let audition = Arc::from(vec![[0.33; 2]; 4096]);
        for running in [true, false] {
            if running {
                live.play().unwrap();
            }
            live.note_on("lead", 52, 0.9).unwrap();
            live.audition(Some(Arc::clone(&audition))).unwrap();
            output.render(&mut block);
            assert!(block.iter().any(|f| f[0].abs() > 0.04));
            if running {
                for _ in 0..COMMANDS {
                    live.play().unwrap();
                }
            }
            live.panic().unwrap();
            output.render(&mut block);
            assert!(block[480..].iter().all(|f| *f == [0.0; 2]));
        }
        live.note_on("lead", 65, 0.9).unwrap();
        output.render(&mut block);
        assert!(block.iter().any(|f| f[0].abs() > 0.04));
    }

    #[test]
    fn remainder_tape_captures_chronological_tail_trims_silence_and_fades_edges() {
        let tape = RemainderTape::new();
        assert!(tape.capture(4.0).is_empty());
        assert!(tape.capture(0.0).is_empty());
        assert!(tape.capture(-1.0).is_empty());
        assert!(tape.capture(f32::NAN).is_empty());

        // Silence below threshold (< 1e-5) yields empty Vec.
        for _ in 0..4000 {
            tape.push([1e-6, -2e-6]);
        }
        assert!(tape.capture(4.0).is_empty());

        // Write >4 seconds of deterministic ramp so the ring buffer wraps around.
        let total = REMAINDER_CAPACITY + 12_345;
        for i in 0..total {
            // Leave 500 frames of leading silence right at the start of the final 2-second window.
            let win_start = total - 2 * SAMPLE_RATE as usize;
            let val = if i < win_start + 500 {
                0.0
            } else {
                0.2 + 0.5 * ((i - win_start) as f32 / (2 * SAMPLE_RATE as usize) as f32)
            };
            tape.push([val, -0.5 * val]);
        }

        // Capture last 2 seconds: 500 leading silent frames should be trimmed.
        let captured = tape.capture(2.0);
        assert_eq!(captured.len(), 2 * SAMPLE_RATE as usize - 500);
        // Edge fades start and end cleanly at 0.0.
        assert_eq!(captured[0], [0.0, 0.0]);
        assert_eq!(*captured.last().unwrap(), [0.0, 0.0]);
        // Interior samples (past 15 ms fade) match exact chronological order.
        for &offset in &[1000usize, 24_000, 72_000, captured.len() - 1000] {
            let expected = 0.2 + 0.5 * ((offset + 500) as f32 / (2 * SAMPLE_RATE as usize) as f32);
            assert!(
                (captured[offset][0] - expected).abs() < 1e-6,
                "at {offset}: got {}, expected {expected}",
                captured[offset][0]
            );
            assert!(
                (captured[offset][1] + 0.5 * expected).abs() < 1e-6,
                "at {offset} R: got {}, expected {}",
                captured[offset][1],
                -0.5 * expected
            );
        }
        // Requesting more than 4 seconds clamps cleanly to REMAINDER_CAPACITY.
        let full = tape.capture(10.0);
        assert!(full.len() <= REMAINDER_CAPACITY);
        assert!(!full.is_empty());
    }

    #[test]
    fn ground_loop_attack_runs_once_for_one_and_a_half_seconds() {
        let signal: Arc<[Frame]> = vec![[0.6, -0.3]; 991].into();
        let voice = |attack| AuditionVoice {
            sound: Some(AuditionSound::Wave(signal.clone())),
            repeat: true,
            fade_in: attack,
            ..Default::default()
        };
        let duration = SAMPLE_RATE * 3 / 2;
        let mut ground = voice(duration);
        let mut reference = voice(0);
        for at in 0..duration + signal.len() as u32 * 2 {
            let gain = fade(f64::from(at), f64::from(duration));
            let dry = reference.next();
            let sounding = ground.next();
            for side in 0..2 {
                assert!((sounding[side] - dry[side] * gain).abs() < 1e-7);
                assert!(sounding[side].abs() <= 0.3);
            }
        }
    }

    #[test]
    fn live_capture_remainder_records_master_audio_and_survives_swap() {
        let toml = "tempo_bpm=120\norder=['k']\n[tracks.k.instrument]\nkind='synth'\nparams={wave_a='sine',osc_mix=0,attack_ms=0,release_ms=200}\n";
        let engine =
            || Engine::prepare(&Project::parse(toml).unwrap(), Path::new("."), None).unwrap();
        let (mut live, mut null) = Live::null(engine());
        let mut block = [[0.0f32; 2]; 512];
        // Initially silent.
        null.render(&mut block);
        assert!(live.capture_remainder(4.0).is_empty());

        // Play a note, swap project, release note, and capture the dissolving tail.
        live.note_on("k", 69, 0.8).unwrap();
        let mut expected = Vec::new();
        for _ in 0..20 {
            null.render(&mut block);
            expected.extend_from_slice(&block);
        }
        live.swap(engine()).unwrap();
        live.note_off("k", 69).unwrap();
        for _ in 0..20 {
            null.render(&mut block);
            expected.extend_from_slice(&block);
        }

        let captured = live.capture_remainder(4.0);
        assert!(
            captured.len() > 15_000,
            "captured {} frames",
            captured.len()
        );
        assert_eq!(captured[0], [0.0, 0.0]);
        assert_eq!(*captured.last().unwrap(), [0.0, 0.0]);
        // Interior matches the rendered master buffer chronologically.
        let trim = expected.len() - captured.len();
        let mid = captured.len() / 2;
        assert!(
            (captured[mid][0] - expected[trim + mid][0]).abs() < 1e-6,
            "captured {} vs expected {}",
            captured[mid][0],
            expected[trim + mid][0]
        );
    }
}
