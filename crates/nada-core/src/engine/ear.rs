//! An insert comparison rides the existing latency-aligned bypass. The processor
//! keeps receiving input during the dry phrase, including delay and reverb tails.
use super::{Engine, FxOwner, Strip};
use crate::SAMPLE_RATE;

const EAR_CAP: u32 = SAMPLE_RATE * 8;
const RELEASE: u32 = SAMPLE_RATE * 150 / 1000;

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub(super) struct EarGlimpse {
    pub(super) fx_index: u64,
    elapsed: u32,
    duration: u32,
    end: u32,
    release: u32,
    phase: f32,
    wet: f32,
    inverse_duration: f32,
}
const _: () = assert!(size_of::<EarGlimpse>() == 40);

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

impl EarGlimpse {
    fn new(fx_index: usize, duration: u32, hold: bool) -> Self {
        let duration = duration.clamp(4, EAR_CAP);
        Self {
            fx_index: fx_index as u64,
            duration,
            end: if hold { EAR_CAP } else { duration },
            release: RELEASE.min((duration / 10).max(1)),
            inverse_duration: 1.0 / duration as f32,
            ..Default::default()
        }
    }

    pub(super) fn remaining(self) -> u32 {
        self.end.saturating_sub(self.elapsed)
    }

    pub(super) fn wet(&mut self, fx_index: usize, base: f32) -> f32 {
        if self.fx_index != fx_index as u64 || self.elapsed >= self.end {
            return base;
        }
        let t = self.elapsed;
        let progress = t as f32 * self.inverse_duration;
        // A 1.5 s tap gives 600 ms dry, 150 ms crossover, 600 ms wet,
        // then 150 ms back to the original bypass position.
        let signal = smooth((progress - 0.4) * 10.0);
        let attack = smooth(progress * 50.0);
        let left = self.remaining() - 1;
        let release = left as f32 / self.release as f32;
        let before_fade = t.min(self.end - self.release);
        let extension = before_fade.saturating_sub(self.duration - self.release);
        let mut needle = (before_fade as f32 * self.inverse_duration).min(0.9);
        if extension != 0 {
            // Reserve the final notch for returning to the original sound.
            needle += 0.09 * extension as f32 / (EAR_CAP - self.duration).max(1) as f32;
        }
        self.phase = if left < self.release {
            needle + (1.0 - needle) * (1.0 - release)
        } else {
            needle
        };
        self.elapsed += 1;
        self.wet = base + (signal - base) * attack * smooth(release);
        self.wet
    }

    pub(super) fn hold(&mut self, held: bool) {
        if self.remaining() == 0 {
            return;
        }
        if held {
            // Once the return fade started, let it land smoothly.
            if self.remaining() > self.release {
                self.end = EAR_CAP;
            }
        } else if self.remaining() > self.release {
            // An ordinary long click still hears the entire dry/wet pair.
            // Only the extra wet phrase can be cut short by key release.
            self.end = self.duration.max(self.elapsed + self.release);
        }
    }
}

impl Strip {
    pub(super) fn effective_wet(&self, fx_index: usize) -> f32 {
        if self.ear.fx_index == fx_index as u64
            && self.ear.elapsed != 0
            && self.ear.remaining() != 0
        {
            return self.ear.wet;
        }
        let (bypassed, gate) = &self.bypassed[fx_index];
        gate.0
            .as_ref()
            .map_or(f32::from(!bypassed), |ramp| ramp.value() as f32)
    }

    pub(super) fn ear_phase(&self, fx_index: usize) -> f32 {
        if self.ear.fx_index == fx_index as u64 && self.ear.remaining() != 0 {
            self.ear.phase
        } else {
            0.0
        }
    }
}

impl Engine {
    pub(crate) fn begin_ear(
        &mut self,
        owner: FxOwner,
        fx_index: usize,
        duration: u32,
        hold: bool,
    ) -> bool {
        let Some(strip) = self.strip_for_owner_mut(owner) else {
            return false;
        };
        if fx_index >= strip.effects.len() {
            return false;
        }
        strip.ear = EarGlimpse::new(fx_index, duration, hold);
        true
    }

    pub(crate) fn ear_remaining(&self, owner: FxOwner) -> u32 {
        match owner {
            FxOwner::Track(i) => self.sources.get(i).map(|s| &s.strip),
            FxOwner::Return(i) => self.returns.get(i),
            FxOwner::Master => Some(&self.master),
        }
        .map_or(0, |s| s.ear.remaining())
    }

    pub(crate) fn hold_ear(&mut self, owner: FxOwner, held: bool) {
        if let Some(strip) = self.strip_for_owner_mut(owner) {
            strip.ear.hold(held);
        }
    }

    pub(crate) fn clear_ear(&mut self, owner: FxOwner) {
        if let Some(strip) = self.strip_for_owner_mut(owner) {
            strip.ear = EarGlimpse::default();
        }
    }

    /// Only consulted after a prepared graph swap, when indices may have moved.
    pub(crate) fn inherited_ear_owner(&self) -> Option<FxOwner> {
        self.sources
            .iter()
            .position(|s| s.strip.ear.remaining() > 0)
            .map(FxOwner::Track)
            .or_else(|| {
                self.returns
                    .iter()
                    .position(|s| s.ear.remaining() > 0)
                    .map(FxOwner::Return)
            })
            .or_else(|| (self.master.ear.remaining() > 0).then_some(FxOwner::Master))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::GLIMPSE_FRAMES;

    #[test]
    fn envelope_crosses_aligned_paths_without_switching_the_bypass() {
        for base in [0.0, 0.37, 1.0] {
            let mut ear = EarGlimpse::new(1, GLIMPSE_FRAMES, false);
            let mut previous = base;
            for frame in 0..GLIMPSE_FRAMES {
                assert_eq!(ear.wet(0, base), base);
                let wet = ear.wet(1, base);
                assert!((wet - previous).abs() < 0.0011);
                match frame {
                    0 | 71999 => assert!((wet - base).abs() < 1e-6),
                    1440..=28800 => assert!(wet.abs() < 1e-6),
                    32400 => assert!((wet - 0.5).abs() < 1e-6),
                    36000..=64799 => assert!((wet - 1.0).abs() < 1e-6),
                    _ => {}
                }
                previous = wet;
            }
            assert_eq!(ear.remaining(), 0);
            assert_eq!(ear.wet(1, base), base);
        }
    }

    #[test]
    fn releasing_a_long_click_at_450_ms_still_hears_the_whole_wet_phrase() {
        let mut tap = EarGlimpse::new(0, GLIMPSE_FRAMES, false);
        let mut click = tap;
        for t in 0..GLIMPSE_FRAMES {
            if t == SAMPLE_RATE * 380 / 1000 {
                click.hold(true);
            }
            if t == SAMPLE_RATE * 450 / 1000 {
                click.hold(false);
            }
            assert_eq!(click.wet(0, 0.0), tap.wet(0, 0.0));
            assert_eq!(click.phase, tap.phase);
        }
        assert_eq!(click.remaining(), 0);
    }

    #[test]
    fn held_key_has_a_hard_eight_second_end() {
        let mut ear = EarGlimpse::new(0, GLIMPSE_FRAMES, true);
        let mut previous_phase = 0.0;
        for t in 0..EAR_CAP {
            ear.hold(true);
            ear.wet(0, 0.0);
            assert!(ear.phase >= previous_phase);
            if t == SAMPLE_RATE * 4 {
                assert!(ear.phase > 0.93 && ear.phase < 0.95);
            }
            previous_phase = ear.phase;
        }
        assert_eq!(ear.remaining(), 0);
        assert_eq!(ear.wet(0, 0.0), 0.0);
    }
}
