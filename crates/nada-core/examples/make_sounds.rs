//! Rebuild Nada's original demo samples: cargo run -p nada-core --example make_sounds
use hound::{SampleFormat, WavSpec, WavWriter};
use std::{error::Error, f64::consts::TAU, path::Path};

fn write(
    dir: &Path,
    name: &str,
    rate: u32,
    seconds: f64,
    mut voice: impl FnMut(f64) -> [f64; 2],
) -> Result<(), Box<dyn Error>> {
    let mut out = WavWriter::create(
        dir.join(name),
        WavSpec {
            channels: 2,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        },
    )?;
    for n in 0..(seconds * f64::from(rate)).round() as usize {
        let t = n as f64 / f64::from(rate);
        let fade = ((seconds - t) / 0.025).clamp(0., 1.);
        for s in voice(t) {
            out.write_sample((s * fade * f64::from(i16::MAX)).round() as i16)?;
        }
    }
    Ok(out.finalize()?)
}

fn main() -> Result<(), Box<dyn Error>> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/first/sounds");
    std::fs::create_dir_all(&dir)?;
    // A struck glass tine. The slightly inharmonic upper modes die first.
    write(&dir, "glass.wav", 32000, 1.6, |t| {
        let mode =
            |ratio: f64, decay: f64| (TAU * 293.66477 * ratio * t).sin() * (-decay * t).exp();
        let pluck = (mode(1., 2.6) * 0.55 + mode(2.01, 5.2) * 0.19 + mode(3.98, 10.) * 0.14)
            * (1. - (-1200. * t).exp());
        [pluck, pluck * 0.985]
    })?;
    write(&dir, "kick.wav", 48000, 0.43, |t| {
        let phase = TAU * (50. * t + 2.8 * (1. - (-48. * t).exp()));
        let body = 0.88 * phase.sin() * (-13. * t).exp() * (1. - (-1900. * t).exp());
        [body; 2]
    })?;
    let mut seed = 0x823b_51a7u32;
    let mut prev = 0.;
    write(&dir, "brush.wav", 44100, 0.21, |t| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let noise = f64::from(seed) / f64::from(u32::MAX) * 2. - 1.;
        let air = (noise - prev * 0.7) * 0.34;
        prev = noise;
        let hit = (air + 0.16 * (TAU * 189. * t).sin()) * (-26. * t).exp();
        [hit; 2]
    })?;
    write(&dir, "reed.wav", 24000, 3.0, |t| {
        std::array::from_fn(|c| {
            let bend = (TAU * 0.72 * t + c as f64 * 0.42).sin() * 0.046;
            let phase = TAU * 146.83238 * t + bend;
            let reed = 0.38 * phase.sin() + 0.12 * (2. * phase).sin() + 0.08 * (3.01 * phase).sin();
            reed * (1. - (-9. * t).exp()) * (0.78 + 0.22 * (TAU * 0.3 * t).cos())
        })
    })?;
    Ok(())
}
