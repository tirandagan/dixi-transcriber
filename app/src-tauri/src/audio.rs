//! Microphone capture. A dedicated thread owns the cpal stream (streams are not `Send` on every
//! host), so `Recorder` itself can live anywhere. The callback only downmixes to mono and pushes
//! into a bounded channel; resampling to 16 kHz happens in `stop()`.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::Arc;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig};

pub const TARGET_RATE: u32 = 16_000;

/// One recorded utterance for the engine.
#[derive(Debug, Clone, Default)]
pub struct Job {
    /// 16 kHz mono f32 in [-1, 1].
    pub pcm16k: Vec<f32>,
    pub raw_only: bool,
    pub seconds: f32,
}

enum Cmd {
    Start(Sender<Result<(), String>>),
    Stop(Sender<Job>),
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

    /// Open the default input fresh and start capturing. `Err("microphone permission")` when
    /// the OS refuses access.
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

struct Active {
    _stream: cpal::Stream,
    rx: Receiver<Vec<f32>>,
    rate: u32,
}

fn audio_thread(rx: Receiver<Cmd>, level: Arc<AtomicU32>) {
    let mut active: Option<Active> = None;
    while let Ok(cmd) = rx.recv() {
        match cmd {
            Cmd::Start(reply) => {
                active = None;
                let r = open(level.clone()).map(|a| active = Some(a));
                let _ = reply.send(r);
            }
            Cmd::Stop(reply) => {
                let job = match active.take() {
                    Some(a) => {
                        let Active { _stream, rx, rate } = a;
                        drop(_stream);
                        let mono: Vec<f32> = rx.try_iter().flatten().collect();
                        let pcm16k = resample(mono, rate);
                        Job { seconds: pcm16k.len() as f32 / TARGET_RATE as f32, pcm16k, raw_only: false }
                    }
                    None => Job::default(),
                };
                level.store(0f32.to_bits(), Ordering::Relaxed);
                let _ = reply.send(job);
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

fn open(level: Arc<AtomicU32>) -> Result<Active, String> {
    #[cfg(target_os = "macos")]
    if crate::permissions::check().microphone == crate::permissions::PermState::Denied {
        return Err("microphone permission".into());
    }
    let host = cpal::default_host();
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

    // ~60 s of 10 ms chunks headroom; the callback drops rather than blocks when full.
    let (tx, rx) = mpsc::sync_channel::<Vec<f32>>(8192);
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&device, &config, tx, level),
        SampleFormat::I16 => build::<i16>(&device, &config, tx, level),
        SampleFormat::I32 => build::<i32>(&device, &config, tx, level),
        SampleFormat::U16 => build::<u16>(&device, &config, tx, level),
        SampleFormat::U8 => build::<u8>(&device, &config, tx, level),
        SampleFormat::I8 => build::<i8>(&device, &config, tx, level),
        SampleFormat::F64 => build::<f64>(&device, &config, tx, level),
        other => return Err(format!("microphone: unsupported sample format {other:?}")),
    }?;
    stream.play().map_err(map_err)?;
    Ok(Active { _stream: stream, rx, rate })
}

fn build<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    tx: SyncSender<Vec<f32>>,
    level: Arc<AtomicU32>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = config.channels.max(1) as usize;
    let window = (config.sample_rate as usize / 20).max(1); // 50 ms
    let (mut sq, mut n) = (0f32, 0usize);
    device
        .build_input_stream::<T, _, _>(
            *config,
            move |data: &[T], _| {
                let mono: Vec<f32> = data
                    .chunks(channels)
                    .map(|f| f.iter().map(|s| f32::from_sample_(*s)).sum::<f32>() / f.len() as f32)
                    .collect();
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
            |e| eprintln!("audio: stream error: {e}"),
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
    #[test]
    fn resample_48k_to_16k_keeps_duration() {
        let one_sec: Vec<f32> =
            (0..48_000).map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5).collect();
        let out = super::resample(one_sec, 48_000);
        assert!((out.len() as i64 - 16_000).abs() < 50, "{}", out.len());
        assert!(out.iter().all(|s| s.abs() <= 1.0));
    }
}
