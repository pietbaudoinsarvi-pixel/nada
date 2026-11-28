//! Stereo spectral painting, image sonification and phase-preserving audio edits.

use crate::Frame;
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::collections::VecDeque;
use std::f32::consts::{PI, TAU};
use std::sync::{Arc, OnceLock};

pub const RATE: f32 = crate::SAMPLE_RATE as f32;
pub const FFT_SIZE: usize = 2048;
pub const HOP_SIZE: usize = 512;
pub const BANDS: usize = 256;
pub const DEFAULT_MIN_HZ: f32 = 36.0;
pub const DEFAULT_MAX_HZ: f32 = 16_000.0;

const BINS: usize = FFT_SIZE / 2 + 1;
const BIN_HZ: f32 = RATE / FFT_SIZE as f32;
const FADE_FRAMES: usize = crate::SAMPLE_RATE as usize / 50;
const PEAK_LEVEL: f32 = 0.841_395_14; // -1.5 dBFS
const SILENCE: f32 = 1e-6;
const OBSIDIAN: [u8; 3] = [0x11, 0x0e, 0x0b];

type StereoBin = [Complex32; 2];

/// Convert a fractional row to hertz. Row 0 is the highest frequency.
pub fn row_to_hz(row: f32, rows: usize, min_hz: f32, max_hz: f32) -> f32 {
    y_norm_to_hz(row / rows.saturating_sub(1).max(1) as f32, min_hz, max_hz)
}

/// Map top (0) to max_hz and bottom (1) to min_hz on a logarithmic axis.
pub fn y_norm_to_hz(y_norm: f32, min_hz: f32, max_hz: f32) -> f32 {
    let (min_hz, max_hz) = frequency_range(min_hz, max_hz);
    let y = bounded(y_norm, 0.0, 1.0, 0.0);
    match y {
        0.0 => max_hz,
        1.0 => min_hz,
        _ => max_hz * (min_hz / max_hz).powf(y),
    }
}

/// Map hertz to a normalized canvas coordinate, with high frequencies at the top.
pub fn hz_to_y_norm(hz: f32, min_hz: f32, max_hz: f32) -> f32 {
    let (min_hz, max_hz) = frequency_range(min_hz, max_hz);
    let hz = bounded(hz, min_hz, max_hz, min_hz);
    (max_hz / hz).ln() / (max_hz / min_hz).ln()
}

fn bounded(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_nan() {
        fallback
    } else {
        value.clamp(min, max)
    }
}

fn frequency_range(min_hz: f32, max_hz: f32) -> (f32, f32) {
    let min_hz = bounded(min_hz, 1.0, RATE / 2.0 - 1.0, DEFAULT_MIN_HZ);
    let max_hz =
        bounded(max_hz, min_hz + 1.0, RATE / 2.0, DEFAULT_MAX_HZ).clamp(min_hz + 1.0, RATE / 2.0);
    (min_hz, max_hz)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpectralCell {
    pub energy: f32,
    pub pan: f32,
    pub purity: f32,
    pub tint: [f32; 3],
}

impl Default for SpectralCell {
    fn default() -> Self {
        Self {
            energy: 0.0,
            pan: 0.0,
            purity: 1.0,
            tint: [0.84, 0.65, 0.34],
        }
    }
}

impl SpectralCell {
    fn mix(self, other: Self, fraction: f32) -> Self {
        let energy = mix(self.energy, other.energy, fraction);
        let color_fraction = if energy > 0.0 {
            (other.energy * fraction / energy).min(1.0)
        } else {
            fraction
        };
        Self {
            energy,
            pan: mix(self.pan, other.pan, color_fraction),
            purity: mix(self.purity, other.purity, color_fraction),
            tint: std::array::from_fn(|i| mix(self.tint[i], other.tint[i], color_fraction)),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ImageImportOptions {
    pub min_hz: f32,
    pub max_hz: f32,
    pub contrast_gamma: f32,
    pub black_floor: f32,
    pub stereo_color_spread: f32,
    pub harmonic_bloom: f32,
}

impl Default for ImageImportOptions {
    fn default() -> Self {
        Self {
            min_hz: DEFAULT_MIN_HZ,
            max_hz: 14_000.0,
            contrast_gamma: 1.7,
            black_floor: 0.06,
            stereo_color_spread: 0.85,
            harmonic_bloom: 0.35,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum EmotionalMode {
    #[default]
    Lush,
    Organic,
    Atmospheric,
    Crystalline,
}

#[derive(Clone, Copy, Debug)]
pub struct SynthSettings {
    pub mode: EmotionalMode,
    pub warmth: f32,
    pub shimmer: f32,
    pub stereo_width: f32,
    pub fgla_iters: usize,
}

impl Default for SynthSettings {
    fn default() -> Self {
        Self {
            mode: EmotionalMode::Lush,
            warmth: 0.65,
            shimmer: 0.25,
            stereo_width: 1.0,
            fgla_iters: 24,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BrushTool {
    #[default]
    Paint,
    Harmonic,
    Shimmer,
    Erase,
    Smear,
    Warp,
}

#[derive(Clone, Copy, Debug)]
pub struct BrushParams {
    pub tool: BrushTool,
    /// Radius as a fraction of canvas duration, clamped to 0.002..=0.15.
    pub radius_x: f32,
    /// Radius as a fraction of the logarithmic axis, clamped to 0.005..=0.25.
    pub radius_y: f32,
    pub strength: f32,
    pub softness: f32,
    pub pan: f32,
    pub purity: f32,
    pub tint: [f32; 3],
    pub harmonics: u8,
}

impl Default for BrushParams {
    fn default() -> Self {
        let color = SpectralCell::default();
        Self {
            tool: BrushTool::Paint,
            radius_x: 0.015,
            radius_y: 0.009,
            strength: 0.7,
            softness: 0.65,
            pan: color.pan,
            purity: color.purity,
            tint: color.tint,
            harmonics: 5,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SpectralPalette {
    #[default]
    MoltenGold,
    TrueColor,
    Aurora,
}

#[derive(Clone, Copy, PartialEq)]
struct AudioEdit {
    mask: f32,
    gain: f32,
    added: f32,
}

impl Default for AudioEdit {
    fn default() -> Self {
        Self {
            mask: 0.0,
            gain: 1.0,
            added: 0.0,
        }
    }
}

/// The imported complex stereo STFT and the edit weights on its log-frequency grid.
#[derive(Clone)]
pub struct OriginalAudioRef {
    spectra: Arc<Vec<StereoBin>>,
    edits: Vec<Arc<[AudioEdit; BANDS]>>,
    scale: f32,
}

impl OriginalAudioRef {
    /// Returns 0 for untouched cells and up to 1 for fully edited cells.
    pub fn edit_mask(&self, col: usize, row: usize) -> Option<f32> {
        Some(self.edits.get(col)?.get(row)?.mask)
    }

    fn is_edited(&self) -> bool {
        self.edits
            .iter()
            .any(|column| column.iter().any(|edit| edit.mask > 0.0))
    }
}

/// A stereo, log-frequency spectrogram with copy-on-write time columns.
#[derive(Clone)]
pub struct SpectralCanvas {
    columns: Vec<Arc<[SpectralCell; BANDS]>>,
    frequency: Arc<FrequencyMap>,
    num_frames: usize,
    original: Option<OriginalAudioRef>,
}

impl SpectralCanvas {
    /// A silent canvas from 1 to 60 seconds long.
    pub fn blank(duration_s: f32) -> Self {
        let (frames, cols) = duration_shape(duration_s);
        Self::empty(frames, cols, DEFAULT_MIN_HZ, DEFAULT_MAX_HZ)
    }

    /// Analyze stereo 48 kHz frames using the default log-frequency limits.
    pub fn from_audio(frames: &[Frame]) -> Self {
        Self::from_audio_with_range(frames, DEFAULT_MIN_HZ, DEFAULT_MAX_HZ)
    }

    /// Analyze stereo 48 kHz frames with custom limits for the editable grid.
    /// Source frequencies outside those limits are still available for reconstruction.
    pub fn from_audio_with_range(frames: &[Frame], min_hz: f32, max_hz: f32) -> Self {
        let mut canvas = Self::empty(
            frames.len(),
            frames.len().div_ceil(HOP_SIZE),
            min_hz,
            max_hz,
        );
        let mut stft = Stft::new();
        let mut spectra = vec![StereoBin::default(); canvas.cols() * BINS];
        for (col, spectrum) in spectra.as_chunks_mut::<BINS>().0.iter_mut().enumerate() {
            stft.analyze(frames, col, spectrum);
        }
        let scale = spectra
            .iter()
            .map(|bin| bin[0].norm().hypot(bin[1].norm()))
            .fold(SILENCE, f32::max);
        for (column, spectrum) in canvas.columns.iter_mut().zip(spectra.as_chunks::<BINS>().0) {
            *column = Arc::new(std::array::from_fn(|row| {
                let taps = &canvas.frequency.by_row[row];
                let mut powers = [0.0; 2];
                let mut total_weight = 0.0;
                for tap in taps {
                    for (power, value) in powers.iter_mut().zip(spectrum[tap.index]) {
                        *power += tap.weight * (value.norm() / scale).powi(2);
                    }
                    total_weight += tap.weight;
                }
                let total_power = powers[0] + powers[1];
                SpectralCell {
                    energy: (total_power / total_weight).sqrt().min(1.0),
                    pan: if total_power > 0.0 {
                        (powers[1] - powers[0]) / total_power
                    } else {
                        0.0
                    },
                    purity: 0.85,
                    ..SpectralCell::default()
                }
            }));
        }
        let edit = Arc::new([AudioEdit::default(); BANDS]);
        canvas.original = Some(OriginalAudioRef {
            spectra: Arc::new(spectra),
            edits: vec![edit; canvas.cols()],
            scale,
        });
        canvas
    }

    /// Import row-major, unpremultiplied RGBA8 pixels. Invalid dimensions or
    /// byte counts yield a silent canvas.
    pub fn from_rgba_image(
        width: usize,
        height: usize,
        rgba: &[u8],
        duration_s: f32,
        options: &ImageImportOptions,
    ) -> Self {
        let (frames, cols) = duration_shape(duration_s);
        let mut canvas = Self::empty(frames, cols, options.min_hz, options.max_hz);
        if width == 0
            || height == 0
            || width.checked_mul(height).and_then(|n| n.checked_mul(4)) != Some(rgba.len())
        {
            return canvas;
        }
        let xs = resampling_weights(width, canvas.cols());
        let ys = resampling_weights(height, BANDS);
        let gamma = bounded(options.contrast_gamma, 0.1, 8.0, 1.7);
        let floor = bounded(options.black_floor, 0.0, 1.0, 0.06);
        let spread = bounded(options.stereo_color_spread, 0.0, 1.0, 0.85);
        let bloom = bounded(options.harmonic_bloom, 0.0, 1.0, 0.35);
        for (column, x_weights) in canvas.columns.iter_mut().zip(&xs) {
            let cells = std::array::from_fn(|row| {
                let ([r, g, b], alpha) = resample_pixel(width, rgba, x_weights, &ys[row]);
                let luma = (0.2126 * r + 0.7152 * g + 0.0722 * b) * alpha;
                let energy = if luma <= floor || floor >= 1.0 {
                    0.0
                } else {
                    let knee = ((luma - floor) / 0.08).min(1.0);
                    ((luma - floor) / (1.0 - floor)).powf(gamma) * knee * knee * (3.0 - 2.0 * knee)
                };
                SpectralCell {
                    energy: energy.min(1.0),
                    pan: (r - b) * spread,
                    purity: 0.25 + 0.75 * saturation([r, g, b]),
                    tint: [r, g, b],
                }
            });
            *column = Arc::new(bloom_harmonics(cells, &canvas.frequency, bloom));
        }
        canvas
    }

    pub fn cols(&self) -> usize {
        self.columns.len()
    }

    pub fn rows(&self) -> usize {
        BANDS
    }

    pub fn min_hz(&self) -> f32 {
        self.frequency.min_hz
    }

    pub fn max_hz(&self) -> f32 {
        self.frequency.max_hz
    }

    pub fn num_frames(&self) -> usize {
        self.num_frames
    }

    pub fn cell(&self, col: usize, row: usize) -> Option<SpectralCell> {
        self.columns.get(col)?.get(row).copied()
    }

    pub fn original_audio_ref(&self) -> Option<&OriginalAudioRef> {
        self.original.as_ref()
    }

    fn empty(num_frames: usize, cols: usize, min_hz: f32, max_hz: f32) -> Self {
        let blank = Arc::new([SpectralCell::default(); BANDS]);
        Self {
            columns: vec![blank; cols.max(1)],
            frequency: Arc::new(FrequencyMap::new(min_hz, max_hz)),
            num_frames,
            original: None,
        }
    }

    fn sample_column(&self, x: f32, row: usize) -> SpectralCell {
        let col = x.clamp(0.0, 1.0) * (self.cols() - 1) as f32;
        let start = col as usize;
        self.columns[start][row].mix(self.columns[col.ceil() as usize][row], col.fract())
    }

    fn sample(&self, x: f32, y: f32) -> SpectralCell {
        if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
            return SpectralCell::default();
        }
        let row = y * (BANDS - 1) as f32;
        self.sample_column(x, row as usize)
            .mix(self.sample_column(x, row.ceil() as usize), row.fract())
    }
}

fn duration_shape(duration_s: f32) -> (usize, usize) {
    let frames = bounded(duration_s, 1.0, 60.0, 1.0) * RATE;
    (
        frames.round() as usize,
        (frames / HOP_SIZE as f32).round() as usize,
    )
}

#[derive(Clone, Copy)]
struct Tap {
    index: usize,
    weight: f32,
}

struct FrequencyMap {
    min_hz: f32,
    max_hz: f32,
    hz: [f32; BANDS],
    by_row: [Vec<Tap>; BANDS],
    by_bin: Vec<Vec<Tap>>,
}

impl FrequencyMap {
    fn new(min_hz: f32, max_hz: f32) -> Self {
        let (min_hz, max_hz) = frequency_range(min_hz, max_hz);
        let hz = std::array::from_fn(|row| row_to_hz(row as f32, BANDS, min_hz, max_hz));
        let mut by_bin = vec![Vec::new(); BINS];
        let ratio_step = (max_hz / min_hz).powf(1.0 / (BANDS - 1) as f32) - 1.0;
        let by_row = std::array::from_fn(|row| {
            let center = hz[row] / BIN_HZ;
            // At low pitches distribute a sub-bin peak smoothly across its
            // neighbors. Higher up, span the full width of each log band.
            let radius = (center * ratio_step).max(1.65);
            let first = (center - radius).ceil().max(0.0) as usize;
            let last = ((center + radius).floor() as usize).min(BINS - 1);
            (first..=last)
                .filter_map(|index| {
                    let weight = 0.5 + 0.5 * (PI * (index as f32 - center) / radius).cos();
                    if weight <= 0.0 {
                        return None;
                    }
                    by_bin[index].push(Tap { index: row, weight });
                    Some(Tap { index, weight })
                })
                .collect()
        });
        Self {
            min_hz,
            max_hz,
            hz,
            by_row,
            by_bin,
        }
    }

    fn y_to_hz(&self, y: f32) -> f32 {
        y_norm_to_hz(y, self.min_hz, self.max_hz)
    }

    fn hz_to_y(&self, hz: f32) -> f32 {
        hz_to_y_norm(hz, self.min_hz, self.max_hz)
    }
}

fn resampling_weights(source: usize, dest: usize) -> Vec<Vec<Tap>> {
    let scale = source as f64 / dest as f64;
    (0..dest)
        .map(|i| {
            if source > dest {
                let begin = i as f64 * scale;
                let end = (i + 1) as f64 * scale;
                (begin.floor() as usize..(end.ceil() as usize).min(source))
                    .map(|index| {
                        let overlap = end.min(index as f64 + 1.0) - begin.max(index as f64);
                        Tap {
                            index,
                            weight: (overlap / scale) as f32,
                        }
                    })
                    .collect()
            } else {
                let position = ((i as f64 + 0.5) * scale - 0.5).clamp(0.0, (source - 1) as f64);
                let fraction = position.fract() as f32;
                let floor = position as usize;
                let mut taps = vec![Tap {
                    index: floor,
                    weight: 1.0 - fraction,
                }];
                if fraction > 0.0 {
                    taps.push(Tap {
                        index: floor + 1,
                        weight: fraction,
                    });
                }
                taps
            }
        })
        .collect()
}

fn resample_pixel(width: usize, rgba: &[u8], xs: &[Tap], ys: &[Tap]) -> ([f32; 3], f32) {
    let mut straight = [0.0; 3];
    let mut premultiplied = [0.0; 3];
    let mut alpha = 0.0;
    for y in ys {
        for x in xs {
            let i = (y.index * width + x.index) * 4;
            let weight = x.weight * y.weight;
            let coverage = rgba[i + 3] as f32 / 255.0 * weight;
            alpha += coverage;
            for channel in 0..3 {
                let sample = rgba[i + channel] as f32 / 255.0;
                straight[channel] += sample * weight;
                premultiplied[channel] += sample * coverage;
            }
        }
    }
    let tint = if alpha > 0.0 {
        premultiplied.map(|value| (value / alpha).clamp(0.0, 1.0))
    } else {
        straight.map(|value| value.clamp(0.0, 1.0))
    };
    (tint, alpha.min(1.0))
}

fn saturation([r, g, b]: [f32; 3]) -> f32 {
    let max = r.max(g).max(b);
    if max > 0.0 {
        (max - r.min(g).min(b)) / max
    } else {
        0.0
    }
}

fn bloom_harmonics(
    cells: [SpectralCell; BANDS],
    frequency: &FrequencyMap,
    bloom: f32,
) -> [SpectralCell; BANDS] {
    if bloom == 0.0 {
        return cells;
    }
    let mut result = cells;
    for (row, cell) in cells.iter().copied().enumerate() {
        let bloom = bloom * cell.energy.powi(2) * saturation(cell.tint);
        if bloom < 1e-4 {
            continue;
        }
        for (harmonic, gain) in [(2.0, 0.5), (3.0, 0.2)] {
            let hz = frequency.hz[row] * harmonic;
            if hz > frequency.max_hz {
                break;
            }
            let y = frequency.hz_to_y(hz) * (BANDS - 1) as f32;
            let color = SpectralCell {
                energy: 1.0,
                purity: cell.purity * 0.9,
                ..cell
            };
            for (row, weight) in [
                (y as usize, 1.0 - y.fract()),
                (y.ceil() as usize, y.fract()),
            ] {
                result[row] = result[row].mix(color, bloom * gain * weight);
            }
        }
    }
    result
}

impl SpectralCanvas {
    /// Draw between two normalized points. X advances in time and Y descends in pitch.
    pub fn apply_stroke(&mut self, from_xy: (f32, f32), to_xy: (f32, f32), params: &BrushParams) {
        let mut brush = Brush::new(params);
        if brush.strength == 0.0
            || [from_xy.0, from_xy.1, to_xy.0, to_xy.1]
                .iter()
                .any(|v| !v.is_finite())
        {
            return;
        }
        let last_col = self.cols() - 1;
        let time = |x: f32| {
            if last_col == 0 {
                0.0
            } else {
                x.clamp(0.0, 1.0)
            }
        };
        let from = [time(from_xy.0), from_xy.1.clamp(0.0, 1.0)];
        let to = [time(to_xy.0), to_xy.1.clamp(0.0, 1.0)];
        // A brush narrower than a column must still reach the nearest pixel.
        brush.radius[0] = brush.radius[0].max(0.75 / last_col.max(1) as f32);
        let delta = [to[0] - from[0], to[1] - from[1]];
        let scaled = [delta[0] / brush.radius[0], delta[1] / brush.radius[1]];
        let distance = scaled[0].hypot(scaled[1]);
        if brush.tool == BrushTool::Warp {
            if delta[1] != 0.0 {
                self.warp(from, to, &brush, scaled, distance);
            }
            return;
        }
        if brush.tool == BrushTool::Smear && distance == 0.0 {
            return;
        }
        let steps = (distance * 2.0).ceil() as usize;
        let mut updates = Vec::new();
        for step in 0..=steps {
            let t = step as f32 / steps.max(1) as f32;
            let at = [mix(from[0], to[0], t), mix(from[1], to[1], t)];
            match brush.tool {
                BrushTool::Smear => {
                    let direction = [scaled[0] / distance, scaled[1] / distance];
                    self.smear(at, &brush, direction, &mut updates);
                }
                BrushTool::Harmonic | BrushTool::Shimmer => {
                    self.dab(at, &brush, 1.0);
                    let root = self.frequency.y_to_hz(at[1]);
                    if brush.tool == BrushTool::Harmonic {
                        for n in 2..=brush.harmonics {
                            let n = f32::from(n);
                            if root * n > self.max_hz() {
                                break;
                            }
                            let y = self.frequency.hz_to_y(root * n);
                            self.dab([at[0], y], &brush, n.powf(-1.35));
                        }
                    } else {
                        let mut halo = brush;
                        halo.radius[1] *= 1.75;
                        halo.color.purity *= 0.6;
                        halo.color.pan = (-0.65 * brush.color.pan + 0.24).clamp(-1.0, 1.0);
                        for (ratio, gain) in [(1.0, 0.13), (1.5, 0.32), (2.0, 0.22)] {
                            if root * ratio <= self.max_hz() {
                                let y = self.frequency.hz_to_y(root * ratio);
                                self.dab([at[0], y], &halo, gain);
                            }
                            halo.color.pan = -halo.color.pan;
                        }
                    }
                }
                BrushTool::Paint | BrushTool::Erase => self.dab(at, &brush, 1.0),
                BrushTool::Warp => unreachable!(),
            }
        }
    }

    fn dab(&mut self, at: [f32; 2], brush: &Brush, gain: f32) {
        let (cols, rows) = self.brush_bounds(at, at, brush.radius);
        let size = [(self.cols() - 1).max(1) as f32, (BANDS - 1) as f32];
        for col in cols {
            let x = col as f32 / size[0];
            for row in rows.clone() {
                let y = row as f32 / size[1];
                let amount = brush
                    .coverage([(x - at[0]) / brush.radius[0], (y - at[1]) / brush.radius[1]])
                    * gain;
                if amount <= 0.0 {
                    continue;
                }
                let cell = &mut Arc::make_mut(&mut self.columns[col])[row];
                let erasing = brush.tool == BrushTool::Erase;
                let addition = if erasing {
                    cell.energy *= 1.0 - amount;
                    0.0
                } else {
                    *cell = cell.mix(brush.color, amount);
                    amount
                };
                if let Some(original) = &mut self.original {
                    let edit = &mut Arc::make_mut(&mut original.edits[col])[row];
                    edit.gain *= 1.0 - amount;
                    edit.added = edit.added * (1.0 - amount) + addition;
                    edit.mask = if erasing {
                        mix(edit.mask, 1.0, amount)
                    } else {
                        1.0
                    };
                }
            }
        }
    }

    fn warp(
        &mut self,
        from: [f32; 2],
        to: [f32; 2],
        brush: &Brush,
        scaled: [f32; 2],
        distance: f32,
    ) {
        let (cols, rows) = self.brush_bounds(from, to, brush.radius);
        let size = [(self.cols() - 1).max(1) as f32, (BANDS - 1) as f32];
        for col in cols {
            // A vertical warp reads one immutable column for the whole inverse map.
            let source = Arc::clone(&self.columns[col]);
            let x = col as f32 / size[0];
            for row in rows.clone() {
                let y = row as f32 / size[1];
                let offset = [
                    (x - from[0]) / brush.radius[0],
                    (y - from[1]) / brush.radius[1],
                ];
                let along = ((offset[0] * scaled[0] + offset[1] * scaled[1]) / distance.powi(2))
                    .clamp(0.0, 1.0);
                let amount =
                    brush.coverage([offset[0] - scaled[0] * along, offset[1] - scaled[1] * along]);
                if amount <= 0.0 {
                    continue;
                }
                let read_y = y - (to[1] - from[1]) * amount;
                let carried = if (0.0..=1.0).contains(&read_y) {
                    let index = read_y * size[1];
                    source[index as usize].mix(source[index.ceil() as usize], index.fract())
                } else {
                    SpectralCell::default()
                };
                self.move_cell(col, row, carried, amount);
            }
        }
    }

    fn smear(
        &mut self,
        at: [f32; 2],
        brush: &Brush,
        direction: [f32; 2],
        updates: &mut Vec<(usize, usize, SpectralCell, f32)>,
    ) {
        let (cols, rows) = self.brush_bounds(at, at, brush.radius);
        let size = [(self.cols() - 1).max(1) as f32, (BANDS - 1) as f32];
        for col in cols {
            let x = col as f32 / size[0];
            for row in rows.clone() {
                let y = row as f32 / size[1];
                let amount =
                    brush.coverage([(x - at[0]) / brush.radius[0], (y - at[1]) / brush.radius[1]]);
                if amount <= 0.0 {
                    continue;
                }
                let get = |behind: f32, across: f32| {
                    self.sample(
                        x - (behind * direction[0] + across * direction[1]) * brush.radius[0],
                        y - (behind * direction[1] - across * direction[0]) * brush.radius[1],
                    )
                };
                let sides = get(0.65, -0.32).mix(get(0.65, 0.32), 0.5);
                let carried = get(0.45, 0.0).mix(sides, 0.4);
                updates.push((col, row, carried, amount));
            }
        }
        for (col, row, carried, amount) in updates.drain(..) {
            self.move_cell(col, row, carried, amount);
        }
    }

    fn move_cell(&mut self, col: usize, row: usize, carried: SpectralCell, amount: f32) {
        let before = self.columns[col][row];
        if before == carried || (before.energy == 0.0 && carried.energy == 0.0) {
            return;
        }
        Arc::make_mut(&mut self.columns[col])[row] = before.mix(carried, amount);
        if let Some(original) = &mut self.original {
            let edit = &mut Arc::make_mut(&mut original.edits[col])[row];
            edit.gain *= 1.0 - amount;
            edit.added = mix(edit.added, carried.energy, amount);
            edit.mask = mix(edit.mask, 1.0, amount);
        }
    }

    fn brush_bounds(
        &self,
        from: [f32; 2],
        to: [f32; 2],
        radius: [f32; 2],
    ) -> (
        std::ops::RangeInclusive<usize>,
        std::ops::RangeInclusive<usize>,
    ) {
        let bounds = |axis: usize, last: usize| {
            let min = (from[axis].min(to[axis]) - radius[axis]).max(0.0) * last as f32;
            let max = (from[axis].max(to[axis]) + radius[axis]).min(1.0) * last as f32;
            min.ceil() as usize..=max.floor() as usize
        };
        (bounds(0, self.cols() - 1), bounds(1, BANDS - 1))
    }
}

#[derive(Clone, Copy)]
struct Brush {
    tool: BrushTool,
    radius: [f32; 2],
    strength: f32,
    softness: f32,
    color: SpectralCell,
    harmonics: u8,
}

impl Brush {
    fn new(params: &BrushParams) -> Self {
        let defaults = BrushParams::default();
        Self {
            tool: params.tool,
            radius: [
                bounded(params.radius_x, 0.002, 0.15, defaults.radius_x),
                bounded(params.radius_y, 0.005, 0.25, defaults.radius_y),
            ],
            strength: bounded(params.strength, 0.0, 1.0, 0.0),
            softness: bounded(params.softness, 0.0, 1.0, defaults.softness),
            color: SpectralCell {
                energy: 1.0,
                pan: bounded(params.pan, -1.0, 1.0, defaults.pan),
                purity: bounded(params.purity, 0.0, 1.0, defaults.purity),
                tint: std::array::from_fn(|i| bounded(params.tint[i], 0.0, 1.0, defaults.tint[i])),
            },
            harmonics: params.harmonics.clamp(2, 8),
        }
    }

    fn coverage(&self, offset: [f32; 2]) -> f32 {
        let distance_sq = offset[0].powi(2) + offset[1].powi(2);
        if distance_sq >= 1.0 {
            return 0.0;
        }
        let falloff = if matches!(self.tool, BrushTool::Erase | BrushTool::Warp) {
            // A solid core lets a full-strength stroke clear or move material.
            let core = mix(0.85, 0.35, self.softness);
            ((distance_sq.sqrt() - core) / (1.0 - core))
                .max(0.0)
                .powi(2)
        } else {
            distance_sq
        };
        let curve = (mix(-9.0, -2.0, self.softness) * falloff).exp();
        let edge = mix(-9.0_f32, -2.0, self.softness).exp();
        self.strength * ((curve - edge) / (1.0 - edge))
    }
}

/// Up to 30 undo points. Unchanged columns and imported spectra are shared.
#[derive(Default)]
pub struct SpectralHistory {
    undo: VecDeque<SpectralCanvas>,
    redo: Vec<SpectralCanvas>,
}

impl SpectralHistory {
    pub fn new() -> Self {
        Self::default()
    }

    /// Save the state before a gesture. Editing after an undo clears redo.
    pub fn snapshot(&mut self, canvas: &SpectralCanvas) {
        if self.undo.len() == 30 {
            self.undo.pop_front();
        }
        self.undo.push_back(canvas.clone());
        self.redo.clear();
    }

    pub fn undo(&mut self, canvas: &mut SpectralCanvas) -> bool {
        if let Some(previous) = self.undo.pop_back() {
            self.redo.push(std::mem::replace(canvas, previous));
            true
        } else {
            false
        }
    }

    pub fn redo(&mut self, canvas: &mut SpectralCanvas) -> bool {
        if let Some(next) = self.redo.pop() {
            self.undo.push_back(std::mem::replace(canvas, next));
            true
        } else {
            false
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

impl SpectralCanvas {
    /// Render opaque RGBA8 pixels in row-major order (high frequencies first).
    pub fn render_rgba(&self, palette: SpectralPalette) -> (usize, usize, Vec<u8>) {
        let mut rgba = vec![255; self.cols() * BANDS * 4];
        for (col, cells) in self.columns.iter().enumerate() {
            for (row, cell) in cells.iter().enumerate() {
                let i = (row * self.cols() + col) * 4;
                rgba[i..i + 3].copy_from_slice(&display_color(*cell, palette));
            }
        }
        (self.cols(), BANDS, rgba)
    }
}

fn display_color(cell: SpectralCell, palette: SpectralPalette) -> [u8; 3] {
    const GOLD: [[u8; 3]; 5] = [
        OBSIDIAN,
        [0x51, 0x28, 0x17],
        [0xa6, 0x58, 0x25],
        [0xd6, 0xa6, 0x56],
        [0xfb, 0xf3, 0xe0],
    ];
    const AURORA: [[u8; 3]; 4] = [
        [0x0e, 0x10, 0x23],
        [0x5b, 0x36, 0x94],
        [0xd7, 0x7c, 0x79],
        [0xf7, 0xe6, 0xac],
    ];
    let level = bounded(cell.energy, 0.0, 1.0, 0.0).sqrt();
    let ramp: &[[u8; 3]] = match palette {
        SpectralPalette::MoltenGold => &GOLD,
        SpectralPalette::Aurora => &AURORA,
        SpectralPalette::TrueColor => {
            return std::array::from_fn(|i| {
                mix(f32::from(OBSIDIAN[i]), cell.tint[i] * 255.0, level).round() as u8
            });
        }
    };
    let index = (level * (ramp.len() - 1) as f32).clamp(0.0, (ramp.len() - 1) as f32);
    let stereo_tint = [8.0, 0.0, -10.0];
    std::array::from_fn(|i| {
        let shade = mix(
            f32::from(ramp[index as usize][i]),
            f32::from(ramp[index.ceil() as usize][i]),
            index.fract(),
        );
        (shade
            + stereo_tint[i] * cell.pan * level * f32::from(palette == SpectralPalette::MoltenGold))
        .round() as u8
    })
}

impl SpectralCanvas {
    /// Render at 48 kHz, with stereo-linked peak normalization and 20 ms edge fades.
    pub fn synthesize(&self, settings: &SynthSettings) -> Vec<Frame> {
        let mut output = vec![[0.0; 2]; self.num_frames];
        if output.is_empty()
            || (self.original.is_none()
                && self
                    .columns
                    .iter()
                    .all(|column| column.iter().all(|cell| cell.energy == 0.0)))
        {
            return output;
        }
        let mut stft = Stft::new();
        let weights = stft.overlap_weights(self.num_frames, self.cols());
        if let Some(original) = &self.original
            && !original.is_edited()
        {
            stft.render(&original.spectra, &weights, &mut output);
        } else {
            self.render_edits(settings, &mut stft, &weights, &mut output);
        }
        finish(&mut output);
        output
    }

    /// Freeze a linearly interpolated time slice into a short stereo audition.
    /// The audition uses coherent synthesis and skips iterative phase recovery.
    pub fn synthesize_slice(
        &self,
        time_norm: f32,
        settings: &SynthSettings,
        num_frames: usize,
    ) -> Vec<Frame> {
        if num_frames < 3 {
            return vec![[0.0; 2]; num_frames];
        }
        let time = bounded(time_norm, 0.0, 1.0, 0.0);
        let cells = std::array::from_fn(|row| self.sample_column(time, row));
        let voicing = Voicing::new(settings);
        let targets = voicing.project(&self.frequency, &cells);
        let mut phases = PhaseBank::new();
        let mut stft = Stft::new();
        let cols = num_frames.div_ceil(HOP_SIZE);
        let mut output = vec![[0.0; 2]; num_frames];
        let weights = stft.overlap_weights(num_frames, cols);
        let mut bins = [StereoBin::default(); BINS];
        let scale = FFT_SIZE as f32 / 4.0;
        phases.render(&targets, &voicing, 0, scale, &mut bins);
        stft.overlap_add(&bins, 0, &mut output);
        if cols > 1 {
            let mut next = [StereoBin::default(); BINS];
            phases.render(&targets, &voicing, 1, scale, &mut next);
            stft.overlap_add(&next, 1, &mut output);
            if cols > 2 {
                // A frozen slice has stationary magnitudes. Reuse the phase
                // increments for the rest of the preview, including in stereo.
                for (seed, &current) in bins.iter_mut().zip(&next) {
                    for (step, current) in seed.iter_mut().zip(current) {
                        let advance = current * step.conj();
                        let norm = advance.norm();
                        *step = if norm > 0.0 {
                            advance / norm
                        } else {
                            Complex32::new(1.0, 0.0)
                        };
                    }
                }
                for col in 2..cols {
                    for (current, steps) in next.iter_mut().zip(&bins) {
                        current[0] *= steps[0];
                        current[1] *= steps[1];
                    }
                    stft.overlap_add(&next, col, &mut output);
                }
            }
        }
        apply_overlap_weights(&mut output, &weights);
        finish(&mut output);
        output
    }

    fn added_column(&self, col: usize) -> [SpectralCell; BANDS] {
        let mut column = *self.columns[col];
        if let Some(original) = &self.original {
            for (cell, edit) in column.iter_mut().zip(original.edits[col].iter()) {
                cell.energy = edit.added;
            }
        }
        column
    }

    fn render_edits(
        &self,
        settings: &SynthSettings,
        stft: &mut Stft,
        weights: &[f32],
        output: &mut [Frame],
    ) {
        let voicing = Voicing::new(settings);
        let iterations = match settings.mode {
            EmotionalMode::Organic | EmotionalMode::Crystalline => settings.fgla_iters,
            _ => 0,
        };
        let (mut spectra, mut magnitudes, mut gains) = (Vec::new(), Vec::new(), Vec::new());
        let mut phases = PhaseBank::new();
        let mut any_added = false;
        let scale = self
            .original
            .as_ref()
            .map_or(FFT_SIZE as f32 / 4.0, |original| {
                if original.scale <= SILENCE {
                    FFT_SIZE as f32 / 4.0
                } else {
                    original.scale.max(1.0)
                }
            });
        let mut bins = [StereoBin::default(); BINS];
        for col in 0..self.cols() {
            let mut cells = self.added_column(col);
            if settings.mode == EmotionalMode::Atmospheric {
                let prev = self.added_column(col.saturating_sub(1));
                let next = self.added_column((col + 1).min(self.cols() - 1));
                for (row, cell) in cells.iter_mut().enumerate() {
                    *cell = cell.mix(prev[row].mix(next[row], 0.5), 0.42);
                }
            }
            let targets = voicing.project(&self.frequency, &cells);
            phases.render(&targets, &voicing, col, scale, &mut bins);
            if iterations > 0 {
                magnitudes.extend(bins.iter().map(|bin| bin.map(|value| value.norm())));
                any_added |= targets.iter().any(|target| target.energy > 0.0);
            }
            if let Some(original) = &self.original {
                let edits = &original.edits[col];
                for (k, (bin, taps)) in bins.iter_mut().zip(&self.frequency.by_bin).enumerate() {
                    let gain = reference_gain(taps, edits);
                    let fixed = original.spectra[col * BINS + k].map(|value| value * gain);
                    for (new, old) in bin.iter_mut().zip(fixed) {
                        // Seed small additions towards the source's phase.
                        let added = new.norm();
                        let old_magnitude = old.norm();
                        if added > 0.0 && old_magnitude > 0.0 {
                            let blend = 0.75 * old_magnitude / (old_magnitude + added);
                            let direction =
                                *new / added * (1.0 - blend) + old / old_magnitude * blend;
                            *new = with_magnitude(direction, *new, added);
                        }
                        *new += old;
                    }
                    if iterations > 0 {
                        gains.push(gain);
                    }
                }
            }
            if iterations == 0 {
                stft.overlap_add(&bins, col, output);
            } else {
                spectra.extend_from_slice(&bins);
            }
        }
        if iterations == 0 {
            apply_overlap_weights(output, weights);
        } else {
            if any_added {
                let original = self
                    .original
                    .as_ref()
                    .map(|reference| (&reference.spectra[..], &gains[..]));
                stft.recover_phase(
                    &mut spectra,
                    &magnitudes,
                    original,
                    weights,
                    output,
                    iterations,
                );
            }
            stft.render(&spectra, weights, output);
        }
    }
}

fn reference_gain(taps: &[Tap], edits: &[AudioEdit; BANDS]) -> f32 {
    let mut removed = 0.0;
    let mut weight = 0.0;
    for tap in taps {
        removed += (1.0 - edits[tap.index].gain) * tap.weight;
        weight += tap.weight;
    }
    if weight > 0.0 {
        (1.0 - removed / weight).clamp(0.0, 1.0)
    } else {
        1.0
    }
}

#[derive(Clone, Copy, Default)]
struct BinTarget {
    energy: f32,
    pan: f32,
    purity: f32,
    hz: f32,
}

struct Voicing {
    width: f32,
    shimmer: f32,
    drift: f32,
    tilt: [f32; BINS],
}

impl Voicing {
    fn new(settings: &SynthSettings) -> Self {
        let warmth = bounded(settings.warmth, 0.0, 1.0, 0.65);
        Self {
            width: bounded(settings.stereo_width, 0.0, 1.5, 1.0),
            shimmer: bounded(settings.shimmer, 0.0, 1.0, 0.25),
            drift: match settings.mode {
                EmotionalMode::Lush => 0.9,
                EmotionalMode::Organic => 1.35,
                EmotionalMode::Atmospheric => 2.85,
                EmotionalMode::Crystalline => 0.35,
            },
            tilt: std::array::from_fn(|k| {
                let hz = k as f32 * BIN_HZ;
                let highs = (hz / 400.0).max(1.0).powf(-0.498_289 * warmth);
                let lows = 1.0 + 0.17 * warmth / (1.0 + (hz / 230.0).powi(2));
                highs * lows * hz / hz.hypot(22.0)
            }),
        }
    }

    fn project(
        &self,
        frequency: &FrequencyMap,
        cells: &[SpectralCell; BANDS],
    ) -> [BinTarget; BINS] {
        let row_pitch = band_pitches(frequency, cells);
        let mut targets = [BinTarget::default(); BINS];
        for (k, target) in targets.iter_mut().enumerate().take(BINS - 1).skip(1) {
            let mut weight = 0.0;
            let (mut energy, mut pan, mut purity, mut hz) = (0.0, 0.0, 0.0, 0.0);
            for tap in &frequency.by_bin[k] {
                let row = tap.index;
                let cell = cells[row];
                let level = tap.weight * cell.energy;
                energy += level;
                pan += level * cell.pan;
                purity += level * cell.purity;
                hz += level * row_pitch[row];
                weight += tap.weight;
            }
            if energy > 0.0 {
                *target = BinTarget {
                    energy: energy / weight.max(1.0),
                    pan: pan / energy,
                    purity: purity / energy,
                    hz: hz / energy,
                };
            }
        }
        if self.shimmer > 0.0 {
            // Walk downwards so each octave is sourced from the unmodified spectrum.
            for k in (2..BINS - 1).rev() {
                let low = targets[k / 2];
                let high = targets[k.div_ceil(2)];
                let octave = if k % 2 == 0 {
                    low.energy
                } else {
                    (low.energy + high.energy) * 0.5
                };
                let added = octave * self.shimmer * 0.23;
                if added <= 0.0 {
                    continue;
                }
                let source = if low.energy >= high.energy { low } else { high };
                let target = &mut targets[k];
                let total = target.energy + added;
                let fraction = added / total;
                target.pan = mix(target.pan, -0.7 * source.pan + 0.14, fraction);
                target.purity = mix(target.purity, source.purity * 0.78, fraction);
                target.hz = mix(target.hz, source.hz * 2.0, fraction);
                target.energy = total;
            }
        }
        for (target, tilt) in targets.iter_mut().zip(self.tilt) {
            target.energy *= tilt;
        }
        targets
    }
}

fn band_pitches(frequency: &FrequencyMap, cells: &[SpectralCell; BANDS]) -> [f32; BANDS] {
    let mut pitches = frequency.hz;
    for row in 1..BANDS - 1 {
        let [above, center, below] = std::array::from_fn(|i| cells[row + i - 1].energy);
        if center <= above || center < below {
            continue;
        }
        // Fit the crest in log-amplitude for a stable sub-row fundamental.
        let floor = center * 0.01;
        let left = above.max(floor).ln();
        let middle = center.ln();
        let right = below.max(floor).ln();
        let curvature = left - 2.0 * middle + right;
        let shift = if curvature < -1e-5 {
            (0.5 * (left - right) / curvature).clamp(-0.5, 0.5)
        } else {
            0.0
        };
        let pitch = row_to_hz(
            row as f32 + shift,
            BANDS,
            frequency.min_hz,
            frequency.max_hz,
        );
        pitches[row] = pitch;
        if above < center && above > cells[row.saturating_sub(2)].energy {
            pitches[row - 1] = pitch;
        }
        if below <= center && below > cells[(row + 2).min(BANDS - 1)].energy {
            pitches[row + 1] = pitch;
        }
    }
    pitches
}

struct PhaseBank {
    angles: [f32; BINS],
    peak_hz: [f32; BINS],
}

impl PhaseBank {
    fn new() -> Self {
        Self {
            angles: std::array::from_fn(phase_seed),
            peak_hz: [0.0; BINS],
        }
    }

    fn render(
        &mut self,
        targets: &[BinTarget; BINS],
        voicing: &Voicing,
        col: usize,
        scale: f32,
        out: &mut [StereoBin],
    ) {
        const PHASE_PER_HZ: f32 = TAU * HOP_SIZE as f32 / RATE;
        let mut peak_hz = [0.0; BINS];
        let mut angles = self.angles;
        for k in 1..BINS - 1 {
            if targets[k].energy > targets[k - 1].energy
                && targets[k].energy >= targets[k + 1].energy
            {
                let center = k as f32 * BIN_HZ;
                let hz = targets[k]
                    .hz
                    .clamp(center - BIN_HZ * 0.85, center + BIN_HZ * 0.85);
                peak_hz[k] = hz;
                // Follow moving peaks between bins and integrate their average
                // frequency across the hop for continuous glissandos.
                let mut closest = BIN_HZ * 1.5;
                for prev in k.saturating_sub(2)..=(k + 2).min(BINS - 1) {
                    let previous_hz = self.peak_hz[prev];
                    let error = (hz - previous_hz).abs();
                    if previous_hz > 0.0 && error < closest {
                        closest = error;
                        angles[k] = self.angles[prev] + 0.5 * PHASE_PER_HZ * (hz - previous_hz);
                    }
                }
            }
        }
        let time = col as f32 * HOP_SIZE as f32 / RATE;
        for (k, (target, out)) in targets.iter().zip(out).enumerate() {
            let amplitude = target.energy * scale;
            if amplitude <= 0.0 {
                *out = StereoBin::default();
                continue;
            }
            let mut anchor = k;
            if target.purity > 0.25 {
                let search = k.saturating_sub(2)..=(k + 2).min(BINS - 1);
                for j in search {
                    if peak_hz[j] > 0.0 && targets[j].energy > targets[anchor].energy {
                        anchor = j;
                    }
                }
            }
            let seed = phase_seed(k);
            let diffuse = 1.0 - target.purity;
            let movement = voicing.drift * (0.035 + diffuse);
            let drift = movement
                * ((time * (3.2 + 0.41 * seed) + seed).sin()
                    + 0.4 * (time * (7.3 + seed) + 1.8 * seed).sin());
            let spread = voicing.width
                * diffuse
                * voicing.drift
                * (0.62 * (seed + time * 5.3).cos() + 0.35 * (seed * 1.9 - time * 8.7).sin());
            let pan = (target.pan * voicing.width).clamp(-1.0, 1.0);
            let phase = angles[anchor] + drift;
            out[0] = Complex32::from_polar(amplitude * ((1.0 - pan) * 0.5).sqrt(), phase - spread);
            out[1] = Complex32::from_polar(amplitude * ((1.0 + pan) * 0.5).sqrt(), phase + spread);
        }
        for (k, (angle, &hz)) in angles.iter_mut().zip(&peak_hz).enumerate() {
            let nominal = (k * HOP_SIZE % FFT_SIZE) as f32 * (TAU / FFT_SIZE as f32);
            let correction = if hz > 0.0 {
                (hz - k as f32 * BIN_HZ) * PHASE_PER_HZ
            } else {
                0.0
            };
            let advanced = *angle + nominal + correction;
            *angle = advanced - (advanced / TAU).floor() * TAU;
        }
        self.angles = angles;
        self.peak_hz = peak_hz;
    }
}

fn phase_seed(k: usize) -> f32 {
    let mut seed = (k as u32).wrapping_add(1).wrapping_mul(0x9e37_79b9);
    seed ^= seed >> 16;
    seed = seed.wrapping_mul(0x21f0_aaad);
    seed ^= seed >> 15;
    (seed >> 8) as f32 * (TAU / 16_777_216.0)
}

fn with_magnitude(value: Complex32, fallback: Complex32, magnitude: f32) -> Complex32 {
    let norm = value.norm();
    if norm > 1e-12 {
        value * (magnitude / norm)
    } else {
        fallback
    }
}

struct StftPlan {
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
    window: [f32; FFT_SIZE],
}

struct Stft {
    plan: &'static StftPlan,
    buffer: Vec<Complex32>,
    scratch: Vec<Complex32>,
}

impl Stft {
    fn new() -> Self {
        static PLAN: OnceLock<StftPlan> = OnceLock::new();
        let plan = PLAN.get_or_init(|| {
            let mut planner = FftPlanner::new();
            StftPlan {
                forward: planner.plan_fft_forward(FFT_SIZE),
                inverse: planner.plan_fft_inverse(FFT_SIZE),
                window: std::array::from_fn(|i| (PI * i as f32 / FFT_SIZE as f32).sin().powi(2)),
            }
        });
        let scratch_len = plan
            .forward
            .get_inplace_scratch_len()
            .max(plan.inverse.get_inplace_scratch_len());
        Self {
            plan,
            buffer: vec![Complex32::default(); FFT_SIZE],
            scratch: vec![Complex32::default(); scratch_len],
        }
    }

    fn analyze(&mut self, audio: &[Frame], col: usize, out: &mut [StereoBin]) {
        self.buffer.fill(Complex32::default());
        for (sample, i) in Self::window_samples(audio.len(), col) {
            let [left, right] = audio[sample].map(|value| {
                if value.is_finite() {
                    value.clamp(-1e12, 1e12)
                } else {
                    0.0
                }
            });
            // Shift the symmetric window to zero phase so adjacent bins can
            // share a phase anchor without alternating signs.
            self.buffer[i ^ (FFT_SIZE / 2)] = Complex32::new(left, right) * self.plan.window[i];
        }
        self.plan
            .forward
            .process_with_scratch(&mut self.buffer, &mut self.scratch);
        for (k, stereo) in out.iter_mut().enumerate() {
            // The conjugate pair separates two real signals packed into one FFT.
            let a = self.buffer[k];
            let b = self.buffer[(FFT_SIZE - k) % FFT_SIZE].conj();
            let side = (a - b) * 0.5;
            *stereo = [(a + b) * 0.5, Complex32::new(side.im, -side.re)];
        }
    }

    fn overlap_add(&mut self, bins: &[StereoBin], col: usize, output: &mut [Frame]) {
        for (k, &[left, right]) in bins.iter().enumerate() {
            self.buffer[k] = left + Complex32::new(-right.im, right.re);
            if (1..BINS - 1).contains(&k) {
                self.buffer[FFT_SIZE - k] = left.conj() + Complex32::new(right.im, right.re);
            }
        }
        self.plan
            .inverse
            .process_with_scratch(&mut self.buffer, &mut self.scratch);
        for (sample, i) in Self::window_samples(output.len(), col) {
            let value = self.buffer[i ^ (FFT_SIZE / 2)] * self.plan.window[i];
            output[sample][0] += value.re;
            output[sample][1] += value.im;
        }
    }

    fn window_samples(len: usize, col: usize) -> impl Iterator<Item = (usize, usize)> {
        let center = col * HOP_SIZE;
        let start = center.saturating_sub(FFT_SIZE / 2);
        let begin = (FFT_SIZE / 2).saturating_sub(center);
        let end = start.saturating_add(FFT_SIZE - begin).min(len);
        (start..end).zip(begin..FFT_SIZE)
    }

    fn overlap_weights(&self, length: usize, cols: usize) -> Vec<f32> {
        let mut weights = vec![0.0; length];
        for col in 0..cols {
            for (sample, i) in Self::window_samples(length, col) {
                weights[sample] += self.plan.window[i].powi(2);
            }
        }
        for weight in &mut weights {
            if *weight > 0.0 {
                *weight = 1.0 / (FFT_SIZE as f32 * *weight);
            }
        }
        weights
    }

    fn render(&mut self, spectra: &[StereoBin], weights: &[f32], output: &mut [Frame]) {
        output.fill([0.0; 2]);
        for (col, bins) in spectra.as_chunks::<BINS>().0.iter().enumerate() {
            self.overlap_add(bins, col, output);
        }
        apply_overlap_weights(output, weights);
    }

    fn recover_phase(
        &mut self,
        spectra: &mut [StereoBin],
        magnitudes: &[Frame],
        original: Option<(&[StereoBin], &[f32])>,
        weights: &[f32],
        output: &mut [Frame],
        iterations: usize,
    ) {
        // Fast Griffin-Lim extrapolates between successive projections onto
        // the target magnitudes, at alpha = 0.99 (Perraudin et al.).
        const MOMENTUM: f32 = 0.99;
        let mut previous = spectra.to_vec();
        let mut projected = [StereoBin::default(); BINS];
        for iteration in 0..iterations {
            self.render(spectra, weights, output);
            let momentum = if iteration + 1 < iterations {
                MOMENTUM
            } else {
                0.0
            };
            for (col, spectrum) in spectra.as_chunks_mut::<BINS>().0.iter_mut().enumerate() {
                self.analyze(output, col, &mut projected);
                for (k, (bin, estimate)) in spectrum.iter_mut().zip(projected).enumerate() {
                    let i = col * BINS + k;
                    let fixed = original.map_or(StereoBin::default(), |(source, gains)| {
                        source[i].map(|value| value * gains[i])
                    });
                    for channel in 0..2 {
                        let target = magnitudes[i][channel];
                        let old = fixed[channel];
                        if target == 0.0 {
                            bin[channel] = old;
                            continue;
                        }
                        let last = previous[i][channel];
                        let update =
                            with_magnitude(estimate[channel] - old, last - old, target) + old;
                        bin[channel] = update + (update - last) * momentum;
                        previous[i][channel] = update;
                    }
                }
            }
        }
    }
}

fn apply_overlap_weights(audio: &mut [Frame], weights: &[f32]) {
    for (frame, &weight) in audio.iter_mut().zip(weights) {
        *frame = frame.map(|value| value * weight);
    }
}

fn finish(audio: &mut [Frame]) {
    if audio.len() < 3 {
        audio.fill([0.0; 2]);
        return;
    }
    let mut sum = [0.0; 2];
    let mut weight = 0.0;
    let last = audio.len() - 1;
    let fade_frames = FADE_FRAMES.min(last / 2);
    let envelope = |i: usize| {
        let edge = i.min(last - i).min(fade_frames);
        if edge == fade_frames {
            1.0
        } else {
            (0.5 * PI * edge as f32 / fade_frames as f32).sin().powi(2)
        }
    };
    for (i, frame) in audio.iter_mut().enumerate() {
        let gain = envelope(i);
        weight += f64::from(gain);
        for (value, total) in frame.iter_mut().zip(&mut sum) {
            if !value.is_finite() {
                *value = 0.0;
            }
            *total += f64::from(*value) * f64::from(gain);
        }
    }
    let dc = sum.map(|value| (value / weight) as f32);
    let mut peak: f32 = 0.0;
    for (i, frame) in audio.iter_mut().enumerate() {
        let gain = envelope(i);
        for (value, offset) in frame.iter_mut().zip(dc) {
            *value = (*value - offset) * gain;
            peak = peak.max(value.abs());
        }
    }
    if peak < SILENCE {
        audio.fill([0.0; 2]);
    } else {
        let gain = PEAK_LEVEL / peak;
        for value in audio.iter_mut().flatten() {
            *value *= gain;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, length: usize) -> Vec<Frame> {
        (0..length)
            .map(|i| {
                let angle = std::f32::consts::TAU * hz * i as f32 / RATE;
                [0.7 * angle.sin(), 0.4 * (angle + 0.7).sin()]
            })
            .collect()
    }

    fn peak(audio: &[Frame]) -> f32 {
        audio
            .iter()
            .flatten()
            .map(|sample| sample.abs())
            .fold(0.0, f32::max)
    }

    fn channel_power(audio: &[Frame], channel: usize) -> f32 {
        audio
            .iter()
            .map(|frame| frame[channel].powi(2))
            .sum::<f32>()
            / audio.len() as f32
    }

    fn spectrum(audio: &[Frame]) -> Vec<f32> {
        let fft = rustfft::FftPlanner::<f32>::new().plan_fft_forward(audio.len());
        let mut buffer: Vec<_> = audio
            .iter()
            .enumerate()
            .map(|(i, frame)| {
                let window = (std::f32::consts::PI * i as f32 / audio.len() as f32)
                    .sin()
                    .powi(2);
                rustfft::num_complex::Complex32::new(frame[0] * window, 0.0)
            })
            .collect();
        fft.process(&mut buffer);
        buffer[..audio.len() / 2]
            .iter()
            .map(|bin| bin.norm() * 4.0 / audio.len() as f32)
            .collect()
    }

    fn strongest(spectrum: &[f32], sample_count: usize) -> f32 {
        let bin = spectrum
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        bin as f32 * RATE / sample_count as f32
    }

    fn near(spectrum: &[f32], sample_count: usize, hz: f32, tolerance: f32) -> f32 {
        let min = ((hz - tolerance) * sample_count as f32 / RATE).ceil() as usize;
        let max = ((hz + tolerance) * sample_count as f32 / RATE).floor() as usize;
        spectrum[min..=max].iter().copied().fold(0.0, f32::max)
    }

    fn line(canvas: &mut SpectralCanvas, hz: f32, tool: BrushTool, radius_y: f32) {
        let y = hz_to_y_norm(hz, canvas.min_hz(), canvas.max_hz());
        canvas.apply_stroke(
            (0.05, y),
            (0.95, y),
            &BrushParams {
                tool,
                radius_x: 0.025,
                radius_y,
                strength: 1.0,
                purity: 1.0,
                ..BrushParams::default()
            },
        );
    }

    #[test]
    fn audio_round_trip_preserves_signal_and_pitch() {
        let input = tone(440.0, 48_013);
        let canvas = SpectralCanvas::from_audio(&input);
        for mode in [
            EmotionalMode::Lush,
            EmotionalMode::Organic,
            EmotionalMode::Atmospheric,
            EmotionalMode::Crystalline,
        ] {
            let output = canvas.synthesize(&SynthSettings {
                mode,
                ..SynthSettings::default()
            });
            assert_eq!(input.len(), output.len());
            assert!((strongest(&spectrum(&output), output.len()) - 440.0).abs() < 1.0);
            for channel in 0..2 {
                let (source, rendered) = (&input[960..47_000], &output[960..47_000]);
                let dot: f32 = source
                    .iter()
                    .zip(rendered)
                    .map(|(a, b)| a[channel] * b[channel])
                    .sum();
                let gain = dot / (channel_power(source, channel) * source.len() as f32);
                let error = source
                    .iter()
                    .zip(rendered)
                    .map(|(a, b)| (a[channel] * gain - b[channel]).powi(2))
                    .sum::<f32>();
                let snr =
                    10.0 * (channel_power(rendered, channel) * source.len() as f32 / error).log10();
                assert!(snr > 60.0, "{mode:?} channel {channel}: {snr} dB");
            }
        }
    }

    #[test]
    fn paint_and_erase_target_exact_frequency() {
        let mut canvas = SpectralCanvas::blank(1.0);
        let settings = SynthSettings {
            shimmer: 0.0,
            ..SynthSettings::default()
        };
        line(&mut canvas, 880.0, BrushTool::Paint, 0.007);
        let painted = canvas.synthesize(&settings);
        let pitch = strongest(&spectrum(&painted), painted.len());
        assert!((pitch - 880.0).abs() < 4.0, "{pitch} Hz");
        let erase = |canvas: &mut SpectralCanvas| {
            let y = hz_to_y_norm(880.0, canvas.min_hz(), canvas.max_hz());
            canvas.apply_stroke(
                (0.0, y),
                (1.0, y),
                &BrushParams {
                    tool: BrushTool::Erase,
                    radius_x: 0.025,
                    radius_y: 0.045,
                    strength: 1.0,
                    ..BrushParams::default()
                },
            );
        };
        erase(&mut canvas);
        let erased = canvas.synthesize(&settings);
        assert!(peak(&erased) < 0.01);
        let mut input = tone(880.0, 48_000);
        for (frame, other) in input.iter_mut().zip(tone(440.0, 48_000)) {
            frame[0] = 0.5 * (frame[0] + other[0]);
            frame[1] = 0.5 * (frame[1] + other[1]);
        }
        let mut imported = SpectralCanvas::from_audio(&input);
        erase(&mut imported);
        let output = imported.synthesize(&settings);
        let bins = spectrum(&output);
        assert!(
            near(&bins, output.len(), 880.0, 3.0) < near(&bins, output.len(), 440.0, 3.0) * 0.06
        );
    }

    #[test]
    fn harmonic_brush_creates_overtones() {
        let mut canvas = SpectralCanvas::blank(1.0);
        line(&mut canvas, 220.0, BrushTool::Harmonic, 0.007);
        let audio = canvas.synthesize(&SynthSettings {
            shimmer: 0.0,
            ..SynthSettings::default()
        });
        let bins = spectrum(&audio);
        let fundamental = near(&bins, audio.len(), 220.0, 6.0);
        assert!(fundamental > 0.2);
        for hz in [440.0, 660.0] {
            let overtone = near(&bins, audio.len(), hz, 6.0);
            assert!(
                overtone > 0.04 && overtone < fundamental,
                "{hz}: {overtone}, root: {fundamental}"
            );
        }
    }

    #[test]
    fn warp_brush_shifts_spectral_centroid() {
        let mut canvas = SpectralCanvas::blank(1.0);
        line(&mut canvas, 440.0, BrushTool::Paint, 0.007);
        let middle = canvas.cols() / 2;
        let centroid = |canvas: &SpectralCanvas| {
            let mut hz_sum = 0.0;
            let mut total = 0.0;
            for row in 0..canvas.rows() {
                let energy = canvas.cell(middle, row).unwrap().energy;
                hz_sum +=
                    energy * row_to_hz(row as f32, canvas.rows(), canvas.min_hz(), canvas.max_hz());
                total += energy;
            }
            hz_sum / total
        };
        let before = centroid(&canvas);
        let bottom = hz_to_y_norm(440.0, canvas.min_hz(), canvas.max_hz());
        let top = hz_to_y_norm(660.0, canvas.min_hz(), canvas.max_hz());
        canvas.apply_stroke(
            (0.5, bottom),
            (0.5, top),
            &BrushParams {
                tool: BrushTool::Warp,
                radius_y: 0.04,
                strength: 1.0,
                ..BrushParams::default()
            },
        );
        assert!(
            (centroid(&canvas) - 660.0).abs() < 15.0,
            "{} Hz",
            centroid(&canvas)
        );
        assert!(centroid(&canvas) > before * 1.4);
    }

    #[test]
    fn image_to_sound_emotional_stereo_and_all_modes() {
        let (width, height) = (8, 64);
        let mut rgba = vec![0; width * height * 4];
        for (i, pixel) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let y = i / width;
            let color = match (y, i % width) {
                (36..=39, 0..=2) => [255, 130, 0, 255],
                (36..=39, 5..=7) => [0, 145, 255, 255],
                _ => [8, 8, 8, 255],
            };
            *pixel = color;
        }
        let canvas = SpectralCanvas::from_rgba_image(
            width,
            height,
            &rgba,
            1.0,
            &ImageImportOptions::default(),
        );
        assert_eq!(canvas.cell(0, 0).unwrap().energy, 0.0);
        assert!(canvas.cell(0, 151).unwrap().pan > 0.8);
        assert!(canvas.cell(canvas.cols() - 1, 151).unwrap().pan < -0.8);
        for mode in [
            EmotionalMode::Lush,
            EmotionalMode::Organic,
            EmotionalMode::Atmospheric,
            EmotionalMode::Crystalline,
        ] {
            let audio = canvas.synthesize(&SynthSettings {
                mode,
                ..SynthSettings::default()
            });
            assert!(audio.iter().flatten().all(|sample| sample.is_finite()));
            assert!((peak(&audio) - 10.0_f32.powf(-1.5 / 20.0)).abs() < 1e-5);
            assert!(
                channel_power(&audio[3_000..12_000], 1)
                    > 3.0 * channel_power(&audio[3_000..12_000], 0),
                "{mode:?}"
            );
            assert!(
                channel_power(&audio[36_000..45_000], 0)
                    > 3.0 * channel_power(&audio[36_000..45_000], 1),
                "{mode:?}"
            );
            assert!(channel_power(&audio[23_000..25_000], 0) < 1e-4, "{mode:?}");
        }
    }

    #[test]
    fn scrub_slice_and_undo_redo() {
        let mut canvas = SpectralCanvas::blank(1.0);
        let mut history = SpectralHistory::default();
        let before = canvas.render_rgba(SpectralPalette::TrueColor);
        let blank_grid = canvas.columns.clone();
        history.snapshot(&canvas);
        line(&mut canvas, 330.0, BrushTool::Paint, 0.015);
        let painted = canvas.render_rgba(SpectralPalette::TrueColor);
        let painted_grid = canvas.columns.clone();
        assert_ne!(before, painted);
        assert!(history.can_undo() && !history.can_redo());
        assert!(history.undo(&mut canvas));
        assert_eq!(canvas.render_rgba(SpectralPalette::TrueColor), before);
        assert_eq!(canvas.columns, blank_grid);
        assert!(history.can_redo() && history.redo(&mut canvas));
        assert_eq!(canvas.render_rgba(SpectralPalette::TrueColor), painted);
        assert_eq!(canvas.columns, painted_grid);
        let settings = SynthSettings::default();
        let audio = canvas.synthesize_slice(0.5, &settings, 2048);
        assert_eq!(audio.len(), 2048);
        assert!(audio.iter().flatten().all(|sample| sample.is_finite()));
        assert_eq!(audio[0], [0.0; 2]);
        assert_eq!(audio[2047], [0.0; 2]);
        assert!(peak(&audio) > 0.2);
        assert!(
            audio
                .windows(2)
                .all(|pair| (pair[1][0] - pair[0][0]).abs() < 0.1)
        );
    }

    #[test]
    fn painted_audio_keeps_source_phase_and_history_restores_the_edit_mask() {
        let input = tone(440.0, 48_000);
        let mut canvas = SpectralCanvas::from_audio_with_range(&input, 100.0, 8_000.0);
        let col = canvas.cols() / 2;
        let row = (canvas.frequency.hz_to_y(880.0) * (BANDS - 1) as f32).round() as usize;
        let mut history = SpectralHistory::new();
        history.snapshot(&canvas);
        line(&mut canvas, 880.0, BrushTool::Paint, 0.01);
        let painted = canvas.cell(col, row).unwrap();
        assert_eq!(
            canvas.original_audio_ref().unwrap().edit_mask(col, row),
            Some(1.0)
        );
        assert!(history.undo(&mut canvas));
        assert_eq!(
            canvas.original_audio_ref().unwrap().edit_mask(col, row),
            Some(0.0)
        );
        assert!(history.redo(&mut canvas));
        assert_eq!(canvas.cell(col, row), Some(painted));
        assert_eq!(
            canvas.original_audio_ref().unwrap().edit_mask(col, row),
            Some(1.0)
        );
        let output = canvas.synthesize(&SynthSettings {
            mode: EmotionalMode::Organic,
            shimmer: 0.0,
            ..SynthSettings::default()
        });
        let bins = spectrum(&output);
        assert!(near(&bins, output.len(), 880.0, 6.0) > 0.05);
        let complex_tone = |frames: &[Frame], channel: usize| {
            (960..47_040).fold(Complex32::default(), |sum, i| {
                sum + Complex32::from_polar(frames[i][channel], -TAU * 440.0 * i as f32 / RATE)
            })
        };
        for channel in 0..2 {
            let difference = complex_tone(&output, channel) / complex_tone(&input, channel);
            assert!(difference.arg().abs() < 0.001);
            assert!(difference.norm() > 0.4);
        }
    }

    #[test]
    fn shimmer_and_smear_carry_color_and_energy() {
        let mut canvas = SpectralCanvas::blank(1.0);
        let root = canvas.frequency.hz_to_y(440.0);
        let paint = BrushParams {
            tool: BrushTool::Shimmer,
            radius_x: 0.045,
            strength: 1.0,
            tint: [0.12, 0.8, 0.66],
            ..BrushParams::default()
        };
        canvas.apply_stroke((0.2, root), (0.2, root), &paint);
        for ratio in [1.0, 1.5, 2.0] {
            let cell = canvas.sample(0.2, canvas.frequency.hz_to_y(440.0 * ratio));
            assert!(cell.energy > 0.08);
            if ratio > 1.0 {
                assert!(cell.purity < 0.7 && cell.pan.abs() > 0.1);
            }
        }
        assert_eq!(canvas.sample(0.4, root).energy, 0.0);
        canvas.apply_stroke(
            (0.2, root),
            (0.45, root),
            &BrushParams {
                tool: BrushTool::Smear,
                radius_x: 0.07,
                radius_y: 0.025,
                ..paint
            },
        );
        let smeared = canvas.sample(0.4, root);
        assert!(smeared.energy > 1e-4);
        for (value, tint) in smeared.tint.into_iter().zip(paint.tint) {
            assert!((value - tint).abs() < 1e-5);
        }
    }

    #[test]
    fn handles_empty_images_and_subpixel_strokes() {
        let invalid = SpectralCanvas::from_rgba_image(
            usize::MAX,
            2,
            &[255; 4],
            f32::NAN,
            &ImageImportOptions::default(),
        );
        assert!(
            invalid
                .synthesize(&SynthSettings::default())
                .iter()
                .all(|frame| *frame == [0.0; 2])
        );
        let canvas = SpectralCanvas::from_rgba_image(
            1,
            1,
            &[255, 0, 255, 0],
            1.0,
            &ImageImportOptions::default(),
        );
        assert_eq!(canvas.cell(0, 0).unwrap().tint, [1.0, 0.0, 1.0]);
        assert_eq!(canvas.cell(0, 0).unwrap().energy, 0.0);
        let mut canvas = SpectralCanvas::from_audio(&[[f32::INFINITY, f32::NAN]; 300]);
        assert!(
            canvas
                .synthesize(&SynthSettings::default())
                .iter()
                .all(|frame| *frame == [0.0; 2])
        );
        canvas.apply_stroke((0.53, 0.6), (0.53, 0.6), &BrushParams::default());
        assert!(canvas.cell(0, 153).unwrap().energy > 0.5);
        assert_eq!(row_to_hz(0.0, BANDS, 36.0, 16_000.0), 16_000.0);
        assert_eq!(row_to_hz(255.0, BANDS, 36.0, 16_000.0), 36.0);
    }

    #[test]
    fn short_audio_silent_edits_single_pixel_and_extreme_voicing_stay_clean() {
        // 1. Very short audio (< 1 FFT frame of 2048): 0, 1, 2, 10, 500, 2047 frames.
        for len in [0usize, 1, 2, 10, 500, 2047] {
            let input = tone(440.0, len);
            let mut canvas = SpectralCanvas::from_audio(&input);
            let out = canvas.synthesize(&SynthSettings::default());
            assert_eq!(out.len(), len);
            assert!(out.iter().flatten().all(|s| s.is_finite()));
            canvas.apply_stroke((0.5, 0.5), (0.5, 0.5), &BrushParams::default());
            let edited = canvas.synthesize(&SynthSettings {
                mode: EmotionalMode::Organic,
                fgla_iters: 4,
                ..SynthSettings::default()
            });
            assert_eq!(edited.len(), len);
            assert!(edited.iter().flatten().all(|s| s.is_finite()));
        }

        // 2. Silent input stays silent unedited, and yields audible signal when painted lightly.
        let mut silent = SpectralCanvas::from_audio(&[[0.0; 2]; 24_000]);
        assert!(
            silent
                .synthesize(&SynthSettings::default())
                .iter()
                .all(|f| *f == [0.0; 2])
        );
        silent.apply_stroke(
            (0.2, 0.5),
            (0.8, 0.5),
            &BrushParams {
                strength: 0.05,
                ..BrushParams::default()
            },
        );
        let painted = silent.synthesize(&SynthSettings::default());
        assert!(
            peak(&painted) > 0.5,
            "light stroke on silent imported audio should normalize cleanly"
        );

        // 3. Opaque colored 1x1 image synthesizes cleanly.
        let one_px = SpectralCanvas::from_rgba_image(
            1,
            1,
            &[255, 160, 40, 255],
            1.0,
            &ImageImportOptions::default(),
        );
        let px_audio = one_px.synthesize(&SynthSettings::default());
        assert!(px_audio.iter().flatten().all(|s| s.is_finite()));
        assert!(peak(&px_audio) > 0.5);

        // 4. Extreme warmth, shimmer and stereo_width values stay finite and bounded.
        for (warmth, shimmer, stereo_width) in [
            (-100.0, -100.0, -5.0),
            (0.0, 0.0, 0.0),
            (1.0, 1.0, 1.5),
            (100.0, 100.0, 100.0),
            (f32::NAN, f32::INFINITY, f32::NEG_INFINITY),
        ] {
            let out = one_px.synthesize(&SynthSettings {
                mode: EmotionalMode::Lush,
                warmth,
                shimmer,
                stereo_width,
                fgla_iters: 4,
            });
            assert!(
                out.iter()
                    .flatten()
                    .all(|s| s.is_finite() && s.abs() <= 1.0),
                "non-finite or clipped for ({warmth}, {shimmer}, {stereo_width})"
            );
        }
    }
}
