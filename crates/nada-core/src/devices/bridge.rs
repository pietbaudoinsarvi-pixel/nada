//! Coupled contact resonators with a selective felt damper and strain recovery.
use super::knobs::bridge::{SPEC, Slot};
use crate::dsp::{mix, zap};
use crate::{Frame, SAMPLE_RATE};
use std::f32::consts::TAU;

const RATE: f32 = SAMPLE_RATE as f32;
const DECAYS: [f32; 3] = [0.15, 2.0, 20.0];
const WEIGHTS: [f32; 3] = [0.15, 0.25, 0.60];

fn pole(seconds: f32) -> f32 {
    -(-1.0 / (seconds * RATE)).exp_m1()
}

#[derive(Clone, Copy, Default)]
struct Mode {
    x: f32,
    y: f32,
}

impl Mode {
    fn rotate(&mut self, radians: f32) {
        let (sin, cos) = radians.sin_cos();
        (self.x, self.y) = (cos * self.x - sin * self.y, sin * self.x + cos * self.y);
    }

    fn energy(self) -> f32 {
        self.x * self.x + self.y * self.y
    }

    fn scale(&mut self, gain: f32) {
        self.x = zap(self.x * gain);
        self.y = zap(self.y * gain);
    }
}

/// The quadratic 2:1 interaction is phase-selective. Pay for growth of the
/// lower mode out of energy in the upper one.
fn transfer([low, high]: &mut [Mode; 2], threshold: f32, amount: f32) {
    let energy = high.energy();
    if amount == 0.0 || energy <= threshold * threshold {
        return;
    }
    let growth = amount * (energy.sqrt() - threshold).min(1.0) * 0.02;
    let dx = high.x * low.x + high.y * low.y;
    let dy = high.y * low.x - high.x * low.y;
    if low.x * dx + low.y * dy > 0.0 {
        let before = low.energy();
        let mut next = Mode {
            x: low.x + growth * dx,
            y: low.y + growth * dy,
        };
        let after = next.energy();
        let spent = (after - before).clamp(0.0, energy * 0.08);
        next.scale(((before + spent) / after).sqrt());
        *low = next;
        high.scale((1.0 - spent / energy).sqrt());
    }
}

#[derive(Clone, Copy)]
struct Material {
    detune: f32,
    loss: f32,
    edge: f32,
}

const MATERIALS: [Material; 5] = [
    Material {
        detune: 0.013,
        loss: 2.6,
        edge: 0.75,
    },
    Material {
        detune: 0.020,
        loss: 1.5,
        edge: 1.25,
    },
    Material {
        detune: 0.017,
        loss: 3.8,
        edge: 1.0,
    },
    Material {
        detune: 0.031,
        loss: 1.9,
        edge: 1.1,
    },
    Material {
        detune: 0.008,
        loss: 5.2,
        edge: 0.47,
    },
];

#[derive(Default)]
struct Contact {
    bodies: [[Mode; 2]; 2],
    previous: f32,
}

impl Contact {
    fn process(
        &mut self,
        input: f32,
        gap: f32,
        controls: &Controls,
        damage: f32,
        felt: f32,
    ) -> f32 {
        let m = controls.material;
        let contact = controls.contact;
        let motion = self.bodies[0][0].x - self.bodies[1][0].x;
        // Motion colors the driven contact. The unforced modes exchange only stored energy.
        let compression = (input + 0.34 * motion * input.abs().min(1.0) - gap).max(0.0);
        let knee = 0.1 + 2.0 * controls.curve;
        let force = contact * compression * compression / (knee + compression);
        let velocity = if input == 0.0 {
            0.0
        } else {
            input - self.previous
        };
        self.previous = input;

        let fundamental = TAU * controls.pitch_hz / RATE;
        let ring = 1.0 - m.loss / RATE;
        let wedge = 1.0 - felt * 660.0 / RATE;
        for (body, modes) in self.bodies.iter_mut().enumerate() {
            let pitch = fundamental * (1.0 + m.detune * (2.0 * body as f32 - 1.0));
            let low_drive = 0.24 * velocity + 1.4 * pitch * input + 0.3 * pitch * force;
            let high_drive = (0.15 * velocity + pitch * force) * m.edge * (1.0 - 0.7 * damage);
            modes[0].rotate(pitch * (1.0 - 0.012 * damage));
            modes[1].rotate(pitch * (2.0 - 0.15 * damage));
            transfer(modes, 0.04 + controls.threshold * 0.52, controls.transfer);
            let damping = if body == 0 { ring } else { ring * wedge };
            modes[0].scale(damping);
            modes[1].scale(damping * (1.0 - (5.0 + 56.0 * damage) / RATE));
            // The two bodies initially move against each other through the bridge.
            let drive = if body == 0 { 1.0 } else { -0.85 };
            modes[0].y = (modes[0].y + drive * low_drive).clamp(-2.0, 2.0);
            modes[1].y = (modes[1].y + drive * high_drive).clamp(-2.0, 2.0);
        }
        let [a, b] = &mut self.bodies;
        // An equal and opposite exchange of the two bodies' quadratures.
        let coupling = fundamental * (0.012 + contact * 0.025);
        let direct = (1.0 - coupling * coupling).sqrt();
        for (a, b) in a.iter_mut().zip(b.iter_mut()) {
            (a.x, b.x) = (direct * a.x + coupling * b.x, direct * b.x - coupling * a.x);
            (a.y, b.y) = (direct * a.y + coupling * b.y, direct * b.y - coupling * a.y);
        }
        0.68 * (a[0].x + b[0].x) + 0.32 * (a[1].x + b[1].x) + 0.26 * force
    }
}

struct Controls {
    contact: f32,
    release: f32,
    wear: f32,
    transfer: f32,
    mix: f32,
    curve: f32,
    threshold: f32,
    material: Material,
    pitch_hz: f32,
}

pub(crate) struct Bridge {
    channels: [Contact; 2],
    values: [f32; SPEC.params.len()],
    material: Material,
    strain: [f32; 3],
    recovery: [f32; 3],
    smooth: f32,
    attack: f32,
    fast_pole: f32,
    slow_pole: f32,
    fast: f32,
    slow: f32,
    wedge: f32,
    released: bool,
    primed: bool,
    release_age: Option<u64>,
    damage: f32,
}

impl Bridge {
    pub(crate) fn new() -> Self {
        Self {
            channels: Default::default(),
            values: [0.0; SPEC.params.len()],
            material: MATERIALS[0],
            strain: [0.0; 3],
            recovery: DECAYS.map(pole),
            smooth: pole(0.003),
            attack: pole(0.018),
            fast_pole: pole(0.002),
            slow_pole: pole(0.035),
            fast: 0.0,
            slow: 0.0,
            wedge: 0.0,
            released: false,
            primed: false,
            release_age: None,
            damage: 0.0,
        }
    }

    fn body_energy(&self) -> [f32; 2] {
        std::array::from_fn(|body| {
            self.channels
                .iter()
                .flat_map(|channel| channel.bodies[body])
                .map(Mode::energy)
                .sum::<f32>()
        })
    }

    pub(crate) fn geometry(&self) -> [f32; 4] {
        let [a, b] = self.body_energy();
        [self.wedge, self.damage, a, b]
    }

    pub(crate) fn fill_visual(&self, out: &mut crate::live::VisualTelemetry) -> bool {
        if self.values[Slot::mix as usize] <= 1e-6 {
            return false;
        }
        let energy = self.body_energy();
        if let Some(age) = self.release_age
            && age <= 4 * u64::from(crate::SAMPLE_RATE)
        {
            out.release_frame = out.frame.saturating_sub(age);
        }
        out.body_energy = energy;
        out.felt_damage_turing[0] = self.wedge;
        out.felt_damage_turing[1] = self.damage;
        energy.iter().any(|&x| x > 1e-10)
    }

    fn controls(&mut self, params: &[f64]) -> Controls {
        for ((value, &target), spec) in self.values.iter_mut().zip(params).zip(SPEC.params) {
            let target = if target.is_finite() {
                target
            } else {
                spec.default
            }
            .clamp(spec.min, spec.max) as f32;
            if spec.name == "material" || !self.primed {
                *value = target;
            } else {
                *value += self.smooth * (target - *value);
            }
        }
        self.primed = true;
        let p = |slot: Slot| self.values[slot as usize];
        let material = MATERIALS[p(Slot::material) as usize];
        let approach = |value: &mut f32, target: f32| *value += self.smooth * (target - *value);
        approach(&mut self.material.detune, material.detune);
        approach(&mut self.material.loss, material.loss);
        approach(&mut self.material.edge, material.edge);
        Controls {
            contact: p(Slot::contact),
            release: p(Slot::felt_release),
            wear: p(Slot::wear),
            transfer: p(Slot::saturate_2to1),
            mix: p(Slot::mix),
            curve: p(Slot::curve),
            threshold: p(Slot::threshold),
            material: self.material,
            pitch_hz: p(Slot::pitch_hz),
        }
    }

    fn wear(&mut self, level: f32) -> f32 {
        let strain = ((level - 0.23) * 1.6).clamp(0.0, 1.0);
        for (held, recovery) in self.strain.iter_mut().zip(self.recovery) {
            *held = if strain > *held {
                *held + self.attack * (strain - *held)
            } else {
                zap(*held * (1.0 - recovery))
            };
        }
        self.strain.iter().zip(WEIGHTS).map(|(x, w)| x * w).sum()
    }

    pub(crate) fn process(
        &mut self,
        input: Frame,
        sidechain: Option<Frame>,
        params: &[f64],
        release: bool,
    ) -> Frame {
        let controls = self.controls(params);
        let bounded = |sample| zap(sample).clamp(-4.0, 4.0);
        let input = input.map(bounded);
        let level = input[0].abs().max(input[1].abs());
        let damage = controls.wear * self.wear(level);
        self.damage = damage;
        let was_released = self.released;
        self.fast = zap(self.fast + self.fast_pole * (level - self.fast));
        self.slow = zap(self.slow + self.slow_pole * (level - self.slow));
        if release || (self.slow > 0.002 && self.fast < self.slow * 0.33) {
            self.released = true;
        } else if level > 0.008 && self.fast >= self.slow * 0.85 {
            self.released = false;
        }
        self.release_age = if self.released && !was_released {
            Some(1)
        } else {
            self.release_age.map(|age| age.saturating_add(1))
        };
        let felt = if self.released { controls.release } else { 0.0 };
        self.wedge += self.smooth * (felt - self.wedge);
        let modulator = sidechain.unwrap_or_default().map(bounded);
        let wet = std::array::from_fn(|i| {
            let gap = (0.09 + 0.23 * controls.threshold - 0.31 * modulator[i].clamp(-1.0, 1.0))
                .max(0.015);
            self.channels[i].process(input[i], gap, &controls, damage, self.wedge)
        });
        mix(input, wet, controls.mix).map(bounded)
    }
}

/// Render the same wood contact and felt damper used by the insert, at the
/// project sample rate. Prepare the returned buffer before starting playback.
pub fn render_knock_release_preview(
    hold_s: f32,
    overlap_cut: bool,
    pitch_hz: f32,
    wear: f32,
) -> Vec<Frame> {
    let hold_s = if hold_s.is_finite() { hold_s } else { 0.2 };
    let hold = (hold_s.clamp(0.025, 4.0) * RATE).round() as usize;
    let mut bridge = Bridge::new();
    let mut params = std::array::from_fn::<_, { SPEC.params.len() }, _>(|i| SPEC.params[i].default);
    params[Slot::pitch_hz as usize] = f64::from(pitch_hz);
    params[Slot::wear as usize] = f64::from(wear);
    let pitch_hz = if pitch_hz.is_finite() {
        pitch_hz.clamp(40.0, 2000.0)
    } else {
        220.0
    };
    (0..hold + SAMPLE_RATE as usize)
        .map(|i| {
            let t = i as f32 / RATE;
            let input = if i < hold {
                0.75 * (-t * 155.0).exp() * (TAU * pitch_hz * 2.7 * t).sin()
                    + 0.045 * (-t * 7.0).exp() * (TAU * pitch_hz * t).sin()
            } else {
                0.0
            };
            let frame = bridge.process([input; 2], None, &params, i == hold);
            if overlap_cut {
                let open =
                    1.0 - crate::dsp::fade(i.saturating_sub(hold) as f64, f64::from(RATE) * 0.015);
                frame.map(|x| x * open)
            } else {
                frame
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defaults() -> [f64; SPEC.params.len()] {
        std::array::from_fn(|i| SPEC.params[i].default)
    }

    #[test]
    fn maximum_contact_decays_after_the_input_stops() {
        let mut bridge = Bridge::new();
        let mut params = [0.0; SPEC.params.len()];
        params[Slot::pitch_hz as usize] = 440.0;
        params[Slot::contact as usize] = 1.0;
        params[Slot::mix as usize] = 1.0;
        let rate = SAMPLE_RATE as usize;
        for i in 0..rate / 10 {
            let input = 0.5 * (TAU * 440.0 * i as f32 / RATE).sin();
            bridge.process([input; 2], None, &params, false);
        }
        let tail = rate / 10;
        let mut squares = 0.0;
        for i in 0..3 * rate {
            let output = bridge.process([0.0; 2], None, &params, false);
            if i >= 3 * rate - tail {
                squares += output[0].powi(2);
            }
        }
        let rms = (squares / tail as f32).sqrt();
        assert!(rms < 0.005, "tail RMS was {rms}");
    }

    #[test]
    fn felt_damping_unmasks_a_ring_and_overlap_cuts_it() {
        let mut open = Bridge::new();
        let mut muted = Bridge::new();
        // The aftersound begins in two near-opposed bodies.
        for bridge in [&mut open, &mut muted] {
            bridge.channels[0].bodies[0][0].x = 0.5;
            bridge.channels[0].bodies[1][0].x = -0.5;
        }
        let mut params = defaults();
        params[Slot::pitch_hz as usize] = 40.0;
        params[Slot::mix as usize] = 1.0;
        let mut felt_energy = 0.0;
        let mut plain_energy = 0.0;
        for i in 0..RATE as usize / 20 {
            felt_energy += open.process([0.0; 2], None, &params, i == 0)[0].powi(2);
            plain_energy += muted.process([0.0; 2], None, &params, false)[0].powi(2);
        }
        assert!(
            felt_energy > plain_energy * 1.5,
            "{felt_energy} vs {plain_energy}"
        );

        let ring = render_knock_release_preview(0.12, false, 220.0, 0.4);
        let cut = render_knock_release_preview(0.12, true, 220.0, 0.4);
        let release = (RATE * 0.12) as usize;
        assert_eq!(ring[..release], cut[..release]);
        let tail = release + (RATE * 0.02) as usize;
        assert!(ring[tail..].iter().any(|f| f[0].abs() > 0.01));
        assert!(cut[tail..].iter().all(|f| *f == [0.0; 2]));
    }

    #[test]
    fn hard_strikes_accumulate_wear_that_recovers_on_three_clocks() {
        let mut bridge = Bridge::new();
        assert_eq!(bridge.wear(0.1), 0.0);
        for _ in 0..(RATE as usize / 2) {
            bridge.wear(0.9);
        }
        let peak = bridge.strain;
        assert!(peak.iter().all(|&x| x > 0.9));
        let mut wear = 0.0;
        for _ in 0..RATE as usize {
            wear = bridge.wear(0.0);
        }
        for ((initial, held), seconds) in peak.into_iter().zip(bridge.strain).zip(DECAYS) {
            let expected = initial * (-1.0 / seconds).exp();
            assert!((held - expected).abs() < 0.002, "{held} vs {expected}");
        }
        assert!((0.68..0.75).contains(&wear), "{wear}");
    }

    #[test]
    fn quadratic_transfer_needs_threshold_and_conserves_modal_energy() {
        let modes = [Mode { x: 0.2, y: 0.0 }, Mode { x: 0.7, y: 0.0 }];
        let mut blocked = modes;
        transfer(&mut blocked, 0.8, 1.0);
        assert_eq!(blocked.map(Mode::energy), modes.map(Mode::energy));
        let mut fed = modes;
        transfer(&mut fed, 0.1, 1.0);
        assert!(fed[0].energy() > modes[0].energy());
        assert!(fed[1].energy() < modes[1].energy());
        let total = |m: [Mode; 2]| m.iter().map(|mode| mode.energy()).sum::<f32>();
        assert!((total(fed) - total(modes)).abs() < 1e-6);
    }

    #[test]
    fn sidechain_bends_the_gap_and_bad_inputs_stay_bounded() {
        let mut plain = Bridge::new();
        let mut linked = Bridge::new();
        let mut params = defaults();
        let mut difference = 0.0;
        for i in 0..4096 {
            let input = [(i as f32 * 0.038).sin() * 0.4; 2];
            let a = plain.process(input, None, &params, false);
            let b = linked.process(input, Some([0.6, -0.6]), &params, false);
            difference += (a[0] - b[0]).abs();
        }
        assert!(difference > 1.0);
        for i in 0..24_000 {
            params[i % SPEC.params.len()] = if i % 2 == 0 { f64::NAN } else { 9e9 };
            let frame = linked.process(
                [f32::NAN, (i as f32 * 0.01).sin() * 1e30],
                Some([f32::INFINITY, -4.0]),
                &params,
                i % 200 == 0,
            );
            assert!(frame.into_iter().all(|x| x.is_finite() && x.abs() <= 4.0));
        }
    }
}
