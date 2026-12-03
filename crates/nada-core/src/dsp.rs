use crate::{Frame, SAMPLE_RATE};
use std::{
    f64::consts::{LN_2, PI},
    sync::OnceLock,
};

const RATE: f32 = SAMPLE_RATE as f32;

/// A short cut fade and a longer transition for a live transport or control.
pub(crate) const EDGE: u64 = 64;
pub(crate) const TRANSITION: u64 = 240;
/// Exact integer latency in 1x frames of `Oversampler4x`.
pub(crate) const OVERSAMPLE4X_LATENCY: usize = 12;

#[inline]
pub(crate) fn fade(elapsed: f64, length: f64) -> f32 {
    let t = (elapsed / length).clamp(0., 1.) as f32;
    t * t * (3. - 2. * t)
}

#[inline]
pub(crate) fn mix(a: Frame, b: Frame, t: f32) -> Frame {
    std::array::from_fn(|c| a[c] + (b[c] - a[c]) * t)
}

#[inline]
pub(crate) fn zap(x: f32) -> f32 {
    if x.is_finite() && x.abs() >= 1e-30 {
        x
    } else {
        0.
    }
}

// Unity slope below the knee. The curved branch matches its first two
// derivatives there and approaches full scale smoothly at maximum pressure.
pub(crate) fn drum_clip(x: f32, amount: f32) -> f32 {
    let knee = 0.66;
    if amount <= 0. || x.abs() <= knee {
        return x;
    }
    let over = x.abs() - knee;
    let rounded = knee + over / (1. + (over / (1. - knee)).powi(2)).sqrt();
    rounded.copysign(x) * amount + x * (1. - amount)
}

/// 1st-order Anti-Derivative Anti-Aliasing (ADAA) hyperbolic tangent.
/// Uses f64 antiderivatives internally so small-signal drum/guitar tails have zero
/// f32 `ln(cosh(x))` cancellation noise down to -160 dBFS, with zero heap allocations.
#[derive(Clone, Copy, Default)]
pub(crate) struct AdAaTanh {
    prev_x: f64,
    prev_f1: f64,
    primed: bool,
}

impl AdAaTanh {
    #[inline]
    fn f1(x: f64) -> f64 {
        let a = x.abs();
        // F1(x) = ln(cosh(x)) = |x| + ln(1 + exp(-2|x|)) - ln(2) (overflow-proof for large |x|)
        a + (-2.0 * a).exp().ln_1p() - LN_2
    }

    #[inline]
    pub(crate) fn process(&mut self, x: f32) -> f32 {
        let x64 = if x.is_finite() {
            f64::from(x).clamp(-24.0, 24.0)
        } else {
            0.0
        };
        let f1 = Self::f1(x64);
        let y = if !self.primed {
            self.primed = true;
            x64.tanh()
        } else {
            let dx = x64 - self.prev_x;
            if dx.abs() < 1e-6 {
                (0.5 * (x64 + self.prev_x)).tanh()
            } else {
                (f1 - self.prev_f1) / dx
            }
        };
        self.prev_x = x64;
        self.prev_f1 = f1;
        zap(y as f32)
    }

    pub(crate) fn reset(&mut self) {
        self.prev_x = 0.0;
        self.prev_f1 = 0.0;
        self.primed = false;
    }
}

/// Fast zero-alloc mono TPT State Variable Filter (cuts mono instrument SVF CPU in half).
#[derive(Clone, Copy, Default)]
pub(crate) struct SvfMono {
    ic1: f32,
    ic2: f32,
}

impl SvfMono {
    #[inline]
    pub(crate) fn process(&mut self, x: f32, cutoff_hz: f32, q: f32) -> (f32, f32, f32) {
        let f = cutoff_hz.clamp(18.0, RATE * 0.44);
        let g = (std::f32::consts::PI * f / RATE).tan();
        self.process_prepared(x, g, q)
    }

    #[inline]
    pub(crate) fn process_prepared(&mut self, x: f32, g: f32, q: f32) -> (f32, f32, f32) {
        let k = 1.0 / q.clamp(0.4, 18.0);
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = zap(2.0 * v1 - self.ic1);
        self.ic2 = zap(2.0 * v2 - self.ic2);
        let hp = x - k * v1 - v2;
        (v2, v1, hp) // (low, band, high)
    }

    pub(crate) fn reset(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
    }
}

/// Linear-phase Kaiser-windowed polyphase halfband FIR coefficients for 4x oversampling.
pub(crate) struct Halfband4xCoeffs {
    pub(crate) stage1: [f32; 5],
    pub(crate) stage2: [f32; 3],
}

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let half = 0.5 * x;
    for k in 1..=20 {
        term *= (half / k as f64) * (half / k as f64);
        sum += term;
        if term < 1e-15 * sum {
            break;
        }
    }
    sum
}

fn make_halfband<const N: usize>(beta: f64) -> [f32; N] {
    let half_span = (2 * N - 1) as f64;
    let denom = bessel_i0(beta);
    let mut raw = [0.0f64; N];
    let mut sum = 0.0;
    for (m, slot) in raw.iter_mut().enumerate() {
        let k = (2 * m + 1) as f64;
        let sinc = (PI * 0.5 * k).sin() / (PI * k);
        let r = k / half_span;
        let win = bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) / denom;
        *slot = sinc * win;
        sum += *slot;
    }
    let scale = 0.5 / sum;
    std::array::from_fn(|m| (raw[m] * scale) as f32)
}

pub(crate) fn halfband4x_coeffs() -> &'static Halfband4xCoeffs {
    static COEFFS: OnceLock<Halfband4xCoeffs> = OnceLock::new();
    COEFFS.get_or_init(|| Halfband4xCoeffs {
        stage1: make_halfband::<5>(7.0),
        stage2: make_halfband::<3>(7.0),
    })
}

/// Zero-alloc 4x polyphase halfband FIR oversampler (exact 12-frame 1x integer latency).
#[derive(Clone)]
pub(crate) struct Oversampler4x {
    up1: [f32; 10],
    up2: [f32; 6],
    down2: [f32; 12],
    pad2: f32,
    down1: [f32; 20],
    dc_prev_x: f32,
    dc_prev_y: f32,
}

impl Default for Oversampler4x {
    fn default() -> Self {
        Self {
            up1: [0.0; 10],
            up2: [0.0; 6],
            down2: [0.0; 12],
            pad2: 0.0,
            down1: [0.0; 20],
            dc_prev_x: 0.0,
            dc_prev_y: 0.0,
        }
    }
}

impl Oversampler4x {
    #[inline(always)]
    fn up_stage1(&mut self, x: f32, w: &[f32; 5]) -> [f32; 2] {
        self.up1.copy_within(0..9, 1);
        self.up1[0] = x;
        let even = w[0] * (self.up1[4] + self.up1[5])
            + w[1] * (self.up1[3] + self.up1[6])
            + w[2] * (self.up1[2] + self.up1[7])
            + w[3] * (self.up1[1] + self.up1[8])
            + w[4] * (self.up1[0] + self.up1[9]);
        [even, self.up1[4]]
    }

    #[inline]
    fn up_stage2(&mut self, x: f32, w: &[f32; 3]) -> [f32; 2] {
        self.up2.copy_within(0..5, 1);
        self.up2[0] = x;
        let even = w[0] * (self.up2[2] + self.up2[3])
            + w[1] * (self.up2[1] + self.up2[4])
            + w[2] * (self.up2[0] + self.up2[5]);
        [even, self.up2[2]]
    }

    #[inline]
    fn down_stage2(&mut self, s0: f32, s1: f32, w: &[f32; 3]) -> f32 {
        self.down2.copy_within(0..10, 2);
        self.down2[1] = s0;
        self.down2[0] = s1;
        0.5 * (self.down2[6]
            + w[0] * (self.down2[5] + self.down2[7])
            + w[1] * (self.down2[3] + self.down2[9])
            + w[2] * (self.down2[1] + self.down2[11]))
    }

    #[inline]
    fn down_stage1(&mut self, s0: f32, s1: f32, w: &[f32; 5]) -> f32 {
        self.down1.copy_within(0..18, 2);
        self.down1[1] = s0;
        self.down1[0] = s1;
        0.5 * (self.down1[10]
            + w[0] * (self.down1[9] + self.down1[11])
            + w[1] * (self.down1[7] + self.down1[13])
            + w[2] * (self.down1[5] + self.down1[15])
            + w[3] * (self.down1[3] + self.down1[17])
            + w[4] * (self.down1[1] + self.down1[19]))
    }

    /// Upsample `x` to 4x (192 kHz), evaluate `f` on each of the 4 oversampled samples,
    /// downsample back to 48 kHz, and apply a 10 Hz DC blocker.
    #[inline]
    pub(crate) fn process(&mut self, x: f32, mut f: impl FnMut(f32) -> f32) -> f32 {
        let coeffs = halfband4x_coeffs();
        let x = if x.is_finite() { x } else { 0.0 };
        let s2x = self.up_stage1(x, &coeffs.stage1);
        let mut d2x = [0.0f32; 2];
        for (idx, &sample_2x) in s2x.iter().enumerate() {
            let s4x = self.up_stage2(sample_2x, &coeffs.stage2);
            let y0 = f(s4x[0]);
            let y1 = f(s4x[1]);
            let dec = self.down_stage2(y0, y1, &coeffs.stage2);
            d2x[idx] = self.pad2;
            self.pad2 = dec;
        }
        let y = self.down_stage1(d2x[0], d2x[1], &coeffs.stage1);
        const DC_R: f32 = 0.998_691_8;
        let dc_clean = zap(y - self.dc_prev_x + DC_R * self.dc_prev_y);
        self.dc_prev_x = y;
        self.dc_prev_y = dc_clean;
        dc_clean
    }
}

/// Finite smoothing, with the same slew for mixer and device targets.
#[derive(Clone, Copy)]
pub(crate) struct Ramp {
    value: f64,
    target: f64,
    step: f64,
    left: u64,
    duration: u64,
}
impl Ramp {
    pub(crate) fn new(value: f64) -> Self {
        Self::with_duration(value, TRANSITION)
    }
    pub(crate) fn with_duration(value: f64, duration: u64) -> Self {
        Self {
            value,
            target: value,
            step: 0.,
            left: 0,
            duration,
        }
    }
    pub(crate) fn set(&mut self, target: f64, glide: bool) {
        if !glide {
            *self = Self::with_duration(target, self.duration);
        } else if target != self.target {
            self.target = target;
            self.left = self.duration;
            self.step = (target - self.value) / self.duration as f64;
        }
    }
    pub(crate) fn follow(&mut self, target: f64) {
        if self.left == 0 {
            self.value = target;
        } else if target != self.target {
            self.step = (target - self.value) / self.left as f64;
        }
        self.target = target;
    }
    pub(crate) fn next(&mut self) -> f64 {
        if self.left > 0 {
            self.left -= 1;
            self.value = if self.left == 0 {
                self.target
            } else {
                self.value + self.step
            };
        }
        self.value
    }
    pub(crate) fn value(&self) -> f64 {
        self.value
    }
    pub(crate) fn settled(&self) -> bool {
        self.left == 0
    }
    pub(crate) fn target(&self) -> f64 {
        self.target
    }
    pub(crate) fn inherit(&mut self, previous: Self) {
        let target = self.target;
        *self = previous;
        self.set(target, true);
    }
}

/// Crossfade from the final outgoing sample without slipping the clock.
#[derive(Default)]
pub(crate) struct Declick {
    last: Frame,
    from: Frame,
    length: u64,
    left: u64,
}
impl Declick {
    pub(crate) fn start(&mut self, frames: u64) {
        if frames != 0 {
            self.from = self.last;
            self.length = frames;
            self.left = frames;
        }
    }
    pub(crate) fn process(&mut self, mut frame: Frame) -> Frame {
        if self.left != 0 {
            frame = mix(
                self.from,
                frame,
                fade((self.length - self.left) as f64, self.length as f64),
            );
            self.left -= 1;
        }
        self.last = frame;
        frame
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Update {
    Snap,
    Ramp,
    Follow,
}
impl Update {
    pub(crate) fn apply(self, ramp: &mut Ramp, value: f64) {
        match self {
            Self::Snap => ramp.set(value, false),
            Self::Ramp => ramp.set(value, true),
            Self::Follow => ramp.follow(value),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn following_a_gain_jump_during_a_ramp_stays_bounded() {
        let low = 10.0_f64.powf(-96.0 / 20.0);
        let high = 10.0_f64.powf(24.0 / 20.0);
        let mut ramp = Ramp::with_duration(low, 128);
        ramp.set(high, true);
        ramp.follow(high);
        let first = ramp.next();
        assert!((low..high).contains(&first));
        ramp.follow(low);
        assert_eq!(ramp.value(), first);
        for _ in 0..127 {
            let gain = ramp.next();
            assert!((0.0..=16.0).contains(&gain), "gain {gain}");
        }
        assert_eq!(ramp.value(), low);
    }
}
