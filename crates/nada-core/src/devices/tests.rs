use super::*;

fn parameters(name: &str, edits: &[(&str, f64)]) -> Vec<f64> {
    let registry = spec(name).unwrap();
    let mut p = registry
        .params
        .iter()
        .map(|param| param.default)
        .collect::<Vec<_>>();
    for &(key, value) in edits {
        let slot = registry
            .params
            .iter()
            .position(|param| param.name == key)
            .unwrap();
        assert!(registry.params[slot].accepts(value));
        p[slot] = value;
    }
    p
}

#[test]
fn synced_delay_repeats_at_the_exact_frame() {
    let p = parameters(
        "delay",
        &[("time_beats", 0.25), ("feedback", 0.5), ("mix", 1.)],
    );
    let mut fx = Effect::new("delay", 120.);
    for frame in 0..=12000 {
        let input = if frame == 0 { [0.8, -0.4] } else { [0.; 2] };
        let expected = match frame {
            6000 => [0.8, -0.4],
            12000 => [0.4, -0.2],
            _ => [0.; 2],
        };
        assert_eq!(fx.process(input, &p, 120., None), expected);
    }
}
#[test]
fn limiter_controls_linked_peaks_and_recovers() {
    let p = parameters("limiter", &[("ceiling_db", -6.), ("release_ms", 20.)]);
    let mut fx = Effect::new("limiter", 120.);
    let peak = fx.process([-3., 1.5], &p, 120., None);
    assert!((peak[0] as f64 + amp(-6.)).abs() < 1e-6);
    assert_eq!(peak[1], -peak[0] / 2.);
    let mut quiet = [0.; 2];
    for _ in 0..12000 {
        quiet = fx.process([0.1; 2], &p, 120., None);
    }
    assert!((quiet[0] - 0.1).abs() < 1e-5);
}

#[test]
fn reverb_diffuses_to_a_decaying_stereo_tail_without_a_dominant_period() {
    let p = parameters("reverb", &[("mix", 1.), ("decay_s", 2.)]);
    let mut fx = Effect::new("reverb", 120.);
    let response = (0..96000)
        .map(|i| fx.process(if i == 0 { [1.; 2] } else { [0.; 2] }, &p, 120., None))
        .collect::<Vec<_>>();
    let energy = |window: &[[f32; 2]]| -> f64 {
        window.iter().flatten().map(|&x| f64::from(x).powi(2)).sum()
    };
    let early = energy(&response[4000..10000]);
    let late = energy(&response[48000..54000]);
    assert!(
        early > 0.005 && late > 0. && late < early * 0.02,
        "early {early}, late {late}"
    );
    let tail = &response[15000..23000];
    assert!(tail.iter().filter(|v| v[0].abs() > 1e-6).count() > tail.len() * 9 / 10);
    let stereo: f64 = tail.iter().map(|v| f64::from(v[0] - v[1]).powi(2)).sum();
    assert!(stereo > 0.3 * energy(tail));
    // A steady ringing mode retains high autocorrelation at its period.
    let max_r = (24..1800)
        .step_by(4)
        .map(|lag| {
            let (mut cross, mut a, mut b) = (0., 0., 0.);
            for frame in 0..tail.len() - lag {
                let x = tail[frame][0] as f64;
                let y = tail[frame + lag][0] as f64;
                cross += x * y;
                a += x * x;
                b += y * y;
            }
            cross.abs() / (a * b).sqrt()
        })
        .fold(0., f64::max);
    assert!(max_r < 0.35, "normalized tail correlation {max_r}");
}

#[test]
fn granular_notes_are_repeatable_and_follow_key_release() {
    let sound = vec![
        (0..4800)
            .map(|i| [(i as f32 * 0.07).sin(); 2])
            .collect::<Vec<_>>(),
    ];
    let p = parameters("texture", &[("attack_ms", 0.), ("release_ms", 10.)]);
    let run = || {
        let mut instrument = Instrument::new("texture", Some(0), vec![], None);
        instrument.note_on(62, 0.8, 12000, &p, &[60], Some((0, 0)));
        (0..14000)
            .map(|_| instrument.process(&p, &sound))
            .collect::<Vec<_>>()
    };
    let frames = run();
    assert_eq!(frames, run());
    assert!(frames.iter().flatten().any(|v| v.abs() > 0.1));
    assert!(frames[12480..].iter().flatten().all(|&v| v == 0.));
}

#[test]
fn drum_pad_parameters_apply_to_sounding_hits() {
    let mut pads = vec![None; 128];
    pads[36] = Some((0, [crate::dsp::Ramp::new(0.); 5]));
    let mut drum = Instrument::new("drums", None, pads, None);
    let sound = vec![vec![[0.25; 2]; 960]];
    let p = parameters("drums", &[]);
    drum.note_on(36, 1., 1, &p, &[60], Some((0, 0)));
    for _ in 0..64 {
        drum.process(&p, &sound);
    }
    assert_eq!(drum.process(&p, &sound), [0.25; 2]);
    drum.set_pad(36, pad::Slot::pan as usize, -1., crate::dsp::Update::Ramp);
    drum.set_pad(
        36,
        pad::Slot::pitch_semitones as usize,
        12.,
        crate::dsp::Update::Ramp,
    );
    let first = drum.process(&p, &sound);
    assert_eq!(first[0], 0.25);
    assert!(first[1] > 0.24 && first[1] < first[0]);
    for _ in 0..240 {
        drum.process(&p, &sound);
    }
    assert_eq!(drum.process(&p, &sound), [0.25, 0.]);
    for _ in 0..960 {
        drum.process(&p, &sound);
    }
    assert_eq!(drum.process(&p, &sound), [0.; 2]);
}

#[test]
fn slow_tempo_delay_preserves_beat_length() {
    let tempo = 9.;
    let mut fx = Effect::new("delay", tempo);
    let p = parameters(
        "delay",
        &[("time_beats", 2.), ("feedback", 0.), ("mix", 1.)],
    );
    let expected = (RATE * 120. / tempo).round() as usize;
    for frame in 0..=expected {
        let input = if frame == 0 { [1.; 2] } else { [0.; 2] };
        let echo = if frame == expected { [1.; 2] } else { [0.; 2] };
        assert_eq!(fx.process(input, &p, tempo, None), echo, "frame {frame}");
    }
}
