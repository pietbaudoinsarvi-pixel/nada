use super::{ChantSchool, PitchOrnament, TunedNote, height, lower_step, median_length, set_height};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorKind {
    PrastavaEntry,
    StructuralApex,
    InteriorStep,
    NidhanaCadence,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct YoniAnchor {
    pub kind: AnchorKind,
    pub note: TunedNote,
}

pub fn extract_yoni(notes: &[TunedNote]) -> Vec<YoniAnchor> {
    if notes.is_empty() {
        return Vec::new();
    }
    let mut notes = notes.to_vec();
    notes.sort_by(|a, b| a.start_beats.total_cmp(&b.start_beats));
    let median = median_length(&notes);
    notes
        .iter()
        .enumerate()
        .map(|(i, &note)| {
            let kind = if i == 0 {
                AnchorKind::PrastavaEntry
            } else if i + 1 == notes.len() {
                AnchorKind::NidhanaCadence
            } else if height(&note) > height(&notes[i - 1])
                && height(&note) >= height(&notes[i + 1])
                || note.length_beats >= 1.5 * median
            {
                AnchorKind::StructuralApex
            } else {
                AnchorKind::InteriorStep
            };
            YoniAnchor { kind, note }
        })
        .collect()
}

fn voice(a: YoniAnchor, r: TunedNote) -> TunedNote {
    TunedNote {
        pitch: a.note.pitch,
        cents: a.note.cents,
        ornament: a.note.ornament,
        ..r
    }
}

/// Pin both endpoints. Within those bounds give each structural apex the
/// longest available syllable, reserving one slot for every intervening note.
fn expanded(
    y: &[YoniAnchor],
    rhythm: &[TunedNote],
    key: &str,
    school: ChantSchool,
) -> Vec<TunedNote> {
    let n = y.len();
    let m = rhythm.len();
    let mut slots = vec![0; n];
    slots[n - 1] = m - 1;
    let mut left = 0;
    for (i, anchor) in y.iter().enumerate().skip(1) {
        if i != n - 1 && anchor.kind != AnchorKind::StructuralApex {
            continue;
        }
        let first = slots[left] + (i - left);
        let last = m - (n - i);
        let slot = if i == n - 1 {
            m - 1
        } else {
            (first..=last)
                .max_by(|&a, &b| {
                    rhythm[a]
                        .length_beats
                        .total_cmp(&rhythm[b].length_beats)
                        .then_with(|| b.cmp(&a))
                })
                .unwrap()
        };
        for j in left + 1..=i {
            slots[j] = slots[left] + (j - left) * (slot - slots[left]) / (i - left);
        }
        left = i;
    }
    let mut result = Vec::with_capacity(m);
    let mut src = 0;
    let mut current = height(&y[0].note);
    for (j, &event) in rhythm.iter().enumerate() {
        if src + 1 < n && j == slots[src + 1] {
            src += 1;
        }
        let mut note = voice(y[src], event);
        if slots[src] == j {
            current = height(&note);
        } else if src + 1 < n {
            let target = height(&y[src + 1].note);
            let lower = lower_step(current, key, school);
            // Ascending calls retain their reciting pitch until the next onset.
            if lower > target {
                current = lower;
            }
            set_height(&mut note, current);
            note.ornament = PitchOrnament::None;
        }
        result.push(note);
    }
    result
}

/// Fold monotone descents into one breath. A rise, an existing ornament or a
/// fourth terrace needs a new articulation inside the same target syllable.
/// Allocate subdivisions in proportion to the source durations.
fn fold_syllable(group: &[YoniAnchor], event: TunedNote, result: &mut Vec<TunedNote>) {
    let total: f64 = group.iter().map(|a| a.note.length_beats).sum();
    let mut i = 0;
    let mut start = event.start_beats;
    while i < group.len() {
        let mut note = voice(group[i], event);
        let origin = height(&note);
        let mut steps = [0.; 3];
        let mut count = 0;
        if note.ornament.is_none() {
            for a in group[i + 1..].iter().take(3) {
                let step = height(&a.note) - origin;
                if !a.note.ornament.is_none()
                    || step >= if count == 0 { 0. } else { steps[count - 1] }
                {
                    break;
                }
                steps[count] = step;
                count += 1;
            }
        }
        let next = i + 1 + count;
        if count > 0 {
            note.ornament = PitchOrnament::Karsana {
                steps,
                count: count as u8,
            };
        }
        let part: f64 = group[i..next].iter().map(|a| a.note.length_beats).sum();
        note.start_beats = start;
        note.length_beats = if next == group.len() {
            event.start_beats + event.length_beats - start
        } else {
            event.length_beats * part / total
        };
        start += note.length_beats;
        result.push(note);
        i = next;
    }
}

pub fn uha_adapt(
    y: &[YoniAnchor],
    target_rhythm: &[TunedNote],
    key: &str,
    school: ChantSchool,
) -> Vec<TunedNote> {
    if y.is_empty() || target_rhythm.is_empty() {
        return Vec::new();
    }
    let mut sorted;
    let target_rhythm = if target_rhythm.is_sorted_by(|a, b| a.start_beats <= b.start_beats) {
        target_rhythm
    } else {
        sorted = target_rhythm.to_vec();
        sorted.sort_by(|a, b| a.start_beats.total_cmp(&b.start_beats));
        &sorted
    };
    let n = y.len();
    let m = target_rhythm.len();
    if m == n {
        return y
            .iter()
            .zip(target_rhythm)
            .map(|(&a, &r)| voice(a, r))
            .collect();
    }
    if n == 1 {
        return target_rhythm.iter().map(|&r| voice(y[0], r)).collect();
    }
    if m > n {
        return expanded(y, target_rhythm, key, school);
    }
    let mut result = Vec::with_capacity(m);
    if m == 1 {
        let mut event = target_rhythm[0];
        let share = y[n - 1].note.length_beats / y.iter().map(|a| a.note.length_beats).sum::<f64>();
        let tail = event.length_beats * share;
        event.length_beats -= tail;
        fold_syllable(&y[..n - 1], event, &mut result);
        event.start_beats += event.length_beats;
        event.length_beats = tail;
        result.push(voice(y[n - 1], event));
        return result;
    }
    let mut src = 0;
    for (j, &event) in target_rhythm.iter().enumerate() {
        let next = if j + 1 == m {
            n
        } else if j + 2 == m {
            n - 1
        } else {
            let ideal = (j + 1) * (n - 1) / (m - 1);
            let max_index = n - (m - j - 1);
            let lo = (src + 1).max(ideal.saturating_sub(1));
            let hi = (ideal + 1).clamp(lo, max_index);
            (lo..=hi)
                .min_by_key(|&k| (y[k].kind != AnchorKind::StructuralApex, ideal.abs_diff(k)))
                .unwrap()
        };
        fold_syllable(&y[src..next], event, &mut result);
        src = next;
    }
    result
}
