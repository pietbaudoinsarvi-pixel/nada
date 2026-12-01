//! Contrapuntal motif transformations (`Motief-Spiegel` in `Noten` & `nada motif` CLI).
//!
//! Four timeless Bach / King Crimson melody transformations operating on any `NoteClip`
//! while preserving exact microtonal `cents` (`22-shruti`), velocities, and strict clip bounds:
//! - `Mirror` (`Spiegel melodie`): vertical inversion around the opening anchor pitch
//! - `Reverse` (`Keer om`): exact temporal retrograde inside the clip pattern length
//! - `DoubleBreath` (`Dubbele adem`): 2x augmentation (ideal for bass / cantus firmus)
//! - `DoublePace` (`Dubbele vaart`): 0.5x diminution (ideal for lyrical ornamentation)

use crate::project::{NoteClip, TunedNote, parse_tuned_notes};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotifOp {
    Mirror,
    Reverse,
    DoubleBreath,
    DoublePace,
}

impl MotifOp {
    pub const ALL: [Self; 4] = [
        Self::Mirror,
        Self::Reverse,
        Self::DoubleBreath,
        Self::DoublePace,
    ];

    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug.trim().to_ascii_lowercase().as_str() {
            "mirror" | "spiegel" | "invert" | "inversie" => Some(Self::Mirror),
            "reverse" | "keer" | "keer_om" | "retrograde" => Some(Self::Reverse),
            "double" | "dubbele_adem" | "augment" | "trager" => Some(Self::DoubleBreath),
            "half" | "dubbele_vaart" | "diminish" | "sneller" => Some(Self::DoublePace),
            _ => None,
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::Mirror => "mirror",
            Self::Reverse => "reverse",
            Self::DoubleBreath => "double",
            Self::DoublePace => "half",
        }
    }

    pub fn label_nl(self) -> &'static str {
        match self {
            Self::Mirror => "Spiegel melodie",
            Self::Reverse => "Keer om",
            Self::DoubleBreath => "Dubbele adem",
            Self::DoublePace => "Dubbele vaart",
        }
    }

    pub fn help_nl(self) -> &'static str {
        match self {
            Self::Mirror => "Keert stijgende en dalende stappen om rond de eerste noot.",
            Self::Reverse => "Speelt je lijn exact achterstevoren met behoud van microtonen.",
            Self::DoubleBreath => "Rekt de hele lijn tweemaal uit voor een brede bas of tegenstem.",
            Self::DoublePace => "Versnelt de hele lijn tweemaal voor een levendige variatie.",
        }
    }
}

fn format_notes(notes: &[TunedNote]) -> String {
    let mut lines = Vec::with_capacity(notes.len());
    for n in notes {
        let pitch_tok = if n.cents != 0.0 {
            format!("{}{:+}c", n.pitch, n.cents)
        } else {
            format!("{}", n.pitch)
        };
        lines.push(format!(
            "{} {} {} {}",
            n.start_beats, pitch_tok, n.length_beats, n.velocity
        ));
    }
    lines.join("\n")
}

/// Apply a contrapuntal `MotifOp` in place on `clip`. Returns a plain-Dutch summary string.
pub fn transform_clip(clip: &mut NoteClip, op: MotifOp) -> Result<String, String> {
    let mut notes = parse_tuned_notes(&clip.notes)?;
    if notes.is_empty() {
        return Err("Deze clip bevat nog geen noten om te vormen.".into());
    }

    let pattern_len = clip.loop_beats.unwrap_or(clip.length_beats).max(0.25);

    match op {
        MotifOp::Mirror => {
            let anchor = i32::from(notes[0].pitch);
            let anchor_cents = notes[0].cents;
            for n in &mut notes {
                let delta = i32::from(n.pitch) - anchor;
                let reflected = (anchor - delta).clamp(36, 96) as u8;
                n.pitch = reflected;
                n.cents = (2.0 * anchor_cents - n.cents).clamp(-1200.0, 1200.0);
            }
        }
        MotifOp::Reverse => {
            for n in &mut notes {
                let end = (n.start_beats + n.length_beats).min(pattern_len);
                let new_start = (pattern_len - end).max(0.0);
                let new_len = n.length_beats.min((pattern_len - new_start).max(0.05));
                n.start_beats = new_start;
                n.length_beats = new_len;
            }
            notes.sort_by(|a, b| a.start_beats.total_cmp(&b.start_beats));
        }
        MotifOp::DoubleBreath => {
            let new_len = (clip.length_beats * 2.0).min(256.0);
            clip.length_beats = new_len;
            if let Some(lb) = clip.loop_beats {
                clip.loop_beats = Some((lb * 2.0).min(new_len));
            }
            let bound = clip.loop_beats.unwrap_or(clip.length_beats);
            for n in &mut notes {
                let s = (n.start_beats * 2.0).min((bound - 0.05).max(0.0));
                let l = (n.length_beats * 2.0).min((bound - s).max(0.05));
                n.start_beats = s;
                n.length_beats = l;
            }
        }
        MotifOp::DoublePace => {
            let bound = pattern_len;
            for n in &mut notes {
                n.start_beats = (n.start_beats * 0.5).max(0.0);
                n.length_beats = (n.length_beats * 0.5)
                    .max(0.05)
                    .min((bound - n.start_beats).max(0.05));
            }
        }
    }

    clip.notes = format_notes(&notes);
    Ok(format!(
        "{}: {} noten omgevormd.",
        op.label_nl(),
        notes.len()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_clip() -> NoteClip {
        NoteClip {
            start_beats: 0.0,
            length_beats: 4.0,
            notes: "0 62 0.8 0.78\n1 66-13.69c 0.8 0.82\n2 69+1.96c 1.2 0.86".into(),
            loop_beats: None,
        }
    }

    #[test]
    fn all_four_motif_ops_preserve_bounds_and_musical_invariants() {
        for op in MotifOp::ALL {
            assert!(!op.label_nl().contains('—'));
            assert!(!op.help_nl().contains('—'));
            let mut clip = sample_clip();
            let msg = transform_clip(&mut clip, op).expect("transform");
            assert!(!msg.contains('—'));
            let parsed = parse_tuned_notes(&clip.notes).expect("valid");
            assert_eq!(parsed.len(), 3);
            for n in &parsed {
                assert!(n.start_beats >= 0.0);
                assert!(n.start_beats + n.length_beats <= clip.length_beats + 1e-3);
            }
        }

        // Mirror reflects +4 -> -4 and +7 -> -7 around anchor 62.
        let mut m = sample_clip();
        let _ = transform_clip(&mut m, MotifOp::Mirror).unwrap();
        let mp = parse_tuned_notes(&m.notes).unwrap();
        assert_eq!(mp.iter().map(|n| n.pitch).collect::<Vec<_>>(), [62, 58, 55]);

        // Double reverse is identity on pitches and start order!
        let mut r = sample_clip();
        let _ = transform_clip(&mut r, MotifOp::Reverse).unwrap();
        let rp = parse_tuned_notes(&r.notes).unwrap();
        assert_eq!(rp.iter().map(|n| n.pitch).collect::<Vec<_>>(), [69, 66, 62]);
        assert!((rp[0].cents - 1.96).abs() < 0.05);

        // DoubleBreath doubles clip length and note durations.
        let mut d = sample_clip();
        let _ = transform_clip(&mut d, MotifOp::DoubleBreath).unwrap();
        assert_eq!(d.length_beats, 8.0);
        let dp = parse_tuned_notes(&d.notes).unwrap();
        assert!((dp[1].start_beats - 2.0).abs() < 1e-4);

        // DoublePace halves note starts and durations.
        let mut h = sample_clip();
        let _ = transform_clip(&mut h, MotifOp::DoublePace).unwrap();
        let hp = parse_tuned_notes(&h.notes).unwrap();
        assert!((hp[2].start_beats - 1.0).abs() < 1e-4);
    }
}
