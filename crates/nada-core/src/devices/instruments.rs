use super::bansuri::{BansuriEngine, BansuriParams, BansuriStyle};
use super::chimera::{AttackCorner, ChimeraEngine, ChimeraParams, OrbitShape, TimbreDna};
use super::guitar::{GuitarEngine, GuitarParams, GuitarStyle};
use super::kala::{KalaEngine, KalaLaw, KalaMatter, KalaParams, KalaSnapshot};
use super::kit::{KitEngine, KitParams, KitStyle};
use super::sacred::{SacredEngine, SacredKind};
use super::scanned::{POLYPHONY, Ring};
use super::sub808::Sub808;
use super::tanpura::{AdharaShadjaEngine, TanpuraParams, TanpuraTuning};
use super::{RATE, SamplerWave, Sinc, Svf, amp, drums, knobs, pad, sampler, synth, texture};
use crate::dsp::{EDGE, Ramp, TRANSITION, Update, fade, mix};
use crate::samaveda::OrnamentGate;
use std::f64::consts::{FRAC_PI_4, TAU};
use std::sync::Arc;
type Frame = [f32; 2];

#[derive(Clone, Default)]
struct Voice {
    contour: OrnamentGate,
    active: bool,
    sustained: bool,
    age: u64,
    onset_order: u32,
    gate: u64,
    velocity: f64,
    ratio: f64,
    sound: usize,
    pitch: u8,
    cents: f32,
    cursor: f64,
    phases: [[f64; 2]; 8],
    sub_phase: f64,
    lfo_phase: f64,
    lfo_sh: f64,
    rng: u32,
    initial_ratio: f64,
    event: Option<(usize, u64)>,
    wrapped: bool,
    last: Frame,
    cut: Frame,
    cut_left: u64,
    last_level: f64,
    release_level: f64,
    filter: Svf,
    filter2: Svf,
}
impl Voice {
    fn cut(&mut self) {
        if self.active {
            self.active = false;
            self.sustained = false;
            self.cut = self.last;
            self.cut_left = TRANSITION;
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Grain {
    phase: f64,
    phase_step: f64,
    speed: f64,
    cursor: f64,
    balance: f32,
    active: bool,
}
#[derive(Clone)]
struct Cloud {
    grains: [Grain; 24],
    timer: f64,
    rng: u32,
    frozen_pos: Option<f64>,
}
impl Default for Cloud {
    fn default() -> Self {
        Self {
            grains: [Grain::default(); 24],
            timer: 0.,
            rng: 1,
            frozen_pos: None,
        }
    }
}
impl Cloud {
    fn noise(&mut self) -> f64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        2. * (self.rng as f64 / u32::MAX as f64) - 1.
    }
}

enum Kind {
    Sampler(Arc<SamplerWave>, &'static Sinc),
    Drums(Option<(Vec<Option<Arc<SamplerWave>>>, &'static Sinc)>),
    Texture(Vec<Cloud>, Option<(Arc<SamplerWave>, &'static Sinc)>),
    Synth,
    Scanned(Box<[Ring; POLYPHONY]>),
    /// Voices here only track gates and sequence events; the engine renders.
    Chimera(Box<ChimeraEngine>),
    /// Struck percussion engine: voices ring out naturally on note-off.
    Kala(Box<KalaEngine>),
    /// Physical-modeled Midwest Emo / Shamisen / Warm Bass plucked string engine.
    Guitar(Box<GuitarEngine>),
    /// Indian bamboo Bansuri & Japanese Shakuhachi expressive wind engine.
    Bansuri(Box<BansuriEngine>),
    /// Multi-world built-in drum & Taiko percussion kit.
    Kit(Box<KitEngine>),
    Sub808(Sub808),
    Tanpura(Box<AdharaShadjaEngine>),
    Sacred(Box<SacredEngine>),
}
impl Kind {
    /// The engine that renders its own voices, when this instrument has one.
    fn engine(&mut self) -> Option<&mut dyn Engine> {
        match self {
            Kind::Chimera(e) => Some(e.as_mut()),
            Kind::Kala(e) => Some(e.as_mut()),
            Kind::Guitar(e) => Some(e.as_mut()),
            Kind::Bansuri(e) => Some(e.as_mut()),
            Kind::Sub808(e) => Some(e),
            Kind::Kit(e) => Some(e.as_mut()),
            Kind::Tanpura(e) => Some(e.as_mut()),
            Kind::Sacred(e) => Some(e.as_mut()),
            _ => None,
        }
    }
}
trait Engine {
    fn note_on(&mut self, pitch: u8, cents: f32, velocity: f32, params: &[f64]);
    fn note_off(&mut self, pitch: u8);
}
impl Engine for Sub808 {
    fn note_on(&mut self, pitch: u8, cents: f32, velocity: f32, p: &[f64]) {
        Sub808::note_on(self, pitch, cents, velocity, p);
    }
    fn note_off(&mut self, pitch: u8) {
        Sub808::note_off(self, pitch);
    }
}
impl Engine for SacredEngine {
    fn note_on(&mut self, pitch: u8, cents: f32, velocity: f32, _: &[f64]) {
        SacredEngine::note_on(self, pitch, cents, velocity, &[]);
    }
    fn note_off(&mut self, pitch: u8) {
        SacredEngine::note_off(self, pitch);
    }
}
impl Engine for ChimeraEngine {
    fn note_on(&mut self, pitch: u8, cents: f32, velocity: f32, _: &[f64]) {
        ChimeraEngine::note_on(self, pitch, cents, velocity);
    }
    fn note_off(&mut self, pitch: u8) {
        ChimeraEngine::note_off(self, pitch);
    }
}
impl Engine for KalaEngine {
    fn note_on(&mut self, pitch: u8, cents: f32, velocity: f32, _: &[f64]) {
        KalaEngine::note_on(self, pitch, cents, velocity);
    }
    fn note_off(&mut self, pitch: u8) {
        KalaEngine::note_off(self, pitch);
    }
}
impl Engine for GuitarEngine {
    fn note_on(&mut self, pitch: u8, cents: f32, velocity: f32, _: &[f64]) {
        GuitarEngine::note_on(self, pitch, cents, velocity);
    }
    fn note_off(&mut self, pitch: u8) {
        GuitarEngine::note_off(self, pitch);
    }
}
impl Engine for BansuriEngine {
    fn note_on(&mut self, pitch: u8, cents: f32, velocity: f32, _: &[f64]) {
        BansuriEngine::note_on(self, pitch, cents, velocity);
    }
    fn note_off(&mut self, pitch: u8) {
        BansuriEngine::note_off(self, pitch);
    }
}
impl Engine for KitEngine {
    fn note_on(&mut self, pitch: u8, cents: f32, velocity: f32, _: &[f64]) {
        KitEngine::note_on(self, pitch, cents, velocity);
    }
    fn note_off(&mut self, pitch: u8) {
        KitEngine::note_off(self, pitch);
    }
}
impl Engine for AdharaShadjaEngine {
    fn note_on(&mut self, pitch: u8, cents: f32, velocity: f32, _: &[f64]) {
        AdharaShadjaEngine::note_on(self, pitch, cents, velocity);
    }
    fn note_off(&mut self, pitch: u8) {
        AdharaShadjaEngine::note_off(self, pitch);
    }
}
/// Brings Chimera's 16 voices in line with the synth and sampler on a chord.
const CHIMERA_TRIM: f32 = 0.65;
pub(crate) type Pad = Option<(usize, [Ramp; 5])>;

pub(crate) struct Instrument {
    kind: Kind,
    pure_tuning: bool,
    drum_onsets: [f32; 2],
    sound: Option<usize>,
    pads: Vec<Pad>,
    voices: Vec<Voice>,
    serial: u32,
    previous_ratio: Option<f64>,
    sustain_down: bool,
    pitch_bend: Ramp,
}

fn record_drum_onset(onsets: &mut [f32; 2], pitch: u8, velocity: f64) {
    let bus = match pitch {
        35 | 36 => 0,
        37..=40 => 1,
        _ => return,
    };
    onsets[bus] = onsets[bus].max(velocity as f32);
}

impl Instrument {
    pub(crate) fn take_drum_onsets(&mut self) -> Option<[f32; 2]> {
        matches!(self.kind, Kind::Kit(_) | Kind::Drums(_))
            .then(|| std::mem::take(&mut self.drum_onsets))
    }

    pub(crate) fn probe_state(&self, p: &[f64], state: &mut [f32; 16]) -> crate::live::ProbeFamily {
        use crate::live::ProbeFamily as F;
        match &self.kind {
            Kind::Scanned(rings) => {
                let latest = self
                    .voices
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| v.active)
                    .min_by_key(|(_, v)| (v.age >= v.gate, v.age));
                if let Some((i, _)) = latest {
                    rings[i].probe(state);
                } else {
                    state[..14].fill(0.5);
                    state[14..].fill(0.);
                }
                F::Scanned
            }
            Kind::Sacred(e) => {
                e.probe(state);
                F::Sacred
            }
            Kind::Chimera(e) => {
                let (x, y) = e.sounding_xy(&chimera_params(p));
                state[..2].copy_from_slice(&[x, y]);
                F::Chimera
            }
            Kind::Tanpura(e) => {
                state[..4].copy_from_slice(&e.geometry(&tanpura_params(p)));
                F::Tanpura
            }
            Kind::Kit(e) => {
                state[..7].copy_from_slice(&e.geometry());
                F::Kit
            }
            Kind::Kala(e) => {
                let s = e.snapshot();
                state[..6].copy_from_slice(&s.node_glow);
                state[6] = s.cycle_phase;
                state[7] = s.sam_flash;
                F::Kala
            }
            _ => F::Other,
        }
    }

    pub(crate) fn clear(&mut self) {
        self.voices.fill(Voice::default());
        self.drum_onsets = [0.; 2];
        self.sustain_down = false;
        self.previous_ratio = None;
        self.pitch_bend = Ramp::new(0.0);
        match &mut self.kind {
            Kind::Scanned(rings) => rings.fill(Ring::default()),
            Kind::Texture(clouds, _) => clouds.fill(Cloud::default()),
            Kind::Chimera(engine) => engine.clear(),
            Kind::Kala(engine) => **engine = KalaEngine::new(),
            Kind::Guitar(engine) => engine.clear(),
            Kind::Bansuri(engine) => engine.clear(),
            Kind::Kit(engine) => engine.clear(),
            Kind::Sub808(engine) => *engine = Sub808::default(),
            Kind::Tanpura(engine) => engine.clear(),
            Kind::Sacred(engine) => engine.clear(),
            Kind::Sampler(..) | Kind::Drums(..) | Kind::Synth => {}
        }
    }

    /// Allocate voices and grain slots on the control thread.
    pub(crate) fn new(
        kind: &str,
        sound: Option<usize>,
        pads: Vec<Pad>,
        sample: Option<(Arc<SamplerWave>, &'static Sinc)>,
        pad_waves: Option<(Vec<Option<Arc<SamplerWave>>>, &'static Sinc)>,
        corners: Option<[Arc<TimbreDna>; 4]>,
    ) -> Self {
        let count = match kind {
            "texture" => 8,
            "synth" => 16,
            "scanned" => POLYPHONY,
            "kit" => KitEngine::VOICES,
            "sub808" => 1,
            id if SacredKind::from_id(id).is_some() => super::sacred::VOICES,
            _ => 32,
        };
        let corners = corners.filter(|_| kind == "chimera");
        let kind = match kind {
            "sampler" => {
                let (wave, sinc) = sample.expect("prepared sampler");
                Kind::Sampler(wave, sinc)
            }
            "synth" => Kind::Synth,
            "scanned" => Kind::Scanned(Box::default()),
            "drums" => Kind::Drums(pad_waves),
            "texture" => Kind::Texture(vec![Cloud::default(); count], sample),
            "chimera" => Kind::Chimera(Box::new(ChimeraEngine::with_corners(
                corners.expect("prepared chimera"),
            ))),
            "kala" => Kind::Kala(Box::default()),
            "guitar" => Kind::Guitar(Box::default()),
            "bansuri" => Kind::Bansuri(Box::default()),
            "kit" => Kind::Kit(Box::default()),
            "sub808" => Kind::Sub808(Sub808::default()),
            "tanpura" => Kind::Tanpura(Box::default()),
            id => match SacredKind::from_id(id) {
                Some(k) => Kind::Sacred(Box::new(SacredEngine::new(k))),
                None => unreachable!("validated instrument {kind}"),
            },
        };
        Self {
            kind,
            pure_tuning: false,
            drum_onsets: [0.; 2],
            sound,
            pads,
            voices: vec![Voice::default(); count],
            serial: 0,
            previous_ratio: None,
            sustain_down: false,
            pitch_bend: Ramp::new(0.0),
        }
    }
    pub(crate) fn set_pure_tuning(&mut self, pure_tuning: bool) {
        self.pure_tuning = pure_tuning;
    }

    pub(crate) fn pad_value(&self, pitch: u8, index: usize) -> f64 {
        self.pads[pitch as usize].unwrap().1[index].target()
    }
    pub(crate) fn set_pad(&mut self, pitch: u8, index: usize, value: f64, how: Update) {
        if let Some(Some((_, p))) = self.pads.get_mut(pitch as usize) {
            how.apply(&mut p[index], value);
        }
    }
    pub(crate) fn sustain(&mut self, down: bool, p: &[f64]) {
        self.sustain_down = down;
        match &mut self.kind {
            Kind::Chimera(engine) => return engine.set_sustain(down),
            Kind::Guitar(engine) => return engine.set_sustain(down),
            _ => {}
        }
        if !down {
            if matches!(self.kind, Kind::Drums(..))
                || matches!(self.kind, Kind::Sampler(..))
                    && p[sampler::Slot::one_shot as usize] != 0.
            {
                return;
            }
            for v in self
                .voices
                .iter_mut()
                .filter(|v| v.event.is_none() && v.active && v.sustained)
            {
                v.sustained = false;
                v.gate = v.gate.min(v.age);
            }
        }
    }
    pub(crate) fn pitch_bend(&mut self, semitones: f64) {
        self.pitch_bend.set(semitones, true);
        match &mut self.kind {
            Kind::Chimera(engine) => engine.set_pitch_bend(semitones),
            Kind::Kala(engine) => engine.set_pitch_bend(semitones),
            Kind::Guitar(engine) => engine.set_pitch_bend(semitones),
            Kind::Bansuri(engine) => engine.set_pitch_bend(semitones),
            _ => {}
        }
    }
    /// Strike the Kala pool, if this is a Kala.
    pub(crate) fn drop_stone(&mut self, x: f32, y: f32, velocity: f32) {
        if let Kind::Kala(engine) = &mut self.kind {
            engine.drop_stone(x, y, velocity);
        }
    }
    pub(crate) fn kala_snapshot(&self) -> Option<KalaSnapshot> {
        match &self.kind {
            Kind::Kala(engine) => Some(engine.snapshot()),
            _ => None,
        }
    }
    pub(crate) fn is_kala(&self) -> bool {
        matches!(self.kind, Kind::Kala(_))
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn note_on(
        &mut self,
        pitch: u8,
        cents: f32,
        velocity: f64,
        duration: u64,
        p: &[f64],
        roots: &[u8],
        event: Option<(usize, u64)>,
    ) {
        self.note_on_ornament(
            pitch,
            cents,
            velocity,
            duration,
            p,
            roots,
            event,
            Default::default(),
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn note_on_ornament(
        &mut self,
        pitch: u8,
        cents: f32,
        velocity: f64,
        duration: u64,
        p: &[f64],
        roots: &[u8],
        event: Option<(usize, u64)>,
        contour: OrnamentGate,
    ) {
        if event.is_some() && self.voices.iter().any(|v| v.active && v.event == event) {
            return;
        }
        if let Kind::Sacred(engine) = &mut self.kind {
            // The tracking slot follows the physical voice, including chords struck on
            // exactly one frame. A stolen gate can never turn off its replacement.
            for v in self
                .voices
                .iter_mut()
                .filter(|v| v.active && v.pitch == pitch)
            {
                v.active = false;
            }
            let index = engine.note_on(pitch, cents, velocity as f32, p);
            self.voices[index] = Voice {
                active: true,
                pitch,
                cents,
                velocity,
                gate: duration,
                event,
                ..Default::default()
            };
            return;
        }
        let monophonic = matches!(self.kind, Kind::Sub808(_));
        let replaces_gate = matches!(self.kind, Kind::Tanpura(_));
        if let Some(engine) = self.kind.engine() {
            // The engine lets an earlier note on the same key ring out by itself.
            for v in self
                .voices
                .iter_mut()
                .filter(|v| v.active && (v.pitch == pitch || monophonic))
            {
                v.active = false;
                if replaces_gate {
                    engine.note_off(pitch);
                }
            }
            let index = self
                .voices
                .iter()
                .position(|v| !v.active)
                .unwrap_or_else(|| {
                    let (i, oldest) = self
                        .voices
                        .iter()
                        .enumerate()
                        .max_by_key(|(_, v)| v.age)
                        .unwrap();
                    engine.note_off(oldest.pitch);
                    i
                });
            match &mut self.kind {
                Kind::Bansuri(e) => e.note_on_ornament(pitch, cents, velocity as f32, contour),
                Kind::Chimera(e) => e.note_on_ornament(pitch, cents, velocity as f32, contour),
                Kind::Tanpura(e) => e.note_on_ornament(pitch, cents, velocity as f32, contour),
                Kind::Guitar(e) => {
                    e.note_on_ornament(pitch, cents, velocity as f32, &guitar_params(p), contour);
                }
                Kind::Kit(e) => {
                    record_drum_onset(&mut self.drum_onsets, pitch, velocity);
                    e.note_on_with_tuning(pitch, cents, velocity as f32, kit_params(p).style);
                }
                _ => self
                    .kind
                    .engine()
                    .expect("engine")
                    .note_on(pitch, cents, velocity as f32, p),
            }
            self.voices[index] = Voice {
                active: true,
                pitch,
                cents,
                velocity,
                gate: duration,
                event,
                ..Default::default()
            };
            return;
        }
        let sound = match self.kind {
            Kind::Drums(..) => self
                .pads
                .get(pitch as usize)
                .and_then(|slot| slot.map(|(sound, _)| sound)),
            Kind::Synth | Kind::Scanned(_) => None,
            _ => self.sound,
        };
        if sound.is_none() && !matches!(self.kind, Kind::Synth | Kind::Scanned(_)) {
            return;
        }
        let count = match self.kind {
            Kind::Sampler(..) => p[sampler::Slot::voices as usize] as usize,
            _ => self.voices.len(),
        };
        if matches!(self.kind, Kind::Drums(..)) {
            // The mapping was resolved above. Unmapped live keys never drive a duck.
            record_drum_onset(&mut self.drum_onsets, pitch, velocity);
            let group =
                self.pads[pitch as usize].unwrap().1[pad::Slot::choke_group as usize].target();
            if group != 0. {
                for v in self.voices.iter_mut().filter(|v| v.active) {
                    if self.pads[v.pitch as usize].unwrap().1[pad::Slot::choke_group as usize]
                        .target()
                        == group
                    {
                        v.cut();
                    }
                }
            }
        }
        let voices = &self.voices[..count];
        let scanned = matches!(self.kind, Kind::Scanned(_));
        let Some(index) = voices.iter().position(|v| !v.active).or_else(|| {
            voices
                .iter()
                .enumerate()
                .max_by_key(|(_, v)| {
                    let order = if scanned {
                        self.serial.wrapping_sub(v.onset_order)
                    } else {
                        0
                    };
                    (v.age, order)
                })
                .map(|(i, _)| i)
        }) else {
            return;
        };
        let root = sound.and_then(|s| roots.get(s)).copied().unwrap_or(60);
        let ratio = 2f64.powf((pitch as f64 - f64::from(root) + f64::from(cents) * 0.01) / 12.);
        self.serial = self
            .serial
            .wrapping_add(if scanned { 1 } else { 0x9e3779b9 });
        let mut phase_rng = self.serial.max(1);
        let mut next_unit = || {
            phase_rng ^= phase_rng << 13;
            phase_rng ^= phase_rng >> 17;
            phase_rng ^= phase_rng << 5;
            phase_rng as f64 / u32::MAX as f64
        };
        // Keep voice 0 phase-aligned at 0.0 for crisp single-voice phase coherence;
        // deterministically scatter unison layers 1..8 via self.serial to avoid attack spikes.
        let phases = std::array::from_fn(|i| {
            if i == 0 {
                [0.0, 0.0]
            } else {
                [next_unit(), next_unit()]
            }
        });
        let lfo_sh = 2.0 * next_unit() - 1.0;
        self.voices[index].cut();
        let Voice { cut, cut_left, .. } = self.voices[index];
        self.voices[index] = Voice {
            cut,
            cut_left,
            active: true,
            sustained: false,
            contour,
            pitch,
            cents,
            velocity,
            ratio,
            gate: if matches!(self.kind, Kind::Sampler(..))
                && p[sampler::Slot::one_shot as usize] != 0.
            {
                u64::MAX
            } else {
                duration
            },
            onset_order: self.serial,
            initial_ratio: self.previous_ratio.unwrap_or(ratio),
            event,
            rng: self.serial.max(1),
            phases,
            lfo_sh,
            sound: sound.unwrap_or(0),
            ..Default::default()
        };
        self.previous_ratio = Some(ratio);
        if let Kind::Scanned(rings) = &mut self.kind {
            rings[index].strike(velocity as f32);
        }
        if let Kind::Texture(clouds, _) = &mut self.kind {
            clouds[index] = Cloud {
                rng: self.serial.max(1),
                ..Default::default()
            };
        }
    }
    pub(crate) fn held_keys(&self) -> impl Iterator<Item = (u8, f32, f64)> + '_ {
        self.voices
            .iter()
            .filter(|v| {
                v.event.is_none()
                    && v.active
                    && v.age < v.gate
                    && !matches!(self.kind, Kind::Drums(..))
            })
            .map(|v| (v.pitch, v.cents, v.velocity))
    }

    pub(crate) fn release(&mut self, pitch: u8, p: &[f64]) {
        if matches!(
            self.kind,
            Kind::Chimera(_) | Kind::Guitar(_) | Kind::Bansuri(_)
        ) || matches!(self.kind, Kind::Sub808(_)) && !self.sustain_down
        {
            let mut held = false;
            for v in self
                .voices
                .iter_mut()
                .filter(|v| v.event.is_none() && v.pitch == pitch && v.active)
            {
                v.active = false;
                held = true;
            }
            if held && let Some(engine) = self.kind.engine() {
                engine.note_off(pitch);
            }
            return;
        }
        if matches!(self.kind, Kind::Drums(..))
            || matches!(self.kind, Kind::Sampler(..)) && p[sampler::Slot::one_shot as usize] != 0.
        {
            return;
        }
        for v in self
            .voices
            .iter_mut()
            .filter(|v| v.event.is_none() && v.pitch == pitch && v.active)
        {
            if self.sustain_down {
                v.sustained = true;
            } else {
                v.gate = v.gate.min(v.age);
            }
        }
    }
    pub(crate) fn sounding(&self) -> bool {
        match &self.kind {
            Kind::Chimera(engine) => engine.sounding(),
            Kind::Kala(engine) => engine.sounding(),
            Kind::Guitar(engine) => engine.sounding(),
            Kind::Bansuri(engine) => engine.sounding(),
            Kind::Kit(engine) => engine.sounding(),
            Kind::Sub808(engine) => engine.sounding(),
            Kind::Tanpura(engine) => engine.sounding(),
            Kind::Sacred(engine) => engine.sounding(),
            _ => self.voices.iter().any(|v| v.active || v.cut_left != 0),
        }
    }

    pub(crate) fn end_sequence(&mut self) {
        for v in self.voices.iter_mut().filter(|v| v.event.is_some()) {
            match self.kind.engine() {
                Some(engine) if v.active => {
                    v.active = false;
                    engine.note_off(v.pitch);
                }
                _ => v.cut(),
            }
        }
    }

    pub(crate) fn inherit(&mut self, old: &mut Self) {
        // The prepared instrument owns the new sample indices and pad targets.
        match (&mut self.kind, &mut old.kind) {
            (Kind::Texture(a, _), Kind::Texture(b, _)) => std::mem::swap(a, b),
            (Kind::Scanned(a), Kind::Scanned(b)) => std::mem::swap(a, b),
            // Same corners: the playing engine carries on.
            (Kind::Chimera(a), Kind::Chimera(b)) => std::mem::swap(a, b),
            (Kind::Kala(a), Kind::Kala(b)) => std::mem::swap(a, b),
            (Kind::Guitar(a), Kind::Guitar(b)) => std::mem::swap(a, b),
            (Kind::Bansuri(a), Kind::Bansuri(b)) => std::mem::swap(a, b),
            (Kind::Sub808(a), Kind::Sub808(b)) => std::mem::swap(a, b),
            (Kind::Kit(a), Kind::Kit(b)) => std::mem::swap(a, b),
            (Kind::Tanpura(a), Kind::Tanpura(b)) => std::mem::swap(a, b),
            (Kind::Sacred(a), Kind::Sacred(b)) => std::mem::swap(a, b),
            _ => {}
        }
        std::mem::swap(&mut self.voices, &mut old.voices);
        self.drum_onsets = old.drum_onsets;
        self.serial = old.serial;
        self.previous_ratio = old.previous_ratio;
        self.sustain_down = old.sustain_down;
        self.pitch_bend = old.pitch_bend;
        for (next, before) in self.pads.iter_mut().zip(&old.pads) {
            if let (Some((_, next)), Some((_, before))) = (next, before) {
                for (next, before) in next.iter_mut().zip(before) {
                    next.inherit(*before);
                }
            }
        }
        for v in &mut self.voices {
            v.sound = self
                .sound
                .or_else(|| self.pads[v.pitch as usize].map(|p| p.0))
                .unwrap_or(0);
        }
    }

    pub(crate) fn map_sequence(
        &mut self,
        notes: &[Option<usize>],
        mut remaining: impl FnMut(usize, u64) -> Option<u64>,
    ) {
        for v in self.voices.iter_mut().filter(|v| v.active) {
            let Some((old, lap)) = v.event else { continue };
            let Some((index, new_remaining)) =
                notes[old].and_then(|index| remaining(index, lap).map(|left| (index, left)))
            else {
                match self.kind.engine() {
                    Some(engine) => {
                        v.active = false;
                        engine.note_off(v.pitch);
                    }
                    None => v.cut(),
                }
                continue;
            };
            v.event = Some((index, lap));
            if v.age < v.gate && v.gate != u64::MAX {
                v.gate = v.age + new_remaining;
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn process(
        &mut self,
        p: &[f64],
        sounds: &[impl AsRef<[Frame]>],
        tempo: f64,
        transport: bool,
    ) -> Frame {
        self.process_at(p, sounds, tempo, transport, 0, 4.)
    }

    pub(crate) fn process_at(
        &mut self,
        p: &[f64],
        sounds: &[impl AsRef<[Frame]>],
        tempo: f64,
        transport: bool,
        timeline_frame: u64,
        beats_per_bar: f64,
    ) -> Frame {
        if let Some(engine) = self.kind.engine() {
            let bend = self.pitch_bend.next();
            for v in self.voices.iter_mut().filter(|v| v.active) {
                v.age += 1;
                if v.age >= v.gate {
                    v.active = false;
                    engine.note_off(v.pitch);
                }
            }
            return match &mut self.kind {
                Kind::Kala(engine) => engine.render_at_transport(
                    &kala_params(p),
                    transport,
                    tempo,
                    timeline_frame,
                    beats_per_bar,
                ),
                Kind::Chimera(engine) => engine
                    .render_frame(&chimera_params(p))
                    .map(|x| x * CHIMERA_TRIM),
                Kind::Guitar(engine) => engine.render_frame(&guitar_params(p)),
                Kind::Sacred(engine) => {
                    engine.set_bend(bend as f32);
                    engine.sample(p)
                }
                Kind::Bansuri(engine) => {
                    engine.render_with_glide(&bansuri_params(p), self.pure_tuning)
                }
                Kind::Sub808(engine) => engine.sample(p, bend),
                Kind::Kit(engine) => engine.render_frame(&kit_params(p)),
                Kind::Tanpura(engine) => {
                    let mut params = tanpura_params(p);
                    params.autonomous &= transport;
                    engine.sample(&params)
                }
                _ => unreachable!("only engines render here"),
            };
        }
        let mut output = [0.; 2];
        let bend_semi = self.pitch_bend.next();
        let bend_ratio = if bend_semi == 0.0 {
            1.0
        } else {
            2f64.powf(bend_semi / 12.0)
        };
        // Use a single pad control value per frame, even for overlapping hits.
        let mut ticked = 0u128;
        for (i, slot) in self.voices.iter_mut().enumerate() {
            if !slot.active && slot.cut_left == 0 {
                continue;
            }
            if matches!(&self.kind, Kind::Sampler(..))
                && i >= p[sampler::Slot::voices as usize] as usize
            {
                slot.cut();
            }
            let mut frame = [0.; 2];
            if slot.active {
                let (bend, amplitude, _) = slot.contour.eval(slot.age);
                let bend_ratio = if bend == 0. {
                    bend_ratio
                } else {
                    bend_ratio * 2f64.powf(f64::from(bend) / 1200.)
                };
                let signal = match &mut self.kind {
                    Kind::Sampler(wave, sinc) => sampler_frame(
                        slot,
                        p,
                        sounds[slot.sound].as_ref().len(),
                        wave,
                        sinc,
                        bend_ratio,
                    ),
                    Kind::Drums(waves) => {
                        let pad = &mut self.pads[slot.pitch as usize].as_mut().unwrap().1;
                        let bit = 1u128 << slot.pitch;
                        let knobs = if ticked & bit == 0 {
                            ticked |= bit;
                            pad.each_mut().map(Ramp::next)
                        } else {
                            pad.each_ref().map(Ramp::value)
                        };
                        let wave = waves.as_ref().and_then(|(w, sinc)| {
                            w[slot.pitch as usize].as_deref().map(|w| (w, *sinc))
                        });
                        drum_frame(slot, p, sounds[slot.sound].as_ref(), knobs, wave)
                    }
                    Kind::Texture(clouds, wave) => texture_frame(
                        slot,
                        p,
                        sounds[slot.sound].as_ref(),
                        &mut clouds[i],
                        wave.as_ref().map(|(w, s)| (w.as_ref(), *s)),
                        bend_ratio,
                    ),
                    Kind::Scanned(rings) => {
                        use knobs::scanned::Slot::*;
                        let hz = 261.6255653 * gliding(slot, p[glide_ms as usize]) * bend_ratio;
                        let level = envelope(
                            slot,
                            p[attack_ms as usize],
                            p[decay_ms as usize],
                            p[sustain as usize],
                            p[release_ms as usize],
                        );
                        let finger_down = slot.age < slot.gate && !slot.sustained;
                        let x = rings[i].sample(p, hz, finger_down, slot.velocity as f32);
                        [level * x; 2]
                    }
                    Kind::Synth => synth_frame(slot, p, tempo, bend_ratio),
                    Kind::Chimera(_)
                    | Kind::Kala(_)
                    | Kind::Guitar(_)
                    | Kind::Bansuri(_)
                    | Kind::Sub808(_)
                    | Kind::Kit(_)
                    | Kind::Tanpura(_)
                    | Kind::Sacred(_) => unreachable!("engines render above"),
                };
                if slot.active {
                    let velocity = if matches!(self.kind, Kind::Sampler(..)) {
                        1. - (1. - slot.velocity) * p[sampler::Slot::velocity_level as usize]
                    } else {
                        slot.velocity
                    };
                    let gain = fade(slot.age as f64, EDGE as f64) * velocity as f32 * amplitude;
                    frame = signal.map(|x| x * gain);
                    slot.age += 1;
                }
            }
            if slot.cut_left > 0 {
                let gain = fade(slot.cut_left as f64, TRANSITION as f64);
                for (sample, previous) in frame.iter_mut().zip(slot.cut) {
                    *sample += previous * gain;
                }
                slot.cut_left -= 1;
            }
            slot.last = frame;
            for c in 0..2 {
                output[c] += frame[c];
            }
        }
        output
    }
}

/// Map the `chimera` knob block onto the engine's controls. The rack uses the same
/// mapping to draw the pad and spectrum.
pub fn chimera_params(p: &[f64]) -> ChimeraParams {
    use knobs::chimera::Slot::*;
    let k = |s: knobs::chimera::Slot| p[s as usize] as f32;
    ChimeraParams {
        morph_x: k(morph_x),
        morph_y: k(morph_y),
        attack_graft: k(attack_graft),
        attack_corner: match p[attack_corner as usize] as u8 {
            0 => AttackCorner::Morph,
            2 => AttackCorner::B,
            3 => AttackCorner::C,
            4 => AttackCorner::D,
            _ => AttackCorner::A,
        },
        body_warp: k(body_warp),
        formant_shift: k(formant_shift),
        breath: k(breath),
        orbit_rate_hz: k(orbit_rate_hz),
        orbit_depth: k(orbit_depth),
        orbit_shape: match p[orbit_shape as usize] as u8 {
            0 => OrbitShape::Off,
            2 => OrbitShape::Figure8,
            3 => OrbitShape::Drift,
            4 => OrbitShape::Chaos,
            _ => OrbitShape::Lissajous,
        },
        mutate: k(mutate),
        stereo_spread: k(stereo_spread),
        attack_ms: k(attack_ms),
        decay_ms: k(decay_ms),
        sustain: k(sustain),
        release_ms: k(release_ms),
        cutoff_hz: k(cutoff_hz),
        resonance: k(resonance),
        glide_ms: k(glide_ms),
        faces: (k(faces) as usize).min(64),
    }
}

/// Concave attack curve mapping 0..1 -> 0..1 with exact endpoints.
#[inline]
fn curve_attack(t: f64) -> f64 {
    const K: f64 = 1.0;
    let denom = 1.0 - (-K).exp();
    (1.0 - (-K * t).exp()) / denom
}

/// Exponential decay curve mapping 0..1 -> 1..0 with exact endpoints.
#[inline]
fn curve_decay(t: f64) -> f64 {
    const K: f64 = 2.5;
    let end = (-K).exp();
    ((-K * t).exp() - end) / (1.0 - end)
}

/// Exponential release curve mapping 0..1 -> 1..0 with exact endpoints.
#[inline]
fn curve_release(t: f64) -> f64 {
    const K: f64 = 1.2;
    let end = (-K).exp();
    ((-K * t).exp() - end) / (1.0 - end)
}

fn envelope(v: &mut Voice, attack_ms: f64, decay_ms: f64, sustain: f64, release_ms: f64) -> f32 {
    let age = v.age as f64;
    let level = if v.age < v.gate {
        let attack = attack_ms * (RATE / 1000.);
        let decay = decay_ms * (RATE / 1000.);
        if age < attack {
            curve_attack(age / attack)
        } else if age < attack + decay {
            sustain + (1. - sustain) * curve_decay((age - attack) / decay)
        } else {
            sustain
        }
    } else {
        if v.age == v.gate {
            v.release_level = v.last_level;
        }
        let elapsed = (v.age - v.gate) as f64;
        let length = (release_ms * (RATE / 1000.)).max(EDGE as f64);
        if elapsed >= length {
            v.active = false;
            v.last_level = 0.;
            return 0.;
        }
        v.release_level * curve_release(elapsed / length)
    };
    v.last_level = level;
    level as f32
}

#[inline]
fn interp_cubic(sound: &[Frame], position: f64) -> Frame {
    let len = sound.len();
    if len == 1 {
        return sound[0];
    }
    let last = len - 1;
    let i1 = (position.floor() as isize).clamp(0, last as isize) as usize;
    let t = (position - i1 as f64).clamp(0.0, 1.0) as f32;
    let i0 = i1.saturating_sub(1);
    let i2 = (i1 + 1).min(last);
    let i3 = (i1 + 2).min(last);
    std::array::from_fn(|c| {
        let y0 = sound[i0][c];
        let y1 = sound[i1][c];
        let y2 = sound[i2][c];
        let y3 = sound[i3][c];
        let c0 = y1;
        let c1 = 0.5 * (y2 - y0);
        let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
        let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
        ((c3 * t + c2) * t + c1) * t + c0
    })
}

fn sampler_frame(
    v: &mut Voice,
    p: &[f64],
    length: usize,
    wave: &SamplerWave,
    sinc: &Sinc,
    bend_ratio: f64,
) -> Frame {
    use sampler::Slot::*;
    let n = length as f64;
    let begin = p[start as usize] * n;
    let finish = p[end as usize] * n;
    let backwards = p[reverse as usize] != 0.;
    if v.age == 0 {
        v.cursor = if backwards {
            (finish - 1.).max(begin)
        } else {
            begin
        };
    }
    let loop_a = (p[loop_start as usize] * n).max(begin);
    let loop_b = (p[loop_end as usize] * n).min(finish);
    let span = loop_b - loop_a;
    let looping = p[loop_on as usize] != 0. && p[one_shot as usize] == 0. && span >= 1.;
    if looping && ((!backwards && v.cursor >= loop_b) || (backwards && v.cursor < loop_a)) {
        v.cursor = loop_a + (v.cursor - loop_a).rem_euclid(span);
        v.wrapped = true;
    }
    if v.cursor < begin || v.cursor >= finish || v.cursor >= n {
        v.cut();
        return [0.; 2];
    }
    let speed = gliding(v, p[glide_ms as usize])
        * bend_ratio
        * 2f64.powf((p[tune_semitones as usize] + 0.01 * p[fine_cents as usize]) / 12.);
    let xfade_frames = p[loop_xfade_ms as usize] * (RATE / 1000.) * speed;
    // Clamp total crossfade length to half the loop span (seam is half-width on each side).
    let seam = (xfade_frames * 0.5).min(span * 0.25);
    let mut x = wave.read(sinc, v.cursor, speed);
    if looping && seam > 0. {
        let to_end = loop_b - v.cursor;
        let from_start = v.cursor - loop_a;
        if to_end < seam && to_end >= 0. && (!backwards || v.wrapped) {
            let head = wave.read(sinc, v.cursor - span, speed);
            x = mix(x, head, fade(seam - to_end, 2. * seam));
        } else if from_start < seam && from_start >= 0. && (backwards || v.wrapped) {
            let tail = wave.read(sinc, v.cursor + span, speed);
            x = mix(tail, x, fade(seam + from_start, 2. * seam));
        }
    }
    let to_edge = if backwards {
        v.cursor - begin
    } else {
        finish - v.cursor
    };
    let edge_gain = if looping {
        1.
    } else {
        fade(to_edge / speed, EDGE as f64)
    };
    v.cursor += if backwards { -speed } else { speed };
    let env = envelope(
        v,
        p[attack_ms as usize],
        p[decay_ms as usize],
        p[sustain as usize],
        p[release_ms as usize],
    );
    let sweep = contour(
        v.age,
        p[filter_attack_ms as usize],
        p[filter_decay_ms as usize],
        0.,
    );
    let hz = p[cutoff_hz as usize]
        * 2f64.powf(
            sweep * p[filter_env_octaves as usize]
                - (1. - v.velocity) * p[velocity_filter as usize],
        );
    v.filter
        .filter(x, hz, p[resonance as usize], p[filter_mode as usize] as u8)
        .map(|y| y * env * edge_gain)
}

fn gliding(v: &Voice, ms: f64) -> f64 {
    if ms == 0. {
        return v.ratio;
    }
    let t = (v.age as f64 / (ms * 48.)).min(1.);
    v.initial_ratio * (v.ratio / v.initial_ratio).powf(t)
}

fn contour(age: u64, attack: f64, decay: f64, sustain: f64) -> f64 {
    let ms = age as f64 / 48.;
    if ms < attack {
        curve_attack(ms / attack)
    } else if ms < attack + decay {
        sustain + (1. - sustain) * curve_decay((ms - attack) / decay)
    } else {
        sustain
    }
}

fn balance(x: Frame, pan: f64) -> Frame {
    [
        x[0] * (1. - pan.max(0.) as f32),
        x[1] * (1. + pan.min(0.) as f32),
    ]
}

/// Constant-power (-3 dB center) stereo pan law for drum pads.
fn constant_power_pan(x: Frame, pan: f64) -> Frame {
    if pan <= -1.0 {
        return [x[0], 0.0];
    }
    if pan >= 1.0 {
        return [0.0, x[1]];
    }
    let angle = (pan + 1.0) * FRAC_PI_4;
    [x[0] * angle.cos() as f32, x[1] * angle.sin() as f32]
}

fn drum_frame(
    v: &mut Voice,
    p: &[f64],
    sample: &[Frame],
    pad: [f64; 5],
    wave: Option<(&SamplerWave, &Sinc)>,
) -> Frame {
    use pad::Slot::*;
    if v.cursor >= sample.len() as f64 {
        v.active = false;
        return [0.; 2];
    }
    let speed = 2f64.powf(pad[pitch_semitones as usize] / 12.);
    let x = if speed == 1.0 && v.cursor.fract() == 0.0 {
        sample[v.cursor as usize]
    } else {
        match wave {
            Some((w, sinc)) => w.read(sinc, v.cursor, speed),
            None => interp_cubic(sample, v.cursor),
        }
    };
    let edge = fade((sample.len() as f64 - v.cursor) / speed, EDGE as f64);
    v.cursor += speed;
    let gain = amp(p[drums::Slot::gain_db as usize] + pad[gain_db as usize]) as f32;
    let decay = pad[decay_ms as usize];
    let envelope = if decay > 0. {
        0.001f64.powf(v.age as f64 / (48. * decay)) as f32
    } else {
        1.
    };
    constant_power_pan(x.map(|s| s * gain * envelope * edge), pad[pan as usize])
}

fn texture_frame(
    v: &mut Voice,
    p: &[f64],
    sample: &[Frame],
    cloud: &mut Cloud,
    wave: Option<(&SamplerWave, &Sinc)>,
    bend_ratio: f64,
) -> Frame {
    use texture::Slot::*;
    if sample.is_empty() {
        v.active = false;
        return [0.; 2];
    }
    let env = envelope(v, p[attack_ms as usize], 0., 1., p[release_ms as usize]);
    let duration = p[grain_ms as usize] * (RATE / 1000.);
    let density = p[density_hz as usize];
    let rate = v.ratio * bend_ratio * 2f64.powf(p[pitch_semitones as usize] / 12.);
    let max_pos = (sample.len() - 1) as f64;
    let frozen = p[freeze as usize] >= 0.5;
    let live_center = (p[position as usize]
        + (TAU * 0.11 * v.age as f64 / RATE).sin() * 0.5 * p[drift as usize])
        .clamp(0., 1.);
    let center = if frozen {
        *cloud.frozen_pos.get_or_insert(live_center)
    } else {
        cloud.frozen_pos = None;
        live_center
    };

    if cloud.timer <= 0. {
        let offset = 0.5 * cloud.noise() * p[randomness as usize];
        let pan = cloud.noise() * p[spread as usize];
        let scatter = 2f64.powf(cloud.noise() * p[scatter_semitones as usize] / 12.);
        let backwards = (cloud.noise() + 1.) * 0.5 < p[reverse_probability as usize];
        let speed = if backwards { -scatter } else { scatter };
        let travel = (duration * (rate * speed).abs()).min(max_pos);
        let raw_cursor = (center + offset).clamp(0., 1.) * max_pos;
        // Keep grain inside [0, max_pos] without jumping across non-looping boundaries.
        let cursor = if max_pos <= 0.0 {
            0.0
        } else if speed >= 0.0 {
            raw_cursor.min((max_pos - travel).max(0.0))
        } else {
            raw_cursor.max(travel.min(max_pos))
        };
        if let Some(g) = cloud.grains.iter_mut().find(|g| !g.active) {
            *g = Grain {
                active: true,
                phase: 0.,
                phase_step: 1. / duration,
                cursor,
                balance: pan as f32,
                speed,
            };
        }
        cloud.timer += RATE / density;
    }
    cloud.timer -= 1.;
    let mut x = [0.; 2];
    for g in cloud.grains.iter_mut().filter(|g| g.active) {
        let window = (0.5 - 0.5 * (TAU * g.phase).cos()) as f32;
        let step = rate * g.speed;
        let sample_val = match wave {
            Some((w, sinc)) if step.abs() > 1.0 => w.read(sinc, g.cursor, step.abs()),
            _ => interp_cubic(sample, g.cursor),
        };
        let y = balance(sample_val, g.balance as f64);
        for c in 0..2 {
            x[c] += y[c] * window;
        }
        if max_pos > 0.0 {
            let next_pos = g.cursor + step;
            if next_pos < 0.0 {
                g.cursor = (-next_pos).min(max_pos);
                g.speed = -g.speed;
            } else if next_pos > max_pos {
                g.cursor = (2.0 * max_pos - next_pos).max(0.0);
                g.speed = -g.speed;
            } else {
                g.cursor = next_pos;
            }
        }
        g.phase += g.phase_step;
        g.active = g.phase < 1.;
    }
    let overlap = (duration * density / (2. * RATE)).max(1.) as f32;
    let norm = overlap.sqrt();
    x.map(|s| s * env / norm)
}

// Polynomial band-limited steps suppress aliases at oscillator discontinuities.
fn blep(phase: f64, step: f64) -> f64 {
    if phase < step {
        let t = phase / step;
        t + t - t * t - 1.
    } else if phase > 1. - step {
        let t = (phase - 1.) / step;
        t * t + t + t + 1.
    } else {
        0.
    }
}

fn oscillator(wave: u8, phase: f64, step: f64, pw: f64) -> f64 {
    match wave {
        1 => {
            let dc = 2. * pw - 1.;
            (if phase < pw { 1. } else { -1. }) - dc + blep(phase, step)
                - blep((phase + 1. - pw).fract(), step)
        }
        2 => 1. - 4. * (phase - 0.5).abs(),
        3 => (TAU * phase).sin(),
        _ => 2. * phase - 1. - blep(phase, step),
    }
}

fn lfo_sample(wave: u8, phase: f64, sh: f64) -> f64 {
    match wave {
        1 => {
            // Triangle in -1..1 starting at 0
            let p = (phase + 0.25).fract();
            1. - 4. * (p - 0.5).abs()
        }
        2 => 2. * phase - 1.,
        3 => {
            if phase < 0.5 {
                1.
            } else {
                -1.
            }
        }
        4 => sh,
        _ => (TAU * phase).sin(),
    }
}

fn synth_frame(v: &mut Voice, p: &[f64], tempo: f64, bend_ratio: f64) -> Frame {
    use synth::Slot::*;
    // Advance stateful LFO phase accumulator so rate automation never jumps phase.
    let lfo_hz = if p[lfo_sync as usize] >= 0.5 {
        tempo / (60.0 * p[lfo_beats as usize])
    } else {
        p[lfo_rate_hz as usize]
    };
    let lfo = lfo_sample(p[lfo_wave as usize] as u8, v.lfo_phase, v.lfo_sh) * p[lfo_depth as usize];
    v.lfo_phase += lfo_hz / RATE;
    if v.lfo_phase >= 1.0 {
        v.lfo_phase = v.lfo_phase.fract();
        v.rng ^= v.rng << 13;
        v.rng ^= v.rng >> 17;
        v.rng ^= v.rng << 5;
        v.lfo_sh = 2. * (v.rng as f64 / u32::MAX as f64) - 1.;
    }

    let target = p[lfo_target as usize] as u8;
    let mut base = 261.6255653 * gliding(v, p[glide_ms as usize]) * bend_ratio / RATE;
    if target == 0 {
        base *= 2f64.powf(lfo / 12.);
    }
    let detune = 2f64.powf(p[detune_cents as usize] / 1200.);
    let count = p[unison as usize] as usize;
    let pw = p[pulse_width as usize];
    let norm = (count as f64).sqrt();
    let mut raw = [0.; 2];
    for (i, phases) in v.phases[..count].iter_mut().enumerate() {
        let pan = if count == 1 {
            0.
        } else {
            2. * i as f64 / (count - 1) as f64 - 1.
        };
        let step = (base * 2f64.powf(pan * p[spread_cents as usize] / 1200.)).min(0.49);
        let step_b = (step * detune).min(0.49);
        let a = oscillator(p[wave_a as usize] as u8, phases[0], step, pw);
        let b = oscillator(p[wave_b as usize] as u8, phases[1], step_b, pw);
        phases[0] = (phases[0] + step).fract();
        phases[1] = (phases[1] + step_b).fract();
        let y = (a + (b - a) * p[osc_mix as usize]) / norm;
        raw[0] += y * (1. - pan * 0.55);
        raw[1] += y * (1. + pan * 0.55);
    }
    v.rng ^= v.rng << 13;
    v.rng ^= v.rng >> 17;
    v.rng ^= v.rng << 5;
    let extra = p[sub as usize] * (TAU * v.sub_phase).sin()
        + p[noise as usize] * (2. * v.rng as f64 / u32::MAX as f64 - 1.);
    v.sub_phase = (v.sub_phase + base * 0.5).fract();
    let mut sweep = contour(
        v.age.min(v.gate),
        p[filter_attack_ms as usize],
        p[filter_decay_ms as usize],
        p[filter_sustain as usize],
    );
    if v.age >= v.gate {
        let release = p[filter_release_ms as usize] * 48.;
        sweep *= if release > 0. {
            curve_release(((v.age - v.gate) as f64 / release).min(1.0))
        } else {
            0.
        };
    }
    let hz = p[cutoff_hz as usize]
        * 2f64.powf(
            sweep * p[filter_env_octaves as usize] + if target == 1 { 2. * lfo } else { 0. }
                - (1. - v.velocity) * p[velocity_filter as usize],
        );
    let env = envelope(
        v,
        p[attack_ms as usize],
        p[decay_ms as usize],
        p[sustain as usize],
        p[release_ms as usize],
    );
    let tremolo = if target == 2 {
        1. - 0.5 * (p[lfo_depth as usize] - lfo)
    } else {
        1.
    };
    let sig = raw.map(|y| (y + extra) as f32);
    let q = p[resonance as usize];
    let filtered = match p[filter_mode as usize] as u8 {
        1 => {
            // 24 dB/oct cascaded 4-pole low-pass.
            let stage1 = v.filter.filter(sig, hz, q.sqrt().max(0.707), 0);
            v.filter2.filter(stage1, hz, q, 0)
        }
        2 => {
            v.filter2.reset();
            v.filter.filter(sig, hz, q, 2)
        }
        3 => {
            v.filter2.reset();
            v.filter.filter(sig, hz, q, 1)
        }
        _ => {
            v.filter2.reset();
            v.filter.filter(sig, hz, q, 0)
        }
    };
    filtered.map(|y| y * env * 0.38 * tremolo as f32)
}

/// Map the `kala` knob block onto the engine's controls.
pub fn kala_params(p: &[f64]) -> KalaParams {
    use knobs::kala::Slot::*;
    let k = |s: knobs::kala::Slot| p[s as usize] as f32;
    KalaParams {
        law: match p[law as usize] as u8 {
            1 => KalaLaw::Weave,
            2 => KalaLaw::Drop,
            3 => KalaLaw::Swarm,
            4 => KalaLaw::Mycelium,
            _ => KalaLaw::Cycle,
        },
        matter: match p[matter as usize] as u8 {
            1 => KalaMatter::Wood,
            2 => KalaMatter::Bronze,
            3 => KalaMatter::Obsidian,
            4 => KalaMatter::Water,
            5 => KalaMatter::Ice,
            6 => KalaMatter::Tabla,
            7 => KalaMatter::Clay,
            _ => KalaMatter::Skin,
        },
        cohesion: k(cohesion),
        tension: k(tension),
        body: k(body),
        alive: k(alive),
        speed_hz: k(speed_hz),
        density: k(density),
        sub_weight: k(sub_weight),
        pocket_sway: k(pocket_sway),
        pitch_hz: k(pitch_hz),
        decay_ms: k(decay_ms),
        autonomous: p[autonomous as usize] != 0.,
        tegenstem: k(tegenstem) as u8,
    }
}

/// Map the `guitar` knob block onto the physical-modeled string & chord engine.
pub fn guitar_params(p: &[f64]) -> GuitarParams {
    use knobs::guitar::Slot::*;
    let k = |s: knobs::guitar::Slot| p[s as usize] as f32;
    GuitarParams {
        style: match p[style as usize] as u8 {
            1 => GuitarStyle::Shamisen,
            2 => GuitarStyle::WarmBass,
            3 => GuitarStyle::EmoDrive,
            _ => GuitarStyle::MidwestEmo,
        },
        pick_pos: k(pick_pos),
        twang: k(twang),
        ring: k(ring),
        damping: k(damping),
        body_res: k(body_res),
        decay_ms: k(decay_ms),
        cutoff_hz: k(cutoff_hz),
        stereo_width: k(stereo_width),
        voicing: match p[voicing as usize] as u8 {
            1 => crate::devices::guitar::GuitarVoicing::FacgceMaj9,
            2 => crate::devices::guitar::GuitarVoicing::DaeacAdd9,
            3 => crate::devices::guitar::GuitarVoicing::EmoM11,
            4 => crate::devices::guitar::GuitarVoicing::ClusterBite,
            5 => crate::devices::guitar::GuitarVoicing::OvertoneWall,
            _ => crate::devices::guitar::GuitarVoicing::Single,
        },
        strum_ms: k(strum_ms),
        grit: k(grit),
    }
}

/// Map the `bansuri` knob block onto the bamboo flute / shakuhachi engine.
pub fn bansuri_params(p: &[f64]) -> BansuriParams {
    use knobs::bansuri::Slot::*;
    let k = |s: knobs::bansuri::Slot| p[s as usize] as f32;
    BansuriParams {
        style: match p[style as usize] as u8 {
            1 => BansuriStyle::Shakuhachi,
            _ => BansuriStyle::Bansuri,
        },
        breath: k(breath),
        chiff: k(chiff),
        meend_ms: k(meend_ms),
        vibrato_rate_hz: k(vibrato_rate_hz),
        vibrato_depth: k(vibrato_depth),
        vibrato_delay_ms: k(vibrato_delay_ms),
        overblow: k(overblow),
        warmth: k(warmth),
        attack_ms: k(attack_ms),
        release_ms: k(release_ms),
    }
}

/// Map the `kit` knob block onto the multi-world drum & Taiko engine.
pub fn kit_params(p: &[f64]) -> KitParams {
    use knobs::kit::Slot::*;
    let k = |s: knobs::kit::Slot| p[s as usize] as f32;
    KitParams {
        style: KitStyle::from_index(p[style as usize] as u8),
        punch: k(punch),
        tone: k(tone),
        snare_wire: k(snare_wire),
        room: k(room),
        taiko_depth: k(taiko_depth),
        neural_morph: k(neural_morph),
        clip: k(clip),
        gain_db: k(gain_db),
    }
}

/// Map the tanpura knob block onto the four-string engine.
pub fn tanpura_params(p: &[f64]) -> TanpuraParams {
    use knobs::tanpura::Slot::*;
    let k = |slot: knobs::tanpura::Slot| p[slot as usize] as f32;
    TanpuraParams {
        tuning: TanpuraTuning::from_index(k(tuning) as usize),
        jawari: k(jawari),
        jiva_gap: k(jiva_gap),
        cycle_s: k(cycle_s),
        sympathy: k(sympathy),
        breath: k(breath),
        warmth: k(warmth),
        cutoff_hz: k(cutoff_hz),
        spread: k(spread),
        autonomous: k(autonomous) >= 0.5,
    }
}
