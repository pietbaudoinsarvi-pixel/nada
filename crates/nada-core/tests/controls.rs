//! Exercise controls through TOML, preparation, automation and the stereo renderer.
use nada_core::{
    Assets, Engine, Frame, Project,
    devices::{Control, spec},
};
use std::{path::Path, sync::OnceLock};

const HEADER: &str = "tempo_bpm=120\norder=['voice']\n[sounds.reed]\nfile='sounds/reed.wav'\nroot_note=50\n[sounds.hit]\nfile='sounds/brush.wav'\n";
const NOTES: &str = "[[tracks.voice.clips]]\nkind='notes'\nstart_beats=0\nlength_beats=2\nnotes='''0 D3 0.33 0.65\n0.28 A3 0.44 0.85\n0.80 C4 0.18 0.47'''\n";
fn render(text: &str, frames: usize) -> Vec<Frame> {
    static ASSETS: OnceLock<Assets> = OnceLock::new();
    let p = Project::parse(&format!("{HEADER}{text}")).unwrap();
    let assets = ASSETS.get_or_init(|| {
        Assets::load(
            &p,
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/first"),
        )
        .unwrap()
    });
    let mut engine = Engine::with_assets(&p, assets, None).unwrap();
    let mut wave = vec![[0.; 2]; frames];
    engine.render(&mut wave);
    assert!(wave.iter().flatten().all(|v| v.is_finite()));
    wave
}
fn energy(wave: &[Frame]) -> f64 {
    wave.iter().flatten().map(|&v| f64::from(v).powi(2)).sum()
}
fn difference(a: &[Frame], b: &[Frame]) -> f64 {
    a.iter()
        .flatten()
        .zip(b.iter().flatten())
        .map(|(a, b)| f64::from(a - b).powi(2))
        .sum::<f64>()
        / energy(a).max(1e-20)
}

// Start each comparison with the same performance. Exercise controls whose sound
// depends on another control (bell frequency needs bell gain, glide needs two notes).
fn check_controls(kind: &str, context: &str, edits: &[(&str, &str, &str)]) {
    let instrument = spec(kind).unwrap().is_instrument();
    let setup = if instrument {
        format!(
            "{NOTES}[tracks.voice.instrument]\nkind='{kind}'\n{}",
            if matches!(kind, "sampler" | "texture") {
                "sound='reed'\n"
            } else {
                ""
            }
        )
    } else {
        format!(
            "{NOTES}[tracks.voice.instrument]\nkind='synth'\nparams={{wave_a='saw',noise=0.3,cutoff_hz=11000,unison=3}}\n[[tracks.voice.fx]]\nname='test'\nkind='{kind}'\n"
        )
    };
    let section = if instrument { "instrument" } else { "fx" };
    let play = |key: &str, value: &str| {
        let mut params = context
            .lines()
            .filter(|line| line.split_once('=').is_none_or(|(k, _)| k != key))
            .collect::<Vec<_>>()
            .join("\n");
        params.push_str(&format!("\n{key}={value}"));
        render(
            &format!("{setup}[tracks.voice.{section}.params]\n{params}"),
            30000,
        )
    };
    for &(key, a, b) in edits {
        let left = play(key, a);
        let delta = difference(&left, &play(key, b));
        assert!(
            delta > 1e-9,
            "{kind}.{key} {a} to {b}: relative difference {delta}"
        );
    }
}
#[test]
fn sampler_controls_change_the_rendered_note() {
    check_controls(
        "sampler",
        "cutoff_hz=850\nfilter_env_octaves=2.4\nfilter_attack_ms=45\nfilter_decay_ms=230\nrelease_ms=120",
        &[
            ("tune_semitones", "0", "7"),
            ("fine_cents", "0", "35"),
            ("filter_mode", "'low_pass'", "'high_pass'"),
            ("filter_mode", "'low_pass'", "'band_pass'"),
            ("resonance", "0.5", "3"),
            ("filter_env_octaves", "0", "3"),
            ("filter_attack_ms", "0", "150"),
            ("filter_decay_ms", "10", "400"),
            ("velocity_level", "0", "1"),
            ("velocity_filter", "0", "3"),
            ("glide_ms", "0", "250"),
            ("reverse", "false", "true"),
            ("one_shot", "false", "true"),
        ],
    );
}
#[test]
fn synth_controls_change_the_rendered_note() {
    check_controls(
        "synth",
        "noise=0.1\nunison=3\ncutoff_hz=950\nfilter_env_octaves=2.5\nfilter_sustain=0.4\nlfo_depth=0.5\nsustain=0.35\nrelease_ms=170",
        &[
            ("wave_a", "'saw'", "'triangle'"),
            ("wave_a", "'triangle'", "'sine'"),
            ("wave_b", "'pulse'", "'saw'"),
            ("sub", "0", "0.9"),
            ("noise", "0", "0.5"),
            ("decay_ms", "20", "200"),
            ("sustain", "0.3", "1"),
            ("resonance", "0.6", "3"),
            ("filter_env_octaves", "0", "3"),
            ("filter_attack_ms", "0", "120"),
            ("filter_decay_ms", "20", "270"),
            ("filter_sustain", "0", "0.7"),
            ("filter_release_ms", "10", "200"),
            ("lfo_rate_hz", "0.2", "7"),
            ("lfo_depth", "0", "1"),
            ("lfo_target", "'pitch'", "'filter'"),
            ("lfo_target", "'filter'", "'level'"),
            ("glide_ms", "0", "250"),
            ("unison", "1", "4"),
            ("spread_cents", "0", "60"),
        ],
    );
}
#[test]
fn grain_motion_pitch_and_direction_change_the_render() {
    check_controls(
        "texture",
        "grain_ms=85\ndensity_hz=32",
        &[
            ("drift", "0", "0.9"),
            ("scatter_semitones", "0", "12"),
            ("reverse_probability", "0", "1"),
        ],
    );
}
#[test]
fn shelves_bells_and_cuts_move_the_spectrum() {
    check_controls(
        "eq",
        "low_db=9\nhigh_db=6\nmid_db=-10\nbell2_db=12",
        &[
            ("low_cut_hz", "0", "800"),
            ("high_cut_hz", "22000", "2400"),
            ("low_shelf_hz", "90", "600"),
            ("high_shelf_hz", "700", "5000"),
            ("mid_hz", "330", "2200"),
            ("mid_q", "0.3", "4"),
            ("bell2_db", "-6", "6"),
            ("bell2_hz", "120", "3000"),
            ("bell2_q", "0.3", "5"),
        ],
    );
}
#[test]
fn dynamics_distortion_feedback_and_stereo_controls_change_the_render() {
    check_controls(
        "compressor",
        "threshold_db=-22\nratio=9",
        &[("knee_db", "0", "20"), ("mix", "0", "1")],
    );
    check_controls(
        "saturation",
        "drive_db=24\nmix=1",
        &[
            ("character", "'tape'", "'tube'"),
            ("character", "'tube'", "'hard_clip'"),
            ("character", "'hard_clip'", "'fold'"),
            ("tone_hz", "350", "22000"),
        ],
    );
    check_controls(
        "delay",
        "sync=false\ntime_ms=16\nfeedback=0.8\nmix=1",
        &[
            ("feedback_cutoff_hz", "500", "22000"),
            ("ping_pong", "false", "true"),
        ],
    );
    check_controls(
        "reverb",
        "mix=1",
        &[
            ("pre_delay_ms", "0", "65"),
            ("low_cut_hz", "0", "550"),
            ("high_cut_hz", "900", "22000"),
            ("width", "0", "1"),
        ],
    );
    for mode in ["chorus", "flanger", "phaser"] {
        check_controls(
            "modulation",
            &format!("mode='{mode}'"),
            &[("feedback", "0", "0.7")],
        );
    }
    check_controls(
        "width",
        "",
        &[("width", "0", "1"), ("mono_below_hz", "0", "900")],
    );
}

#[test]
fn filter_envelope_opens_then_darkens_a_held_note() {
    let text = "[tracks.voice.instrument]\nkind='synth'\nparams={osc_mix=0,noise=0.8,attack_ms=0,cutoff_hz=280,filter_env_octaves=5,filter_attack_ms=25,filter_decay_ms=100}\n[[tracks.voice.clips]]\nkind='notes'\nstart_beats=0\nlength_beats=1\nnotes='0 C3 1 1'";
    let wave = render(text, 16000);
    let brightness = |slice: &[Frame]| {
        slice
            .windows(2)
            .map(|v| f64::from(v[1][0] - v[0][0]).powi(2))
            .sum::<f64>()
            / energy(slice)
    };
    assert!(brightness(&wave[1200..1700]) > 10. * brightness(&wave[9000..10000]));
}

#[test]
fn registry_has_typed_defaults_for_every_control() {
    for device in nada_core::devices::specs() {
        for p in device.params {
            assert!(p.accepts(p.default) && !p.description.is_empty());
            if let Control::Choice(words) = p.control {
                assert_eq!((p.min, p.max), (0., (words.len() - 1) as f64));
            }
        }
    }
}
