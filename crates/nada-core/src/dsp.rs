use crate::Frame;

/// A short cut fade and a longer transition for a live transport or control.
pub(crate) const EDGE: u64 = 64;
pub(crate) const TRANSITION: u64 = 240;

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
    if x.abs() < 1e-30 { 0. } else { x }
}

/// Finite smoothing, with the same slew for mixer and device targets.
#[derive(Clone, Copy)]
pub(crate) struct Ramp {
    value: f64,
    target: f64,
    step: f64,
    left: u64,
}
impl Ramp {
    pub(crate) fn new(value: f64) -> Self {
        Self {
            value,
            target: value,
            step: 0.,
            left: 0,
        }
    }
    pub(crate) fn set(&mut self, target: f64, glide: bool) {
        if !glide {
            *self = Self::new(target);
        } else if target != self.target {
            self.target = target;
            self.left = TRANSITION;
            self.step = (target - self.value) / TRANSITION as f64;
        }
    }
    pub(crate) fn follow(&mut self, target: f64) {
        self.value = if self.left == 0 {
            target
        } else {
            self.value + (target - self.target)
        };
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
