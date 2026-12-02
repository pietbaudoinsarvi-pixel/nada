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
fn drum_bus_rounds_a_summed_peak_without_a_release_or_delay() {
    let mut fx = Effect::new("drum_clip", 120.);
    let p = parameters("drum_clip", &[("clip", 1.)]);
    let kick = [0.61, 0.46];
    let bass = 0.55;
    assert_eq!(fx.latency_frames(), 0);
    assert_eq!(fx.process(kick, &p, 120., None), kick);
    let sum = kick.map(|x| x + bass);
    let rounded = fx.process(sum, &p, 120., None);
    assert!(rounded[0] < 1. && rounded[0] > rounded[1] && rounded[1] > 0.66);
    assert_eq!(fx.process(kick, &p, 120., None), kick);
}

#[test]
fn limiter_controls_linked_peaks_and_recovers() {
    let p = parameters("limiter", &[("ceiling_db", -6.), ("release_ms", 20.)]);
    let mut fx = Effect::new("limiter", 120.);
    let lat = fx.latency_frames();
    assert_eq!(lat, 144);
    let _ = fx.process([-3., 1.5], &p, 120., None);
    let mut peak = [0.; 2];
    for _ in 0..lat {
        peak = fx.process([0.; 2], &p, 120., None);
    }
    assert!((peak[0] as f64 + amp(-6.)).abs() < 1e-6, "got {peak:?}");
    assert!((peak[1] + peak[0] / 2.).abs() < 1e-6);
    assert!(fx.gain_reduction_db().unwrap() < -9.0);
    let mut quiet = [0.; 2];
    for _ in 0..12000 {
        quiet = fx.process([0.1; 2], &p, 120., None);
    }
    assert!((quiet[0] - 0.1).abs() < 1e-5);
    assert!(fx.gain_reduction_db().unwrap().abs() < 1e-3);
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
        let mut instrument = Instrument::new("texture", Some(0), vec![], None, None, None);
        instrument.note_on(62, 0.0, 0.8, 12000, &p, &[60], Some((0, 0)));
        (0..14000)
            .map(|_| instrument.process(&p, &sound, 120., true))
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
    let mut drum = Instrument::new("drums", None, pads, None, None, None);
    let sound = vec![vec![[0.25; 2]; 960]];
    let p = parameters("drums", &[]);
    drum.note_on(36, 0.0, 1., 1, &p, &[60], Some((0, 0)));
    for _ in 0..64 {
        drum.process(&p, &sound, 120., true);
    }
    let center = drum.process(&p, &sound, 120., true);
    let expected_center = 0.25 * std::f32::consts::FRAC_1_SQRT_2;
    assert!((center[0] - expected_center).abs() < 1e-6);
    assert!((center[1] - expected_center).abs() < 1e-6);
    drum.set_pad(36, pad::Slot::pan as usize, -1., crate::dsp::Update::Ramp);
    drum.set_pad(
        36,
        pad::Slot::pitch_semitones as usize,
        12.,
        crate::dsp::Update::Ramp,
    );
    let first = drum.process(&p, &sound, 120., true);
    assert!(first[0] > expected_center && first[1] < expected_center);
    for _ in 0..240 {
        drum.process(&p, &sound, 120., true);
    }
    let hard_left = drum.process(&p, &sound, 120., true);
    assert!((hard_left[0] - 0.25).abs() < 1e-6);
    assert!(hard_left[1].abs() < 1e-6);
    for _ in 0..960 {
        drum.process(&p, &sound, 120., true);
    }
    assert_eq!(drum.process(&p, &sound, 120., true), [0.; 2]);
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

#[test]
fn lookahead_limiter_catches_intersample_peaks_smoothly_and_reports_gr() {
    let p = parameters("limiter", &[("ceiling_db", -3.), ("release_ms", 40.)]);
    let mut fx = Effect::new("limiter", 120.);
    let ceiling = amp(-3.);
    // 12 kHz sine sampled at ±45°: sample values are ±0.7071 (= ceiling),
    // but true intersample peak is 1.0 (+3 dB above ceiling!).
    let mut out = Vec::with_capacity(2048);
    let mut min_gr = 0.0f32;
    for n in 0..2048 {
        let s = (std::f64::consts::TAU * 12_000. * n as f64 / RATE + std::f64::consts::FRAC_PI_4)
            .sin() as f32;
        out.push(fx.process([s, s], &p, 120., None));
        if let Some(gr) = fx.gain_reduction_db() {
            min_gr = min_gr.min(gr);
        }
    }
    // Limiter must pull gain down by ~1.9 dB via 4x Catmull-Rom true-peak detection
    // even though every raw sample is exactly at the -3 dB ceiling!
    assert!(
        min_gr < -1.8,
        "expected true-peak GR < -1.8 dB, got {min_gr}"
    );
    // Steady output samples must be scaled down below raw sample peak (~0.707 * 0.707 = 0.5).
    let steady_peak = out[512..].iter().map(|f| f[0].abs()).fold(0.0f32, f32::max);
    assert!(
        f64::from(steady_peak) < ceiling * 0.85,
        "steady peak {steady_peak} should be reduced below raw sample peak for intersample control"
    );
}

#[test]
fn oversampled_saturation_reduces_aliasing_and_removes_tube_dc() {
    // 1. Tube DC blocker: asymmetric tube mode on a 1 kHz sine should have near-zero DC mean.
    let p_tube = parameters(
        "saturation",
        &[("drive_db", 24.), ("mix", 1.), ("character", 1.)],
    );
    let mut fx_tube = Effect::new("saturation", 120.);
    let mut sum = 0.0f64;
    let total = 24_000;
    for n in 0..total {
        let s = 0.6 * (std::f64::consts::TAU * 1000. * n as f64 / RATE).sin() as f32;
        let y = fx_tube.process([s, s], &p_tube, 120., None);
        if n >= 12_000 {
            sum += f64::from(y[0]);
        }
    }
    let dc_mean = (sum / 12_000.0).abs();
    assert!(dc_mean < 0.01, "tube DC offset too high: {dc_mean}");

    // 2. Aliasing reduction on high-drive wavefolder with a 5.5 kHz sine.
    // Non-oversampled wavefolding folds strong harmonics back into 500..4000 Hz.
    let p_fold = parameters(
        "saturation",
        &[("drive_db", 24.), ("mix", 1.), ("character", 3.)],
    );
    let mut fx_fold = Effect::new("saturation", 120.);
    let drive = amp(24.) as f32;
    let n = 8192;
    let mut os_out = Vec::with_capacity(n);
    let mut raw_out = Vec::with_capacity(n);
    for i in 0..n {
        let s = 0.5 * (std::f64::consts::TAU * 5500. * i as f64 / RATE).sin() as f32;
        os_out.push(fx_fold.process([s, s], &p_fold, 120., None)[0] as f64);
        let v = s * drive;
        raw_out.push((1. - ((v + 1.).rem_euclid(4.) - 2.).abs()) as f64);
    }
    let bin = |sig: &[f64], hz: f64| {
        let (mut re, mut im) = (0., 0.);
        for (i, &x) in sig.iter().enumerate() {
            let (s, c) = (std::f64::consts::TAU * hz * i as f64 / RATE).sin_cos();
            re += c * x;
            im += s * x;
        }
        2. * re.hypot(im) / sig.len() as f64
    };
    // 5500 Hz * 9 = 49500 Hz aliases to 1500 Hz at 48 kHz; * 7 = 38500 -> 9500 Hz.
    let alias_raw = bin(&raw_out[1024..], 1500.).max(bin(&raw_out[1024..], 9500.));
    let alias_os = bin(&os_out[1024..], 1500.).max(bin(&os_out[1024..], 9500.));
    assert!(
        alias_os < alias_raw * 0.25,
        "expected >=12 dB aliasing reduction: raw={alias_raw:.5}, os={alias_os:.5}"
    );
}

#[test]
fn width_mono_below_is_phase_coherent_through_crossover() {
    // At crossover frequency (400 Hz) with width = 1.0, mid and side must be in exact phase
    // (0° phase difference, cosine similarity > 0.999) rather than 90° out of phase!
    let p = parameters("width", &[("width", 1.), ("mono_below_hz", 400.)]);
    let mut fx = Effect::new("width", 120.);
    let mut dot = 0.0f64;
    let mut mid_e = 0.0f64;
    let mut side_e = 0.0f64;
    for n in 0..8000 {
        let s = (std::f64::consts::TAU * 400. * n as f64 / RATE).sin() as f32;
        // Hard-left input: mid_in = 0.5*s, side_in = 0.5*s (perfectly correlated).
        let y = fx.process([s, 0.0], &p, 120., None);
        if n >= 2000 {
            let m = f64::from(y[0] + y[1]) * 0.5;
            let sd = f64::from(y[0] - y[1]) * 0.5;
            dot += m * sd;
            mid_e += m * m;
            side_e += sd * sd;
        }
    }
    let corr = dot / (mid_e * side_e).sqrt();
    assert!(
        corr > 0.999,
        "expected phase-coherent mid/side correlation > 0.999 at crossover, got {corr}"
    );
}

#[test]
fn compressor_sc_hp_prevents_sub_bass_pumping_and_reports_gr() {
    let p = parameters(
        "compressor",
        &[
            ("threshold_db", -24.),
            ("ratio", 10.),
            ("attack_ms", 2.),
            ("release_ms", 50.),
            ("sc_hp_hz", 150.),
        ],
    );
    let mut fx_sub = Effect::new("compressor", 120.);
    let mut fx_mid = Effect::new("compressor", 120.);
    for n in 0..4800 {
        let sub = 0.35 * (std::f64::consts::TAU * 35. * n as f64 / RATE).sin() as f32;
        let mid = 0.35 * (std::f64::consts::TAU * 500. * n as f64 / RATE).sin() as f32;
        fx_sub.process([sub, sub], &p, 120., None);
        fx_mid.process([mid, mid], &p, 120., None);
    }
    let gr_sub = fx_sub.gain_reduction_db().unwrap();
    let gr_mid = fx_mid.gain_reduction_db().unwrap();
    assert!(
        gr_mid < -6.0 && gr_sub > gr_mid + 6.0,
        "expected sc_hp_hz to stop sub-bass pumping: gr_sub={gr_sub}, gr_mid={gr_mid}"
    );
}

#[test]
fn reverb_freeze_shimmer_delay_freeze_and_modulation_experimental_modes() {
    // 1. Reverb freeze sustains tail energy indefinitely.
    let mut rev = Effect::new("reverb", 120.);
    let p_open = parameters("reverb", &[("mix", 1.), ("decay_s", 0.5), ("freeze", 0.)]);
    let p_frozen = parameters("reverb", &[("mix", 1.), ("decay_s", 0.5), ("freeze", 1.)]);
    for n in 0..4000 {
        let x = if n < 200 { [0.5, 0.5] } else { [0.; 2] };
        rev.process(x, &p_open, 120., None);
    }
    let mut e_early = 0.0f64;
    let mut e_late = 0.0f64;
    for n in 0..48_000 {
        let y = rev.process([0.; 2], &p_frozen, 120., None);
        let sq = f64::from(y[0]).powi(2) + f64::from(y[1]).powi(2);
        if (2000..6000).contains(&n) {
            e_early += sq;
        } else if (44_000..48_000).contains(&n) {
            e_late += sq;
        }
    }
    assert!(
        e_early > 0.01 && e_late > e_early * 0.5,
        "frozen reverb decayed: early={e_early}, late={e_late}"
    );

    // 2. Delay freeze loops indefinitely without decaying.
    let mut del = Effect::new("delay", 120.);
    let d_in = parameters(
        "delay",
        &[
            ("sync", 0.),
            ("time_ms", 10.),
            ("feedback", 0.1),
            ("mix", 1.),
            ("freeze", 0.),
        ],
    );
    let d_frz = parameters(
        "delay",
        &[
            ("sync", 0.),
            ("time_ms", 10.),
            ("feedback", 0.1),
            ("mix", 1.),
            ("freeze", 1.),
        ],
    );
    for n in 0..480 {
        let x = if n == 0 { [0.8, 0.8] } else { [0.; 2] };
        del.process(x, &d_in, 120., None);
    }
    let mut peak_late = 0.0f32;
    for n in 0..4800 {
        let y = del.process([0.; 2], &d_frz, 120., None);
        if n >= 4320 {
            peak_late = peak_late.max(y[0].abs());
        }
    }
    assert!(peak_late > 0.7, "frozen delay lost energy: {peak_late}");

    // 3. Modulation freq_shift shifts 400 Hz up by +150 Hz to 550 Hz (single sideband!).
    let mut m_shift = Effect::new("modulation", 120.);
    let p_shift = parameters(
        "modulation",
        &[
            ("mode", 4.),
            ("shift_hz", 150.),
            ("depth", 1.),
            ("mix", 1.),
            ("feedback", 0.),
        ],
    );
    let mut shifted = Vec::with_capacity(8192);
    for n in 0..8192 {
        let s = (std::f64::consts::TAU * 400. * n as f64 / RATE).sin() as f32;
        shifted.push(m_shift.process([s, s], &p_shift, 120., None)[0] as f64);
    }
    let bin = |sig: &[f64], hz: f64| {
        let (mut re, mut im) = (0., 0.);
        for (i, &x) in sig.iter().enumerate() {
            let (s, c) = (std::f64::consts::TAU * hz * i as f64 / RATE).sin_cos();
            re += c * x;
            im += s * x;
        }
        2. * re.hypot(im) / sig.len() as f64
    };
    let upper = bin(&shifted[2048..], 550.);
    let lower = bin(&shifted[2048..], 250.);
    assert!(
        upper > 0.7 && lower < 0.08,
        "freq_shift should isolate upper sideband 550 Hz: upper={upper:.3}, lower={lower:.3}"
    );
}

#[test]
fn synth_lfo_rate_automation_has_no_phase_jump_and_unison_scales_sqrt() {
    // 1. Automating lfo_rate_hz smoothly must not cause a step/click in the output!
    let mut p = parameters(
        "synth",
        &[
            ("wave_a", 3.),
            ("osc_mix", 0.),
            ("cutoff_hz", 20000.),
            ("attack_ms", 0.),
            ("lfo_target", 2.), // tremolo
            ("lfo_depth", 1.),
            ("lfo_rate_hz", 2.),
        ],
    );
    let rate_slot = spec("synth")
        .unwrap()
        .params
        .iter()
        .position(|k| k.name == "lfo_rate_hz")
        .unwrap();
    let mut inst = Instrument::new("synth", None, vec![], None, None, None);
    inst.note_on(69, 0.0, 1.0, 48_000, &p, &[], Some((0, 0)));
    let mut prev = 0.0f32;
    let mut max_jump = 0.0f32;
    for n in 0..8000 {
        // Sweep LFO rate rapidly from 2 Hz to 20 Hz.
        p[rate_slot] = 2.0 + 18.0 * (n as f64 / 8000.0);
        let y = inst.process(&p, &[] as &[Vec<[f32; 2]>], 120., true)[0];
        if n > 200 {
            max_jump = max_jump.max((y - prev).abs());
        }
        prev = y;
    }
    // At 440 Hz sine (max slope ~0.022 per sample), no phase discontinuity should exceed ~0.04.
    assert!(
        max_jump < 0.05,
        "LFO rate automation jumped phase: max_jump={max_jump}"
    );

    // 2. Unison loudness scaling: 4 unison voices normalized by 1/sqrt(4) stays louder than 1/4.
    let run_unison = |voices: f64| {
        let pu = parameters(
            "synth",
            &[
                ("wave_a", 0.),
                ("osc_mix", 0.),
                ("cutoff_hz", 12000.),
                ("attack_ms", 0.),
                ("unison", voices),
                ("spread_cents", 20.),
            ],
        );
        let mut s = Instrument::new("synth", None, vec![], None, None, None);
        s.note_on(60, 0.0, 1.0, 24_000, &pu, &[], Some((0, 0)));
        let mut sq = 0.0f64;
        for n in 0..16_000 {
            let y = s.process(&pu, &[] as &[Vec<[f32; 2]>], 120., true);
            if n >= 4000 {
                sq += f64::from(y[0]).powi(2) + f64::from(y[1]).powi(2);
            }
        }
        (sq / 12_000.0).sqrt()
    };
    let rms1 = run_unison(1.0);
    let rms4 = run_unison(4.0);
    assert!(
        rms4 > rms1 * 0.75,
        "unison=4 should preserve RMS via 1/sqrt(N): rms1={rms1:.4}, rms4={rms4:.4}"
    );
}

#[test]
fn texture_non_looping_grains_do_not_click_at_sample_boundary() {
    // A ramp from -0.8 to +0.8 has a massive 1.6 jump between end and start!
    // Old rem_euclid wrapping clicked mid-grain; bouncing/clamping must keep slope smooth.
    let sound = vec![
        (0..2000)
            .map(|i| {
                let v = -0.8 + 1.6 * (i as f32 / 1999.0);
                [v, v]
            })
            .collect::<Vec<_>>(),
    ];
    let p = parameters(
        "texture",
        &[
            ("position", 0.95),
            ("grain_ms", 120.),
            ("density_hz", 25.),
            ("pitch_semitones", 12.),
            ("attack_ms", 0.),
            ("randomness", 0.2),
        ],
    );
    let mut inst = Instrument::new("texture", Some(0), vec![], None, None, None);
    inst.note_on(60, 0.0, 1.0, 24_000, &p, &[60], Some((0, 0)));
    let mut prev = 0.0f32;
    let mut max_step = 0.0f32;
    for n in 0..12_000 {
        let y = inst.process(&p, &sound, 120., true)[0];
        if n > 0 {
            max_step = max_step.max((y - prev).abs());
        }
        prev = y;
    }
    assert!(
        max_step < 0.05,
        "non-looping grain clicked at boundary: max_step={max_step}"
    );
}

#[test]
fn reverb_shimmer_stays_bounded_at_extreme_decay_and_dynamics_sanitize_nonfinite() {
    // 1. Extreme reverb shimmer (max decay, zero damping, full shimmer) must never blow up.
    let mut rev = Effect::new("reverb", 120.);
    let p_shimmer = parameters(
        "reverb",
        &[
            ("size", 1.0),
            ("decay_s", 14.0),
            ("damping", 0.0),
            ("shimmer", 1.0),
            ("mix", 1.0),
        ],
    );
    let mut max_peak = 0.0f32;
    for n in 0..240_000 {
        let x = if n < 4800 {
            let s = 0.5 * (std::f64::consts::TAU * 440. * n as f64 / RATE).sin() as f32;
            [s, s]
        } else {
            [0.0; 2]
        };
        let y = rev.process(x, &p_shimmer, 120., None);
        assert!(
            y[0].is_finite() && y[1].is_finite(),
            "reverb shimmer produced non-finite at frame {n}: {y:?}"
        );
        max_peak = max_peak.max(y[0].abs()).max(y[1].abs());
    }
    assert!(
        max_peak > 0.1 && max_peak < 8.0,
        "reverb shimmer runaway or silent: max_peak={max_peak}"
    );

    // 2. Non-finite samples must not poison saturation, limiter or compressor.
    let mut sat = Effect::new("saturation", 120.);
    let p_sat = parameters(
        "saturation",
        &[("drive_db", 18.), ("mix", 1.), ("character", 3.)],
    );
    let mut lim = Effect::new("limiter", 120.);
    let p_lim = parameters("limiter", &[("ceiling_db", -1.), ("release_ms", 50.)]);
    let mut comp = Effect::new("compressor", 120.);
    let p_comp = parameters("compressor", &[("threshold_db", -18.), ("ratio", 4.)]);
    for n in 0..512 {
        let x = match n {
            10 => [f32::NAN, f32::INFINITY],
            11 => [f32::NEG_INFINITY, f32::NAN],
            _ => [0.25, -0.25],
        };
        for y in [
            sat.process(x, &p_sat, 120., None),
            lim.process(x, &p_lim, 120., None),
            comp.process(x, &p_comp, 120., Some(x)),
        ] {
            assert!(
                y[0].is_finite() && y[1].is_finite(),
                "non-finite leak at {n}: {y:?}"
            );
        }
    }
}

#[test]
fn guitar_bansuri_kit_and_distilled_archetypes_render_cleanly() {
    use super::chimera::Archetype;

    // All built-in Chimera archetypes unpack with real energy.
    for a in Archetype::ALL {
        let dna = a.dna();
        let energy: f32 = dna.harmonic_env.iter().flatten().map(|x| x * x).sum();
        assert!(
            energy > 1e-3 && dna.brightness.is_finite(),
            "archetype {} empty or invalid: energy={energy}",
            a.key()
        );
    }

    // 2. Guitar renders all 3 styles (Midwest Emo, Shamisen, Warm Bass) cleanly and bounded.
    for style in [0.0, 1.0, 2.0] {
        let mut g = Instrument::new("guitar", None, vec![None; 128], None, None, None);
        let p = parameters("guitar", &[("style", style), ("ring", 0.5)]);
        g.note_on(60, 0.0, 0.85, 24_000, &p, &[], None);
        g.note_on(64, 0.0, 0.75, 24_000, &p, &[], None);
        let mut peak = 0.0f32;
        for _ in 0..8000 {
            let f = g.process(&p, &[] as &[&[[f32; 2]]], 120.0, true);
            assert!(f[0].is_finite() && f[1].is_finite());
            peak = peak.max(f[0].abs()).max(f[1].abs());
        }
        assert!(
            peak > 0.05 && peak < 4.0,
            "guitar style={style} out of bounds: peak={peak}"
        );
    }

    // 3. Bansuri renders legato meend glide cleanly in both bansuri & shakuhachi modes.
    for style in [0.0, 1.0] {
        let mut b = Instrument::new("bansuri", None, vec![None; 128], None, None, None);
        let p = parameters("bansuri", &[("style", style), ("meend_ms", 120.0)]);
        b.note_on(69, 0.0, 0.8, 24_000, &p, &[], None);
        let mut peak = 0.0f32;
        for n in 0..8000 {
            if n == 2400 {
                b.note_on(74, 0.0, 0.85, 24_000, &p, &[], None);
            }
            let f = b.process(&p, &[] as &[&[[f32; 2]]], 120.0, true);
            assert!(f[0].is_finite() && f[1].is_finite());
            peak = peak.max(f[0].abs()).max(f[1].abs());
        }
        assert!(
            peak > 0.05 && peak < 3.0,
            "bansuri style={style} out of bounds: peak={peak}"
        );
    }

    // 4. Kit renders all 3 styles including Taiko (50) and Hyoshigi (56) without clipping.
    for style in [0.0, 1.0, 2.0] {
        let mut k = Instrument::new("kit", None, vec![None; 128], None, None, None);
        let p = parameters("kit", &[("style", style), ("room", 0.35)]);
        for pitch in [36u8, 38, 42, 46, 50, 52, 56] {
            k.note_on(pitch, 0.0, 0.9, 4800, &p, &[], None);
            let mut peak = 0.0f32;
            for _ in 0..4000 {
                let f = k.process(&p, &[] as &[&[[f32; 2]]], 120.0, true);
                assert!(f[0].is_finite() && f[1].is_finite());
                peak = peak.max(f[0].abs()).max(f[1].abs());
            }
            assert!(
                peak > 0.04 && peak < 4.0,
                "kit style={style} pitch={pitch} peak={peak}"
            );
        }
    }
}

#[test]
fn tide_curve_handles_smooth_waves_threshold_snaps_and_per_track_layers() {
    use crate::project::{TidePoint, Track, tide_value};
    let pts = vec![
        TidePoint {
            beat: 0.0,
            value: 0.1,
            snap: false,
        },
        TidePoint {
            beat: 8.0,
            value: 0.9,
            snap: false,
        },
        TidePoint {
            beat: 16.0,
            value: 0.05,
            snap: true,
        },
    ];
    assert!((tide_value(&pts, 0.0) - 0.1).abs() < 1e-6);
    assert!((tide_value(&pts, 4.0) - 0.5).abs() < 1e-6);
    // Threshold snap holds 0.9 right up to beat 16, then jumps to 0.05 on beat 16.
    assert!((tide_value(&pts, 15.99) - 0.9).abs() < 1e-6);
    assert!((tide_value(&pts, 16.0) - 0.05).abs() < 1e-6);

    let mut project = crate::Project {
        tide: pts,
        ..Default::default()
    };
    let grounded = Track {
        chaos: Some(0.1),
        tide_follow: Some(0.0),
        ..Default::default()
    };
    let alien = Track {
        chaos: Some(0.85),
        tide_follow: Some(0.5),
        ..Default::default()
    };
    // Grounded stays pinned at 0.1 even at peak Tide (beat 8 = 0.9).
    assert!((project.track_chaos_at(&grounded, 8.0).unwrap() - 0.1).abs() < 1e-6);
    // Alien blends 50/50 between its 0.85 base and the global Tide.
    assert!((project.track_chaos_at(&alien, 0.0).unwrap() - 0.475).abs() < 1e-6);
    assert!((project.track_chaos_at(&alien, 8.0).unwrap() - 0.875).abs() < 1e-6);

    // Empty tide + unset track fields stays completely inactive for legacy projects.
    project.tide.clear();
    assert!(project.track_chaos_at(&Track::default(), 0.0).is_none());
}
