//! Exercise every registered DSP device through project preparation and rendering.
use nada_core::{
    Assets, Engine, Frame, Project, SAMPLE_RATE,
    devices::{self, Control, Param, Spec},
    live::Live,
    project::{AudioClip, Clip, Device, NoteClip, Pad, Setting, Sound, Track},
};
use std::{
    f32::consts::TAU,
    fs,
    io::Cursor,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

const RATE: usize = SAMPLE_RATE as usize;
const EFFECT_INPUT: usize = RATE * 8 / 10;
const INSTRUMENT_INPUT: usize = RATE / 2;
const PANIC_INPUT: usize = RATE * 4 / 10;
const TAIL: usize = RATE * 3;
const WINDOW: usize = RATE / 2;
const PANIC_WINDOW: usize = RATE / 10;
const CHORD: [u8; 4] = [36, 48, 52, 55];
// The EQ corner stacks up to four +24 dB bands, and the drum map sums four voices.
// An empty master rack preserves device peaks in the offline render before live soft clipping.
const CEILING: f32 = 64.0;
const QUIET: f32 = 1e-4;
const RESIDUAL_PROBE: usize = 3 * RATE;

#[derive(Clone, Copy, Debug)]
enum Corner {
    Defaults,
    AllMin,
    AllMax,
}

const CORNERS: [Corner; 3] = [Corner::Defaults, Corner::AllMin, Corner::AllMax];

impl Corner {
    fn value(self, param: &Param) -> f64 {
        match self {
            Self::Defaults => param.default,
            Self::AllMin => param.min,
            Self::AllMax => param.max,
        }
    }
}

fn setting(param: &Param, value: f64) -> Setting {
    match param.control {
        Control::Switch => Setting::Switch(value != 0.0),
        Control::Choice(choices) => Setting::Choice(choices[value as usize].into()),
        Control::Continuous | Control::Stepped => Setting::Number(value),
    }
}

fn latch(param: &Param) -> bool {
    param.control == Control::Switch && matches!(param.name, "hold" | "freeze")
}

fn device(spec: &Spec, corner: Corner) -> Device {
    let mut device = Device {
        kind: spec.name.into(),
        params: spec
            .params
            .iter()
            .map(|p| {
                let value = if spec.is_effect() && latch(p) || p.name == "autonomous" {
                    p.min
                } else {
                    corner.value(p)
                };
                (p.name.into(), setting(p, value))
            })
            .collect(),
        ..Default::default()
    };

    match spec.name {
        "sampler" => {
            device.sound = Some("sample".into());
            // Equal endpoints are invalid. Keep the max corner's reverse/loop switches
            // and cover the entire playable region at either endpoint combination.
            for (name, value) in [
                ("start", 0.),
                ("end", 1.),
                ("loop_start", 0.),
                ("loop_end", 1.),
            ] {
                device.params.insert(name.into(), Setting::Number(value));
            }
        }
        "texture" => device.sound = Some("sample".into()),
        "chimera" => device.corners = vec!["sample".into(); 4],
        "drums" => {
            device.pads = CHORD
                .into_iter()
                .map(|pitch| {
                    (
                        pitch.to_string(),
                        Pad {
                            sound: "sample".into(),
                            ..Default::default()
                        },
                    )
                })
                .collect();
        }
        _ => {}
    }
    device
}

struct Fixture {
    dir: PathBuf,
    project: Project,
    assets: Assets,
}

impl Fixture {
    fn new(label: &str) -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("nada-dsp-{label}-{}-{nonce}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut project = Project::default();
        for (name, frames) in [("broadband", EFFECT_INPUT), ("sample", RATE / 4)] {
            let file = format!("{name}.wav");
            let mut wav = Cursor::new(Vec::new());
            let mut writer = hound::WavWriter::new(
                &mut wav,
                hound::WavSpec {
                    channels: 2,
                    sample_rate: SAMPLE_RATE,
                    bits_per_sample: 32,
                    sample_format: hound::SampleFormat::Float,
                },
            )
            .unwrap();
            let mut noise = 79_u32;
            for frame in 0..frames {
                let t = frame as f32 / SAMPLE_RATE as f32;
                let stereo = if frame == 0 {
                    [0.97, -0.85]
                } else {
                    noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
                    let hiss = (noise as i32) as f32 / i32::MAX as f32;
                    [
                        0.38 * (TAU * 130.81 * t).sin()
                            + 0.24 * (TAU * 164.81 * t).sin()
                            + 0.18 * (TAU * 196.0 * t).sin()
                            + 0.12 * hiss,
                        0.37 * (TAU * 130.81 * t + 0.8).sin()
                            + 0.21 * (TAU * 164.81 * t).sin()
                            + 0.2 * (TAU * 261.63 * t).sin()
                            - 0.15 * hiss,
                    ]
                };
                for sample in stereo {
                    writer.write_sample(sample).unwrap();
                }
            }
            writer.finalize().unwrap();
            // The production media loader resolves [sounds] by relative WAV path.
            fs::write(dir.join(&file), wav.into_inner()).unwrap();
            project.sounds.insert(
                name.into(),
                Sound {
                    file,
                    root_note: Some(48),
                    ..Default::default()
                },
            );
        }
        let assets = Assets::load(&project, &dir).unwrap();
        Self {
            dir,
            project,
            assets,
        }
    }

    fn engine(&self, project: &Project, label: &str) -> Engine {
        Engine::with_assets(project, &self.assets, Some("test"))
            .unwrap_or_else(|error| panic!("{label}: {error}"))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn audio_track(seconds: f64, tempo: f64, offset_s: f64) -> Track {
    Track {
        clips: vec![Clip::Audio(AudioClip {
            sound: "broadband".into(),
            length_beats: seconds * tempo / 60.0,
            offset_s,
            ..Default::default()
        })],
        ..Default::default()
    }
}

#[derive(Clone, Copy)]
enum EffectRun {
    Passive,
    Frozen,
    Panic,
}

fn effect_project(
    fixture: &Fixture,
    spec: &Spec,
    corner: Corner,
    sidechain: bool,
    run: EffectRun,
) -> Project {
    let mut project = fixture.project.clone();
    let mut fx = device(spec, corner);
    fx.name = Some("test".into());
    let has_latch = spec.params.iter().any(latch);
    let (seconds, freeze_at) = match run {
        EffectRun::Passive => (0.8, None),
        EffectRun::Frozen => (0.8, Some(0.77)),
        EffectRun::Panic if has_latch => {
            // Fill the longest synced delay and give the reverb time to build up before panic.
            project.tempo_bpm = 600.0;
            if let Some(pre_delay) = fx.params.get_mut("pre_delay_ms") {
                *pre_delay = Setting::Number(0.0);
            }
            (0.4, Some(0.32))
        }
        EffectRun::Panic => (0.4, None),
    };
    let mut track = audio_track(seconds, project.tempo_bpm, 0.0);
    if let Some(time) = freeze_at {
        for p in spec.params.iter().filter(|p| latch(p)) {
            track.automation.insert(
                format!("fx.test.{}", p.name),
                vec![
                    (0.0, setting(p, p.min)),
                    (time * project.tempo_bpm / 60.0, setting(p, p.max)),
                ],
            );
        }
    }
    if sidechain {
        fx.sidechain = Some("partner".into());
        project.order.push("partner".into());
        project.tracks.insert(
            "partner".into(),
            audio_track(seconds - 0.05, project.tempo_bpm, 0.05),
        );
    }
    track.fx.push(fx);
    project.order.push("test".into());
    project.tracks.insert("test".into(), track);
    project
}

fn instrument_project(fixture: &Fixture, spec: &Spec, corner: Corner, autonomous: bool) -> Project {
    let mut project = fixture.project.clone();
    let mut instrument = device(spec, corner);
    if autonomous {
        instrument
            .params
            .insert("autonomous".into(), Setting::Switch(true));
    }
    let notes = "0 C2 1 0.98\n0 C3 1 0.94\n0 E3 1 0.89\n0 G3 1 0.87";
    let track = Track {
        instrument: Some(instrument),
        clips: vec![Clip::Notes(NoteClip {
            length_beats: if autonomous { 8.0 } else { 1.0 },
            notes: notes.into(),
            ..Default::default()
        })],
        ..Default::default()
    };
    project.order.push("test".into());
    project.tracks.insert("test".into(), track);
    project
}

fn peak(wave: &[Frame], label: &str) -> f32 {
    let mut peak = 0.0_f32;
    for (index, frame) in wave.iter().enumerate() {
        assert!(
            frame.iter().all(|sample| sample.is_finite()),
            "{label}: frame {index} is {frame:?}"
        );
        peak = peak.max(frame[0].abs()).max(frame[1].abs());
    }
    peak
}

fn rms(wave: &[Frame]) -> f64 {
    let energy: f64 = wave
        .iter()
        .flatten()
        .map(|&sample| f64::from(sample).powi(2))
        .sum();
    (energy / (2 * wave.len()) as f64).sqrt()
}

fn render(engine: &mut Engine, frames: usize, label: &str) -> Vec<Frame> {
    let mut out = vec![[f32::NAN; 2]; frames];
    engine.render(&mut out);
    let level = peak(&out, label);
    assert!(level < CEILING, "{label}: peak {level} exceeds {CEILING}");
    out
}

fn passive_decay(out: &[Frame], input: usize, label: &str) {
    let (earlier, final_window) = out[input..].split_at(TAIL - WINDOW);
    let final_rms = rms(final_window);
    let earlier_rms = earlier
        .as_chunks::<WINDOW>()
        .0
        .iter()
        .map(|window| rms(window))
        .fold(0.0, f64::max);
    // Long musical repeats and envelopes may still be audible at three seconds.
    // The final half-second must be quiet or have measurably lost energy.
    assert!(
        final_rms < f64::from(QUIET) || final_rms < earlier_rms * 0.95,
        "{label}: tail failed to decay (earlier RMS {earlier_rms}, final RMS {final_rms})"
    );
}

fn finishes_releasing(engine: &mut Engine, project: &Project, initial: &[Frame], label: &str) {
    let mut last_peak = peak(initial, label);
    if last_peak < QUIET {
        return;
    }
    let instrument = project.tracks["test"].instrument.as_ref().unwrap();
    let time_ms = ["release_ms", "decay_ms"]
        .into_iter()
        .filter_map(|name| instrument.params.get(name))
        .filter_map(|value| match value {
            Setting::Number(ms) => Some(*ms),
            _ => None,
        })
        .fold(0.0, f64::max);
    // Some release controls specify a time constant. Allow ten constants to settle
    // while still requiring a measurable decrease in the original three-second window.
    let limit = (time_ms * 0.001 * 10.0 * f64::from(SAMPLE_RATE)) as usize;
    for _ in (TAIL..limit).step_by(WINDOW) {
        let more = render(engine, WINDOW, label);
        last_peak = peak(&more, label);
        if last_peak < QUIET {
            return;
        }
    }
    assert!(
        last_peak < QUIET,
        "{label}: release never settled (peak {last_peak})"
    );
}

#[test]
fn every_effect_is_finite_bounded_and_passively_decays() {
    let fixture = Fixture::new("effect");
    for spec in devices::all().iter().filter(|s| s.is_effect()) {
        for corner in CORNERS {
            for sidechain in [false, true] {
                if sidechain && !spec.supports_sidechain() {
                    continue;
                }
                let label = format!("{} {corner:?} sidechain={sidechain}", spec.name);
                let project = effect_project(&fixture, spec, corner, sidechain, EffectRun::Passive);
                let mut engine = fixture.engine(&project, &label);
                let out = render(&mut engine, EFFECT_INPUT + TAIL, &label);
                passive_decay(&out, EFFECT_INPUT, &label);
            }
        }
        if spec.params.iter().any(latch) {
            let label = format!("{} AllMax frozen", spec.name);
            let project = effect_project(&fixture, spec, Corner::AllMax, false, EffectRun::Frozen);
            let mut engine = fixture.engine(&project, &label);
            let out = render(&mut engine, EFFECT_INPUT + TAIL, &label);
            assert!(
                peak(&out[out.len() - WINDOW..], &label) > QUIET,
                "{label}: freeze held no audio"
            );
        }
    }
}

#[test]
fn every_instrument_is_finite_bounded_and_releases() {
    let fixture = Fixture::new("instrument");
    for spec in devices::all().iter().filter(|s| s.is_instrument()) {
        for corner in CORNERS {
            let label = format!("{} {corner:?}", spec.name);
            let project = instrument_project(&fixture, spec, corner, false);
            let mut engine = fixture.engine(&project, &label);
            let out = render(&mut engine, INSTRUMENT_INPUT + TAIL, &label);
            // Contractual all-min corners can have zero sustain and zero attack/decay.
            if !matches!(corner, Corner::AllMin) {
                assert!(
                    peak(&out, &label) > QUIET,
                    "{label}: the fixture did not excite the instrument"
                );
            }
            passive_decay(&out, INSTRUMENT_INPUT, &label);
            let final_window = &out[out.len() - WINDOW..];
            if spec.name == "tanpura" {
                let tail_peak = peak(final_window, &label);
                assert!(
                    tail_peak < QUIET * 0.5,
                    "{label}: passive tail peak {tail_peak}"
                );
            }
            finishes_releasing(&mut engine, &project, final_window, &label);
        }
        if spec.params.iter().any(|p| p.name == "autonomous") {
            let label = format!("{} AllMax autonomous", spec.name);
            let project = instrument_project(&fixture, spec, Corner::AllMax, true);
            let mut engine = fixture.engine(&project, &label);
            let out = render(&mut engine, INSTRUMENT_INPUT + TAIL, &label);
            assert!(
                peak(&out[out.len() - WINDOW..], &label) > QUIET,
                "{label}: autonomous path stayed silent"
            );
        }
    }
}

#[test]
fn panic_silences_every_instrument_and_effect_on_the_live_path() {
    let fixture = Fixture::new("panic");
    for spec in devices::all()
        .iter()
        .filter(|s| s.is_instrument() || s.is_effect())
    {
        let label = spec.name;
        let mut project = if spec.is_instrument() {
            let autonomous = spec.params.iter().any(|p| p.name == "autonomous");
            instrument_project(&fixture, spec, Corner::AllMax, autonomous)
        } else {
            effect_project(
                &fixture,
                spec,
                Corner::AllMax,
                spec.supports_sidechain(),
                EffectRun::Panic,
            )
        };
        // A note on this excluded track wakes the stopped renderer after panic so
        // lingering DSP state cannot hide behind the engine's idle short circuit.
        project.order.push("wake".into());
        project.tracks.insert(
            "wake".into(),
            Track {
                instrument: Some(Device {
                    kind: "synth".into(),
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        let (mut live, mut output) = Live::null(fixture.engine(&project, label));
        let mut excited = vec![[f32::NAN; 2]; PANIC_INPUT];
        live.play().unwrap();
        output.render(&mut excited);
        let excitation = peak(&excited, label);
        if excitation < QUIET {
            // Fully wet, long-delay processors may still be filling their buffers.
            let (mut reference, mut reference_output) = Live::null(fixture.engine(&project, label));
            reference.play().unwrap();
            reference_output.render(&mut excited);
            reference.stop().unwrap();
            let mut tail = vec![[f32::NAN; 2]; RESIDUAL_PROBE];
            reference_output.render(&mut tail);
            assert!(
                peak(&tail, label) > QUIET,
                "{label}: fixture left no signal to clear"
            );
        }
        live.stop().unwrap();
        if spec.is_instrument() {
            for pitch in CHORD {
                live.note_off("test", pitch).unwrap();
            }
        }
        output.render(&mut [[0.0; 2]; 1]);
        live.panic().unwrap();
        let mut silent = [[f32::NAN; 2]; PANIC_WINDOW];
        output.render(&mut silent);
        let after = peak(&silent, label);
        assert!(after < QUIET, "{label}: post-panic peak {after}");

        live.note_on("wake", 60, 1.0).unwrap();
        let mut resumed = vec![[f32::NAN; 2]; RESIDUAL_PROBE];
        output.render(&mut resumed);
        let after_wake = peak(&resumed, label);
        assert!(
            after_wake < QUIET,
            "{label}: residual DSP after waking: {after_wake}"
        );
    }
}

#[test]
fn sacred_six_voice_chords_fit_the_callback_budget() {
    use nada_core::devices::sacred::{SacredEngine, SacredKind};
    use std::{hint::black_box, time::Instant};
    for kind in [
        SacredKind::Kielwater,
        SacredKind::Kantelglas,
        SacredKind::Mondzijde,
        SacredKind::NaJeHand,
    ] {
        let mut engine = SacredEngine::new(kind);
        let params: Vec<_> = devices::spec(kind.id())
            .unwrap()
            .params
            .iter()
            .map(|p| p.default)
            .collect();
        for pitch in [43, 48, 52, 55, 59, 62] {
            engine.note_on(pitch, 0., 0.7, &params);
        }
        let mut output = [[0.; 2]; 512];
        let mut blocks = [0.; 129];
        for micros in &mut blocks {
            let start = Instant::now();
            for frame in &mut output {
                *frame = engine.sample(&params);
            }
            black_box(&output);
            *micros = start.elapsed().as_secs_f64() * 1e6;
        }
        assert!(peak(&output, kind.id()) > QUIET);
        blocks.sort_by(f64::total_cmp);
        // Median isolates DSP cost from unrelated OS preemption on CI runners.
        let us = blocks[blocks.len() / 2];
        eprintln!("{}: {us:.0} µs per 512 frames, six voices", kind.id());
        assert!(us < 1000., "{}: {us:.0} µs per block", kind.id());
    }
}
