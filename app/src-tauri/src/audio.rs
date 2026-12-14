//! Microphone capture. A dedicated thread owns the cpal stream (streams are not `Send` on every
//! host), so `Recorder` itself can live anywhere. The callback only downmixes to mono and pushes
//! into a bounded channel; resampling to 16 kHz happens in `stop()`.
//!
//! The input stream is kept open between dictations ("warm") once the microphone permission is
//! granted, so a press starts capturing at once instead of waiting for the device to open, and the
//! last `PREROLL_MS` before the press are kept and put in front of the recording: the first word is
//! not lost to the open or to a press that lands a beat late. While warm the callback keeps only
//! that short ring and drops everything else; nothing is stored or sent anywhere. The stream is
//! reopened when the default input changes or the stream reports an error. It is not kept open
//! while dictation is paused, before the permission is granted (the first press asks), or on a
//! Bluetooth input: an open Bluetooth microphone switches the headset to its call profile, which
//! makes everything it plays sound like a phone call. Those open on the press, as before.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::Arc;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig};

pub const TARGET_RATE: u32 = 16_000;

/// Audio kept from just before a press.
const PREROLL_MS: u32 = 200;
/// How often the idle audio thread checks the default input and the warm stream's health.
const CHECK_EVERY: Duration = Duration::from_secs(2);

/// One recorded utterance for the engine.
#[derive(Debug, Clone, Default)]
pub struct Job {
    /// 16 kHz mono f32 in [-1, 1].
    pub pcm16k: Vec<f32>,
    pub raw_only: bool,
    pub seconds: f32,
    /// A microphone test (Settings, onboarding): never pasted, so it neither continues the last
    /// dictation nor is continued by the next one.
    pub test: bool,
}

enum Cmd {
    Start(Sender<Result<(), String>>),
    Stop(Sender<Job>),
    /// Allow (true) or forbid (false) keeping the stream open between dictations.
    Warm(bool),
}

pub struct Recorder {
    cmd: Sender<Cmd>,
    level: Arc<AtomicU32>,
}

impl Default for Recorder {
    fn default() -> Self {
        Self::new()
    }
}

impl Recorder {
    pub fn new() -> Self {
        let (cmd, rx) = mpsc::channel();
        let level = Arc::new(AtomicU32::new(0));
        let lv = level.clone();
        std::thread::Builder::new()
            .name("audio".into())
            .spawn(move || audio_thread(rx, lv))
            .expect("spawn audio thread");
        Recorder { cmd, level }
    }

    /// Start capturing: at once on the warm stream, else after opening the default input.
    /// `Err("microphone permission")` when the OS refuses access.
    pub fn start(&mut self) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        self.cmd.send(Cmd::Start(tx)).map_err(|_| "audio thread gone".to_string())?;
        rx.recv().map_err(|_| "audio thread gone".to_string())?
    }

    /// Stop, drain and resample. Returns an empty Job if nothing was recording.
    pub fn stop(&mut self) -> Job {
        let (tx, rx) = mpsc::channel();
        if self.cmd.send(Cmd::Stop(tx)).is_err() {
            return Job::default();
        }
        rx.recv().unwrap_or_default()
    }

    /// Whether the input may stay open between dictations (false while dictation is paused).
    pub fn set_warm(&self, warm: bool) {
        let _ = self.cmd.send(Cmd::Warm(warm));
    }

    /// RMS of the last ~50 ms, 0..1 (0 when idle).
    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }
}

/// Names of the available input devices (default first when known).
pub fn list_inputs() -> Vec<String> {
    let host = cpal::default_host();
    let default = host.default_input_device().map(|d| d.to_string());
    let mut out: Vec<String> = host
        .input_devices()
        .map(|it| it.map(|d| d.to_string()).collect())
        .unwrap_or_default();
    if let Some(d) = default {
        if let Some(i) = out.iter().position(|n| *n == d) {
            let n = out.remove(i);
            out.insert(0, n);
        }
    }
    out
}

/// An open input stream.
struct Live {
    _stream: cpal::Stream,
    rx: Receiver<Vec<f32>>,
    rate: u32,
    /// The callback forwards samples only while this is set; otherwise it keeps the pre-roll.
    capturing: Arc<AtomicBool>,
    /// Set by the stream's error callback (device gone, sample rate changed, ...).
    broken: Arc<AtomicBool>,
    /// The device it was opened on.
    device: String,
}

/// Whether to keep the input open between dictations.
fn keep_warm(allowed: bool, permission_granted: bool, bluetooth: bool) -> bool {
    allowed && permission_granted && !bluetooth
}

/// What the idle audio thread does with the stream it has (or not).
#[derive(Debug, PartialEq, Eq)]
enum Upkeep {
    Keep,
    Open,
    Close,
}

fn upkeep(warm: bool, open: bool, broken: bool, device_changed: bool) -> Upkeep {
    match (warm, open) {
        (false, true) => Upkeep::Close,
        (false, false) => Upkeep::Keep,
        (true, false) => Upkeep::Open,
        (true, true) if broken || device_changed => Upkeep::Open,
        (true, true) => Upkeep::Keep,
    }
}

#[cfg(target_os = "macos")]
fn permission_granted() -> bool {
    crate::permissions::check().microphone == crate::permissions::PermState::Granted
}
#[cfg(not(target_os = "macos"))]
fn permission_granted() -> bool {
    true
}

/// The system's default audio input is a Bluetooth device.
#[cfg(target_os = "macos")]
fn default_input_is_bluetooth() -> bool {
    use objc2_av_foundation::{AVCaptureDevice, AVMediaTypeAudio};
    // kAudioDeviceTransportTypeBluetooth ('blue') and kAudioDeviceTransportTypeBluetoothLE ('blea')
    const BLUE: i32 = i32::from_be_bytes(*b"blue");
    const BLEA: i32 = i32::from_be_bytes(*b"blea");
    let Some(media) = (unsafe { AVMediaTypeAudio }) else { return false };
    match unsafe { AVCaptureDevice::defaultDeviceWithMediaType(media) } {
        Some(dev) => matches!(unsafe { dev.transportType() }, BLUE | BLEA),
        None => false,
    }
}
#[cfg(not(target_os = "macos"))]
fn default_input_is_bluetooth() -> bool {
    false
}

fn default_input_name(host: &cpal::Host) -> Option<String> {
    host.default_input_device().map(|d| d.to_string())
}

fn audio_thread(rx: Receiver<Cmd>, level: Arc<AtomicU32>) {
    let host = cpal::default_host();
    let mut live: Option<Live> = None;
    let mut allowed = true;
    let mut capturing = false;
    // Audio of the recording in progress, moved out of the stream's bounded channel on every wake
    // so a long dictation never fills it (the callback drops what does not fit).
    let mut taken: Vec<f32> = Vec::new();
    loop {
        let cmd = match rx.recv_timeout(CHECK_EVERY) {
            Ok(c) => Some(c),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        match cmd {
            Some(Cmd::Start(reply)) => {
                let stale = live.as_ref().is_some_and(|l| {
                    l.broken.load(Ordering::Relaxed) || default_input_name(&host).is_some_and(|d| d != l.device)
                });
                if stale {
                    live = None;
                }
                if live.is_none() {
                    match open(&host, level.clone()) {
                        Ok(l) => live = Some(l),
                        Err(e) => {
                            let _ = reply.send(Err(e));
                            continue;
                        }
                    }
                }
                if let Some(l) = live.as_ref() {
                    // Leftovers from the end of the previous recording are not this one's.
                    let _ = l.rx.try_iter().count();
                    taken.clear();
                    l.capturing.store(true, Ordering::Relaxed);
                    capturing = true;
                }
                let _ = reply.send(Ok(()));
            }
            Some(Cmd::Stop(reply)) => {
                let job = match live.as_ref().filter(|_| capturing) {
                    Some(l) => {
                        l.capturing.store(false, Ordering::Relaxed);
                        let mut mono = std::mem::take(&mut taken);
                        mono.extend(l.rx.try_iter().flatten());
                        let pcm16k = resample(mono, l.rate);
                        Job { seconds: pcm16k.len() as f32 / TARGET_RATE as f32, pcm16k, raw_only: false, test: false }
                    }
                    None => Job::default(),
                };
                capturing = false;
                level.store(0f32.to_bits(), Ordering::Relaxed);
                let _ = reply.send(job);
                if !keep_warm(allowed, permission_granted(), default_input_is_bluetooth()) {
                    live = None;
                }
            }
            Some(Cmd::Warm(on)) => {
                allowed = on;
                if !on && !capturing {
                    live = None;
                }
            }
            None => {}
        }
        if capturing {
            if let Some(l) = live.as_ref() {
                taken.extend(l.rx.try_iter().flatten());
            }
            continue;
        }
        let warm = keep_warm(allowed, permission_granted(), default_input_is_bluetooth());
        let (broken, changed) = match live.as_ref() {
            Some(l) => (l.broken.load(Ordering::Relaxed), default_input_name(&host).is_some_and(|d| d != l.device)),
            None => (false, false),
        };
        match upkeep(warm, live.is_some(), broken, changed) {
            Upkeep::Keep => {}
            Upkeep::Close => live = None,
            Upkeep::Open => {
                live = None;
                match open(&host, level.clone()) {
                    Ok(l) => {
                        log::info!("audio: input ready on {}", l.device);
                        live = Some(l);
                    }
                    Err(e) => log::warn!("audio: could not open the input ahead of time: {e}"),
                }
            }
        }
    }
}

fn map_err(e: cpal::Error) -> String {
    match e.kind() {
        ErrorKind::PermissionDenied => "microphone permission".into(),
        _ => format!("microphone: {e}"),
    }
}

fn open(host: &cpal::Host, level: Arc<AtomicU32>) -> Result<Live, String> {
    #[cfg(target_os = "macos")]
    if crate::permissions::check().microphone == crate::permissions::PermState::Denied {
        return Err("microphone permission".into());
    }
    let device = host.default_input_device().ok_or("no microphone found")?;

    // Prefer a native 16 kHz config (mono first) so no resampling is needed; else the default.
    let native16k = device.supported_input_configs().ok().and_then(|cfgs| {
        let mut c: Vec<_> = cfgs
            .filter(|r| r.contains_rate(TARGET_RATE) && r.sample_format() == SampleFormat::F32)
            .collect();
        c.sort_by_key(|r| r.channels());
        c.into_iter().next().map(|r| r.with_sample_rate(TARGET_RATE))
    });
    let supported = match native16k {
        Some(c) => c,
        None => device.default_input_config().map_err(map_err)?,
    };
    let format = supported.sample_format();
    let config: StreamConfig = supported.config();
    let rate = config.sample_rate;

    // Headroom between the audio thread's drains (every `CHECK_EVERY`); the callback drops rather
    // than blocks when full.
    let (tx, rx) = mpsc::sync_channel::<Vec<f32>>(8192);
    let flags = Flags { capturing: Arc::new(AtomicBool::new(false)), broken: Arc::new(AtomicBool::new(false)), level };
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&device, &config, tx, flags.clone()),
        SampleFormat::I16 => build::<i16>(&device, &config, tx, flags.clone()),
        SampleFormat::I32 => build::<i32>(&device, &config, tx, flags.clone()),
        SampleFormat::U16 => build::<u16>(&device, &config, tx, flags.clone()),
        SampleFormat::U8 => build::<u8>(&device, &config, tx, flags.clone()),
        SampleFormat::I8 => build::<i8>(&device, &config, tx, flags.clone()),
        SampleFormat::F64 => build::<f64>(&device, &config, tx, flags.clone()),
        other => return Err(format!("microphone: unsupported sample format {other:?}")),
    }?;
    stream.play().map_err(map_err)?;
    Ok(Live { _stream: stream, rx, rate, capturing: flags.capturing, broken: flags.broken, device: device.to_string() })
}

/// Shared between the audio thread and a stream's callbacks.
#[derive(Clone)]
struct Flags {
    capturing: Arc<AtomicBool>,
    broken: Arc<AtomicBool>,
    level: Arc<AtomicU32>,
}

/// Appends to the pre-roll ring and drops the oldest samples beyond `cap`.
fn push_preroll(ring: &mut Vec<f32>, samples: &[f32], cap: usize) {
    ring.extend_from_slice(samples);
    if ring.len() > cap {
        let extra = ring.len() - cap;
        ring.drain(..extra);
    }
}

fn build<T>(device: &cpal::Device, config: &StreamConfig, tx: SyncSender<Vec<f32>>, flags: Flags) -> Result<cpal::Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = config.channels.max(1) as usize;
    let window = (config.sample_rate as usize / 20).max(1); // 50 ms
    let preroll = (config.sample_rate * PREROLL_MS / 1000) as usize;
    let (mut sq, mut n) = (0f32, 0usize);
    let mut ring: Vec<f32> = Vec::with_capacity(preroll + 4096);
    let Flags { capturing, broken, level } = flags;
    device
        .build_input_stream::<T, _, _>(
            *config,
            move |data: &[T], _| {
                let mono: Vec<f32> = data
                    .chunks(channels)
                    .map(|f| f.iter().map(|s| f32::from_sample_(*s)).sum::<f32>() / f.len() as f32)
                    .collect();
                if !capturing.load(Ordering::Relaxed) {
                    push_preroll(&mut ring, &mono, preroll);
                    (sq, n) = (0.0, 0);
                    return;
                }
                if !ring.is_empty() {
                    let _ = tx.try_send(std::mem::take(&mut ring));
                }
                for s in &mono {
                    sq += s * s;
                    n += 1;
                    if n >= window {
                        let rms = (sq / n as f32).sqrt().min(1.0);
                        level.store(rms.to_bits(), Ordering::Relaxed);
                        sq = 0.0;
                        n = 0;
                    }
                }
                let _ = tx.try_send(mono);
            },
            move |e| {
                broken.store(true, Ordering::Relaxed);
                eprintln!("audio: stream error: {e}");
            },
            None,
        )
        .map_err(map_err)
}

fn resample(mono: Vec<f32>, rate: u32) -> Vec<f32> {
    use rubato::audioadapter_buffers::direct::InterleavedSlice;
    use rubato::{Fft, FixedSync, Resampler};

    let clamp = |v: Vec<f32>| v.into_iter().map(|s| s.clamp(-1.0, 1.0)).collect();
    if rate == TARGET_RATE || mono.is_empty() {
        return clamp(mono);
    }
    let frames = mono.len();
    let run = || -> Result<Vec<f32>, String> {
        let mut r = Fft::<f32>::new(rate as usize, TARGET_RATE as usize, 1024, 1, FixedSync::Both)
            .map_err(|e| e.to_string())?;
        let input = InterleavedSlice::new(&mono[..], 1, frames).map_err(|e| e.to_string())?;
        let out = r.process_all(&input, frames, None).map_err(|e| e.to_string())?;
        Ok(out.take_data())
    };
    match run() {
        Ok(v) => clamp(v),
        Err(e) => {
            // Never lose a dictation over the resampler: fall back to linear interpolation.
            eprintln!("audio: resample failed ({e}), using linear");
            let step = rate as f64 / TARGET_RATE as f64;
            let n = (frames as f64 / step) as usize;
            clamp(
                (0..n)
                    .map(|i| {
                        let x = i as f64 * step;
                        let j = x as usize;
                        let t = (x - j as f64) as f32;
                        let a = mono[j];
                        let b = *mono.get(j + 1).unwrap_or(&a);
                        a + (b - a) * t
                    })
                    .collect(),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preroll_keeps_the_newest_samples() {
        let mut ring = Vec::new();
        push_preroll(&mut ring, &[1.0, 2.0, 3.0], 4);
        assert_eq!(ring, vec![1.0, 2.0, 3.0]);
        push_preroll(&mut ring, &[4.0, 5.0, 6.0], 4);
        assert_eq!(ring, vec![3.0, 4.0, 5.0, 6.0]);
    }

    #[test]
    fn warm_only_when_allowed_granted_and_not_bluetooth() {
        assert!(keep_warm(true, true, false));
        assert!(!keep_warm(false, true, false), "paused");
        assert!(!keep_warm(true, false, false), "permission not granted yet: the first press asks");
        assert!(!keep_warm(true, true, true), "bluetooth: would hold the headset in call mode");
    }

    #[test]
    fn upkeep_reopens_on_change_or_error() {
        assert_eq!(upkeep(true, false, false, false), Upkeep::Open);
        assert_eq!(upkeep(true, true, false, false), Upkeep::Keep);
        assert_eq!(upkeep(true, true, true, false), Upkeep::Open);
        assert_eq!(upkeep(true, true, false, true), Upkeep::Open);
        assert_eq!(upkeep(false, true, false, false), Upkeep::Close);
        assert_eq!(upkeep(false, false, true, true), Upkeep::Keep);
    }

    #[test]
    fn resample_48k_to_16k_keeps_duration() {
        let one_sec: Vec<f32> =
            (0..48_000).map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5).collect();
        let out = resample(one_sec, 48_000);
        assert!((out.len() as i64 - 16_000).abs() < 50, "{}", out.len());
        assert!(out.iter().all(|s| s.abs() <= 1.0));
    }
}
