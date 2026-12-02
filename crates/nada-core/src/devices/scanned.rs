//! An audio-rate pickup circles a much slower, implicitly integrated string.
use super::knobs::scanned::Slot;
use crate::{SAMPLE_RATE, dsp::zap};
use std::f32::consts::TAU;

const N: usize = 64;
const LAST: usize = N - 1;
const TICK_RATE: u32 = 240;
const H: f32 = 1. / TICK_RATE as f32;
const MAX_ENERGY: f32 = 1200.;
pub(super) const POLYPHONY: usize = 8;
type Masses = [f32; N];

#[derive(Clone)]
pub(super) struct Ring {
    q: Masses,
    old_q: Masses,
    v: Masses,
    clock: u32,
    phase: f64,
    bow_phase: f32,
    contact: f32,
    dc: f32,
}

impl Default for Ring {
    fn default() -> Self {
        Self {
            q: [0.; N],
            old_q: [0.; N],
            v: [0.; N],
            clock: 0,
            phase: 0.,
            bow_phase: 0.,
            contact: 0.,
            dc: 0.,
        }
    }
}

impl Ring {
    pub(super) fn strike(&mut self, velocity: f32) {
        *self = Self::default();
        for (i, q) in self.q.iter_mut().enumerate() {
            let distance = i.min(N - i) as f32;
            // A rounded, off-centre pluck relative to the pickup's starting phase.
            let bump = (1. - distance / 15.).max(0.);
            *q = (0.25 + 0.55 * velocity) * (bump * bump - 0.16);
        }
        self.old_q = self.q;
        self.phase = 0.25;
        self.contact = velocity;
    }

    pub(super) fn sample(&mut self, p: &[f64], hz: f64, held: bool, velocity: f32) -> f32 {
        self.clock += TICK_RATE;
        if self.clock >= SAMPLE_RATE {
            self.clock -= SAMPLE_RATE;
            let stiffness = 480. + 5200. * (p[Slot::tension as usize] as f32).powi(2);
            let ground = 5. + 85. * p[Slot::gravity as usize] as f32;
            let damping = 0.9 + 14. * p[Slot::damping as usize] as f32;
            self.bow_phase = (self.bow_phase + H * (0.7 + 0.6 * velocity)).fract();
            let stroke = (TAU * self.bow_phase).cos();
            let bow = if held {
                velocity * p[Slot::excite as usize] as f32
            } else {
                0.
            };
            self.contact = bow * stroke.abs();
            self.step(stiffness, ground, damping, 290. * bow * stroke);
        }
        if !held {
            self.contact = 0.;
        }
        let t = self.clock as f32 / SAMPLE_RATE as f32;
        let old = cubic(&self.old_q, self.phase);
        let new = cubic(&self.q, self.phase);
        let pickup = old + t * (new - old);
        self.phase = (self.phase + (hz / f64::from(SAMPLE_RATE)).min(0.49)).fract();
        // Remove the mean displacement, including asymmetric bow pressure.
        self.dc = zap(self.dc + 0.00052 * (pickup - self.dc));
        0.48 * (pickup - self.dc)
    }

    fn step(&mut self, stiffness: f32, ground: f32, damping: f32, bow_force: f32) {
        self.old_q = self.q;
        let mut springs = [0.; N];
        let mut diagonal = [0.; N];
        let mut off = [0.; N];
        for (i, spring) in springs.iter_mut().enumerate() {
            let delta = self.q[(i + 1) & LAST] - self.q[i];
            *spring = stiffness / (1. + delta * delta).sqrt();
            off[i] = -H * H * *spring;
        }
        for i in 0..N {
            let prev = i.wrapping_sub(1) & LAST;
            let next = (i + 1) & LAST;
            let anchor = ground / (1. + self.q[i] * self.q[i]).sqrt();
            let restoring = anchor * self.q[i]
                + springs[prev] * (self.q[i] - self.q[prev])
                + springs[i] * (self.q[i] - self.q[next]);
            let footprint = (1. - i.min(N - i) as f32 / 4.).max(0.);
            self.v[i] += H * (bow_force * footprint - restoring);
            diagonal[i] = 1. + H * damping + H * H * (springs[prev] + springs[i] + anchor);
        }
        solve_cyclic(&diagonal, &off, &mut self.v);
        let mut majorant = 0.;
        for (q, v) in self.q.iter_mut().zip(self.v) {
            *q += H * v;
            majorant += v * v + ground * *q * *q;
        }
        for (i, q) in self.q.iter().enumerate() {
            let delta = q - self.q[(i + 1) & LAST];
            majorant += stiffness * delta * delta;
        }
        // sqrt(1+z²)-1 <= z²/2. Bounding this quadratic also bounds the
        // physical energy with the *current* spring weights after a live edit.
        if majorant > 2. * MAX_ENERGY {
            let scale = (2. * MAX_ENERGY / majorant).sqrt();
            for (q, v) in self.q.iter_mut().zip(&mut self.v) {
                *q *= scale;
                *v *= scale;
            }
        }
    }

    pub(super) fn probe(&self, state: &mut [f32; 16]) {
        let t = self.clock as f32 / SAMPLE_RATE as f32;
        for (i, point) in state[..14].iter_mut().enumerate() {
            let phase = i as f64 / 14.;
            let old = cubic(&self.old_q, phase);
            let position = old + t * (cubic(&self.q, phase) - old);
            *point = 0.5 + 0.5 * position.clamp(-1., 1.);
        }
        state[14] = self.phase as f32;
        state[15] = self.contact;
    }
}

fn cubic(q: &Masses, phase: f64) -> f32 {
    let pos = phase * N as f64;
    let i = pos as usize & LAST;
    let t = pos.fract() as f32;
    let [a, b, c, d] = [i.wrapping_sub(1), i, i + 1, i + 2].map(|j| q[j & LAST]);
    b + 0.5 * t * ((c - a) + t * (2. * a - 5. * b + 4. * c - d + t * (3. * (b - c) + d - a)))
}

/// Remove the seam as one rank-one update. The two right hand sides share a
/// Thomas factorization of the resulting positive definite tridiagonal matrix.
fn solve_cyclic(diagonal: &Masses, off: &Masses, rhs: &mut Masses) {
    let gamma = -diagonal[0];
    let corner = off[LAST];
    let ratio = corner / gamma;
    let mut upper = [0.; N];
    let mut seam = [0.; N];
    let first = (diagonal[0] - gamma).recip();
    upper[0] = off[0] * first;
    rhs[0] *= first;
    seam[0] = gamma * first;
    for i in 1..N {
        let lower = off[i - 1];
        let mut pivot = diagonal[i] - lower * upper[i - 1];
        let source = if i == LAST {
            pivot -= corner * ratio;
            corner
        } else {
            0.
        };
        let inv = pivot.recip();
        upper[i] = off[i] * inv;
        rhs[i] = (rhs[i] - lower * rhs[i - 1]) * inv;
        seam[i] = (source - lower * seam[i - 1]) * inv;
    }
    for i in (0..LAST).rev() {
        rhs[i] -= upper[i] * rhs[i + 1];
        seam[i] -= upper[i] * seam[i + 1];
    }
    let factor = (rhs[0] + ratio * rhs[LAST]) / (1. + seam[0] + ratio * seam[LAST]);
    for (v, s) in rhs.iter_mut().zip(seam) {
        *v -= factor * s;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cyclic_solver_closes_the_seam_and_recovers_known_motion() {
        let expected = std::array::from_fn::<_, N, _>(|i| (i as f32 * 0.43).cos());
        let off = std::array::from_fn(|i| -0.15 - 0.52 * (i as f32 / N as f32));
        let diagonal = std::array::from_fn(|i| 1.1 - off[i.wrapping_sub(1) & LAST] - off[i]);
        let mut rhs = std::array::from_fn(|i| {
            let prev = i.wrapping_sub(1) & LAST;
            off[prev] * expected[prev]
                + diagonal[i] * expected[i]
                + off[i] * expected[(i + 1) & LAST]
        });
        solve_cyclic(&diagonal, &off, &mut rhs);
        assert!(rhs.iter().zip(expected).all(|(v, x)| (v - x).abs() < 5e-6));
    }

    #[test]
    fn pickup_follows_tuned_and_ornamented_gates_and_steals_the_oldest_key() {
        use crate::devices::{Instrument, knobs::scanned::SPEC};
        use crate::live::ProbeFamily;
        use crate::samaveda::{ChantSchool, OrnamentGate, PitchOrnament};

        let p: Vec<_> = SPEC.params.iter().map(|k| k.default).collect();
        let mut inst = Instrument::new("scanned", None, vec![], None, None, None);
        let gate = OrnamentGate::new(
            PitchOrnament::Karsana {
                steps: [-182.4, 0., 0.],
                count: 1,
            },
            ChantSchool::KauthumaZuid,
            0,
            0,
            480,
        );
        let cents = -21.51;
        inst.note_on_ornament(69, cents, 1., u64::MAX, &p, &[], None, gate);
        let mut expected = 0.25;
        for age in 0..960 {
            let sound = inst.process(&p, &[] as &[&[crate::Frame]], 120., true);
            assert!(sound[0].is_finite());
            let hz = 440. * 2f64.powf(f64::from(cents + gate.eval(age).0) / 1200.);
            expected = (expected + hz / f64::from(SAMPLE_RATE)).fract();
        }
        let mut state = [0.; 16];
        assert_eq!(inst.probe_state(&p, &mut state), ProbeFamily::Scanned);
        assert!((f64::from(state[14]) - expected).abs() < 1e-5);
        assert!(state[..14].iter().any(|q| (*q - 0.5).abs() > 0.01));
        assert!(state[15] > 0.);
        inst.sustain(true, &p);
        inst.release(69, &p);
        let mut pedal_peak = 0.0_f32;
        for _ in 0..4800 {
            let frame = inst.process(&p, &[] as &[&[crate::Frame]], 120., true);
            inst.probe_state(&p, &mut state);
            assert_eq!(state[15], 0., "the pedal cannot keep bowing");
            pedal_peak = pedal_peak.max(frame[0].abs());
        }
        assert!(pedal_peak > 1e-3);
        inst.sustain(false, &p);

        inst.clear();
        for key in 60..70 {
            inst.note_on(key, 0., 0.8, u64::MAX, &p, &[], None);
        }
        let mut keys: Vec<_> = inst.held_keys().map(|(key, _, _)| key).collect();
        keys.sort_unstable();
        assert_eq!(keys, (62..70).collect::<Vec<_>>());
        inst.clear();
        inst.probe_state(&p, &mut state);
        assert!(!inst.sounding());
        assert_eq!(state[..14], [0.5; 14]);
        assert_eq!(state[14..], [0.; 2]);
    }

    fn energy(ring: &Ring, stiffness: f32, ground: f32) -> f32 {
        let potential = |delta: f32| delta * delta / ((1. + delta * delta).sqrt() + 1.);
        (0..N)
            .map(|i| {
                0.5 * ring.v[i].powi(2)
                    + stiffness * potential(ring.q[i] - ring.q[(i + 1) & LAST])
                    + ground * potential(ring.q[i])
            })
            .sum()
    }

    #[test]
    fn contact_and_stiffness_edits_are_bounded_and_passive_ring_loses_energy() {
        let mut ring = Ring::default();
        ring.strike(1.);
        for i in 0..960 {
            let (k, g) = if i % 53 < 31 {
                (480., 5.)
            } else {
                (5680., 90.)
            };
            ring.step(k, g, 0.9, 290.);
            assert!(energy(&ring, k, g) < MAX_ENERGY + 0.001);
        }
        let mut e = energy(&ring, 5680., 90.);
        for _ in 0..960 {
            ring.step(5680., 90., 0.9, 0.);
            let next = energy(&ring, 5680., 90.);
            assert!(next <= e + 2e-4);
            e = next;
        }
    }
}
