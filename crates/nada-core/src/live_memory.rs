//! Retrospective microtonal live capture (`Live Geheugen`).
//!
//! Keeps a bounded 30-second memory of notes played live via MIDI, computer keyboard,
//! Organism Keys, or Klanklab pads so inspiration played without pressing Record is
//! never lost. Preserves exact microtonal cent offsets (`22-shruti` / Organism Keys)
//! and harvests the latest continuous musical phrase into a valid `NoteClip`.

use crate::project::NoteClip;
use std::collections::VecDeque;

const MAX_EVENTS: usize = 256;
/// Keep live performance events for up to 30 seconds.
pub const WINDOW_SECS: f64 = 30.0;
/// Split phrases when more than 3.5 seconds of silence separate two notes.
const PHRASE_GAP_SECS: f64 = 3.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiveNoteEvent {
    pub time_s: f64,
    pub pitch: u8,
    pub cents: f32,
    pub velocity: f32,
    pub is_on: bool,
    /// Optional unique note identity so two keys sharing a sounding pitch pair cleanly on release.
    pub note_id: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HarvestedPhrase {
    pub clip: NoteClip,
    pub note_count: usize,
    pub summary_nl: String,
}

#[derive(Clone, Debug, Default)]
pub struct LiveMemory {
    events: VecDeque<LiveNoteEvent>,
    down: Vec<(u8, u64)>,
}

impl LiveMemory {
    pub fn new() -> Self {
        Self {
            events: VecDeque::with_capacity(MAX_EVENTS),
            down: Vec::with_capacity(MAX_EVENTS),
        }
    }

    pub fn clear(&mut self) {
        self.events.clear();
        self.release_keys();
    }

    pub fn prune(&mut self, now_s: f64) {
        if !now_s.is_finite() {
            return;
        }
        let cutoff = now_s - WINDOW_SECS;
        while self
            .events
            .front()
            .is_some_and(|e| e.time_s < cutoff || e.time_s > now_s + 1.0)
        {
            self.events.pop_front();
        }
    }

    pub fn record_on(&mut self, time_s: f64, pitch: u8, cents: f32, velocity: f32) {
        self.record_on_id(time_s, pitch, cents, velocity, 0);
    }

    pub fn record_on_id(
        &mut self,
        time_s: f64,
        pitch: u8,
        cents: f32,
        velocity: f32,
        note_id: u64,
    ) {
        if !time_s.is_finite() {
            return;
        }
        let key = (pitch.min(127), note_id);
        if !self.down.contains(&key) && self.down.len() < MAX_EVENTS {
            self.down.push(key);
        }
        self.prune(time_s);
        if self.events.len() >= MAX_EVENTS {
            self.events.pop_front();
        }
        self.events.push_back(LiveNoteEvent {
            time_s,
            pitch: pitch.min(127),
            cents: if cents.is_finite() {
                cents.clamp(-1200.0, 1200.0)
            } else {
                0.0
            },
            velocity: if velocity.is_finite() {
                velocity.clamp(0.05, 1.0)
            } else {
                0.78
            },
            is_on: true,
            note_id,
        });
    }

    pub fn record_off(&mut self, time_s: f64, pitch: u8) {
        self.record_off_id(time_s, pitch, 0);
    }

    pub fn record_off_id(&mut self, time_s: f64, pitch: u8, note_id: u64) {
        if !time_s.is_finite() {
            return;
        }
        if let Some(i) = self
            .down
            .iter()
            .position(|&(p, id)| p == pitch.min(127) && (note_id == 0 || note_id == id))
        {
            self.down.swap_remove(i);
        }
        self.prune(time_s);
        if self.events.len() >= MAX_EVENTS {
            self.events.pop_front();
        }
        self.events.push_back(LiveNoteEvent {
            time_s,
            pitch: pitch.min(127),
            cents: 0.0,
            velocity: 0.0,
            is_on: false,
            note_id,
        });
    }

    /// Includes a brief gap between live notes, so contextual cues wait for the player.
    pub fn is_performing(&self, now_s: f64) -> bool {
        !self.down.is_empty() || self.events.back().is_some_and(|e| now_s - e.time_s < 1.5)
    }

    /// The panic key silences held notes while the recent phrase stays available.
    pub fn release_keys(&mut self) {
        self.down.clear();
    }

    /// Locate the first `note_on` index of the latest continuous phrase within `WINDOW_SECS`,
    /// splitting on actual silence between a previous note's release and the next onset so
    /// slow sustained notes remain in one continuous phrase.
    fn latest_phrase_start(&self, now_s: f64) -> Option<usize> {
        let cutoff = now_s - WINDOW_SECS;
        // Collect indices of valid events inside window.
        let valid: Vec<usize> = self
            .events
            .iter()
            .enumerate()
            .filter(|(_, e)| e.time_s >= cutoff && e.time_s <= now_s + 1.0)
            .map(|(idx, _)| idx)
            .collect();
        // Pair each note_on with its release time so we measure actual inter-note silence.
        let mut on_spans: Vec<(usize, f64, f64)> = Vec::new();
        for (pos, &idx) in valid.iter().enumerate() {
            let ev = self.events[idx];
            if !ev.is_on {
                continue;
            }
            let off_t = valid[pos + 1..]
                .iter()
                .map(|&j| self.events[j])
                .find(|next| {
                    if ev.note_id != 0 && next.note_id != 0 {
                        !next.is_on && next.note_id == ev.note_id
                    } else {
                        next.pitch == ev.pitch && (!next.is_on || next.time_s > ev.time_s)
                    }
                })
                .map(|next| next.time_s)
                .unwrap_or_else(|| now_s.max(ev.time_s));
            on_spans.push((idx, ev.time_s, off_t.max(ev.time_s)));
        }
        if on_spans.is_empty() {
            return None;
        }
        let mut start_pos = on_spans.len() - 1;
        while start_pos > 0 {
            let next_on_t = on_spans[start_pos].1;
            let prev_end_t = on_spans[..start_pos]
                .iter()
                .map(|&(_, _, off)| off)
                .fold(f64::NEG_INFINITY, f64::max);
            if next_on_t - prev_end_t > PHRASE_GAP_SECS {
                break;
            }
            start_pos -= 1;
        }
        Some(on_spans[start_pos].0)
    }

    /// Number of recent note-on events in the latest continuous phrase within `WINDOW_SECS`.
    pub fn recent_note_count(&self, now_s: f64) -> usize {
        if !now_s.is_finite() {
            return 0;
        }
        let Some(start_idx) = self.latest_phrase_start(now_s) else {
            return 0;
        };
        let cutoff = now_s - WINDOW_SECS;
        self.events
            .iter()
            .skip(start_idx)
            .filter(|e| e.is_on && e.time_s >= cutoff && e.time_s <= now_s + 1.0)
            .count()
    }

    /// Harvest the latest continuous musical phrase into a strictly validated `NoteClip`.
    pub fn harvest_last_phrase(
        &self,
        tempo_bpm: f64,
        bar_beats: f64,
        start_beat: f64,
        now_s: f64,
    ) -> Option<HarvestedPhrase> {
        if !now_s.is_finite() {
            return None;
        }
        let bpm = if tempo_bpm.is_finite() {
            tempo_bpm.clamp(30.0, 260.0)
        } else {
            96.0
        };
        let bar = if bar_beats.is_finite() && bar_beats >= 1.0 {
            bar_beats
        } else {
            4.0
        };
        let cutoff = now_s - WINDOW_SECS;
        let start_idx = self.latest_phrase_start(now_s)?;
        let slice: Vec<LiveNoteEvent> = self
            .events
            .iter()
            .skip(start_idx)
            .copied()
            .filter(|e| e.time_s >= cutoff && e.time_s <= now_s + 1.0)
            .collect();

        let t0 = slice.iter().find(|e| e.is_on)?.time_s;
        let beats_per_sec = bpm / 60.0;

        let mut built: Vec<(f64, u8, f32, f64, f32)> = Vec::new();
        for (i, ev) in slice.iter().enumerate() {
            if !ev.is_on {
                continue;
            }
            let off_t = slice[i + 1..]
                .iter()
                .find(|next| {
                    if ev.note_id != 0 && next.note_id != 0 {
                        !next.is_on && next.note_id == ev.note_id
                    } else {
                        next.pitch == ev.pitch && (!next.is_on || next.time_s > ev.time_s)
                    }
                })
                .map(|next| next.time_s)
                .unwrap_or_else(|| (ev.time_s + 0.45).min(now_s.max(ev.time_s + 0.25)));
            let dur_s = (off_t - ev.time_s).clamp(0.08, 6.0);
            let beat = ((ev.time_s - t0).max(0.0)) * beats_per_sec;
            let dur_beats = (dur_s * beats_per_sec).clamp(0.125, 16.0);
            built.push((beat, ev.pitch, ev.cents, dur_beats, ev.velocity));
        }

        if built.is_empty() {
            return None;
        }

        let max_end = built
            .iter()
            .map(|(b, _, _, d, _)| b + d)
            .fold(0.0_f64, f64::max);
        let bars = (max_end / bar).ceil().max(1.0);
        let length_beats = (bars * bar).max(max_end + 0.05);

        let mut lines = Vec::with_capacity(built.len());
        for (beat, pitch, cents, dur, vel) in &built {
            let safe_dur = dur.min((length_beats - beat).max(0.05));
            let pitch_tok = if *cents != 0.0 {
                format!("{pitch}{cents:+}c")
            } else {
                format!("{pitch}")
            };
            lines.push(format!("{beat:.4} {pitch_tok} {safe_dur:.4} {vel:.3}"));
        }

        let note_count = built.len();
        let word = if note_count == 1 { "noot" } else { "noten" };
        let clip = NoteClip {
            start_beats: start_beat.max(0.0),
            length_beats,
            notes: lines.join("\n"),
            loop_beats: None,
        };
        Some(HarvestedPhrase {
            clip,
            note_count,
            summary_nl: format!("Laatste spel ({note_count} {word})"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::parse_tuned_notes;

    #[test]
    fn harvests_latest_microtonal_phrase_splitting_old_noodling() {
        let mut mem = LiveMemory::new();
        // Old noodling 12 seconds ago (separated by > 3.5s gap)
        mem.record_on(1.0, 60, 0.0, 0.7);
        mem.record_off(1.4, 60);

        // Fresh 3-note 22-shruti phrase starting at t = 10.0s
        mem.record_on(10.0, 62, 0.0, 0.80);
        mem.record_off(10.5, 62);
        mem.record_on(10.5, 66, -13.7, 0.85); // pure 5:4 major third!
        mem.record_off(11.1, 66);
        mem.record_on(11.1, 69, 2.0, 0.78); // pure 3:2 fifth!
        mem.record_off(11.8, 69);

        assert_eq!(mem.recent_note_count(12.2), 3);
        let phrase = mem
            .harvest_last_phrase(120.0, 4.0, 4.0, 12.2)
            .expect("harvest");
        assert_eq!(phrase.note_count, 3);
        assert_eq!(phrase.summary_nl, "Laatste spel (3 noten)");
        assert!(!phrase.summary_nl.contains('\u{2014}'));
        assert_eq!(phrase.clip.start_beats, 4.0);
        assert!(phrase.clip.length_beats >= 4.0);

        let parsed = parse_tuned_notes(&phrase.clip.notes).expect("valid notes");
        assert_eq!(parsed.len(), 3);
        assert!((parsed[1].cents - (-13.7)).abs() < 0.15);
        assert!((parsed[2].cents - 2.0).abs() < 0.15);
        for n in &parsed {
            assert!(n.start_beats + n.length_beats <= phrase.clip.length_beats + 1e-3);
        }
    }

    #[test]
    fn expires_events_older_than_window() {
        let mut mem = LiveMemory::new();
        mem.record_on(5.0, 64, 0.0, 0.8);
        mem.record_off(5.5, 64);
        assert_eq!(mem.recent_note_count(40.0), 0);
        assert!(mem.harvest_last_phrase(100.0, 4.0, 0.0, 40.0).is_none());
    }
}
