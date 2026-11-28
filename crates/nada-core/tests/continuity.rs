use hound::{SampleFormat, WavSpec, WavWriter};
use nada_core::{Engine, Frame, Project, SAMPLE_RATE, live::Live};
use std::{f64::consts::TAU, fs, path::PathBuf};

struct Fixture(PathBuf);

impl Fixture {
    fn new(label: &str, frames: impl Iterator<Item = f32>) -> Self {
        let path =
            std::env::temp_dir().join(format!("nada-continuity-{}-{label}", std::process::id()));
        fs::create_dir(&path).unwrap();
        let mut wav = WavWriter::create(
            path.join("tone.wav"),
            WavSpec {
                channels: 1,
                sample_rate: SAMPLE_RATE,
                bits_per_sample: 32,
                sample_format: SampleFormat::Float,
            },
        )
        .unwrap();
        for x in frames {
            wav.write_sample(x).unwrap();
        }
        wav.finalize().unwrap();
        Self(path)
    }
    fn engine(&self, text: &str) -> Engine {
        Engine::prepare(&Project::parse(text).unwrap(), &self.0, None).unwrap()
    }
    fn render(&self, text: &str, count: usize) -> Vec<Frame> {
        let mut out = vec![[0.; 2]; count];
        self.engine(text).render(&mut out);
        out
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const SOURCE: &str = "order=['tone']\n[sounds.tone]\nfile='tone.wav'\n";
const CLIP: &str =
    "[[tracks.tone.clips]]\nkind='audio'\nsound='tone'\nstart_beats=0\nlength_beats=0.2\n";

fn sine(hz: f64, frame: usize) -> f32 {
    (TAU * hz * frame as f64 / SAMPLE_RATE as f64 + 0.9).sin() as f32
}

fn jump(frames: &[Frame], at: usize) -> f32 {
    frames[at - 64..at + 241]
        .windows(2)
        .flat_map(|w| (0..2).map(move |c| (w[1][c] - w[0][c]).abs()))
        .fold(0., f32::max)
}

#[test]
fn cuts_have_the_slope_of_a_smooth_signal() {
    let fixture = Fixture::new("cuts", (0..24_000).map(|i| 0.55 * sine(330., i)));
    let clip = format!("{SOURCE}{CLIP}");
    let rendered = fixture.render(&clip, 5100);
    let natural = jump(&rendered, 1000);
    let edge = jump(&rendered, 4800);
    let (mut live, mut null) = Live::null(fixture.engine(&clip));
    live.loop_range(Some(500..4000)).unwrap();
    live.play().unwrap();
    let mut out = vec![[0.; 2]; 5500];
    null.render(&mut out[..4500]);
    let play = out[..240]
        .windows(2)
        .map(|w| (w[1][0] - w[0][0]).abs())
        .fold(out[0][0].abs(), f32::max);
    let wrap = jump(&out, 4000);
    live.seek(1400).unwrap();
    null.render(&mut out[4500..5000]);
    let seek = jump(&out, 4500);
    live.stop().unwrap();
    null.render(&mut out[5000..]);
    let stop = jump(&out, 5000);
    let mute = format!("{clip}[tracks.tone.automation]\nmute=[[0.05,true]]");
    let mute = jump(&fixture.render(&mute, 1600), 1200);
    let solo = clip.replace("['tone']", "['tone','other']")
        + "[tracks.other]
[tracks.other.automation]
solo=[[0.05,true]]";
    let solo = jump(&fixture.render(&solo, 1600), 1200);
    let drums = format!(
        "{SOURCE}[tracks.tone.instrument]\nkind='drums'\n[tracks.tone.instrument.pads.42]\nsound='tone'\npan=-1\nchoke_group=1\n[tracks.tone.instrument.pads.46]\nsound='tone'\npan=1\nchoke_group=1\n[[tracks.tone.clips]]\nkind='notes'\nstart_beats=0\nlength_beats=1\nnotes='''0 42 0.01 1\n0.05 46 0.01 1'''"
    );
    let choke = jump(&fixture.render(&drums, 1600), 1200);
    let sampler = format!(
        "{SOURCE}[tracks.tone.instrument]\nkind='sampler'\nsound='tone'\nparams={{voices=1,attack_ms=0}}\n[[tracks.tone.clips]]\nkind='notes'\nstart_beats=0\nlength_beats=1\nnotes='''0 C4 0.15 1\n0.05 C4 0.15 1'''"
    );
    let steal = jump(&fixture.render(&sampler, 1600), 1200);
    let sampler_loop = sampler
        .replace(
            "voices=1,attack_ms=0",
            "voices=1,attack_ms=0,loop_on=true,loop_end=0.05",
        )
        .replace("\n0.05 C4 0.15 1", "");
    let seam = jump(&fixture.render(&sampler_loop, 1600), 1200);
    eprintln!(
        "largest jump: natural={natural:.6} edge={edge:.6} wrap={wrap:.6} seek={seek:.6} mute={mute:.6} play={play:.6} stop={stop:.6} solo={solo:.6} choke={choke:.6} steal={steal:.6} sampler-loop={seam:.6}"
    );
    for (label, step) in [
        ("edge", edge),
        ("wrap", wrap),
        ("seek", seek),
        ("mute", mute),
        ("play", play),
        ("stop", stop),
        ("solo", solo),
        ("choke", choke),
        ("steal", steal),
        ("sampler loop", seam),
    ] {
        assert!(step <= natural + 0.006, "{label}: {step}");
    }
}

fn bin(frames: &[Frame], hz: f64) -> f64 {
    let (mut re, mut im) = (0., 0.);
    for (i, x) in frames.iter().enumerate() {
        let (s, c) = (TAU * hz * i as f64 / SAMPLE_RATE as f64).sin_cos();
        re += c * f64::from(x[0]);
        im += s * f64::from(x[0]);
    }
    2. * re.hypot(im) / frames.len() as f64
}

#[test]
fn sampler_rejects_the_tones_that_would_fold_back() {
    let fixture = Fixture::new(
        "alias",
        (0..65_536).map(|i| 0.25 * (sine(1500., i) + sine(10000., i) + sine(15_000., i))),
    );
    let sampler = format!(
        "{SOURCE}[tracks.tone.instrument]\nkind='sampler'\nsound='tone'\nparams={{attack_ms=0,cutoff_hz=22000}}\n[[tracks.tone.clips]]\nkind='notes'\nstart_beats=0\nlength_beats=1\nnotes='0 C5 1 1'"
    );
    let mut results = Vec::new();
    let tests: [(_, _, &[_]); 2] = [("C5", 3000., &[18_000.]), ("C6", 6000., &[8000., 12_000.])];
    for (pitch, pass, aliases) in tests {
        let f = fixture.render(&sampler.replace("C5", pitch), 12_000);
        let window = &f[2400..12_000];
        let tone = bin(window, pass);
        let alias = aliases.iter().map(|&hz| bin(window, hz)).fold(0., f64::max);
        let dbc = 20. * (alias / tone).log10();
        eprintln!("{pitch}: desired {tone:.6}, alias {alias:.8}, {dbc:.2} dBc");
        assert!(tone > 0.23);
        results.push(dbc);
    }
    assert!(results.into_iter().all(|db| db < -65.));
}

fn energy(frames: &[Frame], channel: usize) -> f64 {
    frames.iter().map(|f| f64::from(f[channel]).powi(2)).sum()
}

#[test]
fn live_knob_edit_keeps_a_held_note_in_phase_and_a_room_ringing() {
    let fixture = Fixture::new("knob", (0..240).map(|i| 0.75 * sine(470., i)));
    let base = format!(
        "{}{CLIP}
[tracks.tone]
pan=-1
[[tracks.tone.fx]]
name='room'
kind='reverb'
params={{mix=1, decay_s=3}}
[tracks.keys]
pan=1
[tracks.keys.instrument]
kind='synth'
params={{wave_a='sine',osc_mix=0,cutoff_hz=400}}
",
        SOURCE.replace("['tone']", "['tone','keys']")
    );
    let edit = base.replace("cutoff_hz=400", "cutoff_hz=4000");
    let (mut live, mut null) = Live::null(fixture.engine(&base));
    let (mut reference, mut dry_run) = Live::null(fixture.engine(&base));
    let (mut opened, mut opened_run) = Live::null(fixture.engine(&edit));
    for transport in [&mut live, &mut reference, &mut opened] {
        transport.play().unwrap();
        transport.note_on("keys", 64, 0.6).unwrap();
    }
    let mut actual = vec![[0.; 2]; 16_000];
    let mut unchanged = actual.clone();
    let mut brighter = actual.clone();
    let at = 5500;
    null.render(&mut actual[..at]);
    live.swap(fixture.engine(&edit)).unwrap();
    null.render(&mut actual[at..]);
    dry_run.render(&mut unchanged);
    opened_run.render(&mut brighter);
    let tail = at + 1000..actual.len();
    let room_ratio = energy(&actual[tail.clone()], 0) / energy(&unchanged[tail.clone()], 0);
    let held_error = actual[tail.clone()]
        .iter()
        .zip(&brighter[tail.clone()])
        .map(|(a, b)| (a[1] - b[1]).abs())
        .fold(0., f32::max);
    let before = jump(&actual, at - 400);
    let after = jump(&actual, at);
    eprintln!(
        "knob: room energy ratio {room_ratio:.8}, held max error {held_error:.8}, jump {before:.6} to {after:.6}"
    );
    assert!(energy(&unchanged[tail.clone()], 0) > 0.00001);
    assert!((room_ratio - 1.).abs() < 0.01);
    assert!(held_error < 1e-5 && energy(&actual[tail], 1) > 100.);
    assert!(after < 0.015);
}

#[test]
fn inserting_an_effect_retains_both_its_neighbours_tails() {
    let fixture = Fixture::new("insert", (0..241).map(|i| 0.75 * sine(470., i)));
    let base = format!(
        "{SOURCE}{CLIP}
[[tracks.tone.fx]]
name='wait'
kind='delay'
params={{sync=false,time_ms=150,mix=0.6,feedback=0.5}}
[[tracks.tone.fx]]
name='room'
kind='reverb'
params={{mix=0.35,decay_s=2}}
"
    );
    let edited = base.replace(
        "name='room'",
        "name='inserted'\nkind='saturation'\nparams={mix=0}\n[[tracks.tone.fx]]\nname='room'",
    );
    let (mut live, mut null) = Live::null(fixture.engine(&base));
    live.play().unwrap();
    let mut actual = vec![[0.; 2]; 18_000];
    let at = 5500;
    null.render(&mut actual[..at]);
    live.swap(fixture.engine(&edited)).unwrap();
    null.render(&mut actual[at..]);
    let (mut original, mut original_output) = Live::null(fixture.engine(&base));
    let mut unedited = vec![[0.; 2]; actual.len()];
    original.play().unwrap();
    original_output.render(&mut unedited);
    for (label, window) in [
        ("room", 6000..7200),
        ("delayed echo", 7200..7500),
        ("second echo", 14_400..14_700),
    ] {
        let expected = energy(&unedited[window.clone()], 0);
        let after = energy(&actual[window], 0);
        let ratio = after / expected;
        eprintln!("insertion {label}: tail energy ratio {ratio:.8}");
        assert!(expected > 0.00001 && (ratio - 1.).abs() < 0.001);
    }
}

#[test]
fn bypass_and_reorder_preserve_the_return_tail() {
    let fixture = Fixture::new("return-bypass", (0..241).map(|i| 0.65 * sine(470., i)));
    let base = format!(
        "return_order=['room','dry']\n{SOURCE}{CLIP}
[tracks.tone.sends]
room=0
[returns.dry]
mute=true
[[returns.room.fx]]
name='echo'
kind='delay'
params={{sync=false,time_ms=150,mix=1,feedback=0.5}}
"
    );
    let reordered = base.replace("['room','dry']", "['dry','room']");
    let bypassed = reordered.replace("kind='delay'", "kind='delay'\nbypass=true");
    let (mut live, mut null) = Live::null(fixture.engine(&base));
    live.play().unwrap();
    let mut out = [[0.; 2]; 7500];
    null.render(&mut out[..4000]);
    live.swap(fixture.engine(&bypassed)).unwrap();
    null.render(&mut out[4000..6500]);
    live.swap(fixture.engine(&reordered)).unwrap();
    null.render(&mut out[6500..]);
    let (mut reference, mut unchanged) = Live::null(fixture.engine(&base));
    reference.play().unwrap();
    let mut expected = [[0.; 2]; 7500];
    unchanged.render(&mut expected);
    assert!(energy(&out[7200..], 0) > 0.001);
    assert!(
        out[7200..]
            .iter()
            .zip(&expected[7200..])
            .all(|(a, b)| a == b)
    );
    assert!(live.take_return_peak("room").unwrap()[0] > 0.01);
    assert_eq!(live.take_return_peak("dry"), Some([0.; 2]));
}

#[test]
fn a_delay_time_jump_crossfades_the_taps() {
    let fixture = Fixture::new("delay-time", (0..24_000).map(|i| 0.55 * sine(330., i)));
    let base = format!(
        "{SOURCE}{CLIP}[[tracks.tone.fx]]
name='moving'
kind='delay'
params={{sync=false,time_ms=1,mix=1,feedback=0}}
"
    );
    let (mut live, mut null) = Live::null(fixture.engine(&base));
    live.play().unwrap();
    let mut out = [[0.; 2]; 3200];
    null.render(&mut out[..2400]);
    live.swap(fixture.engine(&base.replace("time_ms=1,", "time_ms=31,")))
        .unwrap();
    null.render(&mut out[2400..]);
    let maximum = out[2399..]
        .windows(2)
        .map(|w| (w[1][0] - w[0][0]).abs())
        .fold(0., f32::max);
    assert!(maximum < 0.032, "largest delay-time jump {maximum}");
    let automated = format!(
        r#"{base}[tracks.tone.automation]
"fx.moving.time_ms"=[[0.1,31]]"#
    );
    let maximum = jump(&fixture.render(&automated, 2900), 2400);
    assert!(
        maximum < 0.032,
        "largest automated delay-time jump {maximum}"
    );
}

#[test]
fn live_safety_leaves_headroom_and_offline_render_alone() {
    let fixture = Fixture::new("safety", (0..4800).map(|i| 1.8 * sine(330., i)));
    let clip = format!("{SOURCE}{CLIP}");
    let raw = fixture.render(&clip, 4800);
    let (mut live, mut null) = Live::null(fixture.engine(&clip));
    let mut out = vec![[0.; 2]; 4800];
    live.play().unwrap();
    null.render(&mut out);
    for (offline, live) in raw[240..].iter().zip(&out[240..]) {
        assert!(live[0].abs() < 1.);
        if offline[0].abs() <= 0.95 {
            assert_eq!(offline, live);
        }
    }
    assert!(raw.iter().any(|f| f[0].abs() > 1.7));
}

#[test]
fn fractional_audio_repetitions_stay_on_the_absolute_beat_grid() {
    let fixture = Fixture::new("grid", (0..1000).map(|_| 0.4));
    let text = format!(
        "{}{}tempo_fit=true\nloop_on=true",
        SOURCE.replace("file=", "source_tempo_bpm=137\nfile="),
        CLIP.replace("start_beats=0", "start_beats=0.00317")
            .replace("length_beats=0.2", "length_beats=4")
    );
    let wave = fixture.render(&text, 94_000);
    let period = 1000. * 137. / 120.;
    for lap in 1..80 {
        let boundary = (0.00317_f64 * 24_000. + lap as f64 * period).round() as usize;
        assert_eq!(wave[boundary - 1], [0.; 2], "lap {lap}");
        assert_eq!(wave[boundary], [0.; 2], "lap {lap}");
        assert!(wave[boundary + 32][0] > 0.15, "lap {lap}");
    }
}

#[test]
fn knob_edit_preserves_parallel_pdc_delay_lines_without_clicking() {
    let fixture = Fixture::new("pdc-edit", (0..24_000).map(|i| 0.45 * sine(220., i)));
    let base = "order=['limited','parallel']
[sounds.tone]
file='tone.wav'
[tracks.limited]
gain_db=-6
[[tracks.limited.fx]]
name='lim'
kind='limiter'
params={ceiling_db=-3,release_ms=50}
[[tracks.limited.clips]]
kind='audio'
sound='tone'
start_beats=0
length_beats=0.5
[tracks.parallel]
gain_db=-6
[[tracks.parallel.clips]]
kind='audio'
sound='tone'
start_beats=0
length_beats=0.5
";
    let edited = base.replace("release_ms=50", "release_ms=80");
    let (mut live, mut null) = Live::null(fixture.engine(base));
    let (mut reference, mut ref_null) = Live::null(fixture.engine(base));
    live.play().unwrap();
    reference.play().unwrap();

    let mut actual = vec![[0.; 2]; 6000];
    let mut expected = vec![[0.; 2]; 6000];
    let at = 3000;
    null.render(&mut actual[..at]);
    live.swap(fixture.engine(&edited)).unwrap();
    null.render(&mut actual[at..]);
    ref_null.render(&mut expected);

    let natural = jump(&expected, at);
    let step = jump(&actual, at);
    assert!(
        step <= natural + 0.008,
        "PDC delay line clicked on knob edit: step={step:.6}, natural={natural:.6}"
    );
    // Parallel track must NOT drop out for 144 frames after swap!
    let dropout_energy: f64 = actual[at..at + 144]
        .iter()
        .map(|f| f64::from(f[0]).powi(2))
        .sum();
    let ref_energy: f64 = expected[at..at + 144]
        .iter()
        .map(|f| f64::from(f[0]).powi(2))
        .sum();
    assert!(
        (dropout_energy / ref_energy - 1.0).abs() < 0.05,
        "PDC dropout after swap: actual={dropout_energy}, ref={ref_energy}"
    );
}

#[test]
fn knob_and_reorder_edits_preserve_live_state_of_chimera_neural_amp_and_experimental_fx() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/first");
    let base = include_str!("data/neural_fx.toml");
    // 1. Turning knobs across chimera, neural_amp, memory, erosion, gravity, mirror, symbiosis
    //    must preserve live DSP tails & held notes cleanly without clicking or dropping out.
    let knob_edit = base
        .replace("morph_x = 0.3", "morph_x = 0.65")
        .replace("sag = 0.3", "sag = 0.55")
        .replace("span_ms = 400", "span_ms = 520")
        .replace("age = 0.3", "age = 0.5")
        .replace("glide = -0.4", "glide = 0.3")
        .replace("appetite = 0.8", "appetite = 0.9");
    assert_ne!(knob_edit, base);
    let prepare = |text: &str| Engine::prepare(&Project::parse(text).unwrap(), &dir, None).unwrap();
    let (mut live, mut null) = Live::null(prepare(base));
    live.play().unwrap();
    let mut out = vec![[0.; 2]; 24_000];
    null.render(&mut out[..10_000]);
    live.swap(prepare(&knob_edit)).unwrap();
    null.render(&mut out[10_000..16_000]);

    // 2. Reordering effects on keys (gravity <-> mirror) preserves all live DSP states
    //    and stays finite and continuous.
    let reordered = knob_edit.replace(
        "[[tracks.keys.fx]]\nname = \"orbit\"\nkind = \"gravity\"\n\n[[tracks.keys.fx]]\nname = \"fold\"\nkind = \"mirror\"\nparams = { glide = 0.3 }",
        "[[tracks.keys.fx]]\nname = \"fold\"\nkind = \"mirror\"\nparams = { glide = 0.3 }\n\n[[tracks.keys.fx]]\nname = \"orbit\"\nkind = \"gravity\"",
    );
    assert_ne!(reordered, knob_edit);
    live.swap(prepare(&reordered)).unwrap();
    null.render(&mut out[16_000..]);

    assert!(out.iter().flatten().all(|x| x.is_finite()));
    let after_knob = energy(&out[10_000..16_000], 0);
    let after_reorder = energy(&out[16_000..], 0);
    assert!(after_knob > 1.0, "knob edit silenced audio: {after_knob}");
    assert!(
        after_reorder > 1.0,
        "reorder silenced audio: {after_reorder}"
    );
    live.check().unwrap();
}
