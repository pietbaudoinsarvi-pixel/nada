//! Reusable offline audio export with bit-depth dither, sample-rate conversion,
//! peak normalization, tail detection, stem batch export, and atomic file writes.
use crate::{Frame, SAMPLE_RATE, Session, audio::resample_frames, measure::TruePeakMeter};
use hound::{SampleFormat, WavSpec, WavWriter};
use std::{
    fs::{self, File},
    io::BufWriter,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

const BLOCK: usize = 1024;
const AUTO_TAIL_MAX_SECONDS: u64 = 30;
const QUIET_THRESHOLD: f32 = 1e-4; // -80 dBFS

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BitDepth {
    Float32,
    Int24,
    Int16,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TailMode {
    /// Render a fixed tail duration in seconds after the arrangement end.
    Fixed(f32),
    /// Render until voices/automation finish and output stays below -80 dBFS
    /// for the engine's `tail_quiet_frames` (capped at 30 seconds).
    Auto,
}

#[derive(Clone, Debug)]
pub struct ExportOptions {
    pub bit_depth: BitDepth,
    /// Target output sample rate: 44100, 48000, or 96000 Hz.
    pub sample_rate: u32,
    pub start_beats: Option<f64>,
    pub end_beats: Option<f64>,
    pub tail_mode: TailMode,
    /// Optional peak normalization target in dBFS (e.g. `-1.0`).
    pub normalize_peak_db: Option<f32>,
    /// `None` renders the full stereo mix; `Some(name)` isolates a single track stem.
    pub track: Option<String>,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            bit_depth: BitDepth::Int24,
            sample_rate: SAMPLE_RATE,
            start_beats: None,
            end_beats: None,
            tail_mode: TailMode::Fixed(2.0),
            normalize_peak_db: None,
            track: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ExportResult {
    pub path: PathBuf,
    pub frames: u64,
    pub sample_rate: u32,
    pub bit_depth: BitDepth,
    pub peak_dbfs: f64,
    pub true_peak_db: f64,
}

fn validate_options(options: &ExportOptions) -> Result<(), String> {
    if !matches!(options.sample_rate, 44_100 | 48_000 | 96_000) {
        return Err(format!(
            "unsupported export sample rate {} Hz (supported: 44100, 48000, 96000)",
            options.sample_rate
        ));
    }
    if let Some(start) = options.start_beats
        && (!start.is_finite() || start < 0.0)
    {
        return Err("start_beats must be finite and >= 0".into());
    }
    if let Some(end) = options.end_beats
        && (!end.is_finite() || end < 0.0)
    {
        return Err("end_beats must be finite and >= 0".into());
    }
    if let (Some(start), Some(end)) = (options.start_beats, options.end_beats)
        && end < start
    {
        return Err("end_beats must be >= start_beats".into());
    }
    if let TailMode::Fixed(secs) = options.tail_mode
        && (!secs.is_finite() || secs < 0.0 || secs > 600.0)
    {
        return Err("fixed tail seconds must be finite in 0..=600".into());
    }
    if let Some(db) = options.normalize_peak_db
        && (!db.is_finite() || !(-60.0..=0.0).contains(&db))
    {
        return Err("normalize_peak_db must be finite in -60..=0 dB".into());
    }
    Ok(())
}

fn validate_output_path(output_path: &Path) -> Result<(), String> {
    if output_path.as_os_str().is_empty() || output_path.file_name().is_none() {
        return Err(format!(
            "invalid export file path: {:?}",
            output_path.display()
        ));
    }
    if output_path.is_dir() {
        return Err(format!(
            "{}: export path is an existing directory",
            output_path.display()
        ));
    }
    Ok(())
}

/// Deterministic xorshift64 PRNG for triangular TPDF dither.
struct TpdfRng(u64);
impl TpdfRng {
    fn new() -> Self {
        Self(0x9E37_79B9_7F4A_7C15)
    }
    #[inline]
    fn uniform_half(&mut self) -> f64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        // Map top 53 bits to [-0.5, 0.5).
        ((x >> 11) as f64) * (1.0 / (1u64 << 53) as f64) - 0.5
    }
    #[inline]
    fn tpdf(&mut self) -> f64 {
        self.uniform_half() + self.uniform_half()
    }
}

/// Render a session (mix or single track stem) to a stereo WAV file atomically.
pub fn export_wav(
    session: &Session,
    output_path: &Path,
    options: &ExportOptions,
    mut progress: Option<&mut dyn FnMut(f32)>,
) -> Result<ExportResult, String> {
    validate_options(options)?;
    validate_output_path(output_path)?;
    let mut engine = session.engine(options.track.as_deref())?;
    let start_frame = options.start_beats.map_or(0, |b| engine.frames_at(b));
    let body_end = options
        .end_beats
        .map_or_else(|| engine.arrangement_end(), |b| engine.frames_at(b));
    if body_end < start_frame {
        return Err("export end is before start".into());
    }

    let report = |p: &mut Option<&mut dyn FnMut(f32)>, value: f32| {
        if let Some(cb) = p.as_deref_mut() {
            cb(value.clamp(0.0, 1.0));
        }
    };
    report(&mut progress, 0.0);

    // Pre-roll to start_frame so reverbs, delays and automation reach accurate state.
    let mut scratch = [[0.0f32; 2]; BLOCK];
    while engine.position() < start_frame {
        let count = (start_frame - engine.position()).min(BLOCK as u64) as usize;
        engine.render(&mut scratch[..count]);
    }

    let body_frames = body_end - start_frame;
    let fixed_tail = match options.tail_mode {
        TailMode::Fixed(secs) => (f64::from(secs) * f64::from(SAMPLE_RATE)).round() as u64,
        TailMode::Auto => 0,
    };
    const MAX_WAV_FRAMES: u64 = (u32::MAX as u64 - 68) / 8;
    let planned_frames = body_frames
        .checked_add(fixed_tail)
        .filter(|&n| n <= MAX_WAV_FRAMES)
        .ok_or_else(|| "export duration exceeds maximum standard stereo WAV length".to_string())?;
    let estimated_total = planned_frames.max(1);
    let mut rendered: Vec<Frame> = Vec::new();
    rendered
        .try_reserve(planned_frames as usize)
        .map_err(|e| format!("unable to allocate export buffer: {e}"))?;

    // Render main body.
    while engine.position() < body_end {
        let count = (body_end - engine.position()).min(BLOCK as u64) as usize;
        engine.render(&mut scratch[..count]);
        rendered.extend_from_slice(&scratch[..count]);
        report(
            &mut progress,
            0.8 * (rendered.len() as f32 / estimated_total as f32).min(1.0),
        );
    }

    // Render tail.
    match options.tail_mode {
        TailMode::Fixed(_) => {
            let mut left = fixed_tail;
            while left > 0 {
                let count = left.min(BLOCK as u64) as usize;
                engine.render(&mut scratch[..count]);
                rendered.extend_from_slice(&scratch[..count]);
                left -= count as u64;
                report(
                    &mut progress,
                    0.8 * (rendered.len() as f32 / estimated_total as f32).min(1.0),
                );
            }
        }
        TailMode::Auto => {
            let quiet_needed = engine.tail_quiet_frames();
            let max_tail = AUTO_TAIL_MAX_SECONDS * u64::from(SAMPLE_RATE);
            let mut tail_done = 0u64;
            let mut quiet_run = 0u64;
            while tail_done < max_tail {
                let count = (max_tail - tail_done).min(BLOCK as u64) as usize;
                engine.render(&mut scratch[..count]);
                for &f in &scratch[..count] {
                    if f[0].abs().max(f[1].abs()) <= QUIET_THRESHOLD {
                        quiet_run += 1;
                    } else {
                        quiet_run = 0;
                    }
                }
                rendered.extend_from_slice(&scratch[..count]);
                tail_done += count as u64;
                if !engine.tail_pending() && quiet_run >= quiet_needed {
                    // Trim trailing silence beyond a short 25 ms fade-out pad.
                    let keep_pad = (SAMPLE_RATE / 40) as usize;
                    let trim = (quiet_run as usize).saturating_sub(keep_pad);
                    let min_len = body_frames as usize;
                    let new_len = rendered.len().saturating_sub(trim).max(min_len);
                    rendered.truncate(new_len);
                    break;
                }
            }
        }
    }

    // Optional peak normalization.
    if let Some(target_db) = options.normalize_peak_db {
        let peak = rendered
            .iter()
            .flatten()
            .map(|x| x.abs())
            .fold(0.0f32, f32::max);
        if peak > 0.0 {
            let scale = 10.0f32.powf(target_db / 20.0) / peak;
            for frame in &mut rendered {
                frame[0] *= scale;
                frame[1] *= scale;
            }
        }
    }

    // Measure peak & 4x true-peak at 48 kHz before resampling.
    let mut peak = 0.0f64;
    let mut tp = TruePeakMeter::new();
    for frame in &rendered {
        let f = [f64::from(frame[0]), f64::from(frame[1])];
        peak = peak.max(f[0].abs()).max(f[1].abs());
        tp.add_frame(f);
    }
    let true_peak = tp.finish();
    report(&mut progress, 0.85);

    // Resample if target rate differs from 48 kHz.
    let final_frames = if options.sample_rate == SAMPLE_RATE {
        rendered
    } else {
        resample_frames(&rendered, SAMPLE_RATE, options.sample_rate)?
    };
    report(&mut progress, 0.92);

    // Write WAV atomically via temp file + sync + rename.
    write_wav_atomic(
        output_path,
        &final_frames,
        options.sample_rate,
        options.bit_depth,
    )?;
    report(&mut progress, 1.0);

    Ok(ExportResult {
        path: output_path.to_path_buf(),
        frames: final_frames.len() as u64,
        sample_rate: options.sample_rate,
        bit_depth: options.bit_depth,
        peak_dbfs: 20.0 * peak.log10(),
        true_peak_db: 20.0 * true_peak.log10(),
    })
}

/// Export every track in `session.project.order` as `<track_name>.wav` inside `output_dir`.
pub fn export_all_stems(
    session: &Session,
    output_dir: &Path,
    options: &ExportOptions,
    mut progress: Option<&mut dyn FnMut(f32)>,
) -> Result<Vec<ExportResult>, String> {
    validate_options(options)?;
    fs::create_dir_all(output_dir).map_err(|e| format!("{}: {e}", output_dir.display()))?;
    let total = session.project.order.len();
    if total == 0 {
        if let Some(cb) = progress.as_deref_mut() {
            cb(1.0);
        }
        return Ok(Vec::new());
    }
    let mut results = Vec::with_capacity(total);
    let has_progress = progress.is_some();
    for (idx, track_name) in session.project.order.iter().enumerate() {
        let mut stem_opts = options.clone();
        stem_opts.track = Some(track_name.clone());
        let stem_path = output_dir.join(format!("{track_name}.wav"));
        let mut sub_cb = |p: f32| {
            if let Some(cb) = progress.as_deref_mut() {
                cb(((idx as f32 + p) / total as f32).clamp(0.0, 1.0));
            }
        };
        let res = export_wav(
            session,
            &stem_path,
            &stem_opts,
            if has_progress {
                Some(&mut sub_cb)
            } else {
                None
            },
        )?;
        results.push(res);
    }
    Ok(results)
}

fn write_wav_atomic(
    dest: &Path,
    frames: &[Frame],
    sample_rate: u32,
    bit_depth: BitDepth,
) -> Result<(), String> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let file_name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("export.wav");
    let dir = dest.parent().unwrap_or_else(|| Path::new("."));
    let tmp = loop {
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = dir.join(format!(
            ".{file_name}.nada-{}-{seq}.tmp",
            std::process::id()
        ));
        match File::create_new(&candidate) {
            Ok(file) => break (candidate, file),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", candidate.display())),
        }
    };
    let (tmp_path, file) = tmp;
    let write_res = (|| -> Result<(), String> {
        let spec = match bit_depth {
            BitDepth::Float32 => WavSpec {
                channels: 2,
                sample_rate,
                bits_per_sample: 32,
                sample_format: SampleFormat::Float,
            },
            BitDepth::Int24 => WavSpec {
                channels: 2,
                sample_rate,
                bits_per_sample: 24,
                sample_format: SampleFormat::Int,
            },
            BitDepth::Int16 => WavSpec {
                channels: 2,
                sample_rate,
                bits_per_sample: 16,
                sample_format: SampleFormat::Int,
            },
        };
        let mut writer =
            WavWriter::new(BufWriter::new(file), spec).map_err(|e| format!("WAV header: {e}"))?;
        let mut rng = TpdfRng::new();
        match bit_depth {
            BitDepth::Float32 => {
                for frame in frames {
                    for &s in frame {
                        writer
                            .write_sample(if s.is_finite() { s } else { 0.0 })
                            .map_err(|e| format!("WAV write: {e}"))?;
                    }
                }
            }
            BitDepth::Int24 => {
                const SCALE: f64 = 8_388_607.0;
                for frame in frames {
                    for &s in frame {
                        let clean = if s.is_finite() { f64::from(s) } else { 0.0 };
                        let dithered = (clean * SCALE + rng.tpdf())
                            .round()
                            .clamp(-8_388_608.0, 8_388_607.0)
                            as i32;
                        writer
                            .write_sample(dithered)
                            .map_err(|e| format!("WAV write: {e}"))?;
                    }
                }
            }
            BitDepth::Int16 => {
                const SCALE: f64 = 32_767.0;
                for frame in frames {
                    for &s in frame {
                        let clean = if s.is_finite() { f64::from(s) } else { 0.0 };
                        let dithered = (clean * SCALE + rng.tpdf())
                            .round()
                            .clamp(-32_768.0, 32_767.0)
                            as i16;
                        writer
                            .write_sample(dithered)
                            .map_err(|e| format!("WAV write: {e}"))?;
                    }
                }
            }
        }
        writer
            .finalize()
            .map_err(|e| format!("WAV finalize: {e}"))?;
        let sync_file = fs::OpenOptions::new()
            .write(true)
            .open(&tmp_path)
            .map_err(|e| format!("WAV sync open: {e}"))?;
        sync_file.sync_all().map_err(|e| format!("WAV sync: {e}"))?;
        Ok(())
    })();

    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }
    if let Err(e) = fs::rename(&tmp_path, dest) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("{}: {e}", dest.display()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use hound::WavReader;
    use std::sync::atomic::AtomicUsize;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new() -> Self {
            static SEQ: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "nada-export-{}-{}",
                std::process::id(),
                SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn export_wav_supports_depths_rates_dither_normalize_atomic_write_and_stems() {
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/first");
        let session = Session::open(&example).unwrap();
        let out_dir = TempDir::new();

        for (name, depth, rate, norm) in [
            ("mix_16_441.wav", BitDepth::Int16, 44_100, Some(-1.0)),
            ("mix_24_48.wav", BitDepth::Int24, 48_000, None),
            ("mix_f32_48.wav", BitDepth::Float32, 48_000, Some(-3.0)),
        ] {
            let dest = out_dir.0.join(name);
            let mut ticks = Vec::new();
            let mut cb = |p: f32| ticks.push(p);
            let opts = ExportOptions {
                bit_depth: depth,
                sample_rate: rate,
                start_beats: Some(0.0),
                end_beats: Some(2.0),
                tail_mode: TailMode::Fixed(0.25),
                normalize_peak_db: norm,
                track: None,
            };
            let res = export_wav(&session, &dest, &opts, Some(&mut cb)).unwrap();
            assert_eq!(res.sample_rate, rate);
            assert_eq!(res.bit_depth, depth);
            assert!(res.frames > 0);
            assert!(*ticks.first().unwrap() == 0.0 && *ticks.last().unwrap() == 1.0);
            if let Some(target_db) = norm {
                assert!(
                    (res.peak_dbfs - f64::from(target_db)).abs() < 0.05,
                    "peak_dbfs={} vs target={target_db}",
                    res.peak_dbfs
                );
            }
            let reader = WavReader::open(&dest).unwrap();
            let spec = reader.spec();
            assert_eq!(spec.channels, 2);
            assert_eq!(spec.sample_rate, rate);
            match depth {
                BitDepth::Int16 => {
                    assert_eq!(
                        (spec.sample_format, spec.bits_per_sample),
                        (SampleFormat::Int, 16)
                    );
                }
                BitDepth::Int24 => {
                    assert_eq!(
                        (spec.sample_format, spec.bits_per_sample),
                        (SampleFormat::Int, 24)
                    );
                }
                BitDepth::Float32 => {
                    assert_eq!(
                        (spec.sample_format, spec.bits_per_sample),
                        (SampleFormat::Float, 32)
                    );
                }
            }
            assert_eq!(reader.duration() as u64, res.frames);
        }

        // Verify no leftover .tmp files in output dir (atomic write).
        for entry in fs::read_dir(&out_dir.0).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            assert!(!name.ends_with(".tmp"), "leftover tmp file: {name}");
        }

        // Verify export_all_stems writes one WAV per track cleanly.
        let stems_dir = out_dir.0.join("stems");
        let stem_opts = ExportOptions {
            bit_depth: BitDepth::Int16,
            sample_rate: 48_000,
            start_beats: Some(0.0),
            end_beats: Some(0.5),
            tail_mode: TailMode::Fixed(0.05),
            normalize_peak_db: None,
            track: None,
        };
        let stems = export_all_stems(&session, &stems_dir, &stem_opts, None).unwrap();
        assert_eq!(stems.len(), session.project.order.len());
        for (res, name) in stems.iter().zip(&session.project.order) {
            assert_eq!(res.path, stems_dir.join(format!("{name}.wav")));
            assert!(res.path.is_file());
        }

        // Verify TailMode::Auto stops cleanly after a short synth arrangement settles.
        let short_toml = r#"
tempo_bpm = 120
order = ["lead"]
[tracks.lead.instrument]
kind = "synth"
params = { attack_ms = 2, release_ms = 80 }
[[tracks.lead.clips]]
kind = "notes"
start_beats = 0
length_beats = 0.5
notes = "0 C4 0.4 0.8"
"#;
        let short_session = Session::from_text(&out_dir.0, short_toml).unwrap();
        let auto_dest = out_dir.0.join("auto_lead.wav");
        let auto_opts = ExportOptions {
            bit_depth: BitDepth::Float32,
            sample_rate: 48_000,
            start_beats: None,
            end_beats: None,
            tail_mode: TailMode::Auto,
            normalize_peak_db: None,
            track: None,
        };
        let auto_res = export_wav(&short_session, &auto_dest, &auto_opts, None).unwrap();
        assert!(
            auto_res.frames >= 12_000 && auto_res.frames < 48_000 * 2,
            "auto tail frames={}",
            auto_res.frames
        );
    }

    #[test]
    fn export_handles_empty_projects_and_rejects_invalid_paths_cleanly() {
        let out_dir = TempDir::new();
        let empty = Session::from_text(&out_dir.0, "tempo_bpm = 120\n").unwrap();

        // Zero-length Fixed(0.0) across all supported sample rates & normalization.
        for rate in [44_100, 48_000, 96_000] {
            let dest = out_dir.0.join(format!("empty_{rate}.wav"));
            let opts = ExportOptions {
                bit_depth: BitDepth::Int16,
                sample_rate: rate,
                start_beats: None,
                end_beats: None,
                tail_mode: TailMode::Fixed(0.0),
                normalize_peak_db: Some(-1.0),
                track: None,
            };
            let res = export_wav(&empty, &dest, &opts, None).unwrap();
            assert_eq!(res.frames, 0);
            assert!(dest.is_file());
        }

        // Empty project with TailMode::Auto completes cleanly without panic.
        let auto_dest = out_dir.0.join("empty_auto.wav");
        let auto_res = export_wav(
            &empty,
            &auto_dest,
            &ExportOptions {
                tail_mode: TailMode::Auto,
                ..ExportOptions::default()
            },
            None,
        )
        .unwrap();
        assert!(auto_res.frames <= 48_000);
        assert!(auto_dest.is_file());

        // Empty project stem export returns empty Vec without panic.
        let stems = export_all_stems(
            &empty,
            &out_dir.0.join("empty_stems"),
            &ExportOptions::default(),
            None,
        )
        .unwrap();
        assert!(stems.is_empty());

        // Invalid output paths fail cleanly before rendering.
        assert!(export_wav(&empty, Path::new(""), &ExportOptions::default(), None).is_err());
        assert!(export_wav(&empty, &out_dir.0, &ExportOptions::default(), None).is_err());
        assert!(
            export_wav(
                &empty,
                &out_dir.0.join("huge.wav"),
                &ExportOptions {
                    end_beats: Some(1e12),
                    ..ExportOptions::default()
                },
                None,
            )
            .is_err()
        );
    }
}
