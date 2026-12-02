//! A single addressed tap accumulates stereo energy in the processing path.
//! History and family geometry are sampled only on the visual hop.
use super::{Engine, Frame};
use crate::live::{CausalProbe, PROBE_SIGNAL, VISUAL_HOP, decode_probe};

#[derive(Default)]
pub(super) struct Tap {
    pub slot: Option<usize>,
    previous: [Frame; 2],
    energy: [f32; 2],
    difference: [f32; 2],
    frames: u32,
    wet: f32,
    channel_peak: f32,
}

impl Tap {
    #[inline]
    pub fn observe(&mut self, before: Frame, after: Frame, wet: f32) {
        for (i, [l, r]) in [before, after].into_iter().enumerate() {
            let [pl, pr] = self.previous[i];
            let (dl, dr) = (l - pl, r - pr);
            self.difference[i] += dl * dl + dr * dr;
            self.energy[i] += l * l + r * r;
            self.previous[i] = [l, r];
        }
        self.frames += 1;
        self.wet = wet;
    }

    #[inline]
    pub(super) fn observe_channel(&mut self, [l, r]: Frame) {
        self.channel_peak = self.channel_peak.max(l.abs()).max(r.abs());
    }

    fn finish(&mut self) -> Option<[f32; 4]> {
        let n = std::mem::take(&mut self.frames);
        let energy = std::mem::take(&mut self.energy);
        let difference = std::mem::take(&mut self.difference);
        if n != VISUAL_HOP as u32 {
            return None;
        }
        let rms = energy.map(|e| (e / (2 * n) as f32).sqrt());
        let brightness = std::array::from_fn::<_, 2, _>(|i| {
            if energy[i] > 1e-20 {
                (difference[i] / energy[i]).sqrt()
            } else {
                0.0
            }
        });
        Some([rms[0], rms[1], brightness[0], brightness[1]])
    }
}

impl Engine {
    pub(crate) fn arm_probe(&mut self, tag: u64) {
        if self.probe_tag == tag {
            return;
        }
        if let Some((owner, _)) = decode_probe(self.probe_tag)
            && let Some(strip) = self.strip_for_owner_mut(owner)
        {
            strip.tap = None;
        }
        self.probe_tag = tag;
        if let Some((owner, slot)) = decode_probe(tag)
            && let Some(strip) = self.strip_for_owner_mut(owner)
            && (slot.map_or(strip.instrument.is_some(), |i| i < strip.effects.len())
                || slot == Some(crate::live::SPATIAL_SLOT) && strip.placed.is_some())
        {
            strip.tap = Some(Tap {
                slot,
                ..Default::default()
            });
        }
    }

    pub(crate) fn sample_probe(
        &mut self,
        out: &mut CausalProbe,
        history: &mut [[f32; 4]; 16],
        arrangement_audible: bool,
        output_audible: bool,
    ) {
        let tag = self.probe_tag;
        let fresh = tag != out.tag;
        if fresh {
            history.fill([0.0; 4]);
            *out = CausalProbe::default();
        }
        let Some((owner, slot)) = decode_probe(tag) else {
            return;
        };
        let Some(strip) = self.strip_for_owner_mut(owner) else {
            return;
        };
        let Some(tap) = &mut strip.tap else { return };
        let hop = tap.finish();
        // The post-mute, post-solo channel peak spans the same hop as the tap.
        let peak = std::mem::take(&mut tap.channel_peak);
        let heard = arrangement_audible && output_audible && peak > 1e-6;
        let audible = heard && hop.is_some_and(|h| h[0].max(h[1]) > 1e-6);
        out.flags = if audible { PROBE_SIGNAL } else { 0 };
        out.wet = tap.wet;
        out.tag = tag;
        out.spatial = strip
            .placed
            .as_ref()
            .map_or_else(Default::default, |p| p.stage.telemetry());
        out.ear_phase = slot.map_or(0.0, |idx| strip.ear_phase(idx));
        if let Some(hop) = hop {
            // Keep the audio timeline continuous behind the frozen glass. On a
            // new attack the preceding silence must still occupy its real hops.
            history.rotate_left(1);
            history[15] = if arrangement_audible { hop } else { [0.; 4] };
            if audible {
                out.trace = *history;
            }
        }
        if !audible && !fresh {
            return;
        }
        if slot == Some(crate::live::SPATIAL_SLOT) {
            out.family = crate::live::ProbeFamily::Spatial as u8;
        } else if let Some(fx) = slot.and_then(|i| strip.effects.get(i)) {
            out.gr_db = fx.dsp.gain_reduction_db().unwrap_or(0.0);
            out.family = fx.dsp.probe_state(&mut out.state) as u8;
        } else if let Some(inst) = &strip.instrument {
            out.family = inst.dsp.probe_state(&inst.values, &mut out.state) as u8;
        }
        if out.family != crate::live::ProbeFamily::Sacred as u8 {
            for x in &mut out.state {
                *x = x.clamp(0.0, 1.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn brightness_preserves_antiphase_energy_and_first_difference_across_hops() {
        let mut tap = Tap::default();
        for hop in 0..2 {
            for i in 0..VISUAL_HOP {
                let v = if i % 2 == 0 { 0.25 } else { -0.25 };
                tap.observe([v, -v], [0.5, -0.5], 1.0);
            }
            let h = tap.finish().unwrap();
            assert_eq!(h[0], 0.25);
            assert_eq!(h[1], 0.5);
            if hop == 0 {
                // Both inputs begin from silence.
                assert!(h[2] > 1.99 && h[2] < 2.0);
                assert_eq!(h[3], 1.0 / 16.0);
            } else {
                assert_eq!(h[2..], [2.0, 0.0]);
            }
        }
    }
}
