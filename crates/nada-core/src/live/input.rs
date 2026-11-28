//! A bounded input stream. Drain it on the control thread while recording.
use crate::Frame;
use cpal::{
    Device, Sample, SampleFormat, SizedSample, Stream, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering::Relaxed},
};

pub struct Input {
    stream: Stream,
    queue: Consumer<Frame>,
    failed: Arc<AtomicBool>,
    pub sample_rate: u32,
    pub channels: u16,
}

impl Input {
    pub fn open(name: Option<&str>) -> Result<Self, String> {
        let host = cpal::default_host();
        let device = if let Some(name) = name {
            host.input_devices()
                .map_err(|e| e.to_string())?
                .find(|device| device.id().is_ok_and(|id| id.to_string() == name))
                .ok_or_else(|| format!("No input device named {name:?}"))?
        } else {
            host.default_input_device()
                .ok_or("No default input device")?
        };
        let supported = device.default_input_config().map_err(|e| e.to_string())?;
        let format = supported.sample_format();
        let config: StreamConfig = supported.into();
        let (tx, queue) = RingBuffer::new(config.sample_rate as usize * 4);
        let failed = Arc::new(AtomicBool::new(false));
        macro_rules! build {
            ($($typ:ident),*) => { match format {
                $(SampleFormat::$typ => stream::<$typ>(&device, config, tx, failed.clone()),)*
                _ => Err(format!("Unsupported input sample format {format}")),
            } }
        }
        use cpal::{I24, U24};
        // SampleFormat variants use leading caps, primitive sample types do not.
        let stream = match format {
            SampleFormat::F32 => stream::<f32>(&device, config, tx, failed.clone()),
            SampleFormat::F64 => stream::<f64>(&device, config, tx, failed.clone()),
            SampleFormat::I16 => stream::<i16>(&device, config, tx, failed.clone()),
            SampleFormat::I32 => stream::<i32>(&device, config, tx, failed.clone()),
            SampleFormat::U16 => stream::<u16>(&device, config, tx, failed.clone()),
            SampleFormat::U32 => stream::<u32>(&device, config, tx, failed.clone()),
            _ => build!(I24, U24),
        }?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Self {
            stream,
            queue,
            failed,
            sample_rate: config.sample_rate,
            channels: config.channels.min(2),
        })
    }

    pub fn drain(&mut self, target: &mut Vec<Frame>) -> Result<(), String> {
        if self.failed.load(Relaxed) {
            return Err("Audio capture stopped or samples were dropped.".into());
        }
        let count = self.queue.slots();
        let chunk = self.queue.read_chunk(count).expect("available frames");
        let (a, b) = chunk.as_slices();
        target.extend_from_slice(a);
        target.extend_from_slice(b);
        chunk.commit_all();
        Ok(())
    }

    pub fn finish(mut self, target: &mut Vec<Frame>) -> Result<(), String> {
        self.stream.pause().map_err(|e| e.to_string())?;
        self.drain(target)
    }
}

fn stream<T: SizedSample>(
    device: &Device,
    config: StreamConfig,
    mut queue: Producer<Frame>,
    failed: Arc<AtomicBool>,
) -> Result<Stream, String>
where
    f32: cpal::FromSample<T>,
{
    let channels = config.channels as usize;
    let overrun = failed.clone();
    device
        .build_input_stream(
            config,
            move |samples: &[T], _| {
                for frame in samples.chunks_exact(channels) {
                    let left = f32::from_sample(frame[0]);
                    let right = frame.get(1).map_or(left, |&x| f32::from_sample(x));
                    if queue.push([left, right]).is_err() {
                        overrun.store(true, Relaxed);
                        break;
                    }
                }
            },
            move |_| failed.store(true, Relaxed),
            None,
        )
        .map_err(|e| e.to_string())
}
