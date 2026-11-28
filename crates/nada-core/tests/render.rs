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
fn fractional_beat_places_first_frame_at_nearest_sample() {
    let dir = Session::new(SAMPLE_RATE, [0.7, -0.4, 0.15]);
    let frames = dir.render(
        &AUDIO.replace("start_beats = 0", "start_beats = 0.12345"),
        4000,
        None,
    );
    let start = (24000.0f64 * 0.12345).round() as usize;
    assert!(frames[..start].iter().all(|x| *x == [0.; 2]));
    assert_eq!(&frames[start..start + 3], &[[0.7; 2], [-0.4; 2], [0.15; 2]]);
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
    let dir = Session::new(SAMPLE_RATE, [1.0]);
    let text = format!(
        "{AUDIO}\n{}",
        r#"
[[tracks.one.fx]]
kind="delay"
[tracks.one.fx.params]
sync=1
time_beats=0.375
feedback=0
mix=0.5
[[master.fx]]
kind="limiter"
[master.fx.params]
ceiling_db=-9
"#
    );
    let frames = dir.render(&text, 10_000, None);
    let ceiling = 10f32.powf(-9. / 20.);
    assert!((frames[0][0] - ceiling).abs() < 1e-6);
    assert_eq!(peak(&frames[1..9000]), 0.);
    assert!((frames[9000][0] - ceiling).abs() < 1e-6);
    assert!(peak(&frames) <= ceiling + 1e-6);
}

#[test]
fn automation_moves_pan_linearly_and_steps_mute_on_the_exact_frame() {
    let dir = Session::new(SAMPLE_RATE, vec![0.5; 24_000]);
    let text = format!("{AUDIO}\n[tracks.one.automation]\npan=[[0,-1],[0.5,1]]\nmute=[[0.75,1]]");
    let frames = dir.render(&text, 24_000, None);
    assert_eq!(frames[0], [0.5, 0.]);
    assert_eq!(frames[6000], [0.5, 0.5]);
    assert_eq!(frames[12000], [0., 0.5]);
    assert_eq!(frames[17999], [0., 0.5]);
    assert_eq!(frames[18000], [0.; 2]);
}

#[test]
fn post_fader_sends_follow_solo_and_mute_and_reach_the_master() {
    let dir = Session::new(SAMPLE_RATE, [0.8]);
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
    let sample = |text: &str, stem| dir.render(text, 1, stem)[0];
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
    let dir = Session::new(SAMPLE_RATE, [1.0]);
    let text = format!(
        "{AUDIO}\n[[tracks.one.fx]]\nkind='reverb'\n[tracks.one.fx.params]\nmix=1\ndecay_s=1.5"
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
                if n == 0 {
                    -1.0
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
        assert!(frames[0][0] < -0.07, "lost attack at {rate} Hz");
        assert!(
            loudest.abs_diff(expected) <= 1,
            "at {rate} Hz: impulse at {loudest}, expected {expected}"
        );
        // The zero-padded sinc kernel rounds off the last few samples.
        assert!(
            frames[4790][0] > 0.08,
            "end level at {rate}: {:?}",
            frames[4790]
        );
        assert!(
            frames[4799][0] > 0.001,
            "last frame at {rate}: {:?}",
            frames[4799]
        );
        assert_eq!(peak(&frames[4800..]), 0.);
    }
}
