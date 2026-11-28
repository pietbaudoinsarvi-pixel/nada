use nada_gen::{
    AnalysisHints, Audio, Key, SAMPLE_RATE, SoundKind, analyse, cut_loop, stretch_and_shift, trim,
};

fn from_fn(seconds: f64, sample: impl Fn(usize) -> f32) -> Audio {
    Audio::from_stereo(
        (0..(seconds * f64::from(SAMPLE_RATE)).round() as usize)
            .map(|i| [sample(i); 2])
            .collect(),
    )
    .unwrap()
}

fn sine(hz: f64, i: usize) -> f32 {
    (std::f64::consts::TAU * hz * i as f64 / f64::from(SAMPLE_RATE)).sin() as f32
}

fn percussion(bpm: f64, drum: bool) -> Audio {
    let beat = f64::from(SAMPLE_RATE) * 60.0 / bpm;
    from_fn(8.0 * 60.0 / bpm, |i| {
        let index = (i as f64 / beat).floor();
        let since = i - (index * beat).ceil() as usize;
        if drum {
            // A short broadband attack followed by a decaying pitched kick.
            let seconds = since as f32 / SAMPLE_RATE as f32;
            if seconds < 0.12 {
                let noise = ((since as u32).wrapping_mul(2246822519) >> 16) as f32 / 32768.0 - 1.0;
                return 0.36 * sine(67.0, since) * (-55.0 * seconds).exp()
                    + 0.6 * noise * (-480.0 * seconds).exp();
            }
        } else if since < 24 {
            return if since.is_multiple_of(2) { 0.8 } else { -0.8 };
        }
        0.0
    })
}

fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "expected {expected} ± {tolerance}, got {actual}"
    );
}

#[test]
fn finds_click_tempo_and_half_double_alternatives() {
    let track = percussion(120.0, false);
    let result = analyse(&track, AnalysisHints::default());
    assert_eq!(result.kind, SoundKind::RhythmicLoop);
    close(result.tempo[0].bpm, 120.0, 1.0);
    for bpm in [60.0, 240.0] {
        assert!(result.tempo.iter().any(|t| (t.bpm - bpm).abs() < 1.0));
    }
    let hinted = analyse(
        &track,
        AnalysisHints {
            bpm: Some(60.0),
            key: None,
        },
    );
    close(hinted.tempo[0].bpm, 60.0, 1.0);
}

#[test]
fn finds_pitch_and_chord_key() {
    let audio = from_fn(1.0, |i| 0.5 * sine(440.0, i));
    let tone = analyse(&audio, AnalysisHints::default());
    assert_eq!(tone.kind, SoundKind::SustainedTone);
    close(tone.root_note.unwrap().hz, 440.0, 0.6);
    assert_eq!(tone.root_note.unwrap().midi, 69);
    close(f64::from(tone.peak), 0.5, 0.001);
    assert!(tone.loudness_lufs.unwrap().is_finite());

    let chord = from_fn(1.0, |i| {
        0.24 * sine(261.626, i) + 0.20 * sine(329.628, i) + 0.18 * sine(391.995, i)
    });
    let harmonic = analyse(&chord, AnalysisHints::default());
    assert_eq!(harmonic.keys[0].key, "C major".parse::<Key>().unwrap());
    assert!(harmonic.keys.len() > 1);
    assert!(harmonic.root_note.is_none());
}

#[test]
fn trim_reports_silence_and_preserves_the_attack() {
    let audio = from_fn(1.0, |i| {
        if (12_000..24_000).contains(&i) {
            0.5 * sine(220.0, i - 12_000)
        } else {
            0.0003
        }
    });
    let original = analyse(&audio, AnalysisHints::default());
    assert_eq!(original.kind, SoundKind::OneShot);
    close(original.leading_silence_seconds, 0.25, 0.001);
    close(original.trailing_silence_seconds, 0.5, 0.001);
    assert_eq!(original.root_note.unwrap().midi, 57);
    let cut = trim(&audio);
    close(cut.seconds(), 0.256, 0.001);
    assert_eq!(cut.frames()[0], [0.0; 2]);
    assert_eq!(*cut.frames().last().unwrap(), [0.0; 2]);
    assert!(cut.frames().iter().any(|f| f[0] > 0.49));
}

#[test]
fn stretch_and_shift_hit_the_measured_targets() {
    let source = from_fn(2.0, |i| 0.4 * sine(440.0, i));
    let stretched = stretch_and_shift(&source, 96.0 / 104.0, 0.0).unwrap();
    let shifted = stretch_and_shift(&source, 1.0, -2.0).unwrap();
    assert_eq!(stretched.frames().len(), 104_000);
    assert_eq!(shifted.frames().len(), source.frames().len());
    let stretch_hz = analyse(&stretched, AnalysisHints::default())
        .root_note
        .unwrap()
        .hz;
    let shift_hz = analyse(&shifted, AnalysisHints::default())
        .root_note
        .unwrap()
        .hz;
    eprintln!("Stretch pitch {stretch_hz:.3} Hz, shift pitch {shift_hz:.3} Hz");
    close(stretch_hz, 440.0, 0.7);
    close(shift_hz, 391.995, 0.7);
}

fn attack_widths(audio: &Audio, beat: f64) -> Vec<f64> {
    let samples = audio.frames();
    // Measure the span of the broadband attack above 20% of the local
    // peak first difference. Ignore beat 1 and the final boundary.
    (1..7)
        .map(|i| {
            let center = (beat * i as f64) as usize;
            let start = center - 2400;
            let end = center + 2400;
            let diff = |x: usize| (samples[x][0] - samples[x - 1][0]).abs();
            let peak = (start..end).map(diff).fold(0.0_f32, f32::max);
            assert!(peak > 0.02, "attack {i} disappeared");
            let first = (start..end).find(|&x| diff(x) >= 0.2 * peak).unwrap();
            let last = (start..end).rfind(|&x| diff(x) >= 0.2 * peak).unwrap();
            (last - first + 1) as f64 / 48.0
        })
        .collect()
}

#[test]
fn drum_stretch_preserves_tempo_and_measures_transient_smear() {
    let track = percussion(104.0, true);
    let slow = stretch_and_shift(&track, 96.0 / 104.0, 0.0).unwrap();
    let before = analyse(&track, AnalysisHints::default()).tempo[0].bpm;
    let after = analyse(&slow, AnalysisHints::default()).tempo[0].bpm;
    close(before, 104.0, 1.0);
    close(after, 96.0, 1.8);
    let input = attack_widths(&track, 48_000.0 * 60.0 / 104.0);
    let output = attack_widths(&slow, 48_000.0 * 60.0 / 96.0);
    let mean = |data: &[f64]| data.iter().sum::<f64>() / data.len() as f64;
    let added = output
        .iter()
        .zip(&input)
        .map(|(b, a)| b - a)
        .fold(0.0, f64::max);
    eprintln!(
        "Tempo {before:.2} -> {after:.2} BPM, mean attack {:.2} -> {:.2} ms, worst added {:.2} ms",
        mean(&input),
        mean(&output),
        added
    );
    assert!(added < 12.0, "attack smear is {added:.2} ms");
}

#[test]
fn extracts_exact_bars_with_a_continuous_seam() {
    let take = percussion(120.0, true);
    let result = cut_loop(&take, 120.0, 1, 4).unwrap();
    assert_eq!(result.frames().len(), 96_000);
    assert!((result.frames()[0][0] - result.frames()[95_999][0]).abs() < 0.03);
    assert!(cut_loop(&take, 120.0, 3, 4).is_err());
}

#[test]
fn key_hint_settles_a_close_call_but_keeps_clear_evidence() {
    let dyad = from_fn(1.0, |i| 0.25 * sine(261.626, i) + 0.25 * sine(329.628, i));
    let ranked = analyse(&dyad, AnalysisHints::default()).keys;
    let nearby = &ranked[1];
    assert!(ranked[0].score - nearby.score <= 0.12);
    let hinted = analyse(
        &dyad,
        AnalysisHints {
            bpm: None,
            key: Some(nearby.key),
        },
    );
    assert_eq!(hinted.keys[0].key, nearby.key);
    let distant = "F# major".parse().unwrap();
    let distant_hint = analyse(
        &dyad,
        AnalysisHints {
            bpm: None,
            key: Some(distant),
        },
    );
    assert_eq!(distant_hint.keys[0].key, ranked[0].key);
}

#[test]
fn tuned_drone_has_a_stable_amplitude_and_retains_its_harmonics() {
    let drone = from_fn(2.0, |i| {
        0.35 * sine(220.0, i) + 0.17 * sine(440.0, i) + 0.06 * sine(660.0, i)
    });
    let shifted = stretch_and_shift(&drone, 1.0, 5.0).unwrap();
    let pitch = analyse(&shifted, AnalysisHints::default())
        .root_note
        .unwrap()
        .hz;
    close(pitch, 293.665, 0.9);
    assert_eq!(shifted.frames().len(), drone.frames().len());
    let central = &shifted.frames()[12_000..84_000];
    let levels: Vec<_> = central
        .as_chunks::<4_800>()
        .0
        .iter()
        .map(|block| {
            let mean =
                block.iter().map(|f| f64::from(f[0]).powi(2)).sum::<f64>() / block.len() as f64;
            10.0 * mean.log10()
        })
        .collect();
    let spread = levels.iter().copied().fold(f64::NEG_INFINITY, f64::max)
        - levels.iter().copied().fold(f64::INFINITY, f64::min);
    let magnitude = |hz: f64| {
        let (cos_sum, sin_sum) = central
            .iter()
            .enumerate()
            .fold((0.0, 0.0), |(c, s), (i, f)| {
                let phase = std::f64::consts::TAU * hz * i as f64 / f64::from(SAMPLE_RATE);
                (
                    c + f64::from(f[0]) * phase.cos(),
                    s + f64::from(f[0]) * phase.sin(),
                )
            });
        cos_sum.hypot(sin_sum)
    };
    let ratio = magnitude(pitch * 2.0) / magnitude(pitch);
    eprintln!(
        "Tuned drone root {pitch:.3} Hz, RMS spread {spread:.2} dB, second harmonic ratio {ratio:.2}"
    );
    assert!(spread < 1.5);
    close(ratio, 0.17 / 0.35, 0.12);
}

#[test]
fn finds_the_root_in_a_quiet_drone_with_a_loud_attack_and_sympathetic_strings() {
    let audio = from_fn(8.0, |i| {
        let time = i as f64 / f64::from(SAMPLE_RATE);
        let attack = 0.9 * sine(493.883, i) * (-35.0 * time).exp() as f32;
        let fade = (1.0 - time / 8.0).sqrt() as f32;
        attack
            + fade
                * (0.070 * sine(146.832, i)
                    + 0.043 * sine(293.665, i)
                    + 0.037 * sine(220.0, i)
                    + 0.031 * sine(174.614, i))
    });
    let result = analyse(&audio, AnalysisHints::default());
    assert_eq!(result.kind, SoundKind::SustainedTone);
    assert_eq!(result.root_note.unwrap().midi, 50);
}
