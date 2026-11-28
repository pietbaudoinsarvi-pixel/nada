use super::{BLOCK, Player};
use crate::{
    Frame, SAMPLE_RATE,
    devices::Svf,
    dsp::{TRANSITION, fade},
};
use cpal::{
    Device, ErrorKind, FromSample, SampleFormat, SizedSample, Stream, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use rtrb::{Consumer, Producer, RingBuffer};
use std::{
    f64::consts::FRAC_1_SQRT_2,
    sync::{
        Arc,
        atomic::{AtomicU8, AtomicU64, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};

/// Enable hardware Flush-To-Zero (FTZ) and Denormals-Are-Zero (DAZ) on x86_64 audio threads
/// so subnormal floating-point values never trigger CPU spikes in real-time callbacks.
#[cfg(target_arch = "x86_64")]
pub(super) fn enable_ftz_daz() {
    // SAFETY: Setting FTZ (bit 15) and DAZ (bit 6) in MXCSR on x86_64 affects only
    // subnormal handling on the current thread and has no memory-safety implications.
    unsafe {
        let mut mxcsr: u32 = 0;
        std::arch::asm!("stmxcsr [{}]", in(reg) &mut mxcsr, options(nostack));
        mxcsr |= (1 << 15) | (1 << 6);
        std::arch::asm!("ldmxcsr [{}]", in(reg) &mxcsr, options(nostack));
    }
}

#[cfg(not(target_arch = "x86_64"))]
pub(super) fn enable_ftz_daz() {}

/// Counts reported by the audio backend and successful stream rebuilds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OutputStatus {
    pub dropouts: u64,
    pub rebuilds: u64,
    pub realtime_denials: u64,
}

#[derive(Default)]
pub(super) struct Counters {
    dropouts: AtomicU64,
    rebuilds: AtomicU64,
    realtime_denials: AtomicU64,
}
impl Counters {
    pub(super) fn status(&self) -> OutputStatus {
        OutputStatus {
            dropouts: self.dropouts.load(Relaxed),
            rebuilds: self.rebuilds.load(Relaxed),
            realtime_denials: self.realtime_denials.load(Relaxed),
        }
    }
}

#[derive(Default)]
struct Fault {
    code: AtomicU8,
    /// Burst tracking (epoch ms + count) to break out of backend XRUN death spirals
    /// by rebuilding the stream cleanly when dropouts repeat rapidly.
    burst_start_ms: AtomicU64,
    burst_count: AtomicU64,
}

impl Fault {
    fn report(&self, kind: ErrorKind, counters: &Counters) {
        let code = match kind {
            ErrorKind::Xrun => {
                counters.dropouts.fetch_add(1, Relaxed);
                if self.record_xrun_burst() {
                    3 // StreamInvalidated -> trigger clean off-callback rebuild
                } else {
                    return;
                }
            }
            ErrorKind::RealtimeDenied => {
                counters.realtime_denials.fetch_add(1, Relaxed);
                return;
            }
            ErrorKind::DeviceChanged => 1,
            ErrorKind::DeviceNotAvailable => 2,
            ErrorKind::StreamInvalidated | ErrorKind::UnsupportedConfig => 3,
            ErrorKind::HostUnavailable => 4,
            _ => 5,
        };
        self.code.fetch_max(code, Relaxed);
    }
    fn record_xrun_burst(&self) -> bool {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let start = self.burst_start_ms.load(Relaxed);
        if start == 0 || now_ms.saturating_sub(start) > 2_000 {
            self.burst_start_ms.store(now_ms, Relaxed);
            self.burst_count.store(1, Relaxed);
            false
        } else {
            let count = self.burst_count.fetch_add(1, Relaxed) + 1;
            count >= 5
        }
    }
    fn reason(&self) -> Option<&'static str> {
        match self.code.load(Relaxed) {
            0 => None,
            1 => Some("the output route changed"),
            2 => Some("the output device disappeared"),
            3 => Some("the output configuration changed"),
            4 => Some("the audio host became unavailable"),
            _ => Some("the audio backend reported a stream error"),
        }
    }
}

// The callback returns the player and any unread cached audio when its stream is
// dropped. CPAL joins the ALSA/WASAPI worker before returning from stream drop.
struct Lease {
    output: Option<Output>,
    returned: Producer<Output>,
}
impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(output) = self.output.take() {
            // There is exactly one writer for the single empty return slot.
            let _ = self.returned.push(output);
        }
    }
}

struct Connection<S> {
    stream: Option<S>,
    returned: Consumer<Output>,
    fault: Arc<Fault>,
    recovering: Option<&'static str>,
}
impl<S> Connection<S> {
    fn start(
        output: Output,
        open: impl FnOnce(Lease, Arc<Fault>) -> Result<S, String>,
    ) -> (Self, Result<(), String>) {
        let (send, returned) = RingBuffer::new(1);
        let fault = Arc::new(Fault::default());
        let lease = Lease {
            output: Some(output),
            returned: send,
        };
        let (stream, result) = match open(lease, fault.clone()) {
            Ok(stream) => (Some(stream), Ok(())),
            Err(error) => (None, Err(error)),
        };
        (
            Self {
                stream,
                returned,
                fault,
                recovering: None,
            },
            result,
        )
    }

    fn check(
        &mut self,
        counters: &Counters,
        open: impl FnOnce(Lease, Arc<Fault>) -> Result<S, String>,
    ) -> Result<(), String> {
        let Some(reason) = self.recovering.or_else(|| self.fault.reason()) else {
            return Ok(());
        };
        drop(self.stream.take());
        self.recovering = Some(reason);
        let output = self.returned.pop().map_err(|_| {
            format!(
                "Could not rebuild audio after {reason}: the backend still owns the output callback"
            )
        })?;
        let (next, result) = Self::start(output, open);
        *self = next;
        if let Err(error) = result {
            self.recovering = Some(reason);
            return Err(format!("Could not rebuild audio after {reason}: {error}"));
        }
        counters.rebuilds.fetch_add(1, Relaxed);
        Ok(())
    }
}

/// Default period size on Linux when the user leaves Buffer on "Auto".
///
/// Paired with 4 periods in our native blocking ALSA output (`4 × 512 = 2048` frames,
/// ~42 ms total ring cushion with 10.6 ms callback cadence), this stays responsive for
/// live playing while absorbing PulseAudio sink rewinds and window-switch jitter.
#[cfg(target_os = "linux")]
const LINUX_AUTO_BUFFER_FRAMES: u32 = 512;

fn effective_buffer(buffer: Option<u32>) -> Option<u32> {
    #[cfg(target_os = "linux")]
    {
        buffer.or(Some(LINUX_AUTO_BUFFER_FRAMES))
    }
    #[cfg(not(target_os = "linux"))]
    {
        buffer
    }
}

enum OutputStream {
    Cpal {
        _stream: Stream,
    },
    #[cfg(target_os = "linux")]
    Alsa {
        _stream: LinuxAlsaStream,
    },
}

pub(super) struct Hardware {
    name: Option<String>,
    buffer: Option<u32>,
    output: Connection<OutputStream>,
}
impl Hardware {
    pub(super) fn open(
        player: Player,
        name: Option<&str>,
        buffer: Option<u32>,
        counters: &Arc<Counters>,
    ) -> Result<Self, String> {
        await_release(name);
        let chosen = effective_buffer(buffer);
        let (mut output, started) = Connection::start(Output::new(player), |lease, fault| {
            open_device(lease, fault, counters.clone(), name, chosen)
        });
        if let Err(first_err) = started {
            if buffer.is_none()
                && chosen.is_some()
                && let Ok(returned) = output.returned.pop()
            {
                let (fallback, retry) = Connection::start(returned, |lease, fault| {
                    open_device(lease, fault, counters.clone(), name, None)
                });
                retry.map_err(|e| format!("{first_err}; default fallback: {e}"))?;
                return Ok(Self {
                    name: name.map(str::to_owned),
                    buffer: None,
                    output: fallback,
                });
            }
            return Err(first_err);
        }
        Ok(Self {
            name: name.map(str::to_owned),
            buffer: chosen,
            output,
        })
    }

    pub(super) fn check(&mut self, counters: &Arc<Counters>) -> Result<(), String> {
        self.output.check(counters, |lease, fault| {
            open_device(
                lease,
                fault,
                counters.clone(),
                self.name.as_deref(),
                self.buffer,
            )
        })
    }
}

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
// ALSA offers every sound card a dozen ways (raw, surround layouts, software mixers), all
// under the card's own name. Each card is listed once, in the form that takes any format.
// The system default, which other programs can share, is the chooser's own first entry.
fn listed(device: &Device) -> bool {
    !cfg!(target_os = "linux")
        || device.id().is_ok_and(|id| {
            id.id()
                .strip_prefix("plughw:CARD=")
                .is_some_and(|card| !card.starts_with(|c: char| c.is_ascii_digit()))
        })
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
        .filter(listed)
        .map(info)
        .collect::<Result<_, _>>()?;
    let mut outputs: Vec<_> = host
        .output_devices()
        .map_err(|e| e.to_string())?
        .filter(listed)
        .map(info)
        .collect::<Result<_, _>>()?;
    outputs.push(DeviceInfo {
        name: "null".into(),
        id: "null".into(),
    });
    Ok(Devices { inputs, outputs })
}

fn output_device(name: Option<&str>) -> Result<Device, String> {
    let host = cpal::default_host();
    let Some(name) = name else {
        return host
            .default_output_device()
            .ok_or_else(|| "no default audio output device".into());
    };
    host.output_devices()
        .map_err(|e| e.to_string())?
        .find(|d| {
            d.description().is_ok_and(|info| info.name() == name)
                || d.id().is_ok_and(|id| id.to_string() == name)
        })
        .ok_or_else(|| format!("no output device named {name:?}"))
}

// A sound server keeps a card for a few seconds after its last stream closes, so a card
// chosen by name may need a moment before it is free.
fn await_release(name: Option<&str>) {
    let Some(device) = name.and_then(|name| output_device(Some(name)).ok()) else {
        return;
    };
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline
        && device
            .supported_output_configs()
            .is_err_and(|e| e.kind() == ErrorKind::DeviceBusy)
    {
        thread::sleep(Duration::from_millis(250));
    }
}

#[inline]
fn catmull_rom_frame(y0: Frame, y1: Frame, y2: Frame, y3: Frame, t: f32) -> Frame {
    std::array::from_fn(|c| {
        let c0 = y1[c];
        let c1 = 0.5 * (y2[c] - y0[c]);
        let c2 = y0[c] - 2.5 * y1[c] + 2.0 * y2[c] - 0.5 * y3[c];
        let c3 = 0.5 * (y3[c] - y0[c]) + 1.5 * (y1[c] - y2[c]);
        ((c3 * t + c2) * t + c1) * t + c0
    })
}

// Prefer a native 48 kHz device stream. When a shared-mode device exposes only another
// mix rate (e.g. 44.1 kHz or 96 kHz), use zero-alloc Cubic Hermite interpolation plus
// a Butterworth pre-LPF on downsampling so the master mix stays clean and alias-free.
struct Output {
    player: Player,
    cache: [[f32; 2]; BLOCK],
    cursor: usize,
    hist: [Frame; 4],
    pre_lpf1: Svf,
    pre_lpf2: Svf,
    phase: f64,
    step: f64,
    startup: u64,
    ftz_set: bool,
}

impl Output {
    fn new(player: Player) -> Self {
        Self {
            player,
            cache: [[0.; 2]; BLOCK],
            cursor: BLOCK,
            hist: [[0.; 2]; 4],
            pre_lpf1: Svf::default(),
            pre_lpf2: Svf::default(),
            phase: 2.,
            step: 1.,
            startup: 0,
            ftz_set: false,
        }
    }

    fn frame(&mut self) -> Frame {
        if self.cursor == self.cache.len() {
            self.player.render(&mut self.cache);
            self.cursor = 0;
        }
        let mut result = self.cache[self.cursor];
        self.cursor += 1;
        // When downsampling (e.g. 48 kHz -> 44.1 kHz), band-limit below output Nyquist
        // with a 4th-order Butterworth pre-LPF before cubic Hermite resampling.
        if self.step > 1.0001 {
            let out_rate = SAMPLE_RATE as f64 / self.step;
            let cutoff = (out_rate * 0.44).clamp(1000.0, 21500.0);
            result = self.pre_lpf1.filter(result, cutoff, FRAC_1_SQRT_2, 0);
            result = self.pre_lpf2.filter(result, cutoff, FRAC_1_SQRT_2, 0);
        }
        result
    }

    fn sample(&mut self) -> Frame {
        let sample = if (self.step - 1.0).abs() < 1e-9 {
            // Native 48 kHz fast path: direct bit-accurate output with zero resampling coloration.
            self.frame()
        } else {
            while self.phase >= 1.0 {
                self.hist[0] = self.hist[1];
                self.hist[1] = self.hist[2];
                self.hist[2] = self.hist[3];
                self.hist[3] = self.frame();
                self.phase -= 1.0;
            }
            let out = catmull_rom_frame(
                self.hist[0],
                self.hist[1],
                self.hist[2],
                self.hist[3],
                self.phase as f32,
            );
            self.phase += self.step;
            out
        };
        let gain = fade(self.startup as f64, TRANSITION as f64);
        self.startup = (self.startup + 1).min(TRANSITION);
        sample.map(|x| x * gain)
    }
}

fn stream<T: SizedSample + FromSample<f32>>(
    device: &Device,
    config: StreamConfig,
    mut lease: Lease,
    fault: Arc<Fault>,
    counters: Arc<Counters>,
) -> Result<Stream, String> {
    if config.channels == 0 || config.sample_rate == 0 {
        return Err(format!(
            "unsupported audio output stream config: {} channels at {} Hz",
            config.channels, config.sample_rate
        ));
    }
    let channels = config.channels as usize;
    let output = lease.output.as_mut().unwrap();
    output.step = SAMPLE_RATE as f64 / config.sample_rate as f64;
    output.startup = 0;
    output.ftz_set = false;
    output.pre_lpf1.reset();
    output.pre_lpf2.reset();
    device
        .build_output_stream(
            config,
            move |samples: &mut [T], _| {
                let output = lease.output.as_mut().unwrap();
                if !output.ftz_set {
                    enable_ftz_daz();
                    output.ftz_set = true;
                }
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
            move |err| fault.report(err.kind(), &counters),
            None,
        )
        .map_err(|e| e.to_string())
}

#[cfg(target_os = "linux")]
struct LinuxAlsaStream {
    stop: Arc<std::sync::atomic::AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

#[cfg(target_os = "linux")]
impl Drop for LinuxAlsaStream {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy)]
enum AlsaFmt {
    F32,
    S32,
    S16,
}

#[cfg(target_os = "linux")]
fn resolve_alsa_pcm_id(name: Option<&str>) -> Option<String> {
    match name {
        None => Some("default".into()),
        Some(s) => {
            if let Some(id) = s.strip_prefix("alsa:") {
                return Some(id.to_owned());
            }
            let dev = output_device(Some(s)).ok()?;
            let id = dev.id().ok()?.to_string();
            id.strip_prefix("alsa:").map(str::to_owned)
        }
    }
}

/// Native blocking ALSA output with 4-period ring buffering and `snd_pcm_recover`.
///
/// Avoids CPAL 0.18's non-blocking 2-period ALSA loop, which turns partial `writei` +
/// `EAGAIN` on PulseAudio (`alsa-plugins-pulse`) into an unrecoverable XRUN death spiral
/// whenever the PulseAudio sink rewinds (e.g. on window switches or other app audio).
#[cfg(target_os = "linux")]
fn open_linux_alsa(
    mut lease: Lease,
    fault: Arc<Fault>,
    counters: Arc<Counters>,
    pcm_id: &str,
    buffer: Option<u32>,
) -> Result<LinuxAlsaStream, String> {
    use alsa::{
        Direction, ValueOr,
        pcm::{Access, Format, HwParams, PCM},
    };
    use cpal::Sample;
    use std::sync::atomic::{AtomicBool, Ordering::Acquire};

    const EINTR: i32 = 4;
    const EPIPE: i32 = 32;
    const ESTRPIPE: i32 = 86;

    let pcm = PCM::new(pcm_id, Direction::Playback, false)
        .map_err(|e| format!("ALSA open {pcm_id:?}: {e}"))?;
    let (fmt, channels, rate, period) = {
        let hwp = HwParams::any(&pcm).map_err(|e| format!("ALSA hw_params: {e}"))?;
        hwp.set_access(Access::RWInterleaved)
            .map_err(|e| format!("ALSA access: {e}"))?;
        let fmt = if hwp.set_format(Format::float()).is_ok() {
            AlsaFmt::F32
        } else if hwp.set_format(Format::s32()).is_ok() {
            AlsaFmt::S32
        } else if hwp.set_format(Format::s16()).is_ok() {
            AlsaFmt::S16
        } else {
            return Err("ALSA output supports none of F32/S32/S16".into());
        };
        let channels = hwp
            .set_channels_near(2)
            .map_err(|e| format!("ALSA channels: {e}"))?;
        if channels == 0 {
            return Err("ALSA output reported 0 channels".into());
        }
        let rate = hwp
            .set_rate_near(SAMPLE_RATE, ValueOr::Nearest)
            .map_err(|e| format!("ALSA rate: {e}"))?;
        let target_period = buffer.unwrap_or(LINUX_AUTO_BUFFER_FRAMES).max(64) as alsa::pcm::Frames;
        let period = hwp
            .set_period_size_near(target_period, ValueOr::Nearest)
            .map_err(|e| format!("ALSA period_size: {e}"))?;
        let _ = hwp.set_periods_near(4, ValueOr::Nearest);
        pcm.hw_params(&hwp)
            .map_err(|e| format!("ALSA apply hw_params: {e}"))?;
        (fmt, channels as usize, rate, period.max(1) as usize)
    };
    if let Ok((buf_frames, per_frames)) = pcm.get_params()
        && let Ok(swp) = pcm.sw_params_current()
    {
        let start_at = (per_frames as alsa::pcm::Frames * 2)
            .min(buf_frames as alsa::pcm::Frames)
            .max(1);
        let _ = swp.set_start_threshold(start_at);
        let _ = swp.set_avail_min(per_frames as alsa::pcm::Frames);
        let _ = pcm.sw_params(&swp);
    }

    let output = lease.output.as_mut().unwrap();
    output.step = SAMPLE_RATE as f64 / rate as f64;
    output.startup = 0;
    output.ftz_set = false;
    output.pre_lpf1.reset();
    output.pre_lpf2.reset();

    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = stop.clone();
    let handle = thread::Builder::new()
        .name("nada-alsa-out".into())
        .spawn(move || {
            enable_ftz_daz();
            let output = lease.output.as_mut().unwrap();
            output.ftz_set = true;

            let samples = period * channels;
            let mut buf_f32 = match fmt {
                AlsaFmt::F32 => vec![0.0_f32; samples],
                _ => Vec::new(),
            };
            let mut buf_i32 = match fmt {
                AlsaFmt::S32 => vec![0_i32; samples],
                _ => Vec::new(),
            };
            let mut buf_i16 = match fmt {
                AlsaFmt::S16 => vec![0_i16; samples],
                _ => Vec::new(),
            };

            while !worker_stop.load(Acquire) {
                match fmt {
                    AlsaFmt::F32 => {
                        for frame in buf_f32.chunks_exact_mut(channels) {
                            let [l, r] = output.sample();
                            if channels == 1 {
                                frame[0] = ((l + r) * 0.5).clamp(-1.0, 1.0_f32.next_down());
                            } else {
                                frame[0] = l.clamp(-1.0, 1.0_f32.next_down());
                                frame[1] = r.clamp(-1.0, 1.0_f32.next_down());
                                frame[2..].fill(0.0);
                            }
                        }
                    }
                    AlsaFmt::S32 => {
                        for frame in buf_i32.chunks_exact_mut(channels) {
                            let [l, r] = output.sample();
                            if channels == 1 {
                                frame[0] = i32::from_sample(
                                    ((l + r) * 0.5).clamp(-1.0, 1.0_f32.next_down()),
                                );
                            } else {
                                frame[0] = i32::from_sample(l.clamp(-1.0, 1.0_f32.next_down()));
                                frame[1] = i32::from_sample(r.clamp(-1.0, 1.0_f32.next_down()));
                                frame[2..].fill(0);
                            }
                        }
                    }
                    AlsaFmt::S16 => {
                        for frame in buf_i16.chunks_exact_mut(channels) {
                            let [l, r] = output.sample();
                            if channels == 1 {
                                frame[0] = i16::from_sample(
                                    ((l + r) * 0.5).clamp(-1.0, 1.0_f32.next_down()),
                                );
                            } else {
                                frame[0] = i16::from_sample(l.clamp(-1.0, 1.0_f32.next_down()));
                                frame[1] = i16::from_sample(r.clamp(-1.0, 1.0_f32.next_down()));
                                frame[2..].fill(0);
                            }
                        }
                    }
                }

                let mut written = 0;
                while written < period && !worker_stop.load(Acquire) {
                    let res = match fmt {
                        AlsaFmt::F32 => pcm
                            .io_f32()
                            .and_then(|io| io.writei(&buf_f32[written * channels..])),
                        AlsaFmt::S32 => pcm
                            .io_i32()
                            .and_then(|io| io.writei(&buf_i32[written * channels..])),
                        AlsaFmt::S16 => pcm
                            .io_i16()
                            .and_then(|io| io.writei(&buf_i16[written * channels..])),
                    };
                    match res {
                        Ok(n) => written += n,
                        Err(err) => {
                            let errno = err.errno();
                            if errno == EPIPE || errno == ESTRPIPE || errno == EINTR {
                                if errno == EPIPE {
                                    fault.report(ErrorKind::Xrun, &counters);
                                    if fault.reason().is_some() {
                                        let _ = pcm.drop();
                                        return;
                                    }
                                }
                                if pcm.recover(errno, true).is_err() {
                                    fault.report(ErrorKind::StreamInvalidated, &counters);
                                    let _ = pcm.drop();
                                    return;
                                }
                                break;
                            }
                            fault.report(ErrorKind::DeviceNotAvailable, &counters);
                            let _ = pcm.drop();
                            return;
                        }
                    }
                }
            }
            let _ = pcm.drop();
        })
        .map_err(|e| format!("ALSA worker thread: {e}"))?;

    Ok(LinuxAlsaStream {
        stop,
        thread: Some(handle),
    })
}

fn open_device(
    lease: Lease,
    fault: Arc<Fault>,
    counters: Arc<Counters>,
    name: Option<&str>,
    buffer: Option<u32>,
) -> Result<OutputStream, String> {
    #[cfg(target_os = "linux")]
    if let Some(pcm_id) = resolve_alsa_pcm_id(name) {
        return open_linux_alsa(lease, fault, counters, &pcm_id, buffer)
            .map(|_stream| OutputStream::Alsa { _stream });
    }

    let device = output_device(name)?;
    let native = device
        .supported_output_configs()
        .map_err(|e| e.to_string())?
        .filter(|c| {
            c.channels() > 0
                && c.min_sample_rate() <= SAMPLE_RATE
                && SAMPLE_RATE <= c.max_sample_rate()
                && !c.sample_format().is_dsd()
        })
        .max_by(|a, b| a.cmp_default_heuristics(b))
        .map(|c| c.with_sample_rate(SAMPLE_RATE));
    let supported = match native {
        Some(config) => config,
        None => device.default_output_config().map_err(|e| e.to_string())?,
    };
    let format = supported.sample_format();
    let supported_buf = *supported.buffer_size();
    let mut config: StreamConfig = supported.into();
    if let Some(size) = buffer {
        let clamped = match supported_buf {
            cpal::SupportedBufferSize::Range { min, max } => size.clamp(min, max),
            cpal::SupportedBufferSize::Unknown => size,
        };
        config.buffer_size = cpal::BufferSize::Fixed(clamped);
    }
    let stream = match format {
        SampleFormat::F32 => stream::<f32>(&device, config, lease, fault, counters),
        SampleFormat::F64 => stream::<f64>(&device, config, lease, fault, counters),
        SampleFormat::I8 => stream::<i8>(&device, config, lease, fault, counters),
        SampleFormat::I16 => stream::<i16>(&device, config, lease, fault, counters),
        SampleFormat::I24 => stream::<cpal::I24>(&device, config, lease, fault, counters),
        SampleFormat::I32 => stream::<i32>(&device, config, lease, fault, counters),
        SampleFormat::I64 => stream::<i64>(&device, config, lease, fault, counters),
        SampleFormat::U8 => stream::<u8>(&device, config, lease, fault, counters),
        SampleFormat::U16 => stream::<u16>(&device, config, lease, fault, counters),
        SampleFormat::U24 => stream::<cpal::U24>(&device, config, lease, fault, counters),
        SampleFormat::U32 => stream::<u32>(&device, config, lease, fault, counters),
        SampleFormat::U64 => stream::<u64>(&device, config, lease, fault, counters),
        _ => Err(format!("unsupported audio output format {format}")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(OutputStream::Cpal { _stream: stream })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Engine, Project, live::Live};
    use std::path::Path;

    #[test]
    fn invalid_device_retries_off_callback_and_preserves_the_player() {
        let engine = Engine::prepare(&Project::default(), Path::new("."), None).unwrap();
        let (mut live, output) = Live::null(engine);
        let counters = &live.counters;
        let (mut conn, started) = Connection::start(Output::new(output.0), |lease, _| Ok(lease));
        started.unwrap();
        let tick = |conn: &mut Connection<Lease>| {
            let output = conn.stream.as_mut().unwrap().output.as_mut().unwrap();
            for _ in 0..257 {
                output.sample();
            }
        };

        conn.fault.report(ErrorKind::Xrun, counters);
        conn.fault.report(ErrorKind::Xrun, counters);
        conn.check(counters, |_, _| panic!("an xrun leaves the stream usable"))
            .unwrap();
        assert_eq!(live.output_status().dropouts, 2);
        live.play().unwrap();
        tick(&mut conn);
        let before = live.position();

        conn.fault
            .report(ErrorKind::DeviceNotAvailable, &live.counters);
        let error = conn
            .check(
                &live.counters,
                |_, _| Err("test device is unplugged".into()),
            )
            .unwrap_err();
        assert!(
            error.contains("device disappeared") && error.contains("test device is unplugged"),
            "{error}"
        );
        assert_eq!(live.position(), before);
        conn.check(&live.counters, |mut lease, _| {
            lease.output.as_mut().unwrap().step = 48_000. / 44_100.;
            Ok(lease)
        })
        .unwrap();
        tick(&mut conn);
        assert!(live.position() > before);
        assert_eq!(live.output_status().rebuilds, 1);
        assert_eq!(live.output_status().dropouts, 2);

        conn.fault
            .report(ErrorKind::StreamInvalidated, &live.counters);
        conn.check(&live.counters, |lease, _| Ok(lease)).unwrap();
        assert_eq!(live.output_status().rebuilds, 2);
    }
}
