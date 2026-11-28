//! Local Neural Latent-Space Morph Bridge (IRCAM RAVE TorchScript `.ts` + Native Rust
//! 2048-pt STFT Cepstral-Latent Morph fallback).
//!
//! Drop any pre-trained RAVE `.ts` model into `~/.config/nada/models/` or `<project>/models/`
//! (with `torch` available in `python3`) to encode two project sounds into neural latent vectors
//! `z_a`, `z_b`, interpolate them continuously in latent space, and decode back to 48 kHz WAV.
//! Without a local RAVE runtime installed, falls back transparently to a high-resolution native
//! Rust 2048-pt STFT cepstral/harmonic latent morph so the feature works out of the box.

use crate::project::{Project, Sound};
use crate::{Frame, SAMPLE_RATE};
use hound::{SampleFormat, WavSpec, WavWriter};
use rustfft::{FftPlanner, num_complex::Complex32};
use std::f32::consts::TAU;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const FFT_SIZE: usize = 2048;
const HOP_SIZE: usize = 512;
const BINS: usize = FFT_SIZE / 2 + 1;

#[derive(Clone, Debug)]
pub struct LatentMorphResult {
    pub sound_name: String,
    pub file_rel: String,
    pub backend: String,
    pub duration_s: f64,
}

/// Discover installed `.ts` RAVE TorchScript models in `<project>/models/` and `~/.config/nada/models/`.
pub fn discover_rave_models(project_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = project_dir {
        dirs.push(dir.join("models"));
    }
    if let Ok(home) = std::env::var("HOME") {
        dirs.push(PathBuf::from(home).join(".config").join("nada").join("models"));
    }
    let mut out = Vec::new();
    for d in dirs {
        if let Ok(entries) = fs::read_dir(d) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("ts"))
                {
                    out.push(path);
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

fn unique_sound_name(project: &Project, base: &str) -> String {
    let clean: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let base = if clean.is_empty() {
        "morph".to_owned()
    } else {
        clean
    };
    if !project.sounds.contains_key(&base) {
        return base;
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base}_{n}");
        if !project.sounds.contains_key(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

fn try_rave_torchscript(
    model_path: &Path,
    wav_a: &Path,
    wav_b: &Path,
    out_wav: &Path,
    ratio: f64,
    evolving: bool,
) -> Result<(), String> {
    // Self-contained TorchScript RAVE latent-space encoder/interpolator/decoder.
    // All file paths travel strictly as argv arguments (never string-interpolated into Python).
    const PY_SCRIPT: &str = r#"
import sys, wave, math
import numpy as np
import torch

model_path, wav_a_path, wav_b_path, out_path, ratio_s, evolve_s = sys.argv[1:7]
ratio = float(ratio_s)
evolving = evolve_s == "1"

def read_mono_48k(path):
    with wave.open(path, 'rb') as w:
        ch = w.getnchannels()
        sw = w.getsampwidth()
        n = w.getnframes()
        raw = w.readframes(n)
    if sw == 2:
        data = np.frombuffer(raw, dtype=np.int16).astype(np.float32) / 32768.0
    elif sw == 4:
        data = np.frombuffer(raw, dtype=np.float32)
        if not np.isfinite(data).all() or np.max(np.abs(data)) > 2.0:
            data = np.frombuffer(raw, dtype=np.int32).astype(np.float32) / 2147483648.0
    else:
        raise RuntimeError(f"Unsupported sample width {sw}")
    data = data.reshape(-1, ch).mean(axis=1)
    return data

a = read_mono_48k(wav_a_path)
b = read_mono_48k(wav_b_path)
n = max(len(a), len(b))
if len(a) < n:
    a = np.resize(a, n)
if len(b) < n:
    b = np.resize(b, n)

model = torch.jit.load(model_path, map_location="cpu").eval()
with torch.no_grad():
    ta = torch.from_numpy(a).view(1, 1, -1)
    tb = torch.from_numpy(b).view(1, 1, -1)
    za = model.encode(ta)
    zb = model.encode(tb)
    t_len = min(za.shape[-1], zb.shape[-1])
    za, zb = za[..., :t_len], zb[..., :t_len]
    if evolving:
        curve = 0.5 - 0.5 * torch.cos(torch.linspace(0.0, 2.0 * math.pi, t_len))
        alpha = (curve * ratio).view(1, 1, t_len)
    else:
        alpha = ratio
    z = za * (1.0 - alpha) + zb * alpha
    y = model.decode(z).squeeze().cpu().numpy().astype(np.float32)

peak = float(np.max(np.abs(y))) if len(y) else 0.0
if peak > 1e-6:
    y = y * (0.84 / peak)
pcm = np.clip(y * 32767.0, -32767, 32767).astype(np.int16)
stereo = np.stack([pcm, pcm], axis=1).reshape(-1)
with wave.open(out_path, 'wb') as w:
    w.setnchannels(2)
    w.setsampwidth(2)
    w.setframerate(48000)
    w.writeframes(stereo.tobytes())
"#;

    let output = Command::new("python3")
        .arg("-c")
        .arg(PY_SCRIPT)
        .arg(model_path)
        .arg(wav_a)
        .arg(wav_b)
        .arg(out_wav)
        .arg(format!("{ratio:.4}"))
        .arg(if evolving { "1" } else { "0" })
        .output()
        .map_err(|e| format!("failed to launch python3 for RAVE: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("RAVE TorchScript failed: {}", stderr.trim()));
    }
    Ok(())
}

/// High-resolution native Rust 2048-pt STFT cepstral/harmonic latent morph between two stereo buffers.
pub fn native_latent_morph(
    a: &[Frame],
    b: &[Frame],
    ratio: f32,
    evolving: bool,
) -> Vec<Frame> {
    let len = a.len().max(b.len()).max(FFT_SIZE);
    let mut out = vec![[0.0f32; 2]; len + FFT_SIZE];
    let mut planner = FftPlanner::<f32>::new();
    let fwd = planner.plan_fft_forward(FFT_SIZE);
    let inv = planner.plan_fft_inverse(FFT_SIZE);
    let mut window = [0.0f32; FFT_SIZE];
    for (i, w) in window.iter_mut().enumerate() {
        *w = 0.5 - 0.5 * (TAU * i as f32 / FFT_SIZE as f32).cos();
    }
    const OLA_SCALE: f32 = 1.0 / (FFT_SIZE as f32 * 1.5);
    const ENV_RADIUS: usize = 12;

    let mut buf_a = vec![Complex32::new(0.0, 0.0); FFT_SIZE];
    let mut buf_b = vec![Complex32::new(0.0, 0.0); FFT_SIZE];
    let mut mag_a = vec![0.0f32; BINS];
    let mut mag_b = vec![0.0f32; BINS];
    let mut log_a = vec![0.0f32; BINS];
    let mut log_b = vec![0.0f32; BINS];
    let mut env_a = vec![0.0f32; BINS];
    let mut env_b = vec![0.0f32; BINS];

    let total_hops = (len / HOP_SIZE).max(1);
    for ch in 0..2 {
        for hop in 0..total_hops {
            let start = hop * HOP_SIZE;
            let s = if evolving {
                let u = hop as f32 / total_hops.max(1) as f32;
                ((0.5 - 0.5 * (TAU * u).cos()) * ratio.clamp(0.0, 1.0)).clamp(0.0, 1.0)
            } else {
                ratio.clamp(0.0, 1.0)
            };
            for i in 0..FFT_SIZE {
                let ia = (start + i) % a.len().max(1);
                let ib = (start + i) % b.len().max(1);
                let sa = a.get(ia).map_or(0.0, |f| f[ch]);
                let sb = b.get(ib).map_or(0.0, |f| f[ch]);
                buf_a[i] = Complex32::new(sa * window[i], 0.0);
                buf_b[i] = Complex32::new(sb * window[i], 0.0);
            }
            fwd.process(&mut buf_a);
            fwd.process(&mut buf_b);

            let mut e_a = 0.0f32;
            let mut e_b = 0.0f32;
            for k in 0..BINS {
                let ma = buf_a[k].norm();
                let mb = buf_b[k].norm();
                mag_a[k] = ma;
                mag_b[k] = mb;
                log_a[k] = (ma + 1e-5).ln();
                log_b[k] = (mb + 1e-5).ln();
                e_a += ma * ma;
                e_b += mb * mb;
            }
            for k in 0..BINS {
                let lo = k.saturating_sub(ENV_RADIUS);
                let hi = (k + ENV_RADIUS).min(BINS - 1);
                let mut acc_a = 0.0f32;
                let mut acc_b = 0.0f32;
                let mut w_sum = 0.0f32;
                for m in lo..=hi {
                    let w = (ENV_RADIUS + 1 - k.abs_diff(m)) as f32;
                    acc_a += log_a[m] * w;
                    acc_b += log_b[m] * w;
                    w_sum += w;
                }
                env_a[k] = (acc_a / w_sum).exp();
                env_b[k] = (acc_b / w_sum).exp();
            }

            let mut e_m = 0.0f32;
            for k in 0..BINS {
                let ma = mag_a[k];
                let mb = mag_b[k];
                let fine_a = ma / (env_a[k] + 1e-5);
                let fine_b = mb / (env_b[k] + 1e-5);
                let env_m = env_a[k].powf(1.0 - s) * env_b[k].powf(s);
                let fine_m = fine_a * (1.0 - s) + fine_b * s;
                let geom = ma.powf(1.0 - s) * mb.powf(s);
                let mag = (fine_m * env_m) * 0.65 + geom * 0.35;
                e_m += mag * mag;

                let ua = if ma > 1e-6 {
                    buf_a[k] / ma
                } else {
                    Complex32::new(1.0, 0.0)
                };
                let ub = if mb > 1e-6 {
                    buf_b[k] / mb
                } else {
                    ua
                };
                let mix_u = ua * (1.0 - s) + ub * s;
                let norm = mix_u.norm();
                let u = if norm > 1e-5 { mix_u / norm } else { ua };
                buf_a[k] = u * mag;
            }
            let target_e = e_a * (1.0 - s) + e_b * s;
            let gain = if e_m > 1e-9 && target_e > 1e-9 {
                (target_e / e_m).sqrt().clamp(0.25, 3.0)
            } else {
                1.0
            };
            buf_a[0] = Complex32::new(buf_a[0].re * gain, 0.0);
            buf_a[BINS - 1] = Complex32::new(buf_a[BINS - 1].re * gain, 0.0);
            for k in 1..(BINS - 1) {
                let v = buf_a[k] * gain;
                buf_a[k] = v;
                buf_a[FFT_SIZE - k] = v.conj();
            }
            inv.process(&mut buf_a);
            for i in 0..FFT_SIZE {
                out[start + i][ch] += buf_a[i].re * window[i] * OLA_SCALE;
            }
        }
    }
    out.truncate(len);
    let peak = out
        .iter()
        .fold(0.0f32, |hi, f| hi.max(f[0].abs()).max(f[1].abs()));
    if peak > 1e-6 {
        let scale = 0.841_395_14 / peak;
        for f in &mut out {
            f[0] *= scale;
            f[1] *= scale;
        }
    }
    out
}

/// Morph two registered sounds in neural latent space (RAVE `.ts` if installed, else native
/// 2048-pt STFT cepstral-latent morph) and register the resulting WAV as a new project sound.
pub fn morph_project_sounds(
    dir: &Path,
    project: &mut Project,
    sound_a: &str,
    sound_b: &str,
    ratio: f64,
    evolving: bool,
    explicit_model: Option<&Path>,
) -> Result<LatentMorphResult, String> {
    let sa = project
        .sounds
        .get(sound_a)
        .ok_or_else(|| format!("no sound named {sound_a:?} in project"))?;
    let sb = project
        .sounds
        .get(sound_b)
        .ok_or_else(|| format!("no sound named {sound_b:?} in project"))?;
    let wav_a = dir.join(&sa.file);
    let wav_b = dir.join(&sb.file);

    let sound_name = unique_sound_name(project, &format!("{sound_a}_{sound_b}_morph"));
    let file_rel = format!("sounds/{sound_name}.wav");
    let out_path = dir.join(&file_rel);
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }

    let model = explicit_model
        .map(Path::to_path_buf)
        .or_else(|| discover_rave_models(Some(dir)).into_iter().next());

    let (backend, duration_s) = if let Some(ref m) = model
        && try_rave_torchscript(m, &wav_a, &wav_b, &out_path, ratio, evolving).is_ok()
    {
        let frames = crate::audio::decode_wav(&out_path, &file_rel)?;
        (
            format!(
                "RAVE TorchScript ({})",
                m.file_name().and_then(|n| n.to_str()).unwrap_or("model.ts")
            ),
            frames.len() as f64 / f64::from(SAMPLE_RATE),
        )
    } else {
        let frames_a = crate::audio::decode_wav(&wav_a, &sa.file)?;
        let frames_b = crate::audio::decode_wav(&wav_b, &sb.file)?;
        let morphed = native_latent_morph(&frames_a, &frames_b, ratio as f32, evolving);
        let spec = WavSpec {
            channels: 2,
            sample_rate: SAMPLE_RATE,
            bits_per_sample: 32,
            sample_format: SampleFormat::Float,
        };
        let mut writer =
            WavWriter::create(&out_path, spec).map_err(|e| format!("{}: {e}", out_path.display()))?;
        for f in &morphed {
            writer
                .write_sample(f[0])
                .map_err(|e| format!("{}: {e}", out_path.display()))?;
            writer
                .write_sample(f[1])
                .map_err(|e| format!("{}: {e}", out_path.display()))?;
        }
        writer
            .finalize()
            .map_err(|e| format!("{}: {e}", out_path.display()))?;
        (
            "Native 2048-pt Cepstral-Latent".into(),
            morphed.len() as f64 / f64::from(SAMPLE_RATE),
        )
    };

    project.sounds.insert(
        sound_name.clone(),
        Sound {
            file: file_rel.clone(),
            prompt: Some(format!(
                "Latent morph ({backend}): {sound_a} <-> {sound_b} ({}%{})",
                (ratio * 100.0).round() as u32,
                if evolving { ", evolving" } else { "" }
            )),
            ..Sound::default()
        },
    );

    Ok(LatentMorphResult {
        sound_name,
        file_rel,
        backend,
        duration_s,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_latent_morph_produces_normalized_finite_hybrid() {
        let n = 12_000;
        let a: Vec<Frame> = (0..n)
            .map(|i| {
                let s = (TAU * 220.0 * i as f32 / SAMPLE_RATE as f32).sin() * 0.5;
                [s, s]
            })
            .collect();
        let b: Vec<Frame> = (0..n)
            .map(|i| {
                let s = (TAU * 660.0 * i as f32 / SAMPLE_RATE as f32).sin() * 0.5;
                [s, s]
            })
            .collect();
        let out = native_latent_morph(&a, &b, 0.5, true);
        assert_eq!(out.len(), n);
        let peak = out
            .iter()
            .fold(0.0f32, |hi, f| {
                assert!(f[0].is_finite() && f[1].is_finite());
                hi.max(f[0].abs()).max(f[1].abs())
            });
        assert!(peak > 0.7 && peak < 0.9, "expected -1.5 dBFS peak, got {peak}");
    }
}
