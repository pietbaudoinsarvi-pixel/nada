//! Listener-relative rendering. Both monitoring paths run from the same clock and delay line.
use crate::Frame;
use crate::dsp::zap;
use crate::project::{ListenMode, TrackSpace};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

const RADIUS: f32 = 0.0875;
const SOUND_SPEED: f32 = 343.0;
const CONTROL: usize = 32;

fn supported_rate(sample_rate: f32) -> f32 {
    if sample_rate.is_finite() {
        sample_rate.clamp(8_000.0, 192_000.0)
    } else {
        48_000.0
    }
}

pub fn half_delay(sample_rate: f32) -> usize {
    max_half_itd(sample_rate).ceil() as usize + 2
}

fn max_half_itd(sample_rate: f32) -> f32 {
    0.5 * (RADIUS / SOUND_SPEED) * (FRAC_PI_2 + 1.0) * supported_rate(sample_rate)
}

pub(crate) fn leading_delay(sample_rate: f32) -> usize {
    // The cubic read can include the impulse one sample earlier than the
    // floor of the shortest direct delay.
    half_delay(sample_rate) - max_half_itd(sample_rate).ceil() as usize - 1
}

/// The physical source coordinates and the acoustic differences actually sent to the ears.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct SpatialTelemetry {
    pub angle_rad: f32,
    pub elev_rad: f32,
    pub dist_m: f32,
    /// Unsigned interaural delay at the current monitoring blend.
    pub itd_ms: f32,
    pub shadow_db: f32,
    pub rear_amount: f32,
    /// Negative for the left ear, positive for the right, zero for simultaneous arrival.
    pub ear_lead_dir: f32,
}

#[derive(Clone, Copy, Default)]
struct Ramp {
    value: f32,
    step: f32,
}

impl Ramp {
    fn set(&mut self, target: f32, first: bool) {
        if first {
            self.value = target;
        }
        self.step = (target - self.value) / CONTROL as f32;
    }

    fn next(&mut self) -> f32 {
        self.value += self.step;
        self.value
    }
}

/// Topology-preserving state-variable bandpass mixed into the direct signal.
/// The bandpass is normalized to unity at its centre frequency.
#[derive(Clone, Copy, Default)]
struct Peak {
    a1: f32,
    a2: f32,
    a3: f32,
    k: f32,
    ic1: f32,
    ic2: f32,
    gain: Ramp,
}

impl Peak {
    fn tune(&mut self, hz: f32, rate: f32, q: f32) {
        let g = prewarp(hz, rate);
        self.k = q.recip();
        self.a1 = (1.0 + g * (g + self.k)).recip();
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }

    fn set_gain(&mut self, db: f32, first: bool) {
        self.gain.set(db_gain(db) - 1.0, first);
    }

    fn process(&mut self, x: f32) -> f32 {
        let v3 = x - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        self.ic1 = zap(2.0 * v1 - self.ic1);
        self.ic2 = zap(2.0 * v2 - self.ic2);
        x + self.gain.next() * self.k * v1
    }
}

fn db_gain(db: f32) -> f32 {
    (db * (std::f32::consts::LOG2_10 / 20.0)).exp2()
}

fn prewarp(hz: f32, rate: f32) -> f32 {
    (PI * (hz / rate).min(0.47)).tan()
}

fn lp_coefficient(hz: f32, rate: f32) -> f32 {
    let g = prewarp(hz, rate);
    g / (1.0 + g)
}

fn low_pass(x: f32, state: &mut f32, coefficient: f32) -> f32 {
    let v = (x - *state) * coefficient;
    let y = *state + v;
    *state = zap(y + v);
    y
}

/// Catmull-Rom interpolation in delay coordinates. Both rings are powers of two.
#[inline]
fn read<const N: usize>(ring: &[f32; N], write: usize, delay: f32) -> f32 {
    let d = delay.clamp(1.0, (N - 3) as f32);
    let age = d as usize;
    let f = d - age as f32;
    let b = write.wrapping_sub(age);
    let y0 = ring[b.wrapping_add(1) & (N - 1)];
    let y1 = ring[b & (N - 1)];
    let y2 = ring[b.wrapping_sub(1) & (N - 1)];
    let y3 = ring[b.wrapping_sub(2) & (N - 1)];
    y1 + 0.5
        * f
        * (y2 - y0 + f * (2.0 * y0 - 5.0 * y1 + 4.0 * y2 - y3 + f * (3.0 * (y1 - y2) + y3 - y0)))
}

fn approach(current: &mut f32, target: f32, max_step: f32) {
    *current += (target - *current).clamp(-max_step, max_step);
}

fn wrap(angle: f32) -> f32 {
    (angle + PI).rem_euclid(TAU) - PI
}

pub struct BinauralStage {
    rate: f32,
    index: usize,
    centre: usize,
    buf: [[f32; 128]; 2], // coloured Mid and neutral Mid, sharing an exact time origin
    side_buf: [f32; 128],
    er_buf: [f32; 4096],
    write: usize,
    first: bool,
    breath_phase: f32,
    orbit_phase: f32,
    bearing: f32,
    active_samples: usize,
    telemetry: SpatialTelemetry,
    control_follow: f32,
    itd: f32,
    itd_target: f32,
    er_delays: [f32; 2],
    er_targets: [f32; 2],
    er_gain: [Ramp; 2],
    attenuation: Ramp,
    lateral: Ramp,
    speaker_pan: Ramp,
    ear_gain: [Ramp; 2],
    focus: Ramp,
    air: Ramp,
    air_wet: Ramp,
    air_state: f32,
    proximity: Peak,
    pinna: [Peak; 6],
    notch_step: [f32; 3],
    brightness_state: f32,
    brightness_g: f32,
    brightness: Ramp,
    shadow_state: [f32; 2],
    shadow_g: f32,
    fade_duration: u32,
    speaker_samples: u32,
}

impl BinauralStage {
    pub fn new(sample_rate: f32, track_index: usize, mode: ListenMode) -> Self {
        let rate = supported_rate(sample_rate);
        let fade_duration = (0.020 * rate).round() as u32;
        let mut pinna = [Peak::default(); 6];
        for (peak, (hz, q)) in pinna.iter_mut().zip([
            (7500.0, 3.6),
            (8000.0, 1.3),
            (260.0, 1.0),
            (4000.0, 1.2),
            (1400.0, 1.2),
            (6500.0, 1.0),
        ]) {
            peak.tune(hz, rate, q);
        }
        let mut proximity = Peak::default();
        proximity.tune(220.0, rate, 0.85);
        Self {
            rate,
            index: track_index,
            centre: half_delay(rate),
            buf: [[0.0; 128]; 2],
            side_buf: [0.0; 128],
            er_buf: [0.0; 4096],
            write: 0,
            first: true,
            breath_phase: (track_index as f32 * 2.3999631).rem_euclid(TAU),
            orbit_phase: 0.0,
            bearing: 0.0,
            active_samples: 0,
            telemetry: SpatialTelemetry::default(),
            control_follow: 1.0 - (-(CONTROL as f32) / (0.006 * rate)).exp(),
            itd: 0.0,
            itd_target: 0.0,
            er_delays: [0.0; 2],
            er_targets: [0.0; 2],
            er_gain: [Ramp::default(); 2],
            attenuation: Ramp::default(),
            lateral: Ramp::default(),
            speaker_pan: Ramp::default(),
            ear_gain: [Ramp::default(); 2],
            focus: Ramp::default(),
            air: Ramp::default(),
            air_wet: Ramp::default(),
            air_state: 0.0,
            proximity,
            pinna,
            notch_step: [0.0; 3],
            brightness_state: 0.0,
            brightness_g: lp_coefficient(5500.0, rate),
            brightness: Ramp::default(),
            shadow_state: [0.0; 2],
            shadow_g: lp_coefficient(SOUND_SPEED / (PI * RADIUS), rate),
            fade_duration,
            speaker_samples: if mode == ListenMode::Speakers {
                fade_duration
            } else {
                0
            },
        }
    }

    /// Transfer all running filters, motion and delay histories at the edit boundary.
    pub fn inherit(&mut self, old: &mut Self) {
        if self.rate == old.rate {
            std::mem::swap(self, old);
            // Keep the running phase through a reorder. A later reset starts from the new slot.
            std::mem::swap(&mut self.index, &mut old.index);
        }
    }

    pub fn reset(&mut self) {
        for ring in &mut self.buf {
            ring.fill(0.0);
        }
        self.side_buf.fill(0.0);
        self.er_buf.fill(0.0);
        self.write = 0;
        self.first = true;
        self.breath_phase = (self.index as f32 * 2.3999631).rem_euclid(TAU);
        self.orbit_phase = 0.0;
        self.bearing = 0.0;
        self.active_samples = 0;
        self.telemetry = SpatialTelemetry::default();
        self.itd = 0.0;
        self.itd_target = 0.0;
        self.er_delays = [0.0; 2];
        self.er_targets = [0.0; 2];
        self.lateral = Ramp::default();
        self.air_state = 0.0;
        self.shadow_state = [0.0; 2];
        self.brightness_state = 0.0;
        for peak in self.pinna.iter_mut().chain([&mut self.proximity]) {
            peak.ic1 = 0.0;
            peak.ic2 = 0.0;
        }
        // Every control ramp is primed from the current placement at the next
        // sample; a monitor crossfade can continue through the reset.
    }

    // Expensive trigonometry and filter design run at control rate. Gains ramp between
    // updates; delay heads have independent bounds in samples per sample.
    fn update(&mut self, space: TrackSpace, sounding: bool) {
        let seconds = self.active_samples as f32 / self.rate;
        self.active_samples = 0;
        let orbit = space.orbit as f32;
        self.breath_phase = (self.breath_phase + TAU * 0.28 * seconds).rem_euclid(TAU);
        self.orbit_phase = if orbit > 0.0 {
            (self.orbit_phase + TAU * seconds * 0.24 * orbit).rem_euclid(TAU)
        } else {
            0.0
        };
        let drift = if sounding {
            2.5_f32.to_radians() * self.breath_phase.sin()
        } else {
            0.0
        };
        let angle = (space.angle_deg as f32).to_radians() + self.orbit_phase;
        let elev = (space.height_deg as f32).to_radians();
        let dist = space.distance_m as f32;
        let follow = if self.first { 1.0 } else { self.control_follow };
        let t = &mut self.telemetry;
        self.bearing = wrap(self.bearing + follow * wrap(angle - self.bearing));
        t.angle_rad = wrap(self.bearing + drift);
        t.elev_rad += follow * (elev - t.elev_rad);
        t.dist_m += follow * (dist - t.dist_m);
        let r = t.dist_m.clamp(0.25, 12.0);
        let (sin_theta, cos_theta) = t.angle_rad.sin_cos();
        let (up, horizontal) = t.elev_rad.sin_cos();
        let lateral = (sin_theta * horizontal).clamp(-1.0, 1.0);
        let rear = (-cos_theta * horizontal).max(0.0);
        t.rear_amount = rear;
        let alpha = lateral.asin();
        self.itd_target = 0.5 * self.rate * RADIUS / SOUND_SPEED * (alpha + lateral);
        // Both extreme reads must still have two guard samples for cubic interpolation.
        self.itd_target = self
            .itd_target
            .clamp(-(125.0 - self.centre as f32), 125.0 - self.centre as f32);
        let near = ((1.0 - r) / 0.75).clamp(0.0, 1.0);
        let far = (r - 1.0).max(0.0);
        self.attenuation.set(r.recip().min(2.0), self.first);
        self.focus.set(1.0 - 0.35 * lateral.abs(), self.first);
        self.air.set(
            lp_coefficient(20000.0 / (1.0 + 0.28 * far), self.rate),
            self.first,
        );
        self.air_wet.set((far * 4.0).min(1.0), self.first);
        self.proximity.set_gain(4.5 * near, self.first);
        self.lateral.set(lateral, self.first);
        // Equal-power L/R ratio, normalized to constant sum. A narrow margin
        // keeps a quiet near-simultaneous arrival at the opposite loudspeaker.
        self.speaker_pan
            .set((0.9 * PI * 0.25 * lateral).tan(), self.first);
        let ild_comp = (1.0 + 0.14 * lateral * lateral).sqrt().recip();
        let radial_sq = r * r + RADIUS * RADIUS;
        let difference = 2.0 * r * RADIUS * lateral;
        for (ear_gain, ear_sq) in self
            .ear_gain
            .iter_mut()
            .zip([radial_sq + difference, radial_sq - difference])
        {
            ear_gain.set(ild_comp * (radial_sq / ear_sq).sqrt(), self.first);
        }
        let notch_hz = 6200.0 + 4600.0 * ((t.elev_rad.to_degrees() + 60.0) / 150.0).clamp(0.0, 1.0);
        let notch = &mut self.pinna[0];
        let mut target = *notch;
        target.tune(notch_hz, self.rate, 3.6);
        if self.first {
            *notch = target;
        }
        self.notch_step = [
            (target.a1 - notch.a1) / CONTROL as f32,
            (target.a2 - notch.a2) / CONTROL as f32,
            (target.a3 - notch.a3) / CONTROL as f32,
        ];
        for (peak, gain) in self.pinna.iter_mut().zip([
            -8.0 * up.abs(),
            3.5 * up.max(0.0),
            2.5 * (-up).max(0.0),
            -6.0 * rear,
            2.5 * rear,
            -4.5 * rear,
        ]) {
            peak.set_gain(gain, self.first);
        }
        self.brightness
            .set(db_gain(1.5 * up.max(0.0)) - 1.0, self.first);
        // Image-source path differences, floor under the head (1.55 m), side wall
        // 2.4 m away. The optional radial Doppler component is confined to the room
        // taps so the centred direct arrival stays on the project latency clock.
        let floor_z = r * up + 3.1;
        let floor = ((r * horizontal).powi(2) + floor_z * floor_z).sqrt();
        let wall = (r * r + 4.8 * 4.8 + 9.6 * r * lateral.abs()).sqrt();
        let radial = space.doppler as f32 * r;
        for (target, path) in self.er_targets.iter_mut().zip([floor, wall]) {
            *target = (self.centre as f32 + self.rate / SOUND_SPEED * ((path - r).abs() + radial))
                .clamp(2.0, 4093.0);
        }
        // The centre mark remains spectrally neutral. Externalization rises away from it.
        let spread = (lateral.abs() + rear + up.abs() + near + far).min(1.0);
        self.er_gain[0].set(0.055 * spread, self.first);
        self.er_gain[1].set(0.043 * spread, self.first);
        if self.first {
            self.itd = self.itd_target;
            self.er_delays = self.er_targets;
            self.first = false;
        }
    }

    pub fn process(
        &mut self,
        input: Frame,
        space: TrackSpace,
        mode: ListenMode,
        playing: bool,
    ) -> Frame {
        let sounding = playing && (input[0].abs().max(input[1].abs()) > 1e-10);
        self.active_samples += usize::from(sounding);
        if self.write & (CONTROL - 1) == 0 {
            self.update(space, playing && self.active_samples > 0);
        }
        let mid = 0.5 * (input[0] + input[1]);
        let gain = self.attenuation.next();
        let air = low_pass(mid, &mut self.air_state, self.air.next());
        let neutral = gain
            * self
                .proximity
                .process(mid + self.air_wet.next() * (air - mid));
        let mut coloured = neutral;
        self.pinna[0].a1 += self.notch_step[0];
        self.pinna[0].a2 += self.notch_step[1];
        self.pinna[0].a3 += self.notch_step[2];
        for peak in &mut self.pinna {
            coloured = peak.process(coloured);
        }
        let low = low_pass(coloured, &mut self.brightness_state, self.brightness_g);
        coloured += self.brightness.next() * (coloured - low);
        let w = self.write & 127;
        self.buf[0][w] = coloured;
        self.buf[1][w] = neutral;
        self.side_buf[w] = gain * 0.5 * (input[0] - input[1]);
        self.er_buf[self.write] = coloured;
        approach(&mut self.itd, self.itd_target, 0.005);
        let mut reflected = [0.0; 2];
        for (i, tap) in reflected.iter_mut().enumerate() {
            approach(&mut self.er_delays[i], self.er_targets[i], 0.002);
            *tap = self.er_gain[i].next() * read(&self.er_buf, self.write, self.er_delays[i]);
        }
        let centre = w.wrapping_sub(self.centre) & 127;
        let side = self.side_buf[centre] * self.focus.next();
        let shared = self.buf[1][centre];
        let lateral = self.lateral.next();
        let pan = shared * self.speaker_pan.next();
        let speaker = [shared - pan + side, shared + pan - side];
        let wall = lateral * reflected[1];
        let head = std::array::from_fn::<_, 2, _>(|ear| {
            let sign = if ear == 0 { 1.0 } else { -1.0 };
            let x = read(&self.buf[0], w, self.centre as f32 + sign * self.itd);
            let lp = low_pass(x, &mut self.shadow_state[ear], self.shadow_g);
            let shadowed = x - sign * 0.85 * lateral * (x - lp);
            shadowed * self.ear_gain[ear].next() + sign * (side - wall) + reflected[0]
        });
        self.write = (self.write + 1) & 4095;
        self.speaker_samples = match mode {
            ListenMode::Speakers => (self.speaker_samples + 1).min(self.fade_duration),
            ListenMode::Koptelefoon => self.speaker_samples.saturating_sub(1),
        };
        if self.speaker_samples == self.fade_duration {
            speaker
        } else if self.speaker_samples == 0 {
            head
        } else {
            let blend = self.speaker_samples as f32 / self.fade_duration as f32;
            std::array::from_fn(|ear| head[ear] + blend * (speaker[ear] - head[ear]))
        }
    }

    pub fn telemetry(&self) -> SpatialTelemetry {
        let headphone = 1.0 - self.speaker_samples as f32 / self.fade_duration as f32;
        let itd = self.itd * 2000.0 / self.rate * headphone;
        let shadow = 0.85 * self.lateral.value.abs().min(1.0);
        SpatialTelemetry {
            itd_ms: itd.abs(),
            ear_lead_dir: if itd.abs() < 1e-6 { 0.0 } else { itd.signum() },
            shadow_db: headphone * 20.0 * ((1.0 + shadow) / (1.0 - shadow)).log10(),
            ..self.telemetry
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ListenMode::{Koptelefoon, Speakers};

    fn at(angle_deg: f64) -> TrackSpace {
        TrackSpace {
            angle_deg,
            ..Default::default()
        }
    }

    fn energy_at(space: TrackSpace, hz: f32, rate: f32, mode: ListenMode) -> Frame {
        let mut stage = BinauralStage::new(rate, 0, mode);
        let mut energy = [0.0; 2];
        for i in 0..8192 {
            let input = (TAU * hz * i as f32 / rate).sin();
            let y = stage.process([input; 2], space, mode, false);
            if i >= 4096 {
                for (sum, sample) in energy.iter_mut().zip(y) {
                    *sum += sample * sample;
                }
            }
        }
        energy
    }

    #[test]
    fn spatial_itd_head_shadow_front_back_and_mono_speakers() {
        for rate in [44_100.0, 48_000.0, 96_000.0] {
            let space = at(90.0);
            let d = half_delay(rate);
            let mut hp = BinauralStage::new(rate, 0, Koptelefoon);
            let mut sp = BinauralStage::new(rate, 0, Speakers);
            let mut arrival = [usize::MAX; 2];
            for i in 0..(2 * d + 12) {
                let x = if i == 0 { 1.0 } else { 0.0 };
                let h = hp.process([x; 2], space, Koptelefoon, false);
                let s = sp.process([x; 2], space, Speakers, false);
                for ear in 0..2 {
                    if h[ear].abs() > 1e-4 && arrival[ear] == usize::MAX {
                        arrival[ear] = i;
                    }
                    assert_eq!(s[ear] != 0.0, i == d, "speaker arrival at {rate} Hz");
                }
                assert!(((s[0] + s[1]) * 0.5 - if i == d { 1.0 } else { 0.0 }).abs() < 1e-6);
            }
            let expected = 1000.0 * (RADIUS / SOUND_SPEED) * (FRAC_PI_2 + 1.0);
            assert!((hp.telemetry().itd_ms - expected).abs() < 0.0001);
            assert_eq!(hp.telemetry().ear_lead_dir, 1.0);
            assert!(arrival[1] >= leading_delay(rate));
            assert!((arrival[0] as f32 - arrival[1] as f32 - expected * rate / 1000.0).abs() < 2.0);
            assert_eq!(sp.telemetry().itd_ms, 0.0);
            assert_eq!(sp.telemetry().ear_lead_dir, 0.0);
            let side = energy_at(at(90.0), 10_000.0, rate, Koptelefoon);
            assert!(10.0 * (side[1] / side[0]).log10() > 14.0);
            let front = energy_at(at(0.0), 4000.0, rate, Koptelefoon);
            let rear = energy_at(at(180.0), 4000.0, rate, Koptelefoon);
            let difference = 10.0 * (front[0] / rear[0]).log10();
            assert!(
                difference > 6.0,
                "front/rear = {difference} dB at {rate} Hz"
            );
        }
        assert_eq!(half_delay(48_000.0), 18);
    }

    #[test]
    fn spatial_distance_elevation_and_early_reflections_are_audible() {
        let rate = 48_000.0;
        let origin = at(0.0);
        let near = TrackSpace {
            distance_m: 0.25,
            ..origin
        };
        let far = TrackSpace {
            distance_m: 12.0,
            ..origin
        };
        let above = TrackSpace {
            height_deg: 90.0,
            ..origin
        };
        let below = TrackSpace {
            height_deg: -60.0,
            ..origin
        };
        let level = |space, hz, mode| 10.0 * energy_at(space, hz, rate, mode)[0].log10();
        // 2x bounded proximity amplitude plus the 4.5 dB chest band.
        let warmth = level(near, 220.0, Speakers) - level(origin, 220.0, Speakers);
        assert!((warmth - 10.52).abs() < 0.1);
        let air_loss = level(far, 12_000.0, Speakers) - level(far, 200.0, Speakers);
        assert!(air_loss < -7.0);
        assert!(level(above, 8000.0, Koptelefoon) > level(above, 10800.0, Koptelefoon) + 6.0);
        assert!(level(below, 260.0, Koptelefoon) > level(origin, 260.0, Koptelefoon) + 1.5);
        let mut room = BinauralStage::new(rate, 0, Koptelefoon);
        let mut late = [0.0_f32; 2];
        for i in 0..2048 {
            let frame = room.process(
                [if i == 0 { 1.0 } else { 0.0 }; 2],
                at(90.0),
                Koptelefoon,
                false,
            );
            if i > 100 {
                // A vertical bounce is common to both ears; the wall tap has opposite polarity.
                late[0] = late[0].max((frame[0] + frame[1]).abs());
                late[1] = late[1].max((frame[0] - frame[1]).abs());
            }
        }
        assert!(late.into_iter().all(|peak| peak > 0.04));
    }

    #[test]
    fn warm_monitor_paths_crossfade_linearly_for_exactly_twenty_ms() {
        let rate = 48_000.0;
        let space = at(-78.0);
        let mut hp = BinauralStage::new(rate, 4, Koptelefoon);
        let mut sp = BinauralStage::new(rate, 4, Speakers);
        let mut switch = BinauralStage::new(rate, 4, Koptelefoon);
        for i in 0..6000 {
            let input = [(i as f32 * 0.21).cos(), (i as f32 * 0.11).sin()];
            let speaker = (2100..4020).contains(&i);
            let y = switch.process(
                input,
                space,
                if speaker { Speakers } else { Koptelefoon },
                true,
            );
            let h = hp.process(input, space, Koptelefoon, true);
            let s = sp.process(input, space, Speakers, true);
            let blend = if i < 4020 {
                ((i as f32 - 2099.0) / 960.0).clamp(0.0, 1.0)
            } else {
                (1.0 - (i as f32 - 4019.0) / 960.0).clamp(0.0, 1.0)
            };
            for ear in 0..2 {
                let expected = h[ear] * (1.0 - blend) + s[ear] * blend;
                assert!((y[ear] - expected).abs() < 4e-6);
            }
        }
    }

    #[test]
    fn native_side_survives_and_hot_edit_inherits_room_and_motion() {
        let rate = 48_000.0;
        let space = TrackSpace {
            orbit: 0.42,
            ..at(-142.0)
        };
        let mut old = BinauralStage::new(rate, 7, Koptelefoon);
        let mut reference = BinauralStage::new(rate, 7, Koptelefoon);
        let mut edit = BinauralStage::new(rate, 2, Koptelefoon);
        let mut side_energy = 0.0;
        for i in 0..6000 {
            let x = (0.03 * i as f32).sin();
            let input = if i < 1000 { [x, -x] } else { [x; 2] };
            let expected = reference.process(input, space, Koptelefoon, true);
            if i < 1000 {
                assert_eq!(expected[0], -expected[1]);
                side_energy += expected[0] * expected[0];
            }
            if i == 3000 {
                edit.inherit(&mut old);
            }
            let stage = if i < 3000 { &mut old } else { &mut edit };
            assert_eq!(stage.process(input, space, Koptelefoon, true), expected);
        }
        assert!(side_energy > 50.0);
        edit.reset();
        assert_eq!(edit.telemetry(), SpatialTelemetry::default());
        assert_eq!(
            edit.breath_phase,
            BinauralStage::new(rate, 2, Koptelefoon).breath_phase
        );
        for _ in 0..8192 {
            assert_eq!(edit.process([0.0; 2], space, Koptelefoon, false), [0.0; 2]);
        }
    }

    #[test]
    fn breathing_is_track_seeded_and_still_at_rest() {
        let mut stage = BinauralStage::new(48_000.0, 1, Koptelefoon);
        let mut other = BinauralStage::new(48_000.0, 2, Koptelefoon);
        let space = at(0.0);
        for _ in 0..256 {
            stage.process([0.0; 2], space, Koptelefoon, true);
            other.process([0.0; 2], space, Koptelefoon, true);
        }
        assert_eq!(stage.telemetry().angle_rad, 0.0);
        for _ in 0..2000 {
            stage.process([0.2; 2], space, Koptelefoon, true);
            other.process([0.2; 2], space, Koptelefoon, true);
        }
        assert!(stage.telemetry().angle_rad.abs() > 0.005);
        assert!(stage.telemetry().angle_rad.to_degrees().abs() <= 2.5);
        assert!((stage.telemetry().angle_rad - other.telemetry().angle_rad).abs() > 0.01);
        for _ in 0..CONTROL {
            stage.process([0.2; 2], space, Koptelefoon, false);
        }
        assert_eq!(stage.telemetry().angle_rad, 0.0);
    }
}
