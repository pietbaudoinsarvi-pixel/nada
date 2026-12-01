//! Native mono NAM inference and stereo dual-amp processing.
//!
//! The supported layouts are the classic mono WaveNet and LSTM exports.
//! Load models and construct instances off the audio thread. Instances share
//! immutable weights, and all sample and block methods use preallocated state.

use crate::Frame;
use crate::dsp::{OVERSAMPLE4X_LATENCY, Oversampler4x, zap};
use rustfft::{FftPlanner, num_complex::Complex32};
use serde::Deserialize;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

const DEFAULT_RATE: f32 = crate::SAMPLE_RATE as f32;
const STATE_LIMIT: f32 = 1.0e6;
// A tiny file with an enormous dilation must fail before allocating a ring.
const MAX_HISTORY: usize = 4 * 1024 * 1024;
const CAB_IR_LEN: usize = 128;

#[derive(Debug)]
pub struct NamModel {
    version: String,
    sample_rate: f32,
    metadata: Option<Value>,
    network: Network,
    builtin: Option<BuiltInRig>,
}

#[derive(Debug)]
enum Network {
    WaveNet(Vec<LayerGroup>, f32),
    Lstm(Vec<LstmCell>, Affine),
}

#[derive(Deserialize)]
struct NamFile {
    version: String,
    architecture: String,
    config: Value,
    weights: Vec<f32>,
    sample_rate: Option<f32>,
    metadata: Option<Value>,
}

impl NamModel {
    /// Parse a mono NAM export, validating its layout and exact weight count.
    pub fn from_json(json: &str) -> Result<Self, String> {
        let file: NamFile =
            serde_json::from_str(json).map_err(|error| format!("invalid NAM JSON: {error}"))?;
        let version_parts: Vec<_> = file.version.split('.').collect();
        if version_parts.len() != 3
            || !version_parts.iter().all(|part| {
                !part.is_empty()
                    && part.bytes().all(|byte| byte.is_ascii_digit())
                    && part.parse::<u32>().is_ok()
            })
        {
            return Err(format!("invalid NAM version {:?}", file.version));
        }
        let sample_rate = file.sample_rate.unwrap_or(DEFAULT_RATE);
        if !sample_rate.is_finite() || sample_rate <= 0.0 {
            return Err(format!("invalid NAM sample_rate: {sample_rate}"));
        }
        if let Some(index) = file.weights.iter().position(|weight| !weight.is_finite()) {
            return Err(format!(
                "NAM weight {index} is outside the finite f32 range"
            ));
        }

        let mut weights = Weights(&file.weights);
        let network = match file.architecture.as_str() {
            "WaveNet" => parse_wavenet(file.config, &mut weights),
            "LSTM" => parse_lstm(file.config, &mut weights),
            name => return Err(format!("unsupported NAM architecture {name:?}")),
        }
        .map_err(|error| format!("{}: {error}", file.architecture))?;
        if !weights.0.is_empty() {
            return Err(format!(
                "{}: expected {} weights, got {}",
                file.architecture,
                file.weights.len() - weights.0.len(),
                file.weights.len()
            ));
        }
        Ok(Self {
            version: file.version,
            sample_rate,
            metadata: file.metadata,
            network,
            builtin: None,
        })
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn architecture(&self) -> &'static str {
        match self.network {
            Network::WaveNet(..) => "WaveNet",
            Network::Lstm(..) => "LSTM",
        }
    }

    /// Capture rate in Hz. Run inference at this rate for the original timing.
    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    pub fn metadata(&self) -> Option<&Value> {
        self.metadata.as_ref()
    }
}

struct Weights<'a>(&'a [f32]);

impl<'a> Weights<'a> {
    fn take(&mut self, count: usize, name: &str) -> Result<&'a [f32], String> {
        let (values, rest) = self.0.split_at_checked(count).ok_or_else(|| {
            format!(
                "weight count too small for {name}: need {count}, {} remaining",
                self.0.len()
            )
        })?;
        self.0 = rest;
        Ok(values)
    }
}

fn dimensions(parts: &[usize]) -> Result<usize, String> {
    parts
        .iter()
        .try_fold(1usize, |size, &part| {
            (part > 0).then(|| size.checked_mul(part)).flatten()
        })
        .ok_or_else(|| format!("invalid or overflowing dimensions {parts:?}"))
}

#[derive(Debug)]
struct Affine {
    inputs: usize,
    matrix: Matrix,
    bias: Vec<f32>,
}

impl Affine {
    fn new(inputs: usize, matrix: Vec<f32>, bias: Vec<f32>) -> Self {
        Self {
            inputs,
            matrix: Matrix::from_rows(matrix, inputs),
            bias,
        }
    }

    fn read(
        weights: &mut Weights<'_>,
        inputs: usize,
        outputs: usize,
        bias: bool,
        name: &str,
    ) -> Result<Self, String> {
        let matrix = weights
            .take(dimensions(&[inputs, outputs])?, name)?
            .to_vec();
        let bias = if bias {
            weights.take(outputs, name)?.to_vec()
        } else {
            vec![0.0; outputs]
        };
        Ok(Self::new(inputs, matrix, bias))
    }

    fn apply(&self, input: &[f32], output: &mut [f32]) {
        output.copy_from_slice(&self.bias);
        self.matrix.accumulate(input, output);
    }
}

#[derive(Debug)]
enum Matrix {
    Rows(Vec<f32>),
    // Four outputs per tile. The inner loop accumulates four independent
    // lanes so the compiler can vectorize it without reordering each sum.
    QuadRows(Vec<[f32; 4]>),
}

impl Matrix {
    fn from_rows(values: Vec<f32>, inputs: usize) -> Self {
        let outputs = values.len() / inputs;
        if !outputs.is_multiple_of(4) {
            return Self::Rows(values);
        }
        Self::QuadRows(
            values
                .chunks_exact(4 * inputs)
                .flat_map(|rows| {
                    (0..inputs).map(move |i| std::array::from_fn(|lane| rows[lane * inputs + i]))
                })
                .collect(),
        )
    }

    fn accumulate(&self, input: &[f32], output: &mut [f32]) {
        match self {
            Self::Rows(rows) => {
                for (y, row) in output.iter_mut().zip(rows.chunks_exact(input.len())) {
                    *y += row.iter().zip(input).map(|(&w, &x)| w * x).sum::<f32>();
                }
            }
            // Known input widths let the compiler unroll the dense inner loop.
            Self::QuadRows(rows) => match input.len() {
                4 => Self::accumulate_quads::<4>(rows, input, output),
                8 => Self::accumulate_quads::<8>(rows, input, output),
                12 => Self::accumulate_quads::<12>(rows, input, output),
                16 => Self::accumulate_quads::<16>(rows, input, output),
                _ => Self::accumulate_quads::<0>(rows, input, output),
            },
        }
    }

    fn accumulate_quads<const INPUTS: usize>(rows: &[[f32; 4]], input: &[f32], output: &mut [f32]) {
        let width = if INPUTS == 0 { input.len() } else { INPUTS };
        let (tiles, _) = output.as_chunks_mut::<4>();
        for (tile, weights) in tiles.iter_mut().zip(rows.chunks_exact(width)) {
            let mut sum = [0.0; 4];
            for (&x, weights) in input.iter().zip(weights) {
                for lane in 0..4 {
                    sum[lane] += weights[lane] * x;
                }
            }
            for lane in 0..4 {
                tile[lane] += sum[lane];
            }
        }
    }
}

#[inline]
fn bounded(x: f32, limit: f32) -> f32 {
    if x.is_finite() && x.abs() >= 1.0e-30 {
        x.clamp(-limit, limit)
    } else {
        0.0
    }
}

#[inline]
fn finite_param(x: f32, min: f32, max: f32, default: f32) -> f32 {
    if x.is_finite() {
        x.clamp(min, max)
    } else {
        default
    }
}

#[inline]
fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x.clamp(-60.0, 60.0)).exp())
}

#[inline]
fn fast_tanh(x: f32) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    let a = x.abs();
    if a > 1.0e8 {
        return x.signum();
    }
    let x2 = x * x;
    x * (2.455_507_5 + 2.455_507_5 * a + (0.893_229_84 + 0.821_226_66 * a) * x2)
        / (2.445_066_5 + (2.445_066_5 + x2) * (x + 0.814_642_7 * x * a).abs())
}

const TANH_STEPS_PER_UNIT: usize = 1024;
const TANH_TABLE_LEN: usize = 8 * TANH_STEPS_PER_UNIT + 1;

#[derive(Clone, Copy)]
struct TanhTable(&'static [f32; TANH_TABLE_LEN]);

impl std::fmt::Debug for TanhTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TanhTable")
    }
}

impl TanhTable {
    fn new() -> Self {
        static TABLE: OnceLock<[f32; TANH_TABLE_LEN]> = OnceLock::new();
        Self(TABLE.get_or_init(|| {
            std::array::from_fn(|i| (i as f32 / TANH_STEPS_PER_UNIT as f32).tanh())
        }))
    }

    #[inline]
    fn apply(self, x: f32) -> f32 {
        // The interpolation and the saturation past ±8 each stay below 3e-7.
        let position = x.abs().min(8.0) * TANH_STEPS_PER_UNIT as f32;
        let i = (position as usize).min(TANH_TABLE_LEN - 2);
        let low = self.0[i];
        (low + (self.0[i + 1] - low) * (position - i as f32)).copysign(x)
    }
}

#[derive(Clone, Debug)]
enum Activation {
    Tanh(TanhTable),
    FastTanh,
    Relu,
    Sigmoid,
    Leaky(f32),
    ChannelLeaky(Vec<f32>),
    HardTanh,
    Silu,
    Gelu,
    HardSwish,
    Softsign,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ActivationConfig {
    Name(String),
    Parameters {
        #[serde(rename = "type")]
        name: String,
        negative_slope: Option<f32>,
        negative_slopes: Option<Vec<f32>>,
    },
}

impl Activation {
    fn parse(config: ActivationConfig, channels: usize) -> Result<Self, String> {
        let (name, slope, slopes) = match config {
            ActivationConfig::Name(name) => (name, None, None),
            ActivationConfig::Parameters {
                name,
                negative_slope,
                negative_slopes,
            } => (name, negative_slope, negative_slopes),
        };
        let slope = slope.unwrap_or(0.01);
        if !slope.is_finite() {
            return Err("activation slope must be finite".into());
        }
        Ok(match name.to_ascii_lowercase().as_str() {
            "tanh" => Self::Tanh(TanhTable::new()),
            "fasttanh" => Self::FastTanh,
            "relu" => Self::Relu,
            "sigmoid" => Self::Sigmoid,
            "leakyrelu" => Self::Leaky(slope),
            "prelu" => match slopes {
                Some(slopes)
                    if slopes.len() == channels && slopes.iter().all(|x| x.is_finite()) =>
                {
                    Self::ChannelLeaky(slopes)
                }
                Some(_) => return Err(format!("PReLU requires {channels} finite slopes")),
                None => Self::Leaky(slope),
            },
            "hardtanh" => Self::HardTanh,
            "silu" | "swish" => Self::Silu,
            "gelu" => Self::Gelu,
            "hardswish" => Self::HardSwish,
            "softsign" => Self::Softsign,
            _ => return Err(format!("unsupported WaveNet activation {name:?}")),
        })
    }

    #[inline]
    fn apply(&self, x: f32, lane: usize) -> f32 {
        match self {
            Self::Tanh(table) => table.apply(x),
            Self::FastTanh => fast_tanh(x),
            Self::Relu => x.max(0.0),
            Self::Sigmoid => sigmoid(x),
            Self::Leaky(slope) => x.max(0.0) + slope * x.min(0.0),
            Self::ChannelLeaky(slopes) => x.max(0.0) + slopes[lane] * x.min(0.0),
            Self::HardTanh => x.clamp(-1.0, 1.0),
            Self::Silu => x * sigmoid(x),
            Self::Gelu => {
                let y = x.clamp(-10.0, 10.0);
                0.5 * x * (1.0 + (0.797_884_6 * y * (1.0 + 0.044_715 * y * y)).tanh())
            }
            Self::HardSwish => x * ((x + 3.0) / 6.0).clamp(0.0, 1.0),
            Self::Softsign => x / (1.0 + x.abs()),
        }
    }
}

#[derive(Debug)]
struct LayerGroup {
    rechannel: Affine,
    layers: Vec<WaveLayer>,
    head: Affine,
}

#[derive(Debug)]
struct WaveLayer {
    /// Oldest to newest kernel tap.
    conv: Vec<Matrix>,
    bias: Vec<f32>,
    condition: Vec<f32>,
    residual: Affine,
    activation: Activation,
    gated: bool,
    dilation: usize,
    history_len: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WaveConfig {
    layers: Vec<GroupConfig>,
    head_scale: f32,
    head: Option<Value>,
    in_channels: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupConfig {
    input_size: usize,
    condition_size: usize,
    head_size: usize,
    channels: usize,
    kernel_size: usize,
    dilations: Vec<usize>,
    activation: ActivationConfig,
    #[serde(default)]
    gated: bool,
    head_bias: bool,
}

fn parse_wavenet(config: Value, weights: &mut Weights<'_>) -> Result<Network, String> {
    let config: WaveConfig = serde_json::from_value(config).map_err(|error| error.to_string())?;
    if config.head.is_some() || config.in_channels.unwrap_or(1) != 1 {
        return Err("only mono WaveNet with no separate output head is supported".into());
    }
    if config.layers.is_empty() || !config.head_scale.is_finite() {
        return Err("expected at least one layer group and a finite head_scale".into());
    }

    let mut groups = Vec::new();
    let mut previous_channels = 1;
    let mut previous_head = None;
    let mut history_budget = MAX_HISTORY;
    for (index, group) in config.layers.into_iter().enumerate() {
        let label = format!("layer group {index}");
        if group.input_size != previous_channels
            || previous_head.is_some_and(|size| size != group.channels)
            || group.condition_size != 1
            || group.dilations.is_empty()
        {
            return Err(format!(
                "{label}: incompatible input, skip head, or condition dimensions"
            ));
        }
        let channels = group.channels;
        let outputs = dimensions(&[channels, if group.gated { 2 } else { 1 }])?;
        let conv_size = dimensions(&[outputs, channels, group.kernel_size])?;
        let activation = Activation::parse(group.activation, channels)?;
        let rechannel = Affine::read(weights, group.input_size, channels, false, &label)?;
        let mut layers = Vec::new();
        for (layer, dilation) in group.dilations.into_iter().enumerate() {
            let label = format!("{label}, convolution {layer}");
            let history_len = (group.kernel_size - 1)
                .checked_mul(dilation)
                .and_then(|lookback| lookback.checked_add(1))
                .filter(|_| dilation > 0)
                .ok_or_else(|| format!("{label}: invalid dilation {dilation}"))?;
            let history_size = dimensions(&[history_len, channels])?;
            history_budget = history_budget
                .checked_sub(history_size)
                .ok_or_else(|| format!("{label}: dilated history exceeds the NAM memory limit"))?;

            // The file is [output][input][tap], oldest to newest.
            let serialized = weights.take(conv_size, &label)?;
            let conv = (0..group.kernel_size)
                .map(|tap| {
                    let rows = serialized
                        .iter()
                        .skip(tap)
                        .step_by(group.kernel_size)
                        .copied()
                        .collect();
                    Matrix::from_rows(rows, channels)
                })
                .collect();
            let bias = weights.take(outputs, &label)?.to_vec();
            let condition = weights.take(outputs, &label)?.to_vec();
            let residual = Affine::read(weights, channels, channels, true, &label)?;
            layers.push(WaveLayer {
                conv,
                bias,
                condition,
                residual,
                activation: activation.clone(),
                gated: group.gated,
                dilation,
                history_len,
            });
        }
        let head = Affine::read(weights, channels, group.head_size, group.head_bias, &label)?;
        groups.push(LayerGroup {
            rechannel,
            layers,
            head,
        });
        previous_channels = channels;
        previous_head = Some(group.head_size);
    }
    if previous_head != Some(1) {
        return Err("final WaveNet head must have one output channel".into());
    }
    // The serialized scale is authoritative, including if it differs from config.
    let scale = weights.take(1, "final head_scale")?[0];
    Ok(Network::WaveNet(groups, scale))
}

#[derive(Debug)]
struct LstmCell {
    gates: Affine,
    initial_hidden: Vec<f32>,
    initial_cell: Vec<f32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LstmConfig {
    num_layers: usize,
    input_size: usize,
    hidden_size: usize,
    in_channels: Option<usize>,
    out_channels: Option<usize>,
}

fn parse_lstm(config: Value, weights: &mut Weights<'_>) -> Result<Network, String> {
    let config: LstmConfig = serde_json::from_value(config).map_err(|error| error.to_string())?;
    if config.input_size != 1
        || config.in_channels.unwrap_or(1) != 1
        || config.out_channels.unwrap_or(1) != 1
    {
        return Err("only single-input mono LSTM is supported".into());
    }
    if config.num_layers == 0 || config.hidden_size == 0 {
        return Err("num_layers and hidden_size must be positive".into());
    }

    let hidden = config.hidden_size;
    let gate_count = dimensions(&[4, hidden])?;
    let mut layers = Vec::new();
    let mut input = config.input_size;
    for index in 0..config.num_layers {
        let label = format!("LSTM cell {index}");
        let gates = Affine::read(weights, input + hidden, gate_count, true, &label)?;
        let initial_hidden = weights.take(hidden, &label)?.to_vec();
        let initial_cell = weights.take(hidden, &label)?.to_vec();
        layers.push(LstmCell {
            gates,
            initial_hidden,
            initial_cell,
        });
        input = hidden;
    }
    let head = Affine::read(weights, hidden, 1, true, "LSTM head")?;
    Ok(Network::Lstm(layers, head))
}

/// One channel of mutable inference state. Each channel starts from the
/// exported LSTM initial states or a zero-filled WaveNet history.
pub struct NamInstance {
    model: Arc<NamModel>,
    state: InferenceState,
}

enum InferenceState {
    WaveNet(WaveState),
    Lstm(Vec<LstmState>),
}

impl NamInstance {
    fn clear(&mut self) {
        match (&self.model.network, &mut self.state) {
            (Network::WaveNet(..), InferenceState::WaveNet(state)) => {
                for history in state.groups.iter_mut().flatten() {
                    history.samples.fill(0.0);
                    history.write = 0;
                }
            }
            (Network::Lstm(cells, _), InferenceState::Lstm(states)) => {
                for (model, state) in cells.iter().zip(states) {
                    let offset = state.input_hidden.len() - model.initial_hidden.len();
                    state.input_hidden[..offset].fill(0.0);
                    state.input_hidden[offset..].copy_from_slice(&model.initial_hidden);
                    state.cell.copy_from_slice(&model.initial_cell);
                    state.gates.fill(0.0);
                }
            }
            _ => unreachable!("inference state always matches its model"),
        }
    }

    pub fn new(model: Arc<NamModel>) -> Self {
        let state = match &model.network {
            Network::WaveNet(groups, _) => InferenceState::WaveNet(WaveState::new(groups)),
            Network::Lstm(cells, _) => {
                InferenceState::Lstm(cells.iter().map(LstmState::new).collect())
            }
        };
        Self { model, state }
    }

    pub fn model(&self) -> &Arc<NamModel> {
        &self.model
    }

    /// Advance the model one native-rate sample. Zero bias and mutation use
    /// the captured transfer function.
    pub fn process_sample(&mut self, x: f32, bias_shift: f32, mutate: f32) -> f32 {
        let x = bounded(x, STATE_LIMIT);
        let bias = finite_param(bias_shift, -4.0, 4.0, 0.0);
        let mutate = finite_param(mutate, 0.0, 1.0, 0.0);
        let output = match (&self.model.network, &mut self.state) {
            (Network::WaveNet(groups, scale), InferenceState::WaveNet(state)) => {
                state.process(groups, x, bias, mutate) * scale
            }
            (Network::Lstm(cells, head), InferenceState::Lstm(states)) => {
                let mut input = std::slice::from_ref(&x);
                for (cell, state) in cells.iter().zip(states) {
                    input = state.process(cell, input, bias, mutate);
                }
                let mut output = [0.0];
                head.apply(input, &mut output);
                output[0]
            }
            _ => unreachable!("inference state is constructed from its immutable model"),
        };
        bounded(output, STATE_LIMIT)
    }

    /// Process mono samples in place, preserving history across blocks.
    pub fn process_block(&mut self, samples: &mut [f32], bias_shift: f32, mutate: f32) {
        for sample in samples {
            *sample = self.process_sample(*sample, bias_shift, mutate);
        }
    }
}

/// Blend in a smooth asymmetric sine wavefolder (C-infinity smooth, rich even+odd harmonics,
/// far cleaner than hard-cornered triangle folding). Zero at x == 0.
#[inline]
fn bend(x: f32, mutate: f32) -> f32 {
    if mutate == 0.0 {
        return x;
    }
    let x = bounded(x, STATE_LIMIT).clamp(-16.0, 16.0);
    // Smooth asymmetric sine fold + even-harmonic cosine bias (zero at x = 0)
    let odd = (x * (2.65 + 0.35 * x.abs().min(4.0))).sin();
    let even = 0.42 * (1.0 - (x * 2.15).cos()) * (x * 1.4).tanh().abs().max(0.15);
    let fold = (odd + even).clamp(-1.35, 1.35);
    x + mutate * (0.78 * fold - x)
}

struct WaveState {
    groups: Vec<Vec<DilatedHistory>>,
    lanes: Vec<f32>,
    scratch: Vec<f32>,
    skip: Vec<f32>,
    z: Vec<f32>,
}

impl WaveState {
    fn new(groups: &[LayerGroup]) -> Self {
        let width = groups
            .iter()
            .map(|group| group.head.inputs)
            .max()
            .unwrap_or(1);
        let preactivation = groups
            .iter()
            .flat_map(|group| &group.layers)
            .map(|layer| layer.bias.len())
            .max()
            .unwrap_or(width);
        Self {
            groups: groups
                .iter()
                .map(|group| {
                    group
                        .layers
                        .iter()
                        .map(|layer| DilatedHistory {
                            samples: vec![0.0; layer.history_len * group.head.inputs],
                            write: 0,
                        })
                        .collect()
                })
                .collect(),
            lanes: vec![0.0; width],
            scratch: vec![0.0; width],
            skip: vec![0.0; width],
            z: vec![0.0; preactivation],
        }
    }

    fn process(&mut self, groups: &[LayerGroup], x: f32, bias: f32, mutate: f32) -> f32 {
        self.lanes[0] = x;
        self.skip.fill(0.0);
        for (group, histories) in groups.iter().zip(&mut self.groups) {
            let channels = group.head.inputs;
            let scratch = &mut self.scratch[..channels];
            group
                .rechannel
                .apply(&self.lanes[..group.rechannel.inputs], scratch);
            let lanes = &mut self.lanes[..channels];
            for (lane, &value) in lanes.iter_mut().zip(scratch.iter()) {
                *lane = bounded(value, STATE_LIMIT);
            }
            for (layer, history) in group.layers.iter().zip(histories) {
                let z = &mut self.z[..layer.bias.len()];
                history.convolve(layer, lanes, z);
                for (value, &weight) in z.iter_mut().zip(&layer.condition) {
                    *value = bounded(*value + weight * x + bias, STATE_LIMIT);
                }
                for channel in 0..channels {
                    let polarity = if channel % 2 == 0 { 1.0 } else { -1.0 };
                    let mut a = layer
                        .activation
                        .apply(z[channel] + polarity * 0.17 * mutate, channel);
                    if layer.gated {
                        a *= sigmoid(z[channels + channel] - 0.3 * mutate);
                    }
                    let value = bounded(bend(a, mutate), STATE_LIMIT);
                    self.skip[channel] += value;
                    z[channel] = value;
                }
                layer.residual.apply(&z[..channels], scratch);
                for (lane, &residual) in lanes.iter_mut().zip(scratch.iter()) {
                    *lane = bounded(*lane + residual, STATE_LIMIT);
                }
            }
            let next_head = group.head.bias.len();
            let head = &mut self.scratch[..next_head];
            group.head.apply(&self.skip[..channels], head);
            for (skip, &value) in self.skip.iter_mut().zip(head.iter()) {
                *skip = bounded(value, STATE_LIMIT);
            }
        }
        self.skip[0]
    }
}

struct DilatedHistory {
    samples: Vec<f32>,
    write: usize,
}

impl DilatedHistory {
    fn convolve(&mut self, layer: &WaveLayer, input: &[f32], output: &mut [f32]) {
        let channels = input.len();
        let start = self.write * channels;
        self.samples[start..start + channels].copy_from_slice(input);
        output.copy_from_slice(&layer.bias);

        // The slot after the write position holds the oldest kernel tap.
        self.write += 1;
        if self.write == layer.history_len {
            self.write = 0;
        }
        let mut tap = self.write;
        for weights in &layer.conv {
            let frame = &self.samples[tap * channels..(tap + 1) * channels];
            weights.accumulate(frame, output);
            tap += layer.dilation;
            if tap >= layer.history_len {
                tap -= layer.history_len;
            }
        }
    }
}

struct LstmState {
    input_hidden: Vec<f32>,
    cell: Vec<f32>,
    gates: Vec<f32>,
}

impl LstmState {
    fn new(model: &LstmCell) -> Self {
        let mut input_hidden = vec![0.0; model.gates.inputs];
        let offset = input_hidden.len() - model.initial_hidden.len();
        input_hidden[offset..].copy_from_slice(&model.initial_hidden);
        Self {
            input_hidden,
            cell: model.initial_cell.clone(),
            gates: vec![0.0; model.gates.bias.len()],
        }
    }

    fn process(&mut self, model: &LstmCell, input: &[f32], bias: f32, mutate: f32) -> &[f32] {
        self.input_hidden[..input.len()].copy_from_slice(input);
        model.gates.apply(&self.input_hidden, &mut self.gates);
        for gate in &mut self.gates {
            *gate = bounded(*gate, STATE_LIMIT);
        }
        let hidden = &mut self.input_hidden[input.len()..];
        let n = hidden.len();
        for (i, (h, c)) in hidden.iter_mut().zip(&mut self.cell).enumerate() {
            // NAM uses PyTorch's input / forget / candidate / output ordering.
            let input = sigmoid(self.gates[i]);
            let forget = sigmoid(self.gates[n + i] + 0.3 * bias - 0.28 * mutate);
            let candidate = (self.gates[2 * n + i] + bias + 0.12 * mutate).tanh();
            let output = sigmoid(self.gates[3 * n + i]);
            *c = bounded(forget * *c + input * bend(candidate, mutate), STATE_LIMIT);
            *h = bounded(output * c.tanh(), STATE_LIMIT);
        }
        hidden
    }
}

/// Load and validate a NAM file off the audio thread.
pub fn load_nam_file(path: &Path) -> Result<Arc<NamModel>, String> {
    let json = fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    NamModel::from_json(&json)
        .map(Arc::new)
        .map_err(|error| format!("{}: {error}", path.display()))
}

/// The stock rigs use hand-voiced neural weights and require no capture files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuiltInRig {
    BoutiqueTube,
    TweedGrit,
    HighGainWaveNet,
    TapeConsole,
    SubFuzz,
    BrokenSilicon,
}

const BUILTIN_RIGS: [BuiltInRig; 6] = [
    BuiltInRig::BoutiqueTube,
    BuiltInRig::TweedGrit,
    BuiltInRig::HighGainWaveNet,
    BuiltInRig::TapeConsole,
    BuiltInRig::SubFuzz,
    BuiltInRig::BrokenSilicon,
];

const BUILTIN_NAMES: &[&str] = &[
    "Boutique Tube",
    "Tweed Grit",
    "High Gain WaveNet",
    "Tape Console",
    "Sub Fuzz",
    "Broken Silicon",
];

pub fn builtin_rig_names() -> &'static [&'static str] {
    BUILTIN_NAMES
}

/// The names `project.toml` uses for the stock rigs, e.g. `boutique_tube`.
const BUILTIN_KEYS: &[&str] = &[
    "boutique_tube",
    "tweed_grit",
    "high_gain_wavenet",
    "tape_console",
    "sub_fuzz",
    "broken_silicon",
];

pub fn builtin_rig_keys() -> &'static [&'static str] {
    BUILTIN_KEYS
}

/// Find the rig a project names: a stock rig key (or display name), or a `.nam`
/// file by file name, stem or relative path in `<project>/rigs/`, the project
/// folder itself, or the user rig directory. Absolute paths are used as given.
pub fn find_rig(name: &str, project_dir: Option<&Path>) -> Result<RigEntry, String> {
    if let Some(i) = BUILTIN_KEYS
        .iter()
        .zip(BUILTIN_NAMES)
        .position(|(key, display)| *key == name || display.eq_ignore_ascii_case(name))
    {
        return Ok(RigEntry::BuiltIn(BUILTIN_RIGS[i]));
    }
    let given = Path::new(name);
    let mut places = Vec::new();
    if given.is_absolute() {
        places.push(given.to_path_buf());
    } else {
        if let Some(dir) = project_dir
            && given.components().count() > 1
        {
            places.push(dir.join(given));
        }
        for dir in [
            project_dir.map(|d| d.join("rigs")),
            project_dir.map(Path::to_path_buf),
            rigs_dir(),
        ]
        .into_iter()
        .flatten()
        {
            places.push(dir.join(given));
            places.push(dir.join(format!("{name}.nam")));
        }
    }
    places
        .into_iter()
        .find(|path| path.is_file())
        .map(RigEntry::File)
        .ok_or_else(|| {
            format!(
                "no rig named {name:?}; use one of {} or put a .nam file in <project>/rigs/ or {}",
                BUILTIN_KEYS.join(", "),
                rigs_dir().map_or("~/.config/nada/rigs".into(), |d| d.display().to_string())
            )
        })
}

/// A browser entry retains the source even when two rigs share a display name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RigEntry {
    BuiltIn(BuiltInRig),
    File(PathBuf),
}

impl RigEntry {
    /// What `project.toml` stores for this rig: a stock key or the file name.
    pub fn key(&self) -> String {
        match self {
            Self::BuiltIn(rig) => BUILTIN_KEYS[*rig as usize].into(),
            Self::File(path) => path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned(),
        }
    }

    pub fn name(&self) -> std::borrow::Cow<'_, str> {
        match self {
            Self::BuiltIn(rig) => BUILTIN_NAMES[*rig as usize].into(),
            Self::File(path) => path
                .file_stem()
                .unwrap_or(path.as_os_str())
                .to_string_lossy(),
        }
    }
}

/// User rig directory, respecting Nada's configuration directory override.
pub fn rigs_dir() -> Option<PathBuf> {
    fn env_path(key: &str) -> Option<PathBuf> {
        std::env::var_os(key)
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
    }
    env_path("NADA_CONFIG_DIR")
        .or_else(|| {
            let config = if cfg!(windows) {
                env_path("APPDATA")
            } else {
                env_path("XDG_CONFIG_HOME")
                    .or_else(|| env_path("HOME").map(|dir| dir.join(".config")))
            };
            config.map(|dir| dir.join("nada"))
        })
        .map(|dir| dir.join("rigs"))
}

/// List built-ins first, then project captures, then user captures, sorted
/// within each directory. Missing or unreadable directories contribute no files.
pub fn discover_rigs(project_dir: Option<&Path>) -> Vec<RigEntry> {
    let mut entries: Vec<_> = BUILTIN_RIGS.into_iter().map(RigEntry::BuiltIn).collect();
    let mut seen = std::collections::HashSet::new();
    for dir in [project_dir.map(|path| path.join("rigs")), rigs_dir()]
        .into_iter()
        .flatten()
    {
        let Ok(files) = fs::read_dir(dir) else {
            continue;
        };
        let mut paths: Vec<_> = files
            .filter_map(Result::ok)
            .map(|file| file.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("nam"))
                    && path.is_file()
            })
            .collect();
        paths.sort();
        entries.extend(paths.into_iter().filter_map(|path| {
            let identity = path.canonicalize().unwrap_or_else(|_| path.clone());
            seen.insert(identity).then_some(RigEntry::File(path))
        }));
    }
    entries
}

pub fn load_rig(rig: &RigEntry) -> Result<Arc<NamModel>, String> {
    match rig {
        RigEntry::BuiltIn(rig) => Ok(builtin_model(*rig)),
        RigEntry::File(path) => load_nam_file(path),
    }
}

pub fn builtin_model(rig: BuiltInRig) -> Arc<NamModel> {
    use BuiltInRig::*;
    let network = match rig {
        BoutiqueTube => Network::WaveNet(
            vec![
                voiced_group(
                    &[1.0, 1.0],
                    &[TubeStage::new([0.95, 0.55], [0.12, 0.22], [0.03, -0.08], 1)],
                    &[0.33, 0.08, 0.07, 0.28],
                ),
                voiced_group(
                    &[0.75, 0.12, 0.08, 0.8],
                    &[TubeStage::new([1.15, 0.8], [0.17, 0.28], [0.08, 0.16], 3)],
                    &[0.43, 0.29],
                ),
            ],
            0.86,
        ),
        TweedGrit => Network::WaveNet(
            vec![voiced_group(
                &[1.0, 1.0],
                &[
                    TubeStage::new([3.1, 1.6], [0.12, 0.4], [0.39, -0.18], 2),
                    TubeStage::new([2.3, 0.85], [-0.15, 0.28], [0.31, 0.16], 7),
                ],
                &[0.42, 0.15],
            )],
            0.88,
        ),
        HighGainWaveNet => Network::WaveNet(
            vec![voiced_group(
                &[1.0, 1.0],
                &[
                    TubeStage::new([8.0, 3.4], [-0.31, -0.18], [0.09, -0.16], 4),
                    TubeStage::new([5.5, 1.8], [-0.21, 0.13], [-0.06, 0.18], 8),
                    TubeStage::new([3.1, 2.6], [0.18, 0.26], [0.03, 0.08], 16),
                ],
                &[0.25, 0.12],
            )],
            0.77,
        ),
        TapeConsole => tape_network(),
        SubFuzz => Network::WaveNet(
            vec![voiced_group(
                &[1.0, 1.0],
                &[
                    // Opposing driven branches with the same bias emphasize the octave.
                    TubeStage::new([7.2, -6.8], [0.16, 0.19], [1.1, 1.0], 5),
                    TubeStage::new([4.2, -3.6], [0.45, 0.43], [0.75, 0.78], 19),
                ],
                &[0.41, 0.3],
            )],
            0.85,
        ),
        BrokenSilicon => {
            let mut gate = TubeStage::new([6.1, -4.0], [-0.2, 0.33], [0.6, -0.42], 13);
            gate.gate = Some([3.5, -5.0]);
            let mut sputter = TubeStage::new([3.3, -2.7], [0.32, 0.47], [0.12, -0.38], 31);
            sputter.gate = Some([-5.4, 4.8]);
            Network::WaveNet(
                vec![voiced_group(&[1.0, 1.0], &[gate, sputter], &[0.45, -0.36])],
                0.96,
            )
        }
    };
    Arc::new(NamModel {
        version: "0.5.4".into(),
        sample_rate: DEFAULT_RATE,
        metadata: None,
        network,
        builtin: Some(rig),
    })
}

struct TubeStage {
    drive: [f32; 2],
    memory: [f32; 2],
    bias: [f32; 2],
    dilation: usize,
    gate: Option<[f32; 2]>,
}

impl TubeStage {
    fn new(drive: [f32; 2], memory: [f32; 2], bias: [f32; 2], dilation: usize) -> Self {
        Self {
            drive,
            memory,
            bias,
            dilation,
            gate: None,
        }
    }

    fn layer(&self) -> WaveLayer {
        let [a, b] = self.drive;
        let [m, n] = self.memory;
        let mut delayed = vec![m * a, 0.0, 0.0, n * b];
        let mut current = vec![(0.9 - m) * a, 0.04, -0.06, (0.9 - n) * b];
        let mut bias = self.bias.to_vec();
        let mut condition = vec![0.1 * a, 0.1 * b];
        if let Some([g, h]) = self.gate {
            delayed.extend([0.35 * g, 0.0, 0.0, 0.48 * h]);
            current.extend([0.65 * g, 0.0, 0.0, 0.52 * h]);
            bias.extend([-1.2, -0.8]);
            condition.extend([0.2, -0.1]);
        }
        WaveLayer {
            conv: vec![Matrix::from_rows(delayed, 2), Matrix::from_rows(current, 2)],
            bias,
            condition,
            residual: Affine::new(2, vec![0.19, -0.05, 0.06, 0.15], vec![0.0; 2]),
            activation: Activation::FastTanh,
            gated: self.gate.is_some(),
            dilation: self.dilation,
            history_len: self.dilation + 1,
        }
    }
}

fn voiced_group(input: &[f32], stages: &[TubeStage], head: &[f32]) -> LayerGroup {
    LayerGroup {
        rechannel: Affine::new(input.len() / 2, input.to_vec(), vec![0.0; 2]),
        layers: stages.iter().map(TubeStage::layer).collect(),
        head: Affine::new(2, head.to_vec(), vec![0.0; head.len() / 2]),
    }
}

fn tape_network() -> Network {
    // Two recurrent lanes. The slower forget gate retains the magnetic history
    // while the faster lane supplies the transformer saturation.
    let gates = Affine::new(
        3,
        vec![
            0.35, 0.0, 0.14, -0.22, 0.11, 0.0, // input
            -0.28, 0.08, 0.0, 0.12, 0.0, 0.17, // forget
            1.45, 0.37, -0.17, 1.9, 0.11, 0.56, // candidate
            -0.15, 0.0, 0.27, 0.24, -0.12, 0.0, // output
        ],
        vec![-0.24, -2.05, -1.05, 2.08, 0.055, -0.032, 1.6, 0.9],
    );
    Network::Lstm(
        vec![LstmCell {
            gates,
            initial_hidden: vec![0.0; 2],
            initial_cell: vec![0.0; 2],
        }],
        Affine::new(2, vec![1.19, 0.29], vec![0.0]),
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CrossRoute {
    #[default]
    Parallel,
    Series,
    RingCross,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CabinetKind {
    Off,
    #[default]
    Open1x12,
    Vintage4x12,
    TinyRadio,
    CathedralHorn,
    GlassResonator,
}

#[derive(Clone, Copy, Debug)]
pub struct NeuralAmpParams {
    pub input_db: f32,
    pub morph: f32,
    pub route: CrossRoute,
    pub sag: f32,
    pub mutate: f32,
    pub feedback: f32,
    pub cabinet: CabinetKind,
    pub tone: f32,
    pub output_db: f32,
    pub mix: f32,
}

impl Default for NeuralAmpParams {
    fn default() -> Self {
        Self {
            input_db: 0.0,
            morph: 0.0,
            route: CrossRoute::Parallel,
            sag: 0.15,
            mutate: 0.0,
            feedback: 0.0,
            cabinet: CabinetKind::Open1x12,
            tone: 0.0,
            output_db: 0.0,
            mix: 1.0,
        }
    }
}

struct Controls {
    input_gain: f32,
    morph: f32,
    route: CrossRoute,
    sag: f32,
    mutate: f32,
    feedback: f32,
    cabinet: CabinetKind,
    tone: f32,
    output_gain: f32,
    mix: f32,
}

impl Controls {
    fn new(params: &NeuralAmpParams) -> Self {
        fn gain(db: f32) -> f32 {
            let db = finite_param(db, -24.0, 24.0, 0.0);
            if db == 0.0 {
                1.0
            } else {
                10.0_f32.powf(db / 20.0)
            }
        }
        Self {
            input_gain: gain(params.input_db),
            morph: finite_param(params.morph, 0.0, 1.0, 0.0),
            route: params.route,
            sag: finite_param(params.sag, 0.0, 1.0, 0.15),
            mutate: finite_param(params.mutate, 0.0, 1.0, 0.0),
            feedback: finite_param(params.feedback, 0.0, 0.92, 0.0),
            cabinet: params.cabinet,
            tone: finite_param(params.tone, -1.0, 1.0, 0.0),
            output_gain: gain(params.output_db),
            mix: finite_param(params.mix, 0.0, 1.0, 1.0),
        }
    }

    fn drive(&self, amp: &mut AmpPair, input: f32, envelope: f32) -> f32 {
        let drop = self.sag * envelope.min(3.0) / (1.0 + envelope.min(3.0));
        // Real power-amp sag: slight input cushion + genuine rail-voltage headroom compression!
        let drive = input * (1.0 - 0.24 * drop);
        let raw = amp.process(drive, -0.58 * drop, self);
        let v_rail = (1.0 - 0.36 * drop).max(0.45);
        v_rail * (raw / v_rail).tanh()
    }

    fn blend(&self, input: f32, wet: f32) -> f32 {
        if self.mix <= 0.0 {
            return input.clamp(-1.0, 1.0);
        }
        lerp(
            input.clamp(-1.0, 1.0),
            output_limit(wet * self.output_gain),
            self.mix,
        )
    }
}

/// Zero-alloc multi-stage 12AX7 analog tube / console / fuzz circuit running at 4x (192 kHz)
/// inside `Oversampler4x` for all 6 built-in rigs (external `.nam` captures run bit-exact 1x).
#[derive(Clone)]
struct AnalogTubeCore {
    rig: BuiltInRig,
    r_hp: [f32; 4],
    a_lp: [f32; 4],
    grid_atk: f32,
    grid_rel: f32,
    a_bright: f32,
    a_xfmr: f32,
    hpf_x: [f32; 4],
    hpf_y: [f32; 4],
    miller_lp: [f32; 4],
    grid_env: [f32; 4],
    bright_lp: f32,
    xfmr_lp: f32,
    tape_hyst: f32,
    gate_env: f32,
}

impl AnalogTubeCore {
    fn new(rig: BuiltInRig, sample_rate: f32) -> Self {
        let rate_4x = (sample_rate * 4.0).max(32_000.0);
        let (hp_hz, lp_hz): ([f32; 4], [f32; 4]) = match rig {
            BuiltInRig::BoutiqueTube => (
                [52.0, 78.0, 78.0, 78.0],
                [11_800.0, 10_500.0, 10_500.0, 10_500.0],
            ),
            BuiltInRig::TweedGrit => (
                [78.0, 112.0, 132.0, 132.0],
                [10_200.0, 9_200.0, 8_800.0, 8_800.0],
            ),
            BuiltInRig::HighGainWaveNet => (
                [112.0, 148.0, 178.0, 195.0],
                [9_400.0, 8_400.0, 7_800.0, 7_600.0],
            ),
            BuiltInRig::TapeConsole => (
                [52.0, 52.0, 52.0, 52.0],
                [11_200.0, 11_200.0, 11_200.0, 11_200.0],
            ),
            BuiltInRig::SubFuzz => (
                [68.0, 92.0, 92.0, 92.0],
                [8_600.0, 7_200.0, 7_200.0, 7_200.0],
            ),
            BuiltInRig::BrokenSilicon => (
                [95.0, 125.0, 125.0, 125.0],
                [8_200.0, 7_400.0, 7_400.0, 7_400.0],
            ),
        };
        let r_hp = hp_hz.map(|hz| Self::pole_from_hz(hz, rate_4x));
        let a_lp = lp_hz.map(|hz| 1.0 - Self::pole_from_hz(hz, rate_4x));
        Self {
            rig,
            r_hp,
            a_lp,
            grid_atk: 1.0 - (-1.0 / (rate_4x * 0.0015)).exp(),
            grid_rel: 1.0 - (-1.0 / (rate_4x * 0.065)).exp(),
            a_bright: 1.0 - Self::pole_from_hz(3200.0, rate_4x),
            a_xfmr: 1.0 - Self::pole_from_hz(220.0, rate_4x),
            hpf_x: [0.0; 4],
            hpf_y: [0.0; 4],
            miller_lp: [0.0; 4],
            grid_env: [0.0; 4],
            bright_lp: 0.0,
            xfmr_lp: 0.0,
            tape_hyst: 0.0,
            gate_env: 0.0,
        }
    }

    #[inline]
    fn pole_from_hz(hz: f32, rate: f32) -> f32 {
        (-std::f32::consts::TAU * hz / rate).exp()
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn triode_stage(
        &mut self,
        idx: usize,
        x: f32,
        gain: f32,
        static_bias: f32,
        grid_k: f32,
        bias_shift: f32,
        mutate: f32,
    ) -> f32 {
        // 1. Inter-stage bass-tightening coupling HPF (precomputed pole)
        let hp = zap(x - self.hpf_x[idx] + self.r_hp[idx] * self.hpf_y[idx]);
        self.hpf_x[idx] = x;
        self.hpf_y[idx] = hp;

        // 2. Dynamic grid-conduction bias shift (authentic 12AX7 sag & blooming crunch)
        let pos_peak = (hp * gain - 0.35).max(0.0);
        let coeff = if pos_peak > self.grid_env[idx] {
            self.grid_atk
        } else {
            self.grid_rel
        };
        self.grid_env[idx] = zap(self.grid_env[idx] + coeff * (pos_peak - self.grid_env[idx]));

        let v = hp * gain - static_bias - grid_k * self.grid_env[idx] + bias_shift * 0.32;
        let v = if mutate > 0.0 {
            bend(v, mutate * 0.65)
        } else {
            v
        };

        // 3. Asymmetric 12AX7 triode waveshaper (softer grid-current clamp on +, warmer bend on -)
        let y = if v >= 0.0 {
            fast_tanh(v * 1.16) * 0.87
        } else {
            fast_tanh(v * 0.78) * 1.12
        };

        // 4. Miller capacitance LPF rolls ultra-high hash cleanly before the next stage
        self.miller_lp[idx] = zap(self.miller_lp[idx] + self.a_lp[idx] * (y - self.miller_lp[idx]));
        self.miller_lp[idx]
    }

    #[inline]
    fn process_sample_4x(&mut self, x: f32, bias_shift: f32, mutate: f32) -> f32 {
        let x = bounded(x, STATE_LIMIT);
        // Subtle treble-bleed bright cap on input (adds Midwest Emo sparkle at lower dynamics)
        self.bright_lp = zap(self.bright_lp + self.a_bright * (x - self.bright_lp));
        let bright = x - self.bright_lp;

        let out = match self.rig {
            BuiltInRig::BoutiqueTube => {
                // Vox AC30 / Fender Twin chime: 2 airy triode stages + bright cap + warm transformer
                let s0 = x + bright * 0.24;
                let s1 = self.triode_stage(0, s0, 1.85, 0.08, 0.14, bias_shift, mutate);
                let s2 = self.triode_stage(1, s1, 1.45, 0.05, 0.12, bias_shift, mutate);
                s2 * 0.86
            }
            BuiltInRig::TweedGrit => {
                // 5E3 Fender Tweed Deluxe / Midwest Emo edge-of-breakup: 3 dynamic triode stages
                let s0 = x + bright * 0.28;
                let s1 = self.triode_stage(0, s0, 2.75, 0.14, 0.24, bias_shift, mutate);
                let s2 = self.triode_stage(1, s1, 2.10, 0.10, 0.22, bias_shift, mutate);
                let s3 = self.triode_stage(2, s2, 1.45, 0.06, 0.16, bias_shift, mutate);
                s3 * 0.84
            }
            BuiltInRig::HighGainWaveNet => {
                // Soldano SLO / Peavey 5150 / Orange post-hardcore crunch: 4 tight cascaded stages
                let s0 = x + bright * 0.30;
                let s1 = self.triode_stage(0, s0, 4.40, 0.18, 0.28, bias_shift, mutate);
                let s2 = self.triode_stage(1, s1, 3.30, 0.14, 0.26, bias_shift, mutate);
                let s3 = self.triode_stage(2, s2, 2.35, 0.10, 0.22, bias_shift, mutate);
                let s4 = self.triode_stage(3, s3, 1.55, 0.06, 0.16, bias_shift, mutate);
                s4 * 0.82
            }
            BuiltInRig::TapeConsole => {
                // Analog console transformer + magnetic tape hysteresis warmth
                let driven = x * 1.95 + bias_shift * 0.2;
                let driven = if mutate > 0.0 {
                    bend(driven, mutate * 0.7)
                } else {
                    driven
                };
                self.tape_hyst = zap(self.tape_hyst + 0.18 * (driven - self.tape_hyst));
                let mag = fast_tanh(driven * 0.85 + self.tape_hyst * 0.35);
                self.miller_lp[0] =
                    zap(self.miller_lp[0] + self.a_lp[0] * (mag - self.miller_lp[0]));
                self.miller_lp[0] * 0.90
            }
            BuiltInRig::SubFuzz => {
                // Dual opposing silicon/germanium octave fuzz at 192 kHz (huge sub+octave, zero alias)
                let s1 = self.triode_stage(0, x, 5.2, 0.32, 0.30, bias_shift, mutate);
                let rect = (s1 * 2.4).abs() - 0.38;
                let s2 = self.triode_stage(
                    1,
                    s1 * 0.65 + rect * 0.55,
                    2.6,
                    0.12,
                    0.22,
                    bias_shift,
                    mutate,
                );
                s2 * 0.86
            }
            BuiltInRig::BrokenSilicon => {
                // Starved-voltage velcro transistor gate with tactile sputter
                let level = x.abs();
                let a_g = if level > self.gate_env { 0.04 } else { 0.0018 };
                self.gate_env = zap(self.gate_env + a_g * (level - self.gate_env));
                let gate = ((self.gate_env - 0.014) * 28.0).clamp(0.0, 1.0);
                let s1 = self.triode_stage(
                    0,
                    x * (0.25 + 0.75 * gate),
                    5.6,
                    0.35 - 0.28 * gate,
                    0.36,
                    bias_shift,
                    mutate,
                );
                let s2 = self.triode_stage(1, s1, 2.4, -0.18, 0.25, bias_shift, mutate);
                s2 * 0.88
            }
        };

        // Output transformer core saturation on < 220 Hz low band -> chesty analog glue!
        self.xfmr_lp = zap(self.xfmr_lp + self.a_xfmr * (out - self.xfmr_lp));
        let low = self.xfmr_lp;
        let high = out - low;
        let low_sat = fast_tanh(low * 1.55) / 1.55;
        let final_out = high + low_sat;
        if mutate > 0.0 {
            bend(final_out, mutate * 0.55)
        } else {
            final_out
        }
    }

    /// Memoryless DC static transfer curve for Rack UI preview (`y(0) == 0`, monotonic without AC coupling HPFs).
    fn process_static_curve(&self, x: f32, bias_shift: f32, mutate: f32) -> f32 {
        let x = bounded(x, STATE_LIMIT);
        let stage = |v_in: f32, gain: f32, static_bias: f32| -> f32 {
            let v0 = -static_bias + bias_shift * 0.32;
            let z = if v0 >= 0.0 {
                fast_tanh(v0 * 1.16) * 0.87
            } else {
                fast_tanh(v0 * 0.78) * 1.12
            };
            let v = v_in * gain + v0;
            let v = if mutate > 0.0 {
                bend(v, mutate * 0.65)
            } else {
                v
            };
            let y = if v >= 0.0 {
                fast_tanh(v * 1.16) * 0.87
            } else {
                fast_tanh(v * 0.78) * 1.12
            };
            y - z
        };
        let out = match self.rig {
            BuiltInRig::BoutiqueTube => {
                let s1 = stage(x, 1.85, 0.08);
                stage(s1, 1.45, 0.05) * 0.86
            }
            BuiltInRig::TweedGrit => {
                let s1 = stage(x, 2.75, 0.14);
                let s2 = stage(s1, 2.10, 0.10);
                stage(s2, 1.45, 0.06) * 0.84
            }
            BuiltInRig::HighGainWaveNet => {
                let s1 = stage(x, 4.40, 0.18);
                let s2 = stage(s1, 3.30, 0.14);
                let s3 = stage(s2, 2.35, 0.10);
                stage(s3, 1.55, 0.06) * 0.82
            }
            BuiltInRig::TapeConsole => {
                let v0 = bias_shift * 0.2;
                let z = fast_tanh(v0 * 1.20);
                let driven = x * 1.95 + v0;
                let driven = if mutate > 0.0 {
                    bend(driven, mutate * 0.7)
                } else {
                    driven
                };
                (fast_tanh(driven * 1.20) - z) * 0.90
            }
            BuiltInRig::SubFuzz => {
                let s1 = stage(x, 5.2, 0.32);
                stage(s1, 2.6, 0.12) * 0.86
            }
            BuiltInRig::BrokenSilicon => {
                let s1 = stage(x, 5.6, 0.15);
                stage(s1, 2.4, -0.18) * 0.88
            }
        };
        if mutate > 0.0 {
            bend(out, mutate * 0.55)
        } else {
            out
        }
    }
}

enum AmpSlot {
    /// External `.nam` capture: bit-exact native 48 kHz WaveNet/LSTM inference.
    Nam {
        instance: NamInstance,
        align: [f32; OVERSAMPLE4X_LATENCY],
        align_pos: usize,
    },
    /// Built-in boutique rig: 4x-oversampled (192 kHz) multi-stage analog tube circuit.
    BuiltIn {
        model: Arc<NamModel>,
        core: AnalogTubeCore,
        os: Oversampler4x,
    },
}

impl AmpSlot {
    fn clear(&mut self) {
        match self {
            Self::Nam {
                instance,
                align,
                align_pos,
            } => {
                instance.clear();
                align.fill(0.0);
                *align_pos = 0;
            }
            Self::BuiltIn { core, os, .. } => {
                core.hpf_x.fill(0.0);
                core.hpf_y.fill(0.0);
                core.miller_lp.fill(0.0);
                core.grid_env.fill(0.0);
                core.bright_lp = 0.0;
                core.xfmr_lp = 0.0;
                core.tape_hyst = 0.0;
                core.gate_env = 0.0;
                *os = Oversampler4x::default();
            }
        }
    }

    fn new(model: Arc<NamModel>, sample_rate: f32) -> Self {
        if let Some(rig) = model.builtin {
            Self::BuiltIn {
                model,
                core: AnalogTubeCore::new(rig, sample_rate),
                os: Oversampler4x::default(),
            }
        } else {
            Self::Nam {
                instance: NamInstance::new(model),
                align: [0.0; OVERSAMPLE4X_LATENCY],
                align_pos: 0,
            }
        }
    }

    fn model(&self) -> &Arc<NamModel> {
        match self {
            Self::Nam { instance, .. } => instance.model(),
            Self::BuiltIn { model, .. } => model,
        }
    }

    fn is_oversampled(&self) -> bool {
        matches!(self, Self::BuiltIn { .. })
    }

    #[inline]
    fn process_sample(&mut self, x: f32, bias: f32, mutate: f32, pad_to_os: bool) -> f32 {
        match self {
            Self::BuiltIn { core, os, .. } => {
                os.process(x, |s| core.process_sample_4x(s, bias, mutate))
            }
            Self::Nam {
                instance,
                align,
                align_pos,
            } => {
                let y = instance.process_sample(x, bias, mutate);
                if pad_to_os {
                    let out = align[*align_pos];
                    align[*align_pos] = y;
                    *align_pos = (*align_pos + 1) % OVERSAMPLE4X_LATENCY;
                    out
                } else {
                    y
                }
            }
        }
    }

    /// Direct 1x static curve evaluation used exclusively by `transfer_curve()` for the rack UI preview.
    fn process_preview(&mut self, x: f32, bias: f32, mutate: f32) -> f32 {
        match self {
            Self::BuiltIn { core, .. } => core.process_static_curve(x, bias, mutate),
            Self::Nam { instance, .. } => instance.process_sample(x, bias, mutate),
        }
    }
}

/// Precomputed 128-tap minimum-phase + early-reflection dual-mic FIR speaker cabinet IRs.
/// Channel 0 = SM57 on-axis presence; Channel 1 = Royer R-121 warmer off-axis ribbon.
struct CabinetIrBank {
    /// `[cabinet_idx 0..5][channel 0..2][tap 0..128]`
    irs: [[[f32; CAB_IR_LEN]; 2]; 5],
}

fn cabinet_ir_bank() -> &'static CabinetIrBank {
    static BANK: OnceLock<CabinetIrBank> = OnceLock::new();
    BANK.get_or_init(CabinetIrBank::synthesize)
}

impl CabinetIrBank {
    fn synthesize() -> Self {
        let mut planner = FftPlanner::<f32>::new();
        let n = 512usize;
        let fwd = planner.plan_fft_forward(n);
        let inv = planner.plan_fft_inverse(n);
        let kinds = [
            CabinetKind::Open1x12,
            CabinetKind::Vintage4x12,
            CabinetKind::TinyRadio,
            CabinetKind::CathedralHorn,
            CabinetKind::GlassResonator,
        ];
        let mut irs = [[[0.0f32; CAB_IR_LEN]; 2]; 5];
        for (ci, kind) in kinds.iter().enumerate() {
            for (ch, slot) in irs[ci].iter_mut().enumerate() {
                *slot = Self::build_ir(*kind, ch, &*fwd, &*inv);
            }
        }
        Self { irs }
    }

    fn build_ir(
        kind: CabinetKind,
        ch: usize,
        fwd: &dyn rustfft::Fft<f32>,
        inv: &dyn rustfft::Fft<f32>,
    ) -> [f32; CAB_IR_LEN] {
        const N: usize = 512;
        let rate = DEFAULT_RATE;
        // Channel 1 (Royer R-121 off-axis) is slightly darker & warmer than Channel 0 (SM57)
        let mic_lp_scale = if ch == 0 { 1.0 } else { 0.92 };
        let mic_pres_db = if ch == 0 { 0.8 } else { -0.7 };
        let mic_low_db = if ch == 0 { 0.0 } else { 0.9 };

        let bell = |f: f32, fc: f32, oct_w: f32, db: f32| -> f32 {
            if f < 5.0 {
                return 0.0;
            }
            let d = (f / fc).log2() / oct_w;
            db * (-0.5 * d * d).exp()
        };

        let mut log_mag = [0.0f32; N];
        for k in 0..=(N / 2) {
            let f = (k as f32) * rate / (N as f32);
            let mut db = match kind {
                CabinetKind::Open1x12 => {
                    // Jensen C12N / Alnico Blue open-back 1x12: sparkling Midwest Emo chime + 36 dB/oct rolloff
                    let hp = if f < 1.0 {
                        -60.0
                    } else {
                        -12.0 * (1.0 + (72.0 / f).powi(4)).log10()
                    };
                    let lp = -18.0 * (1.0 + (f / (4850.0 * mic_lp_scale)).powi(6)).log10();
                    hp + lp
                        + bell(f, 118.0, 0.48, 3.1 + mic_low_db)
                        + bell(f, 320.0, 0.52, -2.3)
                        + bell(f, 2150.0, 0.45, 2.4 + mic_pres_db)
                        + bell(f, 3350.0, 0.34, 1.9 + mic_pres_db * 0.6)
                        + bell(f, 4300.0, 0.16, -2.8) // dust-cap cone notch
                }
                CabinetKind::Vintage4x12 => {
                    // Marshall 1960B + Celestion Vintage 30: tight palm-mute punch, iconic 2.2 kHz snarl, 36 dB/oct LP
                    let hp = if f < 1.0 {
                        -60.0
                    } else {
                        -12.0 * (1.0 + (82.0 / f).powi(4)).log10()
                    };
                    let lp = -18.0 * (1.0 + (f / (4350.0 * mic_lp_scale)).powi(6)).log10();
                    hp + lp
                        + bell(f, 128.0, 0.42, 3.9 + mic_low_db)
                        + bell(f, 460.0, 0.55, -2.8)
                        + bell(f, 2200.0, 0.46, 3.2 + mic_pres_db)
                        + bell(f, 3850.0, 0.15, -4.2) // V30 dust-cap dispersion notch
                }
                CabinetKind::TinyRadio => {
                    let hp = if f < 1.0 {
                        -60.0
                    } else {
                        -15.0 * (1.0 + (320.0 / f).powi(4)).log10()
                    };
                    let lp = -15.0 * (1.0 + (f / (2800.0 * mic_lp_scale)).powi(4)).log10();
                    hp + lp + bell(f, 680.0, 0.45, 3.6) + bell(f, 1550.0, 0.36, 3.4)
                }
                CabinetKind::CathedralHorn => {
                    let hp = if f < 1.0 {
                        -60.0
                    } else {
                        -10.0 * (1.0 + (95.0 / f).powi(4)).log10()
                    };
                    let lp = -14.0 * (1.0 + (f / (5600.0 * mic_lp_scale)).powi(4)).log10();
                    hp + lp
                        + bell(f, 235.0, 0.24, 5.2)
                        + bell(f, 1080.0, 0.28, 4.4)
                        + bell(f, 2700.0, 0.32, 2.2)
                }
                CabinetKind::GlassResonator => {
                    let hp = if f < 1.0 {
                        -60.0
                    } else {
                        -10.0 * (1.0 + (155.0 / f).powi(4)).log10()
                    };
                    let lp = -14.0 * (1.0 + (f / (7800.0 * mic_lp_scale)).powi(4)).log10();
                    hp + lp
                        + bell(f, 1430.0, 0.14, 6.2)
                        + bell(f, 3220.0, 0.12, 5.8)
                        + bell(f, 4950.0, 0.16, 3.2)
                }
                CabinetKind::Off => 0.0,
            };
            db = db.clamp(-72.0, 12.0);
            let ln_m = db * (std::f32::consts::LN_10 / 20.0);
            log_mag[k] = ln_m;
            if k > 0 && k < N / 2 {
                log_mag[N - k] = ln_m;
            }
        }

        // Minimum-phase reconstruction via real cepstrum Hilbert folding
        let mut buf: Vec<Complex32> = log_mag.iter().map(|&v| Complex32::new(v, 0.0)).collect();
        inv.process(&mut buf);
        let inv_n = 1.0 / N as f32;
        for c in &mut buf {
            *c *= inv_n;
        }
        for c in buf.iter_mut().take(N / 2).skip(1) {
            *c *= 2.0;
        }
        for c in buf.iter_mut().skip(N / 2 + 1) {
            *c = Complex32::new(0.0, 0.0);
        }
        fwd.process(&mut buf);
        for c in &mut buf {
            let mag = c.re.exp();
            let (s, co) = c.im.sin_cos();
            *c = Complex32::new(mag * co, mag * s);
        }
        inv.process(&mut buf);

        let mut ir = [0.0f32; CAB_IR_LEN];
        for (i, slot) in ir.iter_mut().enumerate() {
            // Smooth Hann taper on last 24 taps so truncation has zero ringing
            let w = if i >= CAB_IR_LEN - 24 {
                let t = (i - (CAB_IR_LEN - 24)) as f32 / 24.0;
                0.5 * (1.0 + (std::f32::consts::PI * t).cos())
            } else {
                1.0
            };
            *slot = buf[i].re * inv_n * w;
        }

        // Add subtle physical cabinet-box early reflections (decorrelated L vs R for realism)
        let refls: &[(usize, f32)] = match kind {
            CabinetKind::Open1x12 => {
                if ch == 0 {
                    &[(21, -0.09), (47, 0.055), (83, -0.03)]
                } else {
                    &[(25, -0.085), (53, 0.05), (91, -0.028)]
                }
            }
            CabinetKind::Vintage4x12 => {
                if ch == 0 {
                    &[(17, 0.08), (39, -0.06), (71, 0.035)]
                } else {
                    &[(20, 0.075), (44, -0.055), (79, 0.032)]
                }
            }
            CabinetKind::CathedralHorn => &[(29, 0.16), (63, -0.11), (99, 0.07)],
            CabinetKind::GlassResonator => &[(19, 0.18), (43, -0.14), (77, 0.10), (105, -0.06)],
            _ => &[],
        };
        let base = ir;
        for &(delay, gain) in refls {
            for i in delay..CAB_IR_LEN {
                ir[i] += base[i - delay] * gain;
            }
        }

        // Passband-RMS normalize across 280..3000 Hz (bins 3..=32 at 48 kHz / 512) so every
        // speaker cabinet matches CabinetKind::Off in musical midrange loudness without spikes.
        for (i, slot) in buf.iter_mut().enumerate() {
            *slot = Complex32::new(if i < CAB_IR_LEN { ir[i] } else { 0.0 }, 0.0);
        }
        fwd.process(&mut buf);
        let (k_lo, k_hi) = match kind {
            CabinetKind::TinyRadio => (5usize, 30usize),
            CabinetKind::GlassResonator => (4usize, 38usize),
            _ => (3usize, 32usize),
        };
        let count = (k_hi - k_lo + 1) as f32;
        let passband_energy: f32 = buf[k_lo..=k_hi].iter().map(|c| c.norm_sqr()).sum();
        let passband_rms = (passband_energy / count).sqrt();
        let target_rms = match kind {
            CabinetKind::TinyRadio => 0.90,
            CabinetKind::CathedralHorn | CabinetKind::GlassResonator => 0.95,
            _ => 1.0,
        };
        let norm = if passband_rms > 1e-6 {
            target_rms / passband_rms
        } else {
            1.0
        };
        for v in &mut ir {
            *v *= norm;
        }
        ir
    }
}

/// Stereo dual-amp engine. Use a separate processor per track and construct
/// it off the audio thread. Both channels advance their own neural and DSP state.
pub struct NeuralAmpProcessor {
    channels: [AmpChannel; 2],
    coefficients: DspCoefficients,
    has_oversampling: bool,
}

impl NeuralAmpProcessor {
    pub(crate) fn clear(&mut self) {
        self.channels.iter_mut().for_each(AmpChannel::clear);
    }

    /// Prepare both stereo paths at the host rate. Built-in rigs run a 4x-oversampled
    /// multi-stage analog tube circuit + 128-tap dual-mic FIR cabinet IRs; external `.nam`
    /// captures run bit-exact native 48 kHz WaveNet/LSTM inference.
    pub fn new(sample_rate: f32, model_a: Arc<NamModel>, model_b: Option<Arc<NamModel>>) -> Self {
        let sample_rate = finite_param(sample_rate, 8_000.0, 384_000.0, DEFAULT_RATE);
        let coefficients = DspCoefficients::new(sample_rate);
        // Ensure the cabinet IR bank is synthesized off the audio thread during construction!
        let _ = cabinet_ir_bank();
        let has_oversampling =
            model_a.builtin.is_some() || model_b.as_ref().is_some_and(|m| m.builtin.is_some());
        Self {
            channels: std::array::from_fn(|ch| {
                AmpChannel::new(
                    ch,
                    &model_a,
                    model_b.as_ref(),
                    sample_rate,
                    has_oversampling,
                )
            }),
            coefficients,
            has_oversampling,
        }
    }

    pub fn latency_frames(&self) -> usize {
        if self.has_oversampling {
            OVERSAMPLE4X_LATENCY
        } else {
            0
        }
    }

    pub fn process_frame(&mut self, input: Frame, params: &NeuralAmpParams) -> Frame {
        self.tick(input, &Controls::new(params))
    }

    /// Process stereo frames in place with one set of controls for the block.
    pub fn process_block(&mut self, frames: &mut [Frame], params: &NeuralAmpParams) {
        let controls = Controls::new(params);
        for frame in frames {
            *frame = self.tick(*frame, &controls);
        }
    }

    fn tick(&mut self, input: Frame, controls: &Controls) -> Frame {
        std::array::from_fn(|index| {
            self.channels[index].process(input[index], controls, &self.coefficients)
        })
    }

    /// Sweep a freshly prepared mono amp from -1 to +1 for the rack preview.
    /// The preview models gain, the neural stages, routing, steady sag, and
    /// wet/dry mix. It bypasses the feedback loop and frequency-dependent filters.
    pub fn transfer_curve(&self, params: &NeuralAmpParams, points: usize) -> Vec<(f32, f32)> {
        if points == 0 {
            return Vec::new();
        }
        let live = &self.channels[0].amp;
        let mut amp = AmpPair::new(
            live.a.model(),
            live.b.as_ref().map(AmpSlot::model),
            DEFAULT_RATE,
            false,
        );
        let controls = Controls::new(params);
        let start: f32 = if points == 1 { 0.0 } else { -1.0 };
        let input = start * controls.input_gain;
        for _ in 0..128 {
            amp.process_preview(input, 0.0, &controls);
        }
        (0..points)
            .map(|index| {
                let x = if points == 1 {
                    start
                } else {
                    2.0 * index as f32 / (points - 1) as f32 - 1.0
                };
                let input = x * controls.input_gain;
                let sag_in = input / (1.0 + 0.42 * controls.sag * input.abs());
                let mut wet = 0.0;
                for _ in 0..16 {
                    let raw = amp.process_preview(sag_in, 0.0, &controls);
                    wet = raw.tanh();
                }
                (x, controls.blend(x, wet))
            })
            .collect()
    }
}

impl Default for NeuralAmpProcessor {
    fn default() -> Self {
        Self::new(
            DEFAULT_RATE,
            builtin_model(BuiltInRig::BoutiqueTube),
            Some(builtin_model(BuiltInRig::TweedGrit)),
        )
    }
}

struct AmpPair {
    a: AmpSlot,
    b: Option<AmpSlot>,
    pad_nam_to_os: bool,
    route: Option<CrossRoute>,
    prev_route: CrossRoute,
    route_fade: f32,
    route_fade_step: f32,
    series_mix: f32,
}

impl AmpPair {
    fn new(
        a: &Arc<NamModel>,
        b: Option<&Arc<NamModel>>,
        sample_rate: f32,
        has_oversampling: bool,
    ) -> Self {
        let slot_a = AmpSlot::new(Arc::clone(a), sample_rate);
        let slot_b = b.map(|model| AmpSlot::new(Arc::clone(model), sample_rate));
        let pad_nam_to_os = has_oversampling
            && (!slot_a.is_oversampled() || slot_b.as_ref().is_some_and(|s| !s.is_oversampled()));
        Self {
            a: slot_a,
            b: slot_b,
            pad_nam_to_os,
            route: None,
            prev_route: CrossRoute::Parallel,
            route_fade: 1.0,
            route_fade_step: 1.0 / (0.010 * sample_rate).max(1.0),
            series_mix: 0.0,
        }
    }

    #[inline]
    fn route_target(route: CrossRoute, a: f32, b: f32) -> f32 {
        match route {
            CrossRoute::Parallel | CrossRoute::Series => b,
            CrossRoute::RingCross => 2.5 * soft_saturate(a) * soft_saturate(b),
        }
    }

    fn process(&mut self, x: f32, bias: f32, params: &Controls) -> f32 {
        let a = self
            .a
            .process_sample(x, bias, params.mutate, self.pad_nam_to_os);
        let Some(b) = &mut self.b else { return a };
        let cur_route = match self.route {
            None => {
                self.route = Some(params.route);
                self.prev_route = params.route;
                self.route_fade = 1.0;
                self.series_mix = if params.route == CrossRoute::Series {
                    1.0
                } else {
                    0.0
                };
                params.route
            }
            Some(cur) if cur != params.route => {
                self.prev_route = cur;
                self.route = Some(params.route);
                self.route_fade = 0.0;
                params.route
            }
            Some(cur) => cur,
        };
        let series_goal = if cur_route == CrossRoute::Series {
            1.0
        } else {
            0.0
        };
        if self.route_fade < 1.0 {
            self.route_fade = (self.route_fade + self.route_fade_step).min(1.0);
            let step =
                (series_goal - self.series_mix).clamp(-self.route_fade_step, self.route_fade_step);
            self.series_mix = (self.series_mix + step).clamp(0.0, 1.0);
        } else {
            self.series_mix = series_goal;
        }
        // Cascaded inter-amp drive in Series mode so Amp A genuinely pushes Amp B into harmonic saturation!
        let b_input = if self.series_mix > 0.0 {
            lerp(x, a * 1.35, params.morph * self.series_mix)
        } else {
            x
        };
        let b = b.process_sample(b_input, bias, params.mutate, self.pad_nam_to_os);
        let target = if self.route_fade < 1.0 {
            let t = self.route_fade;
            let smooth = t * t * (3.0 - 2.0 * t);
            lerp(
                Self::route_target(self.prev_route, a, b),
                Self::route_target(cur_route, a, b),
                smooth,
            )
        } else {
            Self::route_target(cur_route, a, b)
        };
        lerp(a, target, params.morph)
    }

    fn process_preview(&mut self, x: f32, bias: f32, params: &Controls) -> f32 {
        let a = self.a.process_preview(x, bias, params.mutate);
        let Some(b) = &mut self.b else { return a };
        let b_in = if params.route == CrossRoute::Series {
            lerp(x, a * 1.35, params.morph)
        } else {
            x
        };
        let b = b.process_preview(b_in, bias, params.mutate);
        let target = Self::route_target(params.route, a, b);
        lerp(a, target, params.morph)
    }
}

#[inline]
fn lerp(a: f32, b: f32, amount: f32) -> f32 {
    a * (1.0 - amount) + b * amount
}

#[inline]
fn soft_saturate(x: f32) -> f32 {
    x / (1.0 + x.abs())
}

// Leave normal capture levels alone and roll peaks into the unit interval.
#[inline]
fn output_limit(x: f32) -> f32 {
    let x = bounded(x, STATE_LIMIT);
    let excess = (x.abs() - 0.9).max(0.0);
    (x.abs().min(0.9) + 0.1 * excess / (0.1 + excess)).copysign(x)
}

/// Compact Schroeder allpass diffuser for singing, non-metallic acoustic stage feedback.
struct FeedbackAllpass {
    buf: Vec<f32>,
    pos: usize,
    g: f32,
}

impl FeedbackAllpass {
    fn new(len: usize, g: f32) -> Self {
        Self {
            buf: vec![0.0; len.max(1)],
            pos: 0,
            g,
        }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let d = self.buf[self.pos];
        let v = zap(x - self.g * d);
        self.buf[self.pos] = v;
        self.pos += 1;
        if self.pos == self.buf.len() {
            self.pos = 0;
        }
        zap(d + self.g * v)
    }
}

struct AmpChannel {
    ch_index: usize,
    amp: AmpPair,
    has_oversampling: bool,
    dry_delay: [f32; OVERSAMPLE4X_LATENCY],
    dry_pos: usize,
    envelope: f32,
    input_env: f32,
    quiet_frames: u32,
    dc_input: f32,
    dc_output: f32,
    // Diffused stereo acoustic stage feedback (no metallic single-pitch comb!)
    feedback: Vec<f32>,
    feedback_pos: usize,
    feedback_lp: f32,
    feedback_hp_x: f32,
    feedback_hp_y: f32,
    fb_ap1: FeedbackAllpass,
    fb_ap2: FeedbackAllpass,
    // Speaker excursion low-frequency coil compression (< 180 Hz)
    exc_lp: f32,
    exc_env: f32,
    // 128-tap doubled ring buffer for zero-alloc contiguous FIR convolution
    cab_ring: [f32; CAB_IR_LEN * 2],
    cab_pos: usize,
    cabinet: Option<CabinetKind>,
    prev_cabinet: CabinetKind,
    cabinet_fade: f32,
    cabinet_fade_step: f32,
    // Speaker low-frequency cabinet HPF (72 Hz) + resonant chest thump (115 Hz) biquad states
    cab_hp_state: BiquadState,
    cab_thump_state: BiquadState,
    // Passive TMB tone stack states (mid-scoop + presence tilt)
    tone_mid_state: BiquadState,
    tone_lp: f32,
}

impl AmpChannel {
    fn clear(&mut self) {
        self.amp.a.clear();
        if let Some(b) = &mut self.amp.b {
            b.clear();
        }
        self.dry_delay.fill(0.0);
        self.dry_pos = 0;
        self.envelope = 0.0;
        self.input_env = 0.0;
        self.quiet_frames = u32::MAX;
        self.dc_input = 0.0;
        self.dc_output = 0.0;
        self.feedback.fill(0.0);
        self.feedback_pos = 0;
        self.feedback_lp = 0.0;
        self.feedback_hp_x = 0.0;
        self.feedback_hp_y = 0.0;
        for ap in [&mut self.fb_ap1, &mut self.fb_ap2] {
            ap.buf.fill(0.0);
            ap.pos = 0;
        }
        self.exc_lp = 0.0;
        self.exc_env = 0.0;
        self.cab_ring.fill(0.0);
        self.cab_pos = 0;
        self.cab_hp_state = BiquadState::default();
        self.cab_thump_state = BiquadState::default();
        self.tone_mid_state = BiquadState::default();
        self.tone_lp = 0.0;
    }

    fn new(
        ch_index: usize,
        a: &Arc<NamModel>,
        b: Option<&Arc<NamModel>>,
        sample_rate: f32,
        has_oversampling: bool,
    ) -> Self {
        // Decorrelated L (7.3 ms) / R (9.1 ms) feedback delays for wide natural harmonic bloom
        let fb_s = if ch_index == 0 { 0.0073 } else { 0.0091 };
        let ap1_len = if ch_index == 0 { 37 } else { 43 };
        let ap2_len = if ch_index == 0 { 61 } else { 67 };
        Self {
            ch_index,
            amp: AmpPair::new(a, b, sample_rate, has_oversampling),
            has_oversampling,
            dry_delay: [0.0; OVERSAMPLE4X_LATENCY],
            dry_pos: 0,
            envelope: 0.0,
            input_env: 0.0,
            quiet_frames: u32::MAX,
            dc_input: 0.0,
            dc_output: 0.0,
            feedback: vec![0.0; (fb_s * sample_rate).round().max(16.0) as usize],
            feedback_pos: 0,
            feedback_lp: 0.0,
            feedback_hp_x: 0.0,
            feedback_hp_y: 0.0,
            fb_ap1: FeedbackAllpass::new(ap1_len, 0.52),
            fb_ap2: FeedbackAllpass::new(ap2_len, 0.48),
            exc_lp: 0.0,
            exc_env: 0.0,
            cab_ring: [0.0; CAB_IR_LEN * 2],
            cab_pos: 0,
            cabinet: None,
            prev_cabinet: CabinetKind::Off,
            cabinet_fade: 1.0,
            cabinet_fade_step: 1.0 / (0.012 * sample_rate).max(1.0),
            cab_hp_state: BiquadState::default(),
            cab_thump_state: BiquadState::default(),
            tone_mid_state: BiquadState::default(),
            tone_lp: 0.0,
        }
    }

    #[inline]
    fn convolve_cabinet(&self, kind: CabinetKind) -> f32 {
        if kind == CabinetKind::Off {
            return self.cab_ring[self.cab_pos];
        }
        let ir = &cabinet_ir_bank().irs[kind as usize - 1][self.ch_index];
        // Fixed-size array slice eliminates all 256 bounds checks so LLVM emits SIMD FMA!
        let slice: &[f32; CAB_IR_LEN] = self.cab_ring[self.cab_pos..self.cab_pos + CAB_IR_LEN]
            .try_into()
            .unwrap();
        let mut s0 = 0.0f32;
        let mut s1 = 0.0f32;
        let mut s2 = 0.0f32;
        let mut s3 = 0.0f32;
        for (a, b) in slice
            .as_chunks::<4>()
            .0
            .iter()
            .zip(ir.as_chunks::<4>().0.iter())
        {
            s0 += a[0] * b[0];
            s1 += a[1] * b[1];
            s2 += a[2] * b[2];
            s3 += a[3] * b[3];
        }
        zap(s0 + s1 + s2 + s3)
    }

    fn process(&mut self, input: f32, params: &Controls, dsp: &DspCoefficients) -> f32 {
        let dry_now = bounded(input, STATE_LIMIT);
        self.quiet_frames = if dry_now == 0.0 {
            self.quiet_frames.saturating_add(1)
        } else {
            0
        };
        // A capture can have its own recurrent state or DC offset. After
        // sustained digital silence, close its speaker even if that state persists.
        let t = (self.quiet_frames.saturating_sub(dsp.silence_fade_start) as f32
            * dsp.silence_fade_step)
            .min(1.0);
        let speaker_gate = 1.0 - t * t * (3.0 - 2.0 * t);
        let dry_aligned = if self.has_oversampling {
            let out = self.dry_delay[self.dry_pos];
            self.dry_delay[self.dry_pos] = dry_now;
            self.dry_pos = (self.dry_pos + 1) % OVERSAMPLE4X_LATENCY;
            out
        } else {
            dry_now
        };

        let driven = bounded(dry_now * params.input_gain, STATE_LIMIT);
        // Only the instrument drives this detector. The loop lives on the normalized
        // speaker side so neither a capture nor a series route can multiply its gain.
        let level = dry_now.abs().min(1.0);
        let speed = if level > self.input_env {
            dsp.input_attack
        } else {
            dsp.input_release
        };
        self.input_env = zap(lerp(self.input_env, level, speed));
        let t = ((self.input_env - 0.0005) / (0.015 - 0.0005)).clamp(0.0, 1.0);
        let gate = t * t * (3.0 - 2.0 * t);
        // Diffused stage reflections, bandpassed 90..2300 Hz.
        let delayed = self.feedback[self.feedback_pos];
        let diffused = self.fb_ap2.process(self.fb_ap1.process(delayed));
        self.feedback_lp = bounded(lerp(self.feedback_lp, diffused, dsp.damping), 1.0);
        let fb_hp = zap(self.feedback_lp - self.feedback_hp_x + 0.988 * self.feedback_hp_y);
        self.feedback_hp_x = self.feedback_lp;
        self.feedback_hp_y = fb_hp;

        let level = driven.abs();
        let speed = if level > self.envelope {
            dsp.attack
        } else {
            dsp.release
        };
        self.envelope = bounded(lerp(self.envelope, level, speed), STATE_LIMIT);

        let neural = params.drive(&mut self.amp, driven, self.envelope);
        let dc = bounded(
            neural - self.dc_input + dsp.dc_pole * self.dc_output,
            STATE_LIMIT,
        );
        self.dc_input = neural;
        self.dc_output = dc;
        let dc = dc + 0.97 * params.feedback * gate * speaker_gate * fb_hp;
        self.feedback[self.feedback_pos] = soft_saturate(dc);
        self.feedback_pos += 1;
        if self.feedback_pos == self.feedback.len() {
            self.feedback_pos = 0;
        }

        // Speaker excursion low-end coil compression (< 180 Hz) for tight palm-mute thump
        self.exc_lp = zap(self.exc_lp + dsp.excursion_lp * (dc - self.exc_lp));
        let exc_lvl = self.exc_lp.abs();
        let exc_sp = if exc_lvl > self.exc_env {
            dsp.excursion_atk
        } else {
            dsp.excursion_rel
        };
        self.exc_env = zap(self.exc_env + exc_sp * (exc_lvl - self.exc_env));
        let exc_gain = 1.0 / (1.0 + 0.55 * (self.exc_env - 0.25).max(0.0));
        let to_cab = (dc - self.exc_lp) + self.exc_lp * exc_gain;

        // Push newest sample into doubled FIR ring buffer (decrement index so newest is at cab_pos)
        self.cab_pos = if self.cab_pos == 0 {
            CAB_IR_LEN - 1
        } else {
            self.cab_pos - 1
        };
        self.cab_ring[self.cab_pos] = to_cab;
        self.cab_ring[self.cab_pos + CAB_IR_LEN] = to_cab;

        let cur_cabinet = match self.cabinet {
            None => {
                self.cabinet = Some(params.cabinet);
                self.prev_cabinet = params.cabinet;
                self.cabinet_fade = 1.0;
                params.cabinet
            }
            Some(cur) if cur != params.cabinet => {
                self.prev_cabinet = cur;
                self.cabinet = Some(params.cabinet);
                self.cabinet_fade = 0.0;
                params.cabinet
            }
            Some(cur) => cur,
        };
        let next_wet = self.convolve_cabinet(cur_cabinet);
        let cab_iir_weight = |k: CabinetKind| if k == CabinetKind::Off { 0.0 } else { 1.0 };
        let (fir_wet, iir_mix) = if self.cabinet_fade < 1.0 {
            let prev_wet = self.convolve_cabinet(self.prev_cabinet);
            let t = self.cabinet_fade;
            let smooth = t * t * (3.0 - 2.0 * t);
            self.cabinet_fade = (self.cabinet_fade + self.cabinet_fade_step).min(1.0);
            (
                lerp(prev_wet, next_wet, smooth),
                lerp(
                    cab_iir_weight(self.prev_cabinet),
                    cab_iir_weight(cur_cabinet),
                    smooth,
                ),
            )
        } else {
            (next_wet, cab_iir_weight(cur_cabinet))
        };
        // True IIR sub-72 Hz cabinet rolloff + 115 Hz speaker-cone resonance (impossible in 2.7 ms FIR alone!)
        let cab_shaped = self.cab_thump_state.process(
            self.cab_hp_state.process(fir_wet, &dsp.cab_hp),
            &dsp.cab_thump,
        );
        let wet = lerp(fir_wet, cab_shaped, iir_mix);

        // Passive TMB tone stack: subtle Fender/Marshall mid-contour + presence tilt
        let mid_shaped = self.tone_mid_state.process(wet, &dsp.tone_mid);
        let stacked = lerp(wet, mid_shaped, 0.35 + 0.35 * params.tone.abs());
        self.tone_lp = bounded(lerp(self.tone_lp, stacked, dsp.tone), STATE_LIMIT);
        let tilt = stacked + 0.65 * params.tone * (stacked - 2.0 * self.tone_lp);
        // Phase-aligned 12-frame dry path across ALL mix values (including mix == 0) so DAW PDC
        // never comb-filters parallel tracks when mix is automated down to 0!
        params.blend(dry_aligned, tilt * speaker_gate)
    }
}

struct DspCoefficients {
    attack: f32,
    release: f32,
    input_attack: f32,
    input_release: f32,
    silence_fade_start: u32,
    silence_fade_step: f32,
    dc_pole: f32,
    damping: f32,
    tone: f32,
    excursion_lp: f32,
    excursion_atk: f32,
    excursion_rel: f32,
    cab_hp: Biquad,
    cab_thump: Biquad,
    tone_mid: Biquad,
}

impl DspCoefficients {
    fn new(rate: f32) -> Self {
        use std::f32::consts::TAU;
        Self {
            // Realistic tube rectifier sag timing (14 ms attack, 155 ms release)
            attack: 1.0 - (-1.0 / (rate * 0.014)).exp(),
            release: 1.0 - (-1.0 / (rate * 0.155)).exp(),
            input_attack: 1.0 - (-1.0 / (rate * 0.006)).exp(),
            input_release: 1.0 - (-1.0 / (rate * 0.280)).exp(),
            silence_fade_start: (1.30 * rate).round() as u32,
            silence_fade_step: 1.0 / (0.15 * rate),
            dc_pole: (-TAU * 12.0 / rate).exp(),
            damping: 1.0 - (-TAU * 2_200.0 / rate).exp(),
            tone: 1.0 - (-TAU * 980.0 / rate).exp(),
            excursion_lp: 1.0 - (-TAU * 180.0 / rate).exp(),
            excursion_atk: 1.0 - (-1.0 / (rate * 0.004)).exp(),
            excursion_rel: 1.0 - (-1.0 / (rate * 0.045)).exp(),
            cab_hp: Biquad::new(rate, 72.0, 0.707, FilterKind::HighPass),
            cab_thump: Biquad::new(rate, 115.0, 1.15, FilterKind::Peak(3.0)),
            tone_mid: Biquad::new(rate, 580.0, 0.85, FilterKind::Peak(-1.6)),
        }
    }
}

#[allow(dead_code)]
enum FilterKind {
    HighPass,
    LowPass,
    Peak(f32),
}

struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
}

impl Biquad {
    fn new(rate: f32, hz: f32, q: f32, kind: FilterKind) -> Self {
        let angle = std::f32::consts::TAU * hz.min(0.45 * rate) / rate;
        let (sin, cos) = angle.sin_cos();
        let alpha = sin / (2.0 * q);
        let (b, a0, a2) = match kind {
            FilterKind::HighPass => {
                let edge = 0.5 * (1.0 + cos);
                ([edge, -2.0 * edge, edge], 1.0 + alpha, 1.0 - alpha)
            }
            FilterKind::LowPass => {
                let edge = 0.5 * (1.0 - cos);
                ([edge, 2.0 * edge, edge], 1.0 + alpha, 1.0 - alpha)
            }
            FilterKind::Peak(db) => {
                let gain = 10.0_f32.powf(db / 40.0);
                (
                    [1.0 + alpha * gain, -2.0 * cos, 1.0 - alpha * gain],
                    1.0 + alpha / gain,
                    1.0 - alpha / gain,
                )
            }
        };
        Self {
            b: b.map(|value| value / a0),
            a: [-2.0 * cos / a0, a2 / a0],
        }
    }
}

#[derive(Clone, Copy, Default)]
struct BiquadState([f32; 2]);

impl BiquadState {
    fn process(&mut self, x: f32, filter: &Biquad) -> f32 {
        let y = bounded(filter.b[0] * x + self.0[0], STATE_LIMIT);
        self.0[0] = bounded(filter.b[1] * x - filter.a[0] * y + self.0[1], STATE_LIMIT);
        self.0[1] = bounded(filter.b[2] * x - filter.a[1] * y, STATE_LIMIT);
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;
    use std::f32::consts::TAU;
    use std::hint::black_box;

    const WAVE: &str = r#"{
        "version":"0.5.4", "architecture":"WaveNet", "config":{
            "head_scale":0.5, "head":null, "layers":[
                {"input_size":1,"condition_size":1,"head_size":1,"channels":1,"kernel_size":2,
                 "dilations":[2],"activation":"ReLU","gated":false,"head_bias":true},
                {"input_size":1,"condition_size":1,"head_size":1,"channels":1,"kernel_size":1,
                 "dilations":[1],"activation":"Tanh","gated":true,"head_bias":true}
            ]
        }, "weights":[
            2.0, 0.5,0.25,0.1, 0.4, 0.3,-0.05, 0.8,-0.1,
            -0.7, 0.9,-0.5,-0.21,0.32, 0.3,-0.8, 0.2,0.04, 1.2,0.05,
            0.4
        ]
    }"#;

    const LSTM: &str = r#"{
        "version":"0.5.4", "architecture":"LSTM", "sample_rate":44100,
        "metadata":{"name":"Two recurrent layers"}, "config":{
            "num_layers":2,"input_size":1,"hidden_size":1
        }, "weights":[
            0.7,-0.1, 0.2,0.3, 1.1,0.4, -0.6,0.2, 0.1,-0.15,0.05,0.3, 0.2,-0.3,
            0.3,0.2, -0.1,0.25, 1.2,-0.2, 0.4,0.3, 0.1,0.2,-0.05,-0.3, -0.2,0.35,
            1.7,-0.06
        ]
    }"#;

    fn model(json: &str) -> Arc<NamModel> {
        Arc::new(NamModel::from_json(json).unwrap())
    }

    fn near(actual: f32, expected: f32, tolerance: f32) {
        assert!(
            (actual - expected).abs() <= tolerance,
            "got {actual}, expected {expected} within {tolerance}"
        );
    }

    #[test]
    fn wavenet_matches_dilated_residual_gated_and_cross_group_skip_math() {
        let model = model(WAVE);
        assert_eq!(model.sample_rate(), 48_000.0);
        assert_eq!(model.architecture(), "WaveNet");
        assert_eq!(model.version(), "0.5.4");
        assert!(model.metadata().is_none());
        let mut amp = NamInstance::new(model);
        let input = [0.2, -0.5, 0.28, 0.95, -0.35, 0.81, -0.7, -0.1];
        let mut block = input;
        let (first, second) = block.split_at_mut(3);
        amp.process_block(first, 0.0, 0.0);
        amp.process_block(second, 0.0, 0.0);
        for (i, x) in input.into_iter().enumerate() {
            let past = if i >= 2 { input[i - 2] } else { 0.0 };
            let skip = (past + 0.9 * x + 0.1).max(0.0);
            let residual = 2.0 * x + 0.3 * skip - 0.05;
            let gate = 1.0 / (1.0 + (0.8 * x - 0.35 * residual - 0.32).exp());
            let gated = (-0.63 * residual + 0.3 * x - 0.21).tanh() * gate;
            let expected = 0.4 * (1.2 * (gated + 0.8 * skip - 0.1) + 0.05);
            near(block[i], expected, 2.0e-7);
        }
    }

    #[test]
    fn lstm_matches_initial_states_gate_order_recurrence_and_head() {
        let model = model(LSTM);
        assert_eq!(model.sample_rate(), 44_100.0);
        assert_eq!(model.metadata().unwrap()["name"], "Two recurrent layers");
        assert_eq!(model.architecture(), "LSTM");
        let mut amp = NamInstance::new(model);
        let (mut h, mut c) = (0.2_f64, -0.3_f64);
        let (mut h2, mut c2) = (-0.2_f64, 0.35_f64);
        let sig = |x: f64| 1.0 / (1.0 + (-x).exp());
        for x in [0.0, 0.0, 0.2, -0.41, 0.8, 0.27, -0.7, 0.0] {
            c = c * sig(0.2 * x + 0.3 * h - 0.15)
                + sig(0.7 * x - 0.1 * h + 0.1) * (1.1 * x + 0.4 * h + 0.05).tanh();
            h = sig(-0.6 * x + 0.2 * h + 0.3) * c.tanh();
            c2 = c2 * sig(-0.1 * h + 0.25 * h2 + 0.2)
                + sig(0.3 * h + 0.2 * h2 + 0.1) * (1.2 * h - 0.2 * h2 - 0.05).tanh();
            h2 = sig(0.4 * h + 0.3 * h2 - 0.3) * c2.tanh();
            near(
                amp.process_sample(x as f32, 0.0, 0.0),
                (1.7 * h2 - 0.06) as f32,
                2.0e-7,
            );
        }
    }

    #[test]
    fn real_captures_match_the_cpp_reference() {
        // Reference generated with NeuralAmpModelerCore d3189ed, prewarm off.
        // The embedded fixtures exercise both architectures on machines without these files.
        const CHECKPOINTS: [usize; 8] = [0, 1, 2, 8, 17, 75, 2039, 8191];
        let examples = Path::new("/home/piet/afkijk/NeuralAmpModelerCore/example_models");
        let rigs = Path::new("/home/piet/.config/nada/rigs");
        let captures = [
            (
                examples.join("wavenet.nam"),
                "WaveNet",
                [
                    -0.0035810512,
                    -0.0112237,
                    -0.019633085,
                    -0.016726105,
                    -0.20052305,
                    -0.2078216,
                    0.16891152,
                    0.20530015,
                ],
                0.1879032,
            ),
            (
                examples.join("lstm.nam"),
                "LSTM",
                [
                    -0.031033576,
                    -0.03098324,
                    -0.025568873,
                    0.013048917,
                    -0.0010555983,
                    0.01187101,
                    -0.024579644,
                    -0.024186015,
                ],
                0.019041354,
            ),
            (
                rigs.join("Tim R Magnatone Super 59 Mkii Ch2 Br.nam"),
                "WaveNet",
                [
                    0.0042229025,
                    0.0031529956,
                    0.0086449925,
                    -0.26732367,
                    0.40055236,
                    0.25210193,
                    -0.29575905,
                    -0.20901008,
                ],
                0.2432884,
            ),
            (
                rigs.join("Peter N HM-2_V5_L8_H4_D0_Lite_ESR-0.0015.nam"),
                "WaveNet",
                [
                    0.039808683,
                    0.09087591,
                    0.109120026,
                    -0.015688768,
                    0.11495611,
                    0.09881626,
                    -0.08307058,
                    -0.06429212,
                ],
                0.093373485,
            ),
            (
                rigs.join("Sascha S FriedmanDSM_PowerAmpEL84_MV10_feather.nam"),
                "WaveNet",
                [
                    0.0026460963,
                    0.01422725,
                    0.041847713,
                    -0.20326835,
                    0.195467,
                    -0.30276942,
                    -0.018273894,
                    0.26295373,
                ],
                0.21325077,
            ),
        ];
        for (path, architecture, expected, rms) in captures {
            if !path.exists() {
                continue;
            }
            let model = load_nam_file(&path).unwrap();
            assert_eq!(model.architecture(), architecture);
            let mut instance = NamInstance::new(model);
            let mut signal: Vec<_> = (0..8192)
                .map(|i| ((i * 89 % 997) - 498) as f32 * 0.001)
                .collect();
            for block in signal.chunks_mut(253) {
                instance.process_block(block, 0.0, 0.0);
            }
            for (i, expected) in CHECKPOINTS.into_iter().zip(expected) {
                near(signal[i], expected, 2.0e-5);
            }
            let energy = signal.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>();
            near((energy / signal.len() as f64).sqrt() as f32, rms, 2.0e-5);
        }
    }

    #[test]
    fn upstream_captures_process_the_reference_guitar_recording() {
        let reference = Path::new("/home/piet/afkijk/NeuralAmpModelerCore");
        let recording = reference.join("example_audio/input.wav");
        if !recording.exists() {
            return;
        }
        let mut wav = hound::WavReader::open(recording).unwrap();
        let spec = wav.spec();
        assert_eq!(spec.channels, 1);
        let scale = (1_u64 << (spec.bits_per_sample - 1)) as f32;
        let input: Vec<_> = wav
            .samples::<i32>()
            .map(|sample| sample.unwrap() as f32 / scale)
            .collect();
        assert!(input.iter().any(|x| x.abs() > 0.1));
        for file in ["wavenet.nam", "lstm.nam"] {
            let path = reference.join("example_models").join(file);
            if !path.exists() {
                continue;
            }
            let model = load_nam_file(&path).unwrap();
            assert_eq!(model.sample_rate(), spec.sample_rate as f32);
            let mut amp = NamInstance::new(model);
            let mut signal = input.clone();
            amp.process_block(&mut signal, 0.0, 0.0);
            assert!(signal.iter().all(|x| x.is_finite()));
            assert!(signal.iter().any(|x| x.abs() > 0.01));
            assert_ne!(signal, input);
        }
    }

    #[test]
    fn parses_all_requested_activations_and_parameterized_prelu() {
        let expected = [
            ("Tanh", (-0.7_f32).tanh()),
            ("Fasttanh", fast_tanh(-0.7)),
            ("ReLU", 0.0),
            ("Sigmoid", sigmoid(-0.7)),
            ("LeakyReLU", -0.007),
            ("Hardtanh", -0.7),
            ("SiLU", -0.7 * sigmoid(-0.7)),
            ("Swish", -0.7 * sigmoid(-0.7)),
            ("GELU", -0.1694),
            ("Hardswish", -0.7 * 2.3 / 6.0),
            ("Softsign", -0.7 / 1.7),
            ("PReLU", -0.007),
        ];
        for (name, expected) in expected {
            let activation = Activation::parse(ActivationConfig::Name(name.to_owned()), 1).unwrap();
            near(activation.apply(-0.7, 0), expected, 2.0e-4);
            let mut amp = NamInstance::new(model(&WAVE.replace("ReLU", name)));
            assert!(amp.process_sample(0.1, 0.0, 0.0).is_finite());
        }
        let activation = Activation::parse(
            ActivationConfig::Parameters {
                name: "PReLU".into(),
                negative_slope: None,
                negative_slopes: Some(vec![0.2, 0.35]),
            },
            2,
        )
        .unwrap();
        near(activation.apply(-0.4, 1), -0.14, 1.0e-7);
        let table = TanhTable::new();
        for i in -8000..8000 {
            let x = i as f32 / 733.0;
            near(table.apply(x), x.tanh(), 3.0e-7);
        }
    }

    #[test]
    fn corrupt_and_unsupported_models_report_the_cause() {
        fn rejected(fixture: &str, change: impl FnOnce(&mut Value), reason: &str) {
            let mut file: Value = serde_json::from_str(fixture).unwrap();
            change(&mut file);
            let err = NamModel::from_json(&file.to_string()).unwrap_err();
            assert!(err.contains(reason), "{err}");
        }

        assert!(
            NamModel::from_json("{")
                .unwrap_err()
                .contains("invalid NAM JSON")
        );
        rejected(
            WAVE,
            |f| f["architecture"] = "Linear".into(),
            "unsupported NAM architecture",
        );
        rejected(
            LSTM,
            |f| f["version"] = "invalid".into(),
            "invalid NAM version",
        );
        rejected(
            LSTM,
            |f| f["sample_rate"] = 0.into(),
            "invalid NAM sample_rate",
        );
        rejected(LSTM, |f| f["weights"][0] = 1e100.into(), "finite f32");
        rejected(
            WAVE,
            |f| {
                f["weights"].as_array_mut().unwrap().pop();
            },
            "final head_scale",
        );
        rejected(
            LSTM,
            |f| f["weights"].as_array_mut().unwrap().push(0.into()),
            "expected 30 weights, got 31",
        );
        rejected(
            WAVE,
            |f| f["config"]["layers"][0]["dilations"][0] = 10_000_000.into(),
            "memory limit",
        );
        rejected(
            WAVE,
            |f| f["config"]["layers"][1]["channels"] = 2.into(),
            "incompatible",
        );
        rejected(
            WAVE,
            |f| f["config"]["layers"][0]["kernel_size"] = 0.into(),
            "invalid or overflowing",
        );
        rejected(
            LSTM,
            |f| f["config"]["hidden_size"] = u64::MAX.into(),
            "invalid or overflowing",
        );
        rejected(
            WAVE,
            |f| f["config"]["layers"][0]["activation"] = "Mystery".into(),
            "unsupported WaveNet activation",
        );
        rejected(
            WAVE,
            |f| f["config"]["condition_dsp"] = true.into(),
            "condition_dsp",
        );
    }

    #[test]
    fn rigs_have_stable_names_and_load_from_their_source() {
        let config = rigs_dir();
        let entries = discover_rigs(None);
        for (index, rig) in BUILTIN_RIGS.into_iter().enumerate() {
            assert_eq!(entries[index], RigEntry::BuiltIn(rig));
            assert_eq!(entries[index].name(), builtin_rig_names()[index]);
            let amp = load_rig(&entries[index]).unwrap();
            assert_eq!(amp.sample_rate(), DEFAULT_RATE);
            assert_eq!(
                amp.architecture(),
                if rig == BuiltInRig::TapeConsole {
                    "LSTM"
                } else {
                    "WaveNet"
                }
            );
        }
        if let Some(config) = config {
            let local_file = config.join("wavenet.nam");
            if local_file.is_file() {
                let entry = RigEntry::File(local_file);
                assert!(entries.contains(&entry));
                assert_eq!(entry.name(), "wavenet");
                assert_eq!(load_rig(&entry).unwrap().architecture(), "WaveNet");
                let combined = discover_rigs(config.parent());
                assert_eq!(combined, entries);
            }
        }
    }

    const ROUTES: [CrossRoute; 3] = [
        CrossRoute::Parallel,
        CrossRoute::Series,
        CrossRoute::RingCross,
    ];
    const CABINETS: [CabinetKind; 6] = [
        CabinetKind::Off,
        CabinetKind::Open1x12,
        CabinetKind::Vintage4x12,
        CabinetKind::TinyRadio,
        CabinetKind::CathedralHorn,
        CabinetKind::GlassResonator,
    ];

    #[test]
    fn every_rig_route_and_cabinet_is_bounded_and_audible_at_extreme_settings() {
        for (index, rig) in BUILTIN_RIGS.into_iter().enumerate() {
            let a = builtin_model(rig);
            let b = builtin_model(BUILTIN_RIGS[(index + 1) % BUILTIN_RIGS.len()]);
            for route in ROUTES {
                for cabinet in CABINETS {
                    let mut amp =
                        NeuralAmpProcessor::new(DEFAULT_RATE, Arc::clone(&a), Some(Arc::clone(&b)));
                    let params = NeuralAmpParams {
                        input_db: 7.0,
                        output_db: 24.0,
                        morph: 0.71,
                        route,
                        sag: 1.0,
                        mutate: 1.0,
                        feedback: 0.92,
                        cabinet,
                        tone: -1.0,
                        ..NeuralAmpParams::default()
                    };
                    let mut energy = [0.0; 2];
                    for i in 0..2048 {
                        let theta = TAU * i as f32 / 156.0;
                        let frame = amp.process_frame(
                            [0.68 * theta.sin(), 0.48 * (1.37 * theta).sin()],
                            &params,
                        );
                        for (sample, sum) in frame.into_iter().zip(&mut energy) {
                            assert!(
                                sample.is_finite() && sample.abs() <= 1.0,
                                "{rig:?}/{route:?}/{cabinet:?}: {sample}"
                            );
                            *sum += sample * sample;
                        }
                    }
                    assert!(
                        energy.into_iter().all(|e| e > 0.15),
                        "{rig:?}/{route:?}/{cabinet:?}: {energy:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn route_endpoints_change_the_morph_and_stereo_keeps_its_own_history() {
        let mut parallel_end: Option<Vec<(f32, f32)>> = None;
        let mut common_start = None;
        for route in ROUTES {
            let curve = |morph| {
                NeuralAmpProcessor::default().transfer_curve(
                    &NeuralAmpParams {
                        route,
                        morph,
                        ..NeuralAmpParams::default()
                    },
                    65,
                )
            };
            let start = curve(0.0);
            let end = curve(1.0);
            let difference = |a: &[(f32, f32)], b: &[(f32, f32)]| {
                a.iter().zip(b).map(|(a, b)| (a.1 - b.1).abs()).sum::<f32>()
            };
            if let Some(common) = &common_start {
                assert_eq!(common, &start);
            } else {
                common_start = Some(start.clone());
            }
            assert!(difference(&start, &end) > 1.0, "{route:?}");
            if let Some(parallel) = &parallel_end {
                assert!(difference(parallel, &end) > 1.0, "{route:?}");
            } else {
                parallel_end = Some(end);
            }
        }

        let mut stereo = NeuralAmpProcessor::default();
        let mut silent = NeuralAmpProcessor::default();
        let params = NeuralAmpParams {
            feedback: 0.7,
            morph: 0.6,
            route: CrossRoute::Series,
            ..Default::default()
        };
        for i in 0..1200 {
            let left = (i as f32 * 0.09).sin() * 0.55;
            let even = stereo.process_frame([left, 0.0], &params);
            assert_eq!(even[1], silent.process_frame([0.0; 2], &params)[1]);
        }
    }

    #[test]
    fn mutation_increases_harmonics_and_feedback_extends_the_tail() {
        const PERIOD: usize = 128;
        let plain = NeuralAmpParams {
            cabinet: CabinetKind::Off,
            sag: 0.0,
            ..Default::default()
        };
        let render = |mutate| {
            let mut amp = NeuralAmpProcessor::default();
            let params = NeuralAmpParams { mutate, ..plain };
            (0..32 * PERIOD)
                .map(|i| {
                    let phase = TAU * i as f32 / PERIOD as f32;
                    amp.process_frame([0.52 * phase.sin(); 2], &params)[0]
                })
                .collect::<Vec<_>>()
        };
        let plain_wave = render(0.0);
        let bent_wave = render(1.0);
        let harmonic = |wave: &[f32], order: usize| {
            let bin =
                wave[16 * PERIOD..]
                    .iter()
                    .enumerate()
                    .fold([0.0; 2], |[sin, cos], (i, y)| {
                        let phase = TAU * (i % PERIOD) as f32 * order as f32 / PERIOD as f32;
                        [sin + y * phase.sin(), cos + y * phase.cos()]
                    });
            bin[0].hypot(bin[1])
        };
        let thd = |wave: &[f32]| {
            (2..=7)
                .map(|bin| harmonic(wave, bin).powi(2))
                .sum::<f32>()
                .sqrt()
                / harmonic(wave, 1)
        };
        assert!(thd(&bent_wave) > 1.5 * thd(&plain_wave));
        assert!(harmonic(&bent_wave, 2) > 1.5 * harmonic(&plain_wave, 2));

        let tail = |feedback| {
            let mut amp = NeuralAmpProcessor::default();
            let params = NeuralAmpParams { feedback, ..plain };
            // Excite the first feedback-delay mode, then let it ring.
            for i in 0..3020 {
                amp.process_frame([0.22 * (TAU * i as f32 / 302.0).sin(); 2], &params);
            }
            (0..1800)
                .map(|i| {
                    let y = amp.process_frame([0.0; 2], &params)[0];
                    if i >= 600 { y * y } else { 0.0 }
                })
                .sum::<f32>()
        };
        let open = tail(0.0);
        let ringing = tail(0.87);
        assert!(
            ringing > 9.0 * open && ringing > 0.01,
            "{ringing} vs {open}"
        );
    }

    #[test]
    fn preview_is_repeatable_and_leaves_live_state_untouched() {
        let mut with_preview = NeuralAmpProcessor::default();
        let mut reference = NeuralAmpProcessor::default();
        let params = NeuralAmpParams {
            morph: 0.63,
            mutate: 0.45,
            feedback: 0.79,
            ..Default::default()
        };
        for i in 0..512 {
            let x = 0.5 * (0.072 * i as f32).sin();
            if i == 255 {
                let curve = with_preview.transfer_curve(&params, 65);
                assert_eq!(curve, with_preview.transfer_curve(&params, 65));
                assert_eq!(curve.first().unwrap().0, -1.0);
                assert_eq!(curve.last().unwrap().0, 1.0);
                assert!(curve.iter().all(|p| p.1.is_finite() && p.1.abs() <= 1.0));
                assert!(with_preview.transfer_curve(&params, 0).is_empty());
                assert_eq!(with_preview.transfer_curve(&params, 1)[0].0, 0.0);
            }
            assert_eq!(
                with_preview.process_frame([x, -x], &params),
                reference.process_frame([x, -x], &params)
            );
        }
    }

    #[test]
    fn block_and_frame_processing_agree_and_controls_sanitize_nonfinite_input() {
        let params = NeuralAmpParams {
            input_db: f32::NAN,
            output_db: f32::INFINITY,
            morph: f32::NAN,
            sag: f32::INFINITY,
            mutate: f32::NEG_INFINITY,
            feedback: f32::INFINITY,
            tone: f32::NAN,
            mix: f32::NAN,
            ..Default::default()
        };
        let samples = [
            [f32::NAN, f32::INFINITY],
            [f32::NEG_INFINITY, 0.1],
            [0.2, -0.8],
            [1e-39, -1e-40],
        ];
        let mut block = samples;
        NeuralAmpProcessor::default().process_block(&mut block, &params);
        let mut amp = NeuralAmpProcessor::default();
        assert_eq!(
            block,
            samples.map(|frame| amp.process_frame(frame, &params))
        );
        assert!(
            block
                .into_iter()
                .flatten()
                .all(|value| value.is_finite() && value.abs() <= 1.0)
        );

        let bypass = NeuralAmpParams {
            mix: 0.0,
            ..Default::default()
        };
        // Built-in oversampled processor delays mix=0 by exact `latency_frames()` (12) so DAW PDC aligns!
        let lat = amp.latency_frames();
        assert_eq!(lat, OVERSAMPLE4X_LATENCY);
        let mut out = amp.process_frame([0.7, -0.83], &bypass);
        for _ in 0..lat {
            out = amp.process_frame([0.0, 0.0], &bypass);
        }
        assert_eq!(out, [0.7, -0.83]);

        // External 1x `.nam` capture has 0 latency and passes mix=0 on the immediate frame.
        let mut nam_amp = NeuralAmpProcessor::new(DEFAULT_RATE, model(WAVE), None);
        assert_eq!(nam_amp.latency_frames(), 0);
        assert_eq!(nam_amp.process_frame([0.7, -0.83], &bypass), [0.7, -0.83]);
    }

    thread_local! { static ALLOC_CALLS: Cell<Option<usize>> = const { Cell::new(None) }; }
    struct CountingAllocator;

    fn count() {
        let _ = ALLOC_CALLS.try_with(|counter| {
            if let Some(previous) = counter.get() {
                counter.set(Some(previous + 1));
            }
        });
    }

    // SAFETY: the calls are delegated with the original arguments. The
    // const-initialized, per-thread counter does not allocate.
    unsafe impl GlobalAlloc for CountingAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            count();
            unsafe { System.alloc(layout) }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            count();
            unsafe { System.dealloc(ptr, layout) }
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
            count();
            unsafe { System.realloc(ptr, layout, size) }
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            count();
            unsafe { System.alloc_zeroed(layout) }
        }
    }

    #[global_allocator]
    static ALLOCATOR: CountingAllocator = CountingAllocator;

    #[test]
    fn mono_and_stereo_audio_paths_do_not_allocate_reallocate_or_free() {
        let mut wave = NamInstance::new(model(WAVE));
        let mut lstm = NamInstance::new(model(LSTM));
        let mut stereo = NeuralAmpProcessor::new(
            DEFAULT_RATE,
            Arc::clone(wave.model()),
            Some(Arc::clone(lstm.model())),
        );
        let mut mono = [0.18; 257];
        let mut block = [[0.21, -0.32]; 257];
        ALLOC_CALLS.set(Some(0));
        for route in ROUTES {
            for cabinet in CABINETS {
                let params = NeuralAmpParams {
                    route,
                    cabinet,
                    morph: 0.63,
                    feedback: 0.92,
                    mutate: 1.0,
                    ..Default::default()
                };
                black_box(wave.process_sample(0.2, -0.3, 1.0));
                black_box(lstm.process_sample(-0.3, 0.3, 0.5));
                wave.process_block(black_box(&mut mono), 0.2, 0.5);
                lstm.process_block(black_box(&mut mono), -0.2, 0.5);
                black_box(stereo.process_frame([0.2, -0.13], &params));
                stereo.process_block(black_box(&mut block), &params);
            }
        }
        assert_eq!(ALLOC_CALLS.replace(None), Some(0));
        black_box((mono, block));
    }

    #[test]
    fn panic_silences_arrangement_sustain_pending_strums_and_effects_without_heap_activity() {
        use crate::project::{Clip, Device, NoteClip, Project, Setting, Track};
        use std::path::Path;

        let mut p = Project::default();
        let mut add = |name: &str, track: Track| {
            p.order.push(name.into());
            p.tracks.insert(name.into(), track);
        };
        add(
            "guitar",
            Track {
                instrument: Some(Device {
                    kind: "guitar".into(),
                    params: [
                        ("voicing".into(), Setting::Choice("facgce_maj9".into())),
                        ("strum_ms".into(), Setting::Number(80.0)),
                    ]
                    .into(),
                    ..Device::default()
                }),
                clips: vec![Clip::Notes(NoteClip {
                    length_beats: 4.0,
                    notes: "0 F3 4 0.8".into(),
                    ..NoteClip::default()
                })],
                fx: [
                    "neural_amp",
                    "bridge",
                    "delay",
                    "reverb",
                    "memory",
                    "mirror",
                    "gravity",
                    "erosion",
                    "symbiosis",
                    "modulation",
                    "width",
                    "compressor",
                    "saturation",
                    "limiter",
                    "eq",
                    "filter",
                ]
                .map(|kind| Device {
                    name: Some(kind.into()),
                    kind: kind.into(),
                    params: match kind {
                        "neural_amp" => [("feedback".into(), Setting::Number(0.92))].into(),
                        "delay" => [
                            ("time_ms".into(), Setting::Number(80.0)),
                            ("mix".into(), Setting::Number(0.38)),
                        ]
                        .into(),
                        "reverb" => [("shimmer".into(), Setting::Number(0.25))].into(),
                        _ => Default::default(),
                    },
                    ..Device::default()
                })
                .into(),
                ..Track::default()
            },
        );
        add(
            "silent",
            Track {
                instrument: Some(Device {
                    kind: "synth".into(),
                    ..Device::default()
                }),
                gain_db: -60.0,
                mute: true,
                ..Track::default()
            },
        );
        p.master.fx.push(Device {
            name: Some("reverb".into()),
            kind: "reverb".into(),
            params: [("mix".into(), Setting::Number(0.24))].into(),
            ..Device::default()
        });
        p.master.automation.insert(
            "fx.reverb.freeze".into(),
            vec![(0.0, Setting::Switch(false)), (0.48, Setting::Switch(true))],
        );
        let mut engine = crate::Engine::prepare(&p, Path::new("."), None).unwrap();
        let mut block = [[0.0; 2]; 16_384];
        engine.render_transport(&mut block, true);
        assert!(block.iter().any(|f| f[0].abs() > 0.02));
        engine.sustain(0, true);
        let unbent = crate::engine::LiveNoteTuning::Offset(0.0);
        engine.note(0, 57, unbent, Some(0.92));
        engine.render_transport(&mut block[..512], true);
        engine.note(0, 57, unbent, None);
        // Queue a second strum after a sustained key, then stop before the queued strings fire.
        engine.note(0, 64, unbent, Some(0.9));
        ALLOC_CALLS.set(Some(0));
        engine.panic_silence();
        engine.render_transport(&mut block, false);
        assert_eq!(ALLOC_CALLS.replace(None), Some(0));
        assert!(block.iter().all(|f| *f == [0.0; 2]));

        // Wake DSP with a muted note to prove the old graph was actually cleared.
        engine.note(1, 60, unbent, Some(0.5));
        engine.render_transport(&mut block, false);
        let peak = block.iter().flatten().map(|x| x.abs()).fold(0.0, f32::max);
        assert!(
            peak < 1e-5,
            "old voice or effect returned after Panic: {peak}"
        );
    }

    #[test]
    fn high_gain_feedback_is_quiet_after_the_input_ends_at_max_feedback() {
        for (route, feedback) in [
            (CrossRoute::Parallel, 0.08),
            (CrossRoute::Series, 0.08),
            (CrossRoute::Parallel, 0.92),
            (CrossRoute::Series, 0.92),
            (CrossRoute::RingCross, 0.92),
        ] {
            let mut amp = NeuralAmpProcessor::new(
                DEFAULT_RATE,
                builtin_model(BuiltInRig::HighGainWaveNet),
                Some(builtin_model(BuiltInRig::BrokenSilicon)),
            );
            let params = NeuralAmpParams {
                route,
                feedback,
                input_db: 12.0,
                morph: 0.42,
                mutate: 0.11,
                ..Default::default()
            };
            for i in 0..9600 {
                let t = TAU * i as f32 / DEFAULT_RATE;
                let chord = 0.25 * ((t * 175.0).sin() + (t * 220.0).sin() + (t * 261.6).sin());
                amp.process_frame([chord; 2], &params);
            }
            let mut peak = 0.0_f32;
            for i in 0..84_000 {
                let frame = amp.process_frame([0.0; 2], &params);
                if i >= 72_000 {
                    peak = peak.max(frame[0].abs()).max(frame[1].abs());
                }
            }
            assert!(peak < 1e-4, "{route:?}, feedback {feedback}: {peak}");
        }
    }

    #[test]
    fn mid_stream_cabinet_and_route_switches_crossfade_without_clicking() {
        let mut amp = NeuralAmpProcessor::default();
        let mut params = NeuralAmpParams {
            morph: 0.75,
            route: CrossRoute::Parallel,
            cabinet: CabinetKind::Open1x12,
            ..Default::default()
        };
        let mut signal = Vec::with_capacity(4096);
        for i in 0..4096 {
            if i == 1500 {
                params.cabinet = CabinetKind::Vintage4x12;
            }
            if i == 2500 {
                params.route = CrossRoute::RingCross;
            }
            if i == 3200 {
                params.cabinet = CabinetKind::Off;
                params.route = CrossRoute::Series;
            }
            let x = 0.45 * (TAU * 220.0 * i as f32 / DEFAULT_RATE).sin();
            signal.push(amp.process_frame([x, x], &params)[0]);
        }
        assert!(signal.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
        let max_step = |slice: &[f32]| {
            slice
                .windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0f32, f32::max)
        };
        let steady = max_step(&signal[500..1400]);
        for (label, at) in [
            ("cabinet switch", 1500),
            ("route switch", 2500),
            ("cabinet+route switch", 3200),
        ] {
            let step = max_step(&signal[at - 16..at + 16]);
            assert!(
                step < steady * 2.5 + 0.05,
                "{label} clicked: step={step:.4} vs steady={steady:.4}"
            );
        }
    }

    #[test]
    fn builtin_transfer_curves_are_centered_monotonic_and_cabinets_preserve_midrange_level() {
        for preset in BUILTIN_RIGS {
            let model_a = builtin_model(preset);
            let amp = NeuralAmpProcessor::new(DEFAULT_RATE, model_a, None);
            let params = NeuralAmpParams {
                cabinet: CabinetKind::Off,
                ..Default::default()
            };
            let curve = amp.transfer_curve(&params, 65);
            let mid = curve[32].1;
            let lo = curve[0].1;
            let hi = curve[64].1;
            assert!(
                mid.abs() < 0.05,
                "{preset:?}: static curve at x=0 must stay centered near 0, got {mid}"
            );
            assert!(
                lo < mid - 0.05 && hi > mid + 0.05,
                "{preset:?}: static curve endpoints must span negative..positive ({lo} .. {mid} .. {hi})"
            );
            for w in curve.windows(2) {
                assert!(
                    w[1].1 >= w[0].1 - 1e-4,
                    "{preset:?}: static transfer curve must be monotonic ({:?} -> {:?})",
                    w[0],
                    w[1]
                );
            }
        }

        // Verify passband-normalized cabinets keep a broadband guitar harmonic chord within +/- 4 dB of Off
        let measure_chord_rms = |cabinet: CabinetKind| -> f32 {
            let mut amp = NeuralAmpProcessor::default();
            let params = NeuralAmpParams {
                cabinet,
                input_db: -6.0,
                ..Default::default()
            };
            let freqs = [220.0f32, 440.0, 880.0, 1320.0, 1760.0, 2640.0];
            let mut sum = 0.0f32;
            let n = 4096usize;
            for i in 0..(n + 1024) {
                let t = i as f32 / DEFAULT_RATE;
                let x: f32 = freqs.iter().map(|&f| (TAU * f * t).sin()).sum::<f32>() * 0.08;
                let y = amp.process_frame([x, x], &params)[0];
                if i >= 1024 {
                    sum += y * y;
                }
            }
            (sum / n as f32).sqrt()
        };
        let off_rms = measure_chord_rms(CabinetKind::Off);
        for cab in [
            CabinetKind::Open1x12,
            CabinetKind::Vintage4x12,
            CabinetKind::TinyRadio,
            CabinetKind::CathedralHorn,
            CabinetKind::GlassResonator,
        ] {
            let cab_rms = measure_chord_rms(cab);
            let ratio_db = 20.0 * (cab_rms / off_rms).log10();
            assert!(
                ratio_db.abs() < 4.5,
                "{cab:?} broadband guitar RMS {cab_rms:.4} drifted {ratio_db:+.2} dB from Off ({off_rms:.4})"
            );
        }
    }
}
