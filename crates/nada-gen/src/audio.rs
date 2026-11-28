use crate::Result;
use hound::{SampleFormat, WavReader, WavSpec, WavWriter};
use rubato::{FftFixedInOut, Resampler};
use std::fs::{self, File};
use std::io::{BufWriter, Cursor, Seek, Write};
use std::path::Path;

pub const SAMPLE_RATE: u32 = 48_000;

/// Interleaved stereo frames at 48 kHz, with finite floating-point samples.
#[derive(Clone, Debug)]
pub struct Audio {
    pub(crate) frames: Vec<[f32; 2]>,
}

impl Audio {
    pub fn from_stereo(frames: Vec<[f32; 2]>) -> Result<Self> {
        if frames.is_empty() {
            return Err("Audio is empty".into());
        }
        if frames.iter().flatten().any(|sample| !sample.is_finite()) {
            return Err("Audio contains non-finite samples".into());
        }
        Ok(Self { frames })
    }

    pub fn frames(&self) -> &[[f32; 2]] {
        &self.frames
    }

    pub fn seconds(&self) -> f64 {
        self.frames.len() as f64 / f64::from(SAMPLE_RATE)
    }

    pub fn read(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        Self::decode(&fs::read(path)?)
            .map_err(|err| format!("Could not decode {} ({err})", path.display()).into())
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.starts_with(b"RIFF") {
            let mut wav = WavReader::new(Cursor::new(bytes))?;
            let spec = wav.spec();
            let samples = match spec.sample_format {
                SampleFormat::Float => wav
                    .samples::<f32>()
                    .collect::<std::result::Result<Vec<_>, _>>()?,
                SampleFormat::Int => {
                    let scale = 2_f32.powi(i32::from(spec.bits_per_sample) - 1);
                    wav.samples::<i32>()
                        .map(|sample| sample.map(|value| value as f32 / scale))
                        .collect::<std::result::Result<Vec<_>, _>>()?
                }
            };
            return normalize(&samples, usize::from(spec.channels), spec.sample_rate);
        }
        let mp3 = nanomp3::decode_all::<f32>(bytes);
        if mp3.layer != 3 || mp3.format_changed {
            return Err("Expected a supported WAV or MP3 file".into());
        }
        let channels = mp3.channels.ok_or("MP3 has no audio channels")?;
        normalize(&mp3.samples, usize::from(channels.num()), mp3.sample_rate)
    }

    pub fn to_wav(&self) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        self.write_wav(Cursor::new(&mut bytes), false)?;
        Ok(bytes)
    }

    pub(crate) fn provider_wav(&self) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        self.write_wav(Cursor::new(&mut bytes), true)?;
        Ok(bytes)
    }

    /// Writes a float WAV to a new file, preserving any existing file.
    pub fn save_wav(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let file = File::options().write(true).create_new(true).open(path)?;
        if let Err(error) = self.write_wav(BufWriter::new(file), false) {
            let _ = fs::remove_file(path);
            return Err(error);
        }
        Ok(())
    }

    fn write_wav(&self, writer: impl Write + Seek, pcm16: bool) -> Result<()> {
        let mut wav = WavWriter::new(
            writer,
            WavSpec {
                channels: 2,
                sample_rate: SAMPLE_RATE,
                bits_per_sample: if pcm16 { 16 } else { 32 },
                sample_format: if pcm16 {
                    SampleFormat::Int
                } else {
                    SampleFormat::Float
                },
            },
        )?;
        for &sample in self.frames.iter().flatten() {
            if pcm16 {
                wav.write_sample((sample * 32_768.0).round() as i16)?;
            } else {
                wav.write_sample(sample)?;
            }
        }
        wav.finalize()?;
        Ok(())
    }
}

fn normalize(samples: &[f32], channels: usize, sample_rate: u32) -> Result<Audio> {
    if !matches!(channels, 1 | 2) || !samples.len().is_multiple_of(channels) {
        return Err("Expected complete mono or stereo audio frames".into());
    }
    if !(1_000..=384_000).contains(&sample_rate) {
        return Err("Audio sample rate must be between 1000 and 384000 Hz".into());
    }
    let frames = samples
        .chunks_exact(channels)
        .map(|frame| [frame[0], frame[channels - 1]])
        .collect();
    let audio = Audio::from_stereo(frames)?;
    if sample_rate == SAMPLE_RATE {
        return Ok(audio);
    }

    let mut resampler =
        FftFixedInOut::<f32>::new(sample_rate as usize, SAMPLE_RATE as usize, 1024, 2)?;
    let length = (audio.frames.len() as f64 * f64::from(SAMPLE_RATE) / f64::from(sample_rate))
        .round()
        .max(1.0) as usize;
    let delay = resampler.output_delay();
    let block_size = resampler.input_frames_next();
    let mut blocks = audio.frames.chunks(block_size);
    let mut input = [vec![0.0; block_size], vec![0.0; block_size]];
    let mut output = resampler.output_buffer_allocate(true);
    let mut frames = Vec::with_capacity(length);
    let mut skip = delay;
    while frames.len() < length {
        for channel in &mut input {
            channel.fill(0.0);
        }
        if let Some(block) = blocks.next() {
            for (i, &[left, right]) in block.iter().enumerate() {
                input[0][i] = left;
                input[1][i] = right;
            }
        }
        let (_, written) = resampler.process_into_buffer(&input, &mut output, None)?;
        let start = skip.min(written);
        skip -= start;
        let count = (length - frames.len()).min(written - start);
        frames.extend((start..start + count).map(|i| [output[0][i], output[1][i]]));
    }
    Audio::from_stereo(frames)
}
