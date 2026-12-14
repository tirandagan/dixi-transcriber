//! Command-line entry points that run before Tauri starts (so the single-instance plugin never
//! forwards them to a running copy): `--selftest <wav>` and `--eval`. The skill's `test.sh` uses
//! them to prove the installed app works without a person at the microphone.

use std::path::Path;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use crate::audio::Job;
use crate::engine::{start_engine, EngineEvent, EngineHandle, EngineMsg};
use crate::models::ModelStatus;
use crate::settings::Settings;

/// Spin the engine up and wait until both models are loaded (or one has failed).
fn engine_ready(data_dir: &Path, settings: &Settings) -> Result<EngineHandle, String> {
    let (tx, rx) = channel::<EngineEvent>();
    let engine = start_engine(data_dir.to_path_buf(), settings.clone(), tx);
    let (mut asr, mut llm) = (ModelStatus::Loading, ModelStatus::Loading);
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let asr_done = matches!(asr, ModelStatus::Loaded | ModelStatus::Missing | ModelStatus::Failed(_));
        let llm_done = !settings.cleanup || matches!(llm, ModelStatus::Loaded | ModelStatus::Missing | ModelStatus::Failed(_));
        if asr_done && llm_done {
            break;
        }
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(EngineEvent::Asr(s)) => asr = s,
            Ok(EngineEvent::Llm(s)) => llm = s,
            Ok(EngineEvent::Backend(..)) => {}
            Err(_) => return Err("timed out waiting for the models to load".into()),
        }
    }
    if let ModelStatus::Failed(e) = &asr {
        return Err(format!("speech model failed to load: {e}"));
    }
    if matches!(asr, ModelStatus::Missing) {
        return Err(format!("speech model missing: run the app once to download it into {}", data_dir.join("models").display()));
    }
    if let ModelStatus::Failed(e) = &llm {
        return Err(format!("cleanup model failed to load: {e}"));
    }
    Ok(engine)
}

fn read_wav(path: &str) -> Result<Job, String> {
    let mut reader = hound::WavReader::open(path).map_err(|e| format!("{path}: {e}"))?;
    let spec = reader.spec();
    if spec.sample_rate != 16_000 || spec.channels != 1 {
        return Err(format!("{path}: need 16 kHz mono, got {} Hz {} ch", spec.sample_rate, spec.channels));
    }
    let pcm16k: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Int => reader.samples::<i16>().map(|s| s.map(|v| v as f32 / 32768.0)).collect::<Result<_, _>>(),
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>(),
    }
    .map_err(|e| format!("{path}: {e}"))?;
    let seconds = pcm16k.len() as f32 / 16_000.0;
    Ok(Job { pcm16k, raw_only: false, seconds, test: false })
}

/// `"backend"` ("Metal", "Cuda", "Vulkan", "Cpu"), `"device"` and `"backend_detail"` (why a GPU
/// build runs on the processor) for the JSON lines below.
fn backend_fields(engine: &EngineHandle) -> serde_json::Value {
    match engine.backend() {
        Some(r) => serde_json::json!({ "backend": r.backend, "device": r.device, "backend_detail": r.detail }),
        None => serde_json::json!({ "backend": null, "device": null, "backend_detail": null }),
    }
}

/// Adds `extra`'s fields to `line`.
fn with(mut line: serde_json::Value, extra: serde_json::Value) -> serde_json::Value {
    if let (Some(l), serde_json::Value::Object(e)) = (line.as_object_mut(), extra) {
        l.extend(e);
    }
    line
}

/// `--selftest <wav>`: transcribe and clean one file, print a JSON line, no paste. Exit 0 on success.
pub fn selftest(data_dir: &Path, settings: &Settings, wav: &str) -> i32 {
    let run = || -> Result<(), String> {
        let job = read_wav(wav)?;
        let engine = engine_ready(data_dir, settings)?;
        let outcome = engine.transcribe(job)?;
        println!(
            "{}",
            with(
                serde_json::json!({
                    "raw": outcome.raw, "text": outcome.text, "fallback": outcome.fallback,
                    "asr_ms": outcome.asr_ms, "clean_ms": outcome.clean_ms,
                }),
                backend_fields(&engine),
            )
        );
        engine.shutdown();
        Ok(())
    };
    match run() {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("selftest failed: {e}");
            1
        }
    }
}

/// `--eval`: run the built-in regression cases through the loaded cleanup, printing each one.
pub fn eval(data_dir: &Path, settings: &Settings) -> i32 {
    let run = || -> Result<usize, String> {
        let engine = engine_ready(data_dir, settings)?;
        let (reply, answer) = oneshot::channel();
        let (progress, cases) = channel();
        engine.send(EngineMsg::Eval { reply, progress });
        let printer = std::thread::spawn(move || {
            for c in cases {
                let tag = c.fallback.as_deref().map(|f| format!("  [fell back to raw: {f}]")).unwrap_or_default();
                println!("IN : {}\nOUT ({} ms){}:\n{}\n{}", c.input, c.ms, tag, c.output, "-".repeat(60));
            }
        });
        let result = answer.recv().map_err(|_| "engine stopped".to_string())??;
        let _ = printer.join();
        engine.shutdown();
        Ok(result.len())
    };
    match run() {
        Ok(n) => {
            println!("{n} cases ran");
            0
        }
        Err(e) => {
            eprintln!("eval failed: {e}");
            1
        }
    }
}

/// `--clean "<text>"`: run the text through corrections, the cleanup model and corrections again,
/// exactly as a dictation would after the speech model. For checking the dictionary and pairs.
pub fn clean(data_dir: &Path, settings: &Settings, text: &str) -> i32 {
    let run = || -> Result<(), String> {
        let engine = engine_ready(data_dir, settings)?;
        let outcome = engine.clean_text(text.to_string())?;
        println!(
            "{}",
            with(
                serde_json::json!({ "raw": outcome.raw, "text": outcome.text, "fallback": outcome.fallback, "clean_ms": outcome.clean_ms, "changes": outcome.changes }),
                backend_fields(&engine),
            )
        );
        engine.shutdown();
        Ok(())
    };
    match run() {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("clean failed: {e}");
            1
        }
    }
}
