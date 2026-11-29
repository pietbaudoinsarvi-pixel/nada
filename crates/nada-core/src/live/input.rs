//! A bounded input stream. Drain it on the control thread while recording.
use super::device::enable_ftz_daz;
use crate::{Frame, SAMPLE_RATE};
use cpal::{
    Device, Sample, SampleFormat, SizedSample, Stream, StreamConfig, SupportedStreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use rtrb::{Consumer, Producer, RingBuffer};
use serde::{Deserialize, Serialize};
use std::sync::{
    Arc,
    atomic::{
        AtomicBool, AtomicU32,
        Ordering::{Acquire, Relaxed, Release},
    },
};

/// One-based input numbers, in the order they should appear in the take.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum InputChannels {
    Mono(u16),
    Stereo(u16, u16),
}

impl InputChannels {
    pub fn first(available: u16) -> Self {
        if available >= 2 {
            Self::Stereo(1, 2)
        } else {
            Self::Mono(1)
        }
    }

    pub fn fits(self, available: u16) -> bool {
        let valid = |n| n > 0 && n <= available;
        match self {
            Self::Mono(n) => valid(n),
            Self::Stereo(left, right) => valid(left) && valid(right) && left != right,
        }
    }
}

fn input_config(name: Option<&str>) -> Result<(Device, SupportedStreamConfig), String> {
    let host = cpal::default_host();
    let device = match name {
        Some(name) => host
            .input_devices()
            .map_err(|e| e.to_string())?
            .find(|device| device.id().is_ok_and(|id| id.to_string() == name))
            .ok_or_else(|| format!("No input device named {name:?}"))?,
        None => host
            .default_input_device()
            .ok_or("No default input device")?,
    };
    #[cfg(target_os = "linux")]
    if let Some(card) = name.and_then(|id| id.strip_prefix("alsa:plughw:")) {
        // plughw can manufacture extra channels. Ask the underlying hardware for
        // its width, then use plughw at that width for sample-format conversion.
        let width = {
            let pcm = alsa::PCM::new(&format!("hw:{card}"), alsa::Direction::Capture, true)
                .map_err(|e| e.to_string())?;
            alsa::pcm::HwParams::any(&pcm)
                .and_then(|params| params.get_channels_max())
                .map_err(|e| e.to_string())?
        };
        let config = device
            .supported_input_configs()
            .map_err(|e| e.to_string())?
            .filter(|config| u32::from(config.channels()) == width)
            .max_by(|a, b| a.cmp_default_heuristics(b))
            .map(|config| {
                config
                    .try_with_standard_sample_rate()
                    .unwrap_or_else(|| config.with_max_sample_rate())
            })
            .ok_or_else(|| format!("No input configuration with {width} channels"))?;
        return Ok((device, config));
    }
    let config = device.default_input_config().map_err(|e| e.to_string())?;
    Ok((device, config))
}

pub struct Input {
    stream: Stream,
    queue: Consumer<Frame>,
    failed: Arc<AtomicBool>,
    peaks: Arc<[AtomicU32; 2]>,
    pub sample_rate: u32,
    pub channels: u16,
}

impl Input {
    pub fn channel_count(name: Option<&str>) -> Result<u16, String> {
        input_config(name).map(|(_, config)| config.channels())
    }

    pub fn open(name: Option<&str>, choice: Option<InputChannels>) -> Result<Self, String> {
        Self::open_monitored(name, choice, None)
    }

    /// Open an input stream with optional lock-free passthrough monitoring into `Live`.
    pub fn open_monitored(
        name: Option<&str>,
        choice: Option<InputChannels>,
        monitor: Option<Producer<Frame>>,
    ) -> Result<Self, String> {
        let (device, supported) = input_config(name)?;
        let available = supported.channels();
        let choice = choice.unwrap_or_else(|| InputChannels::first(available));
        if !choice.fits(available) {
            return Err(format!(
                "The selected recording channels are unavailable. Choose from the {available} input channels in Studio settings."
            ));
        }
        let (numbers, channels) = match choice {
            InputChannels::Mono(n) => ([n, n], 1),
            InputChannels::Stereo(left, right) => ([left, right], 2),
        };
        let indices = numbers.map(|n| usize::from(n - 1));
        let format = supported.sample_format();
        let config: StreamConfig = supported.into();
        if config.channels == 0 || config.sample_rate == 0 {
            return Err(format!(
                "Unsupported audio input configuration: {} channels at {} Hz",
                config.channels, config.sample_rate
            ));
        }
        let (tx, queue) = RingBuffer::new(config.sample_rate as usize * 4);
        let failed = Arc::new(AtomicBool::new(false));
        let peaks = Arc::new([AtomicU32::new(0), AtomicU32::new(0)]);
        macro_rules! build {
            ($($variant:ident => $sample:ty),* $(,)?) => { match format {
                $(SampleFormat::$variant => stream::<$sample>(&device, config, indices, tx, monitor, peaks.clone(), failed.clone()),)*
                _ => Err(format!("Unsupported input sample format {format}")),
            } }
        }
        let stream = build!(
            F32 => f32, F64 => f64,
            I8 => i8, I16 => i16, I24 => cpal::I24, I32 => i32, I64 => i64,
            U8 => u8, U16 => u16, U24 => cpal::U24, U32 => u32, U64 => u64,
        )?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Self {
            stream,
            queue,
            failed,
            peaks,
            sample_rate: config.sample_rate,
            channels,
        })
    }

    /// Stereo peak levels (`0.0..`) captured since the previous call, atomically reset.
    pub fn input_peaks(&self) -> [f32; 2] {
        [
            f32::from_bits(self.peaks[0].swap(0, Relaxed)),
            f32::from_bits(self.peaks[1].swap(0, Relaxed)),
        ]
    }

    /// Append buffered frames before reporting a capture fault.
    pub fn drain(&mut self, target: &mut Vec<Frame>) -> Result<(), String> {
        drain(&mut self.queue, &self.failed, target)
    }

    /// Close the stream and append any remaining frames, including after a fault.
    pub fn finish(mut self, target: &mut Vec<Frame>) -> Result<(), String> {
        // Closing the stream stops the callback even on devices that cannot pause.
        drop(self.stream);
        drain(&mut self.queue, &self.failed, target)
    }
}

fn drain(
    queue: &mut Consumer<Frame>,
    failed: &AtomicBool,
    target: &mut Vec<Frame>,
) -> Result<(), String> {
    let count = queue.slots();
    let chunk = queue.read_chunk(count).expect("available frames");
    let (a, b) = chunk.as_slices();
    target.extend_from_slice(a);
    target.extend_from_slice(b);
    chunk.commit_all();
    if failed.load(Acquire) {
        return Err("Audio capture stopped or samples were dropped.".into());
    }
    Ok(())
}

struct InputFeed {
    queue: Producer<Frame>,
    monitor: Option<Monitor>,
    peaks: Arc<[AtomicU32; 2]>,
    failed: Arc<AtomicBool>,
}

impl InputFeed {
    fn record(&mut self, frames: impl Iterator<Item = Frame>) {
        let mut peak = [0.0f32; 2];
        for frame in frames {
            if self.failed.load(Acquire) {
                break;
            }
            if self.queue.push(frame).is_err() {
                self.failed.store(true, Release);
                break;
            }
            peak[0] = peak[0].max(frame[0].abs());
            peak[1] = peak[1].max(frame[1].abs());
            if let Some(monitor) = &mut self.monitor {
                monitor.push(frame);
            }
        }
        self.peaks[0].fetch_max(peak[0].to_bits(), Relaxed);
        self.peaks[1].fetch_max(peak[1].to_bits(), Relaxed);
    }
}

struct Monitor {
    queue: Producer<Frame>,
    input_rate: u64,
    phase: u64,
    previous: Option<Frame>,
}

impl Monitor {
    fn push(&mut self, frame: Frame) {
        if self.input_rate == u64::from(SAMPLE_RATE) {
            let _ = self.queue.push(frame);
            return;
        }
        // Use one input frame of latency so interpolation needs no lookahead.
        // Carry the fractional phase across callbacks without rounding drift.
        let previous = self.previous.replace(frame).unwrap_or(frame);
        self.phase += u64::from(SAMPLE_RATE);
        while self.phase >= self.input_rate {
            self.phase -= self.input_rate;
            let back = self.phase as f32 / SAMPLE_RATE as f32;
            let sample = std::array::from_fn(|i| (1.0 - back) * frame[i] + back * previous[i]);
            let _ = self.queue.push(sample);
        }
    }
}

fn stream<T: SizedSample>(
    device: &Device,
    config: StreamConfig,
    indices: [usize; 2],
    queue: Producer<Frame>,
    monitor: Option<Producer<Frame>>,
    peaks: Arc<[AtomicU32; 2]>,
    failed: Arc<AtomicBool>,
) -> Result<Stream, String>
where
    f32: cpal::FromSample<T>,
{
    let channels = config.channels as usize;
    if channels == 0 || indices[0] >= channels || indices[1] >= channels {
        return Err(format!(
            "Selected input channels {:?} out of range for {channels}-channel stream",
            indices
        ));
    }
    let mut feed = InputFeed {
        queue,
        monitor: monitor.map(|queue| Monitor {
            queue,
            input_rate: u64::from(config.sample_rate),
            phase: 0,
            previous: None,
        }),
        peaks,
        failed: failed.clone(),
    };
    let mut ftz_set = false;
    device
        .build_input_stream(
            config,
            move |samples: &[T], _| {
                if !ftz_set {
                    enable_ftz_daz();
                    ftz_set = true;
                }
                feed.record(select_frames(samples, channels, indices));
            },
            move |_| failed.store(true, Release),
            None,
        )
        .map_err(|e| e.to_string())
}

fn select_frames<T: SizedSample>(
    samples: &[T],
    width: usize,
    indices: [usize; 2],
) -> impl Iterator<Item = Frame>
where
    f32: cpal::FromSample<T>,
{
    samples.chunks_exact(width).map(move |frame| {
        indices.map(|index| {
            let s = f32::from_sample(frame[index]);
            if s.is_finite() { s } else { 0.0 }
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draining_after_an_input_fault_keeps_the_buffered_prefix() {
        let (mut producer, mut queue) = RingBuffer::new(3);
        producer.push([2.0; 2]).unwrap();
        producer.push([3.0; 2]).unwrap();
        let mut take = vec![[1.0; 2]];
        let failed = AtomicBool::new(true);
        assert!(drain(&mut queue, &failed, &mut take).is_err());
        assert_eq!(take, [[1.0; 2], [2.0; 2], [3.0; 2]]);
        assert_eq!(queue.slots(), 0);
    }

    #[test]
    fn overrun_stops_capture_even_after_the_ring_is_drained() {
        let (producer, mut queue) = RingBuffer::new(2);
        let failed = Arc::new(AtomicBool::new(false));
        let mut feed = InputFeed {
            queue: producer,
            monitor: None,
            peaks: Arc::new([AtomicU32::new(0), AtomicU32::new(0)]),
            failed: failed.clone(),
        };
        feed.record([[2.0; 2], [3.0; 2], [4.0; 2]].into_iter());
        let mut take = vec![[1.0; 2]];
        assert!(drain(&mut queue, &failed, &mut take).is_err());
        feed.record([[5.0; 2]].into_iter());
        assert!(drain(&mut queue, &failed, &mut take).is_err());
        assert_eq!(take, [[1.0; 2], [2.0; 2], [3.0; 2]]);
    }

    #[test]
    fn monitoring_converts_device_rates_without_gaps_or_changing_the_take() {
        for rate in [44_100, 96_000] {
            let (producer, mut capture) = RingBuffer::new(rate);
            let (monitor_out, mut monitor) = RingBuffer::new(SAMPLE_RATE as usize);
            let failed = Arc::new(AtomicBool::new(false));
            let mut feed = InputFeed {
                queue: producer,
                monitor: Some(Monitor {
                    queue: monitor_out,
                    input_rate: rate as u64,
                    phase: 0,
                    previous: None,
                }),
                peaks: Arc::new([AtomicU32::new(0), AtomicU32::new(0)]),
                failed: failed.clone(),
            };
            let native: Vec<_> = (0..rate)
                .map(|i| {
                    let x = i as f32 / rate as f32;
                    [x, -x]
                })
                .collect();
            let mut sent = 0;
            for chunk in native.chunks(127) {
                feed.record(chunk.iter().copied());
                sent += chunk.len();
                assert_eq!(monitor.slots(), sent * SAMPLE_RATE as usize / rate);
            }
            for i in 1..=SAMPLE_RATE {
                let [left, right] = monitor.pop().unwrap();
                let expected = (i as f64 / f64::from(SAMPLE_RATE) - 1.0 / rate as f64).max(0.0);
                assert!(
                    (f64::from(left) - expected).abs() < 2e-7,
                    "{rate} Hz at {i}"
                );
                assert_eq!(right, -left);
            }
            let mut take = Vec::new();
            drain(&mut capture, &failed, &mut take).unwrap();
            assert_eq!(take, native);
        }
    }

    #[test]
    fn selects_mono_and_ordered_stereo_from_interleaved_input() {
        let samples = [
            0.1f32, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0, -0.5, -0.6,
        ];
        let mono: Vec<_> = select_frames(&samples, 6, [4, 4]).collect();
        assert_eq!(mono, [[0.5, 0.5], [-0.5, -0.5]]);
        let stereo: Vec<_> = select_frames(&samples, 6, [5, 2]).collect();
        assert_eq!(stereo, [[0.6, 0.3], [-0.6, 0.9]]);
    }

    #[test]
    fn handles_unusual_channel_counts_and_sanitizes_nonfinite_input() {
        assert!(!InputChannels::Mono(1).fits(0));
        assert!(InputChannels::Mono(1).fits(1));
        assert!(!InputChannels::Stereo(1, 2).fits(1));
        assert!(InputChannels::Stereo(3, 1).fits(3));
        assert!(!InputChannels::Stereo(2, 2).fits(8));
        assert_eq!(InputChannels::first(1), InputChannels::Mono(1));
        assert_eq!(InputChannels::first(3), InputChannels::Stereo(1, 2));

        let dirty = [f32::NAN, 0.25, f32::INFINITY, -0.5, f32::NEG_INFINITY, 0.75];
        let frames: Vec<_> = select_frames(&dirty, 3, [0, 2]).collect();
        assert_eq!(frames, [[0.0, 0.0], [-0.5, 0.75]]);
    }
}
