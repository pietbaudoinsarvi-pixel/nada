//! Beat-domain polyrhythms. The engine's sample clock resolves shared attacks.
use crate::{
    SAMPLE_RATE, TunedNote,
    engine::frame_at,
    project::{MAX_WRITTEN_EVENTS, NoteClip, parse_tuned_notes},
};

pub(crate) const MIN_ATTACK_GAP_FRAMES: u64 = (0.012 * SAMPLE_RATE as f64).ceil() as u64;
use serde::{Deserialize, Serialize};
use std::f64::consts::GOLDEN_RATIO;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum OrbitRatio {
    #[serde(rename = "34")]
    ThreeFour,
    #[default]
    #[serde(rename = "345")]
    Triangle345,
    #[serde(rename = "579")]
    Friction579,
    #[serde(rename = "4567")]
    Quartet4567,
    #[serde(rename = "phi")]
    GoldenSpiral,
}

impl OrbitRatio {
    pub const ALL: [Self; 5] = [
        Self::ThreeFour,
        Self::Triangle345,
        Self::Friction579,
        Self::Quartet4567,
        Self::GoldenSpiral,
    ];

    pub fn label_nl(self) -> &'static str {
        match self {
            Self::ThreeFour => "3 tegen 4",
            Self::Triangle345 => "Driehoek 3:4:5",
            Self::Friction579 => "Schuurklank 5:7:9",
            Self::Quartet4567 => "Kwartet 4:5:6:7",
            Self::GoldenSpiral => "Gulden spiraal",
        }
    }

    fn rates(self) -> &'static [f64] {
        match self {
            Self::ThreeFour => &[3., 4.],
            Self::Triangle345 => &[3., 4., 5.],
            Self::Friction579 => &[5., 7., 9.],
            Self::Quartet4567 => &[4., 5., 6., 7.],
            Self::GoldenSpiral => &[3., 3. * GOLDEN_RATIO, 3. * GOLDEN_RATIO * GOLDEN_RATIO],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OrbitSettings {
    pub ratio: OrbitRatio,
    pub converge: f64,
    pub density: f64,
    pub collision: f64,
}

impl Default for OrbitSettings {
    fn default() -> Self {
        Self {
            ratio: OrbitRatio::default(),
            converge: 0.,
            density: 0.8,
            collision: 0.55,
        }
    }
}

impl OrbitSettings {
    pub fn validate(self) -> Result<(), String> {
        for (name, value, min) in [
            ("converge", self.converge, -1.),
            ("density", self.density, 0.),
            ("collision", self.collision, 0.),
        ] {
            if !(min..=1.).contains(&value) {
                return Err(format!(
                    "orbit_rhythm.{name}: verwacht een getal tussen {min} en 1."
                ));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OrbitReport {
    /// A shared attack appears once, including at a seam between two bars.
    pub collision_beats: Vec<f64>,
    /// The audible attacks of each lane, in clip-local quarter notes.
    pub lane_ticks: Vec<Vec<f64>>,
}

pub fn warp_time(u: f64, bar_beats: f64, converge: f64) -> f64 {
    if u == 0. || u == 1. || converge.abs() < 1e-6 {
        return bar_beats * u;
    }
    let exponent = -2. * converge;
    bar_beats * ((exponent * u).exp_m1() / exponent.exp_m1())
}

/// One bar of Euclidean pulses. The residue form gives a rotation of the
/// Bjorklund necklace starting with a pulse. At minimum density only beat one sounds.
fn orbit_ticks(settings: OrbitSettings, bar_beats: f64) -> Vec<(f64, usize)> {
    let mut ticks = Vec::new();
    for (lane, &rate) in settings.ratio.rates().iter().enumerate() {
        let steps = rate.ceil() as usize;
        let pulses = ((steps as f64 * settings.density).round() as usize).max(1);
        for step in 0..steps {
            if (step * pulses) % steps < pulses {
                ticks.push((
                    warp_time(step as f64 / rate, bar_beats, settings.converge),
                    lane,
                ));
            }
        }
    }
    ticks.sort_by(|a, b| a.0.total_cmp(&b.0));
    ticks
}

fn timing(
    origin: f64,
    length_beats: f64,
    bar_beats: f64,
    tempo_bpm: f64,
    settings: OrbitSettings,
    mut on_attack: impl FnMut(f64, f64, u32),
) -> Result<OrbitReport, String> {
    settings.validate()?;
    if !(1.0..=999.).contains(&tempo_bpm) {
        return Err("Het tempo moet tussen 1 en 999 BPM liggen.".into());
    }
    let frames_per_beat = 60. * SAMPLE_RATE as f64 / tempo_bpm;
    let in_timeline = |beat: f64| (0.0..(1_u64 << 53) as f64).contains(&(beat * frames_per_beat));
    if !in_timeline(origin)
        || !in_timeline(origin + length_beats)
        || !in_timeline(bar_beats)
        || frame_at(bar_beats, tempo_bpm) == 0
        || frame_at(origin + length_beats, tempo_bpm) <= frame_at(origin, tempo_bpm)
    {
        return Err("Kies een maat en een clip van minstens één sample binnen het stuk.".into());
    }
    let bars = (length_beats / bar_beats).ceil();
    let ticks = orbit_ticks(settings, bar_beats);
    let too_long = "Deze herhaling is te lang om uit te schrijven. Kies een korter stukje.";
    // Bound the loop before casting. Each complete bar contributes a downbeat.
    if !(1.0..=MAX_WRITTEN_EVENTS as f64).contains(&bars) {
        return Err(too_long.into());
    }
    let mut written = 0;
    let mut report = OrbitReport {
        collision_beats: vec![],
        lane_ticks: vec![vec![]; settings.ratio.rates().len()],
    };
    let beat_per_frame = frames_per_beat.recip();
    let min_gap = MIN_ATTACK_GAP_FRAMES;
    let mut last = None;
    // Resolve each candidate to a frame just once. Repeating the beat-domain
    // pattern at each bar restarts even the irrational clock on the downbeat.
    for bar in 0..bars as usize {
        let start = bar as f64 * bar_beats;
        let end = ((bar + 1) as f64 * bar_beats).min(length_beats);
        let end_frame = frame_at(origin + end, tempo_bpm);
        let mut candidates = ticks
            .iter()
            .map(|&(offset, lane)| {
                let beat = start + offset;
                (frame_at(origin + beat, tempo_bpm), beat, lane)
            })
            .take_while(|&(_, beat, _)| beat < end)
            .peekable();
        while let Some((frame, beat, lane)) = candidates.next() {
            let mut lanes = 1_u8 << lane;
            while let Some((_, _, other)) = candidates.next_if(|item| item.0 == frame) {
                lanes |= 1 << other;
            }
            // The canonical position is shared by the report and the score.
            // Keep downbeats exact. At the far end of the f64 timeline use the
            // original representative if the canonical beat loses precision.
            let canonical = frame as f64 * beat_per_frame - origin;
            let represented = (origin + canonical) * frames_per_beat;
            let beat = if beat == start || (represented - frame as f64).abs() >= 0.5 {
                beat
            } else {
                canonical
            };
            // A fractional-frame loop length changes rounding on later laps.
            // Reserve the gap in continuous beat time as well as on this lap.
            let min_beats = min_gap as f64 * beat_per_frame;
            if frame >= end_frame
                || last.is_some_and(|(prev_frame, prev_beat)| {
                    frame - prev_frame < min_gap || beat - prev_beat < min_beats
                })
                || ((end_frame - frame < min_gap || end - beat < min_beats)
                    && (beat != start || (start > 0. && end == length_beats)))
            {
                continue;
            }
            let count = lanes.count_ones();
            written += 1 + usize::from(count > 1 && settings.collision > 0.);
            if written > MAX_WRITTEN_EVENTS {
                return Err(too_long.into());
            }
            for (lane, row) in report.lane_ticks.iter_mut().enumerate() {
                if lanes & (1 << lane) != 0 {
                    row.push(beat);
                }
            }
            if count > 1 {
                report.collision_beats.push(beat);
            }
            on_attack(beat, end, count);
            last = Some((frame, beat));
        }
    }
    Ok(report)
}

/// Audible positions for one cycle of the Lens or rhythm selector.
pub fn bar_report(
    bar_beats: f64,
    tempo_bpm: f64,
    settings: OrbitSettings,
) -> Result<OrbitReport, String> {
    timing(0., bar_beats, bar_beats, tempo_bpm, settings, |_, _, _| {})
}

/// Revoice successive attacks from the input phrase, preserving each note's
/// exact tuning and ornament. A shared attack can sound a simultaneous octave.
pub fn generate(
    source: &[TunedNote],
    length_beats: f64,
    bar_beats: f64,
    tempo_bpm: f64,
    settings: OrbitSettings,
) -> Result<(Vec<TunedNote>, OrbitReport), String> {
    generate_at(
        0.,
        source,
        length_beats,
        bar_beats,
        tempo_bpm,
        settings,
        true,
    )
}

fn generate_at(
    origin: f64,
    source: &[TunedNote],
    length_beats: f64,
    bar_beats: f64,
    tempo_bpm: f64,
    settings: OrbitSettings,
    octave: bool,
) -> Result<(Vec<TunedNote>, OrbitReport), String> {
    if source.is_empty() {
        return Err("Kies een lijn met minstens één noot.".into());
    }
    let mut notes = Vec::new();
    let mut phrase_index = 0;
    let report = timing(
        origin,
        length_beats,
        bar_beats,
        tempo_bpm,
        settings,
        |beat, end, count| {
            let source_note = source[phrase_index % source.len()];
            let accent = if count > 1 { settings.collision } else { 0. };
            let note = TunedNote {
                start_beats: beat,
                length_beats: source_note
                    .length_beats
                    .min(bar_beats * 0.09)
                    .max(tempo_bpm / (60. * SAMPLE_RATE as f64))
                    .min(end - beat),
                velocity: source_note.velocity + (1. - source_note.velocity) * accent,
                ..source_note
            };
            notes.push(note);
            if octave && accent > 0. {
                notes.push(TunedNote {
                    pitch: note
                        .pitch
                        .checked_add(12)
                        .filter(|&p| p <= 127)
                        .unwrap_or_else(|| note.pitch.saturating_sub(12)),
                    velocity: note.velocity * accent * 0.72,
                    ..note
                });
            }
            phrase_index += 1;
        },
    )?;
    Ok((notes, report))
}

pub fn transform_clip(
    clip: &mut NoteClip,
    bar_beats: f64,
    tempo_bpm: f64,
    settings: OrbitSettings,
) -> Result<OrbitReport, String> {
    transform_clip_for_instrument(clip, bar_beats, tempo_bpm, settings, None)
}

/// Pitched instruments sound the upper octave. Drum kits accent the original piece.
pub fn transform_clip_for_instrument(
    clip: &mut NoteClip,
    bar_beats: f64,
    tempo_bpm: f64,
    settings: OrbitSettings,
    instrument: Option<&crate::project::Device>,
) -> Result<OrbitReport, String> {
    let frames_per_beat = 60. * SAMPLE_RATE as f64 / tempo_bpm;
    let clip_end = clip.start_beats + clip.length_beats;
    if !(0.0..(1_u64 << 53) as f64).contains(&(clip_end * frames_per_beat))
        || frame_at(clip_end, tempo_bpm) <= frame_at(clip.start_beats, tempo_bpm)
    {
        return Err("De clip moet minstens één sample duren binnen het stuk.".into());
    }
    let playable_beats = if let Some(period) = clip.loop_beats {
        if !period.is_finite() || period <= 0. {
            return Err("Kies een geldige herhalingsduur voor Tijdskristal.".into());
        }
        if period < clip.length_beats && period * frames_per_beat < MIN_ATTACK_GAP_FRAMES as f64 {
            return Err("Een herhaling in Tijdskristal moet minstens 12 ms duren.".into());
        }
        period.min(clip.length_beats)
    } else {
        clip.length_beats
    };
    let mut source = parse_tuned_notes(&clip.notes)?;
    source.sort_by(|a, b| a.start_beats.total_cmp(&b.start_beats));
    let (mut notes, report) = generate_at(
        clip.start_beats,
        &source,
        playable_beats,
        bar_beats,
        tempo_bpm,
        settings,
        !matches!(instrument.map(|d| d.kind.as_str()), Some("drums" | "kit")),
    )?;
    if let Some(drums) = instrument.filter(|d| d.kind == "drums") {
        notes.retain(|note| drums.pads.contains_key(&note.pitch.to_string()));
    }
    clip.notes = notes
        .iter()
        .map(TunedNote::to_line)
        .collect::<Vec<_>>()
        .join("\n");
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samaveda::PitchOrnament;

    fn seed() -> [TunedNote; 2] {
        let low = TunedNote {
            start_beats: 0.,
            length_beats: 0.4,
            velocity: 0.6,
            pitch: 62,
            cents: -13.686286,
            ornament: PitchOrnament::None,
        };
        [
            low,
            TunedNote {
                pitch: 67,
                cents: 1.955001,
                ..low
            },
        ]
    }

    #[test]
    fn warp_has_exact_endpoints_and_the_closed_form_curve() {
        for c in [-1., -0.5, -1e-8, 0., 1e-8, 0.25, 1.] {
            assert_eq!(warp_time(0., 3.75, c), 0.);
            assert_eq!(warp_time(1., 3.75, c), 3.75);
        }
        assert_eq!(warp_time(0.25, 3.75, -1e-8), 0.9375);
        assert!((warp_time(0.5, 1., 1.) - 0.7310585786300049).abs() < 1e-14);
        assert!((warp_time(0.5, 1., -1.) - 0.2689414213699951).abs() < 1e-14);
    }

    #[test]
    fn fifth_pulse_only_joins_when_the_maker_adds_the_third_clock() {
        let lanes = |ratio| {
            bar_report(
                4.,
                108.,
                OrbitSettings {
                    ratio,
                    density: 1.,
                    ..Default::default()
                },
            )
            .unwrap()
            .lane_ticks
        };
        let two = lanes(OrbitRatio::ThreeFour);
        let three = lanes(OrbitRatio::Triangle345);
        assert_eq!(two.iter().map(Vec::len).collect::<Vec<_>>(), [3, 4]);
        assert_eq!(three.iter().map(Vec::len).collect::<Vec<_>>(), [3, 4, 5]);
        assert_eq!(two, three[..2]);
    }

    #[test]
    fn every_ratio_keeps_twelve_ms_between_attacks_and_the_loop_seam() {
        for ratio in OrbitRatio::ALL {
            for converge in [-1., 0., 1.] {
                let s = OrbitSettings {
                    ratio,
                    density: 1.,
                    converge,
                    ..Default::default()
                };
                let (notes, _) = generate(&seed(), 8., 2., 999., s).unwrap();
                let mut attacks: Vec<_> = notes
                    .iter()
                    .map(|n| frame_at(n.start_beats, 999.))
                    .collect();
                attacks.dedup(); // The octave belongs to the same attack.
                for bar in [0., 2., 4., 6.] {
                    assert!(attacks.contains(&frame_at(bar, 999.)));
                }
                attacks.push(frame_at(8., 999.));
                assert!(
                    attacks.windows(2).all(|p| p[1] - p[0] >= 576),
                    "{ratio:?} {converge}"
                );
            }
        }
    }

    #[test]
    fn rejects_repeating_periods_under_twelve_ms() {
        let mut clip = NoteClip {
            length_beats: 1.,
            loop_beats: Some(0.002),
            notes: seed()[0].to_line(),
            ..Default::default()
        };
        let original = clip.clone();
        let err = transform_clip(&mut clip, 4., 120., Default::default()).unwrap_err();
        assert!(err.contains("12 ms"), "{err}");
        assert_eq!(clip, original);

        clip.loop_beats = Some(0.024);
        assert!(transform_clip(&mut clip, 4., 120., Default::default()).is_ok());
        clip.loop_beats = Some(0.002);
        clip.length_beats = 0.002;
        assert!(transform_clip(&mut clip, 4., 120., Default::default()).is_ok());
    }

    #[test]
    fn a_loop_longer_than_its_clip_stops_writing_at_the_clip_end() {
        let mut clip = NoteClip {
            length_beats: 0.1,
            loop_beats: Some(4.),
            notes: seed()[0].to_line(),
            ..Default::default()
        };
        let report = transform_clip(&mut clip, 4., 120., Default::default()).unwrap();
        let notes = parse_tuned_notes(&clip.notes).unwrap();
        assert!(!notes.is_empty());
        assert!(
            notes
                .iter()
                .all(|note| note.start_beats + note.length_beats <= clip.length_beats)
        );
        assert!(
            report
                .lane_ticks
                .iter()
                .flatten()
                .all(|&b| b < clip.length_beats)
        );
    }

    #[test]
    fn short_pickup_at_a_partial_bar_end_leaves_room_for_the_loop_downbeat() {
        let end = 4.009;
        let (notes, _) = generate(&seed(), end, 4., 120., Default::default()).unwrap();
        let last = notes.last().unwrap().start_beats;
        assert!(frame_at(end, 120.) - frame_at(last, 120.) >= 576);
    }

    #[test]
    fn shared_attacks_bloom_with_tuned_octaves_and_exact_reported_positions() {
        let settings = OrbitSettings {
            ratio: OrbitRatio::Quartet4567,
            density: 1.,
            collision: 0.,
            ..Default::default()
        };
        let (plain, plain_report) = generate(&seed(), 8., 4., 113., settings).unwrap();
        let bright = OrbitSettings {
            collision: 1.,
            ..settings
        };
        let (notes, report) = generate(&seed(), 8., 4., 113., bright).unwrap();
        assert_eq!(
            report
                .collision_beats
                .iter()
                .map(|&b| frame_at(b, 113.))
                .collect::<Vec<_>>(),
            [0., 2., 4., 6.].map(|b| frame_at(b, 113.))
        );
        assert_eq!(report, plain_report);
        assert_eq!(notes.len(), plain.len() + report.collision_beats.len());
        for n in &plain {
            let at: Vec<_> = notes
                .iter()
                .filter(|v| v.start_beats == n.start_beats)
                .collect();
            assert!(
                seed()
                    .iter()
                    .any(|s| n.pitch == s.pitch && n.cents.to_bits() == s.cents.to_bits())
            );
            if report.collision_beats.contains(&n.start_beats) {
                assert_eq!(at.len(), 2);
                assert!(at[0].velocity > n.velocity && at[1].velocity > 0.);
                assert_eq!(at[1].pitch, n.pitch + 12);
                assert_eq!(at[1].cents.to_bits(), n.cents.to_bits());
            } else {
                assert_eq!(at, [n]);
            }
        }
    }

    #[test]
    fn off_grid_drum_clip_keeps_only_mapped_pads_and_anchors_the_clock() {
        use crate::project::{Device, Pad};
        let kit = Device {
            kind: "drums".into(),
            pads: [("62".into(), Pad::default()), ("74".into(), Pad::default())].into(),
            ..Default::default()
        };
        let mut clip = NoteClip {
            start_beats: 0.123456,
            length_beats: 8.,
            notes: seed()[0].to_line(),
            ..Default::default()
        };
        let report =
            transform_clip_for_instrument(&mut clip, 4., 117., Default::default(), Some(&kit))
                .unwrap();
        let notes = parse_tuned_notes(&clip.notes).unwrap();
        assert_eq!(report.collision_beats, [0., 4.]);
        assert!(notes.iter().all(|n| n.pitch == 62));
        let times: Vec<_> = notes
            .iter()
            .map(|n| {
                let time = (clip.start_beats + n.start_beats) * (60. * SAMPLE_RATE as f64 / 117.);
                if !report.collision_beats.contains(&n.start_beats) {
                    assert!((time - time.round()).abs() < 1e-8);
                }
                time.round() as u64
            })
            .collect();
        assert!(times.windows(2).all(|p| p[1] - p[0] >= 576));
    }

    #[test]
    fn kit_collisions_accent_only_the_original_piece() {
        let kit = crate::project::Device {
            kind: "kit".into(),
            ..Default::default()
        };
        let mut clip = NoteClip {
            length_beats: 4.,
            notes: "0 C2 0.25 0.5".into(),
            ..Default::default()
        };
        let report =
            transform_clip_for_instrument(&mut clip, 4., 120., Default::default(), Some(&kit))
                .unwrap();
        let notes = parse_tuned_notes(&clip.notes).unwrap();
        assert!(report.collision_beats.contains(&0.));
        assert!(notes[0].velocity > 0.5);
        assert!(notes.iter().all(|note| note.pitch == 36));
    }

    #[test]
    fn rejects_unrepresentable_clocks_and_unbounded_edit_sizes() {
        let home = OrbitSettings::default();
        for (len, bar, bpm) in [
            (f64::MAX, 4., 120.),
            (1., f64::MIN_POSITIVE, 120.),
            (1e-20, 4., 120.),
            (1., f64::INFINITY, 120.),
            (1., 4., 1000.),
            (1., 4., f64::NAN),
            (4. * (MAX_WRITTEN_EVENTS + 1) as f64, 4., 120.),
        ] {
            assert!(generate(&seed(), len, bar, bpm, home).is_err());
        }
        let mut clip = NoteClip {
            start_beats: 2_f64.powi(53),
            length_beats: 1.,
            notes: seed()[0].to_line(),
            ..Default::default()
        };
        let original = clip.clone();
        assert!(transform_clip(&mut clip, 4., 120., home).is_err());
        assert_eq!(clip, original);
    }

    #[test]
    fn greedy_spacing_survives_fractional_frame_loop_lengths_on_later_laps() {
        let bpm = 983.352;
        let origin = 0.1234567;
        let cycle = 3.9317;
        let settings = OrbitSettings {
            ratio: OrbitRatio::Friction579,
            density: 1.,
            converge: -0.641,
            ..Default::default()
        };
        let (notes, _) = generate_at(origin, &seed(), cycle, 2., bpm, settings, true).unwrap();
        let mut frames = Vec::new();
        for lap in 0..80 {
            frames.extend(
                notes
                    .iter()
                    .map(|n| frame_at((origin + n.start_beats) + lap as f64 * cycle, bpm)),
            );
        }
        frames.dedup();
        assert!(frames.windows(2).all(|p| p[1] - p[0] >= 576));
    }

    #[test]
    fn golden_clock_restarts_on_each_downbeat_with_euclidean_lane_density() {
        let settings = OrbitSettings {
            ratio: OrbitRatio::GoldenSpiral,
            density: 0.6,
            ..Default::default()
        };
        let generated = generate(&seed(), 12., 4., 120., settings).unwrap();
        assert_eq!(
            generated,
            generate(&seed(), 12., 4., 120., settings).unwrap()
        );
        for (row, pulses) in generated.1.lane_ticks.iter().zip([2, 3, 5]) {
            let first = &row[..pulses];
            assert_eq!(row.len(), pulses * 3);
            for (bar, ticks) in row.chunks(pulses).enumerate() {
                let start = bar as f64 * 4.;
                assert_eq!(ticks[0], start);
                assert!(
                    ticks
                        .iter()
                        .zip(first)
                        .all(|(a, b)| (a - start - b).abs() < 1e-12)
                );
            }
        }
        assert_eq!(generated.1.collision_beats, [0., 4., 8.]);
        let phi_lane = &generated.1.lane_ticks[1];
        assert!((phi_lane[1] - 8. / (3. * GOLDEN_RATIO)).abs() < 1. / 24_000.);
    }
}
