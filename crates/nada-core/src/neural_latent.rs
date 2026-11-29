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

/// Recombine the analytic envelopes of one sound with the fine structure of
/// another (Smith, Delgutte & Oxenham, 2002, doi:10.1038/416087a).
/// Stereo is independent per channel. The result spans the shared duration.
pub fn chimaera_faces_morph(
    envelope_src: &[Frame],
    fine_src: &[Frame],
    bands: usize,
) -> Vec<Frame> {
    const SIZE: usize = 4096;
    const HOP: usize = SIZE / 2;
    let len = envelope_src.len().min(fine_src.len());
    let bands = bands.clamp(1, 64);
    let mut out = vec![[0.0; 2]; len];
    if len == 0 {
        return out;
    }

    let mut planner = FftPlanner::<f32>::new();
    let forward = planner.plan_fft_forward(SIZE);
    let inverse = planner.plan_fft_inverse(SIZE);
    let zero = Complex32::default();
    let mut scratch = vec![
        zero;
        forward
            .get_inplace_scratch_len()
            .max(inverse.get_inplace_scratch_len())
    ];
    let window: Vec<_> = (0..SIZE)
        .map(|i| (0.5 * TAU * i as f32 / SIZE as f32).sin())
        .collect();

    // Neighboring bands split each positive-frequency bin with complementary
    // raised-cosine weights. The first and last bands also cover the extremes.
    let mut filters = vec![Vec::new(); bands];
    for k in 0..=HOP {
        let hz = k as f32 * SAMPLE_RATE as f32 / SIZE as f32;
        let position = face_band_position(hz, bands);
        let lower = position as usize;
        let upper = (lower + 1).min(bands - 1);
        let weight = 0.5 - 0.5 * (0.5 * TAU * position.fract()).cos();
        let analytic = if k == 0 || k == HOP { 1.0 } else { 2.0 };
        filters[lower].push((k, analytic * (1.0 - weight)));
        if weight > 0.0 && lower != upper {
            filters[upper].push((k, analytic * weight));
        }
    }

    let mut spectrum = [vec![zero; SIZE], vec![zero; SIZE]];
    let mut analytic = [vec![zero; SIZE], vec![zero; SIZE]];
    for center in (0..len + HOP).step_by(HOP) {
        let start = center as isize - HOP as isize;
        let first = start.saturating_neg().max(0) as usize;
        let last = (len as isize - start).min(SIZE as isize) as usize;
        for ch in 0..2 {
            for (buffer, input) in spectrum.iter_mut().zip([envelope_src, fine_src]) {
                buffer.fill(zero);
                for i in first..last {
                    let sample = crate::dsp::zap(input[(start + i as isize) as usize][ch]);
                    buffer[i].re = sample.clamp(-4.0, 4.0) * window[i];
                }
                forward.process_with_scratch(buffer, &mut scratch);
            }
            for filter in filters.iter().filter(|filter| !filter.is_empty()) {
                for (signal, source) in analytic.iter_mut().zip(&spectrum) {
                    signal.fill(zero);
                    for &(k, gain) in filter {
                        signal[k] = source[k] * gain;
                    }
                    inverse.process_with_scratch(signal, &mut scratch);
                }
                let [envelope, fine] = &analytic;
                for i in first..last {
                    let carrier = fine[i].re / fine[i].norm().max(1e-5);
                    out[(start + i as isize) as usize][ch] +=
                        envelope[i].norm() * carrier * (window[i] / SIZE as f32);
                }
            }
        }
    }

    let peak = out.iter_mut().flatten().fold(0.0_f32, |peak, sample| {
        *sample = crate::dsp::zap(*sample).clamp(-64.0, 64.0);
        peak.max(sample.abs())
    });
    if peak > 1e-8 {
        let gain = 0.841_395_14 / peak;
        out.iter_mut().flatten().for_each(|sample| *sample *= gain);
    }
    out
}

/// Render up to one second of a pitched acoustic carrier for offline Chimera analysis.
/// A 48 kHz recording lends its envelope over the shared duration.
pub fn organic_acoustic_texture(sample: Option<&[Frame]>, root_note: u8) -> Vec<Frame> {
    use crate::devices::guitar::{GuitarEngine, GuitarParams, GuitarStyle, GuitarVoicing};

    let sample = sample.filter(|audio| !audio.is_empty());
    let mut guitar = GuitarEngine::new();
    let params = GuitarParams {
        style: GuitarStyle::MidwestEmo,
        voicing: GuitarVoicing::Single,
        pick_pos: 0.32,
        twang: 0.26,
        ring: 0.37,
        damping: 0.38,
        body_res: 0.84,
        decay_ms: 2200.0,
        cutoff_hz: 5200.0,
        stereo_width: 0.45,
        strum_ms: 0.0,
        grit: 0.0,
    };
    let root_note = root_note.clamp(36, 84);
    guitar.note_on_with_params(root_note, 0.0, 0.72, &params);
    // A lightly struck octave string adds the paired-string color to the wood carrier.
    if sample.is_none() {
        guitar.note_on_with_params(root_note + 12, 0.0, 0.40, &params);
    }
    let frames = SAMPLE_RATE as usize;
    let carrier: Vec<_> = (0..frames)
        .map(|i| {
            if i == frames * 3 / 4 {
                guitar.note_off(root_note);
                guitar.note_off(root_note + 12);
            }
            guitar.render_frame(&params)
        })
        .collect();
    if let Some(recording) = sample {
        return chimaera_faces_morph(recording, &carrier, 8);
    }
    let wood: Vec<_> = carrier
        .iter()
        .scan([0.0; 2], |low, frame| {
            for ch in 0..2 {
                low[ch] += 0.17 * (frame[ch] - low[ch]);
            }
            Some(*low)
        })
        .collect();
    chimaera_faces_morph(&wood, &carrier, 5)
}

pub(crate) fn face_band_position(hz: f32, bands: usize) -> f32 {
    let lo = 40.0;
    let span = (SAMPLE_RATE as f32 / (2.0 * lo)).log2();
    ((hz.max(lo) / lo).log2() / span).clamp(0.0, 1.0) * (bands - 1) as f32
}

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
        dirs.push(
            PathBuf::from(home)
                .join(".config")
                .join("nada")
                .join("models"),
        );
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

fn reserve_unique_morph_wav(
    project: &Project,
    dir: &Path,
    base: &str,
) -> Result<(String, String, PathBuf, fs::File), String> {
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
    let proj_root = dir
        .canonicalize()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    let sounds_dir = dir.join("sounds");
    if fs::symlink_metadata(&sounds_dir).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(format!(
            "refusing to write RAVE morph through symlinked sounds folder {}",
            sounds_dir.display()
        ));
    }
    fs::create_dir_all(&sounds_dir).map_err(|e| format!("{}: {e}", sounds_dir.display()))?;
    let canon_sounds = sounds_dir
        .canonicalize()
        .map_err(|e| format!("{}: {e}", sounds_dir.display()))?;
    if !canon_sounds.starts_with(&proj_root) {
        return Err(format!(
            "sounds folder resolves outside project ({})",
            sounds_dir.display()
        ));
    }
    let mut n = 1usize;
    loop {
        let cand = if n == 1 {
            base.clone()
        } else {
            format!("{base}_{n}")
        };
        n += 1;
        if project.sounds.contains_key(&cand) {
            continue;
        }
        let rel = format!("sounds/{cand}.wav");
        if project
            .sounds
            .values()
            .any(|s| Path::new(&s.file) == Path::new(&rel))
        {
            continue;
        }
        let out_path = dir.join(&rel);
        if fs::symlink_metadata(&out_path).is_ok() {
            continue;
        }
        match fs::File::create_new(&out_path) {
            Ok(file) => return Ok((cand, rel, out_path, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", out_path.display())),
        }
    }
}

fn write_mono_f32_raw(path: &Path, frames: &[Frame]) -> Result<(), String> {
    use std::io::Write;
    let file = fs::File::create_new(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut w = std::io::BufWriter::new(file);
    for f in frames {
        let mono = (0.5 * (f64::from(f[0]) + f64::from(f[1]))).clamp(-64.0, 64.0) as f32;
        w.write_all(&mono.to_le_bytes())
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    w.flush().map_err(|e| format!("{}: {e}", path.display()))
}

fn try_rave_torchscript(
    model_path: &Path,
    raw_a_f32: &Path,
    raw_b_f32: &Path,
    out_wav: &Path,
    ratio: f64,
    evolving: bool,
) -> Result<(), String> {
    // Self-contained TorchScript RAVE latent-space encoder/interpolator/decoder.
    // Inputs are pre-decoded by Nada's Rust WAV decoder (16/24/32-bit int & float32, resampled to 48 kHz)
    // as little-endian mono f32 streams; all paths travel strictly as argv arguments.
    const PY_SCRIPT: &str = r#"
import sys, wave, math
import numpy as np
import torch

model_path, raw_a_path, raw_b_path, out_path, ratio_s, evolve_s = sys.argv[1:7]
ratio = float(ratio_s)
evolving = evolve_s == "1"

a = np.fromfile(raw_a_path, dtype="<f4")
b = np.fromfile(raw_b_path, dtype="<f4")
n = max(len(a), len(b))
if n == 0:
    raise RuntimeError("Empty input audio for RAVE")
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
    y = np.atleast_2d(model.decode(z).squeeze(0).cpu().numpy().astype(np.float32))

if y.ndim != 2 or y.shape[0] not in (1, 2):
    raise RuntimeError(f"Expected mono or stereo RAVE output, got shape {y.shape}")
peak = float(np.max(np.abs(y))) if y.size else 0.0
if peak > 1e-6:
    y = y * (0.84 / peak)
pcm = np.clip(y * 32767.0, -32767, 32767).astype("<i2")
if pcm.shape[0] == 1:
    pcm = np.repeat(pcm, 2, axis=0)
with wave.open(out_path, 'wb') as w:
    w.setnchannels(2)
    w.setsampwidth(2)
    w.setframerate(48000)
    w.writeframes(pcm.T.tobytes())
"#;

    let output = Command::new("python3")
        .arg("-c")
        .arg(PY_SCRIPT)
        .arg(model_path)
        .arg(raw_a_f32)
        .arg(raw_b_f32)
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
pub fn native_latent_morph(a: &[Frame], b: &[Frame], ratio: f32, evolving: bool) -> Vec<Frame> {
    const PAD: usize = FFT_SIZE - HOP_SIZE; // 1536-sample leading & trailing COLA zero-pad
    const OLA_SCALE: f32 = 1.0 / (FFT_SIZE as f32 * 1.5);

    let len = a.len().max(b.len()).max(FFT_SIZE);
    let total_hops = ((PAD + len) / HOP_SIZE) + 1;
    let out_len = (total_hops - 1) * HOP_SIZE + FFT_SIZE;
    let mut out = vec![[0.0f32; 2]; out_len];

    let mut planner = FftPlanner::<f32>::new();
    let fwd = planner.plan_fft_forward(FFT_SIZE);
    let inv = planner.plan_fft_inverse(FFT_SIZE);
    let scratch_len = fwd
        .get_inplace_scratch_len()
        .max(inv.get_inplace_scratch_len());
    let mut scratch = vec![Complex32::new(0.0, 0.0); scratch_len];

    let mut window = [0.0f32; FFT_SIZE];
    for (i, w) in window.iter_mut().enumerate() {
        *w = 0.5 - 0.5 * (TAU * i as f32 / FFT_SIZE as f32).cos();
    }

    let mut fft_buf = vec![Complex32::new(0.0, 0.0); FFT_SIZE];
    let mut spec_a = [
        vec![Complex32::new(0.0, 0.0); BINS],
        vec![Complex32::new(0.0, 0.0); BINS],
    ];
    let mut spec_b = [
        vec![Complex32::new(0.0, 0.0); BINS],
        vec![Complex32::new(0.0, 0.0); BINS],
    ];
    let mut out_spec = [
        vec![Complex32::new(0.0, 0.0); BINS],
        vec![Complex32::new(0.0, 0.0); BINS],
    ];
    let mut mag_a = [vec![0.0f32; BINS], vec![0.0f32; BINS]];
    let mut mag_b = [vec![0.0f32; BINS], vec![0.0f32; BINS]];
    let mut log_a = vec![0.0f32; BINS];
    let mut log_b = vec![0.0f32; BINS];
    let mut env_a = vec![0.0f32; BINS];
    let mut env_b = vec![0.0f32; BINS];

    let ratio = if ratio.is_finite() { ratio } else { 0.5 }.clamp(0.0, 1.0);
    let mut gain_smooth = 1.0f32;

    for hop in 0..total_hops {
        let start = hop * HOP_SIZE;
        let s = if evolving {
            let center = start + FFT_SIZE / 2;
            let u = ((center as f32 - PAD as f32) / len.max(1) as f32).clamp(0.0, 1.0);
            ((0.5 - 0.5 * (TAU * u).cos()) * ratio).clamp(0.0, 1.0)
        } else {
            ratio
        };

        // 1. Two packed forward FFTs: (a_L + i*b_L) and (a_R + i*b_R).
        let mut e_a = [0.0f32; 2];
        let mut e_b = [0.0f32; 2];
        for ch in 0..2 {
            for i in 0..FFT_SIZE {
                let p = start + i;
                let clean_s = |x: f32| {
                    if x.is_finite() {
                        x.clamp(-64.0, 64.0)
                    } else {
                        0.0
                    }
                };
                let (sa, sb) = if p >= PAD && p < PAD + len {
                    let src = p - PAD;
                    (
                        a.get(src).map_or(0.0, |f| clean_s(f[ch])),
                        b.get(src).map_or(0.0, |f| clean_s(f[ch])),
                    )
                } else {
                    (0.0, 0.0)
                };
                let w = window[i];
                fft_buf[i] = Complex32::new(sa * w, sb * w);
            }
            fwd.process_with_scratch(&mut fft_buf, &mut scratch);

            let z0 = fft_buf[0];
            spec_a[ch][0] = Complex32::new(z0.re, 0.0);
            spec_b[ch][0] = Complex32::new(z0.im, 0.0);
            let z_nyq = fft_buf[BINS - 1];
            spec_a[ch][BINS - 1] = Complex32::new(z_nyq.re, 0.0);
            spec_b[ch][BINS - 1] = Complex32::new(z_nyq.im, 0.0);
            for k in 1..(BINS - 1) {
                let zk = fft_buf[k];
                let znk = fft_buf[FFT_SIZE - k];
                spec_a[ch][k] = Complex32::new(0.5 * (zk.re + znk.re), 0.5 * (zk.im - znk.im));
                spec_b[ch][k] = Complex32::new(0.5 * (zk.im + znk.im), 0.5 * (znk.re - zk.re));
            }

            let mut ea = 0.0f32;
            let mut eb = 0.0f32;
            for k in 0..BINS {
                let ma = spec_a[ch][k].norm();
                let mb = spec_b[ch][k].norm();
                mag_a[ch][k] = ma;
                mag_b[ch][k] = mb;
                ea += ma * ma;
                eb += mb * mb;
            }
            e_a[ch] = ea;
            e_b[ch] = eb;
        }

        // 2. Adaptive log-floor + log-scaled envelope (excluding DC bin 0) + clamped cepstral fine morph.
        let mut e_m = 0.0f32;
        for ch in 0..2 {
            let a_rms = (e_a[ch] / BINS as f32).sqrt();
            let b_rms = (e_b[ch] / BINS as f32).sqrt();
            let a_floor = (a_rms * 0.002).max(1e-4);
            let b_floor = (b_rms * 0.002).max(1e-4);

            for k in 0..BINS {
                log_a[k] = (mag_a[ch][k] + a_floor).ln();
                log_b[k] = (mag_b[ch][k] + b_floor).ln();
            }

            env_a[0] = log_a[0];
            env_b[0] = log_b[0];
            for k in 1..BINS {
                let r = (4 + (k / 32)).min(20);
                let lo = k.saturating_sub(r).max(1);
                let hi = (k + r).min(BINS - 1);
                let mut acc_a = 0.0f32;
                let mut acc_b = 0.0f32;
                let mut w_sum = 0.0f32;
                for m in lo..=hi {
                    let w = (r + 1 - k.abs_diff(m)) as f32;
                    acc_a += log_a[m] * w;
                    acc_b += log_b[m] * w;
                    w_sum += w;
                }
                let inv_w = 1.0 / w_sum;
                env_a[k] = acc_a * inv_w;
                env_b[k] = acc_b * inv_w;
            }

            let dc_re = spec_a[ch][0].re * (1.0 - s) + spec_b[ch][0].re * s;
            out_spec[ch][0] = Complex32::new(dc_re, 0.0);
            e_m += dc_re * dc_re;

            for k in 1..BINS {
                let ma = mag_a[ch][k];
                let mb = mag_b[ch][k];
                let log_fine_a = (log_a[k] - env_a[k]).clamp(-4.0, 1.8);
                let log_fine_b = (log_b[k] - env_b[k]).clamp(-4.0, 1.8);
                let log_env_m = env_a[k] * (1.0 - s) + env_b[k] * s;
                let fine_m = log_fine_a.exp() * (1.0 - s) + log_fine_b.exp() * s;
                let xfer = fine_m * log_env_m.exp();
                let geom = if ma > 1e-7 && mb > 1e-7 {
                    (ma.ln() * (1.0 - s) + mb.ln() * s).exp()
                } else {
                    0.0
                };
                let mag = xfer * 0.65 + geom * 0.35;
                e_m += mag * mag;

                let spec = match (ma > 1e-6, mb > 1e-6) {
                    (true, true) => {
                        let ua = spec_a[ch][k] / ma;
                        let ub = spec_b[ch][k] / mb;
                        let mix_u = ua * (1.0 - s) + ub * s;
                        let norm = mix_u.norm();
                        let u = if norm > 1e-5 {
                            mix_u / norm
                        } else if s <= 0.5 {
                            ua
                        } else {
                            ub
                        };
                        u * mag
                    }
                    (true, false) => (spec_a[ch][k] / ma) * mag,
                    (false, true) => (spec_b[ch][k] / mb) * mag,
                    (false, false) => Complex32::new(0.0, 0.0),
                };
                out_spec[ch][k] = if k == BINS - 1 {
                    Complex32::new(spec.re, 0.0)
                } else {
                    spec
                };
            }
        }

        // 3. Stereo-linked hop-smoothed loudness conservation.
        let total_e_a = e_a[0] + e_a[1];
        let total_e_b = e_b[0] + e_b[1];
        let target_e = total_e_a * (1.0 - s) + total_e_b * s;
        let raw_gain = if e_m > 1e-9 && target_e > 1e-9 {
            (target_e / e_m).sqrt().clamp(0.25, 3.0)
        } else {
            0.0
        };
        gain_smooth += 0.25 * (raw_gain - gain_smooth);
        let gain = gain_smooth;

        // 4. One packed inverse FFT for both L and R.
        fft_buf[0] = Complex32::new(out_spec[0][0].re * gain, out_spec[1][0].re * gain);
        fft_buf[BINS - 1] = Complex32::new(
            out_spec[0][BINS - 1].re * gain,
            out_spec[1][BINS - 1].re * gain,
        );
        for k in 1..(BINS - 1) {
            let l = out_spec[0][k] * gain;
            let r = out_spec[1][k] * gain;
            fft_buf[k] = Complex32::new(l.re - r.im, l.im + r.re);
            fft_buf[FFT_SIZE - k] = Complex32::new(l.re + r.im, -l.im + r.re);
        }
        inv.process_with_scratch(&mut fft_buf, &mut scratch);
        for i in 0..FFT_SIZE {
            let scale = window[i] * OLA_SCALE;
            let c = fft_buf[i];
            out[start + i][0] += c.re * scale;
            out[start + i][1] += c.im * scale;
        }
    }

    let mut trimmed = out[PAD..PAD + len].to_vec();
    let peak = trimmed
        .iter()
        .fold(0.0f32, |hi, f| hi.max(f[0].abs()).max(f[1].abs()));
    if peak > 1e-6 {
        let scale = 0.841_395_14 / peak;
        for f in &mut trimmed {
            f[0] *= scale;
            f[1] *= scale;
        }
    }
    trimmed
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
    let ratio = if ratio.is_finite() { ratio } else { 0.5 }.clamp(0.0, 1.0);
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

    let (sound_name, file_rel, out_path, reserved_file) =
        reserve_unique_morph_wav(project, dir, &format!("{sound_a}_{sound_b}_morph"))?;

    let model = explicit_model
        .map(Path::to_path_buf)
        .or_else(|| discover_rave_models(Some(dir)).into_iter().next());

    let write_res = (|| -> Result<(String, f64), String> {
        let frames_a = crate::audio::decode_wav(&wav_a, &sa.file)?;
        let frames_b = crate::audio::decode_wav(&wav_b, &sb.file)?;
        if let Some(ref m) = model {
            let stage_dir = crate::export::create_exclusive_staging_dir(
                out_path.parent().unwrap_or(dir),
                "nada-rave-tmp",
            )?;
            let raw_a = stage_dir.join("in_a.f32");
            let raw_b = stage_dir.join("in_b.f32");
            let staged_rave = stage_dir.join("rave.wav");
            let stage_attempt = (|| -> Result<Vec<Frame>, String> {
                write_mono_f32_raw(&raw_a, &frames_a)?;
                write_mono_f32_raw(&raw_b, &frames_b)?;
                try_rave_torchscript(m, &raw_a, &raw_b, &staged_rave, ratio, evolving)?;
                crate::audio::decode_wav(&staged_rave, &file_rel)
            })();
            match stage_attempt {
                Ok(frames) => {
                    drop(reserved_file);
                    let ren = fs::rename(&staged_rave, &out_path)
                        .map_err(|e| format!("{}: {e}", out_path.display()));
                    let _ = fs::remove_dir_all(&stage_dir);
                    ren?;
                    return Ok((
                        format!(
                            "RAVE TorchScript ({})",
                            m.file_name().and_then(|n| n.to_str()).unwrap_or("model.ts")
                        ),
                        frames.len() as f64 / f64::from(SAMPLE_RATE),
                    ));
                }
                Err(err) => {
                    let _ = fs::remove_dir_all(&stage_dir);
                    if explicit_model.is_some() {
                        return Err(err);
                    }
                }
            }
        }
        let morphed = native_latent_morph(&frames_a, &frames_b, ratio as f32, evolving);
        let spec = WavSpec {
            channels: 2,
            sample_rate: SAMPLE_RATE,
            bits_per_sample: 32,
            sample_format: SampleFormat::Float,
        };
        let mut writer = WavWriter::new(std::io::BufWriter::new(reserved_file), spec)
            .map_err(|e| format!("{}: {e}", out_path.display()))?;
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
        Ok((
            "Native 2048-pt Cepstral-Latent".into(),
            morphed.len() as f64 / f64::from(SAMPLE_RATE),
        ))
    })();
    let (backend, duration_s) = match write_res {
        Ok(done) => done,
        Err(err) => {
            let _ = fs::remove_file(&out_path);
            return Err(err);
        }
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
    fn faces_have_distinct_band_counts_and_a_normalized_finite_peak() {
        let (envelope, fine): (Vec<_>, Vec<_>) = (0..7000)
            .map(|i| {
                let t = TAU * i as f32 / SAMPLE_RATE as f32;
                let low = (220.0 * t).sin();
                let upper = (2200.0 * t).sin();
                let pulse = 0.5 + 0.45 * (15.0 * t).sin();
                (
                    [low * pulse + upper * (1.0 - pulse), f32::NAN],
                    [low + upper; 2],
                )
            })
            .unzip();
        let two = chimaera_faces_morph(&envelope, &fine, 2);
        let eight = chimaera_faces_morph(&envelope, &fine, 8);
        for take in [&two, &eight] {
            assert_eq!(take.len(), envelope.len());
            assert!(take.iter().all(|f| f[0].is_finite() && f[1] == 0.0));
            let peak = take.iter().map(|f| f[0].abs()).fold(0.0, f32::max);
            assert!((peak - 0.841_395_14).abs() < 1e-6);
        }
        let difference: f32 = two
            .iter()
            .zip(eight)
            .map(|(a, b)| (a[0] - b[0]).abs())
            .sum();
        assert!(difference > 50.0, "{difference}");
        assert!(chimaera_faces_morph(&[], &fine, 64).is_empty());
    }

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
        let peak = out.iter().fold(0.0f32, |hi, f| {
            assert!(f[0].is_finite() && f[1].is_finite());
            hi.max(f[0].abs()).max(f[1].abs())
        });
        assert!(
            peak > 0.7 && peak < 0.9,
            "expected -1.5 dBFS peak, got {peak}"
        );

        #[cfg(unix)]
        {
            let uniq = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let proj_dir = std::env::temp_dir().join(format!("nada-rave-proj-{uniq}"));
            let ext_dir = std::env::temp_dir().join(format!("nada-rave-ext-{uniq}"));
            fs::create_dir_all(&proj_dir).unwrap();
            fs::create_dir_all(&ext_dir).unwrap();
            std::os::unix::fs::symlink(&ext_dir, proj_dir.join("sounds")).unwrap();
            let proj = Project::default();
            let err = reserve_unique_morph_wav(&proj, &proj_dir, "hybrid").unwrap_err();
            assert!(err.contains("symlinked sounds folder"), "unexpected: {err}");
            assert!(fs::read_dir(&ext_dir).unwrap().next().is_none());
            let _ = fs::remove_dir_all(&proj_dir);
            let _ = fs::remove_dir_all(&ext_dir);
        }
    }
}
