use hound::{SampleFormat, WavSpec, WavWriter};
use nada_core::{Engine, Project, SAMPLE_RATE, load};
use std::{
    f32::consts::TAU,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

struct Session(PathBuf);
impl Session {
    fn new(rate: u32, signal: impl IntoIterator<Item = f32>) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "nada-render-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        let mut w = WavWriter::create(
            path.join("tone.wav"),
            WavSpec {
                channels: 1,
                sample_rate: rate,
                bits_per_sample: 32,
                sample_format: SampleFormat::Float,
            },
        )
        .unwrap();
        for s in signal {
            w.write_sample(s).unwrap();
        }
        w.finalize().unwrap();
        Self(path)
    }
    fn render(&self, text: &str, length: usize, stem: Option<&str>) -> Vec<[f32; 2]> {
        let p = Project::parse(text).unwrap();
        let mut engine = Engine::prepare(&p, &self.0, stem).unwrap();
        let mut frames = vec![[0.; 2]; length];
        for block in frames.chunks_mut(173) {
            engine.render(block);
        }
        frames
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const AUDIO: &str = r#"
tempo_bpm = 120
order = ["one"]
[sounds.tone]
file = "tone.wav"
[[tracks.one.clips]]
kind = "audio"
sound = "tone"
start_beats = 0
length_beats = 1
"#;

fn peak(frames: &[[f32; 2]]) -> f32 {
    frames.iter().flatten().map(|v| v.abs()).fold(0., f32::max)
}
fn rms(frames: &[[f32; 2]]) -> f32 {
    (frames.iter().map(|v| v[0] * v[0]).sum::<f32>() / frames.len() as f32).sqrt()
}

#[test]
fn darkening_preserves_anchors_and_depth_keeps_the_clip_start() {
    let source = |pitch: f32| {
        Session::new(
            SAMPLE_RATE,
            (0..8000).map(move |i| {
                (0.8 + 0.2 * (TAU * pitch * i as f32 / SAMPLE_RATE as f32).sin()) * 0.5
            }),
        )
    };
    let session = source(330.0);
    let text = AUDIO.replace("start_beats = 0", "start_beats = 0.125");
    let with_depth = |depth: f32| {
        text.replace(
            "[[tracks.one.clips]]",
            &format!("[tracks.one]\ndepth = {depth}\n[[tracks.one.clips]]"),
        )
    };
    let render = |text: &str| session.render(text, 6000, None);
    let surface = render(&text);
    let night = render(&format!("light = 0\n{text}"));
    let anchor = with_depth(0.45);
    assert_eq!(render(&anchor), render(&format!("light = 0\n{anchor}")));
    let deep = render(&with_depth(1.0));
    let first = |wave: &[[f32; 2]]| wave.iter().position(|f| f[0] != 0.0);
    // The existing clip edge starts at zero on its first frame.
    assert_eq!(first(&surface), Some(3001));
    assert_eq!(first(&surface), first(&deep));
    assert!(rms(&night) < rms(&deep));
    let body = rms(&deep[3500..]) / rms(&surface[3500..]);
    assert!((0.28..0.34).contains(&body), "{body}");

    let high = Session::new(
        SAMPLE_RATE,
        (0..8000).map(|i| 0.5 * (TAU * 7500.0 * i as f32 / SAMPLE_RATE as f32).sin()),
    );
    let edge = rms(&high.render(&with_depth(1.0), 6000, None)[3500..])
        / rms(&high.render(&text, 6000, None)[3500..]);
    assert!(edge > 0.05 && edge < body * 0.6, "{edge}");
}

#[test]
fn fractional_beat_places_first_frame_at_nearest_sample() {
    let dir = Session::new(SAMPLE_RATE, [0.7, -0.4, 0.15]);
    let frames = dir.render(
        &AUDIO.replace("start_beats = 0", "start_beats = 0.12345"),
        4000,
        None,
    );
    let start = (24000.0f64 * 0.12345).round() as usize;
    assert!(frames[..start].iter().all(|x| *x == [0.; 2]));
    assert_eq!(&frames[start..start + 3], &[[0.; 2], [-0.4; 2], [0.; 2]]);
    assert!(frames[start + 3..].iter().all(|x| *x == [0.; 2]));
}

#[test]
fn sampler_transposes_resampled_audio_and_shapes_attack_and_release() {
    let dir = Session::new(
        24_000,
        (0..24_000).map(|n| 0.8 * (TAU * 220. * n as f32 / 24_000.).sin()),
    );
    let text = r#"
tempo_bpm = 120
order=["one"]
[sounds.tone]
file="tone.wav"
root_note=57
[tracks.one.instrument]
kind="sampler"
sound="tone"
[tracks.one.instrument.params]
attack_ms=50
release_ms=60
[[tracks.one.clips]]
kind="notes"
start_beats=0
length_beats=1
notes="0 A4 0.5 1"
"#;
    let frames = dir.render(text, 18_000, None);
    let held = &frames[3000..11_000];
    let crossings = held
        .windows(2)
        .filter(|w| w[0][0] < 0. && w[1][0] >= 0.)
        .count();
    let hz = crossings as f64 * f64::from(SAMPLE_RATE) / held.len() as f64;
    assert!((hz - 440.).abs() < 7., "measured {hz} Hz");
    assert!(rms(&frames[..480]) < rms(held) * 0.18);
    assert!(rms(&frames[13_440..13_920]) > 0.15);
    assert!(rms(&frames[14_400..14_880]) < 0.07);
    assert_eq!(peak(&frames[14_881..]), 0.);
}

#[test]
fn delay_echo_is_at_the_synced_beat_and_master_limiter_holds_ceiling() {
    let dir = Session::new(SAMPLE_RATE, [0., 1., 0.]);
    let text = format!(
        "{AUDIO}\n{}",
        r#"
[[tracks.one.fx]]
name = "echo"
kind="delay"
[tracks.one.fx.params]
sync=1
time_beats=0.375
feedback=0
mix=0.5
[[master.fx]]
name = "limiter"
kind="limiter"
[master.fx.params]
ceiling_db=-9
"#
    );
    let frames = dir.render(&text, 10_000, None);
    let ceiling = 10f32.powf(-9. / 20.);
    assert!((frames[1][0] - ceiling).abs() < 1e-6);
    assert_eq!(peak(&frames[2..9001]), 0.);
    assert!((frames[9001][0] - ceiling).abs() < 1e-6);
    assert!(peak(&frames) <= ceiling + 1e-6);
}

#[test]
fn automation_moves_pan_linearly_and_begins_a_mute_fade_on_the_exact_frame() {
    let dir = Session::new(SAMPLE_RATE, vec![0.5; 24_000]);
    let text = format!("{AUDIO}\n[tracks.one.automation]\npan=[[0,-1],[0.5,1]]\nmute=[[0.75,1]]");
    let frames = dir.render(&text, 24_000, None);
    assert_eq!(frames[64][0], 0.5);
    assert!((frames[64][1] - 0.5 * 64. / 6000.).abs() < 1e-7);
    assert_eq!(frames[6000], [0.5, 0.5]);
    assert_eq!(frames[12000], [0., 0.5]);
    assert_eq!(frames[17999], [0., 0.5]);
    assert_eq!(frames[18000], [0., 0.5 * 239. / 240.]);
    assert_eq!(frames[18239], [0.; 2]);
}

#[test]
fn post_fader_sends_follow_solo_and_mute_and_reach_the_master() {
    let dir = Session::new(SAMPLE_RATE, [0., 0.8, 0.]);
    let base = r#"
order=["one","two"]
[sounds.tone]
file="tone.wav"
[tracks.one]
gain_db=-6.020599913
solo=true
sends={room=0}
[[tracks.one.clips]]
kind="audio"
sound="tone"
start_beats=0
length_beats=1
[tracks.two]
pan=-1
[[tracks.two.clips]]
kind="audio"
sound="tone"
start_beats=0
length_beats=1
[returns.room]
pan=1
[master]
gain_db=-6.020599913
"#;
    let sample = |text: &str, stem| dir.render(text, 2, stem)[1];
    let near = |got: [f32; 2], want: [f32; 2]| {
        assert!(
            got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6),
            "{got:?} != {want:?}"
        )
    };
    near(sample(base, None), [0.2, 0.4]);
    near(
        sample(&base.replace("pan=1", "pan=1\nsolo=true"), None),
        [0., 0.2],
    );
    near(
        sample(&base.replace("pan=1", "pan=1\nmute=true"), None),
        [0.2, 0.2],
    );
    near(
        sample(&base.replace("solo=true", "solo=true\nmute=true"), None),
        [0., 0.],
    );
    near(sample(base, Some("two")), [0.4, 0.]);
}

#[test]
fn reverb_tail_diffuses_in_stereo_and_loses_energy_without_periodic_ringing() {
    let dir = Session::new(SAMPLE_RATE, [0., 1., 0.]);
    let text = format!(
        "{AUDIO}\n[[tracks.one.fx]]\nname='room'\nkind='reverb'\n[tracks.one.fx.params]\nmix=1\ndecay_s=1.5"
    );
    let frames = dir.render(&text, 96_000, None);
    let early = rms(&frames[12_000..24_000]);
    let late = rms(&frames[60_000..72_000]);
    assert!(
        early > 0.00001 && late > 0. && late < early * 0.1,
        "early {early}, late {late}"
    );
    let tail = &frames[18_000..22_096];
    let energy = tail.iter().map(|x| x[0] * x[0]).sum::<f32>();
    // A sustained narrow tone repeats strongly after one or several periods.
    let strongest = (32..1024)
        .map(|lag| {
            tail[lag..]
                .iter()
                .zip(tail)
                .map(|(a, b)| a[0] * b[0])
                .sum::<f32>()
                .abs()
                / energy
        })
        .fold(0., f32::max);
    assert!(strongest < 0.4, "periodic correlation {strongest}");
    assert!(tail.iter().any(|x| (x[0] - x[1]).abs() > 0.00001));
}

#[test]
fn file_check_reports_missing_assets_alongside_model_errors() {
    let dir = Session::new(SAMPLE_RATE, [0.]);
    let text = AUDIO
        .replace("tone.wav", "absent.wav")
        .replace("sound = \"tone\"", "sound = \"typo\"");
    fs::write(dir.0.join("project.toml"), text).unwrap();
    let errors = load(&dir.0).unwrap_err();
    assert!(errors.contains("tracks.one.clips[0].sound"), "{errors}");
    assert!(errors.contains("sounds.tone.file"), "{errors}");
}

#[test]
fn example_renders_with_headroom_and_all_five_stems_contribute() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/first");
    let project = load(&dir).unwrap();
    let assets = nada_core::Assets::load(&project, &dir).unwrap();
    for stem in std::iter::once(None).chain(project.order.iter().map(|s| Some(s.as_str()))) {
        let mut engine = Engine::with_assets(&project, &assets, stem).unwrap();
        let mut block = [[0.; 2]; 1024];
        let mut max: f32 = 0.;
        while engine.position() < engine.duration() {
            let n = (engine.duration() - engine.position()).min(block.len() as u64) as usize;
            engine.render(&mut block[..n]);
            assert!(block[..n].iter().flatten().all(|v| v.is_finite()));
            max = max.max(peak(&block[..n]));
        }
        assert!((0.005..1.).contains(&max), "stem {stem:?}: peak {max}");
    }
}

#[test]
fn resampling_removes_filter_latency_and_preserves_the_source_length() {
    for rate in [8_000, 22_050, 24_000, 32_000, 44_100, 96_000, 192_000] {
        let length = rate as usize / 10;
        let impulse = rate as usize / 20;
        let dir = Session::new(
            rate,
            (0..length).map(|n| {
                if (rate as usize / 500..rate as usize / 400).contains(&n) {
                    -0.5
                } else if n == impulse {
                    1.0
                } else {
                    0.125
                }
            }),
        );
        let frames = dir.render(AUDIO, 6_000, None);
        let loudest = frames
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a[0].total_cmp(&b[0]))
            .unwrap()
            .0;
        let expected = (impulse as f64 * 48_000.0 / f64::from(rate)).round() as usize;
        assert_eq!(frames[0], [0.; 2]);
        assert!(
            frames[94..120].iter().any(|f| f[0] < -0.07),
            "lost attack at {rate} Hz"
        );
        assert!(
            loudest.abs_diff(expected) <= 1,
            "at {rate} Hz: impulse at {loudest}, expected {expected}"
        );
        assert!(frames[4710][0] > 0.08);
        assert!(frames[4790][0] > 0. && frames[4790][0] < 0.08);
        assert_eq!(frames[4799], [0.; 2]);
        assert_eq!(peak(&frames[4800..]), 0.);
    }
}

#[test]
fn inserting_an_effect_keeps_automation_on_the_named_echo() {
    let dir = Session::new(SAMPLE_RATE, [0., 1., 0.]);
    let chain = format!(
        "{AUDIO}\n[[tracks.one.fx]]\nname='echo'\nkind='delay'\nparams={{mix=0}}\n[tracks.one.automation]\n\"fx.echo.mix\"=[[0,1]]"
    );
    let inserted = chain.replace(
        "[[tracks.one.fx]]",
        "[[tracks.one.fx]]\nname='warm'\nkind='saturation'\nparams={mix=0}\n[[tracks.one.fx]]",
    );
    let before = dir.render(&chain, 12002, None);
    assert_eq!(before[0], [0.; 2]);
    assert_eq!(before[12001], [1.; 2]);
    assert_eq!(before, dir.render(&inserted, 12002, None));
    assert!(Project::parse(&inserted.replace("name='warm'", "name='echo'")).is_err());
}

#[test]
fn audio_clip_offset_loop_reverse_gain_and_fades_land_on_samples() {
    let dir = Session::new(SAMPLE_RATE, [1., 2., 3., 4., 5., 6.]);
    let render = |fields| {
        dir.render(&format!("{AUDIO}{fields}"), 8, None)
            .into_iter()
            .map(|f| f[0])
            .collect::<Vec<_>>()
    };
    assert_eq!(
        render("offset_s=0.00004166667\nloop_on=true"),
        [0., 4., 5., 0., 0., 4., 5., 0.]
    );
    assert_eq!(
        render("offset_s=0.00004166667\nreverse=true"),
        [0., 5., 4., 0., 0., 0., 0., 0.]
    );
    assert_eq!(
        render("gain_db=-6.020599913\nfade_in_ms=0.04166667\nfade_out_ms=0.04166667"),
        [0., 0.5, 1.5, 2., 1.25, 0., 0., 0.]
    );
}

fn fitted_loop() -> (Session, String) {
    let dir = Session::new(
        SAMPLE_RATE,
        (0..115_200).map(|n| {
            let tone = 0.16 * (TAU * 440. * n as f32 / SAMPLE_RATE as f32).sin();
            let from_beat = n % 28_800;
            let click = if from_beat < 120 {
                0.75 * (1. - from_beat as f32 / 120.) * (-1.0f32).powi(n % 2)
            } else {
                0.
            };
            tone + click
        }),
    );
    let text = AUDIO
        .replace("file =", "source_tempo_bpm=100\nfile =")
        .replace("length_beats = 1", "length_beats = 10");
    (dir, text)
}

fn assert_pitch(frames: &[[f32; 2]], hz: f64) {
    let samples = &frames[4_000..20_000];
    let crossings = samples
        .windows(2)
        .filter(|w| w[0][0] < 0. && w[1][0] >= 0.)
        .count();
    let actual = crossings as f64 * f64::from(SAMPLE_RATE) / samples.len() as f64;
    assert!(
        (actual - hz).abs() <= 4.0,
        "expected {hz} Hz, measured {actual} Hz"
    );
}

#[test]
fn tempo_fit_puts_the_clicks_on_the_project_grid_and_keeps_pitch() {
    let (dir, text) = fitted_loop();
    assert!(Project::parse(&format!("{AUDIO}tempo_fit=true")).is_err());
    let frames = dir.render(&(text + "tempo_fit=true"), 120_000, None);
    for beat in 0usize..4 {
        let grid = beat * 24_000;
        let attack = (grid.saturating_sub(2_400).max(1)..grid + 2_400)
            .max_by(|&a, &b| {
                let diff = |i: usize| (frames[i][0] - frames[i - 1][0]).abs();
                diff(a).total_cmp(&diff(b))
            })
            .unwrap();
        assert!(
            (frames[attack][0] - frames[attack - 1][0]).abs() > 0.1,
            "lost click {beat}"
        );
        assert!(
            attack.abs_diff(grid) < 480,
            "click {beat} at {attack}, grid at {grid}"
        );
    }
    assert_eq!(peak(&frames[96_000..]), 0.);
    assert_pitch(&frames, 440.);
}

#[test]
fn transposing_keeps_length_with_or_without_tempo_fit() {
    let (dir, text) = fitted_loop();
    for (fit, length, semitones, hz) in [
        (false, 115_200, 12, 880.),
        (true, 96_000, 12, 880.),
        (true, 96_000, -48, 27.5),
    ] {
        let text = format!("{text}tempo_fit={fit}\ntranspose_semitones={semitones}");
        let frames = dir.render(&text, 120_000, None);
        assert_eq!(peak(&frames[length..]), 0.);
        assert!(rms(&frames[length - 2000..length]) > 0.03);
        assert_pitch(&frames, hz);
    }
}

#[test]
fn waveform_extrema_match_raw_frames_at_sample_and_overview_zoom() {
    let samples = (0..2051)
        .map(|n| ((17 * n % 61) as f32 - 30.) / 31.)
        .collect::<Vec<_>>();
    let dir = Session::new(SAMPLE_RATE, samples.clone());
    let session = nada_core::Session::from_text(&dir.0, AUDIO).unwrap();
    let wave = session.assets().waveform("tone").unwrap();
    assert_eq!(wave.frames(), samples.len());
    for start in [0, 1, 51, 64, 1024, 2048] {
        for size in [1, 2, 63, 64, 128, 267, 9999] {
            let range = start..(start + size).min(samples.len());
            let (min, max) = samples[range.clone()]
                .iter()
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), &v| {
                    (a.min(v), b.max(v))
                });
            let peak = wave.peaks(range).unwrap();
            assert_eq!((peak.min, peak.max), ([min; 2], [max; 2]));
        }
    }
    assert!(wave.peaks(123..123).is_none());
}

#[test]
fn model_drag_previews_leave_disk_alone_and_commit_as_one_revision() {
    let dir = Session::new(SAMPLE_RATE, [0., 0.8, 0.]);
    fs::write(dir.0.join("project.toml"), AUDIO).unwrap();
    let session = nada_core::Session::open(&dir.0).unwrap();
    let mut p = session.project.clone();
    for db in [-1., -3., -6.] {
        p.tracks.get_mut("one").unwrap().gain_db = db;
        let mut frame = [[0.; 2]; 2];
        session.preview(&p).unwrap().render(&mut frame);
        assert!((frame[1][0] - 0.8 * 10f32.powf(db as f32 / 20.)).abs() < 1e-6);
    }
    assert!(!dir.0.join(".nada").exists());
    assert_eq!(
        fs::read_to_string(dir.0.join("project.toml")).unwrap(),
        AUDIO
    );
    nada_core::commit_model(&dir.0, &p).unwrap();
    let canonical = p.to_text().unwrap();
    assert_eq!(
        Project::parse(&canonical).unwrap().to_text().unwrap(),
        canonical
    );
    nada_core::undo(&dir.0).unwrap();
    assert_eq!(
        fs::read_to_string(dir.0.join("project.toml")).unwrap(),
        AUDIO
    );
    assert!(nada_core::undo(&dir.0).is_err());
}

#[test]
fn sidechain_ducks_before_the_detector_track_is_mixed_in_any_track_order() {
    let dir = Session::new(SAMPLE_RATE, [1.; 4000]);
    let source = AUDIO
        .replace("order = [\"one\"]", "order=['one','kick']")
        .replace(
            "[[tracks.one.clips]]",
            "[tracks.one]\ngain_db=-18\n[[tracks.one.clips]]",
        );
    let text = format!(
        "{source}\n[[tracks.one.fx]]\nname='duck'\nkind='compressor'\nsidechain='kick'\nparams={{threshold_db=-18,ratio=12,attack_ms=0.1,sc_hp_hz=0}}\n[tracks.kick]\nmute=true\n[[tracks.kick.clips]]\nkind='audio'\nsound='tone'\nstart_beats=0.05\nlength_beats=0.1"
    );
    let a = dir.render(&text, 4000, Some("one"));
    assert!(a[1199][0] > 0.12 && a[1600][0] < 0.024);
    assert_eq!(
        a,
        dir.render(
            &text.replace("['one','kick']", "['kick','one']"),
            4000,
            None
        )
    );
    assert!(
        Project::parse(&text.replace("sidechain='kick'", "sidechain='missing'"))
            .unwrap_err()
            .contains("no track named")
    );
}

#[test]
fn alive_breathes_each_loop_repeat_after_the_first_and_zero_repeats_exactly() {
    let dir = Session::new(SAMPLE_RATE, [0.5; 12000]);
    let render = |alive: f64, stem| {
        let text = format!(
            "tempo_bpm=120\nalive={alive}\norder=['keys','loop']\n[sounds.tone]\nfile='tone.wav'\n[tracks.keys.instrument]\nkind='sampler'\nsound='tone'\nparams={{attack_ms=0,release_ms=0}}\n[[tracks.keys.clips]]\nkind='notes'\nstart_beats=0\nlength_beats=6\nloop_beats=1\nnotes='0.25 C4 0.25 0.8'\n[[tracks.loop.clips]]\nkind='audio'\nsound='tone'\nstart_beats=0\nlength_beats=3\nloop_on=true"
        );
        dir.render(&text, 6 * 24000, Some(stem))
    };
    // One note per 24000-frame repeat: where it starts and how loud it plays.
    let notes = |frames: &[[f32; 2]]| {
        frames
            .chunks(24000)
            .map(|rep| {
                let onset = rep.iter().position(|f| f[0].abs() > 1e-4).unwrap();
                (onset, peak(rep))
            })
            .collect::<Vec<_>>()
    };
    let still = notes(&render(0.0, "keys"));
    assert!(still.windows(2).all(|w| w[0] == w[1]), "{still:?}");
    let alive = notes(&render(0.7, "keys"));
    assert_eq!(alive[0], still[0], "the first pass stays exact");
    for (rep, &(onset, level)) in alive.iter().enumerate().skip(1) {
        let shift = onset.abs_diff(still[0].0);
        assert!(shift <= 336, "repeat {rep} moved {shift} frames");
        assert!(
            (level / still[0].1 - 1.).abs() <= 0.064,
            "repeat {rep} level {level}"
        );
    }
    let moved = alive[1..].iter().filter(|&&n| n != still[0]).count();
    assert!(moved >= 4, "only {moved} of 5 repeats breathe: {alive:?}");

    // Each 12000-frame audio repeat after the first sways in pan and gain.
    let sway = |frames: &[[f32; 2]]| {
        frames[..6 * 12000]
            .chunks(12000)
            .map(|lap| lap[6000])
            .collect::<Vec<_>>()
    };
    let still = sway(&render(0.0, "loop"));
    assert!(still.iter().all(|&f| f == still[0]));
    let alive = sway(&render(0.7, "loop"));
    assert_eq!(alive[0], still[0]);
    for f in &alive[1..] {
        assert_ne!(*f, still[0]);
        assert!(f[0] != f[1], "pan sways");
        assert!(f.iter().all(|x| (0.35..0.6).contains(x)), "{f:?}");
    }

    // Explicit alive = 0.0 must be 100% bit-identical to omitting alive, and extreme alive = 1.0
    // with beat-0 short loops and 0/1 velocities must stay finite, non-clipping, and silent at vel 0.
    let omitted_text = "tempo_bpm=120\norder=['keys','loop']\n[sounds.tone]\nfile='tone.wav'\n[tracks.keys.instrument]\nkind='sampler'\nsound='tone'\nparams={attack_ms=0,release_ms=0}\n[[tracks.keys.clips]]\nkind='notes'\nstart_beats=0\nlength_beats=4\nloop_beats=1\nnotes='0.25 C4 0.25 0.8'\n[[tracks.loop.clips]]\nkind='audio'\nsound='tone'\nstart_beats=0\nlength_beats=2\nloop_on=true";
    let zero_text = format!("alive=0.0\n{omitted_text}");
    assert_eq!(
        dir.render(omitted_text, 4 * 24000, None),
        dir.render(&zero_text, 4 * 24000, None),
        "alive = 0.0 must be bit-identical to omitted alive"
    );
    let silent_zero_vel = "tempo_bpm=120\nalive=1.0\norder=['k']\n[sounds.tone]\nfile='tone.wav'\n[tracks.k.instrument]\nkind='sampler'\nsound='tone'\nparams={attack_ms=0,release_ms=0}\n[[tracks.k.clips]]\nkind='notes'\nstart_beats=0\nlength_beats=0.3\nloop_beats=0.05\nnotes='0 C4 0.02 0'";
    let silent = dir.render(silent_zero_vel, 8000, None);
    assert!(
        silent.iter().flatten().all(|&x| x == 0.0),
        "zero-velocity note must stay silent under alive = 1.0"
    );
    let max_vel = silent_zero_vel.replace("0.02 0'", "0.02 1'");
    let hot = dir.render(&max_vel, 8000, None);
    assert!(
        hot.iter()
            .flatten()
            .all(|x| x.is_finite() && x.abs() <= 1.0)
    );
}

#[test]
fn kala_short_midi_clip_note_rings_out_past_its_gate_in_engine() {
    let dir = Session::new(SAMPLE_RATE, [0.0; 128]);
    // 0.2 beats at 120 BPM = 0.1 s MIDI gate, with 1400 ms decay_ms and autonomous off.
    let text = "tempo_bpm=120\norder=['pool']\n[tracks.pool.instrument]\nkind='kala'\nparams={law='cycle',matter='bronze',decay_ms=1400,alive=0,autonomous=false}\n[[tracks.pool.clips]]\nkind='notes'\nstart_beats=0\nlength_beats=4\nnotes='0 C3 0.2 0.9'";
    let out = dir.render(text, 48_000, None);
    assert!(out.iter().flatten().all(|x| x.is_finite() && x.abs() < 1.0));
    let tail_peak = peak(&out[24_000..36_000]);
    assert!(
        tail_peak > 0.02,
        "0.1 s MIDI note on Kala must ring naturally past 0.5 s (peak={tail_peak:.5})"
    );
}

#[test]
fn note_pattern_repeats_with_rests_and_clips_the_last_gate() {
    let dir = Session::new(SAMPLE_RATE, [1.; 4800]);
    let text = "order=['one']\n[sounds.tone]\nfile='tone.wav'\n[tracks.one.instrument]\nkind='sampler'\nsound='tone'\nparams={attack_ms=0,release_ms=0}\n[[tracks.one.clips]]\nkind='notes'\nstart_beats=0\nlength_beats=0.12\nloop_beats=0.05\nnotes='0 C4 0.035 1'";
    let a = dir.render(text, 3100, None);
    for n in [0, 1200, 2400] {
        assert_eq!(a[n], [0.; 2]);
        assert!(a[n + 64][0] > 0.1);
    }
    for n in [904, 1199, 2104, 2399, 2944, 3000] {
        assert_eq!(a[n], [0.; 2]);
    }
}

#[test]
fn pad_decay_and_choke_cut_the_open_hat_without_touching_other_groups() {
    let dir = Session::new(SAMPLE_RATE, [1.; 4800]);
    let text = "order=['kit']\n[sounds.hit]\nfile='tone.wav'\n[tracks.kit.instrument]\nkind='drums'\n[tracks.kit.instrument.pads.42]\nsound='hit'\npan=-1\nchoke_group=1\n[tracks.kit.instrument.pads.46]\nsound='hit'\npan=1\nchoke_group=1\ndecay_ms=20\n[[tracks.kit.clips]]\nkind='notes'\nstart_beats=0\nlength_beats=1\nnotes='''0 42 0.01 1\n0.04 46 0.01 1'''";
    let a = dir.render(text, 3000, None);
    assert_eq!(a[959], [1., 0.]);
    assert_eq!(a[960], [1., 0.]);
    assert_eq!(a[1200][0], 0.);
    assert!(a[1024][1] > 0.6);
    assert!((a[1920][1] - 0.001).abs() < 1e-6);
    let other = text.replacen("choke_group=1", "choke_group=2", 1);
    assert_eq!(dir.render(&other, 1201, None)[1200], [1., a[1200][1]]);
}

#[test]
fn ping_pong_changes_sides_and_width_zero_sums_to_mono() {
    let dir = Session::new(SAMPLE_RATE, [0., 1., 0.]);
    let text = format!(
        "{AUDIO}\n[[tracks.one.fx]]\nname='echo'\nkind='delay'\nparams={{sync=false,time_ms=10,ping_pong=true,feedback=0.5,mix=1}}"
    );
    let a = dir.render(&text, 1600, None);
    assert_eq!((a[481], a[961], a[1441]), ([1., 0.], [0., 0.5], [0.25, 0.]));
    let mono = dir.render(
        &(text + "\n[[master.fx]]\nname='image'\nkind='width'\nparams={width=0}"),
        1600,
        None,
    );
    for (x, m) in a.iter().zip(mono) {
        assert_eq!(m, [(x[0] + x[1]) * 0.5; 2]);
    }
}

#[test]
fn pre_delay_moves_the_first_wet_frame_by_the_requested_time() {
    let dir = Session::new(SAMPLE_RATE, [0., 1., 0.]);
    let start = |ms| {
        let a=dir.render(&format!("{AUDIO}\n[[master.fx]]\nname='space'\nkind='reverb'\nparams={{mix=1,pre_delay_ms={ms}}}"),8000,None);
        a.iter().position(|f| f[0].abs() > 1e-5).unwrap()
    };
    // Modulated delay lines shift by a fraction of a frame over 50 ms.
    assert!((start(50) - start(0)).abs_diff(2400) <= 2);
}

#[test]
fn commit_rejects_offset_past_the_sound_without_creating_a_revision() {
    let dir = Session::new(SAMPLE_RATE, [0.5; 48]);
    fs::write(dir.0.join("project.toml"), AUDIO).unwrap();
    let bad = format!("{AUDIO}offset_s=0.001");
    let errors = nada_core::commit(&dir.0, &bad).unwrap_err();
    assert!(errors.contains("tracks.one.clips[0].offset_s"), "{errors}");
    assert_eq!(
        fs::read_to_string(dir.0.join("project.toml")).unwrap(),
        AUDIO
    );
}

#[test]
fn a_small_bright_room_with_a_long_decay_does_not_settle_into_a_repeating_echo() {
    let dir = Session::new(SAMPLE_RATE, [0., 1., 0.]);
    let text = format!(
        "{AUDIO}\n[[master.fx]]\nname='small_room'\nkind='reverb'\nparams={{mix=1,size=0.15,decay_s=7,damping=0.12}}"
    );
    let frames = dir.render(&text, 56200, None);
    for start in [15360, 48000] {
        let tail = &frames[start..start + 8192];
        let energy = tail.iter().map(|x| f64::from(x[0]).powi(2)).sum::<f64>();
        assert!(energy > 1e-6);
        let correlation = (24..1800)
            .map(|lag| {
                tail[lag..]
                    .iter()
                    .zip(tail)
                    .map(|(a, b)| f64::from(a[0]) * f64::from(b[0]))
                    .sum::<f64>()
                    .abs()
                    / energy
            })
            .fold(0., f64::max);
        assert!(
            correlation < 0.25,
            "peak periodic correlation {correlation} at frame {start}"
        );
    }
}

#[test]
fn choice_and_switch_lanes_step_on_the_addressed_frame() {
    let dir = Session::new(SAMPLE_RATE, [0.7; 64]);
    let base = format!(
        "{AUDIO}\n[[tracks.one.fx]]\nname='color'\nkind='saturation'\nparams={{drive_db=18,mix=1,character='tape'}}"
    );
    let at = dir.render(
        &(base.clone()
            + "\n[tracks.one.automation]\n\"fx.color.character\"=[[0,'tube'],[0.001,'fold']]\nmute=[[0.002,true]]"),
        320,
        None,
    );
    let tube = dir.render(&base.replace("'tape'", "'tube'"), 60, None);
    let fold = dir.render(&base.replace("'tape'", "'fold'"), 60, None);
    // Before the 4x halfband FIR window touches frame 24, output matches pure tube identically.
    assert_eq!(&at[..12], &tube[..12]);
    // After the switch to fold at frame 24, output diverges cleanly from tube toward fold.
    assert!((at[24][0] - tube[24][0]).abs() > 0.05);
    assert!((at[40][0] - fold[40][0]).abs() < 0.08);
    assert!(at[48][0].abs() > 0.05);
    assert_eq!(peak(&at[287..]), 0.);
    // Exact-frame stepping on a zero-latency choice lane (filter.mode).
    let fbase = format!(
        "{AUDIO}\n[[tracks.one.fx]]\nname='flt'\nkind='filter'\nparams={{cutoff_hz=1200,mode='low_pass'}}"
    );
    let fstep = dir.render(
        &(fbase.clone()
            + "\n[tracks.one.automation]\n\"fx.flt.mode\"=[[0,'low_pass'],[0.001,'high_pass']]"),
        60,
        None,
    );
    let flp = dir.render(&fbase, 60, None);
    assert_eq!(&fstep[..24], &flp[..24]);
    assert_ne!(fstep[24], flp[24]);
    let error = Project::parse(&base.replace("'tape'", "'overdrive'")).unwrap_err();
    assert!(
        error.contains("tracks.one.fx[0].params.character")
            && error.contains("tape, tube, hard_clip, fold")
    );
}

#[test]
fn mono_below_centers_bass_and_preserves_high_stereo_detail() {
    let text = format!(
        "{AUDIO}\n[tracks.one]\npan=-1\n[[master.fx]]\nname='image'\nkind='width'\nparams={{mono_below_hz=400}}"
    );
    for (hz, want) in [(40., 0.01), (4000., 1.)] {
        let dir = Session::new(
            SAMPLE_RATE,
            (0..24000).map(|i| (TAU * hz * i as f32 / SAMPLE_RATE as f32).sin()),
        );
        let audio = dir.render(&text, 24000, None);
        let tail = &audio[12000..];
        let side = tail.iter().map(|x| (x[0] - x[1]).powi(2)).sum::<f32>();
        let mid = tail.iter().map(|x| (x[0] + x[1]).powi(2)).sum::<f32>();
        assert!(((side / mid).sqrt() - want).abs() < 0.015);
    }
}

#[test]
fn bypass_keeps_automation_addressable_and_passes_the_signal_unchanged() {
    use nada_core::Session as ProjectSession;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/first");
    let session = ProjectSession::open(&dir).unwrap();
    let mut bypassed = session.project.clone();
    for effect in &mut bypassed.tracks.get_mut("glass").unwrap().fx {
        effect.bypass = true;
    }
    let mut removed = bypassed.clone();
    let track = removed.tracks.get_mut("glass").unwrap();
    track.fx.clear();
    track.automation.retain(|path, _| !path.starts_with("fx."));
    let roundtrip = Project::parse(&bypassed.to_text().unwrap()).unwrap();
    let mut a = Engine::with_assets(&roundtrip, session.assets(), None).unwrap();
    let mut b = Engine::with_assets(&removed, session.assets(), None).unwrap();
    let mut out_a = [[0.; 2]; 256];
    let mut out_b = [[0.; 2]; 256];
    for _ in 0..800 {
        a.render(&mut out_a);
        b.render(&mut out_b);
        assert_eq!(out_a, out_b);
    }
}

#[test]
fn parallel_pdc_aligns_tracks_with_lookahead_limiter_without_comb_filtering() {
    let dir = Session::new(SAMPLE_RATE, [0., 0.5, 0.]);
    // Track `wet` has a 144-frame lookahead limiter (ceiling 0 dB so no gain reduction on 0.5),
    // track `dry` has no effects. PDC must align both so their impulses land on the exact same frame!
    let text = r#"
tempo_bpm = 120
order = ["wet", "dry"]
[sounds.tone]
file = "tone.wav"
[[tracks.wet.clips]]
kind = "audio"
sound = "tone"
start_beats = 0
length_beats = 1
[[tracks.wet.fx]]
name = "lim"
kind = "limiter"
params = { ceiling_db = 0 }
[[tracks.dry.clips]]
kind = "audio"
sound = "tone"
start_beats = 0
length_beats = 1
"#;
    let frames = dir.render(text, 512, None);
    // Both tracks must sum cleanly to 1.0 on exact frame 1, with zero double-impulse anywhere else!
    assert!(
        (frames[1][0] - 1.0).abs() < 1e-5,
        "frame 1 = {:?}",
        frames[1]
    );
    assert_eq!(peak(&frames[2..]), 0.0);
}

#[test]
fn per_note_cents_detunes_synth_and_sampler_continuously() {
    let text = r#"
tempo_bpm = 120
order = ["lead"]
[tracks.lead.instrument]
kind = "synth"
params = { wave_a = "sine", osc_mix = 0, attack_ms = 0, cutoff_hz = 20000 }
[[tracks.lead.clips]]
kind = "notes"
start_beats = 0
length_beats = 1
notes = "0 A4+50c 1 1"
"#;
    let p = Project::parse(text).unwrap();
    let mut engine = Engine::prepare(&p, Path::new("."), None).unwrap();
    let mut frames = vec![[0.; 2]; 24_000];
    engine.render(&mut frames);
    // A4 + 50 cents = 440 * 2^(50/1200) = 452.893 Hz.
    let expected = 440.0 * 2f64.powf(50.0 / 1200.0);
    assert_pitch(&frames, expected);

    // Out-of-range cents must fail validation cleanly.
    assert!(Project::parse(&text.replace("A4+50c", "A4+1500c")).is_err());
}

#[test]
fn sampler_loop_xfade_smooths_discontinuous_loop_seam() {
    // Discontinuous ramp from -0.6 to +0.6 over 2400 frames (50 ms).
    let dir = Session::new(
        SAMPLE_RATE,
        (0..2400).map(|i| -0.6 + 1.2 * (i as f32 / 2399.0)),
    );
    let make = |xfade_ms: f64| {
        format!(
            r#"
tempo_bpm = 120
order = ["s"]
[sounds.tone]
file = "tone.wav"
[tracks.s.instrument]
kind = "sampler"
sound = "tone"
params = {{ attack_ms = 0, loop_on = true, loop_start = 0, loop_end = 1, loop_xfade_ms = {xfade_ms} }}
[[tracks.s.clips]]
kind = "notes"
start_beats = 0
length_beats = 0.5
notes = "0 C4 0.5 1"
"#
        )
    };
    let hard = dir.render(&make(0.0), 4000, None);
    let smooth = dir.render(&make(20.0), 4000, None);
    let max_jump = |w: &[[f32; 2]]| {
        w[2000..3000]
            .windows(2)
            .map(|p| (p[1][0] - p[0][0]).abs())
            .fold(0.0f32, f32::max)
    };
    assert!(
        max_jump(&smooth) < max_jump(&hard) * 0.1,
        "xfade should eliminate loop click: hard={}, smooth={}",
        max_jump(&hard),
        max_jump(&smooth)
    );
}

fn sustained_frequency(engine: &mut Engine) -> f64 {
    let mut frames = vec![[0.; 2]; SAMPLE_RATE as usize];
    engine.render(&mut frames);
    let crossings: Vec<_> = frames[2_400..]
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| pair[0][0] <= 0. && pair[1][0] > 0.)
        .map(|(i, pair)| i as f64 - f64::from(pair[0][0] / (pair[1][0] - pair[0][0])))
        .collect();
    (crossings.len() - 1) as f64 * f64::from(SAMPLE_RATE)
        / (crossings.last().unwrap() - crossings[0])
}

#[test]
fn seeking_a_held_shruti_note_keeps_its_attack_pitch() {
    let project = Project::parse(
        r#"
key = "C"
tuning = "22_shruti"
order = ["lead"]
[tracks.lead.instrument]
kind = "synth"
params = { wave_a = "sine", osc_mix = 0, attack_ms = 0, release_ms = 0, cutoff_hz = 20000 }
[[tracks.lead.clips]]
kind = "notes"
start_beats = 0
length_beats = 1
notes = "0.5 C4 0.1 0.8"
[[tracks.lead.clips]]
kind = "notes"
start_beats = 0
length_beats = 6
notes = """
0.5 F#4 5 0.8
1 G4 0.1 0.8
"""
"#,
    )
    .unwrap();
    let prepare = || Engine::prepare(&project, Path::new("."), None).unwrap();
    let mut continuous = prepare();
    let mut sought = prepare();
    let frame = continuous.frames_at(2.);
    continuous.render(&mut vec![[0.; 2]; frame as usize]);
    sought.seek_offline(frame);

    let played = sustained_frequency(&mut continuous);
    let resumed = sustained_frequency(&mut sought);
    let error = 1200. * (resumed / played).log2();
    assert!(
        error.abs() < 1.,
        "directional pitch changed by {error:.2} cents"
    );
}

#[test]
fn simultaneous_shruti_octaves_render_pure_on_play_and_seek() {
    // Mute one voice at a time to measure each frequency while the scheduler
    // sees the identical chord. G4 lies between the two registers.
    for lead_in in ["", "0 G4 0.125 0.4"] {
        for seek in [false, true] {
            let measure = |low, high| {
                let p = Project::parse(&format!(
                    r#"
key = "C"
tuning = "22_shruti"
order = ["lead"]
[tracks.lead.instrument]
kind = "synth"
params = {{ wave_a = "sine", osc_mix = 0, attack_ms = 0, release_ms = 0, cutoff_hz = 20000 }}
[[tracks.lead.clips]]
kind = "notes"
start_beats = 0
length_beats = 6
notes = """
{lead_in}
0.5 F4 5 {low}
0.5 F5 5 {high}
"""
"#
                ))
                .unwrap();
                let mut engine = Engine::prepare(&p, Path::new("."), None).unwrap();
                let frame = engine.frames_at(1.);
                if seek {
                    engine.seek_offline(frame);
                } else {
                    engine.render(&mut vec![[0.; 2]; frame as usize]);
                }
                sustained_frequency(&mut engine)
            };
            let cents = 1200. * (measure(0., 0.8) / measure(0.8, 0.)).log2();
            assert!(
                (cents - 1200.).abs() < 0.01,
                "{lead_in:?}, seek {seek}: {cents} cents"
            );
        }
    }
}
