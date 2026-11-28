use super::{BLOCK, Player};
use crate::SAMPLE_RATE;
use cpal::{
    Device, ErrorKind, FromSample, SampleFormat, SizedSample, Stream, StreamConfig,
    traits::{DeviceTrait, HostTrait},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering::Relaxed},
};

#[derive(Clone, Debug)]
pub struct DeviceInfo {
    pub name: String,
    pub id: String,
}
#[derive(Clone, Debug)]
pub struct Devices {
    pub inputs: Vec<DeviceInfo>,
    pub outputs: Vec<DeviceInfo>,
}
pub fn devices() -> Result<Devices, String> {
    let host = cpal::default_host();
    let info = |d: Device| -> Result<DeviceInfo, String> {
        Ok(DeviceInfo {
            name: d
                .description()
                .map_err(|e| e.to_string())?
                .name()
                .to_owned(),
            id: d.id().map_err(|e| e.to_string())?.to_string(),
        })
    };
    let inputs = host
        .input_devices()
        .map_err(|e| e.to_string())?
        .map(info)
        .collect::<Result<_, _>>()?;
    let mut outputs: Vec<_> = host
        .output_devices()
        .map_err(|e| e.to_string())?
        .map(info)
        .collect::<Result<_, _>>()?;
    outputs.push(DeviceInfo {
        name: "null".into(),
        id: "null".into(),
    });
    Ok(Devices { inputs, outputs })
}

// Prefer a native 48 kHz device stream. Some shared-mode devices expose only their
// system mix rate. Interpolate that last hop without changing the engine transport.
struct Output {
    player: Player,
    cache: [[f32; 2]; BLOCK],
    cursor: usize,
    a: [f32; 2],
    b: [f32; 2],
    phase: f64,
    step: f64,
}

impl Output {
    fn frame(&mut self) -> [f32; 2] {
        if self.cursor == self.cache.len() {
            self.player.render(&mut self.cache);
            self.cursor = 0;
        }
        let result = self.cache[self.cursor];
        self.cursor += 1;
        result
    }

    fn sample(&mut self) -> [f32; 2] {
        if self.step == 1.0 {
            return self.frame();
        }
        while self.phase >= 1.0 {
            self.a = self.b;
            self.b = self.frame();
            self.phase -= 1.0;
        }
        let sample =
            std::array::from_fn(|ch| self.a[ch] + (self.b[ch] - self.a[ch]) * self.phase as f32);
        self.phase += self.step;
        sample
    }
}

fn stream<T: SizedSample + FromSample<f32>>(
    device: &Device,
    config: StreamConfig,
    player: Player,
    failed: Arc<AtomicBool>,
) -> Result<Stream, String> {
    let channels = config.channels as usize;
    let mut output = Output {
        player,
        cache: [[0.0; 2]; BLOCK],
        cursor: BLOCK,
        a: [0.0; 2],
        b: [0.0; 2],
        phase: 2.0,
        step: SAMPLE_RATE as f64 / config.sample_rate as f64,
    };
    device
        .build_output_stream(
            config,
            move |samples: &mut [T], _| {
                for frame in samples.chunks_exact_mut(channels) {
                    let [l, r] = output.sample();
                    if channels == 1 {
                        frame[0] = T::from_sample(((l + r) * 0.5).clamp(-1.0, 1.0_f32.next_down()));
                    } else {
                        frame[0] = T::from_sample(l.clamp(-1.0, 1.0_f32.next_down()));
                        frame[1] = T::from_sample(r.clamp(-1.0, 1.0_f32.next_down()));
                        frame[2..].fill(T::EQUILIBRIUM);
                    }
                }
            },
            move |err| match err.kind() {
                ErrorKind::Xrun | ErrorKind::RealtimeDenied | ErrorKind::DeviceChanged => {}
                _ => failed.store(true, Relaxed),
            },
            None,
        )
        .map_err(|e| e.to_string())
}

pub(super) fn open_device(
    player: Player,
    failed: Arc<AtomicBool>,
    name: Option<&str>,
    buffer: Option<u32>,
) -> Result<Stream, String> {
    let host = cpal::default_host();
    let device = if let Some(name) = name {
        host.output_devices()
            .map_err(|e| e.to_string())?
            .find(|d| {
                d.description().is_ok_and(|info| info.name() == name)
                    || d.id().is_ok_and(|id| id.to_string() == name)
            })
            .ok_or_else(|| format!("no output device named {name:?}"))?
    } else {
        host.default_output_device()
            .ok_or("no default audio output device")?
    };
    let native = device
        .supported_output_configs()
        .map_err(|e| e.to_string())?
        .filter(|c| {
            c.min_sample_rate() <= SAMPLE_RATE
                && SAMPLE_RATE <= c.max_sample_rate()
                && !c.sample_format().is_dsd()
        })
        .max_by(|a, b| a.cmp_default_heuristics(b))
        .map(|c| c.with_sample_rate(SAMPLE_RATE));
    let config = match native {
        Some(config) => config,
        None => device.default_output_config().map_err(|e| e.to_string())?,
    };
    let format = config.sample_format();
    let mut config: StreamConfig = config.into();
    if let Some(size) = buffer {
        config.buffer_size = cpal::BufferSize::Fixed(size);
    }
    match format {
        SampleFormat::F32 => stream::<f32>(&device, config, player, failed),
        SampleFormat::F64 => stream::<f64>(&device, config, player, failed),
        SampleFormat::I8 => stream::<i8>(&device, config, player, failed),
        SampleFormat::I16 => stream::<i16>(&device, config, player, failed),
        SampleFormat::I24 => stream::<cpal::I24>(&device, config, player, failed),
        SampleFormat::I32 => stream::<i32>(&device, config, player, failed),
        SampleFormat::I64 => stream::<i64>(&device, config, player, failed),
        SampleFormat::U8 => stream::<u8>(&device, config, player, failed),
        SampleFormat::U16 => stream::<u16>(&device, config, player, failed),
        SampleFormat::U24 => stream::<cpal::U24>(&device, config, player, failed),
        SampleFormat::U32 => stream::<u32>(&device, config, player, failed),
        SampleFormat::U64 => stream::<u64>(&device, config, player, failed),
        _ => Err(format!("unsupported audio output format {format}")),
    }
}
