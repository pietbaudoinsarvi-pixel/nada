//! Polyphase sinc interpolation with a rate-dependent cutoff. Octave reductions
//! keep the kernel short even at the top of the keyboard.
use crate::Frame;
use std::{
    f64::consts::PI,
    sync::{Arc, OnceLock},
};

const TAPS: usize = 48;
const PHASES: usize = 1024;
const BANDS: usize = 32;

pub(crate) struct Sinc(Vec<[f32; TAPS]>);

fn sinc(x: f64) -> f64 {
    if x == 0. {
        1.
    } else {
        (PI * x).sin() / (PI * x)
    }
}
fn blackman(x: f64) -> f64 {
    0.42 + 0.5 * x.cos() + 0.08 * (2. * x).cos()
}
impl Sinc {
    pub(crate) fn prepared() -> &'static Self {
        static TABLE: OnceLock<Sinc> = OnceLock::new();
        TABLE.get_or_init(Self::new)
    }

    fn new() -> Self {
        let mut rows = Vec::with_capacity((BANDS + 1) * (PHASES + 1));
        for band in 0..=BANDS {
            let cutoff = 0.96 / (1. + band as f64 / BANDS as f64);
            for phase in 0..=PHASES {
                let fraction = phase as f64 / PHASES as f64;
                let mut row: [f32; TAPS] = std::array::from_fn(|i| {
                    let offset = i as f64 - (TAPS / 2 - 1) as f64 - fraction;
                    let window = blackman(2. * PI * offset / TAPS as f64);
                    (window * sinc(cutoff * offset)) as f32
                });
                let sum = row.iter().sum::<f32>();
                row.iter_mut().for_each(|x| *x /= sum);
                rows.push(row);
            }
        }
        Self(rows)
    }

    fn interpolate(&self, sample: &[Frame], cursor: f64, speed: f64) -> Frame {
        if sample.len() == 1 {
            return sample[0];
        }
        let floor = cursor.floor();
        let first = floor as isize - (TAPS as isize / 2 - 1);
        let phase = ((cursor - floor) * PHASES as f64).round() as usize;
        let position = (speed.clamp(1., 2.) - 1.) * BANDS as f64;
        let band = position as usize;
        let mix = (position - band as f64) as f32;
        let low = &self.0[band * (PHASES + 1) + phase];
        let high = &self.0[(band + 1).min(BANDS) * (PHASES + 1) + phase];
        if first >= 0
            && let Some(input) = sample.get(first as usize..first as usize + TAPS)
        {
            dot(input.try_into().unwrap(), low, high, mix)
        } else {
            let input = std::array::from_fn(|i| {
                sample[(first + i as isize).clamp(0, sample.len() as isize - 1) as usize]
            });
            dot(&input, low, high, mix)
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[inline]
fn dot(input: &[Frame; TAPS], low: &[f32; TAPS], high: &[f32; TAPS], mix: f32) -> Frame {
    use std::arch::x86_64::*;
    let mut totals = [0.; 4];
    // SAFETY: SSE2 is baseline on x86_64. TAPS is a multiple of four and
    // the unaligned loads stay inside fixed-length arrays of f32 lanes.
    unsafe {
        let weight_mix = _mm_set1_ps(mix);
        let mut a = _mm_setzero_ps();
        let mut b = _mm_setzero_ps();
        let input = input.as_ptr().cast::<f32>();
        for i in (0..TAPS).step_by(4) {
            let low = _mm_loadu_ps(low.as_ptr().add(i));
            let high = _mm_loadu_ps(high.as_ptr().add(i));
            let weights = _mm_add_ps(low, _mm_mul_ps(_mm_sub_ps(high, low), weight_mix));
            let first = _mm_loadu_ps(input.add(i * 2));
            let second = _mm_loadu_ps(input.add(i * 2 + 4));
            a = _mm_add_ps(a, _mm_mul_ps(first, _mm_unpacklo_ps(weights, weights)));
            b = _mm_add_ps(b, _mm_mul_ps(second, _mm_unpackhi_ps(weights, weights)));
        }
        _mm_storeu_ps(totals.as_mut_ptr(), _mm_add_ps(a, b));
    }
    [totals[0] + totals[2], totals[1] + totals[3]]
}

#[cfg(not(target_arch = "x86_64"))]
#[inline]
fn dot(input: &[Frame; TAPS], low: &[f32; TAPS], high: &[f32; TAPS], mix: f32) -> Frame {
    let mut sum = [[0.; 2]; 4];
    for ((frames, low), high) in input
        .as_chunks::<4>()
        .0
        .iter()
        .zip(low.as_chunks::<4>().0)
        .zip(high.as_chunks::<4>().0)
    {
        for (i, acc) in sum.iter_mut().enumerate() {
            let weight = low[i] + (high[i] - low[i]) * mix;
            acc[0] += frames[i][0] * weight;
            acc[1] += frames[i][1] * weight;
        }
    }
    sum.into_iter()
        .fold([0.; 2], |a, b| [a[0] + b[0], a[1] + b[1]])
}

pub(crate) struct SamplerWave {
    levels: Vec<Arc<[Frame]>>,
}

impl SamplerWave {
    pub(crate) fn new(original: Arc<[Frame]>) -> Self {
        const HALF: isize = 48;
        let mut kernel = [0.; 2 * HALF as usize + 1];
        for (i, weight) in kernel.iter_mut().enumerate() {
            let t = i as f64 - HALF as f64;
            *weight = (sinc(0.46 * t) * blackman(PI * t / HALF as f64)) as f32;
        }
        let sum = kernel.iter().sum::<f32>();
        kernel.iter_mut().for_each(|x| *x /= sum);
        let mut levels = vec![original];
        while levels.last().unwrap().len() > 1 && levels.len() < 15 {
            let input = levels.last().unwrap();
            let filtered = (0..input.len())
                .step_by(2)
                .map(|i| {
                    let mut out = [0.; 2];
                    for (j, weight) in kernel.iter().enumerate() {
                        let index =
                            (i as isize + j as isize - HALF).clamp(0, input.len() as isize - 1);
                        let x = input[index as usize];
                        out[0] += x[0] * weight;
                        out[1] += x[1] * weight;
                    }
                    out
                })
                .collect::<Arc<[_]>>();
            levels.push(filtered);
        }
        Self { levels }
    }
    pub(crate) fn read(&self, sinc: &Sinc, position: f64, speed: f64) -> Frame {
        let mut level = 0;
        let mut scale = 1.;
        while speed / scale >= 2. && level + 1 < self.levels.len() {
            level += 1;
            scale *= 2.;
        }
        let ratio = speed / scale;
        let a = sinc.interpolate(&self.levels[level], position / scale, ratio);
        if ratio <= 1.9 || level + 1 == self.levels.len() {
            a
        } else {
            let b = sinc.interpolate(
                &self.levels[level + 1],
                position / (2. * scale),
                ratio * 0.5,
            );
            crate::dsp::mix(a, b, crate::dsp::fade(ratio - 1.9, 0.1))
        }
    }
}
