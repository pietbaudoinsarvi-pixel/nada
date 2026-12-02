use crate::{Engine, Frame, SAMPLE_RATE};
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::{
    cell::{Cell, UnsafeCell},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::*},
    },
};

pub const VISUAL_HOP: usize = 256;
pub const AUDIBLE_E8: u32 = 1;
pub const AUDIBLE_BRIDGE: u32 = 2;
pub const VISUAL_RUNNING: u32 = 4;

/// Layout of the family-specific geometry in a single watched device.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProbeFamily {
    Other,
    Memory,
    Gravity,
    Erosion,
    Mirror,
    Symbiosis,
    Bridge,
    E8,
    Chimera,
    Tanpura,
    Kit,
    Kala,
    Eq,
    Compressor,
    NeuralAmp,
    Spatial,
    Scanned,
    Prism,
    Sacred,
}

/// A full address includes the deck generation. Zero is reserved for an unarmed probe.
pub fn probe_tag(generation: u32, owner: super::ProbeOwner, fx_index: Option<usize>) -> u64 {
    use super::ProbeOwner::*;
    if let (Track(i), Some(super::SPATIAL_SLOT)) = (owner, fx_index) {
        return if i <= 0xffff {
            (u64::from(generation) << 32) | ((i as u64) << 14) | 1
        } else {
            0
        };
    }
    let (kind, index) = match owner {
        Track(i) => (1, i),
        Return(i) => (2, i),
        Master => (3, 0),
    };
    let slot = fx_index.map_or(0, |i| i.saturating_add(1));
    if index > 0xffff || slot > 0x3fff {
        return 0;
    }
    (u64::from(generation) << 32) | (kind << 30) | ((index as u64) << 14) | slot as u64
}

pub(crate) fn decode_probe(tag: u64) -> Option<(super::ProbeOwner, Option<usize>)> {
    use super::ProbeOwner::*;
    let index = ((tag >> 14) & 0xffff) as usize;
    let owner = match (tag >> 30) & 3 {
        0 if tag & 0x3fff == 1 => return Some((Track(index), Some(super::SPATIAL_SLOT))),
        1 => Track(index),
        2 => Return(index),
        3 => Master,
        _ => return None,
    };
    Some((owner, ((tag & 0x3fff) as usize).checked_sub(1)))
}

pub const PROBE_SIGNAL: u8 = 1;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct CausalProbe {
    pub tag: u64,
    /// Oldest hop first. Stereo RMS before/after, then first-difference RMS divided by signal RMS.
    pub trace: [[f32; 4]; 16],
    /// Family geometry, normally normalized. Omitted lanes are zero.
    /// Sacred uses physical units: peak, complex wave (real, imaginary), rim drive,
    /// eight modal energies, body gesture, frequency in Hz, release flag and voice count.
    /// Memory: novelty, haze, bright, span crossfade. Gravity: six XY pairs (±1.6), bass.
    /// Erosion: wear, frost gate. Mirror: fold count / 4 and four cycle phases.
    /// Symbiosis: prey and predator / 2. Bridge: wedge, damage and both body energies.
    /// E8: resonance, phase coherence, both root IDs / 239 and twelve field cells
    /// averaged over spatial bins (all 32 raw cells are available in VisualTelemetry.v).
    /// Chimera: sounding XY. Tanpura: cycle, string / 3, breath phase, bridge bloom.
    /// Scanned: fourteen bipolar ring displacements mapped to 0..=1, pickup phase, bow contact.
    /// Kit: six bipolar reservoir cells mapped to 0..=1, normalized last piece index.
    /// Kala: six node glows, cycle phase and downbeat flash.
    /// Prism: six pairs of normalized log frequency and peak level. Lane 12 is bipolar
    /// warp mapped to 0..1, lane 14 the sieve cutoff level and lane 15 the transient bypass.
    pub state: [f32; 16],
    pub wet: f32,
    pub gr_db: f32,
    pub ear_phase: f32,
    pub spatial: crate::spatial::SpatialTelemetry,
    pub family: u8,
    pub flags: u8,
}
const _: () = assert!(size_of::<CausalProbe>() == 376);

/// Directed project-order slots. Magnitudes are stereo RMS scaled to 0..=65535.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub struct LinkTransferRecord {
    pub donor_slot: u16,
    pub recv_slot: u16,
    pub sound_transfer: u16,
    pub cadence_transfer: u16,
    pub rise_count: u16,
    /// True when the receiver is routed to this mix.
    pub routed: u16,
    pub last_frame_lo: u32,
}
const _: () = assert!(size_of::<LinkTransferRecord>() == 16);
pub const LINK_CAPACITY: usize = 48;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VisualTelemetry {
    /// Monotonic output clock, independent of transport seeks and loops.
    pub frame: u64,
    pub watch_generation: u64,
    pub release_frame: u64,
    /// Address responsible for the two bridge energies and felt/damage lanes.
    pub bridge_tag: u64,
    pub link_count: u32,
    pub link_total: u32,
    pub links: [LinkTransferRecord; LINK_CAPACITY],
    pub flags: u32,
    pub probe: CausalProbe,
    pub current_tide: f32,
    /// Oldest to newest. Each entry is one 256-frame stereo master RMS.
    pub rms_history: [f32; 64],
    /// Sounding preview and contact envelopes, measured independently of the mix.
    pub audition_energy: [f32; 2],
    /// Physical state of the instrument being played in Klanklab.
    pub bowl_preview: [f32; 16],
    /// RMS energy, L-minus-R phase in radians, and magnitude coherence.
    pub master: [[f32; 3]; 16],
    pub slow: [f32; 16],
    pub theta: [f32; 16],
    pub v: [f32; 32],
    pub field: [f32; 6],
    /// Current light and watched depth.
    pub light_depth: [f32; 2],
    pub body_energy: [f32; 2],
    pub felt_damage_turing: [f32; 3],
}

const _: () = assert!(size_of::<VisualTelemetry>() <= 2048);

impl Default for VisualTelemetry {
    fn default() -> Self {
        Self {
            frame: 0,
            watch_generation: 0,
            release_frame: u64::MAX,
            bridge_tag: 0,
            link_count: 0,
            link_total: 0,
            links: [LinkTransferRecord::default(); LINK_CAPACITY],
            flags: 0,
            probe: CausalProbe::default(),
            current_tide: 0.0,
            rms_history: [0.0; 64],
            audition_energy: [0.; 2],
            bowl_preview: [0.; 16],
            master: [[0.0; 3]; 16],
            slow: [0.0; 16],
            theta: [0.0; 16],
            v: [0.0; 32],
            field: [0.0; 6],
            light_depth: [1.0, 0.0],
            body_energy: [0.0; 2],
            felt_damage_turing: [0.0; 3],
        }
    }
}

const DIRTY: u8 = 4;

struct Triple {
    slots: [UnsafeCell<VisualTelemetry>; 3],
    middle: AtomicU8,
    watch: AtomicU64,
    probe_watch: AtomicU64,
    link_watch: AtomicU64,
    spectrum_on: AtomicBool,
}

// SAFETY: the endpoints are private, non-cloneable, and not shared by reference
// across threads. Each has exclusive use of its own slot. AcqRel swaps transfer
// the middle slot to an endpoint while relinquishing its previous slot.
unsafe impl Sync for Triple {}

pub(super) struct VisualReader {
    shared: Arc<Triple>,
    front: Cell<u8>,
}
impl VisualReader {
    pub(super) fn read(&self) -> VisualTelemetry {
        if self.shared.middle.load(Acquire) & DIRTY != 0 {
            let back = self.shared.middle.swap(self.front.get(), AcqRel);
            self.front.set(back & !DIRTY);
        }
        // SAFETY: this slot belongs exclusively to the reader until its next swap.
        unsafe { *self.shared.slots[self.front.get() as usize].get() }
    }

    pub(super) fn watch(&self, tag: u64) {
        self.shared.watch.store(tag, Release);
    }

    pub(super) fn watch_probe(&self, tag: u64) {
        self.shared.probe_watch.store(tag, Release);
    }

    pub(super) fn watch_link(&self, tag: u64) {
        self.shared.link_watch.store(tag, Release);
    }

    pub(super) fn spectrum_on(&self, on: bool) {
        self.shared.spectrum_on.store(on, Release);
    }

    pub(super) fn watched_slot(&self) -> u32 {
        self.shared.watch.load(Relaxed) as u32
    }
}

pub(super) struct VisualWriter {
    shared: Arc<Triple>,
    back: u8,
    spectrum: MasterBands,
    measured: [[f32; 3]; 16],
    probe: CausalProbe,
    trace: [[f32; 4]; 16],
    frame: u64,
    rms: [f32; 64],
    sum_sq: f32,
    pair_in_hop: bool,
    audition_squares: [f32; 2],
    audition_energy: [f32; 2],
}

pub(super) fn watch_tag(generation: u32, slot: u32) -> u64 {
    (u64::from(generation) << 32) | u64::from(slot)
}

pub(super) fn visual_buffer() -> (VisualReader, VisualWriter) {
    let shared = Arc::new(Triple {
        slots: std::array::from_fn(|_| UnsafeCell::new(VisualTelemetry::default())),
        middle: AtomicU8::new(1),
        watch: AtomicU64::new(watch_tag(1, 0)),
        probe_watch: AtomicU64::new(0),
        spectrum_on: AtomicBool::new(true),
        link_watch: AtomicU64::new(0),
    });
    (
        VisualReader {
            shared: shared.clone(),
            front: Cell::new(0),
        },
        VisualWriter {
            shared,
            back: 2,
            spectrum: MasterBands::new(),
            measured: [[0.0; 3]; 16],
            probe: CausalProbe::default(),
            trace: [[0.0; 4]; 16],
            frame: 0,
            rms: [0.0; 64],
            sum_sq: 0.0,
            pair_in_hop: false,
            audition_squares: [0.; 2],
            audition_energy: [0.; 2],
        },
    )
}

impl VisualWriter {
    pub(super) fn arm(&self, engine: &mut Engine, generation: u32) {
        let tag = self.shared.probe_watch.load(Acquire);
        engine.arm_field_meter();
        engine.arm_probe(if (tag >> 32) as u32 == generation {
            tag
        } else {
            0
        });
    }

    fn publish(&mut self, value: VisualTelemetry) {
        // SAFETY: this slot belongs exclusively to the writer until this swap.
        unsafe { *self.shared.slots[self.back as usize].get() = value };
        self.back = self.shared.middle.swap(self.back | DIRTY, AcqRel) & !DIRTY;
    }

    pub(super) fn until_publish(&self) -> usize {
        VISUAL_HOP - self.frame as usize % VISUAL_HOP
    }

    pub(super) fn clear(&mut self) {
        self.rms.fill(0.0);
        self.sum_sq = 0.0;
        self.audition_squares = [0.; 2];
        self.audition_energy = [0.; 2];
        self.spectrum.clear();
        self.measured = [[0.0; 3]; 16];
        self.trace.fill([0.0; 4]);
        self.probe.flags = 0;
        self.probe.ear_phase = 0.0;
        self.probe.spatial = Default::default();
    }

    #[inline]
    pub(super) fn observe(&mut self, out: Frame, preview: Frame, contact: Frame) {
        for (sum, [l, r]) in self.audition_squares.iter_mut().zip([preview, contact]) {
            *sum += l * l + r * r;
        }
        self.spectrum.input[self.frame as usize % WINDOW] = Complex32::new(out[0], out[1]);
        self.sum_sq += out[0] * out[0] + out[1] * out[1];
        self.frame += 1;
    }

    pub(super) fn publish_if_due(
        &mut self,
        engine: &mut Engine,
        generation: u32,
        running: bool,
        arrangement_audible: bool,
        bowl_probe: impl FnOnce(&mut [f32; 16]),
    ) {
        // The pair can finish halfway through a block or a visual hop. Only
        // publish arrangement measurements from an entirely audible hop.
        self.pair_in_hop |= !arrangement_audible;
        if self.until_publish() != VISUAL_HOP {
            return;
        }
        let arrangement_audible = !std::mem::take(&mut self.pair_in_hop);
        // Release over ~110 ms, independent of paint/control-thread cadence.
        for (level, sum) in self
            .audition_energy
            .iter_mut()
            .zip(&mut self.audition_squares)
        {
            let rms = (std::mem::take(sum) / (2 * VISUAL_HOP) as f32).sqrt();
            *level = rms.max(*level * 0.953);
            if *level < 1e-5 {
                *level = 0.;
            }
        }
        self.rms.rotate_left(1);
        self.rms[63] = (std::mem::take(&mut self.sum_sq) / (2 * VISUAL_HOP) as f32).sqrt();
        let tag = self.shared.watch.load(Acquire);
        let slot = if (tag >> 32) as u32 == generation {
            tag as u32
        } else {
            0
        };
        if !self.shared.spectrum_on.load(Acquire) {
            self.measured = [[0.0; 3]; 16];
        } else if (self.frame / VISUAL_HOP as u64).is_multiple_of(3) {
            self.measured = self.spectrum.measure(self.frame as usize % WINDOW);
        }
        engine.sample_probe(
            &mut self.probe,
            &mut self.trace,
            arrangement_audible,
            self.rms[63] > 1e-6,
        );
        let mut snapshot = VisualTelemetry {
            frame: self.frame,
            watch_generation: watch_tag(generation, slot),
            flags: if running { VISUAL_RUNNING } else { 0 },
            rms_history: self.rms,
            audition_energy: self.audition_energy,
            master: self.measured,
            probe: self.probe,
            current_tide: engine.current_tide(),
            ..VisualTelemetry::default()
        };
        bowl_probe(&mut snapshot.bowl_preview);
        if arrangement_audible {
            let link = self.shared.link_watch.load(Acquire);
            let selected =
                ((link >> 32) as u32 == generation).then_some(((link >> 16) as u16, link as u16));
            engine.collect_field_transfers(selected, &mut snapshot);
        } else {
            engine.discard_field_transfers();
        }
        engine.fill_visual_telemetry(slot.checked_sub(1).map(|i| i as usize), &mut snapshot);
        self.publish(snapshot);
    }
}

const WINDOW: usize = 2048;
struct MasterBands {
    fft: Arc<dyn Fft<f32>>,
    scratch: Vec<Complex32>,
    input: [Complex32; WINDOW],
    bins: [Complex32; WINDOW],
    window: [f32; WINDOW],
    band: [usize; WINDOW / 2],
    average: [[f32; 4]; 16],
}

impl MasterBands {
    fn new() -> Self {
        let fft = FftPlanner::new().plan_fft_forward(WINDOW);
        let zero = Complex32::default();
        Self {
            scratch: vec![zero; fft.get_inplace_scratch_len()],
            fft,
            input: [zero; WINDOW],
            bins: [zero; WINDOW],
            window: std::array::from_fn(|i| {
                0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / WINDOW as f32).cos()
            }),
            band: std::array::from_fn(|i| {
                let hz = i as f32 * SAMPLE_RATE as f32 / WINDOW as f32;
                (15.0 * (hz / 80.0).ln() / (9500.0_f32 / 80.0).ln())
                    .round()
                    .clamp(0.0, 15.0) as usize
            }),
            average: [[0.0; 4]; 16],
        }
    }

    fn clear(&mut self) {
        self.input.fill(Complex32::default());
        self.average.fill([0.0; 4]);
    }

    fn measure(&mut self, next: usize) -> [[f32; 3]; 16] {
        let mut bands = [[0.0; 4]; 16];
        if self.input.iter().any(|x| *x != Complex32::default()) {
            for (i, (bin, w)) in self.bins.iter_mut().zip(self.window).enumerate() {
                *bin = self.input[(next + i) % WINDOW] * w;
            }
            self.fft
                .process_with_scratch(&mut self.bins, &mut self.scratch);
            // Recover two real FFTs from a single complex transform.
            let scale = 1.0 / (WINDOW as f32 * (3.0_f32 / 8.0).sqrt());
            for k in 1..WINDOW / 2 {
                let z = self.bins[k];
                let mirror = self.bins[WINDOW - k].conj();
                let left = (z + mirror) * (0.5 * scale);
                let right = (z - mirror) * Complex32::new(0.0, -0.5 * scale);
                let cross = left * right.conj();
                for (sum, value) in bands[self.band[k]].iter_mut().zip([
                    left.norm_sqr(),
                    right.norm_sqr(),
                    cross.re,
                    cross.im,
                ]) {
                    *sum += value;
                }
            }
        }
        std::array::from_fn(|i| {
            for (avg, now) in self.average[i].iter_mut().zip(bands[i]) {
                *avg = crate::dsp::zap(*avg + (1.0 - 0.82 * 0.82 * 0.82) * (now - *avg));
            }
            let [l, r, re, im] = self.average[i];
            let energy = (l + r).sqrt();
            let norm = (l * r).sqrt();
            if norm > 1e-12 {
                [energy, im.atan2(re), (re.hypot(im) / norm).min(1.0)]
            } else {
                [energy, 0.0, 0.0]
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exchanges_the_latest_complete_slot_under_concurrent_writes() {
        assert!(std::hint::black_box(size_of::<VisualTelemetry>()) <= 2048);
        let (reader, mut writer) = visual_buffer();
        assert_eq!(reader.read().release_frame, u64::MAX);
        writer.publish(VisualTelemetry {
            frame: 1,
            rms_history: [1.0; 64],
            ..Default::default()
        });
        assert_eq!(reader.read().frame, 1);
        assert_eq!(reader.read().rms_history, [1.0; 64]);
        std::thread::scope(|scope| {
            scope.spawn(move || {
                for frame in 2..=8192 {
                    writer.publish(VisualTelemetry {
                        frame,
                        rms_history: [frame as f32; 64],
                        ..Default::default()
                    });
                }
            });
            let mut last = 0;
            while last < 8192 {
                let v = reader.read();
                assert!(v.frame >= last);
                assert_eq!(v.rms_history, [v.frame as f32; 64]);
                last = v.frame;
            }
        });
    }

    #[test]
    fn real_stereo_quadrature_reports_positive_cross_phase() {
        let mut bands = MasterBands::new();
        for (i, sample) in bands.input.iter_mut().enumerate() {
            let angle = 41.0 * std::f32::consts::TAU * i as f32 / WINDOW as f32;
            *sample = Complex32::new(angle.cos(), angle.sin());
        }
        let data = bands.measure(0);
        let [energy, phase, coherence] = data
            .into_iter()
            .max_by(|a, b| a[0].total_cmp(&b[0]))
            .unwrap();
        assert!(energy > 0.2 && coherence > 0.995);
        assert!((phase - std::f32::consts::FRAC_PI_2).abs() < 0.01);
    }
}
