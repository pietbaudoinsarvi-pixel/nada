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

fn canonicalize_target(path: &Path) -> PathBuf {
    let full = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    if let Ok(canon) = full.canonicalize() {
        return canon;
    }
    let mut resolved = PathBuf::new();
    for comp in full.components() {
        match comp {
            std::path::Component::Prefix(_) | std::path::Component::RootDir => {
                resolved.push(comp.as_os_str());
            }
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if let Ok(canon) = resolved.canonicalize() {
                    resolved = canon;
                }
                resolved.pop();
            }
            std::path::Component::Normal(name) => {
                resolved.push(name);
                if let Ok(canon) = resolved.canonicalize() {
                    resolved = canon;
                }
            }
        }
    }
    resolved
}

/// Resolve parent directory symlinks and `..` without following a leaf symlink on `path.file_name()`,
/// so writing/renaming onto a symlink located inside `sounds/` or `.nada/` is also caught.
fn canonicalize_parent_only(path: &Path) -> PathBuf {
    let full = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    if let (Some(parent), Some(name)) = (full.parent(), full.file_name()) {
        return canonicalize_target(parent).join(name);
    }
    canonicalize_target(&full)
}

/// Create a brand-new empty staging directory inside `parent_dir` using atomic `fs::create_dir`
/// (retrying on `AlreadyExists`), so temporary WAV/MP3 staging files never overwrite pre-existing
/// files or symlinks on disk.
pub fn create_exclusive_staging_dir(parent_dir: &Path, prefix: &str) -> Result<PathBuf, String> {
    static STAGE_SEQ: AtomicU64 = AtomicU64::new(0);
    let base = if parent_dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent_dir
    };
    fs::create_dir_all(base).map_err(|e| format!("{}: {e}", base.display()))?;
    loop {
        let seq = STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = base.join(format!(".{prefix}-{}-{seq}", std::process::id()));
        match fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", candidate.display())),
        }
    }
}

/// Refuse any export destination that would overwrite `project.toml`, `.nada/*` history/chat
/// files, `sounds/*` project media (including symlinks inside `sounds/`), or any source audio
/// file referenced in either the active session, `extra_protected` paths, or the saved
/// `project.toml` on disk.
pub fn ensure_safe_export_target(session: &Session, output_path: &Path) -> Result<(), String> {
    ensure_safe_export_target_with_extra(session, output_path, &[])
}

/// Like [`ensure_safe_export_target`], plus additional protected source paths (e.g. from an
/// in-memory Studio `Document` or unkept `PendingChange`).
pub fn ensure_safe_export_target_with_extra(
    session: &Session,
    output_path: &Path,
    extra_protected: &[PathBuf],
) -> Result<(), String> {
    validate_output_path(output_path)?;
    let proj_dir = session
        .dir()
        .canonicalize()
        .unwrap_or_else(|_| session.dir().to_path_buf());
    let target = canonicalize_target(output_path);
    let link_loc = canonicalize_parent_only(output_path);
    let raw_project_file = proj_dir.join(crate::PROJECT_FILE);
    let canon_project_file = canonicalize_target(&raw_project_file);
    let canon_nada_dir = canonicalize_target(&proj_dir.join(".nada"));
    let raw_nada_dir = proj_dir.join(".nada");
    let canon_sounds_dir = canonicalize_target(&proj_dir.join("sounds"));
    let raw_sounds_dir = proj_dir.join("sounds");

    let hits = |prot: &Path| -> bool {
        target == prot || target.starts_with(prot) || link_loc == prot || link_loc.starts_with(prot)
    };

    if hits(&canon_project_file)
        || hits(&raw_project_file)
        || output_path
            .file_name()
            .is_some_and(|n| n == crate::PROJECT_FILE)
    {
        return Err(format!(
            "refusing to overwrite project file {}",
            output_path.display()
        ));
    }
    if hits(&canon_nada_dir)
        || hits(&raw_nada_dir)
        || output_path.components().any(|c| c.as_os_str() == ".nada")
    {
        return Err(format!(
            "refusing to export inside project history store {}",
            output_path.display()
        ));
    }
    if hits(&canon_sounds_dir) || hits(&raw_sounds_dir) {
        return Err(format!(
            "refusing to export inside project sounds directory {}",
            output_path.display()
        ));
    }
    for (sound_name, sound) in &session.project.sounds {
        let joined = proj_dir.join(&sound.file);
        if hits(&canonicalize_target(&joined)) || hits(&canonicalize_parent_only(&joined)) {
            return Err(format!(
                "refusing to overwrite project source sound {sound_name:?} ({})",
                output_path.display()
            ));
        }
    }
    for extra in extra_protected {
        if hits(&canonicalize_target(extra)) || hits(&canonicalize_parent_only(extra)) {
            return Err(format!(
                "refusing to overwrite active project source sound ({})",
                output_path.display()
            ));
        }
    }
    // Also protect every source WAV referenced by ANY `.nada/*.toml` snapshot (including
    // truncated redo branches!) so Undo + commit + export in one turn never overwrites a recording!
    if let Ok(entries) = fs::read_dir(&raw_nada_dir) {
        for entry in entries.flatten() {
            let snap_path = entry.path();
            if snap_path.extension().and_then(|e| e.to_str()) != Some("toml") {
                continue;
            }
            if let Ok(snap_text) = fs::read_to_string(&snap_path)
                && let Ok(snap_val) = toml::from_str::<toml::Value>(&snap_text)
                && let Some(sounds_tbl) = snap_val.get("sounds").and_then(toml::Value::as_table)
            {
                for (sound_name, snd_entry) in sounds_tbl {
                    if let Some(file_str) = snd_entry.get("file").and_then(toml::Value::as_str)
                        && !file_str.is_empty()
                    {
                        let joined = proj_dir.join(file_str);
                        if hits(&canonicalize_target(&joined))
                            || hits(&canonicalize_parent_only(&joined))
                        {
                            return Err(format!(
                                "refusing to overwrite project history source sound {sound_name:?} ({})",
                                output_path.display()
                            ));
                        }
                    }
                }
            }
        }
    }
    if let Ok(disk_text) = fs::read_to_string(&canon_project_file) {
        if let Ok(val) = toml::from_str::<toml::Value>(&disk_text) {
            if let Some(sounds_tbl) = val.get("sounds").and_then(toml::Value::as_table) {
                for (sound_name, entry) in sounds_tbl {
                    if let Some(file_str) = entry.get("file").and_then(toml::Value::as_str)
                        && !file_str.is_empty()
                    {
                        let joined = proj_dir.join(file_str);
                        if hits(&canonicalize_target(&joined))
                            || hits(&canonicalize_parent_only(&joined))
                        {
                            return Err(format!(
                                "refusing to overwrite saved project source sound {sound_name:?} ({})",
                                output_path.display()
                            ));
                        }
                    }
                }
            }
        } else {
            // Even if `project.toml` on disk currently has a syntax error, protect every existing
            // file inside the project directory AND every `file = "..."` / `file = '...'` literal!
            if (target.starts_with(&proj_dir) && target.symlink_metadata().is_ok())
                || (link_loc.starts_with(&proj_dir) && link_loc.symlink_metadata().is_ok())
            {
                return Err(format!(
                    "refusing to overwrite existing project file while project.toml has syntax errors ({})",
                    output_path.display()
                ));
            }
            for quote in ['"', '\''] {
                let mut rest = disk_text.as_str();
                while let Some(idx) = rest.find("file") {
                    rest = &rest[idx + 4..];
                    let trimmed = rest.trim_start();
                    if let Some(after_eq) = trimmed.strip_prefix('=') {
                        let after_eq = after_eq.trim_start();
                        if let Some(inner) = after_eq.strip_prefix(quote)
                            && let Some((val_str, tail)) = inner.split_once(quote)
                        {
                            if !val_str.is_empty() {
                                let joined = proj_dir.join(val_str);
                                if hits(&canonicalize_target(&joined))
                                    || hits(&canonicalize_parent_only(&joined))
                                {
                                    return Err(format!(
                                        "refusing to overwrite saved project source sound ({})",
                                        output_path.display()
                                    ));
                                }
                            }
                            rest = tail;
                        }
                    }
                }
            }
        }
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
    progress: Option<&mut dyn FnMut(f32)>,
) -> Result<ExportResult, String> {
    export_wav_with_extra(session, output_path, options, progress, &[])
}

/// Like [`export_wav`], plus additional protected source paths checked before writing.
pub fn export_wav_with_extra(
    session: &Session,
    output_path: &Path,
    options: &ExportOptions,
    mut progress: Option<&mut dyn FnMut(f32)>,
    extra_protected: &[PathBuf],
) -> Result<ExportResult, String> {
    validate_options(options)?;
    ensure_safe_export_target_with_extra(session, output_path, extra_protected)?;
    let mut engine = session.engine(options.track.as_deref())?;
    let start_frame = options.start_beats.map_or(0, |b| engine.frames_at(b));
    let body_end = options
        .end_beats
        .map_or_else(|| engine.arrangement_end(), |b| engine.frames_at(b));
    if body_end < start_frame {
        return Err("export end is before start".into());
    }
    const RIFF_PCM_BYTE_LIMIT: u64 = u32::MAX as u64 - 128;
    let bytes_per_out_frame = match options.bit_depth {
        BitDepth::Int16 => 4u64,
        BitDepth::Int24 => 6u64,
        BitDepth::Float32 => 8u64,
    };
    let max_out_frames = RIFF_PCM_BYTE_LIMIT / bytes_per_out_frame;
    let max_src_frames = ((u128::from(max_out_frames) * u128::from(SAMPLE_RATE))
        / u128::from(options.sample_rate))
    .saturating_sub(64) as u64;
    const MAX_CORE_FRAMES: u64 = (u32::MAX as u64 - 128) / 8;
    let max_wav_frames = max_src_frames.min(MAX_CORE_FRAMES);
    let max_preroll = engine
        .arrangement_end()
        .saturating_add(600 * u64::from(SAMPLE_RATE));
    if start_frame > max_preroll || start_frame > MAX_CORE_FRAMES || body_end > MAX_CORE_FRAMES {
        return Err("export range exceeds maximum allowed timeline span".into());
    }
    if options.end_beats.is_some() {
        engine.set_range_end(body_end);
    }
    let body_frames = body_end - start_frame;
    let fixed_tail = match options.tail_mode {
        TailMode::Fixed(secs) => (f64::from(secs) * f64::from(SAMPLE_RATE)).round() as u64,
        TailMode::Auto => 0,
    };
    let planned_frames = body_frames
        .checked_add(fixed_tail)
        .filter(|&n| n <= max_wav_frames)
        .ok_or_else(|| "export duration exceeds maximum standard stereo WAV length".to_string())?;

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
            let max_tail = (AUTO_TAIL_MAX_SECONDS * u64::from(SAMPLE_RATE))
                .min(max_wav_frames.saturating_sub(body_frames));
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

    report(&mut progress, 0.84);

    // Resample first if target rate differs from 48 kHz, then measure sample peak & 4x polyphase
    // true-peak on `final_frames` and normalize to `target_db` so 96 kHz exports never overshoot!
    let mut final_frames = if options.sample_rate == SAMPLE_RATE {
        rendered
    } else {
        resample_frames(&rendered, SAMPLE_RATE, options.sample_rate)?
    };
    if (final_frames.len() as u64)
        .checked_mul(bytes_per_out_frame)
        .is_none_or(|b| b > RIFF_PCM_BYTE_LIMIT)
    {
        return Err("export duration exceeds maximum standard stereo WAV length".into());
    }

    let mut peak = 0.0f64;
    let mut tp = TruePeakMeter::new();
    for frame in &final_frames {
        let f = [f64::from(frame[0]), f64::from(frame[1])];
        peak = peak.max(f[0].abs()).max(f[1].abs());
        tp.add_frame(f);
    }
    let mut true_peak = tp.finish().max(peak);

    if let Some(target_db) = options.normalize_peak_db
        && true_peak > 0.0
    {
        let scale = 10.0f64.powf(f64::from(target_db) / 20.0) / true_peak;
        let scale_f32 = scale as f32;
        for frame in &mut final_frames {
            frame[0] *= scale_f32;
            frame[1] *= scale_f32;
        }
        peak *= scale;
        true_peak *= scale;
    }
    report(&mut progress, 0.92);

    // Write WAV atomically via temp file + sync + pre-rename target re-check + rename.
    write_wav_atomic(
        session,
        extra_protected,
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

/// Pick a non-existing default export path inside `dir` (`default_name`, then `<stem>-2.<ext>`,
/// `<stem>-3.<ext>`, … or `<name>-2`, `<name>-3`, … for directories like `"stems"`), using
/// `symlink_metadata` so dangling symlinks are never overwritten either.
pub fn unique_export_path(dir: &Path, default_name: &str) -> PathBuf {
    let base = dir.join(default_name);
    if fs::symlink_metadata(&base).is_err() {
        return base;
    }
    let stem = base
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("export");
    let ext = base.extension().and_then(|s| s.to_str());
    for n in 2u64.. {
        let candidate = match ext {
            Some(ext) if !ext.is_empty() => dir.join(format!("{stem}-{n}.{ext}")),
            _ => dir.join(format!("{stem}-{n}")),
        };
        if fs::symlink_metadata(&candidate).is_err() {
            return candidate;
        }
    }
    unreachable!()
}

/// Atomically publish `staged_file` to the first unused default name in `dir` (`default_name`,
/// `<stem>-2.<ext>`, …) via `hard_link` so concurrent or repeated unnamed exports never clobber
/// an existing file.
pub fn publish_unique_export_file(
    session: &Session,
    staged_file: &Path,
    dir: &Path,
    default_name: &str,
    extra_protected: &[PathBuf],
) -> Result<PathBuf, String> {
    let base = dir.join(default_name);
    let stem = base
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("export");
    let ext = base.extension().and_then(|s| s.to_str());
    for n in 1u64.. {
        let candidate = if n == 1 {
            base.clone()
        } else {
            match ext {
                Some(ext) if !ext.is_empty() => dir.join(format!("{stem}-{n}.{ext}")),
                _ => dir.join(format!("{stem}-{n}")),
            }
        };
        if fs::symlink_metadata(&candidate).is_ok() {
            continue;
        }
        ensure_safe_export_target_with_extra(session, &candidate, extra_protected)?;
        match fs::hard_link(staged_file, &candidate) {
            Ok(()) => return Ok(candidate),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => {
                // Fallback for filesystems without hard links (FAT32, exFAT, network shares):
                // atomically reserve `candidate` with `create_new` (`O_CREAT | O_EXCL`) so we
                // never clobber an existing file or follow a symlink, then copy & sync.
                match fs::File::create_new(&candidate) {
                    Ok(mut dst) => {
                        let copy_res = (|| -> std::io::Result<()> {
                            let mut src = fs::File::open(staged_file)?;
                            std::io::copy(&mut src, &mut dst)?;
                            dst.sync_all()
                        })();
                        match copy_res {
                            Ok(()) => return Ok(candidate),
                            Err(err) => {
                                drop(dst);
                                let _ = fs::remove_file(&candidate);
                                return Err(format!("{}: {err}", candidate.display()));
                            }
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => return Err(format!("{}: {e}", candidate.display())),
                }
            }
        }
    }
    unreachable!()
}

/// Atomically reserve and create the first unused default directory in `dir` (`default_name`,
/// `<default_name>-2`, …) via `fs::create_dir` so repeated unnamed stem exports never overwrite
/// an existing stems directory.
pub fn create_unique_export_dir(
    session: &Session,
    dir: &Path,
    default_name: &str,
    extra_protected: &[PathBuf],
) -> Result<PathBuf, String> {
    for n in 1u64.. {
        let candidate = if n == 1 {
            dir.join(default_name)
        } else {
            dir.join(format!("{default_name}-{n}"))
        };
        if fs::symlink_metadata(&candidate).is_ok() {
            continue;
        }
        ensure_safe_export_target_with_extra(
            session,
            &candidate.join("__stem_probe__.wav"),
            extra_protected,
        )?;
        match fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", candidate.display())),
        }
    }
    unreachable!()
}

/// Export every track in `session.project.order` as `<track_name>.wav` inside `output_dir`.
pub fn export_all_stems(
    session: &Session,
    output_dir: &Path,
    options: &ExportOptions,
    progress: Option<&mut dyn FnMut(f32)>,
) -> Result<Vec<ExportResult>, String> {
    export_all_stems_with_extra(session, output_dir, options, progress, &[])
}

/// Like [`export_all_stems`], plus additional protected source paths checked on every stem.
pub fn export_all_stems_with_extra(
    session: &Session,
    output_dir: &Path,
    options: &ExportOptions,
    mut progress: Option<&mut dyn FnMut(f32)>,
    extra_protected: &[PathBuf],
) -> Result<Vec<ExportResult>, String> {
    validate_options(options)?;
    if output_dir.as_os_str().is_empty() {
        return Err("invalid stem export directory".into());
    }
    ensure_safe_export_target_with_extra(
        session,
        &output_dir.join("__stem_probe__.wav"),
        extra_protected,
    )?;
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
        let res = export_wav_with_extra(
            session,
            &stem_path,
            &stem_opts,
            if has_progress {
                Some(&mut sub_cb)
            } else {
                None
            },
            extra_protected,
        )?;
        results.push(res);
    }
    Ok(results)
}

fn write_wav_atomic(
    session: &Session,
    extra_protected: &[PathBuf],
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
    if let Err(e) = ensure_safe_export_target_with_extra(session, dest, extra_protected) {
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
                    (res.true_peak_db - f64::from(target_db)).abs() < 0.06
                        && res.peak_dbfs <= f64::from(target_db) + 0.06,
                    "true_peak_db={} peak_dbfs={} vs target={target_db}",
                    res.true_peak_db,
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

        // Protect project.toml, .nada/*, and source WAVs in [sounds] from accidental overwrite!
        let proj_dir = TempDir::new();
        crate::new_project(&proj_dir.0).unwrap();
        let sounds_dir = proj_dir.0.join("sounds");
        fs::create_dir_all(&sounds_dir).unwrap();
        let src_wav = sounds_dir.join("vocal_take.wav");
        export_wav(
            &empty,
            &src_wav,
            &ExportOptions {
                end_beats: Some(0.5),
                ..ExportOptions::default()
            },
            None,
        )
        .unwrap();
        let mut p = crate::load(&proj_dir.0).unwrap();
        p.sounds.insert(
            "vox".into(),
            crate::project::Sound {
                file: "sounds/vocal_take.wav".into(),
                ..Default::default()
            },
        );
        crate::commit_model(&proj_dir.0, &p).unwrap();
        let guarded = Session::open(&proj_dir.0).unwrap();
        assert!(
            export_wav(
                &guarded,
                &proj_dir.0.join("project.toml"),
                &ExportOptions::default(),
                None
            )
            .is_err()
        );
        assert!(
            export_wav(
                &guarded,
                &proj_dir.0.join(".nada/snap.wav"),
                &ExportOptions::default(),
                None
            )
            .is_err()
        );
        assert!(export_wav(&guarded, &src_wav, &ExportOptions::default(), None).is_err());
        // Even if an audible draft removes `vox` from `[sounds]`, the saved WAV on disk stays protected!
        let draft = Session::from_text(&proj_dir.0, "tempo_bpm = 120\n").unwrap();
        assert!(export_wav(&draft, &src_wav, &ExportOptions::default(), None).is_err());
        assert!(
            export_wav(
                &draft,
                &proj_dir.0.join("missing_dir/../sounds/vocal_take.wav"),
                &ExportOptions::default(),
                None
            )
            .is_err()
        );
        assert!(
            export_all_stems(
                &draft,
                &proj_dir.0.join(".nada/stems"),
                &ExportOptions::default(),
                None
            )
            .is_err()
        );
        // Huge out-of-range start_beats fails immediately before preroll.
        assert!(
            export_wav(
                &empty,
                &out_dir.0.join("far.wav"),
                &ExportOptions {
                    start_beats: Some(1e9),
                    end_beats: Some(1e9 + 1.0),
                    ..ExportOptions::default()
                },
                None,
            )
            .is_err()
        );
    }

    #[test]
    fn bounded_range_export_silences_post_range_notes_during_auto_tail() {
        let dir = TempDir::new();
        let toml = r#"
tempo_bpm = 120
order = ["lead"]
[tracks.lead.instrument]
kind = "synth"
params = { attack_ms = 2, release_ms = 80 }
[tracks.lead.automation]
gain_db = [[0, 0.0], [40, -6.0]]
[[tracks.lead.clips]]
kind = "notes"
start_beats = 0
length_beats = 8
notes = """
0 C4 0.25 0.5
4.25 C5 1.5 1.0
"""
"#;
        let session = Session::from_text(&dir.0, toml).unwrap();
        let out = dir.0.join("loop.wav");
        let res = export_wav(
            &session,
            &out,
            &ExportOptions {
                bit_depth: BitDepth::Float32,
                start_beats: Some(0.0),
                end_beats: Some(4.0),
                tail_mode: TailMode::Auto,
                ..ExportOptions::default()
            },
            None,
        )
        .unwrap();
        assert!(
            res.frames < 48_000 * 4,
            "post-range automation prevented auto-tail trim: frames={}",
            res.frames
        );
        let samples: Vec<f32> = WavReader::open(&out)
            .unwrap()
            .into_samples::<f32>()
            .map(|s| s.unwrap())
            .collect();
        // Beat 4.25 at 120 BPM is stereo sample index 204_000 (frame 102_000); any samples past
        // that point must be near-silent, never containing the loud note scheduled at beat 4.25!
        let post_peak = samples
            .iter()
            .skip(204_000)
            .map(|s| s.abs())
            .fold(0.0f32, f32::max);
        assert!(
            post_peak < 1e-3,
            "post-loop note bled into range export (frames={}, post_peak={post_peak})",
            res.frames
        );
    }

    #[test]
    fn solo_excludes_extreme_float_wav_without_nan_and_unique_exports_never_clobber() {
        let dir = TempDir::new();
        let sounds_dir = dir.0.join("sounds");
        fs::create_dir_all(&sounds_dir).unwrap();
        let huge_wav = sounds_dir.join("huge.wav");
        {
            let spec = WavSpec {
                channels: 2,
                sample_rate: 48_000,
                bits_per_sample: 32,
                sample_format: SampleFormat::Float,
            };
            let mut writer = WavWriter::create(&huge_wav, spec).unwrap();
            for _ in 0..4_800 {
                writer.write_sample(1e38_f32).unwrap();
                writer.write_sample(-1e38_f32).unwrap();
            }
            writer.finalize().unwrap();
        }
        let toml = r#"
tempo_bpm = 120
field_gravity = 0.65
order = ["huge", "clean"]

[sounds.huge]
file = "sounds/huge.wav"

[tracks.huge]
gain_db = 24.0
[[tracks.huge.clips]]
kind = "audio"
sound = "huge"
start_beats = 0
length_beats = 1
gain_db = 24.0

[tracks.clean]
solo = true
[tracks.clean.instrument]
kind = "synth"
[[tracks.clean.clips]]
kind = "notes"
start_beats = 0
length_beats = 1
notes = "0 A4 0.5 0.8"
"#;
        let session = Session::from_text(&dir.0, toml).unwrap();
        let mut engine = session.engine(None).unwrap();
        let mut buf = vec![[0.0f32; 2]; 8_192];
        engine.render(&mut buf);
        let mut max_abs = 0.0f32;
        for frame in &buf {
            assert!(
                frame[0].is_finite() && frame[1].is_finite(),
                "non-finite sample from soloed mix: {frame:?}"
            );
            max_abs = max_abs.max(frame[0].abs()).max(frame[1].abs());
        }
        assert!(
            max_abs > 1e-3 && max_abs < 4.0,
            "unexpected solo peak {max_abs}"
        );

        // Repeated unnamed exports create `mix-24bit.wav`, `mix-24bit-2.wav` and `stems`, `stems-2`
        // without clobbering earlier files.
        let stage = create_exclusive_staging_dir(&dir.0, "stage-test").unwrap();
        let staged = stage.join("render.wav");
        fs::write(&staged, b"first-mix").unwrap();
        let p1 =
            publish_unique_export_file(&session, &staged, &dir.0, "mix-24bit.wav", &[]).unwrap();
        let staged2 = stage.join("render2.wav");
        fs::write(&staged2, b"second-mix").unwrap();
        let p2 =
            publish_unique_export_file(&session, &staged2, &dir.0, "mix-24bit.wav", &[]).unwrap();
        let _ = fs::remove_dir_all(&stage);
        assert_eq!(p1, dir.0.join("mix-24bit.wav"));
        assert_eq!(p2, dir.0.join("mix-24bit-2.wav"));
        assert_eq!(fs::read(&p1).unwrap(), b"first-mix");
        assert_eq!(fs::read(&p2).unwrap(), b"second-mix");

        let s1 = create_unique_export_dir(&session, &dir.0, "stems", &[]).unwrap();
        let s2 = create_unique_export_dir(&session, &dir.0, "stems", &[]).unwrap();
        assert_eq!(s1, dir.0.join("stems"));
        assert_eq!(s2, dir.0.join("stems-2"));

        // History protection: a WAV referenced in an earlier `.nada/` revision stays protected
        // even after a later commit removes its `[sounds]` registration, so Undo stays valid!
        let hist_dir = TempDir::new();
        crate::new_project(&hist_dir.0).unwrap();
        let media_dir = hist_dir.0.join("media");
        fs::create_dir_all(&media_dir).unwrap();
        let take_wav = media_dir.join("take.wav");
        fs::copy(&huge_wav, &take_wav).unwrap();
        crate::commit(&hist_dir.0, "[sounds.take]\nfile = \"media/take.wav\"\n").unwrap();
        crate::commit(&hist_dir.0, "tempo_bpm = 120\n").unwrap();
        let post_remove_sess = Session::open(&hist_dir.0).unwrap();
        assert!(
            ensure_safe_export_target(&post_remove_sess, &take_wav).is_err(),
            "WAV still referenced by Undo history must not be overwritten by export"
        );

        // Even after Undo + a new commit truncates the redo branch in `.nada/head`, `take.wav`
        // referenced by the truncated `.nada/*.toml` snapshot MUST stay protected from overwrite!
        let branch_dir = TempDir::new();
        crate::new_project(&branch_dir.0).unwrap();
        let branch_media = branch_dir.0.join("media");
        fs::create_dir_all(&branch_media).unwrap();
        let branch_take = branch_media.join("take.wav");
        fs::copy(&huge_wav, &branch_take).unwrap();
        crate::commit(&branch_dir.0, "[sounds.take]\nfile = \"media/take.wav\"\n").unwrap();
        crate::undo(&branch_dir.0).unwrap();
        crate::commit(&branch_dir.0, "tempo_bpm = 132\n").unwrap();
        let truncated_sess = Session::open(&branch_dir.0).unwrap();
        assert!(
            ensure_safe_export_target(&truncated_sess, &branch_take).is_err(),
            "WAV from truncated redo snapshot must remain protected"
        );
    }
}
