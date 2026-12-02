//! Living loops: with `project.alive` above zero, every loop repeat after the
//! first breathes a little differently, so the ear never settles into autopilot.

use super::{Source, frame_at};
use crate::{Project, pocket::is_kick};
use std::{cmp::Reverse, collections::BTreeMap};

/// The golden ratio conjugate, the most irrational step there is.
const PHI: f64 = 0.618_033_988_749_894_9;

/// Maximum drift either way, leaving both neighbors (including the next lap)
/// their own half of the space above the minimum attack gap.
pub(super) fn shift_limit(onsets: &BTreeMap<u64, f64>, at: u64, period: f64, tempo: f64) -> u64 {
    use std::ops::Bound::{Excluded, Unbounded};
    let beat = onsets[&at];
    let prev = onsets.range(..at).next_back().map_or_else(
        || onsets.last_key_value().unwrap().1 - period,
        |(_, beat)| *beat,
    );
    let next = onsets.range((Excluded(at), Unbounded)).next().map_or_else(
        || onsets.first_key_value().unwrap().1 + period,
        |(_, beat)| *beat,
    );
    // Fractional-frame periods can round in either direction on later laps.
    let gap = ((beat - prev).min(next - beat) * (60. * f64::from(crate::SAMPLE_RATE) / tempo))
        .floor() as u64;
    let room = gap.saturating_sub(crate::orbit_rhythm::MIN_ATTACK_GAP_FRAMES) / 2;
    room.min(u64::from(crate::SAMPLE_RATE) / 100)
}

/// Resolve coincident kick and bass phases in overlapping loops. The tighter
/// clip determines the available drift, and the earliest attack anchors lap 0.
pub(super) fn share_kick_sub_timing(project: &Project, sources: &mut [Source]) {
    let tempo = project.tempo_bpm;
    let tracks = || {
        project.order.iter().enumerate().filter_map(|(i, name)| {
            match project.tracks[name].instrument.as_ref()?.kind.as_str() {
                "kit" | "drums" => Some((i, false)),
                "sub808" => Some((i, true)),
                _ => None,
            }
        })
    };
    let mut phases = BTreeMap::<_, Vec<_>>::new();
    for (i, bass) in tracks() {
        for n in sources[i].notes.iter().filter(|n| bass || is_kick(n.pitch)) {
            let Some(period) = n.repeat else { continue };
            let phase = frame_at(n.beat.rem_euclid(period), tempo) % frame_at(period, tempo).max(1);
            phases.entry((phase, period.to_bits())).or_default().push((
                n.beat,
                n.clip_end,
                n.shift_limit,
                n.seed,
                bass,
            ));
        }
    }

    let mut timing = BTreeMap::new();
    for ((phase, period), mut entries) in phases {
        let period = f64::from_bits(period);
        entries.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut rest = entries.as_slice();
        while let Some(&(anchor, mut end, mut limit, _, bass)) = rest.first() {
            let mut paired = false;
            let mut len = 1;
            for &(beat, clip_end, shift_limit, _, is_bass) in &rest[1..] {
                if beat >= end {
                    break;
                }
                end = end.max(clip_end);
                limit = limit.min(shift_limit);
                paired |= bass != is_bass;
                len += 1;
            }
            let (group, remaining) = rest.split_at(len);
            rest = remaining;
            if paired {
                let seed = seed("kick-sub", 0, phase);
                for &(beat, _, _, onset_seed, _) in group {
                    let lap = ((beat - anchor) / period).round() as u64;
                    timing.insert(onset_seed, (anchor, limit, seed, lap));
                }
            }
        }
    }
    if timing.is_empty() {
        return;
    }
    for (i, _) in tracks() {
        let source = &mut sources[i];
        let notes = std::sync::Arc::get_mut(&mut source.notes).unwrap();
        source.events.clear();
        for (index, n) in notes.iter_mut().enumerate() {
            if let Some(&(anchor, limit, seed, lap)) = timing.get(&n.seed) {
                n.beat = anchor;
                n.shift_limit = limit;
                n.timing_seed = seed;
                n.timing_lap = lap;
            }
            if frame_at(n.beat_at(0), tempo) < frame_at(n.clip_end, tempo) {
                source.events.push(Reverse((n.span(0, tempo).0, index, 0)));
            }
        }
    }
}

/// A stable seed for an onset or clip of a track.
pub(super) fn seed(track: &str, clip: usize, onset: u64) -> u64 {
    let name = track.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    });
    mix(name ^ mix(clip as u64) ^ mix(onset).rotate_left(29))
}

/// Three values in -1..1 for repeat `lap`. Each is a Weyl sequence with its own
/// golden-ratio step, so the same seed never repeats and seeds drift apart.
pub(super) fn breath(seed: u64, lap: u64) -> [f64; 3] {
    std::array::from_fn(|j| breath_at(seed, lap, j as u64))
}

pub(super) fn breath_at(seed: u64, lap: u64, dimension: u64) -> f64 {
    let k = mix(seed.wrapping_add(dimension));
    let start = (k >> 11) as f64 / (1u64 << 53) as f64;
    let step = 0.25 + 0.5 * ((((k & 0xf_ffff) + 1) as f64) * PHI).fract();
    2. * (start + lap as f64 * step).fract() - 1.
}

fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breath_is_bounded_deterministic_and_never_repeats() {
        let s = seed("drums", 0, 3);
        assert_eq!(s, seed("drums", 0, 3));
        assert_ne!(s, seed("drums", 0, 4));
        let laps: Vec<_> = (1..200).map(|lap| breath(s, lap)).collect();
        assert!(laps.iter().flatten().all(|x| (-1.0..1.0).contains(x)));
        for (i, a) in laps.iter().enumerate() {
            assert!(laps[i + 1..].iter().all(|b| a != b), "lap {i} repeats");
        }
    }
}
